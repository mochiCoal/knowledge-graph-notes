#![allow(dead_code)]

use chrono::{DateTime, NaiveDateTime, Utc};
use uuid::Uuid;

use super::CLOUD_PATH_INVALID_ERROR;

pub(crate) const MANIFEST_FILE_NAME: &str = "manifest.json";
pub(crate) const MANIFEST_BACKUP_FILE_NAME: &str = "manifest.json.bak";
pub(crate) const MANIFEST_TEMP_FILE_NAME: &str = "manifest.json.tmp";
pub(crate) const SNAPSHOTS_DIR_NAME: &str = "snapshots";
pub(crate) const SNAPSHOT_CIPHERTEXT_SUFFIX: &str = ".db.age";
pub(crate) const SNAPSHOT_META_SUFFIX: &str = ".meta.json";

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn is_windows_reserved_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or(upper.as_str());
    matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
            .is_some_and(|digits| {
                digits.len() == 1 && digits.as_bytes()[0].is_ascii_digit() && digits != "0"
            })
}

pub(crate) fn encode_segment(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err(validation_error("路径片段不能为空"));
    }
    if raw == "." || raw == ".." {
        return Err(validation_error("路径片段不能是 . 或 .."));
    }
    if raw.chars().any(char::is_control)
        || raw.contains('/')
        || raw.contains('\\')
        || raw.contains('\0')
    {
        return Err(validation_error("路径片段包含非法字符"));
    }
    let bytes = raw.as_bytes();
    let reserved = is_windows_reserved_name(raw);
    let mut encoded = String::with_capacity(raw.len());
    for (index, byte) in bytes.iter().copied().enumerate() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        let trailing_dot = byte == b'.' && index + 1 == bytes.len();
        let reserved_first = reserved && index == 0;
        if unreserved && !trailing_dot && !reserved_first {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{:02X}", byte));
        }
    }
    Ok(encoded)
}

pub(crate) fn validate_remote_key(key: &str) -> Result<(), String> {
    if key.is_empty() || key.len() > 2048 {
        return Err(CLOUD_PATH_INVALID_ERROR.to_string());
    }
    if key.starts_with('/')
        || key.ends_with('/')
        || key.contains("//")
        || key.contains('\\')
        || key.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(CLOUD_PATH_INVALID_ERROR.to_string());
    }
    for segment in key.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with('.')
            || is_windows_reserved_name(segment)
        {
            return Err(CLOUD_PATH_INVALID_ERROR.to_string());
        }
        let bytes = segment.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'%' {
                if index + 2 >= bytes.len()
                    || !bytes[index + 1].is_ascii_hexdigit()
                    || !bytes[index + 2].is_ascii_hexdigit()
                {
                    return Err(CLOUD_PATH_INVALID_ERROR.to_string());
                }
                index += 3;
                continue;
            }
            if !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')) {
                return Err(CLOUD_PATH_INVALID_ERROR.to_string());
            }
            index += 1;
        }
    }
    Ok(())
}

pub(crate) fn remote_app_prefix(remote_path: &str) -> Result<String, String> {
    let trimmed = remote_path.trim();
    if trimmed.is_empty() {
        return Err(validation_error("远端路径不能为空"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(validation_error("远端路径不能包含控制字符"));
    }
    if trimmed.contains('\\') || trimmed.starts_with('/') {
        return Err(validation_error("远端路径不能是绝对路径或包含反斜杠"));
    }
    let mut segments = Vec::new();
    let mut raw_first: Option<&str> = None;
    for segment in trimmed.split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment == "." || segment == ".." {
            return Err(validation_error("远端路径不能包含 .. 或 . 片段"));
        }
        if raw_first.is_none() {
            raw_first = Some(segment);
        }
        segments.push(encode_segment(segment)?);
    }
    if segments.is_empty() {
        return Err(validation_error("远端路径不能为空"));
    }
    if let Some(first) = raw_first {
        let bytes = first.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(validation_error("远端路径不能包含绝对路径前缀"));
        }
    }
    let prefix = segments.join("/");
    validate_remote_key(&prefix)?;
    Ok(prefix)
}

pub(crate) fn device_prefix(remote_path: &str, device_id: &str) -> Result<String, String> {
    let app_prefix = remote_app_prefix(remote_path)?;
    let device = encode_segment(device_id.trim())?;
    let prefix = format!("{app_prefix}/devices/{device}");
    validate_remote_key(&prefix)?;
    Ok(prefix)
}

