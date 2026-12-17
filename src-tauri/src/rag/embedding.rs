use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fastembed::{
    AutoDevicePolicy, InitOptionsUserDefined, Pooling, TextEmbedding, TokenizerFiles,
    UserDefinedEmbeddingModel,
};
use sha2::{Digest, Sha256};

use crate::models::rag::{EmbeddingProfile, InferenceProvider};
use crate::rag::cloud_embedding::{
    BUILD_CANCELLED_SENTINEL, CloudHttpTransport, OpenAiEmbeddingEngine,
    probe_cloud_dimension as probe_cloud_dimension_with_transport,
};
use crate::rag::credentials::CredentialStore;
use crate::rag::model_dir::{EMBEDDING_MODEL_DIR_ENV, resolve_model_dir_for};

pub const CLOUD_STORE_UNAVAILABLE_ERROR: &str =
    "CREDENTIAL_STORE_FAILED: 系统凭据读写失败：系统凭据库不可用或拒绝访问";
pub const CLOUD_ADAPTER_UNAVAILABLE_ERROR: &str =
    "CLOUD_UNAVAILABLE: 云端服务当前不可用：云端嵌入适配器尚未启用";

pub const DEFAULT_LOCAL_BATCH_SIZE: usize = 16;

pub trait EmbeddingEngine: Send {
    fn model_id(&self) -> &str;
    fn dimension(&self) -> usize;
    fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
    fn embed_batch_cancellable(
        &mut self,
        texts: &[&str],
        cancel: &AtomicBool,
    ) -> Result<Vec<Vec<f32>>, String> {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(BUILD_CANCELLED_SENTINEL.to_string());
        }
        self.embed_batch(texts)
    }
    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
        let mut vectors = self.embed_batch(&[query])?;
        match vectors.len() {
            1 => Ok(vectors.remove(0)),
            count => Err(format!(
                "EMBEDDING_FAILED: 查询嵌入返回 {count} 条向量，期望 1 条"
            )),
        }
    }
}

pub type SharedEmbeddingEngine = Arc<Mutex<Box<dyn EmbeddingEngine>>>;

pub fn l2_norm(vector: &[f32]) -> f32 {
    let sum: f64 = vector
        .iter()
        .map(|&value| (value as f64) * (value as f64))
        .sum();
    sum.sqrt() as f32
}

pub fn l2_normalize(vector: &mut [f32]) {
    let norm = vector
        .iter()
        .map(|&value| (value as f64) * (value as f64))
        .sum::<f64>()
        .sqrt();
    if norm.is_finite() && norm > 0.0 {
        for value in vector.iter_mut() {
            *value = (*value as f64 / norm) as f32;
        }
    }
}

pub fn validate_embedding_dimension(actual_dim: usize, expected_dim: usize) -> Result<(), String> {
    if actual_dim == expected_dim {
        Ok(())
    } else {
        Err(format!(
            "EMBEDDING_DIM_MISMATCH: 向量维度不一致：期望 {expected_dim}，实际 {actual_dim}"
        ))
    }
}

pub fn encode_embedding_blob(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vector.len() * 4);
    for value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub fn decode_embedding_blob(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() % 4 != 0 {
        return Err(format!(
            "VALIDATION_FAILED: 参数不合法：向量 BLOB 字节长度 {} 不是 4 的倍数",
            bytes.len()
        ));
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect())
}

pub fn decode_embedding_blob_with_dim(
    bytes: &[u8],
    expected_dim: usize,
) -> Result<Vec<f32>, String> {
    if bytes.len() % 4 != 0 {
        return Err(format!(
            "VALIDATION_FAILED: 参数不合法：向量 BLOB 字节长度 {} 不是 4 的倍数",
            bytes.len()
        ));
    }
    validate_embedding_dimension(bytes.len() / 4, expected_dim)?;
    decode_embedding_blob(bytes)
}

trait RawTextModel: Send {
    fn embed(&mut self, texts: &[&str], batch_size: Option<usize>)
    -> Result<Vec<Vec<f32>>, String>;
}

type ModelLoader = dyn Fn(&Path) -> Result<Box<dyn RawTextModel>, String> + Send + Sync;

struct FastEmbedModel {
    inner: TextEmbedding,
}

impl RawTextModel for FastEmbedModel {
    fn embed(
        &mut self,
        texts: &[&str],
        batch_size: Option<usize>,
    ) -> Result<Vec<Vec<f32>>, String> {
        self.inner
            .embed(texts, batch_size)
            .map_err(|error| format!("EMBEDDING_FAILED: 本地嵌入失败：{error}"))
    }
}

fn read_model_file(dir: &Path, relative: &str) -> Result<Vec<u8>, String> {
    let path = dir.join(relative);
    std::fs::read(&path).map_err(|error| {
        format!(
            "MODEL_NOT_FOUND: 读取模型文件 {} 失败：{error}",
            path.display()
        )
    })
}

