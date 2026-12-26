use rusqlite::{Connection, params};

use crate::rag::indexer::{IndexService, now_timestamp, refresh_chunk_count};
use crate::rag::profiles::{ProfileRecord, load_all_profile_records, load_profile_record};
use crate::rag::settings::get_backend_settings;

fn hook_error(context: &str, error: impl std::fmt::Display) -> String {
    format!("{context}失败：{error}")
}

fn upsert_dirty(
    conn: &Connection,
    profile_id: &str,
    kind: &str,
    source_id: &str,
    now: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(profile_id, source_kind, source_id)
         DO UPDATE SET created_at = excluded.created_at",
        params![profile_id, kind, source_id, now],
    )
    .map_err(|e| hook_error("写入脏源", e))?;
    Ok(())
}

fn delete_dirty(
    conn: &Connection,
    profile_id: &str,
    kind: &str,
    source_id: &str,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM rag_dirty_sources
         WHERE profile_id = ?1 AND source_kind = ?2 AND source_id = ?3",
        params![profile_id, kind, source_id],
    )
    .map_err(|e| hook_error("清理脏源", e))?;
    Ok(())
}

fn is_tracked_profile(record: &ProfileRecord) -> bool {
    matches!(
        record.status.status.as_str(),
        "ready" | "stale" | "building" | "partial" | "error"
    ) || record.status.active_generation > 0
}

fn mark_stale_if_ready(conn: &Connection, record: &ProfileRecord) -> Result<(), String> {
    if record.status.status != "ready" {
        return Ok(());
    }
    let chunk_count = compute_active_chunk_count(conn, &record.profile.id, &record.status)?;
    let now = now_timestamp();
    conn.execute(
        "UPDATE rag_index_status
         SET status = 'stale', chunk_count = ?1, updated_at = ?2
         WHERE profile_id = ?3 AND status = 'ready'",
        params![chunk_count, now, record.profile.id],
    )
    .map_err(|e| hook_error("标记索引为待更新", e))?;
    Ok(())
}

fn compute_active_chunk_count(
    conn: &Connection,
    profile_id: &str,
    status: &crate::models::rag::RagIndexStatus,
) -> Result<i64, String> {
    if status.active_generation <= 0 {
        return Ok(0);
    }
    crate::rag::indexer::count_chunks(conn, profile_id, status.active_generation)
}

fn profile_records(conn: &Connection) -> Result<Vec<ProfileRecord>, String> {
    load_all_profile_records(conn)
}

fn schedule_auto_update(
    service: Option<&IndexService>,
    profile_id: &str,
    full_scan: bool,
) -> Result<(), String> {
    let Some(service) = service else {
        return Ok(());
    };
    service
        .try_schedule_auto_incremental(profile_id, full_scan)
        .map(|_| ())
        .map_err(|e| hook_error("唤醒增量索引", e))
}

fn active_profile_if_auto(conn: &Connection) -> Result<Option<String>, String> {
    let settings = get_backend_settings(conn)?;
    if !settings.embedding.auto_update {
        return Ok(None);
    }
    let Some(active_profile_id) = settings.embedding.active_profile_id else {
        return Ok(None);
    };
    let Some(record) = load_profile_record(conn, &active_profile_id)? else {
        return Ok(None);
    };
    if record.provider_kind != "local_onnx" {
        return Ok(None);
    }
    Ok(Some(active_profile_id))
}

pub fn wake_auto_update_after_commit(
    conn: &Connection,
    service: Option<&IndexService>,
    full_scan: bool,
) -> Result<(), String> {
    let Some(profile_id) = active_profile_if_auto(conn)? else {
        return Ok(());
    };
    schedule_auto_update(service, &profile_id, full_scan)
}

fn mark_sources_dirty(
    conn: &Connection,
    records: &[ProfileRecord],
    sources: &[(&str, &str)],
    now: &str,
) -> Result<Option<String>, String> {
    let mut active_to_schedule = None;
    let active = active_profile_if_auto(conn)?;
    for record in records {
        if !is_tracked_profile(record) {
            continue;
        }
        for (kind, source_id) in sources {
            upsert_dirty(conn, &record.profile.id, kind, source_id, now)?;
        }
        mark_stale_if_ready(conn, record)?;
        if active.as_deref() == Some(record.profile.id.as_str()) {
            active_to_schedule = Some(record.profile.id.clone());
        }
    }
    Ok(active_to_schedule)
}

