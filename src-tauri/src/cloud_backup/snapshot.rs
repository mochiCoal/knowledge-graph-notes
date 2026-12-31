#![allow(dead_code)]

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{SecondsFormat, Utc};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::backup::SQLITE_HEADER;
use crate::db::{TableCounts, current_schema_version, open_connection, table_counts};
use crate::models::cloud_backup::{
    CloudBackupCounts, CloudBackupEncryptionInfo, CloudBackupSnapshotMeta,
};

pub(crate) const CLOUD_BUSY_ERROR: &str = "CLOUD_BUSY: 已有备份或恢复任务运行";
pub(crate) const EMPTY_DATABASE_NOTICE: &str = "当前没有业务数据";
pub(crate) const LARGE_SNAPSHOT_THRESHOLD_BYTES: u64 = 100 * 1024 * 1024;

const SNAPSHOT_FORMAT_VERSION: i64 = 1;
const SNAPSHOT_WORK_DIR_NAME: &str = "cloud-backup";

const CORE_REQUIRED_TABLES: &[&str] = &[
    "courses",
    "knowledge_points",
    "notes",
    "tags",
    "note_tags",
    "knowledge_relations",
    "relation_types",
    "relation_suggestions",
    "app_settings",
    "inference_providers",
    "embedding_profiles",
    "cloud_backup_configs",
    "review_settings",
    "review_cards",
    "review_states",
    "review_logs",
];

const RAG_DERIVED_TABLES: &[&str] = &[
    "rag_chunks",
    "rag_index_builds",
    "rag_dirty_sources",
    "rag_index_status",
];

const MATERIAL_DERIVED_TABLES: &[&str] = &[
    "material_extraction_state",
    "material_sections",
    "material_index_state",
    "material_ocr_pages",
];

const CLOUD_LOCAL_TABLES: &[&str] = &[
    "cloud_backup_runs",
    "cloud_backup_snapshots",
    "cloud_backup_status",
];

const SOURCE_REQUIRED_TABLES: &[&str] = &[
    "courses",
    "knowledge_points",
    "notes",
    "tags",
    "note_tags",
    "knowledge_relations",
    "relation_types",
    "relation_suggestions",
    "app_settings",
    "inference_providers",
    "embedding_profiles",
    "cloud_backup_configs",
    "rag_chunks",
    "rag_index_builds",
    "rag_dirty_sources",
    "rag_index_status",
    "cloud_backup_runs",
    "cloud_backup_snapshots",
    "cloud_backup_status",
    "review_settings",
    "review_cards",
    "review_states",
    "review_logs",
];

// 扩展此清单会改变 v2 内容指纹；schema 升到 v8 后首次备份会重新生成一次，
// 不应误判为数据变更。
const FINGERPRINT_TABLES: &[&str] = &[
    "courses",
    "knowledge_points",
    "notes",
    "tags",
    "note_tags",
    "knowledge_relations",
    "relation_types",
    "relation_suggestions",
    "app_settings",
    "inference_providers",
    "embedding_profiles",
    "cloud_backup_configs",
    "review_settings",
    "review_cards",
    "review_states",
    "review_logs",
    "note_versions",
    "note_trash",
    "trash_subtrees",
    "ai_card_proposals",
    "materials",
    "material_pdf_outlines",
];

const DEVICE_ID_SETTING_KEY: &str = "cloud_backup.device_id";
const DEVICE_LABEL_SETTING_KEY: &str = "cloud_backup.device_label";
const ACTIVE_PROFILE_SETTING_KEY: &str = "embedding.active_profile_id";

static SNAPSHOT_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct SnapshotFlightGuard;

impl Drop for SnapshotFlightGuard {
    fn drop(&mut self) {
        SNAPSHOT_IN_FLIGHT.store(false, Ordering::Release);
    }
}

fn acquire_snapshot_flight() -> Result<SnapshotFlightGuard, String> {
    SNAPSHOT_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .map(|_| SnapshotFlightGuard)
        .map_err(|_| CLOUD_BUSY_ERROR.to_string())
}

fn snapshot_error(detail: impl AsRef<str>) -> String {
    format!("生成云端快照失败：{}", detail.as_ref())
}

/// 内容指纹与跳过判定所用的请求参数
#[derive(Debug, Clone)]
pub(crate) struct SnapshotRequest {
    pub include_rag_index: bool,
    pub device_id: String,
    pub device_label: String,
    pub force: bool,
    pub last_fingerprint: Option<String>,
}

impl SnapshotRequest {
    pub(crate) fn new(
        device_id: impl Into<String>,
        device_label: impl Into<String>,
        include_rag_index: bool,
    ) -> Self {
        Self {
            include_rag_index,
            device_id: device_id.into(),
            device_label: device_label.into(),
            force: false,
            last_fingerprint: None,
        }
    }
}

/// 临时快照文件；离开作用域时自动删除整个临时工作目录
#[derive(Debug)]
pub(crate) struct TempSnapshotFile {
    run_dir: PathBuf,
    path: PathBuf,
}

impl TempSnapshotFile {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempSnapshotFile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.run_dir);
    }
}

/// 快照生成结果
#[derive(Debug)]
pub(crate) enum SnapshotOutcome {
    Skipped { content_fingerprint: String },
    Ready(SnapshotDraft),
}

/// 可直接交给压缩 / 加密阶段的裁剪后快照与待补全元数据
#[derive(Debug)]
pub(crate) struct SnapshotDraft {
    temp: TempSnapshotFile,
    pub meta: CloudBackupSnapshotMeta,
    pub content_fingerprint: String,
    pub counts: CloudBackupCounts,
    pub empty_database: bool,
    pub size_warning: Option<String>,
}

impl SnapshotDraft {
    pub(crate) fn path(&self) -> &Path {
        self.temp.path()
    }
}

struct BuiltSnapshot {
    meta: CloudBackupSnapshotMeta,
    counts: CloudBackupCounts,
    empty_database: bool,
    size_warning: Option<String>,
}

pub(crate) fn should_skip_by_fingerprint(
    last_fingerprint: Option<&str>,
    current_fingerprint: &str,
    force: bool,
) -> bool {
    if force {
        return false;
    }
    last_fingerprint.is_some_and(|previous| {
        let previous = previous.trim();
        !previous.is_empty() && previous == current_fingerprint
    })
}

pub(crate) fn snapshot_size_warning(size_bytes: u64, threshold_bytes: u64) -> Option<String> {
    if size_bytes <= threshold_bytes {
        return None;
    }
    let megabytes = size_bytes as f64 / (1024.0 * 1024.0);
    Some(format!(
        "当前数据库较大（约 {megabytes:.1} MB），备份上传与恢复可能需要较长时间"
    ))
}

fn create_snapshot_work_dir(cache_dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let work_root = cache_dir.join(SNAPSHOT_WORK_DIR_NAME);
    fs::create_dir_all(&work_root)
        .map_err(|e| snapshot_error(format!("创建快照缓存目录失败：{e}")))?;
    let run_dir = work_root.join(format!("tmp-{}", Uuid::new_v4()));
    fs::create_dir(&run_dir).map_err(|e| snapshot_error(format!("创建临时快照目录失败：{e}")))?;
    let snapshot_path = run_dir.join("snapshot.db");
    Ok((run_dir, snapshot_path))
}

fn check_sqlite_header(path: &Path) -> Result<(), String> {
    let mut file =
        fs::File::open(path).map_err(|e| snapshot_error(format!("打开快照文件失败：{e}")))?;
    let mut header = [0_u8; 16];
    file.read_exact(&mut header)
        .map_err(|_| snapshot_error("快照文件不完整"))?;
    if &header != SQLITE_HEADER {
        return Err(snapshot_error("快照文件不是有效的 SQLite 数据库"));
    }
    Ok(())
}

fn check_quick_check(conn: &Connection, context: &str) -> Result<(), String> {
    let mut stmt = conn
        .prepare("PRAGMA quick_check")
        .map_err(|e| snapshot_error(format!("执行 {context} 完整性校验失败：{e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| snapshot_error(format!("执行 {context} 完整性校验失败：{e}")))?;
    let mut results = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| snapshot_error(format!("读取 {context} 完整性校验结果失败：{e}")))?
    {
        let value: String = row
            .get(0)
            .map_err(|e| snapshot_error(format!("读取 {context} 完整性校验结果失败：{e}")))?;
        results.push(value);
    }
    if results.len() == 1 && results[0].eq_ignore_ascii_case("ok") {
        return Ok(());
    }
    let detail = if results.is_empty() {
        "未返回校验结果".to_string()
    } else {
        results.join("; ")
    };
    Err(snapshot_error(format!(
        "{context}完整性校验失败：{detail}"
    )))
}

fn table_names(conn: &Connection) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .map_err(|e| snapshot_error(format!("读取快照表结构失败：{e}")))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| snapshot_error(format!("读取快照表结构失败：{e}")))?;
    rows.collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(|e| snapshot_error(format!("读取快照表结构失败：{e}")))
}