fn load_fastembed_model(dir: &Path) -> Result<Box<dyn RawTextModel>, String> {
    let tokenizer_files = TokenizerFiles {
        tokenizer_file: read_model_file(dir, "tokenizer.json")?,
        config_file: read_model_file(dir, "config.json")?,
        special_tokens_map_file: read_model_file(dir, "special_tokens_map.json")?,
        tokenizer_config_file: read_model_file(dir, "tokenizer_config.json")?,
    };
    let model =
        UserDefinedEmbeddingModel::new(read_model_file(dir, "onnx/model.onnx")?, tokenizer_files)
            .with_pooling(Pooling::Cls);
    let options = InitOptionsUserDefined::new()
        .with_auto_device(AutoDevicePolicy::PreferCPU)
        .with_intra_threads(2);
    let embedding = TextEmbedding::try_new_from_user_defined(model, options)
        .map_err(|error| format!("EMBEDDING_FAILED: 加载本地嵌入模型失败：{error}"))?;
    Ok(Box::new(FastEmbedModel { inner: embedding }))
}

#[derive(Debug, Clone)]
pub struct LocalOnnxEngineOptions {
    pub model: String,
    pub expected_dim: usize,
    pub normalize: bool,
    pub batch_size: Option<usize>,
    pub env_override: Option<PathBuf>,
    pub resource_dir: Option<PathBuf>,
    pub app_data_dir: Option<PathBuf>,
}

impl LocalOnnxEngineOptions {
    pub fn new(model: impl Into<String>, expected_dim: usize) -> Self {
        Self {
            model: model.into().trim().to_string(),
            expected_dim,
            normalize: true,
            batch_size: Some(DEFAULT_LOCAL_BATCH_SIZE),
            env_override: None,
            resource_dir: None,
            app_data_dir: None,
        }
    }

    pub fn with_normalize(mut self, normalize: bool) -> Self {
        self.normalize = normalize;
        self
    }

    pub fn with_batch_size(mut self, batch_size: Option<usize>) -> Self {
        self.batch_size = batch_size;
        self
    }

    pub fn with_env_override(mut self, env_override: Option<PathBuf>) -> Self {
        self.env_override = env_override;
        self
    }

    pub fn with_dirs(
        mut self,
        resource_dir: Option<PathBuf>,
        app_data_dir: Option<PathBuf>,
    ) -> Self {
        self.resource_dir = resource_dir;
        self.app_data_dir = app_data_dir;
        self
    }
}

pub struct LocalOnnxEngine {
    model_id: String,
    expected_dim: usize,
    normalize: bool,
    batch_size: Option<usize>,
    env_override: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    app_data_dir: Option<PathBuf>,
    loader: Arc<ModelLoader>,
    loaded: Option<Box<dyn RawTextModel>>,
}

impl LocalOnnxEngine {
    pub fn new(options: LocalOnnxEngineOptions) -> Self {
        Self::with_loader(options, Arc::new(load_fastembed_model))
    }

    fn with_loader(options: LocalOnnxEngineOptions, loader: Arc<ModelLoader>) -> Self {
        Self {
            model_id: options.model,
            expected_dim: options.expected_dim,
            normalize: options.normalize,
            batch_size: options.batch_size,
            env_override: options.env_override,
            resource_dir: options.resource_dir,
            app_data_dir: options.app_data_dir,
            loader,
            loaded: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.is_some()
    }

    fn effective_env_override(&self) -> Option<PathBuf> {
        match &self.env_override {
            Some(path) => Some(path.clone()),
            None => std::env::var_os(EMBEDDING_MODEL_DIR_ENV).map(PathBuf::from),
        }
    }

    fn ensure_loaded(&mut self) -> Result<&mut dyn RawTextModel, String> {
        if self.loaded.is_none() {
            let env_override = self.effective_env_override();
            let resolved = resolve_model_dir_for(
                &self.model_id,
                env_override.as_deref(),
                self.resource_dir.as_deref(),
                self.app_data_dir.as_deref(),
            )?;
            let model = (self.loader)(&resolved.path)?;
            self.loaded = Some(model);
        }
        Ok(self.loaded.as_mut().expect("模型已加载").as_mut())
    }
}

fn finalize_vectors(
    model_id: &str,
    expected_dim: usize,
    normalize: bool,
    mut vectors: Vec<Vec<f32>>,
    expected_count: usize,
) -> Result<Vec<Vec<f32>>, String> {
    if vectors.len() != expected_count {
        return Err(format!(
            "EMBEDDING_FAILED: 模型 {model_id} 返回 {} 条向量，期望 {expected_count} 条",
            vectors.len()
        ));
    }
    for (index, vector) in vectors.iter_mut().enumerate() {
        validate_embedding_dimension(vector.len(), expected_dim)
            .map_err(|error| format!("{error}（模型 {model_id} 第 {index} 条）"))?;
        if vector.iter().any(|value| !value.is_finite()) {
            return Err(format!(
                "EMBEDDING_FAILED: 模型 {model_id} 第 {index} 条向量包含非有限值"
            ));
        }
        if normalize {
            l2_normalize(vector);
        }
    }
    Ok(vectors)
}

impl EmbeddingEngine for LocalOnnxEngine {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimension(&self) -> usize {
        self.expected_dim
    }

    fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let batch_size = self.batch_size;
        let vectors = {
            let model = self.ensure_loaded()?;
            model.embed(texts, batch_size)?
        };
        finalize_vectors(
            &self.model_id,
            self.expected_dim,
            self.normalize,
            vectors,
            texts.len(),
        )
    }
}

