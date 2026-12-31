use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use tauri::Emitter;
use uuid::Uuid;

use crate::models::rag::{
    IndexBuildStartResult, IndexBuildTask, IndexFinishedEvent, IndexProgressEvent,
};
use crate::point_path;
use crate::rag::chunker::{self, TextChunk};
use crate::rag::cloud_embedding::{
    ensure_cloud_consent_and_enabled, ensure_provider_credential, is_build_cancelled_error,
};
use crate::rag::embedding::{
    CLOUD_STORE_UNAVAILABLE_ERROR, EmbeddingEngineRegistry, encode_embedding_blob,
    validate_embedding_dimension,
};
use crate::rag::profiles::{
    IndexStatusWrite, active_profile_id_from_settings, compute_resumable,
    embedding_mode_for_provider, has_running_build_for_channel, load_profile_record,
    require_profile_record, set_index_status,
};
use crate::rag::providers;
use crate::rag::scope::{self, ScopeMatcher};
use crate::rag::settings::{
    MAX_BATCH_SIZE, MIN_BATCH_SIZE, ensure_defaults, get_backend_settings,
    write_managed_embedding_state, write_managed_retrieval_cloud_profile,
};

pub const INDEX_PROGRESS_EVENT: &str = "rag://index-progress";
pub const INDEX_FINISHED_EVENT: &str = "rag://index-finished";

pub fn now_timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

pub type DbOpener = Arc<dyn Fn() -> Result<Connection, String> + Send + Sync>;

pub trait IndexEventSink: Send + Sync {
    fn emit_progress(&self, event: &IndexProgressEvent);
    fn emit_finished(&self, event: &IndexFinishedEvent);
}

pub struct NoopEventSink;

impl IndexEventSink for NoopEventSink {
    fn emit_progress(&self, _event: &IndexProgressEvent) {}
    fn emit_finished(&self, _event: &IndexFinishedEvent) {}
}

#[derive(Default)]
pub struct RecordingEventSink {
    progress: Mutex<Vec<IndexProgressEvent>>,
    finished: Mutex<Vec<IndexFinishedEvent>>,
}

