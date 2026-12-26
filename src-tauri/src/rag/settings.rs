use std::collections::HashSet;

use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

use crate::models::rag::BackendSettings;
use crate::rag::scope;

pub const SETTING_KEYS: [&str; 17] = [
    "embedding.mode",
    "embedding.active_profile_id",
    "embedding.auto_update",
    "embedding.chunk_size",
    "embedding.chunk_overlap",
    "retrieval.routing",
    "retrieval.cloud_profile_id",
    "chat.default_provider_id",
    "chat.routing",
    "chat.allow_cloud_fallback",
    "chat.cloud_enabled",
    "privacy.local_only_course_ids",
    "privacy.local_only_tag_ids",
    "privacy.cloud_consent_at",
    "index.batch_size",
    "index.max_concurrency",
    "usage.retention_days",
];

pub const MIN_CHUNK_SIZE: i64 = 100;
pub const MAX_CHUNK_SIZE: i64 = 2000;
pub const MIN_BATCH_SIZE: i64 = 1;
pub const MAX_BATCH_SIZE: i64 = 64;

fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn default_entries() -> Vec<(&'static str, Value)> {
    let defaults = BackendSettings::default();

    vec![
        ("embedding.mode", json!(defaults.embedding.mode)),
        (
            "embedding.active_profile_id",
            json!(defaults.embedding.active_profile_id),
        ),
        (
            "embedding.auto_update",
            json!(defaults.embedding.auto_update),
        ),
        ("embedding.chunk_size", json!(defaults.embedding.chunk_size)),
        (
            "embedding.chunk_overlap",
            json!(defaults.embedding.chunk_overlap),
        ),
        ("retrieval.routing", json!(defaults.retrieval.routing)),
        (
            "retrieval.cloud_profile_id",
            json!(defaults.retrieval.cloud_profile_id),
        ),
        (
            "chat.default_provider_id",
            json!(defaults.chat.default_provider_id),
        ),
        ("chat.routing", json!(defaults.chat.routing)),
        (
            "chat.allow_cloud_fallback",
            json!(defaults.chat.allow_cloud_fallback),
        ),
        ("chat.cloud_enabled", json!(defaults.chat.cloud_enabled)),
        (
            "privacy.local_only_course_ids",
            json!(defaults.privacy.local_only_course_ids),
        ),
        (
            "privacy.local_only_tag_ids",
            json!(defaults.privacy.local_only_tag_ids),
        ),
        (
            "privacy.cloud_consent_at",
            json!(defaults.privacy.cloud_consent_at),
        ),
        ("index.batch_size", json!(defaults.index.batch_size)),
        (
            "index.max_concurrency",
            json!(defaults.index.max_concurrency),
        ),
        ("usage.retention_days", json!(defaults.usage.retention_days)),
    ]
}

/// 补齐 `app_settings` 的全部默认键，已存在的键不会被覆盖。
pub fn ensure_defaults(conn: &Connection) -> Result<(), String> {
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| format!("初始化后端默认设置失败：{e}"))?;
    let now = now_string();

    for (key, value) in default_entries() {
        let encoded =
            serde_json::to_string(&value).map_err(|e| format!("编码默认设置 {key} 失败：{e}"))?;
        tx.execute(
            "INSERT OR IGNORE INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            params![key, encoded, now],
        )
        .map_err(|e| format!("写入默认设置 {key} 失败：{e}"))?;
    }

    tx.commit()
        .map_err(|e| format!("提交后端默认设置失败：{e}"))
}

fn insert_dotted(root: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some((section, field)) = key.split_once('.') {
        let entry = root
            .entry(section.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(map) = entry {
            map.insert(field.to_string(), value);
        }
    }
}

/// 读取全部后端设置；缺失的键按默认值补齐返回，不写数据库。
pub fn get_backend_settings(conn: &Connection) -> Result<BackendSettings, String> {
    let mut stmt = conn
        .prepare("SELECT key, value FROM app_settings")
        .map_err(|e| format!("读取后端设置失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取后端设置失败：{e}"))?;

    let mut root = Map::new();
    for row in rows {
        let (key, raw) = row.map_err(|e| format!("读取后端设置失败：{e}"))?;
        if !SETTING_KEYS.contains(&key.as_str()) {
            continue;
        }
        let value: Value =
            serde_json::from_str(&raw).map_err(|e| format!("解析设置项 {key} 失败：{e}"))?;
        insert_dotted(&mut root, &key, value);
    }

    serde_json::from_value(Value::Object(root)).map_err(|e| format!("解析后端设置失败：{e}"))
}

fn section_object<'a>(section: &str, value: &'a Value) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| validation_error(format!("设置分组 {section} 必须是对象")))
}

fn future_setting_error(key: &str) -> String {
    validation_error(format!("设置项 {key} 暂不可修改，该设置在后续阶段开放"))
}

fn reject_future_section(section: &str, value: &Value, known_keys: &[&str]) -> Result<(), String> {
    let map = section_object(section, value)?;
    for key in map.keys() {
        let full_key = format!("{section}.{key}");
        if known_keys.contains(&key.as_str()) {
            return Err(future_setting_error(&full_key));
        }
        return Err(validation_error(format!("未知设置项：{full_key}")));
    }
    Ok(())
}