pub fn probe_local_model_dimension(
    model: &str,
    env_override: Option<&Path>,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Result<i64, String> {
    let loader: &ModelLoader = &load_fastembed_model;
    probe_local_model_dimension_with_loader(model, env_override, resource_dir, app_data_dir, loader)
}

fn probe_local_model_dimension_with_loader(
    model: &str,
    env_override: Option<&Path>,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
    loader: &ModelLoader,
) -> Result<i64, String> {
    let model_name = model.trim();
    if model_name.is_empty() {
        return Err("VALIDATION_FAILED: 参数不合法：模型名称不能为空".to_string());
    }
    let env_override = match env_override {
        Some(path) => Some(path.to_path_buf()),
        None => std::env::var_os(EMBEDDING_MODEL_DIR_ENV).map(PathBuf::from),
    };
    let resolved = resolve_model_dir_for(
        model_name,
        env_override.as_deref(),
        resource_dir,
        app_data_dir,
    )?;
    let mut backend = loader(&resolved.path)?;
    let vectors = backend.embed(&["dimension probe"], Some(1))?;
    if vectors.len() != 1 {
        return Err(format!(
            "EMBEDDING_FAILED: 维度探测期望返回 1 条向量，实际返回 {} 条",
            vectors.len()
        ));
    }
    let dim = vectors[0].len();
    if dim == 0 {
        return Err("EMBEDDING_FAILED: 维度探测返回空向量".to_string());
    }
    i64::try_from(dim).map_err(|_| "EMBEDDING_FAILED: 模型维度超出范围".to_string())
}

#[derive(Debug, Default)]
struct PauseState {
    paused: bool,
    arrived: usize,
}

#[derive(Debug, Default)]
pub struct MockPauseGate {
    state: Mutex<PauseState>,
    condvar: Condvar,
}

impl MockPauseGate {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> MutexGuard<'_, PauseState> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn pause(&self) {
        let mut state = self.lock_state();
        state.paused = true;
    }

    pub fn resume(&self) {
        let mut state = self.lock_state();
        state.paused = false;
        self.condvar.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.lock_state().paused
    }

    pub fn arrived(&self) -> usize {
        self.lock_state().arrived
    }

    pub fn wait_until_arrived(&self, expected: usize, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock_state();
        while state.arrived < expected {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, wait_result) = self
                .condvar
                .wait_timeout(state, remaining)
                .unwrap_or_else(|error| error.into_inner());
            state = guard;
            if state.arrived < expected && wait_result.timed_out() {
                return false;
            }
        }
        true
    }

    pub(crate) fn block_if_paused(&self) {
        let mut state = self.lock_state();
        state.arrived += 1;
        self.condvar.notify_all();
        while state.paused {
            state = self
                .condvar
                .wait(state)
                .unwrap_or_else(|error| error.into_inner());
        }
    }
}

pub struct MockEmbeddingEngine {
    model_id: String,
    dimension: usize,
    normalize: bool,
    batch_calls: usize,
    query_calls: usize,
    recorded_texts: Vec<String>,
    gate: Arc<MockPauseGate>,
    failure_batch_call: Option<usize>,
}

impl MockEmbeddingEngine {
    pub fn new(model_id: impl Into<String>, dimension: usize) -> Self {
        Self {
            model_id: model_id.into(),
            dimension,
            normalize: true,
            batch_calls: 0,
            query_calls: 0,
            recorded_texts: Vec::new(),
            gate: Arc::new(MockPauseGate::new()),
            failure_batch_call: None,
        }
    }

    pub fn with_normalize(mut self, normalize: bool) -> Self {
        self.normalize = normalize;
        self
    }

    pub fn with_pause_gate(mut self, gate: Arc<MockPauseGate>) -> Self {
        self.gate = gate;
        self
    }

    pub fn with_failure_on_batch_call(mut self, call_number: usize) -> Self {
        self.failure_batch_call = Some(call_number);
        self
    }

    pub fn pause_gate(&self) -> Arc<MockPauseGate> {
        Arc::clone(&self.gate)
    }

    pub fn batch_call_count(&self) -> usize {
        self.batch_calls
    }

    pub fn query_call_count(&self) -> usize {
        self.query_calls
    }

    pub fn total_call_count(&self) -> usize {
        self.batch_calls + self.query_calls
    }

    pub fn recorded_texts(&self) -> &[String] {
        &self.recorded_texts
    }

    fn validate_dimension(&self) -> Result<(), String> {
        if self.dimension == 0 {
            return Err("VALIDATION_FAILED: 参数不合法：Mock 嵌入维度必须大于 0".to_string());
        }
        Ok(())
    }

    fn vector_for(&self, text: &str) -> Vec<f32> {
        let mut vector = Vec::with_capacity(self.dimension);
        let mut counter = 0u64;
        while vector.len() < self.dimension {
            let mut hasher = Sha256::new();
            hasher.update(self.model_id.as_bytes());
            hasher.update([0u8]);
            hasher.update(text.as_bytes());
            hasher.update(counter.to_le_bytes());
            let digest = hasher.finalize();
            for chunk in digest.chunks_exact(4) {
                if vector.len() == self.dimension {
                    break;
                }
                let raw = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let fraction = f64::from(raw) / (f64::from(u32::MAX) + 1.0);
                vector.push((0.25 + fraction * 0.75) as f32);
            }
            counter += 1;
        }
        if self.normalize {
            l2_normalize(&mut vector);
        }
        vector
    }
}

