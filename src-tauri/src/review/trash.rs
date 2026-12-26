//! 笔记回收站与子树回收站的公共规则、保留期限与过期清理。

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::Connection;

use crate::db::db_error;
use crate::models::notes::TrashSettingsView;
use crate::review::retention::TRASH;

/// 笔记活跃状态
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteState {
    Active,
    Trashed,
    Missing,
}

pub fn note_state(conn: &Connection, note_id: &str) -> Result<NoteState, String> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM notes WHERE id = ?1)",
            [note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("检查笔记是否存在", e))?;
    if !exists {
        return Ok(NoteState::Missing);
    }
    let trashed: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM note_trash WHERE note_id = ?1)",
            [note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("检查笔记回收站状态", e))?;
    Ok(if trashed {
        NoteState::Trashed
    } else {
        NoteState::Active
    })
}

pub fn note_definition_error(state: NoteState) -> String {
    match state {
        NoteState::Active => String::new(),
        NoteState::Trashed => "NOTE_TRASHED: 笔记已移入回收站，无法执行该操作".to_string(),
        NoteState::Missing => "NOTE_NOT_FOUND: 笔记不存在或已被删除".to_string(),
    }
}

/// 要求笔记存在且不在回收站
pub fn ensure_note_active(conn: &Connection, note_id: &str) -> Result<(), String> {
    let state = note_state(conn, note_id)?;
    if state == NoteState::Active {
        Ok(())
    } else {
        Err(note_definition_error(state))
    }
}

pub fn format_utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

pub fn parse_utc(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

/// 剩余天数（向上取整，已过期返回 0）
pub fn remaining_days(expire_at: &str, now: DateTime<Utc>) -> i64 {
    let Some(expire) = parse_utc(expire_at) else {
        return 0;
    };
    let seconds = (expire - now).num_seconds();
    if seconds <= 0 {
        return 0;
    }
    (seconds + 86_399) / 86_400
}

pub fn select_retention_days(conn: &Connection) -> Result<i64, String> {
    TRASH.read(conn)
}

pub fn get_trash_settings(conn: &Connection) -> Result<TrashSettingsView, String> {
    Ok(TrashSettingsView {
        retention_days: select_retention_days(conn)?,
    })
}

pub fn update_trash_settings(
    conn: &Connection,
    retention_days: i64,
    now: DateTime<Utc>,
) -> Result<TrashSettingsView, String> {
    TRASH.save(conn, retention_days, now)?;
    Ok(TrashSettingsView { retention_days })
}

/// 计算删除时间对应的到期时间
pub fn compute_expire_at(deleted_at: DateTime<Utc>, retention_days: i64) -> DateTime<Utc> {
    deleted_at + Duration::days(retention_days)
}

#[derive(Debug, Clone, Default)]
pub struct PurgeExpiredOutcome {
    pub purged_note_ids: Vec<String>,
    pub notes_purged: i64,
    pub subtrees_purged: i64,
}

/// 物理清除已过期的笔记与子树快照；供启动管线与回收站命令共用。
///
/// 不依赖 `AppHandle`，不触发索引钩子；调用方如需刷新索引可将返回的笔记 ID 交给钩子。
pub fn purge_expired_trash(
    conn: &Connection,
    now: DateTime<Utc>,
) -> Result<PurgeExpiredOutcome, String> {
    let mut outcome = PurgeExpiredOutcome::default();

    let trash_notes: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT note_id, expire_at FROM note_trash")
            .map_err(|e| db_error("读取过期回收站笔记", e))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| db_error("读取过期回收站笔记", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取过期回收站笔记", e))?
    };

    for (note_id, expire_at) in trash_notes {
        let expired = parse_utc(&expire_at)
            .map(|expire| expire <= now)
            .unwrap_or(false);
        if !expired {
            continue;
        }
        let removed = conn
            .execute("DELETE FROM notes WHERE id = ?1", [&note_id])
            .map_err(|e| db_error("清理过期回收站笔记", e))?;
        if removed > 0 {
            outcome.purged_note_ids.push(note_id);
            outcome.notes_purged += 1;
        }
    }

    let subtree_rows: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, expire_at FROM trash_subtrees")
            .map_err(|e| db_error("读取过期子树快照", e))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| db_error("读取过期子树快照", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取过期子树快照", e))?
    };

    for (batch_id, expire_at) in subtree_rows {
        let expired = parse_utc(&expire_at)
            .map(|expire| expire <= now)
            .unwrap_or(false);
        if !expired {
            continue;
        }
        let removed = conn
            .execute("DELETE FROM trash_subtrees WHERE id = ?1", [&batch_id])
            .map_err(|e| db_error("清理过期子树快照", e))?;
        if removed > 0 {
            outcome.subtrees_purged += 1;
        }
    }

    conn.execute("DELETE FROM materials WHERE julianday(expire_at)<=julianday(?1)",[format_utc(now)])
        .map_err(|e| db_error("清理过期资料",e))?;
    Ok(outcome)
}

/// 子树快照表行
#[derive(Debug, Clone)]
pub struct TrashSubtreeRow {
    pub id: String,
    pub entity_type: String,
    pub root_id: String,
    pub course_id: Option<String>,
    pub parent_id: Option<String>,
    pub root_title: String,
    pub deleted_at: String,
    pub expire_at: String,
    pub format_version: i64,
    pub snapshot_json: String,
    pub created_at: String,
}