impl RecordingEventSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn progress_events(&self) -> Vec<IndexProgressEvent> {
        self.progress
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn finished_events(&self) -> Vec<IndexFinishedEvent> {
        self.finished
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl IndexEventSink for RecordingEventSink {
    fn emit_progress(&self, event: &IndexProgressEvent) {
        self.progress
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(event.clone());
    }

    fn emit_finished(&self, event: &IndexFinishedEvent) {
        self.finished
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(event.clone());
    }
}

pub struct TauriEventSink {
    app: tauri::AppHandle,
}

impl TauriEventSink {
    pub fn new(app: tauri::AppHandle) -> Self {
        Self { app }
    }
}

impl IndexEventSink for TauriEventSink {
    fn emit_progress(&self, event: &IndexProgressEvent) {
        let _ = self.app.emit(INDEX_PROGRESS_EVENT, event);
    }

    fn emit_finished(&self, event: &IndexFinishedEvent) {
        let _ = self.app.emit(INDEX_FINISHED_EVENT, event);
    }
}

fn build_in_progress() -> String {
    "INDEX_BUILD_IN_PROGRESS: 已有索引构建任务进行中，请等待完成或先取消".to_string()
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn index_not_ready(message: impl AsRef<str>) -> String {
    format!("INDEX_NOT_READY: {}", message.as_ref())
}

fn error_code_from_message(message: &str) -> Option<String> {
    let (code, _) = message.split_once(':')?;
    let trimmed = code.trim();
    if !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch == '_')
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub fn count_chunks(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
) -> Result<i64, String> {
    if generation <= 0 {
        return Ok(0);
    }
    conn.query_row(
        "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1 AND generation = ?2",
        params![profile_id, generation],
        |row| row.get(0),
    )
    .map_err(|e| format!("统计索引块数量失败：{e}"))
}

pub fn refresh_chunk_count(
    conn: &Connection,
    profile_id: &str,
    active_generation: i64,
) -> Result<i64, String> {
    let count = count_chunks(conn, profile_id, active_generation)?;
    conn.execute(
        "UPDATE rag_index_status SET chunk_count = ?1 WHERE profile_id = ?2",
        params![count, profile_id],
    )
    .map_err(|e| format!("刷新索引块数量失败：{e}"))?;
    Ok(count)
}

fn refresh_all_chunk_counts(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT profile_id, active_generation FROM rag_index_status")
        .map_err(|e| format!("读取索引状态失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        .map_err(|e| format!("读取索引状态失败：{e}"))?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(|e| format!("读取索引状态失败：{e}"))?);
    }
    drop(stmt);
    for (profile_id, active_generation) in entries {
        refresh_chunk_count(conn, &profile_id, active_generation)?;
    }
    Ok(())
}

pub fn recover_after_startup(conn: &Connection) -> Result<(), String> {
    ensure_defaults(conn)?;

    let now = now_timestamp();
    conn.execute(
        "UPDATE rag_index_builds
         SET status = 'interrupted', last_error = ?1, updated_at = ?2, finished_at = ?2
         WHERE status = 'running'",
        params!["上次构建被中断", now],
    )
    .map_err(|e| format!("恢复中断的索引构建任务失败：{e}"))?;

    conn.execute(
        "UPDATE rag_index_status
         SET status = CASE WHEN active_generation > 0 THEN 'stale' ELSE 'partial' END,
             last_error = ?1,
             updated_at = ?2
         WHERE status = 'building'",
        params!["上次构建被中断，可继续构建", now],
    )
    .map_err(|e| format!("恢复索引状态失败：{e}"))?;

    if let Some(active_profile_id) = active_profile_id_from_settings(conn)? {
        let valid: i64 = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM embedding_profiles p
                    JOIN inference_providers pr ON pr.id = p.provider_id
                    JOIN rag_index_status s ON s.profile_id = p.id
                    WHERE p.id = ?1 AND pr.kind = 'local_onnx' AND s.active_generation > 0
                )",
                [&active_profile_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("校验生效索引配置失败：{e}"))?;
        if valid == 0 {
            write_managed_embedding_state(conn, None, "local")?;
        }
    }

    let cloud_profile_id = get_backend_settings(conn)?
        .retrieval
        .cloud_profile_id
        .filter(|id| !id.trim().is_empty());
    if let Some(cloud_id) = cloud_profile_id {
        let valid: i64 = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM embedding_profiles p
                    JOIN inference_providers pr ON pr.id = p.provider_id
                    JOIN rag_index_status s ON s.profile_id = p.id
                    WHERE p.id = ?1 AND pr.kind = 'openai_compatible' AND s.active_generation > 0
                )",
                [&cloud_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("校验云端索引绑定失败：{e}"))?;
        if valid == 0 {
            write_managed_retrieval_cloud_profile(conn, None)?;
            eprintln!("启动恢复：已清空无效的云端索引绑定 {cloud_id}");
        }
    }

    refresh_all_chunk_counts(conn)?;
    Ok(())
}

pub fn reconcile_after_restore(
    conn: &Connection,
    registry: Option<&EmbeddingEngineRegistry>,
) -> Result<(), String> {
    recover_after_startup(conn)?;

    let Some(active_profile_id) = active_profile_id_from_settings(conn)? else {
        return Ok(());
    };

    if let Some(registry) = registry {
        let record = require_profile_record(conn, &active_profile_id)?;
        if let Err(reason) = registry.verify_profile_model(&record.profile) {
            let now = now_timestamp();
            conn.execute(
                "UPDATE rag_index_status
                 SET status = 'stale', last_error = ?1, updated_at = ?2
                 WHERE profile_id = ?3",
                params![reason, now, active_profile_id],
            )
            .map_err(|e| format!("更新索引状态失败：{e}"))?;
        }
    }

    refresh_all_chunk_counts(conn)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildChannel {
    Local,
    Cloud,
}

impl BuildChannel {
    fn from_provider_kind(kind: &str) -> Self {
        if kind == "openai_compatible" {
            Self::Cloud
        } else {
            Self::Local
        }
    }

    fn is_cloud(self) -> bool {
        matches!(self, Self::Cloud)
    }

    fn index(self) -> usize {
        match self {
            Self::Local => 0,
            Self::Cloud => 1,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cloud => "cloud",
        }
    }
}

#[derive(Debug, Clone)]
struct BuildRequest {
    task_id: String,
    profile_id: String,
    generation: i64,
    mode: String,
    activate_on_success: bool,
    full_scan: bool,
    channel: BuildChannel,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct ChannelState {
    queue: VecDeque<BuildRequest>,
    current: Option<BuildRequest>,
    worker_busy: bool,
    starting: bool,
    paused: bool,
    shutting_down: bool,
    follow_up_pending: bool,
}

impl ChannelState {
    fn has_running_work(&self) -> bool {
        self.starting
            || self.worker_busy
            || self.current.is_some()
            || !self.queue.is_empty()
    }

    fn is_active(&self) -> bool {
        self.has_running_work() || self.follow_up_pending
    }

    fn has_any_request(&self) -> bool {
        self.current.is_some() || !self.queue.is_empty()
    }

    fn find_request(&self, task_id: Option<&str>) -> Option<BuildRequest> {
        let matches = |request: &BuildRequest| match task_id {
            Some(id) => request.task_id == id,
            None => true,
        };
        if let Some(current) = self.current.as_ref().filter(|request| matches(request)) {
            Some(current.clone())
        } else {
            self.queue
                .iter()
                .find(|request| matches(request))
                .cloned()
        }
    }
}

#[derive(Default)]
struct LanesState {
    local: ChannelState,
    cloud: ChannelState,
    latest_progress: Option<IndexProgressEvent>,
}

impl LanesState {
    fn channel_mut(&mut self, channel: BuildChannel) -> &mut ChannelState {
        match channel {
            BuildChannel::Local => &mut self.local,
            BuildChannel::Cloud => &mut self.cloud,
        }
    }

    fn any_active(&self) -> bool {
        self.local.is_active() || self.cloud.is_active()
    }

    fn any_worker_running(&self) -> bool {
        let busy = |lane: &ChannelState| {
            lane.worker_busy || lane.current.is_some() || lane.follow_up_pending
        };
        busy(&self.local) || busy(&self.cloud)
    }
}

struct ServiceInner {
    db_opener: DbOpener,
    registry: Arc<EmbeddingEngineRegistry>,
    sink: Arc<dyn IndexEventSink>,
    throttle: Duration,
    state: Mutex<LanesState>,
    condvar: Condvar,
    workers: Mutex<[Option<JoinHandle<()>>; 2]>,
}

impl ServiceInner {
    fn lock_state(&self) -> MutexGuard<'_, LanesState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[derive(Clone)]
pub struct IndexService {
    inner: Arc<ServiceInner>,
}

impl IndexService {
    pub fn new(
        db_path: PathBuf,
        registry: Arc<EmbeddingEngineRegistry>,
        sink: Arc<dyn IndexEventSink>,
    ) -> Result<Self, String> {
        let opener: DbOpener = Arc::new(move || {
            crate::db::open_connection(&db_path).map_err(|e| format!("打开数据库失败：{e}"))
        });
        Self::with_opener(opener, registry, sink, Duration::from_millis(200))
    }

    pub fn with_opener(
        db_opener: DbOpener,
        registry: Arc<EmbeddingEngineRegistry>,
        sink: Arc<dyn IndexEventSink>,
        throttle: Duration,
    ) -> Result<Self, String> {
        let inner = Arc::new(ServiceInner {
            db_opener,
            registry,
            sink,
            throttle,
            state: Mutex::new(LanesState::default()),
            condvar: Condvar::new(),
            workers: Mutex::new([None, None]),
        });
        let service = Self { inner };
        for channel in [BuildChannel::Local, BuildChannel::Cloud] {
            let worker_service = service.clone();
            let handle = thread::Builder::new()
                .name(format!("kgn-index-worker-{}", channel.name()))
                .spawn(move || worker_service.worker_loop(channel))
                .map_err(|e| format!("启动索引构建线程失败：{e}"))?;
            service
                .inner
                .workers
                .lock()
                .unwrap_or_else(|error| error.into_inner())[channel.index()] = Some(handle);
        }
        Ok(service)
    }

    pub fn registry(&self) -> &EmbeddingEngineRegistry {
        self.inner.registry.as_ref()
    }

    pub fn is_busy(&self) -> bool {
        self.inner.lock_state().any_active()
    }

    pub fn latest_progress(&self) -> Option<IndexProgressEvent> {
        self.inner.lock_state().latest_progress.clone()
    }

    pub fn recover_after_startup(&self) -> Result<(), String> {
        let conn = (self.inner.db_opener)()?;
        recover_after_startup(&conn)
    }

    pub fn auto_increment_after_startup(&self) -> Result<Option<IndexBuildStartResult>, String> {
        let conn = (self.inner.db_opener)()?;
        let Some(active) = active_profile_id_from_settings(&conn)? else {
            return Ok(None);
        };
        drop(conn);
        self.try_schedule_auto_incremental(&active, false)
    }

    pub fn wait_until_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.inner.lock_state();
        while state.any_active() {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, wait_result) = self
                .inner
                .condvar
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner());
            state = guard;
            if state.any_active() && wait_result.timed_out() {
                return false;
            }
        }
        true
    }

    pub fn wait_until_worker_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.inner.lock_state();
        while state.any_worker_running() {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, wait_result) = self
                .inner
                .condvar
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner());
            state = guard;
            if state.any_worker_running() && wait_result.timed_out() {
                return false;
            }
        }
        true
    }

    pub fn shutdown(&self) {
        {
            let mut state = self.inner.lock_state();
            for channel in [BuildChannel::Local, BuildChannel::Cloud] {
                let lane = state.channel_mut(channel);
                lane.shutting_down = true;
                if let Some(current) = &lane.current {
                    current.cancel.store(true, Ordering::SeqCst);
                }
                for request in &lane.queue {
                    request.cancel.store(true, Ordering::SeqCst);
                }
            }
            self.inner.condvar.notify_all();
        }
        let handles = {
            let mut workers = self
                .inner
                .workers
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            [workers[0].take(), workers[1].take()]
        };
        for handle in handles.into_iter().flatten() {
            let _ = handle.join();
        }
    }

    pub fn quiesce_for_restore(&self) -> Result<(), String> {
        let queued_requests: Vec<BuildRequest> = {
            let mut state = self.inner.lock_state();
            let mut queued = Vec::new();
            for channel in [BuildChannel::Local, BuildChannel::Cloud] {
                let lane = state.channel_mut(channel);
                lane.paused = true;
                if let Some(current) = &lane.current {
                    current.cancel.store(true, Ordering::SeqCst);
                }
                let drained: Vec<BuildRequest> = lane.queue.drain(..).collect();
                for request in &drained {
                    request.cancel.store(true, Ordering::SeqCst);
                }
                queued.extend(drained);
            }
            self.inner.condvar.notify_all();
            queued
        };

        for request in queued_requests {
            self.finish_failed(
                &request,
                true,
                "构建已取消，可继续构建".to_string(),
                &BuildStats::default(),
            );
        }

        if !self.wait_until_worker_idle(Duration::from_secs(60)) {
            return Err("等待索引构建任务暂停超时，请稍后重试".to_string());
        }
        let mut state = self.inner.lock_state();
        while state.local.starting || state.cloud.starting {
            let (guard, wait_result) = self
                .inner
                .condvar
                .wait_timeout(state, Duration::from_secs(5))
                .unwrap_or_else(|error| error.into_inner());
            state = guard;
            if wait_result.timed_out() && (state.local.starting || state.cloud.starting) {
                return Err("等待索引启动流程结束超时，请稍后重试".to_string());
            }
        }
        Ok(())
    }

    pub fn resume_after_restore(&self) {
        let mut state = self.inner.lock_state();
        state.local.paused = false;
        state.cloud.paused = false;
        self.inner.condvar.notify_all();
    }

    pub fn start_index_build(
        &self,
        profile_id: &str,
        mode: &str,
    ) -> Result<IndexBuildStartResult, String> {
        self.start_index_build_with_options(profile_id, mode, false)
    }

    pub fn start_index_build_with_options(
        &self,
        profile_id: &str,
        mode: &str,
        full_scan: bool,
    ) -> Result<IndexBuildStartResult, String> {
        self.start_index_build_with_activation(profile_id, mode, false, full_scan)
    }

    fn prepare_engine_for_channel(
        &self,
        conn: &Connection,
        record: &crate::rag::profiles::ProfileRecord,
        channel: BuildChannel,
    ) -> Result<crate::rag::embedding::SharedEmbeddingEngine, String> {
        if channel.is_cloud() {
            ensure_cloud_consent_and_enabled(conn)?;
            let store = self
                .inner
                .registry
                .credential_store()
                .ok_or_else(|| CLOUD_STORE_UNAVAILABLE_ERROR.to_string())?;
            let provider = providers::get_inference_provider(conn, &record.profile.provider_id)?
                .ok_or_else(|| validation_error("推理配置不存在"))?;
            ensure_provider_credential(&provider, store.as_ref())?;
            self.inner
                .registry
                .prepare_cloud_profile_engine(&record.profile, &provider)
        } else {
            self.inner.registry.prepare_profile_engine(&record.profile)
        }
    }

    pub fn start_index_build_with_activation(
        &self,
        profile_id: &str,
        mode: &str,
        activate_on_success: bool,
        full_scan: bool,
    ) -> Result<IndexBuildStartResult, String> {
        let profile_id = profile_id.trim();
        let mode = mode.trim();
        if !matches!(mode, "full" | "resume" | "incremental") {
            return Err(validation_error(format!("未知索引构建模式：{mode}")));
        }
        if profile_id.is_empty() {
            return Err(index_not_ready("索引配置不存在："));
        }

        let channel = {
            let conn = (self.inner.db_opener)()?;
            let record = require_profile_record(&conn, profile_id)?;
            let channel = BuildChannel::from_provider_kind(&record.provider_kind);
            if channel.is_cloud() {
                ensure_cloud_consent_and_enabled(&conn)?;
                let store = self
                    .inner
                    .registry
                    .credential_store()
                    .ok_or_else(|| CLOUD_STORE_UNAVAILABLE_ERROR.to_string())?;
                let provider =
                    providers::get_inference_provider(&conn, &record.profile.provider_id)?
                        .ok_or_else(|| validation_error("推理配置不存在"))?;
                ensure_provider_credential(&provider, store.as_ref())?;
            }
            channel
        };

        {
            let mut state = self.inner.lock_state();
            let lane = state.channel_mut(channel);
            if lane.paused || lane.shutting_down || lane.has_running_work() {
                return Err(build_in_progress());
            }
            lane.starting = true;
        }

        let result = self.prepare_and_enqueue(
            channel,
            profile_id,
            mode,
            activate_on_success,
            full_scan,
        );
        if result.is_err() {
            let mut state = self.inner.lock_state();
            state.channel_mut(channel).starting = false;
            self.inner.condvar.notify_all();
        }
        result
    }

    fn prepare_and_enqueue(
        &self,
        channel: BuildChannel,
        profile_id: &str,
        mode: &str,
        activate_on_success: bool,
        full_scan: bool,
    ) -> Result<IndexBuildStartResult, String> {
        let mut conn = (self.inner.db_opener)()?;
        if has_running_build_for_channel(&conn, channel.is_cloud())? {
            return Err(build_in_progress());
        }
        let record = require_profile_record(&conn, profile_id)?;
        if BuildChannel::from_provider_kind(&record.provider_kind) != channel {
            return Err(validation_error("索引配置通道与构建通道不一致"));
        }
        let _engine = self.prepare_engine_for_channel(&conn, &record, channel)?;

        let task_id = Uuid::new_v4().to_string();
        let now = now_timestamp();
        let generation;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("创建索引构建任务失败：{e}"))?;
        if has_running_build_for_channel(&tx, channel.is_cloud())? {
            return Err(build_in_progress());
        }
        match mode {
            "full" => {
                if record.status.status == "building" {
                    return Err(build_in_progress());
                }
                generation = record
                    .status
                    .active_generation
                    .max(record.status.building_generation.unwrap_or(0))
                    .max(0)
                    + 1;
                let write = IndexStatusWrite {
                    status: "building",
                    active_generation: record.status.active_generation,
                    building_generation: Some(generation),
                    chunk_count: record.status.chunk_count,
                    last_indexed_at: record.status.last_indexed_at.as_deref(),
                    last_error: None,
                };
                set_index_status(&tx, profile_id, &write)?;
            }
            "resume" => {
                if record.status.status == "building" {
                    return Err(build_in_progress());
                }
                let Some(existing_generation) = record.status.building_generation else {
                    return Err(
                        "INDEX_NOT_RESUMABLE: 当前配置没有可续建的构建代次，请执行全量构建"
                            .to_string(),
                    );
                };
                if !compute_resumable(&record.status) {
                    return Err(
                        "INDEX_NOT_RESUMABLE: 当前配置状态不可续建，请执行全量构建".to_string(),
                    );
                }
                generation = existing_generation;
                let write = IndexStatusWrite {
                    status: "building",
                    active_generation: record.status.active_generation,
                    building_generation: Some(generation),
                    chunk_count: record.status.chunk_count,
                    last_indexed_at: record.status.last_indexed_at.as_deref(),
                    last_error: None,
                };
                set_index_status(&tx, profile_id, &write)?;
            }
            "incremental" => {
                if record.status.building_generation.is_some() {
                    return Err(
                        "INDEX_BUILD_IN_PROGRESS: 存在未完成的构建代次，请继续构建或执行全量重建"
                            .to_string(),
                    );
                }
                if !matches!(record.status.status.as_str(), "ready" | "stale") {
                    return Err(format!(
                        "INDEX_NOT_READY: 索引配置当前状态为 {}，无法执行增量更新",
                        record.status.status
                    ));
                }
                if record.status.active_generation <= 0 {
                    return Err(
                        "INDEX_NOT_READY: 索引配置缺少可用的索引代次，无法执行增量更新"
                            .to_string(),
                    );
                }
                generation = record.status.active_generation;
            }
            _ => unreachable!(),
        }
        tx.execute(
            "INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                 embedded_chunks, last_error, started_at, updated_at, finished_at)
             VALUES (?1, ?2, ?3, ?4, 'running', 0, 0, 0, NULL, ?5, ?5, NULL)",
            params![task_id, profile_id, generation, mode, now],
        )
        .map_err(|e| format!("创建索引构建任务失败：{e}"))?;
        tx.commit()
            .map_err(|e| format!("提交索引构建任务失败：{e}"))?;

        let request = BuildRequest {
            task_id: task_id.clone(),
            profile_id: profile_id.to_string(),
            generation,
            mode: mode.to_string(),
            activate_on_success: if channel.is_cloud() {
                false
            } else {
                activate_on_success
            },
            full_scan: mode == "incremental" && full_scan,
            channel,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        {
            let mut state = self.inner.lock_state();
            let lane = state.channel_mut(channel);
            lane.queue.push_back(request);
            lane.starting = false;
            self.inner.condvar.notify_all();
        }
        Ok(IndexBuildStartResult {
            task_id,
            profile_id: profile_id.to_string(),
            generation,
        })
    }

    pub fn cancel_index_build(&self, task_id: Option<&str>) -> Result<IndexBuildTask, String> {
        let selected: Option<BuildRequest> = {
            let state = self.inner.lock_state();
            match task_id {
                Some(id) => state.local.find_request(Some(id)).or_else(|| {
                    state.cloud.find_request(Some(id))
                }),
                None => {
                    let local_active = state.local.has_any_request();
                    let cloud_active = state.cloud.has_any_request();
                    match (local_active, cloud_active) {
                        (false, false) => None,
                        (true, false) => state.local.find_request(None),
                        (false, true) => state.cloud.find_request(None),
                        (true, true) => {
                            return Err(
                                "VALIDATION_FAILED: 当前有多个构建任务进行中，请指定任务 id"
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        };
        let Some(request) = selected else {
            return Err(match task_id {
                Some(id) => format!("INDEX_BUILD_FAILED: 构建任务不存在或已结束：{id}"),
                None => "INDEX_BUILD_FAILED: 当前没有正在运行的索引构建任务".to_string(),
            });
        };
        request.cancel.store(true, Ordering::SeqCst);
        let conn = (self.inner.db_opener)()?;
        load_task_by_id(&conn, &request.task_id)?
            .ok_or_else(|| format!("INDEX_BUILD_FAILED: 构建任务不存在：{}", request.task_id))
    }

    pub fn try_schedule_auto_incremental(
        &self,
        profile_id: &str,
        full_scan: bool,
    ) -> Result<Option<IndexBuildStartResult>, String> {
        {
            let state = self.inner.lock_state();
            let lane = &state.local;
            if lane.paused || lane.shutting_down {
                return Ok(None);
            }
        }
        let conn = (self.inner.db_opener)()?;
        let settings = get_backend_settings(&conn)?;
        if !settings.embedding.auto_update {
            return Ok(None);
        }
        let Some(active) = active_profile_id_from_settings(&conn)? else {
            return Ok(None);
        };
        if active != profile_id.trim() {
            return Ok(None);
        }
        let Some(record) = load_profile_record(&conn, profile_id.trim())? else {
            return Ok(None);
        };
        if BuildChannel::from_provider_kind(&record.provider_kind) != BuildChannel::Local {
            return Ok(None);
        }
        if !matches!(record.status.status.as_str(), "ready" | "stale")
            || record.status.active_generation <= 0
            || record.status.building_generation.is_some()
        {
            return Ok(None);
        }
        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                [profile_id.trim()],
                |row| row.get(0),
            )
            .map_err(|e| format!("读取脏源失败：{e}"))?;
        if dirty == 0 && !full_scan {
            return Ok(None);
        }
        drop(conn);
        match self.start_index_build_with_options(profile_id.trim(), "incremental", full_scan) {
            Ok(result) => Ok(Some(result)),
            Err(error) if error.starts_with("INDEX_BUILD_IN_PROGRESS:") => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn worker_loop(&self, channel: BuildChannel) {
        loop {
            let request = {
                let mut state = self.inner.lock_state();
                loop {
                    let lane = state.channel_mut(channel);
                    if lane.shutting_down && lane.queue.is_empty() {
                        return;
                    }
                    if lane.paused {
                        state = self
                            .inner
                            .condvar
                            .wait(state)
                            .unwrap_or_else(|error| error.into_inner());
                        continue;
                    }
                    if let Some(request) = lane.queue.pop_front() {
                        lane.current = Some(request.clone());
                        lane.worker_busy = true;
                        break request;
                    }
                    state = self
                        .inner
                        .condvar
                        .wait(state)
                        .unwrap_or_else(|error| error.into_inner());
                }
            };

            let follow_up = self.run_build(&request);

            let schedule_follow_up = {
                let mut state = self.inner.lock_state();
                let lanes = state.channel_mut(channel);
                lanes.current = None;
                lanes.worker_busy = false;
                let should_schedule = !channel.is_cloud()
                    && follow_up.is_some()
                    && !lanes.shutting_down
                    && !lanes.paused;
                lanes.follow_up_pending = should_schedule;
                self.inner.condvar.notify_all();
                should_schedule
            };

            if let Some(profile_id) = follow_up
                && schedule_follow_up
            {
                let _ = self.try_schedule_auto_incremental(&profile_id, false);
                let mut state = self.inner.lock_state();
                state.channel_mut(channel).follow_up_pending = false;
                self.inner.condvar.notify_all();
            }
        }
    }

    fn run_build(&self, request: &BuildRequest) -> Option<String> {
        let mut stats = BuildStats::default();
        match self.execute_build(request, &mut stats) {
            Ok(follow_up) => follow_up,
            Err(failure) => {
                self.finish_failed(request, failure.cancelled, failure.error, &stats);
                None
            }
        }
    }

    fn finish_failed(
        &self,
        request: &BuildRequest,
        cancelled: bool,
        error: String,
        stats: &BuildStats,
    ) {
        let outcome = if cancelled { "cancelled" } else { "failed" };
        let build_status = outcome;
        let now = now_timestamp();
        let result: Result<(String, i64, Option<String>), String> = (|| {
            let mut conn = (self.inner.db_opener)()?;
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| format!("更新索引状态失败：{e}"))?;
            let record = require_profile_record(&tx, &request.profile_id)?;
            let new_status;
            if request.mode == "incremental" {
                new_status = "stale".to_string();
                let chunk_count =
                    count_chunks(&tx, &request.profile_id, record.status.active_generation)?;
                let error_text = if cancelled {
                    "增量更新已取消，索引仍为变更前状态"
                } else {
                    error.as_str()
                };
                let write = IndexStatusWrite {
                    status: "stale",
                    active_generation: record.status.active_generation,
                    building_generation: None,
                    chunk_count,
                    last_indexed_at: record.status.last_indexed_at.as_deref(),
                    last_error: Some(error_text),
                };
                set_index_status(&tx, &request.profile_id, &write)?;
            } else {
                let has_active = record.status.active_generation > 0;
                new_status = if has_active {
                    "stale".to_string()
                } else if cancelled {
                    "partial".to_string()
                } else {
                    "error".to_string()
                };
                let chunk_count =
                    count_chunks(&tx, &request.profile_id, record.status.active_generation)?;
                let error_text = if cancelled {
                    "构建已取消，可继续构建"
                } else {
                    error.as_str()
                };
                let building_generation = record
                    .status
                    .building_generation
                    .or(Some(request.generation));
                let write = IndexStatusWrite {
                    status: &new_status,
                    active_generation: record.status.active_generation,
                    building_generation,
                    chunk_count,
                    last_indexed_at: record.status.last_indexed_at.as_deref(),
                    last_error: Some(error_text),
                };
                set_index_status(&tx, &request.profile_id, &write)?;
            }
            tx.execute(
                "UPDATE rag_index_builds
                 SET status = ?1, processed_chunks = ?2, total_chunks = ?3,
                     embedded_chunks = ?4, last_error = ?5, updated_at = ?6, finished_at = ?6
                 WHERE id = ?7",
                params![
                    build_status,
                    stats.processed,
                    stats.total,
                    stats.embedded,
                    if cancelled { None } else { Some(error.as_str()) },
                    now,
                    request.task_id
                ],
            )
            .map_err(|e| format!("更新索引构建任务失败：{e}"))?;
            let active_profile_id = active_profile_id_from_settings(&tx)?;
            let final_chunk_count = match count_chunks(
                &tx,
                &request.profile_id,
                record.status.active_generation,
            ) {
                Ok(count) => count,
                Err(_) => 0,
            };
            tx.commit()
                .map_err(|e| format!("提交索引状态失败：{e}"))?;
            Ok((new_status, final_chunk_count, active_profile_id))
        })();

        match result {
            Ok((status, chunk_count, active_profile_id)) => {
                let event = IndexFinishedEvent {
                    task_id: request.task_id.clone(),
                    profile_id: request.profile_id.clone(),
                    mode: request.mode.clone(),
                    outcome: outcome.to_string(),
                    status,
                    chunk_count,
                    active_profile_id,
                    error_code: if cancelled {
                        None
                    } else {
                        Some(
                            error_code_from_message(&error)
                                .unwrap_or_else(|| "INDEX_BUILD_FAILED".to_string()),
                        )
                    },
                    message: error,
                    finished_at: now,
                };
                self.inner.sink.emit_finished(&event);
            }
            Err(finish_error) => {
                eprintln!("索引构建失败收尾处理失败：{finish_error}");
                let event = IndexFinishedEvent {
                    task_id: request.task_id.clone(),
                    profile_id: request.profile_id.clone(),
                    mode: request.mode.clone(),
                    outcome: outcome.to_string(),
                    status: "error".to_string(),
                    chunk_count: 0,
                    active_profile_id: None,
                    error_code: if cancelled {
                        None
                    } else {
                        Some("INDEX_BUILD_FAILED".to_string())
                    },
                    message: error,
                    finished_at: now,
                };
                self.inner.sink.emit_finished(&event);
            }
        }
    }

    fn execute_build(
        &self,
        request: &BuildRequest,
        stats: &mut BuildStats,
    ) -> Result<Option<String>, BuildFailure> {
        let mut conn = (self.inner.db_opener)()?;
        let record = require_profile_record(&conn, &request.profile_id)?;
        let profile = &record.profile;
        let shared_engine =
            self.prepare_engine_for_channel(&conn, &record, request.channel)?;
        let settings = get_backend_settings(&conn)?;
        let matcher = if request.channel.is_cloud() {
            let spec = scope::parse_scope(&profile.scope)?;
            Some(ScopeMatcher::new(&spec, &settings.privacy))
        } else {
            None
        };
        let batch_size = settings
            .index
            .batch_size
            .clamp(MIN_BATCH_SIZE, MAX_BATCH_SIZE) as usize;
        let expected_dim = usize::try_from(profile.dim)
            .map_err(|_| validation_error("索引配置维度超出范围"))?;
        let dim_bytes = expected_dim
            .checked_mul(4)
            .ok_or_else(|| validation_error("索引配置维度超出范围"))?;
        let chunk_size = usize::try_from(profile.chunk_size)
            .map_err(|_| validation_error("索引分块大小超出范围"))?;
        let chunk_overlap = usize::try_from(profile.chunk_overlap)
            .map_err(|_| validation_error("索引分块重叠超出范围"))?;

        let mut tracker = ProgressTracker::new(self, request);
        tracker.emit("planning", stats, "正在规划索引源", true);

        let planned_at = now_timestamp();
        let planned_sources = match request.mode.as_str() {
            "full" | "resume" if request.channel.is_cloud() => plan_cloud_full_sources(
                &conn,
                profile,
                request.generation,
                matcher.as_ref(),
                chunk_size,
                chunk_overlap,
            )?,
            "full" | "resume" => {
                plan_all_sources(&conn, chunk_size, chunk_overlap)?
            }
            "incremental" => plan_incremental_sources(
                &conn,
                profile,
                request.generation,
                request.full_scan,
                matcher.as_ref(),
                chunk_size,
                chunk_overlap,
            )?,
            other => return Err(validation_error(format!("未知索引构建模式：{other}")).into()),
        };

        let mut works = Vec::with_capacity(planned_sources.len());
        for source in planned_sources {
            works.push(prepare_source_work(
                &conn,
                &request.profile_id,
                request.generation,
                source,
                dim_bytes,
            )?);
        }
        stats.total = works.iter().map(|work| work.chunks.len() as i64).sum();
        update_build_progress(&conn, &request.task_id, stats, None)?;
        tracker.emit("embedding", stats, "开始嵌入索引块", true);

        let mut jobs = Vec::new();
        for (work_index, work) in works.iter().enumerate() {
            for (chunk_index, planned_chunk) in work.chunks.iter().enumerate() {
                if planned_chunk.embedding.is_none() {
                    jobs.push(EmbedJob {
                        work_index,
                        chunk_index,
                        text: format!(
                            "{}\n\n{}",
                            planned_chunk.chunk.heading, planned_chunk.chunk.content
                        ),
                    });
                }
            }
        }

        for work in &works {
            if work.skip_write {
                stats.processed += work.chunks.len() as i64;
            }
        }

        let mut wrote_directly = false;
        for work in &mut works {
            if work.skip_write || work.written {
                continue;
            }
            if work.chunks.iter().any(|chunk| chunk.embedding.is_none()) {
                continue;
            }
            if request.cancel.load(Ordering::SeqCst) {
                return Err(BuildFailure::cancelled());
            }
            write_source(
                &mut conn,
                &request.profile_id,
                request.generation,
                work,
                dim_bytes,
            )?;
            work.written = true;
            stats.processed += work.chunks.len() as i64;
            wrote_directly = true;
        }
        if wrote_directly {
            update_build_progress(&conn, &request.task_id, stats, None)?;
            tracker.emit("writing", stats, "正在写入索引块", true);
        }

        let job_count = jobs.len();
        let mut start = 0usize;
        while start < job_count {
            let end = (start + batch_size).min(job_count);
            let batch = &jobs[start..end];
            if request.cancel.load(Ordering::SeqCst) {
                return Err(BuildFailure::cancelled());
            }
            let texts: Vec<&str> = batch.iter().map(|job| job.text.as_str()).collect();
            let vectors = {
                let mut engine = shared_engine
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                match engine.embed_batch_cancellable(&texts, &request.cancel) {
                    Ok(vectors) => vectors,
                    Err(error) if is_build_cancelled_error(&error) => {
                        return Err(BuildFailure::cancelled());
                    }
                    Err(error) => return Err(BuildFailure::from(error)),
                }
            };
            if vectors.len() != batch.len() {
                return Err(format!(
                    "EMBEDDING_FAILED: 嵌入引擎返回 {} 条向量，期望 {} 条",
                    vectors.len(),
                    batch.len()
                )
                .into());
            }
            for (offset, vector) in vectors.iter().enumerate() {
                validate_embedding_dimension(vector.len(), expected_dim)?;
                let blob = encode_embedding_blob(vector);
                let job = &batch[offset];
                works[job.work_index].chunks[job.chunk_index].embedding = Some(blob);
            }
            stats.embedded += batch.len() as i64;

            let mut wrote_sources = false;
            for work in &mut works {
                if work.skip_write || work.written {
                    continue;
                }
                if work.chunks.iter().all(|chunk| chunk.embedding.is_some()) {
                    write_source(
                        &mut conn,
                        &request.profile_id,
                        request.generation,
                        work,
                        dim_bytes,
                    )?;
                    work.written = true;
                    stats.processed += work.chunks.len() as i64;
                    wrote_sources = true;
                }
            }
            update_build_progress(&conn, &request.task_id, stats, None)?;
            tracker.emit(
                if wrote_sources { "writing" } else { "embedding" },
                stats,
                if wrote_sources {
                    "正在写入索引块"
                } else {
                    "正在嵌入索引块"
                },
                true,
            );
            start = end;
            if request.cancel.load(Ordering::SeqCst) && start < job_count {
                return Err(BuildFailure::cancelled());
            }
        }

        tracker.emit("finalizing", stats, "正在切换索引代次", true);
        if request.cancel.load(Ordering::SeqCst) {
            return Err(BuildFailure::cancelled());
        }

        let new_status;
        let chunk_count;
        let next_active_profile_id;
        let remaining_dirty;
        let auto_update;
        {
            let tx = conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| format!("切换索引代次失败：{e}"))?;
            let now = now_timestamp();
            tx.execute(
                "DELETE FROM rag_dirty_sources WHERE profile_id = ?1 AND created_at <= ?2",
                params![request.profile_id, planned_at],
            )
            .map_err(|e| format!("清理脏源失败：{e}"))?;
            remaining_dirty = tx
                .query_row(
                    "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                    [&request.profile_id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| format!("统计脏源失败：{e}"))?;
            new_status = if remaining_dirty > 0 { "stale" } else { "ready" };
            chunk_count = count_chunks(&tx, &request.profile_id, request.generation)?;

            let write = IndexStatusWrite {
                status: new_status,
                active_generation: request.generation,
                building_generation: None,
                chunk_count,
                last_indexed_at: Some(now.as_str()),
                last_error: None,
            };
            set_index_status(&tx, &request.profile_id, &write)?;

            let current_active = active_profile_id_from_settings(&tx)?;
            let mut next_active = current_active.clone();
            if !request.channel.is_cloud() {
                if request.activate_on_success || current_active.is_none() {
                    let mode = embedding_mode_for_provider(&tx, &profile.provider_id)?;
                    write_managed_embedding_state(&tx, Some(&request.profile_id), mode)?;
                    next_active = Some(request.profile_id.clone());
                } else if next_active.as_deref() == Some(request.profile_id.as_str()) {
                    let mode = embedding_mode_for_provider(&tx, &profile.provider_id)?;
                    write_managed_embedding_state(&tx, Some(&request.profile_id), mode)?;
                }
            }
            next_active_profile_id = next_active;
            auto_update = if request.channel.is_cloud() {
                false
            } else {
                get_backend_settings(&tx)?.embedding.auto_update
            };

            tx.execute(
                "UPDATE rag_index_builds
                 SET status = 'succeeded', processed_chunks = ?1, total_chunks = ?2,
                     embedded_chunks = ?3, last_error = NULL, updated_at = ?4, finished_at = ?4
                 WHERE id = ?5",
                params![
                    stats.processed,
                    stats.total,
                    stats.embedded,
                    now,
                    request.task_id
                ],
            )
            .map_err(|e| format!("更新索引构建任务失败：{e}"))?;
            tx.commit()
                .map_err(|e| format!("提交索引代次切换失败：{e}"))?;

            if let Err(error) =
                cleanup_old_generations(&conn, &request.profile_id, request.generation)
            {
                eprintln!("清理旧索引代次失败：{error}");
            }

            let message = if new_status == "stale" {
                "索引已更新，但仍有待处理的变更"
            } else {
                "索引构建完成"
            };
            let event = IndexFinishedEvent {
                task_id: request.task_id.clone(),
                profile_id: request.profile_id.clone(),
                mode: request.mode.clone(),
                outcome: "success".to_string(),
                status: new_status.to_string(),
                chunk_count,
                active_profile_id: next_active_profile_id,
                error_code: None,
                message: message.to_string(),
                finished_at: now,
            };
            self.inner.sink.emit_finished(&event);
        }

        if remaining_dirty > 0 && auto_update {
            Ok(Some(request.profile_id.clone()))
        } else {
            Ok(None)
        }
    }
}

#[derive(Default)]
struct BuildStats {
    processed: i64,
    total: i64,
    embedded: i64,
}

struct BuildFailure {
    cancelled: bool,
    error: String,
}

impl BuildFailure {
    fn cancelled() -> Self {
        Self {
            cancelled: true,
            error: "构建已取消，可继续构建".to_string(),
        }
    }
}

impl From<String> for BuildFailure {
    fn from(error: String) -> Self {
        Self {
            cancelled: false,
            error,
        }
    }
}

struct ProgressTracker<'a> {
    service: &'a IndexService,
    request: &'a BuildRequest,
    started: Instant,
    last_emit: Instant,
    last_phase: String,
}

impl<'a> ProgressTracker<'a> {
    fn new(service: &'a IndexService, request: &'a BuildRequest) -> Self {
        Self {
            service,
            request,
            started: Instant::now(),
            last_emit: Instant::now(),
            last_phase: String::new(),
        }
    }

    fn emit(&mut self, phase: &str, stats: &BuildStats, message: &str, force: bool) {
        let now = Instant::now();
        let phase_changed = self.last_phase != phase;
        if !force
            && !phase_changed
            && now.duration_since(self.last_emit) < self.service.inner.throttle
        {
            return;
        }
        let percent = if stats.total <= 0 {
            0.0
        } else {
            ((stats.processed as f64 / stats.total as f64) * 100.0).clamp(0.0, 100.0)
        };
        let eta_seconds = if stats.embedded > 0 && stats.processed < stats.total {
            let elapsed = self.started.elapsed().as_secs_f64();
            let remaining = (stats.total - stats.processed) as f64;
            let estimate = elapsed / stats.embedded as f64 * remaining;
            if estimate.is_finite() && estimate >= 0.0 {
                Some(estimate)
            } else {
                None
            }
        } else {
            None
        };
        let event = IndexProgressEvent {
            task_id: self.request.task_id.clone(),
            profile_id: self.request.profile_id.clone(),
            mode: self.request.mode.clone(),
            phase: phase.to_string(),
            processed_chunks: stats.processed,
            total_chunks: stats.total,
            embedded_chunks: stats.embedded,
            percent,
            eta_seconds,
            message: message.to_string(),
        };
        self.last_emit = now;
        self.last_phase = phase.to_string();
        self.service.inner.sink.emit_progress(&event);
        let mut state = self.service.inner.lock_state();
        state.latest_progress = Some(event);
        self.service.inner.condvar.notify_all();
    }
}

fn update_build_progress(
    conn: &Connection,
    task_id: &str,
    stats: &BuildStats,
    last_error: Option<&str>,
) -> Result<(), String> {
    let now = now_timestamp();
    conn.execute(
        "UPDATE rag_index_builds
         SET processed_chunks = ?1, total_chunks = ?2, embedded_chunks = ?3,
             last_error = ?4, updated_at = ?5
         WHERE id = ?6",
        params![
            stats.processed,
            stats.total,
            stats.embedded,
            last_error,
            now,
            task_id
        ],
    )
    .map_err(|e| format!("更新索引构建进度失败：{e}"))?;
    Ok(())
}

fn load_task_by_id(conn: &Connection, task_id: &str) -> Result<Option<IndexBuildTask>, String> {
    conn.query_row(
        "SELECT id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                embedded_chunks, last_error, started_at, updated_at, finished_at
         FROM rag_index_builds WHERE id = ?1",
        [task_id],
        |row| {
            Ok(IndexBuildTask {
                id: row.get(0)?,
                profile_id: row.get(1)?,
                generation: row.get(2)?,
                mode: row.get(3)?,
                status: row.get(4)?,
                processed_chunks: row.get(5)?,
                total_chunks: row.get(6)?,
                embedded_chunks: row.get(7)?,
                last_error: row.get(8)?,
                started_at: row.get(9)?,
                updated_at: row.get(10)?,
                finished_at: row.get(11)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("读取索引构建任务失败：{e}"))
}

fn cleanup_old_generations(
    conn: &Connection,
    profile_id: &str,
    active_generation: i64,
) -> Result<(), String> {
    loop {
        let deleted = conn
            .execute(
                "DELETE FROM rag_chunks WHERE id IN (
                    SELECT id FROM rag_chunks
                    WHERE profile_id = ?1 AND generation <> ?2
                    LIMIT 500
                )",
                params![profile_id, active_generation],
            )
            .map_err(|e| format!("清理旧索引代次失败：{e}"))?;
        if deleted == 0 {
            break;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SourceKind {
    Course,
    Point,
    Note,
}

impl SourceKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Course => "course",
            Self::Point => "point",
            Self::Note => "note",
        }
    }

    fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "course" => Ok(Self::Course),
            "point" => Ok(Self::Point),
            "note" => Ok(Self::Note),
            other => Err(format!("未知索引源类型：{other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceMetadata {
    note_id: Option<String>,
    knowledge_point_id: Option<String>,
    course_id: String,
}

#[derive(Debug, Clone)]
struct PlannedSource {
    kind: SourceKind,
    source_id: String,
    exists: bool,
    metadata: Option<SourceMetadata>,
    chunks: Vec<TextChunk>,
}

fn missing_source(kind: SourceKind, source_id: String) -> PlannedSource {
    PlannedSource {
        kind,
        source_id,
        exists: false,
        metadata: None,
        chunks: Vec::new(),
    }
}

fn dirty_source_rows(
    conn: &Connection,
    profile_id: &str,
) -> Result<Vec<(SourceKind, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT source_kind, source_id FROM rag_dirty_sources
             WHERE profile_id = ?1 ORDER BY created_at ASC, source_kind ASC, source_id ASC",
        )
        .map_err(|e| format!("读取脏源失败：{e}"))?;
    let rows = stmt
        .query_map([profile_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取脏源失败：{e}"))?;
    let mut result = Vec::new();
    for row in rows {
        let (kind, id) = row.map_err(|e| format!("读取脏源失败：{e}"))?;
        result.push((SourceKind::parse(&kind)?, id));
    }
    Ok(result)
}

fn plan_one_source(
    conn: &Connection,
    kind: SourceKind,
    source_id: &str,
    point_index: &point_path::PointIndex,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Option<PlannedSource>, String> {
    match kind {
        SourceKind::Note => {
            let row = conn
                .query_row(
                    "SELECT n.title, n.content, n.knowledge_point_id, k.course_id
                     FROM notes n JOIN knowledge_points k ON k.id = n.knowledge_point_id
                     WHERE n.id = ?1
                       AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
                    [source_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| format!("读取笔记失败：{e}"))?;
            let Some((title, content, knowledge_point_id, course_id)) = row else {
                return Ok(None);
            };
            let chunks = chunker::chunk_note(&title, &content, chunk_size, chunk_overlap)?;
            Ok(Some(PlannedSource {
                kind,
                source_id: source_id.to_string(),
                exists: true,
                metadata: Some(SourceMetadata {
                    note_id: Some(source_id.to_string()),
                    knowledge_point_id: Some(knowledge_point_id),
                    course_id,
                }),
                chunks,
            }))
        }
        SourceKind::Point => {
            let row = conn
                .query_row(
                    "SELECT course_id, title, description FROM knowledge_points WHERE id = ?1",
                    [source_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()
                .map_err(|e| format!("读取知识点失败：{e}"))?;
            let Some((course_id, title, description)) = row else {
                return Ok(None);
            };
            let mut titles = point_path::path_titles(point_index, Some(source_id));
            if titles.is_empty() {
                titles.push(title);
            }
            let chunks = chunker::chunk_point(&titles, &description, chunk_size, chunk_overlap)?;
            Ok(Some(PlannedSource {
                kind,
                source_id: source_id.to_string(),
                exists: true,
                metadata: Some(SourceMetadata {
                    note_id: None,
                    knowledge_point_id: Some(source_id.to_string()),
                    course_id,
                }),
                chunks,
            }))
        }
        SourceKind::Course => {
            let row = conn
                .query_row(
                    "SELECT name, description FROM courses WHERE id = ?1",
                    [source_id],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(|e| format!("读取课程失败：{e}"))?;
            let Some((name, description)) = row else {
                return Ok(None);
            };
            let chunks = chunker::chunk_course(&name, &description, chunk_size, chunk_overlap)?;
            Ok(Some(PlannedSource {
                kind,
                source_id: source_id.to_string(),
                exists: true,
                metadata: Some(SourceMetadata {
                    note_id: None,
                    knowledge_point_id: None,
                    course_id: source_id.to_string(),
                }),
                chunks,
            }))
        }
    }
}

fn plan_all_sources(
    conn: &Connection,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<PlannedSource>, String> {
    let point_index = point_path::load_point_index(conn)?;
    plan_all(conn, &point_index, chunk_size, chunk_overlap, None)
}

fn note_tag_ids(conn: &Connection, note_id: &str) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare("SELECT tag_id FROM note_tags WHERE note_id = ?1")
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let rows = stmt
        .query_map([note_id], |row| row.get::<_, String>(0))
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let mut tags = HashSet::new();
    for row in rows {
        tags.insert(row.map_err(|e| format!("读取笔记标签失败：{e}"))?);
    }
    Ok(tags)
}

fn source_allowed_by_matcher(
    conn: &Connection,
    matcher: &ScopeMatcher,
    kind: SourceKind,
    source_id: &str,
) -> Result<Option<bool>, String> {
    match kind {
        SourceKind::Course => {
            let exists: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM courses WHERE id = ?1)",
                    [source_id],
                    |row| row.get(0),
                )
                .map_err(|e| format!("读取课程失败：{e}"))?;
            if exists == 0 {
                Ok(None)
            } else {
                Ok(Some(matcher.allows_course_source(source_id)))
            }
        }
        SourceKind::Point => {
            let course_id = conn
                .query_row(
                    "SELECT course_id FROM knowledge_points WHERE id = ?1",
                    [source_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| format!("读取知识点失败：{e}"))?;
            Ok(course_id.map(|id| matcher.allows_course_source(&id)))
        }
        SourceKind::Note => {
            let course_id = conn
                .query_row(
                    "SELECT k.course_id
                     FROM notes n JOIN knowledge_points k ON k.id = n.knowledge_point_id
                     WHERE n.id = ?1
                       AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
                    [source_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| format!("读取笔记失败：{e}"))?;
            match course_id {
                None => Ok(None),
                Some(course_id) => {
                    let tags = note_tag_ids(conn, source_id)?;
                    Ok(Some(matcher.allows_note_source(&course_id, &tags)))
                }
            }
        }
    }
}

fn plan_one_source_filtered(
    conn: &Connection,
    kind: SourceKind,
    source_id: &str,
    point_index: &point_path::PointIndex,
    matcher: Option<&ScopeMatcher>,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Option<PlannedSource>, String> {
    if let Some(matcher) = matcher {
        match source_allowed_by_matcher(conn, matcher, kind, source_id)? {
            None => return Ok(None),
            Some(false) => return Ok(Some(missing_source(kind, source_id.to_string()))),
            Some(true) => {}
        }
    }
    plan_one_source(conn, kind, source_id, point_index, chunk_size, chunk_overlap)
}

fn extend_with_unseen_sources(
    conn: &Connection,
    point_index: &point_path::PointIndex,
    matcher: Option<&ScopeMatcher>,
    chunk_size: usize,
    chunk_overlap: usize,
    sources: &mut Vec<PlannedSource>,
    mut candidates: Vec<(SourceKind, String)>,
) -> Result<(), String> {
    let mut seen: HashSet<(SourceKind, String)> = sources
        .iter()
        .map(|source| (source.kind, source.source_id.clone()))
        .collect();
    for (kind, source_id) in candidates.drain(..) {
        if !seen.insert((kind, source_id.clone())) {
            continue;
        }
        match plan_one_source_filtered(
            conn,
            kind,
            &source_id,
            point_index,
            matcher,
            chunk_size,
            chunk_overlap,
        )? {
            Some(source) => sources.push(source),
            None => sources.push(missing_source(kind, source_id)),
        }
    }
    Ok(())
}

fn plan_cloud_full_sources(
    conn: &Connection,
    profile: &crate::models::rag::EmbeddingProfile,
    generation: i64,
    matcher: Option<&ScopeMatcher>,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<PlannedSource>, String> {
    let point_index = point_path::load_point_index(conn)?;
    let mut sources = plan_all(
        conn,
        &point_index,
        chunk_size,
        chunk_overlap,
        matcher,
    )?;
    let candidates = indexed_source_rows(conn, &profile.id, generation)?;
    extend_with_unseen_sources(
        conn,
        &point_index,
        matcher,
        chunk_size,
        chunk_overlap,
        &mut sources,
        candidates,
    )?;
    Ok(sources)
}

fn indexed_source_rows(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
) -> Result<Vec<(SourceKind, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT DISTINCT source_kind, source_id FROM rag_chunks
             WHERE profile_id = ?1 AND generation = ?2
             ORDER BY source_kind ASC, source_id ASC",
        )
        .map_err(|e| format!("读取已索引源失败：{e}"))?;
    let rows = stmt
        .query_map(params![profile_id, generation], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取已索引源失败：{e}"))?;
    let mut result = Vec::new();
    for row in rows {
        let (kind, id) = row.map_err(|e| format!("读取已索引源失败：{e}"))?;
        result.push((SourceKind::parse(&kind)?, id));
    }
    Ok(result)
}

fn plan_incremental_sources(
    conn: &Connection,
    profile: &crate::models::rag::EmbeddingProfile,
    generation: i64,
    full_scan: bool,
    matcher: Option<&ScopeMatcher>,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<PlannedSource>, String> {
    let point_index = point_path::load_point_index(conn)?;
    if full_scan {
        let mut sources = plan_all(
            conn,
            &point_index,
            chunk_size,
            chunk_overlap,
            matcher,
        )?;
        let mut candidates = dirty_source_rows(conn, &profile.id)?;
        candidates.extend(indexed_source_rows(conn, &profile.id, generation)?);
        extend_with_unseen_sources(
            conn,
            &point_index,
            matcher,
            chunk_size,
            chunk_overlap,
            &mut sources,
            candidates,
        )?;
        Ok(sources)
    } else {
        let mut sources = Vec::new();
        for (kind, source_id) in dirty_source_rows(conn, &profile.id)? {
            match plan_one_source_filtered(
                conn,
                kind,
                &source_id,
                &point_index,
                matcher,
                chunk_size,
                chunk_overlap,
            )? {
                Some(source) => sources.push(source),
                None => sources.push(missing_source(kind, source_id)),
            }
        }
        Ok(sources)
    }
}

fn plan_all(
    conn: &Connection,
    point_index: &point_path::PointIndex,
    chunk_size: usize,
    chunk_overlap: usize,
    matcher: Option<&ScopeMatcher>,
) -> Result<Vec<PlannedSource>, String> {
    let mut sources = Vec::new();

    let mut stmt = conn
        .prepare(
            "SELECT id, name, description FROM courses ORDER BY created_at ASC, id ASC",
        )
        .map_err(|e| format!("读取课程列表失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| format!("读取课程列表失败：{e}"))?;
    let mut courses = Vec::new();
    for row in rows {
        courses.push(row.map_err(|e| format!("读取课程列表失败：{e}"))?);
    }
    drop(stmt);
    for (id, name, description) in courses {
        if matcher.is_some_and(|matcher| !matcher.allows_course_source(&id)) {
            continue;
        }
        let chunks = chunker::chunk_course(&name, &description, chunk_size, chunk_overlap)?;
        sources.push(PlannedSource {
            kind: SourceKind::Course,
            source_id: id.clone(),
            exists: true,
            metadata: Some(SourceMetadata {
                note_id: None,
                knowledge_point_id: None,
                course_id: id,
            }),
            chunks,
        });
    }

    let mut stmt = conn
        .prepare(
            "SELECT id, course_id, title, description FROM knowledge_points
             ORDER BY created_at ASC, id ASC",
        )
        .map_err(|e| format!("读取知识点列表失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|e| format!("读取知识点列表失败：{e}"))?;
    let mut points = Vec::new();
    for row in rows {
        points.push(row.map_err(|e| format!("读取知识点列表失败：{e}"))?);
    }
    drop(stmt);
    for (id, course_id, title, description) in points {
        if matcher.is_some_and(|matcher| !matcher.allows_course_source(&course_id)) {
            continue;
        }
        let mut titles = point_path::path_titles(point_index, Some(&id));
        if titles.is_empty() {
            titles.push(title);
        }
        let chunks = chunker::chunk_point(&titles, &description, chunk_size, chunk_overlap)?;
        sources.push(PlannedSource {
            kind: SourceKind::Point,
            source_id: id.clone(),
            exists: true,
            metadata: Some(SourceMetadata {
                note_id: None,
                knowledge_point_id: Some(id),
                course_id,
            }),
            chunks,
        });
    }

    let mut stmt = conn
        .prepare(
            "SELECT n.id, n.title, n.content, n.knowledge_point_id, k.course_id
             FROM notes n JOIN knowledge_points k ON k.id = n.knowledge_point_id
             WHERE NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
             ORDER BY n.created_at ASC, n.id ASC",
        )
        .map_err(|e| format!("读取笔记列表失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| format!("读取笔记列表失败：{e}"))?;
    let mut notes = Vec::new();
    for row in rows {
        notes.push(row.map_err(|e| format!("读取笔记列表失败：{e}"))?);
    }
    drop(stmt);
    for (id, title, content, knowledge_point_id, course_id) in notes {
        if let Some(matcher) = matcher {
            let tags = note_tag_ids(conn, &id)?;
            if !matcher.allows_note_source(&course_id, &tags) {
                continue;
            }
        }
        let chunks = chunker::chunk_note(&title, &content, chunk_size, chunk_overlap)?;
        sources.push(PlannedSource {
            kind: SourceKind::Note,
            source_id: id.clone(),
            exists: true,
            metadata: Some(SourceMetadata {
                note_id: Some(id),
                knowledge_point_id: Some(knowledge_point_id),
                course_id,
            }),
            chunks,
        });
    }

    Ok(sources)
}

struct ExistingChunk {
    chunk_index: i64,
    heading: String,
    content: String,
    content_hash: String,
    token_count: i64,
    note_id: Option<String>,
    knowledge_point_id: Option<String>,
    course_id: Option<String>,
    embedding: Vec<u8>,
}

struct PlannedChunk {
    chunk: TextChunk,
    embedding: Option<Vec<u8>>,
}

struct SourceWork {
    kind: SourceKind,
    source_id: String,
    exists: bool,
    metadata: Option<SourceMetadata>,
    chunks: Vec<PlannedChunk>,
    skip_write: bool,
    written: bool,
}

struct EmbedJob {
    work_index: usize,
    chunk_index: usize,
    text: String,
}

fn load_existing_chunks(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
    kind: SourceKind,
    source_id: &str,
) -> Result<Vec<ExistingChunk>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT chunk_index, heading, content, content_hash, token_count,
                    note_id, knowledge_point_id, course_id, embedding
             FROM rag_chunks
             WHERE profile_id = ?1 AND generation = ?2 AND source_kind = ?3 AND source_id = ?4
             ORDER BY chunk_index ASC",
        )
        .map_err(|e| format!("读取已有索引块失败：{e}"))?;
    let rows = stmt
        .query_map(
            params![profile_id, generation, kind.as_str(), source_id],
            |row| {
                Ok(ExistingChunk {
                    chunk_index: row.get(0)?,
                    heading: row.get(1)?,
                    content: row.get(2)?,
                    content_hash: row.get(3)?,
                    token_count: row.get(4)?,
                    note_id: row.get(5)?,
                    knowledge_point_id: row.get(6)?,
                    course_id: row.get(7)?,
                    embedding: row.get(8)?,
                })
            },
        )
        .map_err(|e| format!("读取已有索引块失败：{e}"))?;
    let mut existing = Vec::new();
    for row in rows {
        existing.push(row.map_err(|e| format!("读取已有索引块失败：{e}"))?);
    }
    Ok(existing)
}

fn existing_matches(
    existing: &ExistingChunk,
    index: usize,
    chunk: &TextChunk,
    metadata: &SourceMetadata,
    dim_bytes: usize,
) -> bool {
    existing.chunk_index == index as i64
        && existing.heading == chunk.heading
        && existing.content == chunk.content
        && existing.content_hash == chunk.content_hash
        && existing.token_count == chunk.token_count as i64
        && existing.note_id.as_deref() == metadata.note_id.as_deref()
        && existing.knowledge_point_id.as_deref() == metadata.knowledge_point_id.as_deref()
        && existing.course_id.as_deref() == Some(metadata.course_id.as_str())
        && existing.embedding.len() == dim_bytes
}

fn prepare_source_work(
    conn: &Connection,
    profile_id: &str,
    generation: i64,
    source: PlannedSource,
    dim_bytes: usize,
) -> Result<SourceWork, String> {
    let existing = load_existing_chunks(
        conn,
        profile_id,
        generation,
        source.kind,
        &source.source_id,
    )?;
    let mut hash_blobs: HashMap<String, Vec<u8>> = HashMap::new();
    for chunk in &existing {
        if chunk.embedding.len() == dim_bytes {
            hash_blobs
                .entry(chunk.content_hash.clone())
                .or_insert_with(|| chunk.embedding.clone());
        }
    }
    let mut skip_write = false;
    let mut planned_chunks = Vec::new();
    if let Some(metadata) = &source.metadata {
        if source.exists {
            skip_write = existing.len() == source.chunks.len()
                && existing.iter().zip(source.chunks.iter()).enumerate().all(
                    |(index, (existing_chunk, chunk))| {
                        existing_matches(existing_chunk, index, chunk, metadata, dim_bytes)
                    },
                );
        }
    } else {
        skip_write = existing.is_empty();
    }
    if source.exists {
        for chunk in &source.chunks {
            let reusable = hash_blobs
                .get(&chunk.content_hash)
                .filter(|blob| blob.len() == dim_bytes)
                .cloned();
            planned_chunks.push(PlannedChunk {
                chunk: chunk.clone(),
                embedding: reusable,
            });
        }
    }
    Ok(SourceWork {
        kind: source.kind,
        source_id: source.source_id,
        exists: source.exists,
        metadata: source.metadata,
        chunks: planned_chunks,
        skip_write,
        written: false,
    })
}

fn write_source(
    conn: &mut Connection,
    profile_id: &str,
    generation: i64,
    work: &SourceWork,
    dim_bytes: usize,
) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("写入索引块失败：{e}"))?;
    let exists: bool = match work.kind {
        SourceKind::Course => tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM courses WHERE id = ?1)",
                [&work.source_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value != 0),
        SourceKind::Point => tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM knowledge_points WHERE id = ?1)",
                [&work.source_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value != 0),
        SourceKind::Note => tx
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM notes n
                    WHERE n.id = ?1
                      AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
                )",
                [&work.source_id],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value != 0),
    }
    .map_err(|e| format!("检查索引源是否存在失败：{e}"))?;

    tx.execute(
        "DELETE FROM rag_chunks
         WHERE profile_id = ?1 AND generation = ?2 AND source_kind = ?3 AND source_id = ?4",
        params![
            profile_id,
            generation,
            work.kind.as_str(),
            work.source_id
        ],
    )
    .map_err(|e| format!("写入索引块失败：{e}"))?;

    if exists && work.exists {
        let metadata = work
            .metadata
            .as_ref()
            .ok_or_else(|| validation_error("索引源缺少元数据"))?;
        let now = now_timestamp();
        for (index, planned_chunk) in work.chunks.iter().enumerate() {
            let blob = planned_chunk
                .embedding
                .as_ref()
                .ok_or_else(|| "EMBEDDING_FAILED: 索引块缺少向量数据".to_string())?;
            if blob.len() != dim_bytes {
                return Err(format!(
                    "EMBEDDING_DIM_MISMATCH: 向量字节长度 {} 与配置维度不一致",
                    blob.len()
                ));
            }
            let chunk = &planned_chunk.chunk;
            let chunk_index = i64::try_from(index)
                .map_err(|_| validation_error("索引块序号超出范围"))?;
            let token_count = i64::try_from(chunk.token_count)
                .map_err(|_| validation_error("索引块长度超出范围"))?;
            tx.execute(
                "INSERT INTO rag_chunks
                    (id, profile_id, generation, source_kind, source_id, note_id,
                     knowledge_point_id, course_id, chunk_index, heading, content,
                     content_hash, embedding, token_count, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                params![
                    Uuid::new_v4().to_string(),
                    profile_id,
                    generation,
                    work.kind.as_str(),
                    work.source_id,
                    metadata.note_id,
                    metadata.knowledge_point_id,
                    metadata.course_id,
                    chunk_index,
                    chunk.heading,
                    chunk.content,
                    chunk.content_hash,
                    blob,
                    token_count,
                    now
                ],
            )
            .map_err(|e| format!("写入索引块失败：{e}"))?;
        }
    }

    tx.commit()
        .map_err(|e| format!("提交索引块写入失败：{e}"))?;
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::rag::{
        CreateEmbeddingProfileInput, EmbeddingProfile, IndexBuildStartResult,
        RagIndexStatus, UpsertInferenceProviderInput,
    };
    use crate::rag::cloud_embedding::{CloudTransportError, ScriptedCloudHttpTransport};
    use crate::rag::credentials::MemoryCredentialStore;
    use crate::rag::embedding::{
        EmbeddingEngine, MockEmbeddingEngine, MockPauseGate, SharedEmbeddingEngine,
    };
    use crate::rag::profiles::create_embedding_profile;
    use crate::rag::providers;
    use crate::rag::settings::update_backend_settings;
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-indexer-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&path).expect("创建临时目录失败");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct SharedMock {
        model_id: String,
        dimension: usize,
        inner: Arc<Mutex<MockEmbeddingEngine>>,
    }

    impl EmbeddingEngine for SharedMock {
        fn model_id(&self) -> &str {
            &self.model_id
        }

        fn dimension(&self) -> usize {
            self.dimension
        }

        fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            self.inner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .embed_batch(texts)
        }

        fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
            self.inner
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .embed_query(query)
        }
    }

    fn wrap_mock(
        engine: MockEmbeddingEngine,
    ) -> (SharedEmbeddingEngine, Arc<Mutex<MockEmbeddingEngine>>) {
        let model_id = engine.model_id().to_string();
        let dimension = engine.dimension();
        let shared = Arc::new(Mutex::new(engine));
        let handle = Arc::clone(&shared);
        let wrapped: SharedEmbeddingEngine = Arc::new(Mutex::new(Box::new(SharedMock {
            model_id,
            dimension,
            inner: shared,
        })));
        (wrapped, handle)
    }

    fn open_test_conn(path: &Path) -> Connection {
        let conn = crate::db::open_connection(path).expect("打开测试数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn create_profile(conn: &mut Connection, label: &str, model: &str) -> EmbeddingProfile {
        let view = create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: label.to_string(),
                provider_id: None,
                model: Some(model.to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(512),
        )
        .expect("创建索引配置失败");
        view.profile
    }

    fn seed_sample(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '课程简介', '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '线性表定义', '2026-01-01T00:00:02Z', '2026-01-01T00:00:02Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '链表正文', '2026-01-01T00:00:03Z', '2026-01-01T00:00:03Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    fn registry_with_missing_model(dir: &Path) -> Arc<EmbeddingEngineRegistry> {
        Arc::new(EmbeddingEngineRegistry::with_env_override(
            Some(dir.join("missing-model")),
            None,
            None,
        ))
    }

    fn register_shared(
        registry: &EmbeddingEngineRegistry,
        profile: &EmbeddingProfile,
        engine: MockEmbeddingEngine,
    ) -> Arc<Mutex<MockEmbeddingEngine>> {
        let (wrapped, handle) = wrap_mock(engine);
        registry
            .register_engine(profile, wrapped)
            .expect("注册 Mock 引擎失败");
        handle
    }

    fn make_service(
        db_path: &Path,
        registry: Arc<EmbeddingEngineRegistry>,
        sink: Arc<RecordingEventSink>,
    ) -> IndexService {
        let path = db_path.to_path_buf();
        let opener: DbOpener = Arc::new(move || {
            crate::db::open_connection(&path).map_err(|e| format!("打开测试数据库失败：{e}"))
        });
        IndexService::with_opener(opener, registry, sink, Duration::ZERO)
            .expect("启动索引服务失败")
    }

    struct Harness {
        _dir: TempDir,
        db_path: PathBuf,
        registry: Arc<EmbeddingEngineRegistry>,
        sink: Arc<RecordingEventSink>,
        service: IndexService,
        profile: EmbeddingProfile,
        mock: Arc<Mutex<MockEmbeddingEngine>>,
    }

    impl Harness {
        fn new(batch_size: i64) -> Self {
            let dir = TempDir::new();
            let db_path = dir.path().join("test.db");
            let mut conn = open_test_conn(&db_path);
            seed_sample(&conn);
            update_backend_settings(
                &mut conn,
                &json!({ "index": { "batch_size": batch_size } }),
            )
            .expect("设置批大小失败");
            let profile = create_profile(&mut conn, "测试索引", "mock-local");
            drop(conn);

            let registry = registry_with_missing_model(dir.path());
            let sink = Arc::new(RecordingEventSink::new());
            let mock = register_shared(
                &registry,
                &profile,
                MockEmbeddingEngine::new("mock-local", 512),
            );
            let service = make_service(&db_path, Arc::clone(&registry), Arc::clone(&sink));
            Self {
                _dir: dir,
                db_path,
                registry,
                sink,
                service,
                profile,
                mock,
            }
        }

        fn open(&self) -> Connection {
            open_test_conn(&self.db_path)
        }

        fn use_mock(&self, engine: MockEmbeddingEngine) -> Arc<Mutex<MockEmbeddingEngine>> {
            register_shared(&self.registry, &self.profile, engine)
        }

        fn start_full_ready(&self) -> IndexBuildStartResult {
            let result = self
                .service
                .start_index_build(&self.profile.id, "full")
                .expect("启动全量构建失败");
            assert!(
                self.service.wait_until_idle(Duration::from_secs(10)),
                "等待全量构建完成超时"
            );
            result
        }

        fn status(&self, conn: &Connection) -> RagIndexStatus {
            require_profile_record(conn, &self.profile.id)
                .expect("读取索引配置失败")
                .status
        }
    }

    impl Drop for Harness {
        fn drop(&mut self) {
            self.service.shutdown();
        }
    }

    fn batch_calls(mock: &Arc<Mutex<MockEmbeddingEngine>>) -> usize {
        mock.lock()
            .unwrap_or_else(|error| error.into_inner())
            .batch_call_count()
    }

    fn recorded_texts(mock: &Arc<Mutex<MockEmbeddingEngine>>) -> Vec<String> {
        mock.lock()
            .unwrap_or_else(|error| error.into_inner())
            .recorded_texts()
            .to_vec()
    }

    fn set_note_content(conn: &Connection, content: &str) {
        conn.execute(
            "UPDATE notes SET content = ?1, updated_at = '2026-01-02T00:00:00Z' WHERE id = 'n1'",
            [content],
        )
        .expect("更新笔记失败");
    }

    #[test]
    fn full_build_switches_generation_and_emits_events() {
        let h = Harness::new(2);
        let result = h.start_full_ready();
        assert_eq!(result.generation, 1);
        assert_eq!(result.profile_id, h.profile.id);

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        assert!(status.last_error.is_none());
        assert!(status.last_indexed_at.is_some());

        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(h.profile.id.as_str())
        );
        assert_eq!(settings.embedding.mode, "local");

        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "succeeded");
        assert_eq!(task.mode, "full");
        assert_eq!(task.generation, 1);
        assert_eq!(task.processed_chunks, 3);
        assert_eq!(task.total_chunks, 3);
        assert_eq!(task.embedded_chunks, 3);
        assert!(task.finished_at.is_some());

        let note_row: (String, String, String, String, i64) = conn
            .query_row(
                "SELECT note_id, knowledge_point_id, course_id, heading, LENGTH(embedding)
                 FROM rag_chunks WHERE profile_id = ?1 AND generation = 1 AND source_kind = 'note'",
                [&h.profile.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .expect("读取笔记块失败");
        assert_eq!(note_row.0, "n1");
        assert_eq!(note_row.1, "kp1");
        assert_eq!(note_row.2, "c1");
        assert_eq!(note_row.3, "链表笔记");
        assert_eq!(note_row.4, 512 * 4);

        let chunk_count = count_chunks(&conn, &h.profile.id, 1).expect("统计块失败");
        assert_eq!(chunk_count, 3);
        assert_eq!(batch_calls(&h.mock), 2, "3 个块按 batch_size=2 应分两批嵌入");
        assert_eq!(recorded_texts(&h.mock).len(), 3);

        let finished = h.sink.finished_events();
        assert_eq!(finished.len(), 1);
        let event = &finished[0];
        assert_eq!(event.outcome, "success");
        assert_eq!(event.status, "ready");
        assert_eq!(event.mode, "full");
        assert_eq!(event.chunk_count, 3);
        assert_eq!(
            event.active_profile_id.as_deref(),
            Some(h.profile.id.as_str())
        );
        assert!(event.error_code.is_none());

        let progress = h.sink.progress_events();
        let phases: HashSet<&str> = progress.iter().map(|event| event.phase.as_str()).collect();
        for expected in ["planning", "embedding", "writing", "finalizing"] {
            assert!(phases.contains(expected), "缺少进度阶段 {expected}");
        }
        assert!(progress.iter().any(|event| event.eta_seconds.is_some()));
        let last = progress.last().expect("应有进度事件");
        assert_eq!(last.phase, "finalizing");
        assert_eq!(last.processed_chunks, 3);
        assert_eq!(last.total_chunks, 3);
        assert_eq!(last.percent, 100.0);
        assert!(last.eta_seconds.is_none());
    }

    #[test]
    fn switching_keeps_old_generation_queryable_and_cleans_old_generations() {
        let h = Harness::new(2);
        h.start_full_ready();

        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        let mock2 = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );

        let conn = h.open();
        set_note_content(&conn, "链表正文已更新");
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动重建立失败");
        assert_eq!(result.generation, 2);
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        let record = require_profile_record(&conn, &h.profile.id)
            .expect("读取配置失败");
        let active = active_profile_id_from_settings(&conn).expect("读取生效配置失败");
        assert_eq!(record.status.status, "building");
        assert_eq!(record.status.active_generation, 1);
        assert_eq!(record.status.building_generation, Some(2));
        assert!(
            crate::rag::profiles::compute_is_queryable(&conn, &record, active.as_deref())
                .expect("判断可查询失败"),
            "切换期间旧代次应继续可查询"
        );
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 3);

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 2);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 0);
        assert_eq!(count_chunks(&conn, &h.profile.id, 2).expect("统计新代失败"), 3);
        let content: String = conn
            .query_row(
                "SELECT content FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 2 AND source_kind = 'note'",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("读取新笔记块失败");
        assert_eq!(content, "链表正文已更新");
        let finished = h.sink.finished_events();
        assert_eq!(finished.len(), 2);
        let last = finished.last().expect("应有完成事件");
        assert_eq!(last.outcome, "success");
        assert_eq!(last.status, "ready");
        assert_eq!(last.chunk_count, 3);
        assert_eq!(
            last.active_profile_id.as_deref(),
            Some(h.profile.id.as_str())
        );
        assert_eq!(batch_calls(&mock2), 2);
    }

    #[test]
    fn failed_full_build_without_previous_generation_sets_error() {
        let h = Harness::new(1);
        let failing = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_failure_on_batch_call(2),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "error");
        assert_eq!(status.active_generation, 0);
        assert_eq!(status.building_generation, Some(1));
        assert_eq!(status.chunk_count, 0);
        let last_error = status.last_error.unwrap_or_default();
        assert!(last_error.contains("EMBEDDING_FAILED"), "{last_error}");
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"), 1);
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id,
            None
        );

        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "failed");
        assert!(
            task.last_error
                .unwrap_or_default()
                .contains("EMBEDDING_FAILED")
        );

        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "failed");
        assert_eq!(event.status, "error");
        assert_eq!(event.error_code.as_deref(), Some("EMBEDDING_FAILED"));
        assert_eq!(event.active_profile_id, None);
        assert_eq!(event.chunk_count, 0);
        assert_eq!(batch_calls(&failing), 2);
    }

    #[test]
    fn resume_skips_existing_chunks_and_embeds_only_missing() {
        let h = Harness::new(1);
        let failing = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_failure_on_batch_call(2),
        );
        let failed_task = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动全量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        assert_eq!(batch_calls(&failing), 2);

        let conn = h.open();
        assert_eq!(
            count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"),
            1
        );
        drop(conn);

        let resumed_mock = h.use_mock(MockEmbeddingEngine::new("mock-local", 512));
        let resume_result = h
            .service
            .start_index_build(&h.profile.id, "resume")
            .expect("启动续建失败");
        assert_eq!(resume_result.generation, 1);
        assert!(resume_result.task_id != failed_task.task_id);
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"), 3);

        let failed = load_task_by_id(&conn, &failed_task.task_id)
            .expect("读取失败任务失败")
            .expect("任务应存在");
        assert_eq!(failed.status, "failed");
        let succeeded = load_task_by_id(&conn, &resume_result.task_id)
            .expect("读取续建任务失败")
            .expect("任务应存在");
        assert_eq!(succeeded.status, "succeeded");
        assert_eq!(succeeded.mode, "resume");
        assert_eq!(succeeded.generation, 1);
        assert_eq!(succeeded.processed_chunks, 3);
        assert_eq!(succeeded.embedded_chunks, 2);

        assert_eq!(batch_calls(&resumed_mock), 2, "已有块不应重复嵌入");
        let texts = recorded_texts(&resumed_mock);
        assert_eq!(texts.len(), 2);
        assert!(
            !texts.iter().any(|text| text == "数据结构\n\n课程简介"),
            "已写好的课程块不应再次嵌入：{texts:?}"
        );
    }

    #[test]
    fn failed_rebuild_with_previous_generation_keeps_old_generation_stale() {
        let h = Harness::new(2);
        h.start_full_ready();
        let failing = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_failure_on_batch_call(1),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动重建立失败");
        assert_eq!(result.generation, 2);
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, Some(2));
        assert_eq!(status.chunk_count, 3);
        assert!(
            status
                .last_error
                .unwrap_or_default()
                .contains("EMBEDDING_FAILED")
        );
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 3);
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .as_deref(),
            Some(h.profile.id.as_str())
        );

        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "failed");
        assert_eq!(event.status, "stale");
        assert_eq!(event.error_code.as_deref(), Some("EMBEDDING_FAILED"));
        assert_eq!(
            event.active_profile_id.as_deref(),
            Some(h.profile.id.as_str())
        );
        assert_eq!(event.chunk_count, 3);
        assert_eq!(batch_calls(&failing), 1);
    }

    #[test]
    fn cancelled_build_without_previous_generation_sets_partial() {
        let h = Harness::new(1);
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        let mock = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let cancelled = h
            .service
            .cancel_index_build(Some(&result.task_id))
            .expect("取消任务失败");
        assert_eq!(cancelled.status, "running");

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "partial");
        assert_eq!(status.active_generation, 0);
        assert_eq!(status.building_generation, Some(1));
        assert_eq!(status.chunk_count, 0);
        assert_eq!(status.last_error.as_deref(), Some("构建已取消，可继续构建"));
        assert_eq!(
            count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"),
            1
        );

        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "cancelled");

        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "cancelled");
        assert_eq!(event.status, "partial");
        assert!(event.error_code.is_none());
        assert_eq!(event.active_profile_id, None);
        assert_eq!(batch_calls(&mock), 1);
    }

    #[test]
    fn cancelled_rebuild_keeps_previous_generation_serving() {
        let h = Harness::new(1);
        h.start_full_ready();
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动重建立失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));
        h.service.cancel_index_build(None).expect("取消任务失败");
        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, Some(result.generation));
        assert_eq!(status.chunk_count, 3);
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 3);
        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "cancelled");
        assert_eq!(event.status, "stale");
        assert_eq!(
            event.active_profile_id.as_deref(),
            Some(h.profile.id.as_str())
        );
    }

    #[test]
    fn failed_incremental_keeps_stale_and_preserves_dirty_sources() {
        let h = Harness::new(2);
        h.start_full_ready();
        let conn = h.open();
        set_note_content(&conn, "增量失败测试内容");
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', ?2)",
            params![h.profile.id, now_timestamp()],
        )
        .expect("写入脏源失败");
        conn.execute(
            "UPDATE rag_index_status SET status = 'stale' WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("更新状态失败");
        drop(conn);

        h.use_mock(MockEmbeddingEngine::new("mock-local", 512).with_failure_on_batch_call(1));
        let result = h
            .service
            .start_index_build(&h.profile.id, "incremental")
            .expect("启动增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        assert!(
            status
                .last_error
                .unwrap_or_default()
                .contains("EMBEDDING_FAILED")
        );
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"), 3);
        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计脏源失败");
        assert_eq!(dirty, 1, "失败的增量不应清掉脏源");
        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "failed");
        assert_eq!(task.mode, "incremental");

        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "failed");
        assert_eq!(event.status, "stale");
        assert_eq!(event.error_code.as_deref(), Some("EMBEDDING_FAILED"));
    }

    #[test]
    fn build_start_enforces_single_worker_and_mode_rules() {
        let h = Harness::new(2);
        let mut conn = h.open();
        let missing_profile = create_profile(&mut conn, "缺失模型", "missing-model");
        drop(conn);

        let missing_err = h
            .service
            .start_index_build(&missing_profile.id, "full")
            .expect_err("缺失模型应拒绝");
        assert!(missing_err.starts_with("MODEL_NOT_FOUND: "), "{missing_err}");

        let resume_err = h
            .service
            .start_index_build(&h.profile.id, "resume")
            .expect_err("没有可续建代次应拒绝");
        assert!(
            resume_err.starts_with("INDEX_NOT_RESUMABLE: "),
            "{resume_err}"
        );

        let incr_err = h
            .service
            .start_index_build(&h.profile.id, "incremental")
            .expect_err("未构建配置不能增量");
        assert!(incr_err.starts_with("INDEX_NOT_READY: "), "{incr_err}");

        let mode_err = h
            .service
            .start_index_build(&h.profile.id, "rebuild")
            .expect_err("未知模式应拒绝");
        assert!(mode_err.starts_with("VALIDATION_FAILED: "), "{mode_err}");

        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));
        let busy_err = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect_err("构建中应互斥");
        assert!(
            busy_err.starts_with("INDEX_BUILD_IN_PROGRESS: "),
            "{busy_err}"
        );
        assert!(h.service.is_busy());

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        assert_eq!(
            load_task_by_id(&h.open(), &result.task_id)
                .expect("读取任务失败")
                .expect("任务应存在")
                .status,
            "succeeded"
        );

        let conn = h.open();
        conn.execute(
            "UPDATE rag_index_status
             SET status = 'stale', building_generation = 2, active_generation = 1
             WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("构造待续建状态失败");
        let incremental_err = h
            .service
            .start_index_build(&h.profile.id, "incremental")
            .expect_err("存在 building_generation 时不能增量");
        assert!(
            incremental_err.starts_with("INDEX_BUILD_IN_PROGRESS: "),
            "{incremental_err}"
        );
    }

    #[test]
    fn embedding_runs_outside_write_transaction() {
        let h = Harness::new(1);
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        h.service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let start = Instant::now();
        let conn = h.open();
        conn.execute(
            "UPDATE notes SET content = '嵌入期间外部写入' WHERE id = 'n1'",
            [],
        )
        .expect("嵌入阻塞期间另一连接应可写入");
        assert!(start.elapsed() < Duration::from_secs(2));

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let status = h.status(&h.open());
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 3);
    }

    #[test]
    fn new_dirty_sources_after_planning_are_not_cleared() {
        let h = Harness::new(2);
        let mut conn = h.open();
        update_backend_settings(&mut conn, &json!({ "embedding": { "auto_update": false } }))
            .expect("关闭自动更新失败");
        drop(conn);

        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        h.service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', ?2)",
            params![h.profile.id, now_timestamp()],
        )
        .expect("写入规划后脏源失败");
        drop(conn);

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计脏源失败");
        assert_eq!(dirty, 1, "规划后产生的脏源不应被误清");
        let builds: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_index_builds WHERE profile_id = ?1",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计构建失败");
        assert_eq!(builds, 1, "关闭自动更新后不应排队下一次增量");
    }

    #[test]
    fn new_dirty_sources_after_planning_trigger_auto_incremental_when_enabled() {
        let h = Harness::new(1);
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        let mock = h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        h.service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        set_note_content(&conn, "规划后更新的笔记正文");
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', ?2)",
            params![h.profile.id, now_timestamp()],
        )
        .expect("写入规划后脏源失败");
        drop(conn);

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 3);
        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计脏源失败");
        assert_eq!(dirty, 0);
        let builds: Vec<(String, String)> = conn
            .prepare(
                "SELECT mode, status FROM rag_index_builds
                 WHERE profile_id = ?1 ORDER BY started_at, id",
            )
            .expect("准备查询失败")
            .query_map([&h.profile.id], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("查询构建失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集构建失败");
        assert_eq!(builds.len(), 2, "应自动排队一次增量：{builds:?}");
        assert_eq!(
            builds[0],
            ("full".to_string(), "succeeded".to_string())
        );
        assert_eq!(
            builds[1],
            ("incremental".to_string(), "succeeded".to_string())
        );
        let content: String = conn
            .query_row(
                "SELECT content FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 1 AND source_kind = 'note'",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("读取笔记块失败");
        assert_eq!(content, "规划后更新的笔记正文");
        // 全量 3 块（batch_size=1）+ 增量 1 块
        assert_eq!(batch_calls(&mock), 4);
    }

    #[test]
    fn source_deleted_during_build_is_skipped_without_failing() {
        let h = Harness::new(2);
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        conn.execute("DELETE FROM notes WHERE id = 'n1'", [])
            .expect("删除笔记失败");
        drop(conn);

        gate.resume();
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.chunk_count, 2);
        let note_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 1 AND source_kind = 'note'",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计笔记块失败");
        assert_eq!(note_chunks, 0, "已删除源不应写入目标代次");
        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "succeeded");
        assert_eq!(task.total_chunks, 3);
        assert_eq!(task.processed_chunks, 3);
        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "success");
        assert_eq!(event.chunk_count, 2);
    }

    #[test]
    fn incremental_skips_unchanged_reuses_metadata_and_full_scan_adds_sources() {
        let h = Harness::new(2);
        h.start_full_ready();

        // Step A：仅标脏但内容未变化，增量不应调用嵌入
        let conn = h.open();
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', ?2)",
            params![h.profile.id, now_timestamp()],
        )
        .expect("写入脏源失败");
        conn.execute(
            "UPDATE rag_index_status SET status = 'stale' WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("更新状态失败");
        drop(conn);

        let incremental_mock = h.use_mock(MockEmbeddingEngine::new("mock-local", 512));
        h.service
            .start_index_build(&h.profile.id, "incremental")
            .expect("启动增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        assert_eq!(batch_calls(&incremental_mock), 0, "内容未变化不应重新嵌入");
        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 3);
        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources WHERE profile_id = ?1",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计脏源失败");
        assert_eq!(dirty, 0);

        // Step B：只改变课程归属元数据，哈希不变应复用旧向量
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '操作系统', '操作系统简介', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z');
            UPDATE knowledge_points SET course_id = 'c2' WHERE id = 'kp1';
            ",
        )
        .expect("迁移知识点课程失败");
        let now = now_timestamp();
        for (kind, source_id) in [("point", "kp1"), ("note", "n1")] {
            conn.execute(
                "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(profile_id, source_kind, source_id)
                 DO UPDATE SET created_at = excluded.created_at",
                params![h.profile.id, kind, source_id, now],
            )
            .expect("写入迁移脏源失败");
        }
        conn.execute(
            "UPDATE rag_index_status SET status = 'stale' WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("更新状态失败");
        drop(conn);

        h.service
            .start_index_build(&h.profile.id, "incremental")
            .expect("启动增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        assert_eq!(batch_calls(&incremental_mock), 0, "仅元数据变化应复用旧向量");
        let conn = h.open();
        let (point_course, note_course): (String, String) = conn
            .query_row(
                "SELECT
                    (SELECT course_id FROM rag_chunks WHERE profile_id = ?1 AND source_kind = 'point' AND source_id = 'kp1'),
                    (SELECT course_id FROM rag_chunks WHERE profile_id = ?1 AND source_kind = 'note' AND source_id = 'n1')",
                [&h.profile.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取块元数据失败");
        assert_eq!(point_course, "c2");
        assert_eq!(note_course, "c2");
        assert_eq!(h.status(&conn).status, "ready");

        // Step C：full_scan 对账，发现规划外的 c2/c3 课程源并补齐
        conn.execute(
            "INSERT INTO courses (id, name, description, created_at, updated_at)
             VALUES ('c3', '计算机网络', '网络简介', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z')",
            [],
        )
        .expect("写入新课程失败");
        drop(conn);

        h.service
            .start_index_build_with_options(&h.profile.id, "incremental", true)
            .expect("启动全量对账失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 5);
        assert_eq!(
            batch_calls(&incremental_mock),
            1,
            "仅新增 2 个课程块需要一批嵌入"
        );
        let texts = recorded_texts(&incremental_mock);
        assert_eq!(texts.len(), 2);
        assert!(texts.iter().any(|text| text.contains("操作系统")));
        assert!(texts.iter().any(|text| text.contains("计算机网络")));
    }

    #[test]
    fn startup_recovery_marks_interrupted_build_partial_and_resumes() {
        let h = Harness::new(1);
        let conn = h.open();
        // 模拟崩溃前已写入 1 个块、处于 building 且任务 running
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id, knowledge_point_id,
                 course_id, chunk_index, heading, content, content_hash, embedding, token_count, updated_at)
             VALUES ('crash-chunk', ?1, 1, 'course', 'c1', NULL, NULL, 'c1', 0, '数据结构', '课程简介', 'hash', x'00', 4, '2026-01-01T00:00:00Z')",
            [&h.profile.id],
        )
        .expect("写入崩溃残留块失败");
        conn.execute(
            "UPDATE rag_index_status
             SET status = 'building', active_generation = 0, building_generation = 1, chunk_count = 0
             WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("写入 building 状态失败");
        conn.execute(
            "INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                 embedded_chunks, last_error, started_at, updated_at, finished_at)
             VALUES ('crash-task', ?1, 1, 'full', 'running', 1, 3, 1, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', NULL)",
            [&h.profile.id],
        )
        .expect("写入运行任务失败");
        write_managed_embedding_state(&conn, Some(&h.profile.id), "local")
            .expect("写入失效生效配置失败");
        drop(conn);

        h.service.recover_after_startup().expect("启动恢复失败");

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "partial");
        assert_eq!(status.active_generation, 0);
        assert_eq!(status.building_generation, Some(1));
        assert_eq!(status.chunk_count, 0);
        assert_eq!(
            status.last_error.as_deref(),
            Some("上次构建被中断，可继续构建")
        );
        let interrupted = load_task_by_id(&conn, "crash-task")
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(interrupted.status, "interrupted");
        assert!(interrupted.finished_at.is_some());
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计块失败"), 1);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None);
        assert_eq!(settings.embedding.mode, "local");
        drop(conn);

        let resumed_mock = h.use_mock(MockEmbeddingEngine::new("mock-local", 512));
        let result = h
            .service
            .start_index_build(&h.profile.id, "resume")
            .expect("启动续建失败");
        assert_eq!(result.generation, 1);
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .as_deref(),
            Some(h.profile.id.as_str())
        );
        assert!(batch_calls(&resumed_mock) > 0);
    }

    #[test]
    fn startup_recovery_with_active_generation_marks_stale_and_keeps_rows() {
        let h = Harness::new(2);
        h.start_full_ready();
        let conn = h.open();
        conn.execute(
            "UPDATE rag_index_status
             SET status = 'building', building_generation = 2, last_error = NULL
             WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("构造 building 状态失败");
        conn.execute(
            "INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                 embedded_chunks, last_error, started_at, updated_at, finished_at)
             VALUES ('rebuild-task', ?1, 2, 'full', 'running', 0, 3, 0, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', NULL)",
            [&h.profile.id],
        )
        .expect("写入运行任务失败");
        drop(conn);

        let conn = h.open();
        recover_after_startup(&conn).expect("启动恢复失败");
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, Some(2));
        assert_eq!(status.chunk_count, 3);
        assert_eq!(
            status.last_error.as_deref(),
            Some("上次构建被中断，可继续构建")
        );
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 3);
        let task = load_task_by_id(&conn, "rebuild-task")
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "interrupted");
        assert_eq!(
            get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .active_profile_id
                .as_deref(),
            Some(h.profile.id.as_str())
        );
    }

    #[test]
    fn restore_reconciliation_handles_old_backup_and_model_states() {
        let h = Harness::new(2);
        h.start_full_ready();
        let conn = h.open();

        // 模型可解析（命中缓存）时保留已恢复索引
        reconcile_after_restore(&conn, Some(&h.registry)).expect("对账失败");
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert!(status.last_error.is_none());
        assert_eq!(status.chunk_count, 3);

        // 模型缺失：标记 stale 并写入原因
        let missing_registry = Arc::new(EmbeddingEngineRegistry::with_env_override(
            Some(h._dir.path().join("missing-model")),
            None,
            None,
        ));
        reconcile_after_restore(&conn, Some(&missing_registry)).expect("缺失模型对账失败");
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.chunk_count, 3);
        assert!(
            status
                .last_error
                .unwrap_or_default()
                .starts_with("MODEL_NOT_FOUND: ")
        );

        // 维度不一致：标记 stale 并写入原因
        conn.execute(
            "UPDATE rag_index_status SET status = 'ready', last_error = NULL WHERE profile_id = ?1",
            [&h.profile.id],
        )
        .expect("重置状态失败");
        let mismatch_registry = EmbeddingEngineRegistry::with_env_override(
            Some(h._dir.path().join("missing-model")),
            None,
            None,
        );
        let wrong_dim: SharedEmbeddingEngine =
            Arc::new(Mutex::new(Box::new(MockEmbeddingEngine::new("mock-local", 8))));
        mismatch_registry
            .register_engine_unchecked(&h.profile, wrong_dim)
            .expect("注册错误维度引擎失败");
        reconcile_after_restore(&conn, Some(&mismatch_registry)).expect("维度不一致对账失败");
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.chunk_count, 3);
        assert!(
            status
                .last_error
                .unwrap_or_default()
                .starts_with("EMBEDDING_DIM_MISMATCH: ")
        );
        drop(conn);

        // 旧版本备份（无 RAG 表）：重放迁移后补齐空表且无生效配置
        let old_dir = TempDir::new();
        let old_path = old_dir.path().join("old.db");
        let old_conn = crate::db::open_connection(&old_path).expect("打开旧库失败");
        old_conn
            .execute_batch(include_str!("../../migrations/001_initial.sql"))
            .expect("执行 001 失败");
        old_conn
            .execute_batch(include_str!("../../migrations/002_relations.sql"))
            .expect("执行 002 失败");
        crate::db::run_migrations(&old_conn).expect("重放迁移失败");
        ensure_defaults(&old_conn).expect("补齐默认设置失败");
        reconcile_after_restore(&old_conn, Some(&missing_registry)).expect("旧备份对账失败");
        let rag_tables: i64 = old_conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name IN
                    ('rag_chunks', 'rag_index_status', 'rag_index_builds', 'rag_dirty_sources')",
                [],
                |row| row.get(0),
            )
            .expect("查询表失败");
        assert_eq!(rag_tables, 4);
        let profile_count: i64 = old_conn
            .query_row("SELECT COUNT(*) FROM embedding_profiles", [], |row| {
                row.get(0)
            })
            .expect("统计配置失败");
        assert_eq!(profile_count, 0);
        let settings = get_backend_settings(&old_conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None);
        assert_eq!(settings.embedding.mode, "local");
    }

    #[test]
    fn quiesce_for_restore_cancels_running_build_and_resumes_service() {
        let h = Harness::new(1);
        h.start_full_ready();

        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        h.use_mock(
            MockEmbeddingEngine::new("mock-local", 512).with_pause_gate(Arc::clone(&gate)),
        );
        let result = h
            .service
            .start_index_build(&h.profile.id, "full")
            .expect("启动重建立失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let service = h.service.clone();
        let handle = thread::spawn(move || service.quiesce_for_restore());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !h.service.inner.lock_state().local.paused {
            assert!(Instant::now() < deadline, "等待暂停标记超时");
            thread::sleep(Duration::from_millis(5));
        }
        gate.resume();
        let quiesced = handle.join().expect("等待暂停线程失败");
        quiesced.expect("quiesce 应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.building_generation, Some(result.generation));
        assert_eq!(status.chunk_count, 3);
        assert_eq!(count_chunks(&conn, &h.profile.id, 1).expect("统计旧代失败"), 3);
        let task = load_task_by_id(&conn, &result.task_id)
            .expect("读取任务失败")
            .expect("任务应存在");
        assert_eq!(task.status, "cancelled");
        let finished = h.sink.finished_events();
        let event = finished.last().expect("应有完成事件");
        assert_eq!(event.outcome, "cancelled");
        assert_eq!(event.status, "stale");
        drop(conn);

        h.service.resume_after_restore();
        h.use_mock(MockEmbeddingEngine::new("mock-local", 512));
        let resume = h
            .service
            .start_index_build(&h.profile.id, "resume")
            .expect("恢复后应可继续接收任务");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, resume.generation);
        assert_eq!(status.building_generation, None);
        assert_eq!(status.chunk_count, 3);
    }
    fn set_auto_update(conn: &mut Connection, enabled: bool) {
        update_backend_settings(
            conn,
            &json!({ "embedding": { "auto_update": enabled } }),
        )
        .expect("更新自动更新设置失败");
    }

    fn dirty_rows(conn: &Connection, profile_id: &str) -> Vec<(String, String)> {
        let mut stmt = conn
            .prepare(
                "SELECT source_kind, source_id FROM rag_dirty_sources
                 WHERE profile_id = ?1 ORDER BY source_kind, source_id",
            )
            .expect("准备脏源查询失败");
        let rows = stmt
            .query_map([profile_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .expect("查询脏源失败");
        rows.map(|row| row.expect("读取脏源失败")).collect()
    }

    fn build_count(conn: &Connection, profile_id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM rag_index_builds WHERE profile_id = ?1",
            [profile_id],
            |row| row.get(0),
        )
        .expect("统计构建任务失败")
    }

    fn last_build(conn: &Connection, profile_id: &str) -> IndexBuildTask {
        conn.query_row(
            "SELECT id, profile_id, generation, mode, status, processed_chunks,
                    total_chunks, embedded_chunks, last_error, started_at, updated_at, finished_at
             FROM rag_index_builds WHERE profile_id = ?1
             ORDER BY started_at DESC, id DESC LIMIT 1",
            [profile_id],
            |row| {
                Ok(IndexBuildTask {
                    id: row.get(0)?,
                    profile_id: row.get(1)?,
                    generation: row.get(2)?,
                    mode: row.get(3)?,
                    status: row.get(4)?,
                    processed_chunks: row.get(5)?,
                    total_chunks: row.get(6)?,
                    embedded_chunks: row.get(7)?,
                    last_error: row.get(8)?,
                    started_at: row.get(9)?,
                    updated_at: row.get(10)?,
                    finished_at: row.get(11)?,
                })
            },
        )
        .expect("读取最近构建任务失败")
    }

    #[test]
    fn hooks_save_note_marks_dirty_stale_and_respects_auto_update() {
        use crate::commands::note::save_note_with_hooks;

        let h = Harness::new(2);
        h.start_full_ready();

        let mut conn = h.open();
        set_auto_update(&mut conn, false);
        let note = save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "链表正文更新".to_string(),
            Some(&h.service),
        )
        .expect("保存笔记应成功");
        assert_eq!(note.id, "n1");
        assert_eq!(note.title, "链表笔记");
        assert_eq!(note.content, "链表正文更新");

        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        assert_eq!(status.chunk_count, 3);
        assert_eq!(
            dirty_rows(&conn, &h.profile.id),
            vec![("note".to_string(), "n1".to_string())]
        );
        assert_eq!(build_count(&conn, &h.profile.id), 1);
        assert!(h.service.wait_until_idle(Duration::from_millis(100)));
        assert_eq!(build_count(&conn, &h.profile.id), 1, "关闭自动更新不应入队");

        set_auto_update(&mut conn, true);
        let note = save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "链表正文再次更新".to_string(),
            Some(&h.service),
        )
        .expect("保存笔记应成功");
        assert_eq!(note.content, "链表正文再次更新");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 3);
        assert!(dirty_rows(&conn, &h.profile.id).is_empty());
        assert_eq!(build_count(&conn, &h.profile.id), 2);
        let last = last_build(&conn, &h.profile.id);
        assert_eq!(last.mode, "incremental");
        assert_eq!(last.status, "succeeded");
        assert_eq!(last.embedded_chunks, 1);
        let content: String = conn
            .query_row(
                "SELECT content FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 1 AND source_kind = 'note'",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("读取更新后的笔记块失败");
        assert!(content.contains("链表正文再次更新"));
    }

    #[test]
    fn hooks_unchanged_note_does_not_reembed() {
        use crate::commands::note::save_note_with_hooks;

        let h = Harness::new(2);
        h.start_full_ready();
        let base_calls = batch_calls(&h.mock);
        let base_texts = recorded_texts(&h.mock).len();

        let conn = h.open();
        let note = save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "链表正文".to_string(),
            Some(&h.service),
        )
        .expect("保存未变化笔记应成功");
        assert_eq!(note.content, "链表正文");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 3);
        assert!(dirty_rows(&conn, &h.profile.id).is_empty());
        assert_eq!(batch_calls(&h.mock), base_calls, "内容未变化不应重新嵌入");
        assert_eq!(recorded_texts(&h.mock).len(), base_texts);
        let last = last_build(&conn, &h.profile.id);
        assert_eq!(last.mode, "incremental");
        assert_eq!(last.status, "succeeded");
        assert_eq!(last.embedded_chunks, 0);
    }

    #[test]
    fn hooks_delete_note_cleans_dirty_and_reconciles_chunks() {
        use crate::commands::note::{delete_note_with_hooks, save_note_with_hooks};

        let h = Harness::new(2);
        h.start_full_ready();
        let base_calls = batch_calls(&h.mock);

        let mut conn = h.open();
        set_auto_update(&mut conn, false);
        save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "待删除前修改".to_string(),
            Some(&h.service),
        )
        .expect("保存笔记应成功");
        assert_eq!(
            dirty_rows(&conn, &h.profile.id),
            vec![("note".to_string(), "n1".to_string())]
        );

        set_auto_update(&mut conn, true);
        delete_note_with_hooks(&conn, "n1", Some(&h.service)).expect("删除笔记应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let note_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes WHERE id = 'n1'", [], |row| row.get(0))
            .expect("统计笔记失败");
        assert_eq!(note_count, 1, "移入回收站是软删除，笔记行保留");
        let trash_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM note_trash WHERE note_id = 'n1'",
                [],
                |row| row.get(0),
            )
            .expect("统计回收站标记失败");
        assert_eq!(trash_count, 1);
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.chunk_count, 2);
        assert!(dirty_rows(&conn, &h.profile.id).is_empty());
        let note_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 1 AND source_kind = 'note'",
                [&h.profile.id],
                |row| row.get(0),
            )
            .expect("统计笔记块失败");
        assert_eq!(note_chunks, 0);
        assert_eq!(batch_calls(&h.mock), base_calls, "删除对账不应重新嵌入未变源");
        let last = last_build(&conn, &h.profile.id);
        assert_eq!(last.mode, "incremental");
        assert_eq!(last.status, "succeeded");
        assert_eq!(last.embedded_chunks, 0);
    }

    #[test]
    fn hooks_import_marks_all_sources_dirty_and_reconciles_full_scan() {
        use crate::commands::course_transfer::import_package_with_hooks;
        use crate::models::course_transfer::{
            COURSE_PACKAGE_FORMAT, COURSE_PACKAGE_VERSION, CoursePackage, PackageCourse,
            PackageKnowledgePoint, PackageNote,
        };

        let h = Harness::new(2);
        h.start_full_ready();
        let base_calls = batch_calls(&h.mock);
        let base_texts = recorded_texts(&h.mock).len();

        let package = CoursePackage {
            format: COURSE_PACKAGE_FORMAT.to_string(),
            version: COURSE_PACKAGE_VERSION,
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            course: PackageCourse {
                name: "操作系统".to_string(),
                description: "进程与线程".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            },
            knowledge_points: vec![PackageKnowledgePoint {
                id: "pkg-kp1".to_string(),
                parent_id: None,
                title: "进程调度".to_string(),
                description: "调度算法".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            notes: vec![PackageNote {
                id: "pkg-n1".to_string(),
                knowledge_point_id: "pkg-kp1".to_string(),
                title: "调度笔记".to_string(),
                content: "时间片轮转".to_string(),
                tags: Vec::new(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            relations: Vec::new(),
            relation_types: Vec::new(),
            material_links: Vec::new(),
            note_images: Default::default(),
            material_tags: Vec::new(),
            material_excerpts: Vec::new(),
        };

        let mut conn = h.open();
        set_auto_update(&mut conn, false);
        let result = import_package_with_hooks(&mut conn, package, Some(&h.service))
            .expect("导入课程包应成功");
        assert_eq!(result.course_name, "操作系统");
        assert_eq!(result.knowledge_point_count, 1);
        assert_eq!(result.note_count, 1);

        let status = h.status(&conn);
        assert_eq!(status.status, "stale");
        let dirty = dirty_rows(&conn, &h.profile.id);
        let course_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM courses", [], |row| row.get(0))
            .expect("统计课程失败");
        let point_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM knowledge_points", [], |row| row.get(0))
            .expect("统计知识点失败");
        let note_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes", [], |row| row.get(0))
            .expect("统计笔记失败");
        assert_eq!(
            dirty.len() as i64,
            course_count + point_count + note_count,
            "导入后全部课程/知识点/笔记应写入脏源"
        );
        assert_eq!(build_count(&conn, &h.profile.id), 1);
        assert!(h.service.wait_until_idle(Duration::from_millis(100)));
        assert_eq!(build_count(&conn, &h.profile.id), 1);

        set_auto_update(&mut conn, true);
        crate::rag::hooks::on_course_imported(&conn, Some(&h.service)).expect("导入钩子应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let status = h.status(&conn);
        assert_eq!(status.status, "ready");
        assert_eq!(status.chunk_count, 6);
        assert!(dirty_rows(&conn, &h.profile.id).is_empty());
        assert_eq!(build_count(&conn, &h.profile.id), 2);
        let last = last_build(&conn, &h.profile.id);
        assert_eq!(last.mode, "incremental");
        assert_eq!(last.status, "succeeded");
        assert_eq!(last.embedded_chunks, 3, "仅新增课程的三个源需要嵌入");
        assert_eq!(batch_calls(&h.mock), base_calls + 2);

        let texts = recorded_texts(&h.mock);
        let new_texts = &texts[base_texts..];
        assert_eq!(new_texts.len(), 3);
        assert!(new_texts.iter().any(|text| text.contains("进程调度")));
        assert!(new_texts.iter().any(|text| text.contains("时间片轮转")));
        assert!(
            !new_texts.iter().any(|text| text.contains("链表正文")),
            "已有未变源不应重复嵌入：{new_texts:?}"
        );
    }

    #[test]
    fn hooks_point_subtree_and_course_changes_track_and_clean_dirty_sources() {
        let h = Harness::new(2);
        h.start_full_ready();

        let mut conn = h.open();
        set_auto_update(&mut conn, false);
        conn.execute_batch(
            "
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c1', 'kp1', '链式存储', '子知识点', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '子笔记', '子笔记正文', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z');
            ",
        )
        .expect("写入子知识点失败");

        crate::rag::hooks::on_point_changed(&conn, "kp1", Some(&h.service)).expect("知识点变更钩子应成功");
        assert_eq!(
            dirty_rows(&conn, &h.profile.id),
            vec![
                ("note".to_string(), "n1".to_string()),
                ("note".to_string(), "n2".to_string()),
                ("point".to_string(), "kp1".to_string()),
                ("point".to_string(), "kp2".to_string()),
            ]
        );
        assert_eq!(h.status(&conn).status, "stale");

        crate::rag::hooks::on_points_deleted(
            &conn,
            &["kp2".to_string()],
            &["n2".to_string()],
            Some(&h.service),
        )
        .expect("删除知识点钩子应成功");
        assert_eq!(
            dirty_rows(&conn, &h.profile.id),
            vec![
                ("note".to_string(), "n1".to_string()),
                ("point".to_string(), "kp1".to_string()),
            ]
        );
        assert_eq!(h.status(&conn).chunk_count, 3);

        crate::rag::hooks::on_course_changed(
            &conn,
            "c1",
            &["kp1".to_string(), "kp2".to_string()],
            &["n1".to_string(), "n2".to_string()],
            Some(&h.service),
        )
        .expect("课程变更钩子应成功");
        assert!(
            dirty_rows(&conn, &h.profile.id).contains(&("course".to_string(), "c1".to_string()))
        );

        crate::rag::hooks::on_course_deleted(
            &conn,
            "c1",
            &["kp1".to_string(), "kp2".to_string()],
            &["n1".to_string(), "n2".to_string()],
            Some(&h.service),
        )
        .expect("删除课程钩子应成功");
        assert!(dirty_rows(&conn, &h.profile.id).is_empty());
        assert_eq!(build_count(&conn, &h.profile.id), 1);
    }

    #[test]
    fn save_note_returns_note_even_when_rag_tables_missing() {
        use crate::commands::note::save_note_with_hooks;

        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        conn.execute_batch(include_str!("../../migrations/001_initial.sql"))
            .expect("初始化数据库失败");
        conn.execute_batch(include_str!("../../migrations/005_spaced_repetition.sql"))
            .expect("初始化复习表失败");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )
        .expect("初始化设置表失败");
        conn.execute_batch(include_str!("../../migrations/007_note_history_trash.sql"))
            .expect("初始化 007 迁移失败");
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");

        let note = save_note_with_hooks(
            &conn,
            None,
            "kp1".to_string(),
            "笔记标题".to_string(),
            "笔记正文".to_string(),
            None,
        )
        .expect("即使缺少索引表保存笔记也应成功");
        assert_eq!(note.title, "笔记标题");
        assert_eq!(note.content, "笔记正文");
        let saved: String = conn
            .query_row(
                "SELECT content FROM notes WHERE id = ?1",
                [&note.id],
                |row| row.get(0),
            )
            .expect("读取已保存笔记失败");
        assert_eq!(saved, "笔记正文");
    }

    #[test]
    fn retrieval_queries_built_active_index_with_same_mock_engine() {
        let h = Harness::new(2);
        h.start_full_ready();
        let conn = h.open();

        let result = crate::rag::retrieval::query_index(&conn, &h.registry, "链表正文", Some(20))
            .expect("已构建索引应可检索");
        assert_eq!(result.profile_id, h.profile.id);
        assert_eq!(result.model, "mock-local");
        assert_eq!(result.dim, 512);
        assert!(!result.stale);
        assert!(result.elapsed_ms >= 0.0);
        assert!(!result.hits.is_empty(), "检索应返回命中块");
        let note_hit = result
            .hits
            .iter()
            .find(|hit| hit.note_id.as_deref() == Some("n1"))
            .expect("应命中笔记块");
        assert_eq!(note_hit.source_kind, "note");
        assert_eq!(note_hit.course_id.as_deref(), Some("c1"));
        assert!(note_hit.heading.contains("链表"), "应返回标题路径");

        let query_calls = h
            .mock
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .query_call_count();
        assert_eq!(query_calls, 1, "查询应复用配置对应的同一引擎");
        assert_eq!(h.status(&conn).status, "ready");
    }

    const CLOUD_SECRET: &str = "sk-cloud-secret-for-tests-9f3a";

    struct CloudHarness {
        _dir: TempDir,
        db_path: PathBuf,
        registry: Arc<EmbeddingEngineRegistry>,
        sink: Arc<RecordingEventSink>,
        service: IndexService,
        local_profile: EmbeddingProfile,
        cloud_profile: EmbeddingProfile,
        provider_id: String,
        store: Arc<MemoryCredentialStore>,
        transport: Arc<ScriptedCloudHttpTransport>,
    }

    impl CloudHarness {
        fn new(scope_courses: Option<Vec<String>>) -> Self {
            Self::with_transport(scope_courses, Arc::new(ScriptedCloudHttpTransport::new()))
        }

        fn with_transport(
            scope_courses: Option<Vec<String>>,
            transport: Arc<ScriptedCloudHttpTransport>,
        ) -> Self {
            let dir = TempDir::new();
            let db_path = dir.path().join("cloud-test.db");
            let mut conn = open_test_conn(&db_path);
            seed_sample(&conn);
            update_backend_settings(
                &mut conn,
                &json!({
                    "index": { "batch_size": 2 },
                    "embedding": { "auto_update": true }
                }),
            )
            .expect("设置索引参数失败");
            crate::rag::settings::grant_cloud_consent(&mut conn).expect("授权云端失败");
            update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
                .expect("启用云端失败");

            let provider = providers::upsert_inference_provider(
                &conn,
                &UpsertInferenceProviderInput {
                    id: None,
                    kind: "openai_compatible".to_string(),
                    label: "测试云端嵌入".to_string(),
                    base_url: "https://cloud.example.test/v1".to_string(),
                    model: "cloud-model".to_string(),
                    api_key_ref: Some("kgn:provider:initial-cloud-test".to_string()),
                    timeout_ms: Some(5000),
                    capabilities: None,
                },
            )
            .expect("创建云端推理配置失败");
            let store = Arc::new(MemoryCredentialStore::new());
            providers::set_provider_api_key(
                &conn,
                store.as_ref(),
                &provider.id,
                CLOUD_SECRET,
            )
            .expect("写入测试 API Key 失败");

            let local_profile = create_profile(&mut conn, "本地配置", "mock-local");

            transport.set_echo_dim(16);
            let registry = Arc::new(
                EmbeddingEngineRegistry::with_env_override(
                    Some(dir.path().join("missing-model")),
                    None,
                    None,
                )
                .with_cloud(store.clone(), transport.clone()),
            );
            register_shared(
                &registry,
                &local_profile,
                MockEmbeddingEngine::new("mock-local", 512),
            );
            let cloud_view = crate::commands::rag::create_profile_in_conn(
                &mut conn,
                &registry,
                &CreateEmbeddingProfileInput {
                    label: "云端配置".to_string(),
                    provider_id: Some(provider.id.clone()),
                    model: Some("cloud-model".to_string()),
                    normalize: Some(true),
                    chunk_size: Some(100),
                    chunk_overlap: Some(0),
                    allowed_course_ids: scope_courses,
                    allowed_tag_ids: None,
                },
            )
            .expect("创建云端索引配置失败");
            let cloud_profile = cloud_view.profile;
            drop(conn);

            let sink = Arc::new(RecordingEventSink::new());
            let service = make_service(&db_path, Arc::clone(&registry), Arc::clone(&sink));
            Self {
                _dir: dir,
                db_path,
                registry,
                sink,
                service,
                local_profile,
                cloud_profile,
                provider_id: provider.id,
                store,
                transport,
            }
        }

        fn open(&self) -> Connection {
            open_test_conn(&self.db_path)
        }

        fn build_local_full(&self) {
            self.service
                .start_index_build(&self.local_profile.id, "full")
                .expect("启动本地全量构建失败");
            assert!(self.service.wait_until_idle(Duration::from_secs(10)));
        }

        fn build_cloud_full(&self) {
            self.service
                .start_index_build_with_activation(&self.cloud_profile.id, "full", true, false)
                .expect("启动云端全量构建失败");
            assert!(self.service.wait_until_idle(Duration::from_secs(10)));
        }

        fn wait_task_finished(&self, task_id: &str) -> IndexBuildTask {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let conn = self.open();
                let task = load_task_by_id(&conn, task_id)
                    .expect("读取任务失败")
                    .expect("任务应存在");
                if task.status != "running" {
                    return task;
                }
                assert!(Instant::now() < deadline, "等待任务结束超时：{task_id}");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for CloudHarness {
        fn drop(&mut self) {
            self.service.shutdown();
        }
    }

    #[test]
    fn cloud_paused_build_does_not_block_local_incremental_and_cancel_requires_id() {
        let gate = Arc::new(MockPauseGate::new());
        let transport = Arc::new(ScriptedCloudHttpTransport::with_pause_gate(Arc::clone(&gate)));
        let h = CloudHarness::with_transport(None, transport);
        h.build_local_full();
        gate.pause();

        let cloud_start = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", true, false)
            .expect("启动云端构建失败");
        assert!(gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        set_note_content(&conn, "链表正文自动增量更新");
        crate::rag::hooks::on_note_saved(&conn, "n1", Some(&h.service))
            .expect("触发本地自动增量失败");
        let local_task = conn
            .query_row(
                "SELECT id FROM rag_index_builds
                 WHERE profile_id = ?1 AND mode = 'incremental'
                 ORDER BY started_at DESC LIMIT 1",
                [&h.local_profile.id],
                |row| row.get::<_, String>(0),
            )
            .expect("应创建本地增量任务");
        let local_finished = h.wait_task_finished(&local_task);
        assert_eq!(local_finished.status, "succeeded");

        let cloud_task = load_task_by_id(&conn, &cloud_start.task_id)
            .expect("读取任务失败")
            .expect("云端任务应存在");
        assert_eq!(cloud_task.status, "running", "云端任务仍应暂停中");
        let local_status = require_profile_record(&conn, &h.local_profile.id)
            .expect("读取本地配置失败")
            .status;
        assert_eq!(local_status.status, "ready");
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(h.local_profile.id.as_str())
        );

        let finished = h.sink.finished_events();
        let local_event = finished
            .iter()
            .find(|event| event.task_id == local_task)
            .expect("应发出本地增量完成事件");
        assert_eq!(local_event.profile_id, h.local_profile.id);
        assert!(!finished.iter().any(|event| event.task_id == cloud_start.task_id));
        let progress = h.sink.progress_events();
        assert!(progress
            .iter()
            .any(|event| event.task_id == local_task && event.profile_id == h.local_profile.id));
        assert!(progress
            .iter()
            .any(|event| event.task_id == cloud_start.task_id
                && event.profile_id == h.cloud_profile.id));

        // 本地增量已结束，只剩云端一个任务时可不指定任务 id 取消
        let cancelled_handle = h
            .service
            .cancel_index_build(None)
            .expect("仅云端任务进行中时应可直接取消");
        assert_eq!(cancelled_handle.id, cloud_start.task_id);
        gate.resume();
        let cancelled = h.wait_task_finished(&cloud_start.task_id);
        assert_eq!(cancelled.status, "cancelled");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        let local_status = require_profile_record(&conn, &h.local_profile.id)
            .expect("读取本地配置失败")
            .status;
        assert_eq!(local_status.status, "ready");
        assert_eq!(
            count_chunks(&conn, &h.local_profile.id, local_status.active_generation)
                .expect("统计本地块失败"),
            3
        );
    }

    #[test]
    fn cancelling_cloud_lane_does_not_affect_paused_local_lane() {
        let cloud_gate = Arc::new(MockPauseGate::new());
        let transport =
            Arc::new(ScriptedCloudHttpTransport::with_pause_gate(Arc::clone(&cloud_gate)));
        let h = CloudHarness::with_transport(None, transport);
        h.build_local_full();
        cloud_gate.pause();

        let local_gate = Arc::new(MockPauseGate::new());
        local_gate.pause();
        register_shared(
            &h.registry,
            &h.local_profile,
            MockEmbeddingEngine::new("mock-local", 512)
                .with_pause_gate(Arc::clone(&local_gate)),
        );

        let cloud_start = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", false, false)
            .expect("启动云端构建失败");
        assert!(cloud_gate.wait_until_arrived(1, Duration::from_secs(5)));

        let conn = h.open();
        set_note_content(&conn, "暂停本地增量测试");
        crate::rag::hooks::on_note_saved(&conn, "n1", Some(&h.service))
            .expect("触发本地自动增量失败");
        assert!(local_gate.wait_until_arrived(1, Duration::from_secs(5)));
        let local_task_id: String = conn
            .query_row(
                "SELECT id FROM rag_index_builds
                 WHERE profile_id = ?1 AND mode = 'incremental'
                 ORDER BY started_at DESC LIMIT 1",
                [&h.local_profile.id],
                |row| row.get(0),
            )
            .expect("应创建本地增量任务");

        let ambiguous = h
            .service
            .cancel_index_build(None)
            .expect_err("双通道同时进行且未指定任务 id 应拒绝");
        assert_eq!(
            ambiguous,
            "VALIDATION_FAILED: 当前有多个构建任务进行中，请指定任务 id"
        );

        h.service
            .cancel_index_build(Some(&cloud_start.task_id))
            .expect("取消云端任务失败");
        cloud_gate.resume();
        let cloud_finished = h.wait_task_finished(&cloud_start.task_id);
        assert_eq!(cloud_finished.status, "cancelled");

        let local_running = load_task_by_id(&conn, &local_task_id)
            .expect("读取任务失败")
            .expect("本地任务应存在");
        assert_eq!(local_running.status, "running", "取消云端不得影响本地任务");

        local_gate.resume();
        let local_finished = h.wait_task_finished(&local_task_id);
        assert_eq!(local_finished.status, "succeeded");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
    }

    #[test]
    fn cloud_build_filters_scope_and_privacy_before_chunking() {
        let h = CloudHarness::new(Some(vec!["c1".to_string()]));
        let conn = h.open();
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '范围外课程', '范围外正文', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z');
            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c2', NULL, '范围外知识点', '范围外知识点正文', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '范围外笔记', '范围外机密正文', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
            INSERT INTO tags (id, name) VALUES ('t1', '仅本地标签');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1');
            ",
        )
        .expect("写入范围测试数据失败");
        let mut conn = conn;
        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_tag_ids": ["t1"] } }),
        )
        .expect("设置仅本地标签失败");
        drop(conn);

        let calls_before = h.transport.calls();
        h.build_cloud_full();
        let requests = h.transport.requests();
        assert!(requests.len() > calls_before);
        let joined_bodies: String = requests[calls_before..]
            .iter()
            .map(|request| request.body.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in ["范围外机密正文", "范围外正文", "链表正文"] {
            assert!(
                !joined_bodies.contains(forbidden),
                "云端请求不应包含范围外或仅本地内容：{forbidden}"
            );
        }

        let conn = h.open();
        let mut stmt = conn
            .prepare("SELECT DISTINCT source_kind, source_id FROM rag_chunks WHERE profile_id = ?1")
            .expect("准备查询失败");
        let sources: Vec<(String, String)> = stmt
            .query_map([&h.cloud_profile.id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .expect("读取块来源失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集块来源失败");
        assert!(sources.contains(&("course".to_string(), "c1".to_string())));
        assert!(sources.contains(&("point".to_string(), "kp1".to_string())));
        assert!(!sources.iter().any(|(_, id)| id == "n1"), "仅本地标签笔记不得下发云端");
        assert!(!sources.iter().any(|(_, id)| id == "c2" || id == "kp2" || id == "n2"));
    }

    #[test]
    fn cloud_incremental_full_scan_reconciles_and_dirty_only_skips_untracked() {
        let h = CloudHarness::new(None);
        h.build_cloud_full();

        let conn = h.open();
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '新课程', '新课程正文', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z');
            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c2', NULL, '新知识点', '新知识点正文', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '新笔记', '新笔记正文', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
            ",
        )
        .expect("写入新增课程失败");
        set_note_content(&conn, "全量扫描更新正文");
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', '2026-01-02T00:00:00Z'),
                    (?1, 'course', 'c2', '2026-01-02T00:00:00Z'),
                    (?1, 'point', 'kp2', '2026-01-02T00:00:00Z'),
                    (?1, 'note', 'n2', '2026-01-02T00:00:00Z')",
            [&h.cloud_profile.id],
        )
        .expect("写入云端脏源失败");
        drop(conn);

        h.service
            .start_index_build_with_options(&h.cloud_profile.id, "incremental", true)
            .expect("启动云端全量扫描增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let status = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端配置失败")
            .status;
        assert_eq!(status.status, "ready");
        let has_new_note: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks
                 WHERE profile_id = ?1 AND source_kind = 'note' AND source_id = 'n2'",
                [&h.cloud_profile.id],
                |row| row.get(0),
            )
            .expect("统计新笔记块失败");
        assert_eq!(has_new_note, 1);
        let updated_content: String = conn
            .query_row(
                "SELECT content FROM rag_chunks
                 WHERE profile_id = ?1 AND source_id = 'n1' LIMIT 1",
                [&h.cloud_profile.id],
                |row| row.get(0),
            )
            .expect("读取笔记块失败");
        assert!(updated_content.contains("全量扫描更新正文"));

        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c3', '未标记课程', '未标记课程正文', '2026-01-01T00:00:07Z', '2026-01-01T00:00:07Z');
            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp3', 'c3', NULL, '未标记知识点', '未标记知识点正文', '2026-01-01T00:00:08Z', '2026-01-01T00:00:08Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n3', 'kp3', '未标记笔记', '未标记正文', '2026-01-01T00:00:09Z', '2026-01-01T00:00:09Z');
            ",
        )
        .expect("写入未跟踪源失败");
        set_note_content(&conn, "仅脏源增量正文");
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES (?1, 'note', 'n1', '2026-01-03T00:00:00Z')",
            [&h.cloud_profile.id],
        )
        .expect("写入单脏源失败");
        drop(conn);

        h.service
            .start_index_build_with_options(&h.cloud_profile.id, "incremental", false)
            .expect("启动仅脏源云端增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let untracked: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1 AND source_id = 'n3'",
                [&h.cloud_profile.id],
                |row| row.get(0),
            )
            .expect("统计未跟踪块失败");
        assert_eq!(untracked, 0, "full_scan=false 只处理脏源");
        let updated_content: String = conn
            .query_row(
                "SELECT content FROM rag_chunks
                 WHERE profile_id = ?1 AND source_id = 'n1' LIMIT 1",
                [&h.cloud_profile.id],
                |row| row.get(0),
            )
            .expect("读取笔记块失败");
        assert!(updated_content.contains("仅脏源增量正文"));
    }

    #[test]
    fn cloud_failure_keeps_old_generation_and_gates_block_before_task_rows() {
        let h = CloudHarness::new(None);
        h.build_local_full();
        h.build_cloud_full();
        let calls_after_build = h.transport.calls();
        let conn = h.open();
        let baseline_tasks: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_index_builds", [], |row| row.get(0))
            .expect("统计任务失败");
        assert_eq!(
            require_profile_record(&conn, &h.cloud_profile.id)
                .expect("读取云端状态失败")
                .status
                .status,
            "ready"
        );

        h.transport.push_error(CloudTransportError::Network("测试断网"));
        h.service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", true, false)
            .expect("启动云端重建失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let failed_status = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端状态失败")
            .status;
        assert_eq!(failed_status.status, "stale");
        assert_eq!(failed_status.active_generation, 1);
        assert_eq!(failed_status.building_generation, Some(2));
        assert_eq!(
            count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计旧代失败"),
            3
        );
        let failed_task = conn
            .query_row(
                "SELECT id, last_error FROM rag_index_builds
                 WHERE profile_id = ?1 AND status = 'failed' ORDER BY started_at DESC LIMIT 1",
                [&h.cloud_profile.id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .expect("读取失败任务失败");
        let error_text = failed_task.1.unwrap_or_default();
        assert!(error_text.starts_with("CLOUD_UNAVAILABLE:"), "{error_text}");
        assert!(!error_text.contains(CLOUD_SECRET));
        let failed_finished = h
            .sink
            .finished_events()
            .into_iter()
            .find(|event| event.task_id == failed_task.0)
            .expect("应发出云端失败完成事件");
        assert_eq!(failed_finished.outcome, "failed");
        assert!(!failed_finished.message.contains(CLOUD_SECRET));
        assert!(
            !failed_finished
                .error_code
                .as_deref()
                .unwrap_or_default()
                .contains(CLOUD_SECRET)
        );
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id.as_deref(), Some(h.local_profile.id.as_str()));
        drop(conn);

        // 凭证缺失时在创建任务前拦截，且不调用云端传输
        providers::delete_provider_api_key(&h.open(), h.store.as_ref(), &h.provider_id)
            .expect("删除测试 API Key 失败");
        let calls_before_gate = h.transport.calls();
        let err = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "resume", false, false)
            .expect_err("缺少凭证应拦截云端启动");
        assert!(err.starts_with("CREDENTIAL_NOT_FOUND:"), "{err}");
        assert_eq!(h.transport.calls(), calls_before_gate);
        let conn = h.open();
        let task_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_index_builds", [], |row| row.get(0))
            .expect("统计任务失败");
        assert_eq!(task_count, baseline_tasks + 1, "拦截时不得创建 running 任务行");

        // 恢复凭证后可从失败代次继续构建，最终切换代次
        providers::set_provider_api_key(
            &conn,
            h.store.as_ref(),
            &h.provider_id,
            CLOUD_SECRET,
        )
        .expect("恢复测试 API Key 失败");
        drop(conn);
        h.service
            .start_index_build(&h.cloud_profile.id, "resume")
            .expect("启动云端续建失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let resumed = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端状态失败")
            .status;
        assert_eq!(
            resumed.status, "ready",
            "last_error={:?}, building={:?}, active={:?}",
            resumed.last_error, resumed.building_generation, resumed.active_generation
        );
        assert_eq!(resumed.active_generation, 2);
        assert_eq!(resumed.building_generation, None);
        assert!(h.transport.calls() > calls_after_build);
    }

    #[test]
    fn cloud_start_and_profile_gates_skip_transport_without_consent_or_enabled() {
        let h = CloudHarness::new(None);
        let mut conn = h.open();
        crate::rag::settings::revoke_cloud_consent(&mut conn).expect("撤销授权失败");
        let calls_before = h.transport.calls();
        let task_count_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_index_builds", [], |row| row.get(0))
            .expect("统计任务失败");
        let err = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", true, false)
            .expect_err("撤销授权后应拦截云端构建");
        assert!(err.starts_with("CONSENT_REQUIRED:"), "{err}");
        let err = crate::commands::rag::create_profile_in_conn(
            &mut conn,
            &h.registry,
            &CreateEmbeddingProfileInput {
                label: "未授权云端配置".to_string(),
                provider_id: Some(h.provider_id.clone()),
                model: Some("cloud-model".to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect_err("撤销授权后应拦截云端配置创建");
        assert!(err.starts_with("CONSENT_REQUIRED:"), "{err}");

        crate::rag::settings::grant_cloud_consent(&mut conn).expect("重新授权失败");
        let err = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", true, false)
            .expect_err("云端开关关闭时应拦截");
        assert!(err.starts_with("CLOUD_NOT_ENABLED:"), "{err}");
        assert_eq!(h.transport.calls(), calls_before);
        let task_count_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM rag_index_builds", [], |row| row.get(0))
            .expect("统计任务失败");
        assert_eq!(task_count_after, task_count_before);

        update_backend_settings(&mut conn, &json!({ "chat": { "cloud_enabled": true } }))
            .expect("启用云端失败");
        providers::delete_provider_api_key(&conn, h.store.as_ref(), &h.provider_id)
            .expect("删除凭证失败");
        let err = crate::commands::rag::create_profile_in_conn(
            &mut conn,
            &h.registry,
            &CreateEmbeddingProfileInput {
                label: "缺凭证云端配置".to_string(),
                provider_id: Some(h.provider_id.clone()),
                model: Some("cloud-model".to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
        )
        .expect_err("缺少凭证应拦截云端配置创建");
        assert!(err.starts_with("CREDENTIAL_NOT_FOUND:"), "{err}");
        assert_eq!(h.transport.calls(), calls_before);
    }

    #[test]
    fn cloud_mock_end_to_end_probe_build_bind_and_cloud_branch_query() {
        let h = CloudHarness::new(None);
        assert_eq!(h.cloud_profile.dim, 16);
        assert_eq!(h.transport.calls(), 1, "创建配置应探测维度一次");

        h.build_cloud_full();
        let conn = h.open();
        let status = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端状态失败")
            .status;
        assert_eq!(status.status, "ready");
        assert_eq!(status.active_generation, 1);
        assert_eq!(status.chunk_count, 3);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None, "云端构建不得切换本地生效配置");
        assert_eq!(settings.embedding.mode, "local");

        let mut conn = h.open();
        crate::rag::profiles::set_cloud_embedding_profile(&mut conn, Some(&h.cloud_profile.id))
            .expect("绑定云端索引失败");
        let calls_before_query = h.transport.calls();
        let result =
            crate::rag::retrieval::query_cloud_branch(&conn, &h.registry, "链表正文", Some(5))
                .expect("云端分支查询应成功");
        assert_eq!(result.profile_id, h.cloud_profile.id);
        assert_eq!(result.model, "cloud-model");
        assert_eq!(result.dim, 16);
        assert!(!result.stale);
        assert_eq!(result.hits.len(), 3);
        assert!(h.transport.calls() > calls_before_query);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None);
        assert_eq!(settings.embedding.mode, "local");
    }

    #[test]
    fn dual_channel_recovery_and_restore_coordination() {
        let h = CloudHarness::new(None);
        h.build_local_full();
        h.build_cloud_full();
        let conn = h.open();
        for (task_id, profile_id) in [
            ("legacy-local-running", h.local_profile.id.as_str()),
            ("legacy-cloud-running", h.cloud_profile.id.as_str()),
        ] {
            conn.execute(
                "INSERT INTO rag_index_builds
                    (id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                     embedded_chunks, last_error, started_at, updated_at, finished_at)
                 VALUES (?1, ?2, 2, 'full', 'running', 0, 0, 0, NULL, ?3, ?3, NULL)",
                params![task_id, profile_id, now_timestamp()],
            )
            .expect("写入模拟运行任务失败");
            conn.execute(
                "UPDATE rag_index_status
                 SET status = 'building', building_generation = 2 WHERE profile_id = ?1",
                [profile_id],
            )
            .expect("写入模拟构建状态失败");
        }
        write_managed_retrieval_cloud_profile(&conn, Some("missing-cloud-profile"))
            .expect("写入无效云端绑定失败");
        recover_after_startup(&conn).expect("双通道启动恢复失败");

        for task_id in ["legacy-local-running", "legacy-cloud-running"] {
            let task = load_task_by_id(&conn, task_id)
                .expect("读取任务失败")
                .expect("任务应存在");
            assert_eq!(task.status, "interrupted");
        }
        for profile in [&h.local_profile, &h.cloud_profile] {
            let status = require_profile_record(&conn, profile.id.as_str())
                .expect("读取配置失败")
                .status;
            assert_eq!(status.status, "stale");
            assert_eq!(status.active_generation, 1);
            assert_eq!(status.building_generation, Some(2));
        }
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.retrieval.cloud_profile_id, None);
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(h.local_profile.id.as_str())
        );

        // 云端凭证缺失不影响本地恢复与构建
        providers::delete_provider_api_key(&conn, h.store.as_ref(), &h.provider_id)
            .expect("删除凭证失败");
        crate::rag::indexer::reconcile_after_restore(&conn, Some(&h.registry))
            .expect("恢复对账失败");
        assert!(h
            .service
            .start_index_build(&h.cloud_profile.id, "full")
            .expect_err("云端缺凭证应失败")
            .starts_with("CREDENTIAL_NOT_FOUND:"));
        h.service
            .start_index_build(&h.local_profile.id, "full")
            .expect("本地构建不应受云端凭证缺失影响");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let local_status = require_profile_record(&conn, &h.local_profile.id)
            .expect("读取本地状态失败")
            .status;
        assert_eq!(local_status.status, "ready");
        assert_eq!(local_status.active_generation, 3);

        // 旧备份缺少云端设置键时默认不绑定云端且路由 local_first
        let old_dir = TempDir::new();
        let old_path = old_dir.path().join("old-cloud-free.db");
        let old_conn = crate::db::open_connection(&old_path).expect("打开旧库失败");
        old_conn
            .execute_batch(include_str!("../../migrations/001_initial.sql"))
            .expect("执行 001 失败");
        old_conn
            .execute_batch(include_str!("../../migrations/002_relations.sql"))
            .expect("执行 002 失败");
        crate::db::run_migrations(&old_conn).expect("重放迁移失败");
        ensure_defaults(&old_conn).expect("补齐默认设置失败");
        reconcile_after_restore(&old_conn, Some(&h.registry)).expect("旧备份对账失败");
        let old_settings = get_backend_settings(&old_conn).expect("读取旧库设置失败");
        assert_eq!(old_settings.retrieval.cloud_profile_id, None);
        assert_eq!(old_settings.retrieval.routing, "local_first");
        assert_eq!(old_settings.embedding.active_profile_id, None);
    }

    #[test]
    fn quiesce_for_restore_cancels_and_waits_for_both_lanes() {
        let cloud_gate = Arc::new(MockPauseGate::new());
        let transport =
            Arc::new(ScriptedCloudHttpTransport::with_pause_gate(Arc::clone(&cloud_gate)));
        let h = CloudHarness::with_transport(None, transport);
        h.build_local_full();
        cloud_gate.pause();

        let local_gate = Arc::new(MockPauseGate::new());
        local_gate.pause();
        register_shared(
            &h.registry,
            &h.local_profile,
            MockEmbeddingEngine::new("mock-local", 512)
                .with_pause_gate(Arc::clone(&local_gate)),
        );
        let local_start = h
            .service
            .start_index_build(&h.local_profile.id, "full")
            .expect("启动本地重建失败");
        assert!(local_gate.wait_until_arrived(1, Duration::from_secs(5)));

        let cloud_start = h
            .service
            .start_index_build_with_activation(&h.cloud_profile.id, "full", false, false)
            .expect("启动云端重建失败");
        assert!(cloud_gate.wait_until_arrived(1, Duration::from_secs(5)));

        let service = h.service.clone();
        let handle = thread::spawn(move || service.quiesce_for_restore());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let paused = {
                let state = h.service.inner.lock_state();
                state.local.paused && state.cloud.paused
            };
            if paused {
                break;
            }
            assert!(Instant::now() < deadline, "等待双通道暂停标记超时");
            thread::sleep(Duration::from_millis(5));
        }
        local_gate.resume();
        cloud_gate.resume();
        handle.join().expect("等待暂停线程失败").expect("暂停双通道应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));

        let conn = h.open();
        for task_id in [&local_start.task_id, &cloud_start.task_id] {
            let task = load_task_by_id(&conn, task_id)
                .expect("读取任务失败")
                .expect("任务应存在");
            assert_eq!(task.status, "cancelled");
        }
        h.service.resume_after_restore();
    }

    #[test]
    fn content_hooks_schedule_only_local_active_profile_and_keep_cloud_requests_unchanged() {
        use crate::commands::course_transfer::import_package_with_hooks;
        use crate::commands::note::{delete_note_with_hooks, save_note_with_hooks};
        use crate::models::course_transfer::{
            COURSE_PACKAGE_FORMAT, COURSE_PACKAGE_VERSION, CoursePackage, PackageCourse,
            PackageKnowledgePoint, PackageNote,
        };

        let h = CloudHarness::new(None);
        h.build_local_full();
        h.build_cloud_full();

        let conn = h.open();
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(
            settings.embedding.active_profile_id.as_deref(),
            Some(h.local_profile.id.as_str())
        );
        let base_local_builds = build_count(&conn, &h.local_profile.id);
        let base_cloud_builds = build_count(&conn, &h.cloud_profile.id);
        let base_cloud_chunks = count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败");
        assert_eq!(base_cloud_chunks, 3);
        drop(conn);
        let base_cloud_calls = h.transport.calls();

        let conn = h.open();
        save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "更新后的笔记正文".to_string(),
            Some(&h.service),
        )
        .expect("保存笔记应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        assert_eq!(build_count(&conn, &h.local_profile.id), base_local_builds + 1);
        assert_eq!(last_build(&conn, &h.local_profile.id).mode, "incremental");
        assert_eq!(last_build(&conn, &h.local_profile.id).status, "succeeded");
        assert_eq!(build_count(&conn, &h.cloud_profile.id), base_cloud_builds);
        assert_eq!(h.transport.calls(), base_cloud_calls);
        assert_eq!(
            require_profile_record(&conn, &h.local_profile.id)
                .expect("读取本地状态失败")
                .status
                .status,
            "ready"
        );
        assert_eq!(
            require_profile_record(&conn, &h.cloud_profile.id)
                .expect("读取云端状态失败")
                .status
                .status,
            "stale"
        );
        assert!(dirty_rows(&conn, &h.cloud_profile.id)
            .contains(&("note".to_string(), "n1".to_string())));
        drop(conn);

        let conn = h.open();
        conn.execute(
            "UPDATE knowledge_points SET title = '线性表移动' WHERE id = 'kp1'",
            [],
        )
        .expect("更新知识点失败");
        crate::rag::hooks::on_point_changed(&conn, "kp1", Some(&h.service))
            .expect("知识点变更钩子应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        assert_eq!(build_count(&conn, &h.local_profile.id), base_local_builds + 2);
        assert_eq!(build_count(&conn, &h.cloud_profile.id), base_cloud_builds);
        assert_eq!(h.transport.calls(), base_cloud_calls);
        assert!(dirty_rows(&conn, &h.cloud_profile.id)
            .contains(&("point".to_string(), "kp1".to_string())));
        drop(conn);

        let conn = h.open();
        delete_note_with_hooks(&conn, "n1", Some(&h.service)).expect("删除笔记应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        assert_eq!(build_count(&conn, &h.local_profile.id), base_local_builds + 3);
        assert_eq!(build_count(&conn, &h.cloud_profile.id), base_cloud_builds);
        assert_eq!(h.transport.calls(), base_cloud_calls);
        assert_eq!(
            require_profile_record(&conn, &h.local_profile.id)
                .expect("读取本地状态失败")
                .status
                .chunk_count,
            2
        );
        assert!(!dirty_rows(&conn, &h.cloud_profile.id)
            .contains(&("note".to_string(), "n1".to_string())));
        drop(conn);

        let package = CoursePackage {
            format: COURSE_PACKAGE_FORMAT.to_string(),
            version: COURSE_PACKAGE_VERSION,
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            course: PackageCourse {
                name: "操作系统".to_string(),
                description: "进程与线程".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            },
            knowledge_points: vec![PackageKnowledgePoint {
                id: "pkg-kp1".to_string(),
                parent_id: None,
                title: "进程调度".to_string(),
                description: "调度算法".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            notes: vec![PackageNote {
                id: "pkg-n1".to_string(),
                knowledge_point_id: "pkg-kp1".to_string(),
                title: "调度笔记".to_string(),
                content: "时间片轮转".to_string(),
                tags: Vec::new(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            relations: Vec::new(),
            relation_types: Vec::new(),
            material_links: Vec::new(),
            note_images: Default::default(),
            material_tags: Vec::new(),
            material_excerpts: Vec::new(),
        };
        let mut conn = h.open();
        import_package_with_hooks(&mut conn, package, Some(&h.service))
            .expect("导入课程包应成功");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        assert_eq!(build_count(&conn, &h.local_profile.id), base_local_builds + 4);
        assert_eq!(build_count(&conn, &h.cloud_profile.id), base_cloud_builds);
        assert_eq!(h.transport.calls(), base_cloud_calls);
        let local_status = require_profile_record(&conn, &h.local_profile.id)
            .expect("读取本地状态失败")
            .status;
        assert_eq!(local_status.status, "ready");
        assert_eq!(local_status.chunk_count, 5);
        assert_eq!(count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败"), 2);
        assert_eq!(
            require_profile_record(&conn, &h.cloud_profile.id)
                .expect("读取云端状态失败")
                .status
                .status,
            "stale"
        );
    }

    #[test]
    fn privacy_changes_clean_uploaded_cloud_chunks_and_query_filters_secondary_scope() {
        use crate::rag::embedding::encode_embedding_blob;
        use crate::rag::scope::SCOPE_CHANGED_STALE_MESSAGE;

        let h = CloudHarness::new(None);
        {
            let conn = h.open();
            conn.execute_batch(
                "
                INSERT INTO courses (id, name, description, created_at, updated_at)
                VALUES ('c2', '操作系统', '课程二', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z');
                INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
                VALUES ('kp2', 'c2', NULL, '进程', '进程定义', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z');
                INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                VALUES ('n2', 'kp2', '进程笔记', '进程正文', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
                INSERT INTO tags (id, name) VALUES ('t1', '仅本地标签');
                INSERT INTO note_tags (note_id, tag_id) VALUES ('n2', 't1');
                ",
            )
            .expect("写入第二条课程数据失败");
        }
        h.build_local_full();
        h.build_cloud_full();
        let mut conn = h.open();
        assert_eq!(count_chunks(&conn, &h.local_profile.id, 1).expect("统计本地块失败"), 6);
        assert_eq!(count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败"), 6);
        let calls_after_build = h.transport.calls();

        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_tag_ids": ["t1"] } }),
        )
        .expect("更新仅本地标签失败");
        assert_eq!(h.transport.calls(), calls_after_build, "隐私范围变更不得请求云端");
        let cloud_status = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端状态失败")
            .status;
        assert_eq!(cloud_status.status, "stale");
        assert_eq!(cloud_status.chunk_count, 5);
        assert_eq!(
            cloud_status.last_error.as_deref(),
            Some(SCOPE_CHANGED_STALE_MESSAGE)
        );
        let leaked_note_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = 1
                   AND source_kind = 'note' AND source_id = 'n2'",
                [&h.cloud_profile.id],
                |row| row.get(0),
            )
            .expect("统计云端笔记块失败");
        assert_eq!(leaked_note_chunks, 0);
        assert_eq!(count_chunks(&conn, &h.local_profile.id, 1).expect("统计本地块失败"), 6);
        assert_eq!(
            require_profile_record(&conn, &h.local_profile.id)
                .expect("读取本地状态失败")
                .status
                .status,
            "ready"
        );

        crate::rag::profiles::set_cloud_embedding_profile(&mut conn, Some(&h.cloud_profile.id))
            .expect("绑定云端索引失败");
        let result =
            crate::rag::retrieval::query_cloud_branch(&conn, &h.registry, "查询", Some(20))
                .expect("云端分支查询应成功");
        assert_eq!(result.hits.len(), 5);
        assert!(result.hits.iter().all(|hit| !(hit.source_kind == "note"
            && (hit.source_id == "n2" || hit.note_id.as_deref() == Some("n2")))));
        assert!(h.transport.calls() > calls_after_build);

        let calls_after_first_query = h.transport.calls();
        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c2"] } }),
        )
        .expect("更新仅本地课程失败");
        assert_eq!(
            h.transport.calls(),
            calls_after_first_query,
            "仅本地课程变更不得请求云端"
        );
        let cloud_status = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端状态失败")
            .status;
        assert_eq!(cloud_status.status, "stale");
        assert_eq!(cloud_status.chunk_count, 3);
        assert_eq!(
            cloud_status.last_error.as_deref(),
            Some(SCOPE_CHANGED_STALE_MESSAGE)
        );
        assert_eq!(count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败"), 3);
        assert_eq!(count_chunks(&conn, &h.local_profile.id, 1).expect("统计本地块失败"), 6);

        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES ('leak-n2', ?1, 1, 'note', 'n2', 'n2', 'kp2', 'c2', 0,
                     '标题', '仅本地笔记残留块', 'leak-hash', ?2, 1,
                     '2026-01-02T00:00:00Z')",
            params![
                h.cloud_profile.id,
                encode_embedding_blob(&vec![0.1f32; 16])
            ],
        )
        .expect("写入残留云端块失败");
        assert_eq!(count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败"), 4);
        let calls_before_query = h.transport.calls();
        let result =
            crate::rag::retrieval::query_cloud_branch(&conn, &h.registry, "查询", Some(20))
                .expect("云端分支查询应成功");
        assert!(h.transport.calls() > calls_before_query);
        assert_eq!(
            result.hits.len(),
            3,
            "查询时二次范围过滤应排除仍留在库中的仅本地课程块"
        );
        assert!(result.hits.iter().all(|hit| hit.course_id.as_deref() == Some("c1")));
        assert!(result
            .hits
            .iter()
            .all(|hit| hit.source_id != "n2" && hit.knowledge_point_id.as_deref() != Some("kp2")));
    }

    #[test]
    fn scope_expansion_refreshes_cloud_with_manual_full_scan_incremental() {
        use crate::models::rag::UpdateEmbeddingProfileInput;

        let h = CloudHarness::new(Some(vec!["c1".to_string()]));
        h.build_cloud_full();
        let conn = h.open();
        assert_eq!(count_chunks(&conn, &h.cloud_profile.id, 1).expect("统计云端块失败"), 3);
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '操作系统', '课程二', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z');
            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c2', NULL, '进程', '进程定义', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '进程笔记', '进程正文', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
            ",
        )
        .expect("写入范围扩展数据失败");
        let calls_after_build = h.transport.calls();
        let mut conn = h.open();
        let updated = crate::rag::profiles::update_embedding_profile(
            &mut conn,
            &UpdateEmbeddingProfileInput {
                profile_id: h.cloud_profile.id.clone(),
                label: None,
                chunk_size: None,
                chunk_overlap: None,
                allowed_course_ids: Some(vec!["c1".to_string(), "c2".to_string()]),
                allowed_tag_ids: None,
            },
        )
        .expect("更新云端索引范围失败");
        assert_eq!(updated.status, "stale");
        assert_eq!(updated.chunk_count, 3);
        assert_eq!(h.transport.calls(), calls_after_build, "仅扩展范围不得自动请求云端");
        drop(conn);

        h.service
            .start_index_build_with_options(&h.cloud_profile.id, "incremental", true)
            .expect("启动云端全量扫描增量失败");
        assert!(h.service.wait_until_idle(Duration::from_secs(10)));
        let conn = h.open();
        let record = require_profile_record(&conn, &h.cloud_profile.id)
            .expect("读取云端配置失败");
        assert_eq!(record.status.status, "ready");
        assert_eq!(record.status.chunk_count, 6);
        let active_generation = record.status.active_generation;
        assert_eq!(
            count_chunks(&conn, &h.cloud_profile.id, active_generation).expect("统计云端块失败"),
            6
        );
        let new_note_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks
                 WHERE profile_id = ?1 AND generation = ?2
                   AND source_kind = 'note' AND source_id = 'n2'",
                params![h.cloud_profile.id, active_generation],
                |row| row.get(0),
            )
            .expect("统计范围扩展笔记块失败");
        assert_eq!(new_note_chunks, 1);
        assert!(h.transport.calls() > calls_after_build);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings.embedding.active_profile_id, None);
        assert_eq!(settings.embedding.mode, "local");
    }
}