impl EmbeddingEngine for MockEmbeddingEngine {
    fn model_id(&self) -> &str {
        &self.model_id
    }

    fn dimension(&self) -> usize {
        self.dimension
    }

    fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        self.validate_dimension()?;
        self.batch_calls += 1;
        let call_number = self.batch_calls;
        for text in texts {
            self.recorded_texts.push((*text).to_string());
        }
        self.gate.block_if_paused();
        if self.failure_batch_call == Some(call_number) {
            return Err(format!(
                "EMBEDDING_FAILED: Mock 第 {call_number} 次批量嵌入失败"
            ));
        }
        Ok(texts.iter().map(|text| self.vector_for(text)).collect())
    }

    fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
        self.validate_dimension()?;
        self.query_calls += 1;
        self.recorded_texts.push(query.to_string());
        self.gate.block_if_paused();
        Ok(self.vector_for(query))
    }
}

pub struct EmbeddingEngineRegistry {
    env_override: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    app_data_dir: Option<PathBuf>,
    engines: Mutex<HashMap<String, SharedEmbeddingEngine>>,
    cloud_engines: Mutex<HashMap<String, SharedEmbeddingEngine>>,
    credential_store: Option<Arc<dyn CredentialStore>>,
    cloud_transport: Option<Arc<dyn CloudHttpTransport>>,
}

impl Default for EmbeddingEngineRegistry {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl EmbeddingEngineRegistry {
    pub fn new(resource_dir: Option<PathBuf>, app_data_dir: Option<PathBuf>) -> Self {
        Self {
            env_override: None,
            resource_dir,
            app_data_dir,
            engines: Mutex::new(HashMap::new()),
            cloud_engines: Mutex::new(HashMap::new()),
            credential_store: None,
            cloud_transport: None,
        }
    }

    pub fn with_env_override(
        env_override: Option<PathBuf>,
        resource_dir: Option<PathBuf>,
        app_data_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            env_override,
            resource_dir,
            app_data_dir,
            engines: Mutex::new(HashMap::new()),
            cloud_engines: Mutex::new(HashMap::new()),
            credential_store: None,
            cloud_transport: None,
        }
    }

    pub fn with_cloud(
        mut self,
        credential_store: Arc<dyn CredentialStore>,
        cloud_transport: Arc<dyn CloudHttpTransport>,
    ) -> Self {
        self.credential_store = Some(credential_store);
        self.cloud_transport = Some(cloud_transport);
        self
    }

    pub fn credential_store(&self) -> Option<Arc<dyn CredentialStore>> {
        self.credential_store.clone()
    }

    pub fn cloud_transport(&self) -> Option<Arc<dyn CloudHttpTransport>> {
        self.cloud_transport.clone()
    }

    fn require_credential_store(&self) -> Result<Arc<dyn CredentialStore>, String> {
        self.credential_store
            .clone()
            .ok_or_else(|| CLOUD_STORE_UNAVAILABLE_ERROR.to_string())
    }

    fn require_cloud_transport(&self) -> Result<Arc<dyn CloudHttpTransport>, String> {
        self.cloud_transport
            .clone()
            .ok_or_else(|| CLOUD_ADAPTER_UNAVAILABLE_ERROR.to_string())
    }

    fn engine_key(
        &self,
        profile: &EmbeddingProfile,
    ) -> Result<(String, usize), String> {
        let model = profile.model.trim();
        if model.is_empty() {
            return Err("VALIDATION_FAILED: 参数不合法：索引配置模型名称不能为空".to_string());
        }
        if profile.dim <= 0 {
            return Err(format!(
                "VALIDATION_FAILED: 参数不合法：索引配置 {} 的维度必须大于 0",
                profile.id
            ));
        }
        let expected_dim = usize::try_from(profile.dim)
            .map_err(|_| "VALIDATION_FAILED: 参数不合法：索引配置维度超出范围".to_string())?;
        let key = format!("local|{model}|{expected_dim}|{}", profile.normalize);
        Ok((key, expected_dim))
    }

    fn effective_env_override(&self) -> Option<PathBuf> {
        match &self.env_override {
            Some(path) => Some(path.clone()),
            None => std::env::var_os(EMBEDDING_MODEL_DIR_ENV).map(PathBuf::from),
        }
    }

