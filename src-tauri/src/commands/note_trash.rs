//! 笔记回收站命令（列表 / 恢复 / 彻底删除 / 清空 / 设置）。

use chrono::{DateTime, Utc};
use rusqlite::Connection;
use tauri::{AppHandle, Manager};

use crate::db::{db_error, get_connection};
use crate::models::note::Note;
use crate::models::notes::{TrashEmptyResult, TrashNoteItem, TrashSettingsView};
use crate::rag::hooks;
use crate::rag::indexer::IndexService;
use crate::text::{count_characters, excerpt};

const EXCERPT_MAX: usize = 120;

pub(crate) fn purge_expired_with_hooks(
    conn: &Connection,
    now: DateTime<Utc>,
    service: Option<&IndexService>,
) -> Result<(), String> {
    let outcome = crate::review::trash::purge_expired_trash(conn, now)?;
    if !outcome.purged_note_ids.is_empty() {
        if let Err(error) = hooks::on_notes_deleted(conn, &outcome.purged_note_ids, service) {
            eprintln!("索引钩子（清理过期笔记）失败：{error}");
        }
    }
    Ok(())
}

pub(crate) fn list_trash_notes_at(
    conn: &Connection,
    now: DateTime<Utc>,
    service: Option<&IndexService>,
) -> Result<Vec<TrashNoteItem>, String> {
    purge_expired_with_hooks(conn, now, service)?;
    let mut stmt = conn
        .prepare(
            "SELECT n.id, n.title, n.content, kp.course_id, c.name,
                    kp.id, kp.title, nt.deleted_at, nt.expire_at,
                    (SELECT COUNT(*) FROM review_cards rc
                     WHERE rc.note_id = n.id AND rc.status = 'active'),
                    (SELECT COUNT(*) FROM note_versions nv WHERE nv.note_id = n.id)
             FROM note_trash nt
             JOIN notes n ON n.id = nt.note_id
             JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
             JOIN courses c ON c.id = kp.course_id
             ORDER BY nt.deleted_at DESC, nt.rowid DESC",
        )
        .map_err(|e| db_error("读取回收站笔记", e))?;
    let rows = stmt
        .query_map([], |row| {
            let content: String = row.get(2)?;
            let expire_at: String = row.get(8)?;
            Ok(TrashNoteItem {
                note_id: row.get(0)?,
                title: row.get(1)?,
                excerpt: excerpt(&content, EXCERPT_MAX),
                course_id: row.get(3)?,
                course_name: row.get(4)?,
                knowledge_point_id: row.get(5)?,
                knowledge_point_title: row.get(6)?,
                deleted_at: row.get(7)?,
                remaining_days: crate::review::trash::remaining_days(&expire_at, now),
                expire_at,
                active_card_count: row.get(9)?,
                version_count: row.get(10)?,
            })
        })
        .map_err(|e| db_error("读取回收站笔记", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取回收站笔记", e))
}

pub(crate) fn empty_trash_with_hooks(
    conn: &Connection,
    now: DateTime<Utc>,
    service: Option<&IndexService>,
) -> Result<TrashEmptyResult, String> {
    let transaction = rusqlite::Transaction::new_unchecked(
        conn,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(|e| db_error("开始清空回收站事务", e))?;
    let expired = crate::review::trash::purge_expired_trash(&transaction, now)?;
    let mut note_ids = expired.purged_note_ids;
    let mut notes_purged = expired.notes_purged;
    let mut subtrees_purged = expired.subtrees_purged;

    let remaining_notes: Vec<String> = {
        let mut stmt = transaction
            .prepare("SELECT note_id FROM note_trash ORDER BY deleted_at ASC")
            .map_err(|e| db_error("读取回收站笔记", e))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| db_error("读取回收站笔记", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取回收站笔记", e))?
    };
    for note_id in remaining_notes {
        let removed = transaction
            .execute("DELETE FROM notes WHERE id = ?1", [&note_id])
            .map_err(|e| db_error("清空回收站笔记", e))?;
        if removed > 0 {
            notes_purged += 1;
            note_ids.push(note_id);
        }
    }

    let remaining_subtrees: i64 = transaction
        .query_row("SELECT COUNT(*) FROM trash_subtrees", [], |row| row.get(0))
        .map_err(|e| db_error("统计回收站子树", e))?;
    transaction.execute("DELETE FROM materials WHERE expire_at IS NOT NULL", [])
        .map_err(|e| db_error("清空资料回收站",e))?;
    transaction
        .execute("DELETE FROM trash_subtrees", [])
        .map_err(|e| db_error("清空回收站子树", e))?;
    subtrees_purged += remaining_subtrees;

    transaction
        .commit()
        .map_err(|e| db_error("提交清空回收站事务", e))?;

    let unique_note_ids: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        for note_id in note_ids {
            if seen.insert(note_id.clone()) {
                ids.push(note_id);
            }
        }
        ids
    };
    if !unique_note_ids.is_empty() {
        if let Err(error) = hooks::on_notes_deleted(conn, &unique_note_ids, service) {
            eprintln!("索引钩子（清空回收站）失败：{error}");
        }
    }

    Ok(TrashEmptyResult {
        notes_purged,
        subtrees_purged,
    })
}

/// 列出回收站笔记（先清理过期项）
#[tauri::command]
pub fn list_trash_notes(app: AppHandle) -> Result<Vec<TrashNoteItem>, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    list_trash_notes_at(&conn, Utc::now(), service.as_ref())
}

/// 从回收站恢复笔记
#[tauri::command]
pub fn restore_note_from_trash(app: AppHandle, note_id: String) -> Result<Note, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    crate::commands::note::restore_note_with_hooks(&conn, &note_id, service.as_ref())
}

/// 彻底删除回收站中的笔记
#[tauri::command]
pub fn purge_note_from_trash(app: AppHandle, note_id: String) -> Result<(), String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    crate::commands::note::purge_note_with_hooks(&conn, &note_id, service.as_ref())
}

/// 清空回收站中的全部笔记与子树快照
#[tauri::command]
pub fn empty_trash(app: AppHandle) -> Result<TrashEmptyResult, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    let result = empty_trash_with_hooks(&conn, Utc::now(), service.as_ref())?;
    crate::materials::collect(&conn, &crate::db::database_path(&app)?.with_file_name("materials"))?;
    Ok(result)
}

/// 读取回收站设置
#[tauri::command]
pub fn get_trash_settings(app: AppHandle) -> Result<TrashSettingsView, String> {
    let conn = get_connection(&app)?;
    crate::review::trash::get_trash_settings(&conn)
}

/// 更新回收站保留期限（仅影响后续删除）
#[tauri::command]
pub fn update_trash_settings(
    app: AppHandle,
    retention_days: i64,
) -> Result<TrashSettingsView, String> {
    let conn = get_connection(&app)?;
    crate::review::trash::update_trash_settings(&conn, retention_days, Utc::now())
}

#[allow(dead_code)]
pub(crate) fn excerpt_char_count(content: &str) -> i64 {
    count_characters(content)
}