fn collect_descendant_ids(conn: &Connection, root_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "WITH RECURSIVE subtree(id) AS (
                SELECT id FROM knowledge_points WHERE id = ?1
                UNION ALL
                SELECT k.id FROM knowledge_points k JOIN subtree s ON k.parent_id = s.id
            )
            SELECT id FROM subtree",
        )
        .map_err(|e| hook_error("收集知识点子树", e))?;
    let rows = stmt
        .query_map([root_id], |row| row.get::<_, String>(0))
        .map_err(|e| hook_error("收集知识点子树", e))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(|e| hook_error("收集知识点子树", e))?);
    }
    Ok(ids)
}

fn collect_notes_for_points(
    conn: &Connection,
    point_ids: &[String],
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for point_id in point_ids {
        let mut stmt = conn
            .prepare(
                "SELECT id FROM notes n
                 WHERE n.knowledge_point_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
            )
            .map_err(|e| hook_error("收集知识点笔记", e))?;
        let rows = stmt
            .query_map([point_id], |row| row.get::<_, String>(0))
            .map_err(|e| hook_error("收集知识点笔记", e))?;
        for row in rows {
            notes.push(row.map_err(|e| hook_error("收集知识点笔记", e))?);
        }
    }
    notes.sort();
    notes.dedup();
    Ok(notes)
}

pub fn on_note_saved(
    conn: &Connection,
    note_id: &str,
    service: Option<&IndexService>,
) -> Result<(), String> {
    on_notes_saved(conn, &[note_id.to_string()], service)
}

/// 批量标记笔记脏源；多个笔记共用一次调度，避免重复唤醒索引。
pub fn on_notes_saved(
    conn: &Connection,
    note_ids: &[String],
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() || note_ids.is_empty() {
        return Ok(());
    }
    let now = now_timestamp();
    let dirty_sources: Vec<(&str, &str)> = note_ids
        .iter()
        .map(|id| ("note", id.as_str()))
        .collect();
    let schedule = mark_sources_dirty(conn, &records, &dirty_sources, &now)?;
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, false)?;
    }
    Ok(())
}

pub fn on_note_deleted(
    conn: &Connection,
    note_id: &str,
    service: Option<&IndexService>,
) -> Result<(), String> {
    on_notes_deleted(conn, &[note_id.to_string()], service)
}

/// 批量移除笔记脏源与索引块，并按 profile 只刷新一次状态。
pub fn on_notes_deleted(
    conn: &Connection,
    note_ids: &[String],
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() || note_ids.is_empty() {
        return Ok(());
    }
    let active = active_profile_if_auto(conn)?;
    let mut schedule = None;
    for record in &records {
        if !is_tracked_profile(record) && record.status.active_generation <= 0 {
            continue;
        }
        for note_id in note_ids {
            delete_dirty(conn, &record.profile.id, "note", note_id)?;
            conn.execute(
                "DELETE FROM rag_chunks
                 WHERE profile_id = ?1 AND source_kind = 'note' AND source_id = ?2",
                params![record.profile.id, note_id],
            )
            .map_err(|e| hook_error("清理笔记索引块", e))?;
        }
        mark_stale_if_ready(conn, record)?;
        refresh_chunk_count(
            conn,
            &record.profile.id,
            record.status.active_generation,
        )?;
        if active.as_deref() == Some(record.profile.id.as_str()) {
            schedule = Some(record.profile.id.clone());
        }
    }
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, true)?;
    }
    Ok(())
}

pub fn on_point_changed(
    conn: &Connection,
    point_id: &str,
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() {
        return Ok(());
    }
    let now = now_timestamp();
    let point_ids = collect_descendant_ids(conn, point_id)?;
    let note_ids = collect_notes_for_points(conn, &point_ids)?;
    let mut sources: Vec<(&str, &str)> = Vec::new();
    for id in &point_ids {
        sources.push(("point", id.as_str()));
    }
    for id in &note_ids {
        sources.push(("note", id.as_str()));
    }
    let schedule = mark_sources_dirty(conn, &records, &sources, &now)?;
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, false)?;
    }
    Ok(())
}

fn delete_source_chunks(
    conn: &Connection,
    profile_id: &str,
    source_kind: &str,
    source_id: &str,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM rag_chunks WHERE profile_id = ?1 AND source_kind = ?2 AND source_id = ?3",
        params![profile_id, source_kind, source_id],
    )
    .map_err(|e| hook_error("清理索引块", e))?;
    Ok(())
}