fn apply_retrieval_patch(
    value: &Value,
    next: &mut BackendSettings,
    updates: &mut Vec<(&'static str, Value)>,
) -> Result<(), String> {
    let map = section_object("retrieval", value)?;
    for (key, field_value) in map {
        match key.as_str() {
            "routing" => {
                let routing = field_value
                    .as_str()
                    .ok_or_else(|| validation_error("设置项 retrieval.routing 必须是字符串"))?;
                if !matches!(routing, "local_first" | "cloud_first" | "hybrid") {
                    return Err(validation_error(
                        "设置项 retrieval.routing 只能是 local_first、cloud_first 或 hybrid",
                    ));
                }
                next.retrieval.routing = routing.to_string();
                updates.push(("retrieval.routing", json!(routing)));
            }
            "cloud_profile_id" => {
                return Err(validation_error(
                    "设置项 retrieval.cloud_profile_id 由云端绑定服务维护，不能直接修改",
                ));
            }
            unknown => {
                return Err(validation_error(format!("未知设置项：retrieval.{unknown}")));
            }
        }
    }
    Ok(())
}

fn parse_privacy_id_list(
    field_value: &Value,
    full_key: &str,
) -> Result<Vec<String>, String> {
    let array = field_value
        .as_array()
        .ok_or_else(|| validation_error(format!("设置项 {full_key} 必须是字符串数组")))?;
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(array.len());
    for item in array {
        let raw = item
            .as_str()
            .ok_or_else(|| validation_error(format!("设置项 {full_key} 必须是字符串数组")))?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(validation_error(format!(
                "设置项 {full_key} 不能包含空字符串"
            )));
        }
        if seen.insert(trimmed.to_string()) {
            normalized.push(trimmed.to_string());
        }
    }
    Ok(normalized)
}

fn ensure_course_exists(conn: &Connection, course_id: &str) -> Result<(), String> {
    let exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM courses WHERE id = ?1)",
            [course_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("校验课程失败：{e}"))?;
    if exists == 0 {
        return Err(validation_error(format!("课程不存在：{course_id}")));
    }
    Ok(())
}

fn ensure_tag_exists(conn: &Connection, tag_id: &str) -> Result<(), String> {
    let exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tags WHERE id = ?1)",
            [tag_id],
            |row| row.get(0),
        )
        .map_err(|e| format!("校验标签失败：{e}"))?;
    if exists == 0 {
        return Err(validation_error(format!("标签不存在：{tag_id}")));
    }
    Ok(())
}