fn validate_required_tables(
    conn: &Connection,
    required: &[&str],
    context: &str,
) -> Result<(), String> {
    let existing = table_names(conn)?;
    let missing: Vec<&str> = required
        .iter()
        .copied()
        .filter(|table| !existing.contains(*table))
        .collect();
    if !missing.is_empty() {
        return Err(snapshot_error(format!(
            "{context}缺少必要的表（{}）",
            missing.join("、")
        )));
    }
    Ok(())
}

fn validate_absent_tables(
    conn: &Connection,
    forbidden: &[&str],
    context: &str,
) -> Result<(), String> {
    let existing = table_names(conn)?;
    let present: Vec<&str> = forbidden
        .iter()
        .copied()
        .filter(|table| existing.contains(*table))
        .collect();
    if !present.is_empty() {
        return Err(snapshot_error(format!(
            "{context}仍包含表（{}）",
            present.join("、")
        )));
    }
    Ok(())
}

fn validate_snapshot_integrity(
    conn: &Connection,
    path: &Path,
    context: &str,
) -> Result<(), String> {
    check_sqlite_header(path)?;
    check_quick_check(conn, context)
}

fn prune_snapshot(conn: &Connection, include_rag_index: bool) -> Result<(), String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| snapshot_error(format!("开始裁剪快照失败：{e}")))?;

    if !include_rag_index {
        for table in RAG_DERIVED_TABLES {
            tx.execute(&format!("DROP TABLE IF EXISTS \"{table}\""), [])
                .map_err(|e| snapshot_error(format!("裁剪 RAG 索引表 {table} 失败：{e}")))?;
        }
        tx.execute(
            "UPDATE app_settings SET value = 'null' WHERE key = ?1",
            [ACTIVE_PROFILE_SETTING_KEY],
        )
        .map_err(|e| snapshot_error(format!("清空当前生效嵌入配置失败：{e}")))?;
    }

    tx.execute("DROP VIEW IF EXISTS material_search_sections", [])
        .map_err(|e| snapshot_error(format!("裁剪资料搜索视图失败：{e}")))?;
    for table in MATERIAL_DERIVED_TABLES {
        tx.execute(&format!("DROP TABLE IF EXISTS \"{table}\""), [])
            .map_err(|e| snapshot_error(format!("裁剪资料全文索引表 {table} 失败：{e}")))?;
    }

    for table in CLOUD_LOCAL_TABLES {
        tx.execute(&format!("DROP TABLE IF EXISTS \"{table}\""), [])
            .map_err(|e| snapshot_error(format!("裁剪云端备份本地表 {table} 失败：{e}")))?;
    }

    tx.execute(
        "DELETE FROM app_settings WHERE key IN (?1, ?2)",
        params![DEVICE_ID_SETTING_KEY, DEVICE_LABEL_SETTING_KEY],
    )
    .map_err(|e| snapshot_error(format!("清除快照中的设备身份失败：{e}")))?;

    tx.execute("UPDATE cloud_backup_configs SET enabled = 0", [])
        .map_err(|e| snapshot_error(format!("暂停快照中的云端备份配置失败：{e}")))?;

    tx.commit()
        .map_err(|e| snapshot_error(format!("提交快照裁剪失败：{e}")))?;
    Ok(())
}

fn business_counts(conn: &Connection) -> Result<CloudBackupCounts, String> {
    let counts: TableCounts = table_counts(conn)?;
    Ok(CloudBackupCounts {
        course_count: counts.course_count,
        knowledge_point_count: counts.knowledge_point_count,
        note_count: counts.note_count,
        tag_count: counts.tag_count,
        relation_count: counts.relation_count,
    })
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

#[derive(Debug, Clone)]
struct ColumnInfo {
    name: String,
    decl_type: String,
    pk: i64,
}

fn load_table_columns(conn: &Connection, table: &str) -> Result<Vec<ColumnInfo>, String> {
    let sql = format!("PRAGMA table_info({})", quote_identifier(table));
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| snapshot_error(format!("读取表 {table} 结构失败：{e}")))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ColumnInfo {
                name: row.get(1)?,
                decl_type: row
                    .get::<_, Option<String>>(2)?
                    .unwrap_or_default(),
                pk: row.get(5)?,
            })
        })
        .map_err(|e| snapshot_error(format!("读取表 {table} 结构失败：{e}")))?;
    let columns = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| snapshot_error(format!("读取表 {table} 结构失败：{e}")))?;
    if columns.is_empty() {
        return Err(snapshot_error(format!("表 {table} 不存在或没有列")));
    }
    Ok(columns)
}

fn write_length_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

fn write_tagged(hasher: &mut Sha256, tag: &[u8], value: &[u8]) {
    write_length_prefixed(hasher, tag);
    write_length_prefixed(hasher, value);
}

fn hash_sql_value(hasher: &mut Sha256, value: ValueRef<'_>) {
    match value {
        ValueRef::Null => {
            hasher.update([0_u8]);
        }
        ValueRef::Integer(number) => {
            hasher.update([1_u8]);
            write_length_prefixed(hasher, &number.to_be_bytes());
        }
        ValueRef::Real(number) => {
            hasher.update([2_u8]);
            write_length_prefixed(hasher, &number.to_bits().to_be_bytes());
        }
        ValueRef::Text(text) => {
            hasher.update([3_u8]);
            write_length_prefixed(hasher, text);
        }
        ValueRef::Blob(bytes) => {
            hasher.update([4_u8]);
            write_length_prefixed(hasher, bytes);
        }
    }
}

/// 对快照最终保留的业务 / 配置表按主键升序逐行计算内容指纹。
pub(crate) fn compute_content_fingerprint(conn: &Connection) -> Result<String, String> {
    let mut hasher = Sha256::new();
    write_tagged(
        &mut hasher,
        b"fingerprint-format",
        b"kgn-content-fingerprint-v2",
    );

    // 带图的新快照必须区别于只保存了 Markdown 链接的旧快照。
    // 没有图片时保留原来的指纹，避免无变化的备份被重复上传。
    let image_table = conn.table_exists(None, "note_images_v1")
        .map_err(|e| snapshot_error(e.to_string()))?
        .then_some("note_images_v1");
    for table in FINGERPRINT_TABLES.iter().copied().chain(image_table) {
        let columns = load_table_columns(conn, table)?;
        write_tagged(&mut hasher, b"table", table.as_bytes());

        for column in &columns {
            write_tagged(&mut hasher, b"column", column.name.as_bytes());
            write_tagged(&mut hasher, b"declared-type", column.decl_type.as_bytes());
            hasher.update(column.pk.to_be_bytes());
        }

        let mut primary_keys: Vec<&ColumnInfo> =
            columns.iter().filter(|column| column.pk > 0).collect();
        primary_keys.sort_by_key(|column| column.pk);
        if primary_keys.is_empty() {
            return Err(snapshot_error(format!(
                "表 {table} 缺少主键，无法计算稳定指纹"
            )));
        }

        let select_list = columns
            .iter()
            .map(|column| quote_identifier(&column.name))
            .collect::<Vec<_>>()
            .join(", ");
        let order_list = primary_keys
            .iter()
            .map(|column| format!("{} ASC", quote_identifier(&column.name)))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT {select_list} FROM {} ORDER BY {order_list}",
            quote_identifier(table)
        );

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| snapshot_error(format!("读取表 {table} 数据失败：{e}")))?;
        let mut rows = stmt
            .query([])
            .map_err(|e| snapshot_error(format!("读取表 {table} 数据失败：{e}")))?;
        let mut row_count = 0_usize;
        while let Some(row) = rows
            .next()
            .map_err(|e| snapshot_error(format!("读取表 {table} 数据失败：{e}")))?
        {
            hasher.update([0x52_u8]);
            for index in 0..columns.len() {
                let value = row
                    .get_ref(index)
                    .map_err(|e| snapshot_error(format!("读取表 {table} 字段失败：{e}")))?;
                hash_sql_value(&mut hasher, value);
            }
            hasher.update([0xFE_u8]);
            row_count += 1;
        }
        hasher.update((row_count as u64).to_be_bytes());
    }

    Ok(format!("{:x}", hasher.finalize()))
}

