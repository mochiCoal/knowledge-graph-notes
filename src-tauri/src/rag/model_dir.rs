use std::path::{Path, PathBuf};

pub const EMBEDDING_MODEL_NAME: &str = "bge-small-zh-v1.5";
pub const EMBEDDING_MODEL_DIR_ENV: &str = "KGN_EMBEDDING_MODEL_DIR";

/// 离线加载本地嵌入模型所需的最小文件清单（路径相对模型目录）。
pub const REQUIRED_MODEL_FILES: &[&str] = &[
    "onnx/model.onnx",
    "tokenizer.json",
    "config.json",
    "special_tokens_map.json",
    "tokenizer_config.json",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelDirSource {
    Environment,
    ResourceDir,
    AppDataDir,
}

impl ModelDirSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Environment => EMBEDDING_MODEL_DIR_ENV,
            Self::ResourceDir => "resource_dir/models/bge-small-zh-v1.5",
            Self::AppDataDir => "app_data_dir/models/bge-small-zh-v1.5",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedModelDir {
    pub path: PathBuf,
    pub source: ModelDirSource,
}

pub fn resolve_model_dir(
    env_override: Option<&Path>,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Result<ResolvedModelDir, String> {
    resolve_model_dir_for(
        EMBEDDING_MODEL_NAME,
        env_override,
        resource_dir,
        app_data_dir,
    )
}

pub fn resolve_model_dir_for(
    model_name: &str,
    env_override: Option<&Path>,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Result<ResolvedModelDir, String> {
    let model_name = model_name.trim();
    if model_name.is_empty() {
        return Err("VALIDATION_FAILED: 参数不合法：模型名称不能为空".to_string());
    }

    let mut candidates = Vec::new();

    if let Some(dir) = env_override.filter(|dir| !dir.as_os_str().is_empty()) {
        candidates.push((dir.to_path_buf(), ModelDirSource::Environment));
    }

    if let Some(dir) = resource_dir {
        candidates.push((
            dir.join("models").join(model_name),
            ModelDirSource::ResourceDir,
        ));
    }

    if let Some(dir) = app_data_dir {
        candidates.push((
            dir.join("models").join(model_name),
            ModelDirSource::AppDataDir,
        ));
    }

    for (path, source) in &candidates {
        if has_required_model_files(path) {
            return Ok(ResolvedModelDir {
                path: path.clone(),
                source: *source,
            });
        }
    }

    Err(model_not_found_message(
        model_name,
        resource_dir,
        app_data_dir,
    ))
}

pub fn resolve_model_dir_from_env(
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Result<ResolvedModelDir, String> {
    resolve_model_dir_for_env(EMBEDDING_MODEL_NAME, resource_dir, app_data_dir)
}

pub fn resolve_model_dir_for_env(
    model_name: &str,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> Result<ResolvedModelDir, String> {
    let env_override = std::env::var_os(EMBEDDING_MODEL_DIR_ENV).map(PathBuf::from);
    resolve_model_dir_for(
        model_name,
        env_override.as_deref(),
        resource_dir,
        app_data_dir,
    )
}

pub fn has_required_model_files(dir: &Path) -> bool {
    dir.is_dir()
        && REQUIRED_MODEL_FILES
            .iter()
            .all(|relative| dir.join(relative).is_file())
}

#[cfg(any(debug_assertions, test))]
pub fn prefer_dev_resource_dir(
    resource_dir: Option<PathBuf>,
    app_data_dir: Option<&Path>,
    dev_root: Option<&Path>,
) -> Option<PathBuf> {
    let contains_model = |root: &Path| {
        has_required_model_files(&root.join("models").join(EMBEDDING_MODEL_NAME))
    };
    if resource_dir.as_deref().is_some_and(contains_model)
        || app_data_dir.is_some_and(contains_model)
    {
        return resource_dir;
    }
    match dev_root.filter(|root| contains_model(root)) {
        Some(root) => Some(root.to_path_buf()),
        None => resource_dir,
    }
}

fn model_not_found_message(
    model_name: &str,
    resource_dir: Option<&Path>,
    app_data_dir: Option<&Path>,
) -> String {
    let resource_hint = resource_dir
        .map(|dir| dir.join("models").join(model_name).display().to_string())
        .unwrap_or_else(|| format!("<应用资源目录>/models/{model_name}"));
    let app_data_hint = app_data_dir
        .map(|dir| dir.join("models").join(model_name).display().to_string())
        .unwrap_or_else(|| format!("<应用数据目录>/models/{model_name}"));
    let manifest = REQUIRED_MODEL_FILES.join("、");

    format!(
        "MODEL_NOT_FOUND: 未找到本地嵌入模型 {model_name}。请将模型文件（{manifest}）放到以下任一位置：环境变量 {EMBEDDING_MODEL_DIR_ENV} 指向的目录、{resource_hint} 或 {app_data_hint}。"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-model-dir-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("创建临时目录失败");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_model_files(dir: &Path) {
        for relative in REQUIRED_MODEL_FILES {
            let path = dir.join(relative);
            fs::create_dir_all(path.parent().expect("模型文件应有父目录")).expect("创建目录失败");
            fs::write(path, b"stub").expect("写入模型文件失败");
        }
    }

    #[test]
    fn env_override_takes_precedence_over_resource_and_app_data() {
        let root = TempDir::new();
        let env_dir = root.path.join("env-model");
        let resource_dir = root.path.join("resource");
        let app_data_dir = root.path.join("app-data");
        write_model_files(&env_dir);
        write_model_files(&resource_dir.join("models").join(EMBEDDING_MODEL_NAME));
        write_model_files(&app_data_dir.join("models").join(EMBEDDING_MODEL_NAME));

        let resolved = resolve_model_dir(Some(&env_dir), Some(&resource_dir), Some(&app_data_dir))
            .expect("应命中环境变量目录");
        assert_eq!(resolved.path, env_dir);
        assert_eq!(resolved.source, ModelDirSource::Environment);
    }

    #[test]
    fn incomplete_env_dir_falls_back_to_resource_then_app_data() {
        let root = TempDir::new();
        let incomplete_env = root.path.join("env-model");
        let resource_dir = root.path.join("resource");
        let app_data_dir = root.path.join("app-data");
        let resource_model = resource_dir.join("models").join(EMBEDDING_MODEL_NAME);
        let app_data_model = app_data_dir.join("models").join(EMBEDDING_MODEL_NAME);

        fs::create_dir_all(incomplete_env.join("onnx")).expect("创建环境变量目录失败");
        fs::write(incomplete_env.join("onnx/model.onnx"), b"partial").expect("写入部分模型失败");

        let resolved = resolve_model_dir(
            Some(&incomplete_env),
            Some(&resource_dir),
            Some(&app_data_dir),
        );
        assert!(resolved.is_err(), "缺少清单文件的目录不应被视为可用模型");

        write_model_files(&resource_model);
        write_model_files(&app_data_model);
        let resolved = resolve_model_dir(
            Some(&incomplete_env),
            Some(&resource_dir),
            Some(&app_data_dir),
        )
        .expect("应回退到资源目录");
        assert_eq!(resolved.path, resource_model);
        assert_eq!(resolved.source, ModelDirSource::ResourceDir);

        fs::remove_dir_all(resource_model.parent().expect("存在 models 父目录"))
            .expect("删除资源模型失败");
        let resolved = resolve_model_dir(
            Some(&incomplete_env),
            Some(&resource_dir),
            Some(&app_data_dir),
        )
        .expect("应回退到应用数据目录");
        assert_eq!(resolved.path, app_data_model);
        assert_eq!(resolved.source, ModelDirSource::AppDataDir);
    }

    #[test]
    fn missing_model_reports_error_code_and_search_locations() {
        let root = TempDir::new();
        let resource_dir = root.path.join("resource");
        let app_data_dir = root.path.join("app-data");

        let error = resolve_model_dir(
            Some(&root.path.join("missing-env")),
            Some(&resource_dir),
            Some(&app_data_dir),
        )
        .expect_err("所有候选目录缺失时应返回错误");

        assert!(error.starts_with("MODEL_NOT_FOUND: "), "{error}");
        assert!(error.contains(EMBEDDING_MODEL_DIR_ENV), "{error}");
        let normalized = error.replace('\\', "/");
        assert!(
            normalized.contains("models/bge-small-zh-v1.5"),
            "{normalized}"
        );
        assert!(error.contains("onnx/model.onnx"), "{error}");
    }

    #[test]
    fn resolve_model_dir_for_uses_requested_model_name() {
        let root = TempDir::new();
        let resource_dir = root.path.join("resource");
        let custom_model_dir = resource_dir.join("models").join("custom-local");
        write_model_files(&custom_model_dir);

        let resolved = resolve_model_dir_for(
            "custom-local",
            Some(&root.path.join("missing-env")),
            Some(&resource_dir),
            None,
        )
        .expect("应解析到指定模型名目录");
        assert_eq!(resolved.path, custom_model_dir);
        assert_eq!(resolved.source, ModelDirSource::ResourceDir);

        let error = resolve_model_dir_for(
            "another-model",
            Some(&root.path.join("missing-env")),
            Some(&resource_dir),
            None,
        )
        .expect_err("缺失模型应失败");
        assert!(error.starts_with("MODEL_NOT_FOUND: "), "{error}");
        assert!(error.contains("another-model"), "{error}");
        let normalized = error.replace('\\', "/");
        assert!(normalized.contains("models/another-model"), "{normalized}");
    }

    #[test]
    fn prefer_dev_resource_dir_falls_back_to_dev_root_only_when_needed() {
        let root = TempDir::new();
        let resource_dir = root.path.join("target-debug");
        let app_data_dir = root.path.join("app-data");
        let dev_root = root.path.join("src-tauri");
        let dev_model = dev_root.join("models").join(EMBEDDING_MODEL_NAME);
        write_model_files(&dev_model);

        let selected = prefer_dev_resource_dir(
            Some(resource_dir.clone()),
            Some(&app_data_dir),
            Some(&dev_root),
        );
        assert_eq!(selected, Some(dev_root.clone()));

        let packaged_model = resource_dir.join("models").join(EMBEDDING_MODEL_NAME);
        write_model_files(&packaged_model);
        let selected = prefer_dev_resource_dir(
            Some(resource_dir.clone()),
            Some(&app_data_dir),
            Some(&dev_root),
        );
        assert_eq!(selected, Some(resource_dir));

        let app_model = app_data_dir.join("models").join(EMBEDDING_MODEL_NAME);
        write_model_files(&app_model);
        let selected = prefer_dev_resource_dir(
            Some(root.path.join("empty-target")),
            Some(&app_data_dir),
            Some(&dev_root),
        );
        assert_eq!(selected, Some(root.path.join("empty-target")));
    }
}
