use std::collections::HashMap;
use std::sync::Mutex;

pub const CREDENTIAL_SERVICE: &str = "knowledge-graph-notes";
pub const CREDENTIAL_STORE_UNAVAILABLE: &str =
    "CREDENTIAL_STORE_FAILED: 系统凭据读写失败：系统凭据库不可用或拒绝访问";
pub const CREDENTIAL_DATA_INVALID: &str =
    "CREDENTIAL_STORE_FAILED: 系统凭据读写失败：凭据数据异常";
pub const CREDENTIAL_NOT_FOUND: &str = "CREDENTIAL_NOT_FOUND: 未找到云端服务凭据，请重新设置 API Key";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

pub fn default_api_key_ref(provider_id: &str) -> String {
    format!("kgn:provider:{}", provider_id.trim())
}

/// 密钥存储抽象：密钥永不落入业务数据库或错误信息。
pub trait CredentialStore: Send + Sync {
    fn set_secret(&self, key: &str, secret: &str) -> Result<(), String>;
    fn get_secret(&self, key: &str) -> Result<Option<String>, String>;
    fn delete_secret(&self, key: &str) -> Result<(), String>;
    fn exists(&self, key: &str) -> Result<bool, String>;
}

fn validate_key(key: &str) -> Result<&str, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err(validation_error("密钥引用不能为空"));
    }
    Ok(trimmed)
}

fn map_keyring_error(error: keyring::Error) -> String {
    match error {
        keyring::Error::PlatformFailure(_)
        | keyring::Error::NoStorageAccess(_)
        | keyring::Error::NoDefaultStore => CREDENTIAL_STORE_UNAVAILABLE.to_string(),
        keyring::Error::BadEncoding(_)
        | keyring::Error::BadDataFormat(_, _)
        | keyring::Error::BadStoreFormat(_)
        | keyring::Error::TooLong(_, _)
        | keyring::Error::Invalid(_, _)
        | keyring::Error::Ambiguous(_)
        | keyring::Error::NotSupportedByStore(_) => CREDENTIAL_DATA_INVALID.to_string(),
        // NoEntry is handled by callers; other platform errors are treated as storage failures.
        _ => CREDENTIAL_STORE_UNAVAILABLE.to_string(),
    }
}

/// 生产实现：使用系统凭据库（Windows Credential Manager）。
pub struct SystemCredentialStore;

impl SystemCredentialStore {
    pub fn new() -> Self {
        Self
    }

    fn entry(key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(CREDENTIAL_SERVICE, key).map_err(map_keyring_error)
    }
}