fn build_snapshot_file(
    db_path: &Path,
    snapshot_path: &Path,
    request: &SnapshotRequest,
    device_id: &str,
    device_label: &str,
) -> Result<BuiltSnapshot, String> {
    let source_conn = open_connection(db_path)
        .map_err(|e| snapshot_error(format!("打开源数据库失败：{e}")))?;
    let snapshot_path_str = snapshot_path
        .to_str()
        .ok_or_else(|| snapshot_error("缓存路径包含无法识别的字符"))?;

    let _guard = crate::materials::FILES.lock().map_err(|e|snapshot_error(e.to_string()))?;
    source_conn
        .execute("VACUUM INTO ?1", [snapshot_path_str])
        .map_err(|e| snapshot_error(format!("VACUUM INTO 生成快照副本失败：{e}")))?;
    drop(source_conn);

    check_sqlite_header(snapshot_path)?;
    let copy_conn = open_connection(snapshot_path)
        .map_err(|e| snapshot_error(format!("打开快照副本失败：{e}")))?;

    validate_snapshot_integrity(&copy_conn, snapshot_path, "快照副本")?;
    validate_required_tables(&copy_conn, SOURCE_REQUIRED_TABLES, "快照副本")?;

    prune_snapshot(&copy_conn, request.include_rag_index)?;
    crate::materials::pack(&copy_conn, db_path, true).map_err(snapshot_error)?;
    // 先按本机设置移除未启用云备份的课程资料及分屏草稿，再收集剩余图片。
    crate::note_images::pack_cloud(&copy_conn, db_path).map_err(snapshot_error)?;
    let counts_before_vacuum = business_counts(&copy_conn)?;

    copy_conn
        .execute_batch("VACUUM;")
        .map_err(|e| snapshot_error(format!("回收快照空间失败：{e}")))?;

    validate_snapshot_integrity(&copy_conn, snapshot_path, "裁剪后的快照")?;
    validate_required_tables(&copy_conn, CORE_REQUIRED_TABLES, "裁剪后的快照")?;
    if request.include_rag_index {
        validate_required_tables(&copy_conn, RAG_DERIVED_TABLES, "裁剪后的快照")?;
    } else {
        validate_absent_tables(
            &copy_conn,
            RAG_DERIVED_TABLES,
            "裁剪后的快照不应包含 RAG 索引表",
        )?;
    }
    validate_absent_tables(
        &copy_conn,
        MATERIAL_DERIVED_TABLES,
        "裁剪后的快照不应包含资料全文索引表",
    )?;
    validate_absent_tables(
        &copy_conn,
        CLOUD_LOCAL_TABLES,
        "裁剪后的快照不应包含云端备份本地状态表",
    )?;

    let counts = business_counts(&copy_conn)?;
    if counts != counts_before_vacuum {
        return Err(snapshot_error("VACUUM 后业务表计数发生变化"));
    }

    let content_fingerprint = compute_content_fingerprint(&copy_conn)?;
    drop(copy_conn);

    let snapshot_size = fs::metadata(snapshot_path)
        .map_err(|e| snapshot_error(format!("读取快照文件信息失败：{e}")))?
        .len();
    let size_bytes = i64::try_from(snapshot_size)
        .map_err(|_| snapshot_error("快照文件体积超出支持范围"))?;
    let size_warning = snapshot_size_warning(snapshot_size, LARGE_SNAPSHOT_THRESHOLD_BYTES);

    let now = Utc::now();
    let created_at = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let stamp = now.format("%Y%m%dT%H%M%SZ");
    let id = Uuid::new_v4().to_string();
    let short_random = Uuid::new_v4().simple().to_string();
    let file = format!("snapshots/kgn-{stamp}-{}.db.age", &short_random[..8]);

    let empty_database = counts.course_count == 0
        && counts.knowledge_point_count == 0
        && counts.note_count == 0
        && counts.tag_count == 0
        && counts.relation_count == 0;

    let meta = CloudBackupSnapshotMeta {
        format: SNAPSHOT_FORMAT_VERSION,
        id,
        file,
        size_bytes,
        sha256: String::new(),
        content_fingerprint: content_fingerprint.clone(),
        created_at,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: current_schema_version(),
        device_id: device_id.to_string(),
        device_label: device_label.to_string(),
        counts: counts.clone(),
        encryption: CloudBackupEncryptionInfo::default(),
        rag_index_included: Some(request.include_rag_index),
        size_warning: size_warning.clone(),
    };

    Ok(BuiltSnapshot {
        meta,
        counts,
        empty_database,
        size_warning,
    })
}

