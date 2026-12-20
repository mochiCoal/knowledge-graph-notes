use std::fs;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

use crate::models::cloud_backup::{
    CloudBackupConfig, CloudBackupConfigView, CloudBackupRun, CloudBackupStatus,
    CloudBackupStatusSnapshot, SaveCloudBackupConfigInput,
};
use crate::rag::credentials::CredentialStore;

const DEFAULT_CONFIG_LABEL: &str = "我的云端备份";
const DEFAULT_REMOTE_PATH: &str = "knowledge-graph-notes";
const ENCRYPTION_MODE: &str = "age_passphrase";
const DEVICE_ID_KEY: &str = "cloud_backup.device_id";
const DEVICE_LABEL_KEY: &str = "cloud_backup.device_label";
const RECENT_RUNS_LIMIT: i64 = 50;

const CLOUD_BACKUP_NOT_CONFIGURED: &str =
    "CLOUD_BACKUP_NOT_CONFIGURED: 尚未配置云端备份，请打开设置完成配置";
const UNSUPPORTED_PROVIDER: &str =
    "UNSUPPORTED_PROVIDER: 当前版本不支持该云服务，请选择 WebDAV 或同步文件夹";
const CREDENTIAL_NOT_FOUND: &str = "CREDENTIAL_NOT_FOUND: 未找到云端凭据，请重新填写密码或口令";
const CREDENTIAL_STORE_FAILED: &str =
    "CREDENTIAL_STORE_FAILED: 系统凭据库不可用，请检查系统凭据服务或稍后重试";
const PASSPHRASE_REQUIRED: &str =
    "PASSPHRASE_REQUIRED: 需要输入加密口令，请输入口令或启用「记住口令」";
const PASSPHRASE_MIN_CHARS: usize = 12;

const CONFIG_COLUMNS: &str = "id, provider, label, endpoint, remote_path, username, password_ref, passphrase_ref, encryption_mode, enabled, interval_minutes, retention_count, retention_days, include_rag_index, timeout_ms, allow_insecure_http, created_at, updated_at";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

pub(crate) fn map_store_error(error: String) -> String {
    if error.starts_with("CREDENTIAL_STORE_FAILED:") {
        CREDENTIAL_STORE_FAILED.to_string()
    } else {
        validation_error("云端凭据参数不合法")
    }
}

pub(crate) fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub(crate) fn password_credential_key(config_id: &str) -> String {
    format!("kgn:cloud-backup:{}:password", config_id.trim())
}

pub(crate) fn passphrase_credential_key(config_id: &str) -> String {
    format!("kgn:cloud-backup:{}:passphrase", config_id.trim())
}

pub(crate) fn default_device_label() -> String {
    for name in ["COMPUTERNAME", "HOSTNAME", "HOST"] {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "本机设备".to_string()
}

pub(crate) fn non_empty_trimmed(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

pub(crate) fn read_optional_setting_string(
    conn: &Connection,
    key: &str,
) -> Result<Option<String>, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("读取云端备份设置失败：{e}"))?;
    let Some(raw) = raw else {
        return Ok(None);
    };
    let value: Value =
        serde_json::from_str(&raw).map_err(|e| format!("解析云端备份设置 {key} 失败：{e}"))?;
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(non_empty_trimmed(Some(&text)).map(str::to_string)),
        _ => Err(format!("云端备份设置 {key} 的格式无效")),
    }
}

fn write_setting_string(
    conn: &Connection,
    key: &str,
    value: &str,
    updated_at: &str,
) -> Result<(), String> {
    let encoded =
        serde_json::to_string(value).map_err(|e| format!("编码云端备份设置 {key} 失败：{e}"))?;
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, encoded, updated_at],
    )
    .map_err(|e| format!("保存云端备份设置 {key} 失败：{e}"))?;
    Ok(())
}

pub(crate) fn ensure_device_identity(conn: &Connection, now: &str) -> Result<(), String> {
    if read_optional_setting_string(conn, DEVICE_ID_KEY)?.is_none() {
        let generated = Uuid::new_v4().to_string();
        if generated.trim().is_empty() {
            return Err(validation_error("生成设备 ID 失败"));
        }
        write_setting_string(conn, DEVICE_ID_KEY, &generated, now)?;
    }
    if read_optional_setting_string(conn, DEVICE_LABEL_KEY)?.is_none() {
        write_setting_string(conn, DEVICE_LABEL_KEY, &default_device_label(), now)?;
    }
    Ok(())
}