impl Default for SystemCredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CredentialStore for SystemCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> Result<(), String> {
        let key = validate_key(key)?;
        if secret.trim().is_empty() {
            return Err(validation_error("API Key 不能为空"));
        }
        let entry = Self::entry(key)?;
        match entry.set_password(secret) {
            Ok(()) => Ok(()),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, String> {
        let key = validate_key(key)?;
        let entry = Self::entry(key)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn delete_secret(&self, key: &str) -> Result<(), String> {
        let key = validate_key(key)?;
        let entry = Self::entry(key)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(map_keyring_error(error)),
        }
    }

    fn exists(&self, key: &str) -> Result<bool, String> {
        Ok(self.get_secret(key)?.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryFault {
    Get,
    Set,
    Delete,
    Exists,
}

/// 测试用内存凭据实现，支持故障注入。
#[derive(Default)]
pub struct MemoryCredentialStore {
    secrets: Mutex<HashMap<String, String>>,
    faults: Mutex<Vec<MemoryFault>>,
}

impl MemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_secret(self, key: &str, secret: &str) -> Self {
        self.secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.to_string(), secret.to_string());
        self
    }

    pub fn inject_fault(&self, fault: MemoryFault) {
        self.faults
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(fault);
    }

    pub fn contains_secret_text(&self, needle: &str) -> bool {
        self.secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .any(|value| value.contains(needle))
    }

    pub fn secret_for(&self, key: &str) -> Option<String> {
        self.secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned()
    }

    fn take_fault(&self, fault: MemoryFault) -> bool {
        let mut faults = self
            .faults
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(index) = faults.iter().position(|item| *item == fault) {
            faults.remove(index);
            true
        } else {
            false
        }
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn set_secret(&self, key: &str, secret: &str) -> Result<(), String> {
        let key = validate_key(key)?;
        if secret.trim().is_empty() {
            return Err(validation_error("API Key 不能为空"));
        }
        if self.take_fault(MemoryFault::Set) {
            return Err(CREDENTIAL_STORE_UNAVAILABLE.to_string());
        }
        self.secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, String> {
        let key = validate_key(key)?;
        if self.take_fault(MemoryFault::Get) {
            return Err(CREDENTIAL_STORE_UNAVAILABLE.to_string());
        }
        Ok(self
            .secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned())
    }

    fn delete_secret(&self, key: &str) -> Result<(), String> {
        let key = validate_key(key)?;
        if self.take_fault(MemoryFault::Delete) {
            return Err(CREDENTIAL_STORE_UNAVAILABLE.to_string());
        }
        self.secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(key);
        Ok(())
    }

    fn exists(&self, key: &str) -> Result<bool, String> {
        let key = validate_key(key)?;
        if self.take_fault(MemoryFault::Exists) {
            return Err(CREDENTIAL_STORE_UNAVAILABLE.to_string());
        }
        Ok(self
            .secrets
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip_and_idempotent_delete() {
        let store = MemoryCredentialStore::new();
        assert_eq!(store.get_secret("kgn:provider:p1").expect("读取失败"), None);
        assert!(!store.exists("kgn:provider:p1").expect("检查失败"));

        store
            .set_secret("kgn:provider:p1", "sk-memory-secret")
            .expect("写入失败");
        assert_eq!(
            store.get_secret("kgn:provider:p1").expect("读取失败"),
            Some("sk-memory-secret".to_string())
        );
        assert!(store.exists("kgn:provider:p1").expect("检查失败"));

        store
            .set_secret("kgn:provider:p1", "sk-memory-secret-2")
            .expect("覆盖失败");
        assert_eq!(
            store.get_secret("kgn:provider:p1").expect("读取失败"),
            Some("sk-memory-secret-2".to_string())
        );

        store.delete_secret("kgn:provider:p1").expect("删除失败");
        store.delete_secret("kgn:provider:p1").expect("重复删除应幂等");
        assert_eq!(store.get_secret("kgn:provider:p1").expect("读取失败"), None);
    }

    #[test]
    fn memory_store_rejects_empty_key_or_secret_and_injects_faults() {
        let store = MemoryCredentialStore::new();
        assert!(store.set_secret(" ", "x").expect_err("空 key 应拒绝").starts_with("VALIDATION_FAILED:"));
        assert!(store.set_secret("key", "  ").expect_err("空密钥应拒绝").starts_with("VALIDATION_FAILED:"));
        assert!(store.get_secret("").expect_err("空 key 应拒绝").starts_with("VALIDATION_FAILED:"));

        store.inject_fault(MemoryFault::Set);
        let err = store.set_secret("k", "v").expect_err("注入写入故障");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
        assert!(!err.contains('v'));

        store.inject_fault(MemoryFault::Exists);
        let err = store.exists("k").expect_err("注入检查故障");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");

        store.inject_fault(MemoryFault::Delete);
        let err = store.delete_secret("k").expect_err("注入删除故障");
        assert!(err.starts_with("CREDENTIAL_STORE_FAILED:"), "{err}");
    }

    #[test]
    fn default_api_key_ref_is_stable() {
        assert_eq!(default_api_key_ref("provider-1"), "kgn:provider:provider-1");
        assert_eq!(default_api_key_ref("  provider-2 "), "kgn:provider:provider-2");
    }
}