pub(crate) fn create_snapshot(
    db_path: &Path,
    cache_dir: &Path,
    request: &SnapshotRequest,
) -> Result<SnapshotOutcome, String> {
    let device_id = request.device_id.trim();
    if device_id.is_empty() {
        return Err(snapshot_error("设备 ID 不能为空"));
    }
    let device_label = request.device_label.trim();
    let device_label = if device_label.is_empty() {
        crate::cloud_backup::config::default_device_label()
    } else {
        device_label.to_string()
    };

    let _flight = acquire_snapshot_flight()?;

    if !db_path.is_file() {
        return Err(snapshot_error(format!(
            "数据库文件不存在：{}",
            db_path.display()
        )));
    }

    let (run_dir, snapshot_path) = create_snapshot_work_dir(cache_dir)?;
    let build_result = build_snapshot_file(
        db_path,
        &snapshot_path,
        request,
        device_id,
        &device_label,
    );

    match build_result {
        Err(error) => {
            let _ = fs::remove_dir_all(&run_dir);
            Err(error)
        }
        Ok(built) => {
            if should_skip_by_fingerprint(
                request.last_fingerprint.as_deref(),
                &built.meta.content_fingerprint,
                request.force,
            ) {
                let _ = fs::remove_dir_all(&run_dir);
                return Ok(SnapshotOutcome::Skipped {
                    content_fingerprint: built.meta.content_fingerprint,
                });
            }
            let content_fingerprint = built.meta.content_fingerprint.clone();
            Ok(SnapshotOutcome::Ready(SnapshotDraft {
                temp: TempSnapshotFile {
                    run_dir,
                    path: snapshot_path,
                },
                meta: built.meta,
                content_fingerprint,
                counts: built.counts,
                empty_database: built.empty_database,
                size_warning: built.size_warning,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::settings::ensure_defaults;
    use crate::db::run_migrations;
    use rusqlite::OptionalExtension;
    use std::path::PathBuf;
    use std::sync::MutexGuard;

    struct Fixture {
        root: PathBuf,
        db_path: PathBuf,
        cache_dir: PathBuf,
        conn: Connection,
        _test_guard: MutexGuard<'static, ()>,
    }

    impl Fixture {
        fn new() -> Self {
            let test_guard = crate::cloud_backup::TEST_FLIGHT_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let root =
                std::env::temp_dir().join(format!("kgn-cloud-snapshot-{}", Uuid::new_v4()));
            let db_dir = root.join("appdata");
            let cache_dir = root.join("cache");
            fs::create_dir_all(&db_dir).expect("创建数据目录失败");
            fs::create_dir_all(&cache_dir).expect("创建缓存目录失败");
            let db_path = db_dir.join("knowledge_graph.db");
            let conn = open_connection(&db_path).expect("打开数据库失败");
            run_migrations(&conn).expect("执行迁移失败");
            ensure_defaults(&conn).expect("写入默认设置失败");
            Self {
                root,
                db_path,
                cache_dir,
                conn,
                _test_guard: test_guard,
            }
        }

        fn request(&self, include_rag_index: bool) -> SnapshotRequest {
            SnapshotRequest::new("device-1", "办公室电脑", include_rag_index)
        }

        fn work_root(&self) -> PathBuf {
            self.cache_dir.join(SNAPSHOT_WORK_DIR_NAME)
        }

        fn temp_entry_count(&self) -> usize {
            let work_root = self.work_root();
            if !work_root.exists() {
                return 0;
            }
            fs::read_dir(work_root)
                .expect("读取缓存目录失败")
                .count()
        }

        fn table_exists(&self, conn: &Connection, table: &str) -> bool {
            conn.query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |_| Ok(()),
            )
            .optional()
            .expect("查询表是否存在失败")
            .is_some()
        }

        fn count(&self, conn: &Connection, table: &str) -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("统计表失败")
        }

        fn setting(&self, conn: &Connection, key: &str) -> Option<String> {
            conn.query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()
            .expect("读取设置失败")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn seed_business(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '基础课程', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '操作系统', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '链表', '线性结构', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp2', 'c1', 'kp1', '双向链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '插入 O(1)', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n2', 'kp2', '双向链表笔记', '前后指针', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO tags (id, name) VALUES ('t1', '重点');
            INSERT INTO tags (id, name) VALUES ('t2', '难点');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n2', 't2');

            INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
            VALUES ('r1', 'kp1', 'kp2', 'contains', '链表包含双向链表', '2026-01-01T00:00:00Z');

            INSERT INTO relation_suggestions
                (id, source_id, target_id, relation_type, score, reasons, status, created_at, updated_at)
            VALUES ('s1', 'kp1', 'kp2', 'related', 0.8, '[\"标题相似\"]', 'pending',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入业务数据失败");
    }

    fn seed_rag(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO embedding_profiles
                (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap,
                 scope, created_at, updated_at)
            VALUES ('p1', 'builtin-local-onnx', '本地索引配置', 'bge-small-zh-v1.5', 512, 1,
                    400, 50, 'all', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO rag_index_status
                (profile_id, status, active_generation, chunk_count, updated_at)
            VALUES ('p1', 'ready', 1, 1, '2026-01-01T00:00:00Z');

            INSERT INTO rag_index_builds
                (id, profile_id, generation, mode, status, processed_chunks, total_chunks,
                 embedded_chunks, started_at, updated_at)
            VALUES ('b1', 'p1', 1, 'full', 'succeeded', 1, 1, 1,
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
            VALUES ('p1', 'note', 'n1', '2026-01-01T00:00:00Z');

            INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
            VALUES ('ch1', 'p1', 1, 'note', 'n1', 'n1', 'kp1', 'c1', 0, '链表笔记',
                    '插入 O(1)', 'hash-1', X'0000', 2, '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入 RAG 数据失败");
    }

    fn seed_cloud_and_settings(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO cloud_backup_configs
                (id, provider, label, endpoint, remote_path, username, password_ref, passphrase_ref,
                 encryption_mode, enabled, interval_minutes, retention_count, retention_days,
                 include_rag_index, timeout_ms, allow_insecure_http, created_at, updated_at)
            VALUES ('cfg-1', 'webdav', '我的云端备份', 'https://dav.example.com/dav',
                    'knowledge-graph-notes', 'alice',
                    'kgn:cloud-backup:cfg-1:password', 'kgn:cloud-backup:cfg-1:passphrase',
                    'age_passphrase', 1, 60, 10, 7, 0, 60000, 0,
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO cloud_backup_status
                (config_id, last_attempt_at, last_error, next_run_at, retry_count, updated_at)
            VALUES ('cfg-1', '2026-01-01T01:00:00Z', '旧错误', '2026-01-01T02:00:00Z', 1,
                    '2026-01-01T01:00:00Z');

            INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
            VALUES ('run-1', 'cfg-1', 'manual', 'succeeded', '2026-01-01T01:00:00Z');

            INSERT INTO cloud_backup_snapshots
                (config_id, snapshot_id, remote_key, meta_key, file_hash, content_fingerprint,
                 size_bytes, app_version, schema_version, device_id, created_at, uploaded_at)
            VALUES ('cfg-1', 'snap-1', 'devices/device-1/snapshots/a.db.age', NULL, 'hash-1',
                    'fp-1', 100, '1.0.0', 4, 'device-1',
                    '2026-01-01T01:00:00Z', '2026-01-01T01:01:00Z');

            UPDATE app_settings SET value = '\"p1\"', updated_at = '2026-01-01T00:00:00Z'
            WHERE key = 'embedding.active_profile_id';

            INSERT INTO app_settings (key, value, updated_at)
            VALUES ('cloud_backup.device_id', '\"device-1\"', '2026-01-01T00:00:00Z');
            INSERT INTO app_settings (key, value, updated_at)
            VALUES ('cloud_backup.device_label', '\"办公室电脑\"', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入云端备份与设置数据失败");
    }

    fn seed_review(conn: &Connection) {
        conn.execute_batch(
            "
            UPDATE review_settings
               SET desired_retention = 0.85, updated_at = '2026-01-01T00:00:00Z'
             WHERE id = 1;

            INSERT INTO review_cards
                (id, note_id, kind, cloze_index, block_index, heading_path,
                 front_md, back_md, content_hash, front_hash, status, orphaned_at,
                 created_at, updated_at)
            VALUES ('rc1', 'n1', 'basic', 0, 0, '链表笔记',
                    '链表插入复杂度？', 'O(1)', 'content-hash-1', 'front-hash-1',
                    'active', NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO review_states
                (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                 difficulty, interval_days, reps, lapses, model_version, updated_at)
            VALUES ('rc1', 'learning', '2026-01-02T00:00:00Z', '2026-01-01T00:00:00Z',
                    1.0, 1.0, 5.0, 1, 1, 0, 'fsrs-7', '2026-01-01T00:00:00Z');

            INSERT INTO review_logs
                (id, card_id, request_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                 state_before, state_after, model_version, parameters_hash)
            VALUES ('rl1', 'rc1', 'req-1', 3, 'new', 'learning',
                    '2026-01-01T00:00:00Z', '2026-01-01', 0, 1, 100,
                    NULL, '{}', 'fsrs-7', 'hash');
            ",
        )
        .expect("写入复习测试数据失败");
    }

    fn seed_all(conn: &Connection) {
        seed_business(conn);
        seed_rag(conn);
        seed_cloud_and_settings(conn);
        seed_review(conn);
    }

    fn ready_snapshot(
        fixture: &Fixture,
        request: &SnapshotRequest,
    ) -> SnapshotDraft {
        match create_snapshot(&fixture.db_path, &fixture.cache_dir, request)
            .expect("生成快照失败")
        {
            SnapshotOutcome::Ready(draft) => draft,
            SnapshotOutcome::Skipped { .. } => panic!("预期生成快照而不是跳过"),
        }
    }

    fn fingerprint_for(fixture: &Fixture, include_rag_index: bool) -> String {
        let draft = ready_snapshot(fixture, &fixture.request(include_rag_index));
        let fingerprint = draft.content_fingerprint.clone();
        drop(draft);
        fingerprint
    }

    #[test]
    fn note_images_affect_fingerprint_and_follow_retained_drafts() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);
        let png = include_bytes!("../../icons/32x32.png");
        let note = crate::note_images::test_image(&fixture.db_path, png);
        let draft = crate::note_images::test_image(&fixture.db_path, include_bytes!("../../icons/128x128.png"));
        fixture.conn.execute("UPDATE notes SET content=?1", [format!("![图]({note})")]).unwrap();
        let base = fixture.db_path.with_file_name("materials");
        fs::create_dir_all(base.join("originals")).unwrap();
        let key = format!("{:x}", Sha256::digest(b"md"));
        fs::write(base.join("originals").join(&key), b"md").unwrap();
        fixture.conn.execute(
            "INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
             VALUES('m1','c1','n.md','n.md','md',2,?1,'t','t')", [&key],
        ).unwrap();
        fixture.conn.execute("INSERT INTO material_note_drafts VALUES('m1',?1,'t')",
            [format!("![草稿图]({draft})")]).unwrap();
        let snapshot = ready_snapshot(&fixture, &fixture.request(false));
        let c = open_connection(snapshot.path()).unwrap();
        assert_eq!(fixture.count(&c, "note_images_v1"), 1);
        assert_eq!(c.query_row("SELECT data FROM note_images_v1", [], |r| r.get::<_, Vec<u8>>(0)).unwrap(), png);
        c.execute_batch("DROP TABLE note_images_v1").unwrap();
        let links_only = compute_content_fingerprint(&c).unwrap();
        assert_ne!(snapshot.content_fingerprint, links_only);
        assert_eq!(snapshot.content_fingerprint, fingerprint_for(&fixture, false));
        fs::write(base.join("cloud-opt-in"), b"yes").unwrap();
        let full = ready_snapshot(&fixture, &fixture.request(false));
        let restored = fixture.root.join("new-device").join("restored.db");
        fs::create_dir_all(restored.parent().unwrap()).unwrap();
        crate::backup::replace_database(full.path(), &restored).unwrap();
        for link in [note, draft] {
            assert_eq!(fs::read(restored.parent().unwrap().join(&link)).unwrap(),
                fs::read(fixture.db_path.parent().unwrap().join(link)).unwrap());
        }
    }

    #[test]
    fn materials_are_opt_in_and_only_real_changes_affect_snapshots() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);
        let baseline = fingerprint_for(&fixture, false);
        let base = fixture.db_path.with_file_name("materials");
        fs::create_dir_all(base.join("originals")).unwrap();
        let key = format!("{:x}", Sha256::digest(b"p0"));
        fs::write(base.join("originals").join(&key), b"p0").unwrap();
        fixture.conn.execute(
            "INSERT INTO materials (id,course_id,name,original,kind,size,digest,created_at,updated_at)
             VALUES('m1','c1','t.txt','t.txt','txt',2,?1,'t','t')", [&key],
        ).unwrap();
        fixture.conn.execute("INSERT INTO material_pdf_outlines VALUES('m1',?1,2,1,1,'current','previous','operation','hash','t')", [&key]).unwrap();
        assert_eq!(baseline, fingerprint_for(&fixture, false));
        {
            let excluded = ready_snapshot(&fixture,&fixture.request(false));
            assert_eq!(fixture.count(&open_connection(excluded.path()).unwrap(),"material_pdf_outlines"),0);
        }
        fs::write(base.join("cloud-opt-in"), b"yes").unwrap();
        let enabled = fingerprint_for(&fixture, false);
        assert_ne!(baseline, enabled);
        fixture.conn.execute("UPDATE material_pdf_outlines SET current_json='revised'", []).unwrap();
        let revised = fingerprint_for(&fixture,false);
        assert_ne!(enabled,revised);
        let enabled = revised;
        fs::create_dir_all(base.join("previews")).unwrap();
        fs::write(base.join("previews/page"), b"cache").unwrap();
        assert_eq!(enabled, fingerprint_for(&fixture, false));
        fixture.conn.execute("UPDATE materials SET name='renamed.txt'", []).unwrap();
        let draft = ready_snapshot(&fixture, &fixture.request(false));
        assert_ne!(enabled, draft.content_fingerprint);
        let restored = fixture.root.join("other").join("new.db");
        fs::create_dir_all(restored.parent().unwrap()).unwrap();
        crate::backup::replace_database(draft.path(), &restored).unwrap();
        assert_eq!(fs::read(restored.with_file_name("materials").join("originals").join(key)).unwrap(), b"p0");
        let c = open_connection(&restored).unwrap();
        assert_eq!(c.query_row("SELECT current_json||previous_json FROM material_pdf_outlines",[], |r|r.get::<_,String>(0)).unwrap(),"revisedprevious");
    }

    #[test]
    fn default_snapshot_prunes_rag_and_local_state_and_matches_business_counts() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);

        let draft = ready_snapshot(&fixture, &fixture.request(false));
        let path = draft.path().to_path_buf();
        assert!(path.is_file());

        let snapshot_conn = open_connection(&path).expect("打开快照检查失败");
        check_sqlite_header(&path).expect("文件头应有效");
        check_quick_check(&snapshot_conn, "测试快照").expect("quick_check 应通过");

        for table in CORE_REQUIRED_TABLES {
            assert!(
                fixture.table_exists(&snapshot_conn, table),
                "核心表 {table} 应保留"
            );
        }
        for table in ["review_settings", "review_cards", "review_states", "review_logs"] {
            assert!(
                fixture.table_exists(&snapshot_conn, table),
                "复习表 {table} 应包含在快照中"
            );
        }
        assert_eq!(fixture.count(&snapshot_conn, "review_settings"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "review_cards"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "review_states"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "review_logs"), 1);
        let retention: f64 = snapshot_conn
            .query_row(
                "SELECT desired_retention FROM review_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .expect("读取快照复习设置失败");
        assert!((retention - 0.85).abs() < 1e-9, "复习设置应原样保留");
        let snapshot_phase: String = snapshot_conn
            .query_row(
                "SELECT phase FROM review_states WHERE card_id = 'rc1'",
                [],
                |row| row.get(0),
            )
            .expect("读取快照复习状态失败");
        assert_eq!(snapshot_phase, "learning", "复习进度不应被裁剪或重置");
        for table in RAG_DERIVED_TABLES {
            assert!(
                !fixture.table_exists(&snapshot_conn, table),
                "默认快照不应包含 RAG 表 {table}"
            );
        }
        for table in MATERIAL_DERIVED_TABLES {
            assert!(
                !fixture.table_exists(&snapshot_conn, table),
                "快照不应包含可重建的资料全文索引表 {table}"
            );
        }
        for table in CLOUD_LOCAL_TABLES {
            assert!(
                !fixture.table_exists(&snapshot_conn, table),
                "快照不应包含云端备份本地表 {table}"
            );
        }

        let snapshot_counts = business_counts(&snapshot_conn).expect("统计快照业务数据失败");
        assert_eq!(
            snapshot_counts,
            CloudBackupCounts {
                course_count: 2,
                knowledge_point_count: 2,
                note_count: 2,
                tag_count: 2,
                relation_count: 1,
            }
        );
        assert_eq!(draft.counts, snapshot_counts);
        assert!(!draft.empty_database);
        assert!(draft.size_warning.is_none());

        assert_eq!(
            fixture.setting(&snapshot_conn, ACTIVE_PROFILE_SETTING_KEY)
                .as_deref(),
            Some("null"),
            "默认应清空当前生效嵌入配置"
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, DEVICE_ID_SETTING_KEY),
            None
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, DEVICE_LABEL_SETTING_KEY),
            None
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, "embedding.mode")
                .as_deref(),
            Some("\"local\""),
            "其余设置项应保留"
        );

        let enabled: i64 = snapshot_conn
            .query_row(
                "SELECT enabled FROM cloud_backup_configs WHERE id = 'cfg-1'",
                [],
                |row| row.get(0),
            )
            .expect("读取快照配置失败");
        assert_eq!(enabled, 0, "快照内云端备份必须暂停");
        assert_eq!(fixture.count(&snapshot_conn, "embedding_profiles"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "relation_suggestions"), 1);
        assert!(fixture.count(&snapshot_conn, "inference_providers") >= 1);

        let meta = &draft.meta;
        assert_eq!(meta.format, 1);
        assert!(Uuid::parse_str(&meta.id).is_ok());
        assert!(meta.file.starts_with("snapshots/kgn-"));
        assert!(meta.file.ends_with(".db.age"));
        assert_eq!(meta.size_bytes, fs::metadata(&path).expect("读取快照信息失败").len() as i64);
        assert!(meta.sha256.is_empty(), "密文哈希应在加密后由 T5 写入");
        assert_eq!(meta.content_fingerprint, draft.content_fingerprint);
        assert_eq!(meta.content_fingerprint.len(), 64);
        assert!(meta.content_fingerprint.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert!(chrono::DateTime::parse_from_rfc3339(&meta.created_at).is_ok());
        assert!(meta.created_at.ends_with('Z'));
        assert_eq!(meta.app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(meta.schema_version, current_schema_version());
        assert_eq!(meta.device_id, "device-1");
        assert_eq!(meta.device_label, "办公室电脑");
        assert_eq!(meta.counts, snapshot_counts);
        assert_eq!(meta.encryption.alg, "age-passphrase");
        assert_eq!(meta.encryption.compression, "gzip");
        assert_eq!(meta.rag_index_included, Some(false));
        assert!(meta.size_warning.is_none());

        // 源数据库保持不变
        assert_eq!(
            fixture.setting(&fixture.conn, ACTIVE_PROFILE_SETTING_KEY)
                .as_deref(),
            Some("\"p1\"")
        );
        assert_eq!(
            fixture
                .setting(&fixture.conn, DEVICE_ID_SETTING_KEY)
                .as_deref(),
            Some("\"device-1\"")
        );
        assert_eq!(fixture.count(&fixture.conn, "rag_chunks"), 1);
        assert_eq!(fixture.count(&fixture.conn, "cloud_backup_runs"), 1);
        let source_enabled: i64 = fixture
            .conn
            .query_row(
                "SELECT enabled FROM cloud_backup_configs WHERE id = 'cfg-1'",
                [],
                |row| row.get(0),
            )
            .expect("读取源配置失败");
        assert_eq!(source_enabled, 1);
        drop(snapshot_conn);

        drop(draft);
        assert!(!path.exists(), "释放草稿后应清理临时快照");
        assert_eq!(fixture.temp_entry_count(), 0);
    }

    #[test]
    fn include_rag_index_keeps_rag_tables_but_still_clears_local_state() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);

        let draft = ready_snapshot(&fixture, &fixture.request(true));
        let snapshot_conn = open_connection(draft.path()).expect("打开快照失败");

        for table in RAG_DERIVED_TABLES {
            assert!(
                fixture.table_exists(&snapshot_conn, table),
                "include_rag_index=true 应保留 {table}"
            );
        }
        assert_eq!(fixture.count(&snapshot_conn, "rag_chunks"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "rag_index_builds"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "rag_dirty_sources"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "rag_index_status"), 1);

        assert_eq!(
            fixture.setting(&snapshot_conn, ACTIVE_PROFILE_SETTING_KEY)
                .as_deref(),
            Some("\"p1\""),
            "保留 RAG 索引时不应清空当前生效配置"
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, DEVICE_ID_SETTING_KEY),
            None
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, DEVICE_LABEL_SETTING_KEY),
            None
        );
        for table in CLOUD_LOCAL_TABLES {
            assert!(!fixture.table_exists(&snapshot_conn, table));
        }
        let enabled: i64 = snapshot_conn
            .query_row(
                "SELECT enabled FROM cloud_backup_configs WHERE id = 'cfg-1'",
                [],
                |row| row.get(0),
            )
            .expect("读取配置失败");
        assert_eq!(enabled, 0);
        assert_eq!(fixture.count(&snapshot_conn, "embedding_profiles"), 1);
        assert_eq!(draft.meta.rag_index_included, Some(true));
        drop(snapshot_conn);
        drop(draft);
        assert_eq!(fixture.temp_entry_count(), 0);
    }

    #[test]
    fn fingerprint_is_stable_and_sensitive_to_business_and_config_changes() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);

        let base = fingerprint_for(&fixture, false);
        let again = fingerprint_for(&fixture, false);
        assert_eq!(base, again);

        // 文件页面布局变化不影响指纹
        fixture.conn.execute_batch("VACUUM;").expect("源库 VACUUM 失败");
        assert_eq!(fingerprint_for(&fixture, false), base);

        // 设备本地字段 / 运行状态不影响指纹
        fixture
            .conn
            .execute(
                "UPDATE app_settings SET value = '\"另一台电脑\"' WHERE key = 'cloud_backup.device_label'",
                [],
            )
            .expect("更新设备名称失败");
        fixture
            .conn
            .execute(
                "DELETE FROM cloud_backup_runs WHERE id = 'run-1'",
                [],
            )
            .expect("删除运行记录失败");
        assert_eq!(fingerprint_for(&fixture, false), base);

        // 业务内容变化导致指纹变化
        fixture
            .conn
            .execute(
                "UPDATE notes SET content = '插入 O(n)' WHERE id = 'n1'",
                [],
            )
            .expect("修改笔记失败");
        let changed_note = fingerprint_for(&fixture, false);
        assert_ne!(changed_note, base);
        fixture
            .conn
            .execute(
                "UPDATE notes SET content = '插入 O(1)' WHERE id = 'n1'",
                [],
            )
            .expect("还原笔记失败");
        assert_eq!(fingerprint_for(&fixture, false), base);

        // 配置元数据变化导致指纹变化
        fixture
            .conn
            .execute(
                "UPDATE cloud_backup_configs SET label = '改过的配置名' WHERE id = 'cfg-1'",
                [],
            )
            .expect("修改配置失败");
        let changed_config = fingerprint_for(&fixture, false);
        assert_ne!(changed_config, base);
        assert_ne!(changed_config, changed_note);

        // 嵌入配置元数据变化导致指纹变化
        fixture
            .conn
            .execute(
                "UPDATE embedding_profiles SET label = '改过的索引配置' WHERE id = 'p1'",
                [],
            )
            .expect("修改嵌入配置失败");
        assert_ne!(fingerprint_for(&fixture, false), changed_config);
    }

    #[test]
    fn fingerprint_changes_when_only_review_settings_or_progress_changes() {
        let fixture = Fixture::new();
        seed_business(&fixture.conn);

        let base = fingerprint_for(&fixture, false);

        // 只修改复习设置、不改笔记即改变指纹
        fixture
            .conn
            .execute_batch(
                "UPDATE review_settings
                 SET desired_retention = 0.85, updated_at = '2026-01-02T00:00:00Z'
                 WHERE id = 1;",
            )
            .expect("修改复习设置失败");
        let changed_settings = fingerprint_for(&fixture, false);
        assert_ne!(changed_settings, base);

        // 只新增卡片（尚无评分）也改变指纹
        fixture
            .conn
            .execute_batch(
                "
                INSERT INTO review_cards
                    (id, note_id, kind, cloze_index, block_index, heading_path,
                     front_md, back_md, content_hash, front_hash, status, orphaned_at,
                     created_at, updated_at)
                VALUES ('rc-fp', 'n1', 'basic', 0, 0, '链表笔记',
                        '链表插入复杂度？', 'O(1)', 'content-hash', 'front-hash',
                        'active', NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO review_states (card_id, phase, model_version, updated_at)
                VALUES ('rc-fp', 'new', 'fsrs-7', '2026-01-01T00:00:00Z');
                ",
            )
            .expect("写入卡片失败");
        let card_added = fingerprint_for(&fixture, false);
        assert_ne!(card_added, changed_settings);

        // 只评分、不改笔记，指纹再次变化
        fixture
            .conn
            .execute_batch(
                "
                UPDATE review_states
                   SET phase = 'learning', due_at = '2026-01-02T00:00:00Z',
                       last_reviewed_at = '2026-01-01T00:00:00Z',
                       stability = 1.0, stability_fast = 1.0, difficulty = 5.0,
                       interval_days = 1, reps = 1, lapses = 0,
                       updated_at = '2026-01-01T00:00:00Z'
                 WHERE card_id = 'rc-fp';
                INSERT INTO review_logs
                    (id, card_id, request_id, rating, phase_before, phase_after,
                     reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                     state_before, state_after, model_version, parameters_hash)
                VALUES ('rl-fp', 'rc-fp', 'req-fp', 3, 'new', 'learning',
                        '2026-01-01T00:00:00Z', '2026-01-01', 0, 1, 100,
                        NULL, '{}', 'fsrs-7', 'hash');
                ",
            )
            .expect("写入评分结果失败");
        let after_rating = fingerprint_for(&fixture, false);
        assert_ne!(after_rating, card_added);
        assert_ne!(after_rating, base);

        let review_rows = |fixture: &Fixture| -> (Vec<(String, String, String)>, Vec<(String, String, i64)>, Vec<String>) {
            let cards = {
                let mut stmt = fixture
                    .conn
                    .prepare("SELECT id, front_md, status FROM review_cards ORDER BY id ASC")
                    .expect("准备查询卡片失败");
                stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                    .expect("查询卡片失败")
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .expect("收集卡片失败")
            };
            let states = {
                let mut stmt = fixture
                    .conn
                    .prepare(
                        "SELECT card_id, phase, reps FROM review_states ORDER BY card_id ASC",
                    )
                    .expect("准备查询状态失败");
                stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                    .expect("查询状态失败")
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .expect("收集状态失败")
            };
            let logs = {
                let mut stmt = fixture
                    .conn
                    .prepare("SELECT id FROM review_logs ORDER BY id ASC")
                    .expect("准备查询日志失败");
                stmt.query_map([], |row| row.get(0))
                    .expect("查询日志失败")
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .expect("收集日志失败")
            };
            (cards, states, logs)
        };
        let review_before = review_rows(&fixture);

        // 只改笔记会改变指纹，但不应改动手工维护的复习数据
        fixture
            .conn
            .execute("UPDATE notes SET content = '插入 O(n)' WHERE id = 'n1'", [])
            .expect("修改笔记失败");
        let changed_note = fingerprint_for(&fixture, false);
        assert_ne!(changed_note, after_rating);
        assert_eq!(review_rows(&fixture), review_before);

        fixture
            .conn
            .execute("UPDATE notes SET content = '插入 O(1)' WHERE id = 'n1'", [])
            .expect("还原笔记失败");
        assert_eq!(fingerprint_for(&fixture, false), after_rating);
    }

    #[test]
    fn fingerprint_skip_and_force_outcomes_clean_temp_files() {
        let fixture = Fixture::new();
        seed_business(&fixture.conn);

        let first = ready_snapshot(&fixture, &fixture.request(false));
        let fingerprint = first.content_fingerprint.clone();
        drop(first);
        assert_eq!(fixture.temp_entry_count(), 0);

        let mut skipped_request = fixture.request(false);
        skipped_request.last_fingerprint = Some(fingerprint.clone());
        match create_snapshot(&fixture.db_path, &fixture.cache_dir, &skipped_request)
            .expect("跳过判定失败")
        {
            SnapshotOutcome::Skipped {
                content_fingerprint,
            } => assert_eq!(content_fingerprint, fingerprint),
            SnapshotOutcome::Ready(_) => panic!("指纹相同且非强制时应跳过"),
        }
        assert_eq!(fixture.temp_entry_count(), 0);

        let mut forced_request = fixture.request(false);
        forced_request.last_fingerprint = Some(fingerprint.clone());
        forced_request.force = true;
        match create_snapshot(&fixture.db_path, &fixture.cache_dir, &forced_request)
            .expect("强制备份失败")
        {
            SnapshotOutcome::Ready(draft) => {
                assert_eq!(draft.content_fingerprint, fingerprint);
                drop(draft);
            }
            SnapshotOutcome::Skipped { .. } => panic!("force=true 不应跳过"),
        }
        assert_eq!(fixture.temp_entry_count(), 0);

        assert!(should_skip_by_fingerprint(
            Some(&fingerprint),
            &fingerprint,
            false
        ));
        assert!(!should_skip_by_fingerprint(
            Some(&fingerprint),
            &fingerprint,
            true
        ));
        assert!(!should_skip_by_fingerprint(None, &fingerprint, false));
        assert!(!should_skip_by_fingerprint(
            Some("other"),
            &fingerprint,
            false
        ));
        assert!(!should_skip_by_fingerprint(Some("  "), &fingerprint, false));
    }

    #[test]
    fn empty_database_snapshot_succeeds_with_zero_counts() {
        let fixture = Fixture::new();
        let draft = ready_snapshot(&fixture, &fixture.request(false));

        assert!(draft.empty_database);
        assert_eq!(draft.counts, CloudBackupCounts::default());
        assert_eq!(draft.meta.counts, CloudBackupCounts::default());
        assert_eq!(draft.meta.content_fingerprint.len(), 64);
        assert!(draft.meta.size_warning.is_none());
        assert!(draft.path().is_file());

        let snapshot_conn = open_connection(draft.path()).expect("打开空库快照失败");
        check_quick_check(&snapshot_conn, "空库快照").expect("空库快照应通过校验");
        assert_eq!(fixture.count(&snapshot_conn, "courses"), 0);
        assert_eq!(fixture.count(&snapshot_conn, "notes"), 0);
        for table in ["review_settings", "review_cards", "review_states", "review_logs"] {
            assert!(
                fixture.table_exists(&snapshot_conn, table),
                "空库快照仍应包含复习表 {table}"
            );
        }
        assert_eq!(fixture.count(&snapshot_conn, "review_settings"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "review_cards"), 0);
        assert_eq!(fixture.count(&snapshot_conn, "review_states"), 0);
        assert_eq!(fixture.count(&snapshot_conn, "review_logs"), 0);
        assert_eq!(
            fixture.setting(&snapshot_conn, ACTIVE_PROFILE_SETTING_KEY)
                .as_deref(),
            Some("null")
        );
        drop(snapshot_conn);
        drop(draft);
        assert_eq!(fixture.temp_entry_count(), 0);
    }

    #[test]
    fn failures_and_single_flight_reject_requests_and_clean_temp_files() {
        let fixture = Fixture::new();
        seed_business(&fixture.conn);

        // 缺少必要表时失败且清理临时目录
        fixture
            .conn
            .execute_batch("DROP TABLE rag_chunks;")
            .expect("删除测试表失败");
        let error = create_snapshot(&fixture.db_path, &fixture.cache_dir, &fixture.request(false))
            .expect_err("缺少必要表应失败");
        assert!(error.contains("缺少必要的表"), "{error}");
        assert!(error.contains("rag_chunks"), "{error}");
        assert_eq!(fixture.temp_entry_count(), 0);

        // 源数据库不存在
        let missing_db = fixture.root.join("missing.db");
        let error = create_snapshot(
            &missing_db,
            &fixture.cache_dir,
            &fixture.request(false),
        )
        .expect_err("数据库不存在应失败");
        assert!(error.contains("数据库文件不存在"), "{error}");
        assert_eq!(fixture.temp_entry_count(), 0);

        // 单飞锁：已有快照任务进行中返回 CLOUD_BUSY
        drop(fixture);
        let fixture = Fixture::new();
        seed_business(&fixture.conn);
        let guard = acquire_snapshot_flight().expect("获取测试锁失败");
        let error = create_snapshot(&fixture.db_path, &fixture.cache_dir, &fixture.request(false))
            .expect_err("并发快照应被拒绝");
        assert!(error.starts_with("CLOUD_BUSY:"), "{error}");
        assert_eq!(fixture.temp_entry_count(), 0);
        drop(guard);
        let draft = ready_snapshot(&fixture, &fixture.request(false));
        drop(draft);
        assert_eq!(fixture.temp_entry_count(), 0);
    }

    #[test]
    fn size_warning_threshold_and_empty_notice_are_stable() {
        assert_eq!(
            snapshot_size_warning(LARGE_SNAPSHOT_THRESHOLD_BYTES, LARGE_SNAPSHOT_THRESHOLD_BYTES),
            None
        );
        let warning = snapshot_size_warning(
            LARGE_SNAPSHOT_THRESHOLD_BYTES + 1,
            LARGE_SNAPSHOT_THRESHOLD_BYTES,
        )
        .expect("超过阈值应返回体积提示");
        assert!(warning.contains("100.0 MB"), "{warning}");
        assert_eq!(EMPTY_DATABASE_NOTICE, "当前没有业务数据");
    }

    #[test]
    fn snapshot_retains_history_trash_subtree_and_ai_proposal_data() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);
        fixture
            .conn
            .execute_batch(
                "
                INSERT INTO note_versions
                    (id, note_id, title, content, content_hash, source, label, created_at)
                VALUES
                    ('v-n1', 'n1', '链表笔记旧稿', '插入 O(1)', 'hash-a',
                     'manual', '重要', '2026-01-01T00:00:00Z'),
                    ('v-n2', 'n2', '双向链表笔记旧稿', '前后指针', 'hash-b',
                     'auto', NULL, '2026-01-01T00:00:00Z');
                INSERT INTO note_trash (note_id, deleted_at, expire_at)
                VALUES ('n2', '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z');
                INSERT INTO trash_subtrees
                    (id, entity_type, root_id, course_id, parent_id, root_title,
                     deleted_at, expire_at, format_version, snapshot_json, created_at)
                VALUES ('batch-c1', 'knowledge_point', 'kp2', 'c1', 'kp1', '双向链表',
                        '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z', 1, '{}',
                        '2026-01-02T00:00:00Z');
                INSERT INTO ai_card_proposals
                    (id, note_id, knowledge_point_id, selection_start, selection_end,
                     selected_text, card_kind, requested_count, base_content_hash,
                     base_updated_at, candidates_json, status, created_at, updated_at)
                VALUES ('prop-n1', 'n1', 'kp1', 0, 2, '链表', 'basic', 1, 'hash-a',
                        '2026-01-01T00:00:00Z', '[]', 'pending',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO chat_conversations
                    (id, title, provider_id, created_at, updated_at)
                VALUES ('conv-snap', '整理：链表笔记快照', 'p-ollama',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status,
                     provider_id, model, retrieval_status, sources_json,
                     error_code, error_message, created_at, updated_at)
                VALUES ('msg-snap', 'conv-snap', 'user', 'agent',
                        '@链表笔记 整理当前笔记', 'complete', NULL, NULL,
                        'skipped', NULL, NULL, NULL,
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO chat_message_mentions
                    (id, message_id, conversation_id, note_id, note_title, role,
                     start_offset, end_offset, created_at)
                VALUES ('mention-snap', 'msg-snap', 'conv-snap', 'n1',
                        '链表笔记快照', 'target', 0, 5, '2026-01-01T00:00:00Z');
                ",
            )
            .expect("写入 P1 业务数据失败");
        let trash_retention = fixture
            .setting(&fixture.conn, "trash.retention_days")
            .expect("应存在默认保留期限设置");
        assert_eq!(trash_retention, "30");

        assert!(!CORE_REQUIRED_TABLES.contains(&"note_versions"));
        assert!(!CORE_REQUIRED_TABLES.contains(&"note_trash"));
        assert!(!CORE_REQUIRED_TABLES.contains(&"trash_subtrees"));
        assert!(!CORE_REQUIRED_TABLES.contains(&"ai_card_proposals"));
        assert!(!SOURCE_REQUIRED_TABLES.contains(&"note_versions"));
        assert!(!SOURCE_REQUIRED_TABLES.contains(&"note_trash"));
        assert!(!SOURCE_REQUIRED_TABLES.contains(&"trash_subtrees"));
        assert!(!SOURCE_REQUIRED_TABLES.contains(&"ai_card_proposals"));

        let draft = ready_snapshot(&fixture, &fixture.request(false));
        let snapshot_conn = open_connection(draft.path()).expect("打开快照失败");
        for (table, expected) in [
            ("note_versions", 2_i64),
            ("note_trash", 1),
            ("trash_subtrees", 1),
            ("ai_card_proposals", 1),
            ("chat_message_mentions", 1),
        ] {
            assert!(fixture.table_exists(&snapshot_conn, table), "快照应包含表 {table}");
            assert_eq!(fixture.count(&snapshot_conn, table), expected, "{table}");
        }
        let snapshot_sources: Vec<String> = {
            let mut stmt = snapshot_conn
                .prepare("SELECT source FROM note_versions ORDER BY note_id ASC")
                .expect("准备查询失败");
            let rows = stmt
                .query_map([], |row| row.get(0))
                .expect("查询版本失败")
                .collect::<rusqlite::Result<Vec<String>>>()
                .expect("读取版本失败");
            rows
        };
        assert_eq!(snapshot_sources, vec!["manual".to_string(), "auto".to_string()]);
        let mention_title: String = snapshot_conn
            .query_row(
                "SELECT note_title FROM chat_message_mentions WHERE id = 'mention-snap'",
                [],
                |row| row.get(0),
            )
            .expect("读取快照提及失败");
        assert_eq!(mention_title, "链表笔记快照");
        assert_eq!(
            fixture.setting(&snapshot_conn, "trash.retention_days").as_deref(),
            Some("30")
        );
        assert_eq!(
            fixture.setting(&snapshot_conn, "cloud_backup.device_id"),
            None,
            "快照裁剪应移除设备身份，但保持历史/回收站数据完整"
        );
        drop(snapshot_conn);
        drop(draft);
    }

    #[test]
    fn fingerprint_tracks_new_p1_tables_and_changes_once_after_upgrade() {
        let fixture = Fixture::new();
        seed_all(&fixture.conn);
        let base = compute_content_fingerprint(&fixture.conn).expect("计算基线指纹失败");
        assert_eq!(base.len(), 64);

        fixture
            .conn
            .execute(
                "INSERT INTO note_versions
                    (id, note_id, title, content, content_hash, source, label, created_at)
                 VALUES ('v1', 'n1', '旧稿', '插入 O(1)', 'hash-a', 'auto', NULL,
                         '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入历史版本失败");
        let with_version =
            compute_content_fingerprint(&fixture.conn).expect("计算版本指纹失败");
        assert_ne!(with_version, base, "历史版本变化应改变内容指纹");
        fixture
            .conn
            .execute("DELETE FROM note_versions", [])
            .expect("清理历史版本失败");
        assert_eq!(
            compute_content_fingerprint(&fixture.conn).expect("恢复基线失败"),
            base
        );

        fixture
            .conn
            .execute(
                "INSERT INTO note_trash (note_id, deleted_at, expire_at)
                 VALUES ('n2', '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z')",
                [],
            )
            .expect("写入回收站失败");
        let with_trash = compute_content_fingerprint(&fixture.conn).expect("计算回收站指纹失败");
        assert_ne!(with_trash, base, "回收站标记变化应改变内容指纹");
        fixture
            .conn
            .execute("DELETE FROM note_trash", [])
            .expect("清理回收站失败");

        fixture
            .conn
            .execute(
                "INSERT INTO trash_subtrees
                    (id, entity_type, root_id, course_id, parent_id, root_title,
                     deleted_at, expire_at, format_version, snapshot_json, created_at)
                 VALUES ('batch-1', 'knowledge_point', 'kp2', 'c1', 'kp1', '双向链表',
                         '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z', 1, '{}',
                         '2026-01-02T00:00:00Z')",
                [],
            )
            .expect("写入子树回收站失败");
        let with_subtree =
            compute_content_fingerprint(&fixture.conn).expect("计算子树指纹失败");
        assert_ne!(with_subtree, base, "子树快照变化应改变内容指纹");
        fixture
            .conn
            .execute("DELETE FROM trash_subtrees", [])
            .expect("清理子树快照失败");

        fixture
            .conn
            .execute(
                "INSERT INTO ai_card_proposals
                    (id, note_id, knowledge_point_id, selection_start, selection_end,
                     selected_text, card_kind, requested_count, base_content_hash,
                     base_updated_at, candidates_json, status, created_at, updated_at)
                 VALUES ('p1', 'n1', 'kp1', 0, 2, '链表', 'basic', 1, 'hash-a',
                         '2026-01-01T00:00:00Z', '[]', 'pending',
                         '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入提案失败");
        let with_proposal =
            compute_content_fingerprint(&fixture.conn).expect("计算提案指纹失败");
        assert_ne!(with_proposal, base, "AI 制卡提案变化应改变内容指纹");
        fixture
            .conn
            .execute("DELETE FROM ai_card_proposals", [])
            .expect("清理提案失败");
        assert_eq!(
            compute_content_fingerprint(&fixture.conn).expect("再次恢复基线失败"),
            base
        );
    }

    #[test]
    fn snapshot_prunes_material_fulltext_index_but_keeps_reading_data() {
        let fixture = Fixture::new();
        seed_business(&fixture.conn);
        fixture
            .conn
            .execute_batch(
                "
                INSERT INTO materials
                    (id, course_id, name, original, kind, size, digest, created_at, updated_at)
                VALUES ('m-read', 'c1', '讲义.pdf', '讲义.pdf', 'pdf', 100,
                        'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO material_sections
                    (material_id, seq, locator, title, content, parse_version, updated_at)
                VALUES ('m-read', 0, 'page:1', '标题', '正文关键内容', 1, '2026-01-01T00:00:00Z');
                INSERT INTO material_index_state
                    (material_id, parse_version, section_count, updated_at)
                VALUES ('m-read', 1, 1, '2026-01-01T00:00:00Z');
                INSERT INTO material_reading_progress (material_id, locator, zoom, updated_at)
                VALUES ('m-read', 'page:2', 1.25, '2026-01-01T00:00:00Z');
                INSERT INTO material_bookmarks (id, material_id, title, locator, created_at)
                VALUES ('bm-1', 'm-read', '重点', 'page:2', '2026-01-01T00:00:00Z');
                INSERT INTO material_note_drafts (material_id, content, updated_at)
                VALUES ('m-read', '# 分屏草稿', '2026-01-01T00:00:00Z');
                ",
            )
            .expect("写入资料阅读数据失败");
        let base = fixture.db_path.with_file_name("materials");
        fs::create_dir_all(base.join("originals")).unwrap();
        let key = format!("{:x}", Sha256::digest(b"legacy-pdf"));
        fs::write(base.join("originals").join(&key), b"legacy-pdf").unwrap();
        fs::write(base.join("cloud-opt-in"), b"yes").unwrap();
        fixture
            .conn
            .execute("UPDATE materials SET digest=?1, size=10 WHERE id='m-read'", [&key])
            .unwrap();

        let draft = ready_snapshot(&fixture, &fixture.request(false));
        let snapshot_conn = open_connection(draft.path()).expect("打开快照失败");
        for table in MATERIAL_DERIVED_TABLES {
            assert!(!fixture.table_exists(&snapshot_conn, table), "{table}");
        }
        assert_eq!(fixture.count(&snapshot_conn, "material_reading_progress"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "material_bookmarks"), 1);
        assert_eq!(fixture.count(&snapshot_conn, "material_note_drafts"), 1);
        drop(snapshot_conn);
        let restored = fixture.root.join("restored").join("restored.db");
        fs::create_dir_all(restored.parent().unwrap()).unwrap();
        crate::backup::replace_database(draft.path(), &restored).unwrap();
        crate::db::initialize_database_at(&restored).expect("恢复后重放迁移失败");
        let restored_conn = open_connection(&restored).expect("打开恢复库失败");
        for table in MATERIAL_DERIVED_TABLES {
            assert!(fixture.table_exists(&restored_conn, table), "恢复后应重建 {table}");
        }
        assert_eq!(fixture.count(&restored_conn, "material_sections"), 0);
        assert_eq!(fixture.count(&restored_conn, "material_reading_progress"), 1);
        let draft_content: String = restored_conn
            .query_row(
                "SELECT content FROM material_note_drafts WHERE material_id = 'm-read'",
                [],
                |row| row.get(0),
            )
            .expect("读取恢复后的草稿失败");
        assert_eq!(draft_content, "# 分屏草稿");
    }
}