fn config_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CloudBackupConfig> {
    Ok(CloudBackupConfig {
        id: row.get(0)?,
        provider: row.get(1)?,
        label: row.get(2)?,
        endpoint: row.get(3)?,
        remote_path: row.get(4)?,
        username: row.get(5)?,
        password_ref: row.get(6)?,
        passphrase_ref: row.get(7)?,
        encryption_mode: row.get(8)?,
        enabled: row.get::<_, i64>(9)? != 0,
        interval_minutes: row.get(10)?,
        retention_count: row.get(11)?,
        retention_days: row.get(12)?,
        include_rag_index: row.get::<_, i64>(13)? != 0,
        timeout_ms: row.get(14)?,
        allow_insecure_http: row.get::<_, i64>(15)? != 0,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

pub(crate) fn get_config_by_id(conn: &Connection, id: &str) -> Result<Option<CloudBackupConfig>, String> {
    let sql = format!("SELECT {CONFIG_COLUMNS} FROM cloud_backup_configs WHERE id = ?1");
    conn.query_row(&sql, [id], config_from_row)
        .optional()
        .map_err(|e| format!("读取云端备份配置失败：{e}"))
}

pub(crate) fn get_current_config(conn: &Connection) -> Result<Option<CloudBackupConfig>, String> {
    let sql = format!(
        "SELECT {CONFIG_COLUMNS} FROM cloud_backup_configs ORDER BY created_at ASC, id ASC LIMIT 1"
    );
    conn.query_row(&sql, [], config_from_row)
        .optional()
        .map_err(|e| format!("读取云端备份配置失败：{e}"))
}

pub(crate) fn list_configs(conn: &Connection) -> Result<Vec<CloudBackupConfig>, String> {
    let sql = format!(
        "SELECT {CONFIG_COLUMNS} FROM cloud_backup_configs ORDER BY created_at ASC, id ASC"
    );
    let mut statement = conn
        .prepare(&sql)
        .map_err(|e| format!("读取云端备份配置失败：{e}"))?;
    let rows = statement
        .query_map([], config_from_row)
        .map_err(|e| format!("读取云端备份配置失败：{e}"))?;
    let mut configs = Vec::new();
    for row in rows {
        configs.push(row.map_err(|e| format!("读取云端备份配置失败：{e}"))?);
    }
    Ok(configs)
}

pub(crate) fn credential_present(store: &dyn CredentialStore, key_ref: Option<&str>) -> Result<bool, String> {
    let Some(key_ref) = non_empty_trimmed(key_ref) else {
        return Ok(false);
    };
    store.exists(key_ref).map_err(map_store_error)
}

fn build_config_view(
    conn: &Connection,
    store: &dyn CredentialStore,
    config: CloudBackupConfig,
) -> Result<CloudBackupConfigView, String> {
    let has_password = credential_present(store, config.password_ref.as_deref())?;
    let has_passphrase = credential_present(store, config.passphrase_ref.as_deref())?;
    let device_id = read_optional_setting_string(conn, DEVICE_ID_KEY)?;
    let device_label = Some(
        read_optional_setting_string(conn, DEVICE_LABEL_KEY)?
            .unwrap_or_else(default_device_label),
    );
    Ok(CloudBackupConfigView {
        id: config.id,
        provider: config.provider,
        label: config.label,
        endpoint: config.endpoint,
        remote_path: config.remote_path,
        username: config.username,
        encryption_mode: config.encryption_mode,
        enabled: config.enabled,
        interval_minutes: config.interval_minutes,
        retention_count: config.retention_count,
        retention_days: config.retention_days,
        include_rag_index: config.include_rag_index,
        timeout_ms: config.timeout_ms,
        allow_insecure_http: config.allow_insecure_http,
        has_password,
        has_passphrase,
        device_id,
        device_label,
        created_at: config.created_at,
        updated_at: config.updated_at,
    })
}

pub(crate) fn normalize_provider(raw: &str) -> Result<String, String> {
    let provider = raw.trim().to_ascii_lowercase();
    match provider.as_str() {
        "webdav" | "folder" => Ok(provider),
        "s3" => Err(UNSUPPORTED_PROVIDER.to_string()),
        _ => Err(validation_error(format!(
            "不支持的云备份提供方：{provider}（仅支持 webdav / folder）"
        ))),
    }
}

fn validate_label(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if !(1..=60).contains(&count) {
        return Err(validation_error("配置名称长度需为 1 到 60 个字符"));
    }
    Ok(trimmed.to_string())
}

fn validate_device_label(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if !(1..=60).contains(&count) || trimmed.chars().any(char::is_control) {
        return Err(validation_error("设备名称长度需为 1 到 60 个字符"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn normalize_remote_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(validation_error("远端路径不能为空"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(validation_error("远端路径不能包含控制字符"));
    }
    if trimmed.contains('\\') {
        return Err(validation_error("远端路径不能包含反斜杠"));
    }
    if trimmed.starts_with('/') {
        return Err(validation_error("远端路径不能是绝对路径"));
    }
    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment == ".." || segment == "." {
            return Err(validation_error("远端路径不能包含 .. 或 . 片段"));
        }
        segments.push(segment);
    }
    if segments.is_empty() {
        return Err(validation_error("远端路径不能为空"));
    }
    let first = segments[0];
    let mut first_chars = first.chars();
    if let (Some(drive), Some(':')) = (first_chars.next(), first_chars.next())
        && drive.is_ascii_alphabetic()
    {
        return Err(validation_error("远端路径不能包含绝对路径前缀"));
    }
    Ok(segments.join("/"))
}

fn parse_port(raw_port: &str) -> Result<(), String> {
    if raw_port.is_empty() || !raw_port.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(validation_error("WebDAV 地址端口无效"));
    }
    let port: u32 = raw_port
        .parse()
        .map_err(|_| validation_error("WebDAV 地址端口无效"))?;
    if port == 0 || port > 65535 {
        return Err(validation_error("WebDAV 地址端口无效"));
    }
    Ok(())
}

fn extract_host_and_port(authority: &str) -> Result<(String, Option<String>), String> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some(close) = rest.find(']') else {
            return Err(validation_error("WebDAV 地址无效"));
        };
        let host = &rest[..close];
        let after = &rest[close + 1..];
        if host.is_empty() {
            return Err(validation_error("WebDAV 地址缺少主机名"));
        }
        if after.is_empty() {
            return Ok((host.to_string(), None));
        }
        let Some(port) = after.strip_prefix(':') else {
            return Err(validation_error("WebDAV 地址无效"));
        };
        parse_port(port)?;
        return Ok((host.to_string(), Some(port.to_string())));
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if host.contains(':') {
            return Err(validation_error("WebDAV 地址无效"));
        }
        if host.is_empty() {
            return Err(validation_error("WebDAV 地址缺少主机名"));
        }
        parse_port(port)?;
        return Ok((host.to_string(), Some(port.to_string())));
    }
    if authority.is_empty() {
        return Err(validation_error("WebDAV 地址缺少主机名"));
    }
    Ok((authority.to_string(), None))
}

fn decode_percent(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
            && let Ok(value) = u8::from_str_radix(hex, 16)
        {
            output.push(value);
            index += 3;
            continue;
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn query_contains_credentials(query: &str) -> bool {
    const SENSITIVE_FRAGMENTS: [&str; 11] = [
        "pass",
        "pwd",
        "secret",
        "token",
        "auth",
        "credential",
        "api_key",
        "apikey",
        "accesskey",
        "secretkey",
        "session",
    ];
    query.split('&').any(|pair| {
        let key = pair.split_once('=').map(|(key, _)| key).unwrap_or(pair);
        let decoded = decode_percent(key).to_ascii_lowercase();
        let normalized = decoded.replace('-', "_");
        normalized == "key"
            || SENSITIVE_FRAGMENTS
                .iter()
                .any(|fragment| normalized.contains(fragment))
    })
}

pub(crate) fn validate_webdav_endpoint(raw: &str, allow_insecure_http: bool) -> Result<String, String> {
    let endpoint = raw.trim();
    if endpoint.is_empty() {
        return Err(validation_error("WebDAV 地址不能为空"));
    }
    if endpoint
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(validation_error("WebDAV 地址不能包含空白或控制字符"));
    }
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return Err(validation_error(
            "WebDAV 地址必须是 http(s) 绝对地址",
        ));
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(validation_error(
            "WebDAV 地址必须是 http(s) 绝对地址",
        ));
    }
    let authority_end = rest
        .find(|ch| matches!(ch, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(validation_error("WebDAV 地址缺少主机名"));
    }
    if authority.contains('@') {
        return Err(validation_error(
            "WebDAV 地址不能内嵌用户名或密码，请使用单独的账号与密码字段",
        ));
    }
    let (host, _) = extract_host_and_port(authority)?;

    let tail = &rest[authority_end..];
    let query_part = tail.split('#').next().unwrap_or(tail);
    if let Some((_, query)) = query_part.split_once('?')
        && query_contains_credentials(query)
    {
        return Err(validation_error(
            "WebDAV 地址的查询参数不能携带凭据",
        ));
    }

    if scheme == "http" {
        let is_local = host.eq_ignore_ascii_case("localhost")
            || host == "127.0.0.1"
            || host == "::1";
        if !is_local && !allow_insecure_http {
            return Err(validation_error(
                "非本机的 HTTP WebDAV 地址需要先确认允许不安全连接",
            ));
        }
    }

    Ok(endpoint.to_string())
}

fn validate_folder_endpoint(raw: &str, db_path: &Path) -> Result<String, String> {
    let endpoint = raw.trim();
    if endpoint.is_empty() {
        return Err(validation_error("同步文件夹路径不能为空"));
    }
    if endpoint.chars().any(char::is_control) {
        return Err(validation_error("同步文件夹路径不能包含控制字符"));
    }
    let folder_path = Path::new(endpoint);
    if !folder_path.is_absolute() {
        return Err(validation_error("同步文件夹必须使用绝对路径"));
    }
    let metadata = fs::metadata(folder_path)
        .map_err(|_| validation_error("同步文件夹不存在，请重新选择"))?;
    if !metadata.is_dir() {
        return Err(validation_error("同步文件夹路径必须是已存在的文件夹"));
    }

    let folder_canon = fs::canonicalize(folder_path)
        .map_err(|e| validation_error(format!("无法访问同步文件夹：{e}")))?;
    if let Ok(db_file_canon) = fs::canonicalize(db_path)
        && folder_canon == db_file_canon
    {
        return Err(validation_error("同步文件夹不能指向当前数据库文件"));
    }
    let db_dir = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| validation_error("无法确定数据库所在目录"))?;
    let db_dir_canon = fs::canonicalize(db_dir)
        .map_err(|e| validation_error(format!("无法访问数据库所在目录：{e}")))?;
    if folder_canon == db_dir_canon || folder_canon.starts_with(&db_dir_canon) {
        return Err(validation_error(
            "同步文件夹不能选择数据库所在目录或其子目录",
        ));
    }
    if db_dir_canon.starts_with(&folder_canon) {
        return Err(validation_error(
            "同步文件夹不能选择包含数据库目录的上级文件夹",
        ));
    }
    Ok(folder_path.to_string_lossy().into_owned())
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn validate_endpoint(
    provider: &str,
    raw: &str,
    allow_insecure_http: bool,
    db_path: &Path,
) -> Result<String, String> {
    if provider == "webdav" {
        let endpoint = validate_webdav_endpoint(raw, allow_insecure_http)?;
        let endpoint_path = Path::new(&endpoint);
        if same_path(endpoint_path, db_path) {
            return Err(validation_error(
                "WebDAV 地址不能指向当前数据库文件",
            ));
        }
        Ok(endpoint)
    } else {
        validate_folder_endpoint(raw, db_path)
    }
}

pub(crate) fn normalize_username(
    provider: &str,
    input: Option<&str>,
    existing: Option<&CloudBackupConfig>,
) -> Result<Option<String>, String> {
    if provider == "folder" {
        return Ok(None);
    }
    let raw = match input {
        Some(raw) => Some(raw),
        None => existing.and_then(|config| config.username.as_deref()),
    };
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(validation_error("WebDAV 用户名不能包含控制字符"));
    }
    Ok(Some(trimmed.to_string()))
}

pub(crate) fn resolve_integer(
    field: &str,
    input: Option<i64>,
    existing: Option<i64>,
    default: i64,
    min: i64,
    max: i64,
) -> Result<i64, String> {
    let value = input.or(existing).unwrap_or(default);
    if !(min..=max).contains(&value) {
        return Err(validation_error(format!(
            "{field}必须是 {min} 到 {max} 之间的整数"
        )));
    }
    Ok(value)
}

pub(crate) fn get_cloud_backup_config(
    conn: &Connection,
    store: &dyn CredentialStore,
) -> Result<Option<CloudBackupConfigView>, String> {
    let Some(config) = get_current_config(conn)? else {
        return Ok(None);
    };
    build_config_view(conn, store, config).map(Some)
}

pub(crate) fn save_cloud_backup_config(
    conn: &Connection,
    store: &dyn CredentialStore,
    db_path: &Path,
    input: &SaveCloudBackupConfigInput,
) -> Result<CloudBackupConfigView, String> {
    let provider = normalize_provider(&input.provider)?;

    let existing = match input.id.as_deref() {
        Some(raw_id) => {
            let id = raw_id.trim();
            if id.is_empty() {
                return Err(validation_error("配置 ID 不能为空"));
            }
            let config = get_config_by_id(conn, id)?
                .ok_or_else(|| validation_error("云端备份配置不存在，请刷新后重试"))?;
            Some(config)
        }
        None => {
            if get_current_config(conn)?.is_some() {
                return Err(validation_error("已存在云端备份配置，请编辑现有配置"));
            }
            None
        }
    };

    if let Some(config) = &existing
        && config.encryption_mode != ENCRYPTION_MODE
    {
        return Err(validation_error("云端备份加密方式固定为 age_passphrase"));
    }

    let label = match input.label.as_deref() {
        Some(raw) => validate_label(raw)?,
        None => existing
            .as_ref()
            .map(|config| config.label.clone())
            .unwrap_or_else(|| DEFAULT_CONFIG_LABEL.to_string()),
    };
    let allow_insecure_http = input
        .allow_insecure_http
        .unwrap_or_else(|| existing.as_ref().is_some_and(|config| config.allow_insecure_http));
    let endpoint = validate_endpoint(&provider, &input.endpoint, allow_insecure_http, db_path)?;
    let remote_path = match input.remote_path.as_deref() {
        Some(raw) => normalize_remote_path(raw)?,
        None => existing
            .as_ref()
            .map(|config| config.remote_path.clone())
            .unwrap_or_else(|| DEFAULT_REMOTE_PATH.to_string()),
    };
    let username = normalize_username(&provider, input.username.as_deref(), existing.as_ref())?;
    let interval_minutes = resolve_integer(
        "自动备份间隔（分钟）",
        input.interval_minutes,
        existing.as_ref().map(|config| config.interval_minutes),
        60,
        5,
        10080,
    )?;
    let retention_count = resolve_integer(
        "保留份数",
        input.retention_count,
        existing.as_ref().map(|config| config.retention_count),
        10,
        1,
        100,
    )?;
    let retention_days = resolve_integer(
        "保护天数",
        input.retention_days,
        existing.as_ref().map(|config| config.retention_days),
        7,
        0,
        3650,
    )?;
    let timeout_ms = resolve_integer(
        "请求超时（毫秒）",
        input.timeout_ms,
        existing.as_ref().map(|config| config.timeout_ms),
        60_000,
        1_000,
        600_000,
    )?;
    let include_rag_index = input
        .include_rag_index
        .unwrap_or_else(|| existing.as_ref().is_some_and(|config| config.include_rag_index));
    let enabled = input
        .enabled
        .unwrap_or_else(|| existing.as_ref().is_some_and(|config| config.enabled));
    let device_label = match input.device_label.as_deref() {
        Some(raw) => Some(validate_device_label(raw)?),
        None => None,
    };

    let password_ref = existing.as_ref().and_then(|config| config.password_ref.clone());
    let passphrase_ref = existing
        .as_ref()
        .and_then(|config| config.passphrase_ref.clone());

    if enabled {
        if provider == "webdav" && !credential_present(store, password_ref.as_deref())? {
            return Err(CREDENTIAL_NOT_FOUND.to_string());
        }
        if !credential_present(store, passphrase_ref.as_deref())? {
            return Err(PASSPHRASE_REQUIRED.to_string());
        }
    }

    let now = now_string();
    let id = existing
        .as_ref()
        .map(|config| config.id.clone())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let created_at = existing
        .as_ref()
        .map(|config| config.created_at.clone())
        .unwrap_or_else(|| now.clone());

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("保存云端备份配置失败：{e}"))?;
    if let Some(label) = device_label.as_deref() {
        write_setting_string(&tx, DEVICE_LABEL_KEY, label, &now)?;
    }
    if enabled {
        ensure_device_identity(&tx, &now)?;
    }

    if existing.is_none() {
        tx.execute(
            "INSERT INTO cloud_backup_configs
                (id, provider, label, endpoint, remote_path, username, password_ref, passphrase_ref,
                 encryption_mode, enabled, interval_minutes, retention_count, retention_days,
                 include_rag_index, timeout_ms, allow_insecure_http, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                id,
                provider,
                label,
                endpoint,
                remote_path,
                username,
                password_ref,
                passphrase_ref,
                ENCRYPTION_MODE,
                enabled as i64,
                interval_minutes,
                retention_count,
                retention_days,
                include_rag_index as i64,
                timeout_ms,
                allow_insecure_http as i64,
                created_at,
                now
            ],
        )
        .map_err(|e| format!("保存云端备份配置失败：{e}"))?;
    } else {
        let updated = tx
            .execute(
                "UPDATE cloud_backup_configs SET
                    provider = ?1, label = ?2, endpoint = ?3, remote_path = ?4, username = ?5,
                    encryption_mode = ?6, enabled = ?7, interval_minutes = ?8,
                    retention_count = ?9, retention_days = ?10, include_rag_index = ?11,
                    timeout_ms = ?12, allow_insecure_http = ?13, updated_at = ?14
                 WHERE id = ?15",
                params![
                    provider,
                    label,
                    endpoint,
                    remote_path,
                    username,
                    ENCRYPTION_MODE,
                    enabled as i64,
                    interval_minutes,
                    retention_count,
                    retention_days,
                    include_rag_index as i64,
                    timeout_ms,
                    allow_insecure_http as i64,
                    now,
                    id
                ],
            )
            .map_err(|e| format!("保存云端备份配置失败：{e}"))?;
        if updated == 0 {
            return Err(validation_error("云端备份配置不存在，请刷新后重试"));
        }
    }
    tx.commit()
        .map_err(|e| format!("提交云端备份配置失败：{e}"))?;

    let saved = get_config_by_id(conn, &id)?
        .ok_or_else(|| format!("读取刚保存的云端备份配置失败：{id}"))?;
    build_config_view(conn, store, saved)
}

pub(crate) fn delete_cloud_backup_config(
    conn: &Connection,
    store: &dyn CredentialStore,
    config_id: &str,
) -> Result<(), String> {
    let id = config_id.trim();
    if id.is_empty() {
        return Err(validation_error("配置 ID 不能为空"));
    }
    let config = get_config_by_id(conn, id)?
        .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED.to_string())?;
    let password_key = config
        .password_ref
        .as_deref()
        .and_then(|value| non_empty_trimmed(Some(value)))
        .map(str::to_string)
        .unwrap_or_else(|| password_credential_key(id));
    let passphrase_key = config
        .passphrase_ref
        .as_deref()
        .and_then(|value| non_empty_trimmed(Some(value)))
        .map(str::to_string)
        .unwrap_or_else(|| passphrase_credential_key(id));

    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("删除云端备份配置失败：{e}"))?;
    tx.execute("DELETE FROM cloud_backup_configs WHERE id = ?1", [id])
        .map_err(|e| format!("删除云端备份配置失败：{e}"))?;
    store
        .delete_secret(&password_key)
        .map_err(map_store_error)?;
    store
        .delete_secret(&passphrase_key)
        .map_err(map_store_error)?;
    tx.commit()
        .map_err(|e| format!("提交删除云端备份配置失败：{e}"))?;
    Ok(())
}