pub(crate) fn device_key(
    remote_path: &str,
    device_id: &str,
    relative_key: &str,
) -> Result<String, String> {
    validate_remote_key(relative_key)?;
    let prefix = device_prefix(remote_path, device_id)?;
    let key = format!("{prefix}/{relative_key}");
    validate_remote_key(&key)?;
    Ok(key)
}

pub(crate) fn device_manifest_key(remote_path: &str, device_id: &str) -> Result<String, String> {
    device_key(remote_path, device_id, MANIFEST_FILE_NAME)
}

pub(crate) fn device_manifest_backup_key(
    remote_path: &str,
    device_id: &str,
) -> Result<String, String> {
    device_key(remote_path, device_id, MANIFEST_BACKUP_FILE_NAME)
}

pub(crate) fn device_snapshots_prefix(
    remote_path: &str,
    device_id: &str,
) -> Result<String, String> {
    device_key(remote_path, device_id, SNAPSHOTS_DIR_NAME)
}

pub(crate) fn device_snapshot_key(
    remote_path: &str,
    device_id: &str,
    file_name: &str,
) -> Result<String, String> {
    validate_snapshot_file_name(file_name)?;
    device_key(
        remote_path,
        device_id,
        &format!("{SNAPSHOTS_DIR_NAME}/{file_name}"),
    )
}

fn validate_snapshot_stem(stem: &str) -> Result<(), String> {
    let Some(rest) = stem.strip_prefix("kgn-") else {
        return Err(validation_error("快照文件名缺少 kgn- 前缀"));
    };
    let Some((timestamp, random)) = rest.split_once('-') else {
        return Err(validation_error("快照文件名格式无效"));
    };
    if timestamp.len() != 16 || random.len() != 8 {
        return Err(validation_error("快照文件名格式无效"));
    }
    if !random
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(validation_error("快照文件名随机段无效"));
    }
    let parsed = NaiveDateTime::parse_from_str(timestamp, "%Y%m%dT%H%M%SZ")
        .map_err(|_| validation_error("快照文件名时间戳无效"))?;
    if parsed.format("%Y%m%dT%H%M%SZ").to_string() != timestamp {
        return Err(validation_error("快照文件名时间戳无效"));
    }
    Ok(())
}

pub(crate) fn snapshot_stem_from_ciphertext_name(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(SNAPSHOT_CIPHERTEXT_SUFFIX)?;
    validate_snapshot_stem(stem).ok()?;
    Some(stem)
}

pub(crate) fn snapshot_stem_from_meta_name(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(SNAPSHOT_META_SUFFIX)?;
    validate_snapshot_stem(stem).ok()?;
    Some(stem)
}

pub(crate) fn validate_snapshot_file_name(name: &str) -> Result<(), String> {
    if snapshot_stem_from_ciphertext_name(name).is_some()
        || snapshot_stem_from_meta_name(name).is_some()
    {
        Ok(())
    } else {
        Err(validation_error("快照文件名不合法"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnapshotFileNames {
    pub stem: String,
    pub file_name: String,
    pub meta_name: String,
}

impl SnapshotFileNames {
    pub(crate) fn file_relative_key(&self) -> String {
        format!("{SNAPSHOTS_DIR_NAME}/{}", self.file_name)
    }

    pub(crate) fn meta_relative_key(&self) -> String {
        format!("{SNAPSHOTS_DIR_NAME}/{}", self.meta_name)
    }
}

pub(crate) fn snapshot_file_names_at(now: DateTime<Utc>) -> SnapshotFileNames {
    let stamp = now.with_timezone(&Utc).format("%Y%m%dT%H%M%SZ").to_string();
    let random = Uuid::new_v4().simple().to_string();
    let stem = format!("kgn-{stamp}-{}", &random[..8]);
    SnapshotFileNames {
        file_name: format!("{stem}{SNAPSHOT_CIPHERTEXT_SUFFIX}"),
        meta_name: format!("{stem}{SNAPSHOT_META_SUFFIX}"),
        stem,
    }
}

pub(crate) fn new_snapshot_file_names() -> SnapshotFileNames {
    snapshot_file_names_at(Utc::now())
}
