//! 单篇笔记历史版本：快照写入、去重、自动保存合并、裁剪与查询。

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::db_error;
use crate::models::notes::{NoteVersionDetail, NoteVersionSource, NoteVersionSummary};
use crate::review::trash::{ensure_note_active, format_utc, parse_utc};
use crate::text::count_characters;

pub const HISTORY_MAX_VERSIONS: i64 = 50;
pub const AUTO_MERGE_WINDOW_MINUTES: i64 = 10;
pub const VERSION_LABEL_MAX: usize = 40;

pub fn compute_content_hash(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 校验并规范化手动版本标签：空串返回 `None`，否则 1–40 个字符
pub fn normalize_label(label: Option<&str>) -> Result<Option<String>, String> {
    let Some(label) = label else {
        return Ok(None);
    };
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let length = trimmed.chars().count();
    if length > VERSION_LABEL_MAX {
        return Err(format!(
            "NOTE_VERSION_INVALID: 标签长度应为 1–{VERSION_LABEL_MAX} 个字符"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestSnapshot {
    pub id: String,
    pub title: String,
    pub content: String,
    pub content_hash: String,
    pub source: String,
    pub created_at: String,
}

fn load_latest_snapshot(
    conn: &Connection,
    note_id: &str,
) -> Result<Option<LatestSnapshot>, String> {
    conn.query_row(
        "SELECT id, title, content, content_hash, source, created_at
         FROM note_versions
         WHERE note_id = ?1
         ORDER BY created_at DESC, rowid DESC
         LIMIT 1",
        [note_id],
        |row| {
            Ok(LatestSnapshot {
                id: row.get(0)?,
                title: row.get(1)?,
                content: row.get(2)?,
                content_hash: row.get(3)?,
                source: row.get(4)?,
                created_at: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(|e| db_error("读取最新历史版本", e))
}

fn trim_versions(conn: &Connection, note_id: &str) -> Result<(), String> {
    let count_versions = || -> Result<i64, String> {
        conn.query_row(
            "SELECT COUNT(*) FROM note_versions WHERE note_id = ?1",
            [note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("统计历史版本", e))
    };

    loop {
        let excess = count_versions()? - HISTORY_MAX_VERSIONS;
        if excess <= 0 {
            break;
        }
        let mut ids: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id FROM note_versions
                     WHERE note_id = ?1 AND source = 'auto'
                     ORDER BY created_at ASC, rowid ASC
                     LIMIT ?2",
                )
                .map_err(|e| db_error("读取待裁剪历史版本", e))?;
            let rows = stmt
                .query_map(params![note_id, excess], |row| row.get::<_, String>(0))
                .map_err(|e| db_error("读取待裁剪历史版本", e))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| db_error("读取待裁剪历史版本", e))?
        };
        if ids.is_empty() {
            ids = {
                let mut stmt = conn
                    .prepare(
                        "SELECT id FROM note_versions
                         WHERE note_id = ?1
                         ORDER BY created_at ASC, rowid ASC
                         LIMIT ?2",
                    )
                    .map_err(|e| db_error("读取待裁剪历史版本", e))?;
                let rows = stmt
                    .query_map(params![note_id, excess], |row| row.get::<_, String>(0))
                    .map_err(|e| db_error("读取待裁剪历史版本", e))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| db_error("读取待裁剪历史版本", e))?
            };
        }
        if ids.is_empty() {
            break;
        }
        for id in ids {
            conn.execute("DELETE FROM note_versions WHERE id = ?1", [&id])
                .map_err(|e| db_error("裁剪历史版本", e))?;
        }
    }
    Ok(())
}

/// 写入变更前快照（去重 + 自动保存合并 + 裁剪）。返回实际写入的版本 ID；
/// 因内容相同或 10 分钟内自动保存合并而跳过时返回 `None`。
pub fn write_snapshot(
    conn: &Connection,
    note_id: &str,
    title: &str,
    content: &str,
    source: NoteVersionSource,
    label: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Option<String>, String> {
    let hash = compute_content_hash(content);
    let latest = load_latest_snapshot(conn, note_id)?;

    if let Some(latest) = &latest {
        if latest.title == title && latest.content_hash == hash && latest.content == content {
            return Ok(None);
        }
        if source == NoteVersionSource::Auto && latest.source == "auto" {
            if let Some(created_at) = parse_utc(&latest.created_at) {
                let elapsed = now - created_at;
                if elapsed >= Duration::minutes(-AUTO_MERGE_WINDOW_MINUTES)
                    && elapsed <= Duration::minutes(AUTO_MERGE_WINDOW_MINUTES)
                {
                    return Ok(None);
                }
            }
        }
    }

    let id = Uuid::new_v4().to_string();
    let created_at = format_utc(now);
    conn.execute(
        "INSERT INTO note_versions
            (id, note_id, title, content, content_hash, source, label, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            note_id,
            title,
            content,
            hash,
            source.as_str(),
            label,
            created_at
        ],
    )
    .map_err(|e| db_error("写入历史版本", e))?;

    trim_versions(conn, note_id)?;
    Ok(Some(id))
}

fn map_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<NoteVersionSummary> {
    let content: String = row.get(2)?;
    Ok(NoteVersionSummary {
        id: row.get(0)?,
        note_id: row.get(1)?,
        title: row.get(3)?,
        source: row.get(5)?,
        label: row.get(6)?,
        created_at: row.get(7)?,
        char_count: count_characters(&content),
        content_hash: row.get(4)?,
    })
}

pub fn list_versions(
    conn: &Connection,
    note_id: &str,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<Vec<NoteVersionSummary>, String> {
    ensure_note_active(conn, note_id)?;
    let limit = limit.unwrap_or(50).clamp(1, 100);
    let offset = offset.unwrap_or(0).max(0);
    let mut stmt = conn
        .prepare(
            "SELECT id, note_id, content, title, content_hash, source, label, created_at
             FROM note_versions
             WHERE note_id = ?1
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?2 OFFSET ?3",
        )
        .map_err(|e| db_error("读取历史版本列表", e))?;
    let rows = stmt
        .query_map(params![note_id, limit, offset], map_summary)
        .map_err(|e| db_error("读取历史版本列表", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取历史版本列表", e))
}

pub fn get_version(conn: &Connection, version_id: &str) -> Result<NoteVersionDetail, String> {
    conn.query_row(
        "SELECT id, note_id, content, title, content_hash, source, label, created_at
         FROM note_versions WHERE id = ?1",
        [version_id],
        |row| {
            let content: String = row.get(2)?;
            Ok(NoteVersionDetail {
                id: row.get(0)?,
                note_id: row.get(1)?,
                char_count: count_characters(&content),
                title: row.get(3)?,
                content_hash: row.get(4)?,
                source: row.get(5)?,
                label: row.get(6)?,
                created_at: row.get(7)?,
                content,
            })
        },
    )
    .optional()
    .map_err(|e| db_error("读取历史版本", e))?
    .ok_or_else(|| "NOTE_VERSION_NOT_FOUND: 历史版本不存在或已被清理".to_string())
}

fn load_summary(conn: &Connection, version_id: &str) -> Result<NoteVersionSummary, String> {
    conn.query_row(
        "SELECT id, note_id, content, title, content_hash, source, label, created_at
         FROM note_versions WHERE id = ?1",
        [version_id],
        map_summary,
    )
    .optional()
    .map_err(|e| db_error("读取历史版本", e))?
    .ok_or_else(|| "NOTE_VERSION_NOT_FOUND: 历史版本不存在或已被清理".to_string())
}

/// 将当前已保存笔记记为手动重要版本
pub fn create_manual_version(
    conn: &Connection,
    note_id: &str,
    label: Option<&str>,
    now: DateTime<Utc>,
) -> Result<NoteVersionSummary, String> {
    ensure_note_active(conn, note_id)?;
    let label = normalize_label(label)?;
    let (title, content): (String, String) = conn
        .query_row(
            "SELECT title, content FROM notes WHERE id = ?1",
            [note_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| db_error("读取笔记", e))?;

    let written = write_snapshot(
        conn,
        note_id,
        &title,
        &content,
        NoteVersionSource::Manual,
        label.as_deref(),
        now,
    )?;

    if let Some(id) = written {
        return load_summary(conn, &id);
    }

    let latest = load_latest_snapshot(conn, note_id)?
        .ok_or_else(|| "NOTE_VERSION_INVALID: 无法保存历史版本".to_string())?;
    load_summary(conn, &latest.id)
}

/// 只记录变化前快照并忽略结果，供保存核心复用
pub fn record_before_change(
    conn: &Connection,
    note_id: &str,
    title: &str,
    content: &str,
    source: NoteVersionSource,
    now: DateTime<Utc>,
) -> Result<Option<String>, String> {
    write_snapshot(conn, note_id, title, content, source, None, now)
}