fn normalize_secret_kind(raw: &str) -> Result<&'static str, String> {
    match raw.trim() {
        "password" => Ok("password"),
        "passphrase" => Ok("passphrase"),
        _ => Err(validation_error(
            "凭据类型只能为 password 或 passphrase",
        )),
    }
}

pub(crate) fn set_cloud_backup_secret(
    conn: &Connection,
    store: &dyn CredentialStore,
    config_id: &str,
    kind: &str,
    value: &str,
) -> Result<(), String> {
    let id = config_id.trim();
    if id.is_empty() {
        return Err(validation_error("配置 ID 不能为空"));
    }
    let kind = normalize_secret_kind(kind)?;
    if get_config_by_id(conn, id)?.is_none() {
        return Err(CLOUD_BACKUP_NOT_CONFIGURED.to_string());
    }

    let (key_ref, column) = match kind {
        "password" => {
            if value.trim().is_empty() {
                return Err(validation_error("WebDAV 密码不能为空"));
            }
            (password_credential_key(id), "password_ref")
        }
        "passphrase" => {
            if value.trim().is_empty() {
                return Err(validation_error("加密口令不能为空"));
            }
            if value.chars().count() < PASSPHRASE_MIN_CHARS {
                return Err(validation_error(format!(
                    "加密口令至少需要 {PASSPHRASE_MIN_CHARS} 位"
                )));
            }
            (passphrase_credential_key(id), "passphrase_ref")
        }
        _ => unreachable!("secret kind already normalized"),
    };

    store
        .set_secret(&key_ref, value)
        .map_err(map_store_error)?;
    let now = now_string();
    let sql = format!(
        "UPDATE cloud_backup_configs SET {column} = ?1, updated_at = ?2 WHERE id = ?3"
    );
    match conn.execute(&sql, params![key_ref, now, id]) {
        Ok(1) => Ok(()),
        Ok(_) => {
            let _ = store.delete_secret(&key_ref);
            Err(CLOUD_BACKUP_NOT_CONFIGURED.to_string())
        }
        Err(error) => {
            let _ = store.delete_secret(&key_ref);
            Err(format!("保存云端备份凭据失败：{error}"))
        }
    }
}

