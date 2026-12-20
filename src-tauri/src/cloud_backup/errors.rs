#![allow(dead_code)]

pub(crate) const CLOUD_BACKUP_NOT_CONFIGURED_ERROR: &str =
    "CLOUD_BACKUP_NOT_CONFIGURED: 尚未配置云端备份，请打开设置完成配置";
pub(crate) const CREDENTIAL_NOT_FOUND_ERROR: &str =
    "CREDENTIAL_NOT_FOUND: 未找到云端凭据，请重新填写密码或口令";
pub(crate) const SNAPSHOT_NOT_FOUND_ERROR: &str =
    "SNAPSHOT_NOT_FOUND: 找不到该云端快照，请刷新列表";
pub(crate) const SNAPSHOT_INCOMPATIBLE_ERROR: &str =
    "SNAPSHOT_INCOMPATIBLE: 快照来自更高版本应用，请升级应用后再恢复";
pub(crate) const RESTORE_FAILED_ERROR: &str = "RESTORE_FAILED: 恢复失败，已尝试回滚到恢复前的数据";
pub(crate) const RUN_INTERRUPTED_ERROR: &str = "RUN_INTERRUPTED: 上次备份任务因应用退出中断";
pub(crate) const UNSUPPORTED_PROVIDER_ERROR: &str =
    "UNSUPPORTED_PROVIDER: 当前版本不支持该云服务，请选择 WebDAV 或同步文件夹";
pub(crate) const CREDENTIAL_STORE_FAILED_ERROR: &str =
    "CREDENTIAL_STORE_FAILED: 系统凭据库不可用，请检查系统凭据服务或稍后重试";

pub(crate) fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

/// 去除错误文本中的凭据明文（密码 / 口令等），并截断过长详情
pub(crate) fn sanitize_error(message: &str, secrets: &[&str]) -> String {
    let mut sanitized = message.to_string();
    for secret in secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 3 {
            sanitized = sanitized.replace(trimmed, "***");
        }
    }
    if sanitized.chars().count() > 500 {
        sanitized = sanitized.chars().take(500).collect::<String>() + "…";
    }
    sanitized
}

pub(crate) fn sanitize_status_message(message: &str) -> String {
    sanitize_error(message, &[])
}