    pub fn register_engine(
        &self,
        profile: &EmbeddingProfile,
        engine: SharedEmbeddingEngine,
    ) -> Result<(), String> {
        let (key, expected_dim) = self.engine_key(profile)?;
        let actual_dim = engine
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .dimension();
        validate_embedding_dimension(actual_dim, expected_dim)?;
        self.engines
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key, engine);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn register_engine_unchecked(
        &self,
        profile: &EmbeddingProfile,
        engine: SharedEmbeddingEngine,
    ) -> Result<(), String> {
        let (key, _) = self.engine_key(profile)?;
        self.engines
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key, engine);
        Ok(())
    }

    pub fn prepare_profile_engine(
        &self,
        profile: &EmbeddingProfile,
    ) -> Result<SharedEmbeddingEngine, String> {
        let (key, expected_dim) = self.engine_key(profile)?;
        {
            let engines = self
                .engines
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(engine) = engines.get(&key) {
                let actual_dim = engine
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .dimension();
                validate_embedding_dimension(actual_dim, expected_dim)?;
                return Ok(Arc::clone(engine));
            }
        }
        let env_override = self.effective_env_override();
        resolve_model_dir_for(
            profile.model.trim(),
            env_override.as_deref(),
            self.resource_dir.as_deref(),
            self.app_data_dir.as_deref(),
        )?;
        self.resolve_local(profile)
    }

    pub fn verify_profile_model(&self, profile: &EmbeddingProfile) -> Result<i64, String> {
        let (key, expected_dim) = self.engine_key(profile)?;
        {
            let engines = self
                .engines
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(engine) = engines.get(&key) {
                let actual_dim = engine
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .dimension();
                validate_embedding_dimension(actual_dim, expected_dim)?;
                return Ok(profile.dim);
            }
        }
        let probed = self.probe_dimension(&profile.model)?;
        if probed != profile.dim {
            return Err(format!(
                "EMBEDDING_DIM_MISMATCH: 向量维度不一致：期望 {}，实际 {probed}",
                profile.dim
            ));
        }
        Ok(probed)
    }

    pub fn resolve_local(
        &self,
        profile: &EmbeddingProfile,
    ) -> Result<SharedEmbeddingEngine, String> {
        let model = profile.model.trim();
        let (key, expected_dim) = self.engine_key(profile)?;

        let mut engines = self
            .engines
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(engine) = engines.get(&key) {
            return Ok(Arc::clone(engine));
        }

        let options = LocalOnnxEngineOptions {
            model: model.to_string(),
            expected_dim,
            normalize: profile.normalize,
            batch_size: Some(DEFAULT_LOCAL_BATCH_SIZE),
            env_override: self.env_override.clone(),
            resource_dir: self.resource_dir.clone(),
            app_data_dir: self.app_data_dir.clone(),
        };
        let engine: SharedEmbeddingEngine =
            Arc::new(Mutex::new(Box::new(LocalOnnxEngine::new(options))));
        engines.insert(key, Arc::clone(&engine));
        Ok(engine)
    }

    pub fn probe_dimension(&self, model: &str) -> Result<i64, String> {
        probe_local_model_dimension(
            model,
            self.env_override.as_deref(),
            self.resource_dir.as_deref(),
            self.app_data_dir.as_deref(),
        )
    }

    fn cloud_engine_key(
        profile: &EmbeddingProfile,
        provider: &InferenceProvider,
    ) -> Result<(String, usize), String> {
        let model = profile.model.trim();
        if model.is_empty() {
            return Err("VALIDATION_FAILED: 参数不合法：索引配置模型名称不能为空".to_string());
        }
        if profile.dim <= 0 {
            return Err(format!(
                "VALIDATION_FAILED: 参数不合法：索引配置 {} 的维度必须大于 0",
                profile.id
            ));
        }
        let expected_dim = usize::try_from(profile.dim)
            .map_err(|_| "VALIDATION_FAILED: 参数不合法：索引配置维度超出范围".to_string())?;
        let key = format!(
            "cloud|{}|{}|{}|{}|{}|{}|{}|{}",
            provider.id.trim(),
            provider.label.trim(),
            provider.base_url.trim().trim_end_matches('/'),
            provider
                .api_key_ref
                .as_deref()
                .map(str::trim)
                .unwrap_or(""),
            model,
            expected_dim,
            profile.normalize,
            provider.timeout_ms
        );
        Ok((key, expected_dim))
    }

    pub fn prepare_cloud_profile_engine(
        &self,
        profile: &EmbeddingProfile,
        provider: &InferenceProvider,
    ) -> Result<SharedEmbeddingEngine, String> {
        if provider.kind.trim() != "openai_compatible" {
            return Err("VALIDATION_FAILED: 参数不合法：云端索引配置必须绑定 openai_compatible 推理配置"
                .to_string());
        }
        let (key, expected_dim) = Self::cloud_engine_key(profile, provider)?;
        let store = self.require_credential_store()?;
        let transport = self.require_cloud_transport()?;
        let credential_key = crate::rag::cloud_embedding::ensure_provider_credential(provider, store.as_ref())?;
        let mut cloud_engines = self
            .cloud_engines
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(engine) = cloud_engines.get(&key) {
            return Ok(Arc::clone(engine));
        }
        let engine = OpenAiEmbeddingEngine::new(
            provider.id.clone(),
            provider.label.clone(),
            provider.base_url.clone(),
            profile.model.trim().to_string(),
            Some(expected_dim),
            profile.normalize,
            provider.timeout_ms,
            credential_key,
            store,
            transport,
        );
        let engine: SharedEmbeddingEngine = Arc::new(Mutex::new(Box::new(engine)));
        cloud_engines.insert(key, Arc::clone(&engine));
        Ok(engine)
    }

    pub fn probe_cloud_dimension(
        &self,
        provider: &InferenceProvider,
        model: &str,
    ) -> Result<i64, String> {
        if provider.kind.trim() != "openai_compatible" {
            return Err("VALIDATION_FAILED: 参数不合法：云端维度探测仅支持 openai_compatible 推理配置"
                .to_string());
        }
        let model = model.trim();
        if model.is_empty() {
            return Err("VALIDATION_FAILED: 参数不合法：模型名称不能为空".to_string());
        }
        let store = self.require_credential_store()?;
        let transport = self.require_cloud_transport()?;
        let credential_key =
            crate::rag::cloud_embedding::ensure_provider_credential(provider, store.as_ref())?;
        probe_cloud_dimension_with_transport(
            &provider.id,
            &provider.label,
            &provider.base_url,
            model,
            provider.timeout_ms,
            &credential_key,
            store,
            transport,
        )
    }

    pub fn cached_engine_count(&self) -> usize {
        self.engines
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    pub fn cached_cloud_engine_count(&self) -> usize {
        self.cloud_engines
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;
    use crate::rag::model_dir::REQUIRED_MODEL_FILES;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("kgn-embedding-engine-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("创建临时目录失败");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_model_stubs(dir: &Path) {
        for relative in REQUIRED_MODEL_FILES {
            let path = dir.join(relative);
            fs::create_dir_all(path.parent().expect("模型文件应有父目录")).expect("创建目录失败");
            fs::write(path, b"stub").expect("写入模型文件失败");
        }
    }

    struct FixedBackend {
        vector: Vec<f32>,
        calls: Arc<AtomicUsize>,
    }

    impl RawTextModel for FixedBackend {
        fn embed(
            &mut self,
            texts: &[&str],
            _batch_size: Option<usize>,
        ) -> Result<Vec<Vec<f32>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(vec![self.vector.clone(); texts.len()])
        }
    }

    fn fake_loader(
        vector: Vec<f32>,
        load_count: Arc<AtomicUsize>,
        backend_calls: Arc<AtomicUsize>,
    ) -> Arc<ModelLoader> {
        Arc::new(move |_dir: &Path| {
            load_count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FixedBackend {
                vector: vector.clone(),
                calls: Arc::clone(&backend_calls),
            }) as Box<dyn RawTextModel>)
        })
    }

    fn sample_profile(id: &str, model: &str, dim: i64, normalize: bool) -> EmbeddingProfile {
        EmbeddingProfile {
            id: id.to_string(),
            provider_id: "builtin-local-onnx".to_string(),
            label: format!("测试配置 {id}"),
            model: model.to_string(),
            dim,
            normalize,
            chunk_size: 400,
            chunk_overlap: 50,
            scope: "all".to_string(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn l2_normalize_produces_unit_length_and_keeps_zero_vector() {
        let mut vector = [3.0_f32, 4.0];
        l2_normalize(&mut vector);
        assert!((vector[0] - 0.6).abs() < 1e-6);
        assert!((vector[1] - 0.8).abs() < 1e-6);
        assert!((l2_norm(&vector) - 1.0).abs() < 1e-6);

        let mut zero = [0.0_f32, 0.0, 0.0];
        l2_normalize(&mut zero);
        assert_eq!(zero, [0.0, 0.0, 0.0]);

        let mut empty: [f32; 0] = [];
        l2_normalize(&mut empty);
        assert_eq!(l2_norm(&empty), 0.0);
    }

    #[test]
    fn embedding_blob_roundtrip_uses_little_endian_and_checks_length_and_dim() {
        let vector = vec![1.0_f32, -2.5, 0.125, 0.034];
        let blob = encode_embedding_blob(&vector);
        assert_eq!(blob.len(), vector.len() * 4);
        assert_eq!(&blob[0..4], &1.0_f32.to_le_bytes());
        assert_eq!(decode_embedding_blob(&blob).expect("解码失败"), vector);

        assert_eq!(encode_embedding_blob(&[]), Vec::<u8>::new());
        assert_eq!(
            decode_embedding_blob(&[]).expect("空向量应可解码"),
            Vec::<f32>::new()
        );

        let bad_len = decode_embedding_blob(&[1, 2, 3]).expect_err("非 4 倍数长度应拒绝");
        assert!(bad_len.starts_with("VALIDATION_FAILED: "), "{bad_len}");

        let mismatch = decode_embedding_blob_with_dim(&blob, 5).expect_err("维度不一致应拒绝");
        assert!(
            mismatch.starts_with("EMBEDDING_DIM_MISMATCH: "),
            "{mismatch}"
        );
        assert_eq!(
            decode_embedding_blob_with_dim(&blob, 4).expect("维度一致应成功"),
            vector
        );
    }

    #[test]
    fn local_engine_is_lazy_loads_once_and_normalizes() {
        let root = TempDir::new();
        let model_dir = root.path.join("fake-model-dir");
        write_model_stubs(&model_dir);
        let loader_calls = Arc::new(AtomicUsize::new(0));
        let backend_calls = Arc::new(AtomicUsize::new(0));
        let loader = fake_loader(
            vec![3.0, 4.0],
            Arc::clone(&loader_calls),
            Arc::clone(&backend_calls),
        );
        let options = LocalOnnxEngineOptions::new("bge-small-zh-v1.5", 2)
            .with_env_override(Some(model_dir.clone()));
        let mut engine = LocalOnnxEngine::with_loader(options, loader);

        assert_eq!(engine.model_id(), "bge-small-zh-v1.5");
        assert_eq!(engine.dimension(), 2);
        assert!(!engine.is_loaded());
        assert_eq!(
            engine.embed_batch(&[]).expect("空批次应成功"),
            Vec::<Vec<f32>>::new()
        );
        assert_eq!(loader_calls.load(Ordering::SeqCst), 0);
        assert!(!engine.is_loaded());

        let vectors = engine.embed_batch(&["a", "b"]).expect("批量嵌入失败");
        assert_eq!(vectors.len(), 2);
        for vector in &vectors {
            assert_eq!(vector.len(), 2);
            assert!((vector[0] - 0.6).abs() < 1e-6, "{vector:?}");
            assert!((vector[1] - 0.8).abs() < 1e-6, "{vector:?}");
            assert!((l2_norm(vector) - 1.0).abs() < 1e-6);
        }
        assert!(engine.is_loaded());
        assert_eq!(loader_calls.load(Ordering::SeqCst), 1);

        let query = engine.embed_query("a").expect("查询嵌入失败");
        assert_eq!(query.len(), 2);
        assert!((l2_norm(&query) - 1.0).abs() < 1e-6);
        let _ = engine.embed_batch(&["c"]).expect("再次嵌入失败");
        assert_eq!(loader_calls.load(Ordering::SeqCst), 1, "模型应只加载一次");
        assert_eq!(backend_calls.load(Ordering::SeqCst), 3);

        let raw_loader_calls = Arc::new(AtomicUsize::new(0));
        let raw_backend_calls = Arc::new(AtomicUsize::new(0));
        let raw_loader = fake_loader(
            vec![3.0, 4.0],
            Arc::clone(&raw_loader_calls),
            Arc::clone(&raw_backend_calls),
        );
        let raw_options = LocalOnnxEngineOptions::new("bge-small-zh-v1.5", 2)
            .with_normalize(false)
            .with_env_override(Some(model_dir));
        let mut raw_engine = LocalOnnxEngine::with_loader(raw_options, raw_loader);
        let raw_vectors = raw_engine.embed_batch(&["a"]).expect("未归一化嵌入失败");
        assert_eq!(raw_vectors, vec![vec![3.0, 4.0]]);
        assert_eq!(raw_loader_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn local_engine_rejects_dimension_mismatch_and_reports_missing_model() {
        let root = TempDir::new();
        let model_dir = root.path.join("fake-model-dir");
        write_model_stubs(&model_dir);
        let loader_calls = Arc::new(AtomicUsize::new(0));
        let backend_calls = Arc::new(AtomicUsize::new(0));
        let loader = fake_loader(
            vec![3.0, 4.0],
            Arc::clone(&loader_calls),
            Arc::clone(&backend_calls),
        );
        let options =
            LocalOnnxEngineOptions::new("bge-small-zh-v1.5", 3).with_env_override(Some(model_dir));
        let mut engine = LocalOnnxEngine::with_loader(options, loader);

        let error = engine.embed_batch(&["a"]).expect_err("维度不一致应拒绝");
        assert!(error.starts_with("EMBEDDING_DIM_MISMATCH: "), "{error}");

        let missing_calls = Arc::new(AtomicUsize::new(0));
        let missing_backend_calls = Arc::new(AtomicUsize::new(0));
        let missing_loader = fake_loader(
            vec![1.0],
            Arc::clone(&missing_calls),
            Arc::clone(&missing_backend_calls),
        );
        let missing_options = LocalOnnxEngineOptions::new("bge-small-zh-v1.5", 1)
            .with_env_override(Some(root.path.join("missing-model")));
        let mut missing_engine = LocalOnnxEngine::with_loader(missing_options, missing_loader);
        let error = missing_engine
            .embed_query("a")
            .expect_err("模型缺失应返回 MODEL_NOT_FOUND");
        assert!(error.starts_with("MODEL_NOT_FOUND: "), "{error}");
        assert_eq!(missing_calls.load(Ordering::SeqCst), 0);
        assert!(!missing_engine.is_loaded());
    }

    #[test]
    fn probe_dimension_returns_backend_dimension_and_requires_model_files() {
        let root = TempDir::new();
        let model_dir = root.path.join("fake-model-dir");
        write_model_stubs(&model_dir);
        let load_count = Arc::new(AtomicUsize::new(0));
        let backend_calls = Arc::new(AtomicUsize::new(0));
        let loader = fake_loader(vec![0.1; 7], Arc::clone(&load_count), backend_calls);
        let dim = probe_local_model_dimension_with_loader(
            "custom-local",
            Some(&model_dir),
            None,
            None,
            loader.as_ref(),
        )
        .expect("维度探测失败");
        assert_eq!(dim, 7);
        assert_eq!(load_count.load(Ordering::SeqCst), 1);

        let missing_count = Arc::new(AtomicUsize::new(0));
        let missing_loader = fake_loader(
            vec![0.1; 7],
            Arc::clone(&missing_count),
            Arc::new(AtomicUsize::new(0)),
        );
        let error = probe_local_model_dimension_with_loader(
            "custom-local",
            Some(&root.path.join("missing")),
            None,
            None,
            missing_loader.as_ref(),
        )
        .expect_err("缺失模型应失败");
        assert!(error.starts_with("MODEL_NOT_FOUND: "), "{error}");
        assert_eq!(missing_count.load(Ordering::SeqCst), 0);

        let empty = probe_local_model_dimension_with_loader(
            "  ",
            Some(&model_dir),
            None,
            None,
            loader.as_ref(),
        )
        .expect_err("空模型名应失败");
        assert!(empty.starts_with("VALIDATION_FAILED: "), "{empty}");
    }

    #[test]
    fn mock_engine_is_deterministic_and_records_calls() {
        let mut engine = MockEmbeddingEngine::new("mock-local", 8);
        assert_eq!(engine.model_id(), "mock-local");
        assert_eq!(engine.dimension(), 8);

        let first = engine
            .embed_batch(&["链表", "顺序表"])
            .expect("批量嵌入失败");
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|vector| vector.len() == 8));
        assert!(
            first
                .iter()
                .all(|vector| (l2_norm(vector) - 1.0).abs() < 1e-5)
        );
        assert_ne!(first[0], first[1]);
        assert_eq!(engine.batch_call_count(), 1);
        assert_eq!(engine.query_call_count(), 0);
        assert_eq!(
            engine.recorded_texts(),
            &["链表".to_string(), "顺序表".to_string()]
        );

        let second = engine
            .embed_batch(&["链表", "顺序表"])
            .expect("重复嵌入失败");
        assert_eq!(first, second, "相同文本应产生确定向量");

        let query = engine.embed_query("链表").expect("查询嵌入失败");
        assert_eq!(query, first[0]);
        assert_eq!(engine.query_call_count(), 1);
        assert_eq!(engine.total_call_count(), 3);
        assert_eq!(engine.recorded_texts().len(), 5);

        let mut raw_engine = MockEmbeddingEngine::new("mock-local", 8).with_normalize(false);
        let raw = raw_engine.embed_batch(&["链表"]).expect("原始嵌入失败");
        assert!(raw[0].iter().all(|value| (0.25..=1.0).contains(value)));
        assert_ne!(raw[0], first[0]);
        assert!((l2_norm(&raw[0]) - 1.0).abs() > 1e-3);

        let mut invalid = MockEmbeddingEngine::new("mock-local", 0);
        let error = invalid.embed_batch(&["x"]).expect_err("零维度应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED: "), "{error}");
    }

    #[test]
    fn mock_engine_pause_gate_blocks_embedding_until_resumed() {
        let gate = Arc::new(MockPauseGate::new());
        gate.pause();
        let engine = Arc::new(Mutex::new(
            MockEmbeddingEngine::new("mock-local", 4).with_pause_gate(Arc::clone(&gate)),
        ));
        let worker_engine = Arc::clone(&engine);
        let handle = thread::spawn(move || {
            worker_engine
                .lock()
                .expect("获取引擎锁失败")
                .embed_batch(&["暂停测试"])
        });

        assert!(
            gate.wait_until_arrived(1, Duration::from_secs(5)),
            "嵌入线程应到达暂停点"
        );
        assert!(gate.is_paused());
        assert!(!handle.is_finished(), "暂停期间嵌入调用不应完成");
        gate.resume();
        let vectors = handle
            .join()
            .expect("等待线程失败")
            .expect("恢复后嵌入应成功");
        assert_eq!(vectors.len(), 1);
        assert_eq!(vectors[0].len(), 4);
        assert!(!gate.is_paused());
        let engine = engine.lock().expect("获取引擎锁失败");
        assert_eq!(engine.batch_call_count(), 1);
    }

    #[test]
    fn registry_caches_local_engines_by_profile_settings() {
        let registry = EmbeddingEngineRegistry::new(None, None);
        let profile = sample_profile("p1", "bge-small-zh-v1.5", 512, true);

        let first = registry.resolve_local(&profile).expect("解析本地引擎失败");
        let second = registry.resolve_local(&profile).expect("重复解析失败");
        assert!(Arc::ptr_eq(&first, &second), "相同配置应复用同一引擎");

        let same_settings_other_profile = sample_profile("p2", "bge-small-zh-v1.5", 512, true);
        let third = registry
            .resolve_local(&same_settings_other_profile)
            .expect("解析共享配置失败");
        assert!(Arc::ptr_eq(&first, &third), "相同模型参数应共享引擎");
        assert_eq!(registry.cached_engine_count(), 1);

        let other_model = sample_profile("p3", "other-model", 512, true);
        let fourth = registry
            .resolve_local(&other_model)
            .expect("解析其他模型失败");
        assert!(!Arc::ptr_eq(&first, &fourth));

        let other_normalize = sample_profile("p4", "bge-small-zh-v1.5", 512, false);
        let fifth = registry
            .resolve_local(&other_normalize)
            .expect("解析未归一化配置失败");
        assert!(!Arc::ptr_eq(&first, &fifth));
        assert_eq!(registry.cached_engine_count(), 3);

        let bad_dim = sample_profile("p5", "bge-small-zh-v1.5", 0, true);
        let error = registry
            .resolve_local(&bad_dim)
            .err()
            .expect("零维度配置应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED: "), "{error}");

        let empty_model = sample_profile("p6", "  ", 512, true);
        let error = registry
            .resolve_local(&empty_model)
            .err()
            .expect("空模型名应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED: "), "{error}");
    }

    #[test]
    fn registry_probe_reports_model_not_found_for_empty_override() {
        let root = TempDir::new();
        let registry = EmbeddingEngineRegistry::with_env_override(
            Some(root.path.join("missing-model")),
            None,
            None,
        );
        let error = registry
            .probe_dimension("bge-small-zh-v1.5")
            .expect_err("缺失模型应返回 MODEL_NOT_FOUND");
        assert!(error.starts_with("MODEL_NOT_FOUND: "), "{error}");
    }
}