pub(crate) fn clear_cloud_backup_secret(
    conn: &Connection,
    store: &dyn CredentialStore,
    config_id: &str,
    kind: &str,
) -> Result<(), String> {
    let id = config_id.trim();
    if id.is_empty() {
        return Err(validation_error("配置 ID 不能为空"));
    }
    let kind = normalize_secret_kind(kind)?;
    let config = get_config_by_id(conn, id)?
        .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED.to_string())?;

    let (key_ref, update_sql) = match kind {
        "password" => {
            let key = config
                .password_ref
                .as_deref()
                .and_then(|value| non_empty_trimmed(Some(value)))
                .map(str::to_string)
                .unwrap_or_else(|| password_credential_key(id));
            (
                key,
                "UPDATE cloud_backup_configs SET password_ref = NULL, enabled = 0, updated_at = ?1 WHERE id = ?2",
            )
        }
        "passphrase" => {
            let key = config
                .passphrase_ref
                .as_deref()
                .and_then(|value| non_empty_trimmed(Some(value)))
                .map(str::to_string)
                .unwrap_or_else(|| passphrase_credential_key(id));
            (
                key,
                "UPDATE cloud_backup_configs SET passphrase_ref = NULL, enabled = 0, updated_at = ?1 WHERE id = ?2",
            )
        }
        _ => unreachable!("secret kind already normalized"),
    };

    let now = now_string();
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("清除云端备份凭据失败：{e}"))?;
    tx.execute(update_sql, params![now, id])
        .map_err(|e| format!("清除云端备份凭据失败：{e}"))?;
    store.delete_secret(&key_ref).map_err(map_store_error)?;
    tx.commit()
        .map_err(|e| format!("提交清除云端备份凭据失败：{e}"))?;
    Ok(())
}