fn apply_privacy_patch(
    conn: &Connection,
    value: &Value,
    next: &mut BackendSettings,
    updates: &mut Vec<(&'static str, Value)>,
) -> Result<(), String> {
    let map = section_object("privacy", value)?;
    for (key, field_value) in map {
        match key.as_str() {
            "local_only_course_ids" => {
                let normalized =
                    parse_privacy_id_list(field_value, "privacy.local_only_course_ids")?;
                for course_id in &normalized {
                    ensure_course_exists(conn, course_id)?;
                }
                next.privacy.local_only_course_ids = normalized.clone();
                updates.push(("privacy.local_only_course_ids", json!(normalized)));
            }
            "local_only_tag_ids" => {
                let normalized =
                    parse_privacy_id_list(field_value, "privacy.local_only_tag_ids")?;
                for tag_id in &normalized {
                    ensure_tag_exists(conn, tag_id)?;
                }
                next.privacy.local_only_tag_ids = normalized.clone();
                updates.push(("privacy.local_only_tag_ids", json!(normalized)));
            }
            "cloud_consent_at" => {
                return Err(validation_error(
                    "设置项 privacy.cloud_consent_at 由授权服务维护，不能直接修改",
                ));
            }
            unknown => {
                return Err(validation_error(format!("未知设置项：privacy.{unknown}")));
            }
        }
    }
    Ok(())
}

fn apply_chat_patch(
    conn: &Connection,
    value: &Value,
    next: &mut BackendSettings,
    updates: &mut Vec<(&'static str, Value)>,
) -> Result<(), String> {
    let map = section_object("chat", value)?;
    for (key, field_value) in map {
        match key.as_str() {
            "cloud_enabled" => {
                let enabled = field_value
                    .as_bool()
                    .ok_or_else(|| validation_error("设置项 chat.cloud_enabled 必须是布尔值"))?;
                if enabled {
                    let consent_present = next
                        .privacy
                        .cloud_consent_at
                        .as_deref()
                        .map(|value| !value.trim().is_empty())
                        .unwrap_or(false);
                    if !consent_present {
                        return Err(
                            "CONSENT_REQUIRED: 尚未授权云端数据外发，请先阅读说明并确认授权"
                                .to_string(),
                        );
                    }
                }
                next.chat.cloud_enabled = enabled;
                updates.push(("chat.cloud_enabled", json!(enabled)));
            }
            "default_provider_id" => {
                let normalized = match field_value {
                    Value::Null => None,
                    Value::String(raw) => {
                        let id = raw.trim();
                        if id.is_empty() {
                            return Err(validation_error(
                                "设置项 chat.default_provider_id 不能为空字符串",
                            ));
                        }
                        let provider =
                            crate::rag::providers::get_inference_provider(conn, id)?.ok_or_else(
                                || {
                                    validation_error(format!(
                                        "设置项 chat.default_provider_id 指定的推理配置不存在：{id}"
                                    ))
                                },
                            )?;
                        if provider.kind == "local_onnx" {
                            return Err(validation_error(
                                "设置项 chat.default_provider_id 不能使用 local_onnx 提供方，该类型不支持对话",
                            ));
                        }
                        if !provider.enabled {
                            return Err(validation_error(format!(
                                "设置项 chat.default_provider_id 指定的推理配置未启用：{id}"
                            )));
                        }
                        if !crate::assistant::gate::provider_is_chatable(&provider) {
                            return Err(validation_error(format!(
                                "设置项 chat.default_provider_id 指定的推理配置不支持对话：{id}"
                            )));
                        }
                        Some(provider.id)
                    }
                    _ => {
                        return Err(validation_error(
                            "设置项 chat.default_provider_id 必须是提供方 id 字符串或 null",
                        ));
                    }
                };
                next.chat.default_provider_id = normalized.clone();
                updates.push(("chat.default_provider_id", json!(normalized)));
            }
            "routing" | "allow_cloud_fallback" => {
                return Err(future_setting_error(&format!("chat.{key}")));
            }
            unknown => {
                return Err(validation_error(format!("未知设置项：chat.{unknown}")));
            }
        }
    }
    Ok(())
}

fn apply_embedding_patch(
    value: &Value,
    next: &mut BackendSettings,
    updates: &mut Vec<(&'static str, Value)>,
) -> Result<(), String> {
    let map = section_object("embedding", value)?;
    for (key, field_value) in map {
        match key.as_str() {
            "mode" => {
                if field_value.as_str() == Some("cloud") {
                    return Err(
                        "CONSENT_REQUIRED: 设置项 embedding.mode 不能写入 cloud，云端索引将在后续版本开放，当前不会发送任何笔记内容到网络"
                            .to_string(),
                    );
                }
                return Err(validation_error(
                    "设置项 embedding.mode 由索引服务维护，不能直接修改",
                ));
            }
            "active_profile_id" => {
                return Err(validation_error(
                    "设置项 embedding.active_profile_id 由索引服务维护，不能直接修改",
                ));
            }
            "auto_update" => {
                let enabled = field_value
                    .as_bool()
                    .ok_or_else(|| validation_error("设置项 embedding.auto_update 必须是布尔值"))?;
                next.embedding.auto_update = enabled;
                updates.push(("embedding.auto_update", json!(enabled)));
            }
            "chunk_size" => {
                let size = field_value
                    .as_i64()
                    .ok_or_else(|| validation_error("设置项 embedding.chunk_size 必须是整数"))?;
                if !(MIN_CHUNK_SIZE..=MAX_CHUNK_SIZE).contains(&size) {
                    return Err(validation_error(format!(
                        "设置项 embedding.chunk_size 必须在 {MIN_CHUNK_SIZE} 到 {MAX_CHUNK_SIZE} 之间"
                    )));
                }
                next.embedding.chunk_size = size;
                updates.push(("embedding.chunk_size", json!(size)));
            }
            "chunk_overlap" => {
                let overlap = field_value
                    .as_i64()
                    .ok_or_else(|| validation_error("设置项 embedding.chunk_overlap 必须是整数"))?;
                if overlap < 0 {
                    return Err(validation_error(
                        "设置项 embedding.chunk_overlap 不能小于 0",
                    ));
                }
                next.embedding.chunk_overlap = overlap;
                updates.push(("embedding.chunk_overlap", json!(overlap)));
            }
            unknown => {
                return Err(validation_error(format!("未知设置项：embedding.{unknown}")));
            }
        }
    }

    if next.embedding.chunk_overlap >= next.embedding.chunk_size {
        return Err(validation_error(
            "设置项 embedding.chunk_overlap 必须小于 embedding.chunk_size",
        ));
    }

    Ok(())
}

fn apply_index_patch(
    value: &Value,
    next: &mut BackendSettings,
    updates: &mut Vec<(&'static str, Value)>,
) -> Result<(), String> {
    let map = section_object("index", value)?;
    for (key, field_value) in map {
        match key.as_str() {
            "batch_size" => {
                let size = field_value
                    .as_i64()
                    .ok_or_else(|| validation_error("设置项 index.batch_size 必须是整数"))?;
                if !(MIN_BATCH_SIZE..=MAX_BATCH_SIZE).contains(&size) {
                    return Err(validation_error(format!(
                        "设置项 index.batch_size 必须在 {MIN_BATCH_SIZE} 到 {MAX_BATCH_SIZE} 之间"
                    )));
                }
                next.index.batch_size = size;
                updates.push(("index.batch_size", json!(size)));
            }
            "max_concurrency" => {
                return Err(validation_error(
                    "设置项 index.max_concurrency 在第一期固定为 1，不能修改",
                ));
            }
            unknown => {
                return Err(validation_error(format!("未知设置项：index.{unknown}")));
            }
        }
    }
    Ok(())
}

/// 仅供索引服务在切换 / 构建事务中写入服务托管键（`embedding.active_profile_id` / `embedding.mode`）。
pub(crate) fn write_managed_embedding_state(
    conn: &Connection,
    active_profile_id: Option<&str>,
    mode: &str,
) -> Result<(), String> {
    let now = now_string();
    let entries = [
        ("embedding.active_profile_id", json!(active_profile_id)),
        ("embedding.mode", json!(mode)),
    ];

    for (key, value) in entries {
        let encoded =
            serde_json::to_string(&value).map_err(|e| format!("编码设置项 {key} 失败：{e}"))?;
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, encoded, now],
        )
        .map_err(|e| format!("更新设置项 {key} 失败：{e}"))?;
    }

    Ok(())
}

/// 仅供云端绑定服务写入受管键 `retrieval.cloud_profile_id`。
pub(crate) fn write_managed_retrieval_cloud_profile(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<(), String> {
    let key = "retrieval.cloud_profile_id";
    let encoded =
        serde_json::to_string(&json!(profile_id)).map_err(|e| format!("编码设置项 {key} 失败：{e}"))?;
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, encoded, now_string()],
    )
    .map_err(|e| format!("更新设置项 {key} 失败：{e}"))?;
    Ok(())
}

fn write_setting(
    conn: &Connection,
    key: &'static str,
    value: &Value,
    updated_at: &str,
) -> Result<(), String> {
    let encoded =
        serde_json::to_string(value).map_err(|e| format!("编码设置项 {key} 失败：{e}"))?;
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, encoded, updated_at],
    )
    .map_err(|e| format!("更新设置项 {key} 失败：{e}"))?;
    Ok(())
}

/// 授权云端数据外发：由服务端写入当前 UTC 时间；保持首次授权时间不变；不自动启用云端。
pub fn grant_cloud_consent(conn: &mut Connection) -> Result<BackendSettings, String> {
    let current = get_backend_settings(conn)?;
    let consent_at = current
        .privacy
        .cloud_consent_at
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(now_string);
    let tx = conn
        .transaction()
        .map_err(|e| format!("写入云端授权失败：{e}"))?;
    let now = now_string();
    write_setting(&tx, "privacy.cloud_consent_at", &json!(consent_at), &now)?;
    tx.commit()
        .map_err(|e| format!("提交云端授权失败：{e}"))?;
    get_backend_settings(conn)
}