pub fn on_points_deleted(
    conn: &Connection,
    point_ids: &[String],
    note_ids: &[String],
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() {
        return Ok(());
    }
    let active = active_profile_if_auto(conn)?;
    let mut schedule = None;
    for record in &records {
        if !is_tracked_profile(record) && record.status.active_generation <= 0 {
            continue;
        }
        for id in point_ids {
            delete_dirty(conn, &record.profile.id, "point", id)?;
            delete_source_chunks(conn, &record.profile.id, "point", id)?;
        }
        for id in note_ids {
            delete_dirty(conn, &record.profile.id, "note", id)?;
            delete_source_chunks(conn, &record.profile.id, "note", id)?;
        }
        mark_stale_if_ready(conn, record)?;
        refresh_chunk_count(conn, &record.profile.id, record.status.active_generation)?;
        if active.as_deref() == Some(record.profile.id.as_str()) {
            schedule = Some(record.profile.id.clone());
        }
    }
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, true)?;
    }
    Ok(())
}

pub fn on_course_changed(
    conn: &Connection,
    course_id: &str,
    point_ids: &[String],
    note_ids: &[String],
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() {
        return Ok(());
    }
    let now = now_timestamp();
    let mut sources: Vec<(&str, &str)> = vec![("course", course_id)];
    for id in point_ids {
        sources.push(("point", id.as_str()));
    }
    for id in note_ids {
        sources.push(("note", id.as_str()));
    }
    let schedule = mark_sources_dirty(conn, &records, &sources, &now)?;
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, false)?;
    }
    Ok(())
}

pub fn on_course_deleted(
    conn: &Connection,
    course_id: &str,
    point_ids: &[String],
    note_ids: &[String],
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() {
        return Ok(());
    }
    let active = active_profile_if_auto(conn)?;
    let mut schedule = None;
    for record in &records {
        if !is_tracked_profile(record) && record.status.active_generation <= 0 {
            continue;
        }
        delete_dirty(conn, &record.profile.id, "course", course_id)?;
        delete_source_chunks(conn, &record.profile.id, "course", course_id)?;
        for id in point_ids {
            delete_dirty(conn, &record.profile.id, "point", id)?;
            delete_source_chunks(conn, &record.profile.id, "point", id)?;
        }
        for id in note_ids {
            delete_dirty(conn, &record.profile.id, "note", id)?;
            delete_source_chunks(conn, &record.profile.id, "note", id)?;
        }
        mark_stale_if_ready(conn, record)?;
        refresh_chunk_count(conn, &record.profile.id, record.status.active_generation)?;
        if active.as_deref() == Some(record.profile.id.as_str()) {
            schedule = Some(record.profile.id.clone());
        }
    }
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, true)?;
    }
    Ok(())
}

pub fn on_course_imported(
    conn: &Connection,
    service: Option<&IndexService>,
) -> Result<(), String> {
    let records = profile_records(conn)?;
    if records.is_empty() {
        return Ok(());
    }
    let now = now_timestamp();
    let active = active_profile_if_auto(conn)?;
    let mut schedule = None;
    for record in &records {
        if !is_tracked_profile(record) {
            continue;
        }
        let courses: Vec<String> = conn
            .prepare("SELECT id FROM courses")
            .map_err(|e| hook_error("读取课程列表", e))?
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| hook_error("读取课程列表", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| hook_error("读取课程列表", e))?;
        let points: Vec<String> = conn
            .prepare("SELECT id FROM knowledge_points")
            .map_err(|e| hook_error("读取知识点列表", e))?
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| hook_error("读取知识点列表", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| hook_error("读取知识点列表", e))?;
        let notes: Vec<String> = conn
            .prepare(
                "SELECT n.id FROM notes n
                 WHERE NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
            )
            .map_err(|e| hook_error("读取笔记列表", e))?
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| hook_error("读取笔记列表", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| hook_error("读取笔记列表", e))?;
        for (kind, ids) in [("course", &courses), ("point", &points), ("note", &notes)] {
            for id in ids {
                upsert_dirty(conn, &record.profile.id, kind, id, &now)?;
            }
        }
        mark_stale_if_ready(conn, record)?;
        if active.as_deref() == Some(record.profile.id.as_str()) {
            schedule = Some(record.profile.id.clone());
        }
    }
    if let Some(profile_id) = schedule {
        schedule_auto_update(service, &profile_id, true)?;
    }
    Ok(())
}