pub(crate) fn get_status_row(
    conn: &Connection,
    config_id: &str,
) -> Result<Option<CloudBackupStatus>, String> {
    conn.query_row(
        "SELECT config_id, last_attempt_at, last_success_at, last_fingerprint, last_error,
                next_run_at, retry_count, updated_at
         FROM cloud_backup_status WHERE config_id = ?1",
        [config_id],
        |row| {
            Ok(CloudBackupStatus {
                config_id: row.get(0)?,
                last_attempt_at: row.get(1)?,
                last_success_at: row.get(2)?,
                last_fingerprint: row.get(3)?,
                last_error: row.get(4)?,
                next_run_at: row.get(5)?,
                retry_count: row.get(6)?,
                updated_at: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(|e| format!("读取云端备份状态失败：{e}"))
}

fn list_recent_runs(conn: &Connection, config_id: &str) -> Result<Vec<CloudBackupRun>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, config_id, trigger, status, snapshot_id, remote_key, size_bytes,
                    duration_ms, error, started_at, finished_at
             FROM cloud_backup_runs
             WHERE config_id = ?1
             ORDER BY started_at DESC, id DESC
             LIMIT ?2",
        )
        .map_err(|e| format!("读取云端备份运行历史失败：{e}"))?;
    let rows = stmt
        .query_map(params![config_id, RECENT_RUNS_LIMIT], |row| {
            Ok(CloudBackupRun {
                id: row.get(0)?,
                config_id: row.get(1)?,
                trigger: row.get(2)?,
                status: row.get(3)?,
                snapshot_id: row.get(4)?,
                remote_key: row.get(5)?,
                size_bytes: row.get(6)?,
                duration_ms: row.get(7)?,
                error: row.get(8)?,
                started_at: row.get(9)?,
                finished_at: row.get(10)?,
            })
        })
        .map_err(|e| format!("读取云端备份运行历史失败：{e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("读取云端备份运行历史失败：{e}"))
}

pub(crate) fn get_cloud_backup_status(
    conn: &Connection,
    store: &dyn CredentialStore,
    config_id: Option<&str>,
) -> Result<CloudBackupStatusSnapshot, String> {
    let config = match config_id {
        Some(raw_id) => {
            let id = raw_id.trim();
            if id.is_empty() {
                return Err(validation_error("配置 ID 不能为空"));
            }
            Some(
                get_config_by_id(conn, id)?
                    .ok_or_else(|| CLOUD_BACKUP_NOT_CONFIGURED.to_string())?,
            )
        }
        None => get_current_config(conn)?,
    };

    let Some(config) = config else {
        return Ok(CloudBackupStatusSnapshot {
            configured: false,
            config: None,
            status: None,
            credential_state: "ok".to_string(),
            next_run_at: None,
            last_error: None,
            active_task: None,
            recent_runs: Vec::new(),
        });
    };

    let view = build_config_view(conn, store, config)?;
    let credential_state = if view.provider == "webdav" && !view.has_password {
        "password_missing"
    } else if !view.has_passphrase {
        "passphrase_missing"
    } else {
        "ok"
    };
    let status = get_status_row(conn, &view.id)?;
    let next_run_at = status.as_ref().and_then(|row| row.next_run_at.clone());
    let last_error = status.as_ref().and_then(|row| row.last_error.clone());
    let recent_runs = list_recent_runs(conn, &view.id)?;

    Ok(CloudBackupStatusSnapshot {
        configured: true,
        config: Some(view),
        status,
        credential_state: credential_state.to_string(),
        next_run_at,
        last_error,
        active_task: None,
        recent_runs,
    })
}

/// 判断配置凭据状态：`ok` / `password_missing` / `passphrase_missing`
pub(crate) fn credential_state_for_config(
    config: &CloudBackupConfig,
    store: &dyn CredentialStore,
) -> Result<&'static str, String> {
    let has_password = credential_present(store, config.password_ref.as_deref())?;
    let has_passphrase = credential_present(store, config.passphrase_ref.as_deref())?;
    Ok(if config.provider == "webdav" && !has_password {
        "password_missing"
    } else if !has_passphrase {
        "passphrase_missing"
    } else {
        "ok"
    })
}

pub(crate) fn read_device_id(conn: &Connection) -> Result<Option<String>, String> {
    read_optional_setting_string(conn, DEVICE_ID_KEY)
}

pub(crate) fn read_device_label(conn: &Connection) -> Result<Option<String>, String> {
    read_optional_setting_string(conn, DEVICE_LABEL_KEY)
}

pub(crate) fn set_config_enabled(
    conn: &Connection,
    config_id: &str,
    enabled: bool,
) -> Result<(), String> {
    let now = now_string();
    let updated = conn
        .execute(
            "UPDATE cloud_backup_configs SET enabled = ?1, updated_at = ?2 WHERE id = ?3",
            params![enabled as i64, now, config_id],
        )
        .map_err(|e| format!("更新云端备份启用状态失败：{e}"))?;
    if updated == 0 {
        return Err(CLOUD_BACKUP_NOT_CONFIGURED.to_string());
    }
    Ok(())
}

/// 云端恢复成功后：暂停所有配置、清除本地云端状态与设备身份并重新生成设备 ID
///
/// 返回重新生成的 `(device_id, device_label)`；设备标签重置为主机名。
pub(crate) fn reset_after_cloud_restore(
    conn: &Connection,
    now: &str,
) -> Result<(String, String), String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("更新恢复后的云端备份状态失败：{e}"))?;
    tx.execute(
        "UPDATE cloud_backup_configs SET enabled = 0, updated_at = ?1",
        [now],
    )
    .map_err(|e| format!("暂停恢复后的云端备份配置失败：{e}"))?;
    tx.execute("DELETE FROM cloud_backup_runs", [])
        .map_err(|e| format!("清理恢复后的本地运行历史失败：{e}"))?;
    tx.execute("DELETE FROM cloud_backup_snapshots", [])
        .map_err(|e| format!("清理恢复后的本地快照缓存失败：{e}"))?;
    tx.execute("DELETE FROM cloud_backup_status", [])
        .map_err(|e| format!("清理恢复后的调度状态失败：{e}"))?;
    tx.execute(
        "DELETE FROM app_settings WHERE key IN (?1, ?2)",
        params![DEVICE_ID_KEY, DEVICE_LABEL_KEY],
    )
    .map_err(|e| format!("清除恢复后的设备身份失败：{e}"))?;
    let device_id = Uuid::new_v4().to_string();
    let device_label = default_device_label();
    write_setting_string(&tx, DEVICE_ID_KEY, &device_id, now)?;
    write_setting_string(&tx, DEVICE_LABEL_KEY, &device_label, now)?;
    tx.commit()
        .map_err(|e| format!("提交恢复后的云端备份状态失败：{e}"))?;
    Ok((device_id, device_label))
}

/// 连接测试解析后的非敏感参数与临时凭据（仅在本次调用内存中使用）
pub(crate) struct ConnectionTestParams {
    pub provider: String,
    pub endpoint: String,
    pub remote_path: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub timeout_ms: i64,
    pub allow_insecure_http: bool,
    pub device_id: String,
}

/// 校验草稿配置并解析连接测试所需参数；不保存配置或凭据
pub(crate) fn resolve_connection_test_params(
    conn: &Connection,
    store: &dyn CredentialStore,
    db_path: &Path,
    input: &SaveCloudBackupConfigInput,
    temp_password: Option<&str>,
) -> Result<ConnectionTestParams, String> {
    let provider = normalize_provider(&input.provider)?;
    let existing = match input.id.as_deref() {
        Some(raw_id) => {
            let id = raw_id.trim();
            if id.is_empty() {
                return Err(validation_error("配置 ID 不能为空"));
            }
            get_config_by_id(conn, id)?
        }
        None => None,
    };
    let current = get_current_config(conn)?;
    let fallback = existing.as_ref().or(current.as_ref());
    let allow_insecure_http = input
        .allow_insecure_http
        .unwrap_or_else(|| fallback.is_some_and(|config| config.allow_insecure_http));
    let endpoint = validate_endpoint(&provider, &input.endpoint, allow_insecure_http, db_path)?;
    let remote_path = match input.remote_path.as_deref() {
        Some(raw) => normalize_remote_path(raw)?,
        None => fallback
            .map(|config| config.remote_path.clone())
            .unwrap_or_else(|| DEFAULT_REMOTE_PATH.to_string()),
    };
    let username = normalize_username(&provider, input.username.as_deref(), fallback)?;
    let timeout_ms = resolve_integer(
        "请求超时（毫秒）",
        input.timeout_ms,
        fallback.map(|config| config.timeout_ms),
        60_000,
        1_000,
        600_000,
    )?;
    let password = if provider == "webdav" {
        if let Some(raw) = temp_password.map(str::trim).filter(|value| !value.is_empty()) {
            Some(raw.to_string())
        } else {
            let candidate = existing
                .as_ref()
                .and_then(|config| config.password_ref.clone())
                .or_else(|| current.as_ref().and_then(|config| config.password_ref.clone()));
            let secret = match candidate {
                Some(key_ref) => store.get_secret(&key_ref).map_err(map_store_error)?,
                None => None,
            };
            match secret {
                Some(secret) if !secret.is_empty() => Some(secret),
                _ => return Err(CREDENTIAL_NOT_FOUND.to_string()),
            }
        }
    } else {
        None
    };
    let device_id = match read_optional_setting_string(conn, DEVICE_ID_KEY)? {
        Some(id) => id,
        None => Uuid::new_v4().to_string(),
    };
    Ok(ConnectionTestParams {
        provider,
        endpoint,
        remote_path,
        username,
        password,
        timeout_ms,
        allow_insecure_http,
        device_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{open_connection, run_migrations};
    use crate::rag::credentials::{MemoryCredentialStore, MemoryFault};
    use rusqlite::params;
    use std::path::PathBuf;

    struct Fixture {
        root: PathBuf,
        conn: Connection,
        db_path: PathBuf,
        db_dir: PathBuf,
        sync_dir: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("kgn-cloud-config-{}", Uuid::new_v4()));
            let db_dir = root.join("appdata");
            let sync_dir = root.join("sync");
            fs::create_dir_all(&db_dir).expect("创建数据目录失败");
            fs::create_dir_all(&sync_dir).expect("创建同步目录失败");
            let db_path = db_dir.join("knowledge_graph.db");
            let conn = open_connection(&db_path).expect("打开测试数据库失败");
            run_migrations(&conn).expect("执行迁移失败");
            Self {
                root,
                conn,
                db_path,
                db_dir,
                sync_dir,
            }
        }

        fn folder_endpoint(&self) -> String {
            self.sync_dir.to_string_lossy().into_owned()
        }

        fn folder_input(&self) -> SaveCloudBackupConfigInput {
            base_input("folder", &self.folder_endpoint())
        }

        fn webdav_input(&self) -> SaveCloudBackupConfigInput {
            base_input("webdav", "https://dav.example.com/dav")
        }

        fn config_count(&self) -> i64 {
            self.conn
                .query_row("SELECT COUNT(*) FROM cloud_backup_configs", [], |row| {
                    row.get(0)
                })
                .expect("统计配置失败")
        }

        fn table_count(&self, table: &str) -> i64 {
            self.conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("统计表失败")
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn base_input(provider: &str, endpoint: &str) -> SaveCloudBackupConfigInput {
        SaveCloudBackupConfigInput {
            id: None,
            provider: provider.to_string(),
            label: None,
            endpoint: endpoint.to_string(),
            remote_path: None,
            username: None,
            device_label: None,
            interval_minutes: None,
            retention_count: None,
            retention_days: None,
            include_rag_index: None,
            timeout_ms: None,
            enabled: None,
            allow_insecure_http: None,
        }
    }

    fn update_input(
        view: &CloudBackupConfigView,
        provider: &str,
        endpoint: &str,
    ) -> SaveCloudBackupConfigInput {
        SaveCloudBackupConfigInput {
            id: Some(view.id.clone()),
            ..base_input(provider, endpoint)
        }
    }

    fn save(
        fixture: &Fixture,
        store: &dyn CredentialStore,
        input: &SaveCloudBackupConfigInput,
    ) -> Result<CloudBackupConfigView, String> {
        save_cloud_backup_config(&fixture.conn, store, &fixture.db_path, input)
    }

    fn assert_value_absent_from_db(fixture: &Fixture, needle: &str) {
        let bytes = fs::read(&fixture.db_path).expect("读取数据库文件失败");
        assert!(
            !bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes()),
            "数据库文件不得包含明文测试密钥"
        );
    }

    #[test]
    fn config_defaults_single_config_and_update_preserve_omitted_fields() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();

        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");
        assert!(Uuid::parse_str(&created.id).is_ok());
        assert_eq!(created.provider, "folder");
        assert_eq!(created.label, DEFAULT_CONFIG_LABEL);
        assert_eq!(created.remote_path, DEFAULT_REMOTE_PATH);
        assert_eq!(created.encryption_mode, "age_passphrase");
        assert!(!created.enabled);
        assert_eq!(created.interval_minutes, 60);
        assert_eq!(created.retention_count, 10);
        assert_eq!(created.retention_days, 7);
        assert!(!created.include_rag_index);
        assert_eq!(created.timeout_ms, 60_000);
        assert!(!created.allow_insecure_http);
        assert!(!created.has_password);
        assert!(!created.has_passphrase);
        assert!(created.device_id.is_none());
        assert_eq!(
            created.device_label.as_deref(),
            Some(default_device_label().as_str())
        );

        let loaded = get_cloud_backup_config(&fixture.conn, &store)
            .expect("读取配置失败")
            .expect("应读到配置");
        assert_eq!(loaded, created);

        let second = save(&fixture, &store, &fixture.folder_input());
        let error = second.expect_err("单配置限制应拒绝第二个新建");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        assert!(error.contains("已存在云端备份配置"), "{error}");
        assert_eq!(fixture.config_count(), 1);

        let mut update = update_input(&created, "folder", &fixture.folder_endpoint());
        update.label = Some("  夜间备份  ".to_string());
        update.interval_minutes = Some(5);
        update.retention_count = Some(1);
        update.retention_days = Some(0);
        update.timeout_ms = Some(1_000);
        update.include_rag_index = Some(true);
        update.device_label = Some("办公室电脑".to_string());
        update.remote_path = Some("  my//notes/  ".to_string());
        let updated = save(&fixture, &store, &update).expect("更新配置失败");
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.label, "夜间备份");
        assert_eq!(updated.interval_minutes, 5);
        assert_eq!(updated.retention_count, 1);
        assert_eq!(updated.retention_days, 0);
        assert_eq!(updated.timeout_ms, 1_000);
        assert!(updated.include_rag_index);
        assert_eq!(updated.remote_path, "my/notes");
        assert_eq!(updated.device_label.as_deref(), Some("办公室电脑"));
        assert_eq!(updated.created_at, created.created_at);

        let mut missing = update_input(&created, "folder", &fixture.folder_endpoint());
        missing.id = Some("missing-config".to_string());
        let error = save(&fixture, &store, &missing).expect_err("更新不存在的配置应失败");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
    }

    #[test]
    fn provider_and_field_boundaries_are_validated() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();

        let mut s3 = base_input("s3", "https://s3.example.com");
        s3.enabled = Some(false);
        let error = save(&fixture, &store, &s3).expect_err("S3 应返回不支持");
        assert!(error.starts_with("UNSUPPORTED_PROVIDER:"), "{error}");
        assert!(error.contains("当前版本不支持该云服务"), "{error}");

        let mut unknown = fixture.folder_input();
        unknown.provider = "dropbox".to_string();
        let error = save(&fixture, &store, &unknown).expect_err("未知提供方应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        assert_eq!(fixture.config_count(), 0);

        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");

        for (label, expected_ok) in [("", false), ("   ", false), (&"a".repeat(61), false), (&"a".repeat(60), true)] {
            let mut input = update_input(&created, "folder", &fixture.folder_endpoint());
            input.label = Some(label.to_string());
            let result = save(&fixture, &store, &input);
            assert_eq!(result.is_ok(), expected_ok, "label 边界：{label:?}");
            if !expected_ok {
                assert!(
                    result
                        .expect_err("空/过长名称应拒绝")
                        .starts_with("VALIDATION_FAILED:")
                );
            }
        }

        for (field, values) in [
            ("interval_minutes", vec![(4, false), (5, true), (10080, true), (10081, false)]),
            ("retention_count", vec![(0, false), (1, true), (100, true), (101, false)]),
            ("retention_days", vec![(-1, false), (0, true), (3650, true), (3651, false)]),
            ("timeout_ms", vec![(999, false), (1000, true), (600000, true), (600001, false)]),
        ] {
            for (value, expected_ok) in values {
                let mut input = update_input(&created, "folder", &fixture.folder_endpoint());
                match field {
                    "interval_minutes" => input.interval_minutes = Some(value),
                    "retention_count" => input.retention_count = Some(value),
                    "retention_days" => input.retention_days = Some(value),
                    "timeout_ms" => input.timeout_ms = Some(value),
                    _ => unreachable!(),
                }
                let result = save(&fixture, &store, &input);
                assert_eq!(result.is_ok(), expected_ok, "{field}={value}");
            }
        }
    }

    #[test]
    fn webdav_endpoint_validates_scheme_credentials_and_http_policy() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();

        let invalid = [
            "ftp://example.com/dav",
            "example.com/dav",
            "https://user:pass-secret@example.com/dav",
            "https://example.com/dav?user=alice&password=secret-query-123",
            "https://example.com/dav?%70assword=secret-query-123",
            "http://192.168.1.20/dav",
            "https://example.com:0/dav",
            "https://example.com:99999/dav",
            "https://",
        ];
        for endpoint in invalid {
            let input = base_input("webdav", endpoint);
            let error = save(&fixture, &store, &input).expect_err("非法 WebDAV 地址应拒绝");
            assert!(
                error.starts_with("VALIDATION_FAILED:"),
                "endpoint={endpoint} error={error}"
            );
            assert!(!error.contains("pass-secret"), "{error}");
            assert!(!error.contains("secret-query-123"), "{error}");
            assert_eq!(fixture.config_count(), 0);
        }

        let https = save(
            &fixture,
            &store,
            &base_input("webdav", "https://dav.example.com/dav"),
        )
        .expect("HTTPS 地址应通过");
        assert_eq!(https.endpoint, "https://dav.example.com/dav");
        assert_eq!(https.provider, "webdav");

        for endpoint in [
            "http://localhost:8080/dav",
            "http://127.0.0.1/dav",
            "http://[::1]:8080/dav",
        ] {
            let mut input = update_input(&https, "webdav", endpoint);
            input.allow_insecure_http = Some(false);
            let view = save(&fixture, &store, &input).expect("本机 HTTP 地址应允许");
            assert_eq!(view.endpoint, endpoint);
            assert!(!view.allow_insecure_http);
        }

        let mut insecure = update_input(&https, "webdav", "http://192.168.1.20/dav");
        insecure.allow_insecure_http = Some(true);
        let view = save(&fixture, &store, &insecure).expect("显式确认后局域网 HTTP 应允许");
        assert!(view.allow_insecure_http);
        assert_eq!(view.endpoint, "http://192.168.1.20/dav");

        let mut username = update_input(&https, "webdav", "https://dav.example.com/dav");
        username.username = Some("  alice  ".to_string());
        let view = save(&fixture, &store, &username).expect("用户名应保存");
        assert_eq!(view.username.as_deref(), Some("alice"));

        let mut folder = update_input(&view, "folder", &fixture.folder_endpoint());
        folder.username = Some("alice".to_string());
        let view = save(&fixture, &store, &folder).expect("切到文件夹应忽略用户名");
        assert_eq!(view.username, None);
    }

    #[test]
    fn folder_endpoint_rejects_relative_missing_file_and_database_overlap() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();

        let file_path = fixture.root.join("plain.txt");
        fs::write(&file_path, b"not a dir").expect("写入文件失败");
        let db_child = fixture.db_dir.join("nested");
        fs::create_dir_all(&db_child).expect("创建数据库子目录失败");

        let invalid: Vec<String> = vec![
            "relative/folder".to_string(),
            fixture.root.join("missing-folder").to_string_lossy().into_owned(),
            file_path.to_string_lossy().into_owned(),
            fixture.db_path.to_string_lossy().into_owned(),
            fixture.db_dir.to_string_lossy().into_owned(),
            db_child.to_string_lossy().into_owned(),
            fixture.root.to_string_lossy().into_owned(),
        ];
        for endpoint in invalid {
            let input = base_input("folder", &endpoint);
            let error = save(&fixture, &store, &input).expect_err("非法 Folder 路径应拒绝");
            assert!(
                error.starts_with("VALIDATION_FAILED:"),
                "endpoint={endpoint} error={error}"
            );
            assert_eq!(fixture.config_count(), 0);
        }

        let sibling = fixture.root.join("sync-child");
        fs::create_dir_all(&sibling).expect("创建兄弟目录失败");
        let created = save(
            &fixture,
            &store,
            &base_input("folder", &sibling.to_string_lossy()),
        )
        .expect("与数据库目录同级的文件夹应允许");
        assert_eq!(created.provider, "folder");

        let mut nested_sync = update_input(
            &created,
            "folder",
            &sibling.join("deeper").to_string_lossy(),
        );
        fs::create_dir_all(sibling.join("deeper")).expect("创建同步子目录失败");
        nested_sync.endpoint = sibling.join("deeper").to_string_lossy().into_owned();
        save(&fixture, &store, &nested_sync).expect("同步目录内子目录应允许");
    }

    #[test]
    fn remote_path_normalizes_and_rejects_traversal_or_absolute_paths() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");

        let mut normalized = update_input(&created, "folder", &fixture.folder_endpoint());
        normalized.remote_path = Some("  学习//笔记/  ".to_string());
        let view = save(&fixture, &store, &normalized).expect("中文路径应规范化");
        assert_eq!(view.remote_path, "学习/笔记");

        for invalid in [
            "",
            "   ",
            "..",
            "a/../b",
            "a/./b",
            "a\\b",
            "/absolute/path",
            "C:/absolute/path",
            "a\nb",
        ] {
            let mut input = update_input(&created, "folder", &fixture.folder_endpoint());
            input.remote_path = Some(invalid.to_string());
            let error = save(&fixture, &store, &input).expect_err("非法远端路径应拒绝");
            assert!(
                error.starts_with("VALIDATION_FAILED:"),
                "remote_path={invalid:?} error={error}"
            );
        }
        let unchanged = get_cloud_backup_config(&fixture.conn, &store)
            .expect("读取配置失败")
            .expect("配置存在");
        assert_eq!(unchanged.remote_path, "学习/笔记");
    }

    #[test]
    fn secrets_roundtrip_clear_and_never_leak_plaintext() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let mut input = fixture.webdav_input();
        input.enabled = Some(false);
        let created = save(&fixture, &store, &input).expect("创建 WebDAV 配置失败");

        let password = "dav-app-password-9481";
        let passphrase = "correct-horse-passphrase-77";

        let short = set_cloud_backup_secret(&fixture.conn, &store, &created.id, "passphrase", "short-12345");
        let error = short.expect_err("口令不足 12 位应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        assert!(!error.contains("short-12345"), "{error}");

        let empty_password =
            set_cloud_backup_secret(&fixture.conn, &store, &created.id, "password", "   ");
        let error = empty_password.expect_err("空密码应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");

        let bad_kind =
            set_cloud_backup_secret(&fixture.conn, &store, &created.id, "api_key", "value");
        assert!(
            bad_kind
                .expect_err("未知凭据类型应拒绝")
                .starts_with("VALIDATION_FAILED:")
        );

        let missing =
            set_cloud_backup_secret(&fixture.conn, &store, "missing", "password", password);
        assert!(
            missing
                .expect_err("配置不存在应报错")
                .starts_with("CLOUD_BACKUP_NOT_CONFIGURED:")
        );

        set_cloud_backup_secret(&fixture.conn, &store, &created.id, "password", password)
            .expect("写入密码失败");
        set_cloud_backup_secret(&fixture.conn, &store, &created.id, "passphrase", passphrase)
            .expect("写入口令失败");

        assert_eq!(
            store.secret_for(&password_credential_key(&created.id)),
            Some(password.to_string())
        );
        assert_eq!(
            store.secret_for(&passphrase_credential_key(&created.id)),
            Some(passphrase.to_string())
        );

        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置行失败")
            .expect("配置行存在");
        assert_eq!(
            row.password_ref.as_deref(),
            Some(password_credential_key(&created.id).as_str())
        );
        assert_eq!(
            row.passphrase_ref.as_deref(),
            Some(passphrase_credential_key(&created.id).as_str())
        );

        let view = get_cloud_backup_config(&fixture.conn, &store)
            .expect("读取配置失败")
            .expect("配置存在");
        assert!(view.has_password);
        assert!(view.has_passphrase);
        let json = serde_json::to_string(&view).expect("序列化配置视图失败");
        assert!(!json.contains("password_ref"), "{json}");
        assert!(!json.contains("passphrase_ref"), "{json}");
        assert!(!json.contains(password), "{json}");
        assert!(!json.contains(passphrase), "{json}");
        assert_value_absent_from_db(&fixture, password);
        assert_value_absent_from_db(&fixture, passphrase);

        // 清除口令同步关闭自动备份并删除对应系统凭据
        let mut enable = update_input(&view, "webdav", "https://dav.example.com/dav");
        enable.enabled = Some(true);
        save(&fixture, &store, &enable).expect("启用配置失败");
        clear_cloud_backup_secret(&fixture.conn, &store, &created.id, "passphrase")
            .expect("清除口令失败");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置行失败")
            .expect("配置行存在");
        assert!(!row.enabled);
        assert!(row.passphrase_ref.is_none());
        assert!(row.password_ref.is_some());
        assert_eq!(store.secret_for(&passphrase_credential_key(&created.id)), None);
        assert_eq!(
            store.secret_for(&password_credential_key(&created.id)),
            Some(password.to_string())
        );

        clear_cloud_backup_secret(&fixture.conn, &store, &created.id, "password")
            .expect("清除密码失败");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置行失败")
            .expect("配置行存在");
        assert!(!row.enabled);
        assert!(row.password_ref.is_none());
        assert_eq!(store.secret_for(&password_credential_key(&created.id)), None);
        assert_value_absent_from_db(&fixture, passphrase);
    }

    #[test]
    fn secret_faults_map_to_credential_errors_and_keep_database_consistent() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");
        let passphrase = "fault-injection-passphrase-55";

        store.inject_fault(MemoryFault::Set);
        let error = set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &created.id,
            "passphrase",
            passphrase,
        )
        .expect_err("写入故障应上抛");
        assert!(error.starts_with("CREDENTIAL_STORE_FAILED:"), "{error}");
        assert!(!error.contains(passphrase), "{error}");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置失败")
            .expect("配置存在");
        assert!(row.passphrase_ref.is_none());

        set_cloud_backup_secret(&fixture.conn, &store, &created.id, "passphrase", passphrase)
            .expect("正常写入口令失败");
        store.inject_fault(MemoryFault::Delete);
        let error = clear_cloud_backup_secret(&fixture.conn, &store, &created.id, "passphrase")
            .expect_err("删除故障应上抛");
        assert!(error.starts_with("CREDENTIAL_STORE_FAILED:"), "{error}");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置失败")
            .expect("配置存在");
        assert_eq!(
            row.passphrase_ref.as_deref(),
            Some(passphrase_credential_key(&created.id).as_str()),
            "凭据删除失败时数据库引用应回滚"
        );
        assert_eq!(
            store.secret_for(&passphrase_credential_key(&created.id)),
            Some(passphrase.to_string())
        );

        store.inject_fault(MemoryFault::Exists);
        let error = get_cloud_backup_config(&fixture.conn, &store)
            .expect_err("凭据状态检查故障应上抛");
        assert!(error.starts_with("CREDENTIAL_STORE_FAILED:"), "{error}");
        assert!(!error.contains("API Key"), "{error}");
    }

    #[test]
    fn enable_rules_require_webdav_password_and_remembered_passphrase() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let mut webdav = fixture.webdav_input();
        webdav.enabled = Some(false);
        let created = save(&fixture, &store, &webdav).expect("创建 WebDAV 配置失败");

        let mut enable = update_input(&created, "webdav", "https://dav.example.com/dav");
        enable.enabled = Some(true);
        let error = save(&fixture, &store, &enable).expect_err("缺密码不应启用");
        assert!(error.starts_with("CREDENTIAL_NOT_FOUND:"), "{error}");

        set_cloud_backup_secret(&fixture.conn, &store, &created.id, "password", "webdav-password-1")
            .expect("写入密码失败");
        let error = save(&fixture, &store, &enable).expect_err("缺口令不应启用");
        assert!(error.starts_with("PASSPHRASE_REQUIRED:"), "{error}");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置失败")
            .expect("配置存在");
        assert!(!row.enabled, "启用失败不得写入 enabled=1");
        assert!(row.id == created.id);
        assert_eq!(
            fixture
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM app_settings WHERE key = ?1",
                    [DEVICE_ID_KEY],
                    |row| row.get::<_, i64>(0),
                )
                .expect("查询设备设置失败"),
            0,
            "启用失败不得生成设备 ID"
        );

        set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &created.id,
            "passphrase",
            "remembered-passphrase-9",
        )
        .expect("写入口令失败");
        let enabled = save(&fixture, &store, &enable).expect("启用配置失败");
        assert!(enabled.enabled);
        let device_id = enabled.device_id.clone().expect("首次启用应生成设备 ID");
        assert!(Uuid::parse_str(&device_id).is_ok());
        assert_eq!(
            enabled.device_label.as_deref(),
            Some(default_device_label().as_str())
        );
        let stored_device_id = read_optional_setting_string(&fixture.conn, DEVICE_ID_KEY)
            .expect("读取设备 ID 失败")
            .expect("设备 ID 应写入 app_settings");
        assert_eq!(stored_device_id, device_id);

        // 删除配置保留设备身份
        delete_cloud_backup_config(&fixture.conn, &store, &created.id).expect("删除配置失败");
        assert_eq!(fixture.config_count(), 0);
        assert_eq!(
            read_optional_setting_string(&fixture.conn, DEVICE_ID_KEY)
                .expect("读取设备 ID 失败"),
            Some(device_id.clone())
        );
        assert_eq!(
            store.secret_for(&password_credential_key(&created.id)),
            None
        );
        assert_eq!(
            store.secret_for(&passphrase_credential_key(&created.id)),
            None
        );

        // Folder 不要求远端密码，但自动备份仍要求口令
        let folder = fixture.folder_input();
        let folder_view = save(&fixture, &store, &folder).expect("创建 Folder 配置失败");
        assert_eq!(folder_view.device_id.as_deref(), Some(device_id.as_str()));
        let mut folder_enable = update_input(&folder_view, "folder", &fixture.folder_endpoint());
        folder_enable.enabled = Some(true);
        let error = save(&fixture, &store, &folder_enable).expect_err("Folder 缺口令不应启用");
        assert!(error.starts_with("PASSPHRASE_REQUIRED:"), "{error}");
        set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &folder_view.id,
            "passphrase",
            "folder-passphrase-2026",
        )
        .expect("写入口令失败");
        let folder_enabled = save(&fixture, &store, &folder_enable).expect("Folder 启用失败");
        assert!(folder_enabled.enabled);
        assert!(!folder_enabled.has_password);
        assert!(folder_enabled.has_passphrase);
    }

    #[test]
    fn delete_config_cascades_state_and_cleans_credentials() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");
        set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &created.id,
            "passphrase",
            "delete-cascade-passphrase",
        )
        .expect("写入口令失败");
        fixture
            .conn
            .execute(
                "INSERT INTO cloud_backup_status (config_id, last_error, updated_at)
                 VALUES (?1, '最近错误', '2026-12-17T10:00:00Z')",
                [&created.id],
            )
            .expect("写入状态失败");
        fixture
            .conn
            .execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES ('run-1', ?1, 'manual', 'succeeded', '2026-12-17T10:00:00Z')",
                [&created.id],
            )
            .expect("写入运行历史失败");
        fixture
            .conn
            .execute(
                "INSERT INTO cloud_backup_snapshots
                    (config_id, snapshot_id, remote_key, file_hash, content_fingerprint,
                     size_bytes, created_at, uploaded_at)
                 VALUES (?1, 'snap-1', 'devices/d/snapshots/a.db.age', 'hash', 'fp', 1,
                         '2026-12-17T10:00:00Z', '2026-12-17T10:00:00Z')",
                [&created.id],
            )
            .expect("写入快照缓存失败");
        assert_eq!(fixture.table_count("cloud_backup_status"), 1);
        assert_eq!(fixture.table_count("cloud_backup_runs"), 1);
        assert_eq!(fixture.table_count("cloud_backup_snapshots"), 1);

        store.inject_fault(MemoryFault::Delete);
        let error = delete_cloud_backup_config(&fixture.conn, &store, &created.id)
            .expect_err("凭据删除故障应阻止删除");
        assert!(error.starts_with("CREDENTIAL_STORE_FAILED:"), "{error}");
        assert_eq!(fixture.config_count(), 1, "凭据清理失败应回滚数据库删除");
        assert_eq!(fixture.table_count("cloud_backup_status"), 1);

        delete_cloud_backup_config(&fixture.conn, &store, &created.id).expect("删除配置失败");
        assert_eq!(fixture.config_count(), 0);
        assert_eq!(fixture.table_count("cloud_backup_status"), 0);
        assert_eq!(fixture.table_count("cloud_backup_runs"), 0);
        assert_eq!(fixture.table_count("cloud_backup_snapshots"), 0);
        assert_eq!(
            store.secret_for(&passphrase_credential_key(&created.id)),
            None
        );
        assert_eq!(
            store.secret_for(&password_credential_key(&created.id)),
            None
        );

        let missing = delete_cloud_backup_config(&fixture.conn, &store, &created.id);
        assert!(
            missing
                .expect_err("重复删除应报未配置")
                .starts_with("CLOUD_BACKUP_NOT_CONFIGURED:")
        );
    }

    #[test]
    fn status_reads_credentials_state_row_error_and_recent_runs() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();

        let empty = get_cloud_backup_status(&fixture.conn, &store, None)
            .expect("读取空状态失败");
        assert!(!empty.configured);
        assert!(empty.config.is_none());
        assert!(empty.status.is_none());
        assert_eq!(empty.credential_state, "ok");
        assert!(empty.recent_runs.is_empty());

        let mut webdav = fixture.webdav_input();
        webdav.enabled = Some(false);
        let created = save(&fixture, &store, &webdav).expect("创建配置失败");

        let status = get_cloud_backup_status(&fixture.conn, &store, None)
            .expect("读取状态失败");
        assert!(status.configured);
        assert_eq!(status.credential_state, "password_missing");
        let view = status.config.as_ref().expect("状态应含配置");
        assert!(!view.has_password);
        assert!(!view.has_passphrase);

        set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &created.id,
            "passphrase",
            "status-passphrase-2026",
        )
        .expect("写入口令失败");
        let status = get_cloud_backup_status(&fixture.conn, &store, Some(&created.id))
            .expect("按 ID 读取状态失败");
        assert_eq!(status.credential_state, "password_missing");

        set_cloud_backup_secret(
            &fixture.conn,
            &store,
            &created.id,
            "password",
            "status-password-2026",
        )
        .expect("写入密码失败");
        fixture
            .conn
            .execute(
                "INSERT INTO cloud_backup_status
                    (config_id, last_attempt_at, last_success_at, last_fingerprint, last_error,
                     next_run_at, retry_count, updated_at)
                 VALUES (?1, '2026-12-17T09:00:00Z', '2026-12-17T08:00:00Z', 'fp-1',
                         '最近一次失败摘要', '2026-12-17T11:00:00Z', 2, '2026-12-17T09:00:00Z')",
                [&created.id],
            )
            .expect("写入状态失败");
        for index in 0..55 {
            fixture
                .conn
                .execute(
                    "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                     VALUES (?1, ?2, 'manual', 'succeeded', ?3)",
                    params![
                        format!("run-{index:02}"),
                        created.id,
                        format!("2026-12-17T09:{index:02}:00Z")
                    ],
                )
                .expect("写入运行历史失败");
        }

        let status = get_cloud_backup_status(&fixture.conn, &store, None)
            .expect("读取状态失败");
        assert_eq!(status.credential_state, "ok");
        let row = status.status.as_ref().expect("应有状态行");
        assert_eq!(row.retry_count, 2);
        assert_eq!(
            status.next_run_at.as_deref(),
            Some("2026-12-17T11:00:00Z")
        );
        assert_eq!(status.last_error.as_deref(), Some("最近一次失败摘要"));
        assert_eq!(status.recent_runs.len(), 50);
        assert_eq!(status.recent_runs[0].id, "run-54");
        assert_eq!(status.recent_runs[49].id, "run-05");

        let json = serde_json::to_string(&status).expect("序列化状态失败");
        assert!(!json.contains("password_ref"), "{json}");
        assert!(!json.contains("passphrase_ref"), "{json}");
        assert!(!json.contains("status-passphrase-2026"), "{json}");
        assert!(!json.contains("status-password-2026"), "{json}");

        let missing = get_cloud_backup_status(&fixture.conn, &store, Some("missing"));
        assert!(
            missing
                .expect_err("不存在配置应报错")
                .starts_with("CLOUD_BACKUP_NOT_CONFIGURED:")
        );
    }

    #[test]
    fn unsupported_encryption_mode_in_existing_row_is_rejected() {
        let fixture = Fixture::new();
        let store = MemoryCredentialStore::new();
        let created = save(&fixture, &store, &fixture.folder_input()).expect("创建配置失败");
        fixture
            .conn
            .execute(
                "UPDATE cloud_backup_configs SET encryption_mode = 'aes_gcm' WHERE id = ?1",
                [&created.id],
            )
            .expect("写入占位加密方式失败");
        let mut input = update_input(&created, "folder", &fixture.folder_endpoint());
        input.label = Some("新名称".to_string());
        let error = save(&fixture, &store, &input).expect_err("非 age_passphrase 应拒绝");
        assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        let row = get_config_by_id(&fixture.conn, &created.id)
            .expect("读取配置失败")
            .expect("配置存在");
        assert_eq!(row.label, DEFAULT_CONFIG_LABEL);
    }
}