/// 撤销云端授权：同一事务清空授权时间并关闭云端能力开关；不删除索引与配置。
pub fn revoke_cloud_consent(conn: &mut Connection) -> Result<BackendSettings, String> {
    let tx = conn
        .transaction()
        .map_err(|e| format!("撤销云端授权失败：{e}"))?;
    let now = now_string();
    write_setting(&tx, "privacy.cloud_consent_at", &Value::Null, &now)?;
    write_setting(&tx, "chat.cloud_enabled", &json!(false), &now)?;
    tx.commit()
        .map_err(|e| format!("提交撤销云端授权失败：{e}"))?;
    get_backend_settings(conn)
}

/// 校验并原子应用局部设置补丁；任一字段非法时整体拒绝、不写入任何变更。
pub fn update_backend_settings(
    conn: &mut Connection,
    patch: &Value,
) -> Result<BackendSettings, String> {
    let patch_map = patch
        .as_object()
        .ok_or_else(|| validation_error("设置补丁必须是对象"))?;
    let mut next = get_backend_settings(conn)?;
    let previous_privacy = next.privacy.clone();
    let mut updates: Vec<(&'static str, Value)> = Vec::new();

    for (section, section_value) in patch_map {
        match section.as_str() {
            "embedding" => apply_embedding_patch(section_value, &mut next, &mut updates)?,
            "index" => apply_index_patch(section_value, &mut next, &mut updates)?,
            "retrieval" => apply_retrieval_patch(section_value, &mut next, &mut updates)?,
            "chat" => apply_chat_patch(conn, section_value, &mut next, &mut updates)?,
            "privacy" => apply_privacy_patch(conn, section_value, &mut next, &mut updates)?,
            "usage" => reject_future_section("usage", section_value, &["retention_days"])?,
            unknown => {
                return Err(validation_error(format!("未知设置分组：{unknown}")));
            }
        }
    }

    if updates.is_empty() {
        return Ok(next);
    }

    let privacy_changed = next.privacy.local_only_course_ids
        != previous_privacy.local_only_course_ids
        || next.privacy.local_only_tag_ids != previous_privacy.local_only_tag_ids;
    let now = now_string();
    let tx = conn
        .transaction()
        .map_err(|e| format!("更新后端设置失败：{e}"))?;
    for (key, value) in &updates {
        write_setting(&tx, key, value, &now)?;
    }
    if privacy_changed {
        scope::cleanup_cloud_chunks_for_privacy(&tx, &next.privacy)?;
    }
    tx.commit().map_err(|e| format!("提交后端设置失败：{e}"))?;

    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("补齐默认设置失败");
        conn
    }

    fn raw_value(conn: &Connection, key: &str) -> String {
        conn.query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .unwrap_or_else(|e| panic!("读取设置项 {key} 失败：{e}"))
    }

    fn setting_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM app_settings", [], |row| row.get(0))
            .expect("统计设置项失败")
    }

    #[test]
    fn defaults_match_spec_and_ensure_is_idempotent() {
        let conn = setup();
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(settings, BackendSettings::default());
        assert_eq!(setting_count(&conn), 18);

        let expected = [
            ("embedding.mode", "\"local\""),
            ("embedding.active_profile_id", "null"),
            ("embedding.auto_update", "true"),
            ("embedding.chunk_size", "400"),
            ("embedding.chunk_overlap", "50"),
            ("retrieval.routing", "\"local_first\""),
            ("retrieval.cloud_profile_id", "null"),
            ("chat.default_provider_id", "null"),
            ("chat.routing", "\"local_first\""),
            ("chat.allow_cloud_fallback", "false"),
            ("chat.cloud_enabled", "false"),
            ("privacy.local_only_course_ids", "[]"),
            ("privacy.local_only_tag_ids", "[]"),
            ("privacy.cloud_consent_at", "null"),
            ("index.batch_size", "16"),
            ("index.max_concurrency", "1"),
            ("usage.retention_days", "90"),
            ("trash.retention_days", "30"),
        ];
        for (key, value) in expected {
            assert_eq!(raw_value(&conn, key), value, "默认值不符合约定：{key}");
        }

        conn.execute(
            "UPDATE app_settings SET value = 'false' WHERE key = 'embedding.auto_update'",
            [],
        )
        .expect("修改已有设置失败");
        ensure_defaults(&conn).expect("重复补齐默认设置失败");

        assert_eq!(setting_count(&conn), 18);
        assert_eq!(raw_value(&conn, "embedding.auto_update"), "false");
        assert!(
            !get_backend_settings(&conn)
                .expect("读取设置失败")
                .embedding
                .auto_update
        );
    }

    #[test]
    fn partial_update_persists_writable_settings() {
        let mut conn = setup();
        let updated = update_backend_settings(
            &mut conn,
            &json!({
                "embedding": {
                    "auto_update": false,
                    "chunk_size": 600,
                    "chunk_overlap": 80
                },
                "index": { "batch_size": 32 }
            }),
        )
        .expect("更新合法设置失败");

        assert!(!updated.embedding.auto_update);
        assert_eq!(updated.embedding.chunk_size, 600);
        assert_eq!(updated.embedding.chunk_overlap, 80);
        assert_eq!(updated.index.batch_size, 32);
        // 未传字段保持不变
        assert_eq!(updated.embedding.mode, "local");
        assert_eq!(updated.index.max_concurrency, 1);

        let stored = get_backend_settings(&conn).expect("读取持久化设置失败");
        assert_eq!(stored, updated);
        assert_eq!(raw_value(&conn, "embedding.chunk_size"), "600");
        assert_eq!(raw_value(&conn, "index.batch_size"), "32");

        let empty = update_backend_settings(&mut conn, &json!({})).expect("空补丁应成功");
        assert_eq!(empty, updated);
    }

    #[test]
    fn invalid_patch_is_rejected_wholesale() {
        let mut conn = setup();
        let before = get_backend_settings(&conn).expect("读取设置失败");

        let invalid_patches = [
            json!({ "embedding": { "auto_update": false, "chunk_size": 99 } }),
            json!({ "embedding": { "auto_update": false, "chunk_size": 2001 } }),
            json!({ "embedding": { "auto_update": false, "chunk_size": 500.5 } }),
            json!({ "embedding": { "auto_update": false, "chunk_overlap": 400 } }),
            json!({ "embedding": { "auto_update": false, "chunk_size": 300, "chunk_overlap": 300 } }),
            json!({ "embedding": { "auto_update": false, "chunk_overlap": -1 } }),
            json!({ "embedding": { "auto_update": "false" } }),
            json!({ "embedding": { "auto_update": false, "unknown": true } }),
            json!({ "index": { "batch_size": 32, "batch_size_extra": 1 } }),
            json!({ "index": { "batch_size": 0 } }),
            json!({ "index": { "batch_size": 65 } }),
            json!({ "index": { "batch_size": 1.5 } }),
            json!({ "unknown_section": { "value": 1 } }),
            json!([1, 2, 3]),
        ];

        for patch in invalid_patches {
            assert!(
                update_backend_settings(&mut conn, &patch).is_err(),
                "非法补丁应被拒绝：{patch}"
            );
        }

        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败"),
            before,
            "非法补丁不应造成部分写入"
        );
        assert_eq!(raw_value(&conn, "embedding.auto_update"), "true");
        assert_eq!(raw_value(&conn, "index.batch_size"), "16");
    }

    #[test]
    fn service_managed_future_and_controlled_settings_rules() {
        let mut conn = setup();
        let before = get_backend_settings(&conn).expect("读取设置失败");

        let managed_patches = [
            (
                json!({ "embedding": { "mode": "local" } }),
                "embedding.mode",
            ),
            (
                json!({ "embedding": { "mode": "cloud" } }),
                "embedding.mode",
            ),
            (
                json!({ "embedding": { "active_profile_id": "profile-1" } }),
                "embedding.active_profile_id",
            ),
            (
                json!({ "embedding": { "active_profile_id": null } }),
                "embedding.active_profile_id",
            ),
            (
                json!({ "retrieval": { "cloud_profile_id": "profile-1" } }),
                "retrieval.cloud_profile_id",
            ),
            (
                json!({ "retrieval": { "cloud_profile_id": null } }),
                "retrieval.cloud_profile_id",
            ),
            (
                json!({ "privacy": { "cloud_consent_at": "2026-01-01T00:00:00Z" } }),
                "privacy.cloud_consent_at",
            ),
            (
                json!({ "privacy": { "cloud_consent_at": null } }),
                "privacy.cloud_consent_at",
            ),
        ];
        for (patch, key) in managed_patches {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("服务托管键应被拒绝：{patch}"));
            assert!(error.contains(key), "错误应说明托管键 {key}：{error}");
        }
        let cloud_error =
            update_backend_settings(&mut conn, &json!({ "embedding": { "mode": "cloud" } }))
                .expect_err("写入 cloud 应被拒绝");
        assert!(
            cloud_error.starts_with("CONSENT_REQUIRED: "),
            "写入 cloud 应返回 CONSENT_REQUIRED：{cloud_error}"
        );

        let future_patches = [
            json!({ "chat": { "routing": "manual" } }),
            json!({ "chat": { "allow_cloud_fallback": true } }),
            json!({ "usage": { "retention_days": 30 } }),
        ];
        for patch in future_patches {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("后续阶段设置应被拒绝：{patch}"));
            assert!(
                error.contains("后续阶段开放"),
                "应提示后续阶段开放：{error}"
            );
        }

        let fixed =
            update_backend_settings(&mut conn, &json!({ "index": { "max_concurrency": 2 } }))
                .expect_err("max_concurrency 应固定为 1");
        assert!(fixed.contains("index.max_concurrency"), "{fixed}");

        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败"),
            before,
            "被拒绝的补丁不应写入任何设置"
        );
    }

    #[test]
    fn routing_accepts_only_three_enums_and_persists() {
        let mut conn = setup();
        for routing in ["cloud_first", "hybrid", "local_first"] {
            let updated = update_backend_settings(
                &mut conn,
                &json!({ "retrieval": { "routing": routing } }),
            )
            .expect("合法路由应写入");
            assert_eq!(updated.retrieval.routing, routing);
            assert_eq!(raw_value(&conn, "retrieval.routing"), format!("\"{routing}\""));
        }
        let before = get_backend_settings(&conn).expect("读取设置失败");
        for patch in [
            json!({ "retrieval": { "routing": "manual" } }),
            json!({ "retrieval": { "routing": 1 } }),
            json!({ "retrieval": { "routing": null } }),
            json!({ "retrieval": { "routing": "hybrid", "unknown": true } }),
            json!({ "retrieval": { "routing": "hybrid", "cloud_profile_id": "p" } }),
        ] {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("非法路由应拒绝：{patch}"));
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }
        assert_eq!(get_backend_settings(&conn).expect("读取设置失败"), before);
    }

    #[test]
    fn chat_cloud_enabled_requires_consent_and_revoke_disables_cloud() {
        let mut conn = setup();
        write_managed_retrieval_cloud_profile(&conn, Some("cloud-profile")).expect("写入绑定失败");

        let error = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "cloud_enabled": true } }),
        )
        .expect_err("未授权不能启用云端");
        assert!(error.starts_with("CONSENT_REQUIRED:"), "{error}");
        assert!(!get_backend_settings(&conn).unwrap().chat.cloud_enabled);

        let off = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "cloud_enabled": false } }),
        )
        .expect("无授权关闭应允许");
        assert!(!off.chat.cloud_enabled);

        let granted = grant_cloud_consent(&mut conn).expect("授权失败");
        assert!(
            granted
                .privacy
                .cloud_consent_at
                .as_deref()
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false)
        );
        assert!(!granted.chat.cloud_enabled, "授权不应自动启用云端");

        let filled = "2026-01-01T00:00:00Z";
        conn.execute(
            "UPDATE app_settings SET value = ?1 WHERE key = 'privacy.cloud_consent_at'",
            [format!("\"{filled}\"")],
        )
        .expect("写入固定授权时间失败");
        let granted_again = grant_cloud_consent(&mut conn).expect("再次授权失败");
        assert_eq!(
            granted_again.privacy.cloud_consent_at.as_deref(),
            Some(filled),
            "重复授权应保持首次授权时间"
        );

        let enabled = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "cloud_enabled": true } }),
        )
        .expect("授权后应允许启用云端");
        assert!(enabled.chat.cloud_enabled);

        let revoked = revoke_cloud_consent(&mut conn).expect("撤销授权失败");
        assert!(revoked.privacy.cloud_consent_at.is_none());
        assert!(!revoked.chat.cloud_enabled);
        assert_eq!(
            revoked.retrieval.cloud_profile_id.as_deref(),
            Some("cloud-profile"),
            "撤销授权不应清除云端绑定"
        );
        assert_eq!(raw_value(&conn, "privacy.cloud_consent_at"), "null");
        assert_eq!(raw_value(&conn, "chat.cloud_enabled"), "false");

        let error = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "cloud_enabled": true } }),
        )
        .expect_err("撤销后不能再次启用");
        assert!(error.starts_with("CONSENT_REQUIRED:"), "{error}");

        let bad_type = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "cloud_enabled": "true" } }),
        )
        .expect_err("类型错误应拒绝");
        assert!(bad_type.starts_with("VALIDATION_FAILED:"), "{bad_type}");
    }

    fn seed_scope_fixtures(conn: &Connection) {
        conn.execute_batch(
            "INSERT INTO courses (id, name, description, created_at, updated_at) VALUES
                ('c1', '课程一', '描述一', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('c2', '课程二', '描述二', '2026-01-01T00:00:01Z', '2026-01-01T00:00:01Z');
             INSERT INTO tags (id, name) VALUES ('t1', '标签一'), ('t2', '标签二');
             INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at) VALUES
                ('p1', 'c1', NULL, '知识点一', '', '2026-01-01T00:00:02Z', '2026-01-01T00:00:02Z'),
                ('p2', 'c2', NULL, '知识点二', '', '2026-01-01T00:00:03Z', '2026-01-01T00:00:03Z');
             INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at) VALUES
                ('n1', 'p1', '笔记一', '课程一内容', '2026-01-01T00:00:04Z', '2026-01-01T00:00:04Z'),
                ('n2', 'p2', '笔记二', '课程二内容', '2026-01-01T00:00:05Z', '2026-01-01T00:00:05Z'),
                ('n3', 'p2', '笔记三', '标签一内容', '2026-01-01T00:00:06Z', '2026-01-01T00:00:06Z');
             INSERT INTO note_tags (note_id, tag_id) VALUES ('n3', 't1');",
        )
        .expect("写入范围测试数据失败");
    }

    fn create_local_profile(conn: &mut Connection) -> String {
        use crate::models::rag::CreateEmbeddingProfileInput;
        use crate::rag::profiles::create_embedding_profile;

        create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: "本地配置".to_string(),
                provider_id: None,
                model: None,
                normalize: None,
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(512),
        )
        .expect("创建本地配置失败")
        .profile
        .id
    }

    fn create_cloud_profile(conn: &mut Connection) -> String {
        use crate::models::rag::{CreateEmbeddingProfileInput, UpsertInferenceProviderInput};
        use crate::rag::profiles::create_embedding_profile;
        use crate::rag::providers::upsert_inference_provider;

        let provider = upsert_inference_provider(
            conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "openai_compatible".to_string(),
                label: "测试云端".to_string(),
                base_url: "https://example.invalid/v1".to_string(),
                model: "cloud-embed".to_string(),
                api_key_ref: Some("kgn:provider:test-dummy".to_string()),
                timeout_ms: None,
                capabilities: None,
            },
        )
        .expect("创建云端提供方失败");
        create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: "云端配置".to_string(),
                provider_id: Some(provider.id),
                model: None,
                normalize: None,
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(8),
        )
        .expect("创建云端配置失败")
        .profile
        .id
    }

    fn insert_chunk(
        conn: &Connection,
        profile_id: &str,
        id: &str,
        kind: &str,
        course_id: &str,
        note_id: Option<&str>,
        point_id: Option<&str>,
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id, knowledge_point_id,
                 course_id, chunk_index, heading, content, content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, 1, ?3, ?1, ?4, ?5, ?6, 0, '', '内容', 'hash', x'00', 2, '2026-01-01T00:00:00Z')",
            params![id, profile_id, kind, note_id, point_id, course_id],
        )
        .expect("写入索引块失败");
    }

    fn mark_ready(conn: &Connection, profile_id: &str, chunk_count: i64) {
        conn.execute(
            "UPDATE rag_index_status
             SET status = 'ready', active_generation = 1, building_generation = NULL,
                 chunk_count = ?1, last_indexed_at = '2026-01-01T00:00:00Z',
                 last_error = NULL, updated_at = '2026-01-01T00:00:00Z'
             WHERE profile_id = ?2",
            params![chunk_count, profile_id],
        )
        .expect("设置就绪状态失败");
    }

    #[test]
    fn privacy_validation_dedupes_ids_and_rejects_unknown_records() {
        let mut conn = setup();
        seed_scope_fixtures(&conn);

        let updated = update_backend_settings(
            &mut conn,
            &json!({
                "privacy": {
                    "local_only_course_ids": [" c1 ", "c1", "c2"],
                    "local_only_tag_ids": [" t1 ", "t1"]
                }
            }),
        )
        .expect("合法隐私列表应写入");
        assert_eq!(updated.privacy.local_only_course_ids, vec!["c1", "c2"]);
        assert_eq!(updated.privacy.local_only_tag_ids, vec!["t1"]);
        assert_eq!(raw_value(&conn, "privacy.local_only_course_ids"), json!(["c1", "c2"]).to_string());
        assert_eq!(raw_value(&conn, "privacy.local_only_tag_ids"), json!(["t1"]).to_string());

        let cleared = update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": [], "local_only_tag_ids": [] } }),
        )
        .expect("清空隐私列表应允许");
        assert!(cleared.privacy.local_only_course_ids.is_empty());
        assert!(cleared.privacy.local_only_tag_ids.is_empty());

        let before = get_backend_settings(&conn).expect("读取设置失败");
        let invalid_patches = [
            json!({ "privacy": { "local_only_course_ids": "c1" } }),
            json!({ "privacy": { "local_only_course_ids": [1] } }),
            json!({ "privacy": { "local_only_course_ids": ["  "] } }),
            json!({ "privacy": { "local_only_course_ids": ["missing"] } }),
            json!({ "privacy": { "local_only_tag_ids": ["missing-tag"] } }),
            json!({ "privacy": { "local_only_tag_ids": [null] } }),
            json!({ "privacy": { "local_only_course_ids": ["c1"], "unknown": [] } }),
            json!({ "privacy": { "local_only_course_ids": ["c1"] }, "index": { "batch_size": 0 } }),
        ];
        for patch in invalid_patches {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("非法隐私补丁应拒绝：{patch}"));
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
        }
        assert_eq!(get_backend_settings(&conn).expect("读取设置失败"), before);
    }

    #[test]
    fn privacy_change_cleans_cloud_chunks_marks_stale_and_keeps_local_chunks() {
        use crate::rag::scope::SCOPE_CHANGED_STALE_MESSAGE;

        let mut conn = setup();
        seed_scope_fixtures(&conn);
        let cloud_id = create_cloud_profile(&mut conn);
        insert_chunk(&conn, &cloud_id, "cc-c1", "course", "c1", None, None);
        insert_chunk(&conn, &cloud_id, "cc-n1", "note", "c1", Some("n1"), Some("p1"));
        insert_chunk(&conn, &cloud_id, "cc-n2", "note", "c2", Some("n2"), Some("p2"));
        insert_chunk(&conn, &cloud_id, "cc-n3", "note", "c2", Some("n3"), Some("p2"));
        mark_ready(&conn, &cloud_id, 4);

        let local_id = create_local_profile(&mut conn);
        insert_chunk(&conn, &local_id, "lc-c1", "course", "c1", None, None);
        mark_ready(&conn, &local_id, 1);

        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c1"] } }),
        )
        .expect("更新仅本地课程失败");

        let remaining: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT id FROM rag_chunks WHERE profile_id = ?1 ORDER BY id")
                .expect("准备查询失败");
            stmt.query_map([&cloud_id], |row| row.get(0))
                .expect("查询块失败")
                .map(|row| row.expect("读取块失败"))
                .collect()
        };
        assert_eq!(remaining, vec!["cc-n2".to_string(), "cc-n3".to_string()]);
        let (status, chunk_count, last_error, generation): (String, i64, Option<String>, i64) = conn
            .query_row(
                "SELECT status, chunk_count, last_error, active_generation
                 FROM rag_index_status WHERE profile_id = ?1",
                [&cloud_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("读取云端状态失败");
        assert_eq!(status, "stale");
        assert_eq!(chunk_count, 2);
        assert_eq!(last_error.as_deref(), Some(SCOPE_CHANGED_STALE_MESSAGE));
        assert_eq!(generation, 1);

        let local_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1",
                [&local_id],
                |row| row.get(0),
            )
            .expect("统计本地块失败");
        assert_eq!(local_chunks, 1, "本地索引不受隐私排除影响");

        update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_tag_ids": ["t1"] } }),
        )
        .expect("更新仅本地标签失败");
        let remaining: Vec<String> = {
            let mut stmt = conn
                .prepare("SELECT id FROM rag_chunks WHERE profile_id = ?1 ORDER BY id")
                .expect("准备查询失败");
            stmt.query_map([&cloud_id], |row| row.get(0))
                .expect("查询块失败")
                .map(|row| row.expect("读取块失败"))
                .collect()
        };
        assert_eq!(remaining, vec!["cc-n2".to_string()]);
        let (chunk_count, last_error): (i64, Option<String>) = conn
            .query_row(
                "SELECT chunk_count, last_error FROM rag_index_status WHERE profile_id = ?1",
                [&cloud_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取云端状态失败");
        assert_eq!(chunk_count, 1);
        assert_eq!(last_error.as_deref(), Some(SCOPE_CHANGED_STALE_MESSAGE));
    }

    #[test]
    fn privacy_change_without_cloud_profiles_only_persists() {
        let mut conn = setup();
        seed_scope_fixtures(&conn);
        let updated = update_backend_settings(
            &mut conn,
            &json!({ "privacy": { "local_only_course_ids": ["c1"] } }),
        )
        .expect("无云端配置时隐私更新应成功");
        assert_eq!(updated.privacy.local_only_course_ids, vec!["c1"]);
        assert_eq!(
            get_backend_settings(&conn).unwrap().privacy.local_only_course_ids,
            vec!["c1"]
        );
    }

    fn insert_chat_provider(conn: &Connection, kind: &str, capabilities: Value) -> String {
        use crate::models::rag::UpsertInferenceProviderInput;
        use crate::rag::providers::upsert_inference_provider;

        let is_cloud = kind == "openai_compatible";
        upsert_inference_provider(
            conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: kind.to_string(),
                label: format!("测试-{kind}"),
                base_url: if is_cloud {
                    "https://api.example.invalid/v1".to_string()
                } else {
                    "http://127.0.0.1:11434".to_string()
                },
                model: "chat-model".to_string(),
                api_key_ref: is_cloud.then(|| "kgn:provider:settings-test".to_string()),
                timeout_ms: None,
                capabilities: Some(capabilities),
            },
        )
        .expect("创建测试推理配置失败")
        .id
    }

    #[test]
    fn chat_default_provider_id_accepts_null_and_valid_providers() {
        let mut conn = setup();
        let ollama = insert_chat_provider(&conn, "ollama", json!({}));
        let updated = update_backend_settings(
            &mut conn,
            &json!({
                "embedding": { "auto_update": false },
                "chat": { "default_provider_id": format!("  {ollama}  ") }
            }),
        )
        .expect("合法默认提供方应写入");
        assert_eq!(updated.chat.default_provider_id.as_deref(), Some(ollama.as_str()));
        assert!(!updated.embedding.auto_update);
        assert_eq!(
            raw_value(&conn, "chat.default_provider_id"),
            json!(ollama).to_string()
        );
        assert_eq!(raw_value(&conn, "embedding.auto_update"), "false");

        let non_bool_chat = insert_chat_provider(&conn, "ollama", json!({ "chat": "false" }));
        let updated = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "default_provider_id": non_bool_chat } }),
        )
        .expect("非布尔 chat 能力按缺省 true，应可设为默认");
        assert_eq!(
            updated.chat.default_provider_id.as_deref(),
            Some(non_bool_chat.as_str())
        );

        let cloud = insert_chat_provider(&conn, "openai_compatible", json!({}));
        let updated = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "default_provider_id": cloud } }),
        )
        .expect("可对话的云端提供方无需先授权即可设为默认");
        assert_eq!(updated.chat.default_provider_id.as_deref(), Some(cloud.as_str()));
        assert!(!updated.chat.cloud_enabled);
        assert!(updated.privacy.cloud_consent_at.is_none());

        let cleared = update_backend_settings(
            &mut conn,
            &json!({ "chat": { "default_provider_id": null } }),
        )
        .expect("null 应清空默认提供方");
        assert!(cleared.chat.default_provider_id.is_none());
        assert_eq!(raw_value(&conn, "chat.default_provider_id"), "null");
        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败").chat.default_provider_id,
            None
        );
    }

    #[test]
    fn chat_default_provider_id_rejects_invalid_values_atomically() {
        let mut conn = setup();
        let valid = insert_chat_provider(&conn, "ollama", json!({}));
        let disabled = insert_chat_provider(&conn, "ollama", json!({}));
        conn.execute(
            "UPDATE inference_providers SET enabled = 0 WHERE id = ?1",
            [&disabled],
        )
        .expect("禁用提供方失败");
        let non_chat = insert_chat_provider(&conn, "ollama", json!({ "chat": false }));
        let before = get_backend_settings(&conn).expect("读取设置失败");

        let invalid_values = [
            json!("missing-provider"),
            json!(""),
            json!("   "),
            json!(123),
            json!(true),
            json!(["provider"]),
            json!({ "id": "provider" }),
            json!(disabled),
            json!(non_chat),
            json!(crate::rag::providers::BUILTIN_LOCAL_ONNX_ID),
        ];
        for value in invalid_values {
            let error = update_backend_settings(
                &mut conn,
                &json!({ "chat": { "default_provider_id": value } }),
            )
            .expect_err(&format!("非法默认提供方应被拒绝：{value}"));
            assert!(error.starts_with("VALIDATION_FAILED:"), "{value}: {error}");
        }
        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败"),
            before,
            "非法值不应写入默认提供方"
        );

        let atomic_patches = [
            json!({
                "embedding": { "auto_update": false },
                "chat": { "default_provider_id": "missing-provider" }
            }),
            json!({
                "chat": { "default_provider_id": valid, "routing": "manual" }
            }),
            json!({
                "chat": { "cloud_enabled": false, "default_provider_id": 5 }
            }),
            json!({
                "index": { "batch_size": 32 },
                "chat": { "default_provider_id": disabled }
            }),
        ];
        for patch in atomic_patches {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("含非法字段的补丁应整包拒绝：{patch}"));
            assert!(error.starts_with("VALIDATION_FAILED:"), "{patch}: {error}");
        }
        assert_eq!(
            get_backend_settings(&conn).expect("读取设置失败"),
            before,
            "整包拒绝时不得留下部分写入"
        );
        assert_eq!(raw_value(&conn, "embedding.auto_update"), "true");
        assert_eq!(raw_value(&conn, "index.batch_size"), "16");
        assert_eq!(raw_value(&conn, "chat.default_provider_id"), "null");

        update_backend_settings(
            &mut conn,
            &json!({ "chat": { "default_provider_id": valid } }),
        )
        .expect("写入合法默认提供方失败");
        let error = update_backend_settings(
            &mut conn,
            &json!({
                "embedding": { "auto_update": false },
                "chat": {
                    "default_provider_id": null,
                    "allow_cloud_fallback": true
                }
            }),
        )
        .expect_err("后续阶段字段应导致整包拒绝");
        assert!(error.contains("chat.allow_cloud_fallback"), "{error}");
        let after = get_backend_settings(&conn).expect("读取设置失败");
        assert_eq!(after.chat.default_provider_id.as_deref(), Some(valid.as_str()));
        assert!(after.embedding.auto_update);
    }

    #[test]
    fn chat_routing_and_allow_cloud_fallback_remain_future_settings() {
        let mut conn = setup();
        let valid = insert_chat_provider(&conn, "ollama", json!({}));
        let before = get_backend_settings(&conn).expect("读取设置失败");

        let patches = [
            (
                json!({ "chat": { "routing": "manual" } }),
                "chat.routing",
            ),
            (
                json!({ "chat": { "routing": "local_first" } }),
                "chat.routing",
            ),
            (
                json!({ "chat": { "allow_cloud_fallback": true } }),
                "chat.allow_cloud_fallback",
            ),
            (
                json!({ "chat": { "allow_cloud_fallback": false } }),
                "chat.allow_cloud_fallback",
            ),
            (
                json!({
                    "chat": { "default_provider_id": valid, "routing": "hybrid" }
                }),
                "chat.routing",
            ),
        ];
        for (patch, key) in patches {
            let error = update_backend_settings(&mut conn, &patch)
                .expect_err(&format!("后续阶段设置应被拒绝：{patch}"));
            assert!(error.starts_with("VALIDATION_FAILED:"), "{error}");
            assert!(error.contains(key), "{error}");
            assert!(error.contains("后续阶段开放"), "{error}");
        }
        assert_eq!(get_backend_settings(&conn).expect("读取设置失败"), before);
    }
}
