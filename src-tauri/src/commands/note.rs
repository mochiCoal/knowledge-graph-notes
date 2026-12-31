use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::db::{db_error, escape_like, get_connection};
use crate::models::note::{MarkdownFile, Note, NoteSummary};
use crate::models::notes::{HistoryPolicy, NoteVersionSource, RestoreNoteVersionResult};
use crate::models::review::ReviewSyncSummary;
use crate::rag::hooks;
use crate::rag::indexer::IndexService;
use crate::text::{count_characters, excerpt, truncate_chars};

/// 笔记标题最大长度（与前端输入框限制一致）
const NOTE_TITLE_MAX: usize = 200;
/// 列表摘要的最大字符数
const EXCERPT_MAX: usize = 120;
/// 允许导入的 Markdown 文件大小上限（2 MB）
const MAX_MARKDOWN_BYTES: u64 = 2 * 1024 * 1024;

const NOTE_SELECT: &str = "
SELECT id, knowledge_point_id, title, content, created_at, updated_at
FROM notes
";

/// 笔记列表 / 搜索统一使用的 SELECT 片段，额外带出所属知识点与课程。
const NOTE_SUMMARY_SELECT: &str = "
SELECT n.id, n.knowledge_point_id, n.title, n.content, n.created_at, n.updated_at,
       kp.title, kp.course_id, c.name
FROM notes n
JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
JOIN courses c ON c.id = kp.course_id
";

fn map_note(row: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get(0)?,
        knowledge_point_id: row.get(1)?,
        title: row.get(2)?,
        content: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

fn map_note_summary(row: &Row<'_>) -> rusqlite::Result<NoteSummary> {
    let content: String = row.get(3)?;

    Ok(NoteSummary {
        id: row.get(0)?,
        knowledge_point_id: row.get(1)?,
        title: row.get(2)?,
        excerpt: excerpt(&content, EXCERPT_MAX),
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        knowledge_point_title: row.get(6)?,
        course_id: row.get(7)?,
        course_name: row.get(8)?,
        character_count: count_characters(&content),
        tag_names: Vec::new(),
    })
}

fn query_summaries(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<NoteSummary>, String> {
    let mut summaries = {
        let mut stmt = conn.prepare(sql).map_err(|e| db_error("读取笔记列表", e))?;

        stmt.query_map(params, map_note_summary)
            .map_err(|e| db_error("读取笔记列表", e))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|e| db_error("读取笔记列表", e))?
    };

    attach_tag_names(conn, &mut summaries)?;
    Ok(summaries)
}

/// 为笔记摘要补充标签名称（按名称排序）
fn attach_tag_names(conn: &Connection, summaries: &mut [NoteSummary]) -> Result<(), String> {
    if summaries.is_empty() {
        return Ok(());
    }

    let ids: HashSet<String> = summaries.iter().map(|summary| summary.id.clone()).collect();

    let mut stmt = conn
        .prepare(
            "SELECT nt.note_id, t.name
             FROM note_tags nt
             INNER JOIN tags t ON t.id = nt.tag_id",
        )
        .map_err(|e| db_error("读取笔记标签", e))?;

    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| db_error("读取笔记标签", e))?;

    let mut tag_names: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let (note_id, name) = row.map_err(|e| db_error("读取笔记标签", e))?;
        if ids.contains(&note_id) {
            tag_names.entry(note_id).or_default().push(name);
        }
    }

    for summary in summaries.iter_mut() {
        let mut names = tag_names.remove(&summary.id).unwrap_or_default();
        names.sort();
        summary.tag_names = names;
    }

    Ok(())
}

/// 查询笔记摘要列表；`keyword` 与 `tag_id` 均可选，同时提供时取交集
pub(crate) fn list_summaries(
    conn: &Connection,
    keyword: Option<&str>,
    tag_id: Option<&str>,
) -> Result<Vec<NoteSummary>, String> {
    let keyword = keyword.map(str::trim).filter(|keyword| !keyword.is_empty());
    let tag_id = tag_id.map(str::trim).filter(|tag_id| !tag_id.is_empty());

    let mut clauses: Vec<String> =
        vec!["NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)".to_string()];
    let mut values: Vec<String> = Vec::new();

    if let Some(keyword) = keyword {
        let index = values.len() + 1;
        clauses.push(format!(
            "(n.title LIKE ?{index} ESCAPE '\\' OR n.content LIKE ?{index} ESCAPE '\\')"
        ));
        values.push(format!("%{}%", escape_like(keyword)));
    }

    if let Some(tag_id) = tag_id {
        let index = values.len() + 1;
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM note_tags nt WHERE nt.note_id = n.id AND nt.tag_id = ?{index})"
        ));
        values.push(tag_id.to_string());
    }

    let where_sql = format!("WHERE {}", clauses.join(" AND "));

    // 标题命中的笔记排在内容命中之前
    let order_sql = if keyword.is_some() {
        "ORDER BY CASE WHEN n.title LIKE ?1 ESCAPE '\\' THEN 0 ELSE 1 END, n.updated_at DESC"
    } else {
        "ORDER BY n.updated_at DESC"
    };

    let sql = format!("{NOTE_SUMMARY_SELECT} {where_sql} {order_sql}");

    query_summaries(
        conn,
        &sql,
        rusqlite::params_from_iter(values.iter().map(String::as_str)),
    )
}

fn point_title(conn: &Connection, knowledge_point_id: &str) -> Result<String, String> {
    conn.query_row(
        "SELECT title FROM knowledge_points WHERE id = ?1",
        [knowledge_point_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| db_error("读取知识点", e))?
    .ok_or_else(|| "知识点不存在，无法保存笔记".to_string())
}

pub(crate) fn find_note(conn: &Connection, note_id: &str) -> Result<Option<Note>, String> {
    let sql = format!("{NOTE_SELECT} WHERE id = ?1");
    conn.query_row(&sql, [note_id], map_note)
        .optional()
        .map_err(|e| db_error("读取笔记", e))
}

/// 读取未入回收站的笔记；回收站中的笔记视为不存在
pub(crate) fn find_active_note(conn: &Connection, note_id: &str) -> Result<Option<Note>, String> {
    let sql = format!(
        "{NOTE_SELECT} WHERE id = ?1
         AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)"
    );
    conn.query_row(&sql, [note_id], map_note)
        .optional()
        .map_err(|e| db_error("读取笔记", e))
}

fn load_note(conn: &Connection, note_id: &str) -> Result<Note, String> {
    find_note(conn, note_id)?.ok_or_else(|| "笔记不存在或已被删除，请刷新后重试".to_string())
}

/// 读取知识点下最新一篇笔记（`updated_at DESC, rowid DESC` 稳定排序）
pub(crate) fn find_latest_note_by_point(
    conn: &Connection,
    knowledge_point_id: &str,
) -> Result<Option<Note>, String> {
    let sql = format!(
        "{NOTE_SELECT} WHERE knowledge_point_id = ?1
         AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)
         ORDER BY updated_at DESC, rowid DESC
         LIMIT 1"
    );
    conn.query_row(&sql, [knowledge_point_id], map_note)
        .optional()
        .map_err(|e| db_error("读取笔记", e))
}

/// 导出 Markdown 时的文件内容：正文没有一级标题时自动补上笔记标题
fn compose_markdown(note: &Note) -> String {
    let content = note.content.as_str();
    let starts_with_heading = content
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim_start().starts_with("# "))
        .unwrap_or(false);

    if starts_with_heading {
        format!("{}\n", content.trim_end())
    } else if content.trim().is_empty() {
        format!("# {}\n", note.title)
    } else {
        format!("# {}\n\n{}\n", note.title, content.trim_end())
    }
}

fn write_markdown(note: &Note, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err("目标文件夹不存在，请重新选择保存位置".into());
    }

    std::fs::write(path, compose_markdown(note)).map_err(|e| format!("写入 Markdown 文件失败：{e}"))
}

/// 读取并解析 Markdown 文件：首行一级标题作为笔记标题，其余内容作为正文
fn read_markdown(path: &Path) -> Result<MarkdownFile, String> {
    let metadata = std::fs::metadata(path).map_err(|e| format!("读取文件失败：{e}"))?;
    if !metadata.is_file() {
        return Err("请选择一个 Markdown 文件".into());
    }
    if metadata.len() > MAX_MARKDOWN_BYTES {
        return Err(format!(
            "文件过大（超过 {} MB），请选择更小的 Markdown 文件",
            MAX_MARKDOWN_BYTES / 1024 / 1024
        ));
    }

    let bytes = std::fs::read(path).map_err(|e| format!("读取文件失败：{e}"))?;
    let text =
        String::from_utf8(bytes).map_err(|_| "文件不是有效的 UTF-8 文本，无法导入".to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("未命名.md")
        .to_string();
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("未命名");

    let mut lines: Vec<&str> = text.lines().collect();
    let mut title = truncate_chars(stem, NOTE_TITLE_MAX);

    // 首个非空行若是一级标题，则提取为标题并从正文中移除，避免标题重复
    if let Some(index) = lines.iter().position(|line| !line.trim().is_empty()) {
        let candidate = lines[index].trim();
        if let Some(rest) = candidate.strip_prefix("# ") {
            let heading = rest.trim();
            if !heading.is_empty() {
                title = truncate_chars(heading, NOTE_TITLE_MAX);
                lines.drain(..=index);
            }
        }
    }

    while lines
        .first()
        .map(|line| line.trim().is_empty())
        .unwrap_or(false)
    {
        lines.remove(0);
    }

    let content = lines.join("\n");

    Ok(MarkdownFile {
        file_name,
        title,
        character_count: count_characters(&content),
        content,
    })
}

fn ensure_markdown_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("md")
    } else {
        path
    }
}

/// 未指定笔记时沿用最近编辑顺序。指定笔记时必须同时匹配知识点。
#[tauri::command]
pub fn get_note(
    app: AppHandle,
    knowledge_point_id: String,
    note_id: Option<String>,
) -> Result<Option<Note>, String> {
    let conn = get_connection(&app)?;
    resolve_point_note(&conn, &knowledge_point_id, note_id.as_deref())
}

pub(crate) fn resolve_point_note(
    conn: &Connection,
    knowledge_point_id: &str,
    note_id: Option<&str>,
) -> Result<Option<Note>, String> {
    if let Some(id) = note_id {
        let note = find_active_note(conn, id)?
            .ok_or_else(|| "来源笔记已失效或已被删除，请刷新后重试".to_string())?;
        if note.knowledge_point_id != knowledge_point_id {
            return Err("笔记与知识点不匹配，请刷新后重试".into());
        }
        return Ok(Some(note));
    }
    find_latest_note_by_point(conn, knowledge_point_id)
}

/// 跳转前只读取当前知识点的标题列表，避免扫描整个笔记库的正文。
#[tauri::command]
pub fn list_point_notes(
    app: AppHandle,
    knowledge_point_id: String,
) -> Result<Vec<(String, String)>, String> {
    let conn = get_connection(&app)?;
    point_note_titles(&conn, &knowledge_point_id)
}

pub(crate) fn point_note_titles(
    conn: &Connection,
    knowledge_point_id: &str,
) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, title FROM notes
             WHERE knowledge_point_id = ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)
             ORDER BY updated_at DESC, rowid DESC",
        )
        .map_err(|e| db_error("读取直属笔记", e))?;
    stmt.query_map([knowledge_point_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|e| db_error("读取直属笔记", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| db_error("读取直属笔记", e))
}

/// 保存笔记所需的入参
pub(crate) struct SaveNotePayload {
    pub note_id: Option<String>,
    pub knowledge_point_id: String,
    pub title: String,
    pub content: String,
}

/// 历史策略对应的快照来源
fn history_source(policy: HistoryPolicy) -> Option<NoteVersionSource> {
    match policy {
        HistoryPolicy::Auto => Some(NoteVersionSource::Auto),
        HistoryPolicy::Forced(source) => Some(source),
        HistoryPolicy::None => None,
    }
}

/// 在调用方已开启的事务中保存笔记并同步复习卡片（不开启 / 提交事务、不触发索引钩子）。
pub(crate) fn save_note_with_summary_in_transaction(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
    history_policy: HistoryPolicy,
) -> Result<(Note, ReviewSyncSummary), String> {
    write_note(conn, payload, now, WriteMode::Save(history_policy))
}

enum WriteMode {
    Save(HistoryPolicy),
    Insert(Option<String>),
    StudyAppend,
}

/// 与编辑器的隐式保存区分，即便目标知识点已有笔记也必须分配新 ID。
pub(crate) fn insert_note_in_transaction(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(Note, ReviewSyncSummary), String> {
    if payload.note_id.is_some() {
        return Err("新建笔记不能指定已有笔记".into());
    }
    write_note(conn, payload, now, WriteMode::Insert(None))
}

/// 资料学习只能追加到指定笔记，不能改标题、已有正文或卡片。
pub(crate) fn append_study_note_in_transaction(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(Note, ReviewSyncSummary), String> {
    write_note(conn, payload, now, WriteMode::StudyAppend)
}

fn write_note(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
    mode: WriteMode,
) -> Result<(Note, ReviewSyncSummary), String> {
    let SaveNotePayload {
        note_id,
        knowledge_point_id,
        title,
        content,
    } = payload;
    let now_text = crate::review::trash::format_utc(now);

    let default_title = point_title(conn, &knowledge_point_id)?;
    let mut note_title = title.trim().to_string();
    if note_title.is_empty() {
        note_title = default_title;
    }
    if note_title.chars().count() > NOTE_TITLE_MAX {
        return Err(format!("笔记标题不能超过 {NOTE_TITLE_MAX} 个字符"));
    }

    let existing: Option<Note> = if let Some(existing_id) = note_id.as_deref() {
        match crate::review::trash::note_state(conn, existing_id)? {
            crate::review::trash::NoteState::Missing => {
                return Err("NOTE_NOT_FOUND: 笔记不存在或已被删除，请刷新后重试".into());
            }
            crate::review::trash::NoteState::Trashed => {
                return Err("NOTE_TRASHED: 笔记已移入回收站，请先恢复后再保存".into());
            }
            crate::review::trash::NoteState::Active => find_note(conn, existing_id)?,
        }
    } else if matches!(mode, WriteMode::Save(_)) {
        // 未提供 note_id 时，优先复用该知识点已有的活跃笔记，避免重复创建
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM notes
                 WHERE knowledge_point_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = notes.id)
                 ORDER BY updated_at DESC, rowid DESC
                 LIMIT 1",
                [&knowledge_point_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| db_error("读取笔记", e))?;
        match existing_id {
            Some(id) => find_note(conn, &id)?,
            None => None,
        }
    } else {
        None
    };

    if existing
        .as_ref()
        .is_some_and(|old| old.knowledge_point_id != knowledge_point_id)
    {
        return Err("NOTE_POINT_MISMATCH: 目标笔记不属于此知识点".into());
    }
    let append = matches!(mode, WriteMode::StudyAppend);
    let mut allocated = None;
    let history_policy = match mode {
        WriteMode::Save(policy) => policy,
        WriteMode::Insert(id) => {
            allocated = id;
            HistoryPolicy::None
        }
        WriteMode::StudyAppend => {
            let old = existing.as_ref().ok_or("请选择要追加的笔记")?;
            if old.knowledge_point_id != knowledge_point_id
                || old.title != title
                || !content.starts_with(&old.content)
                || content == old.content
            {
                return Err("目标笔记已变化，请重新预览".into());
            }
            // 保留存量笔记标题中的空白。仅对本次追加做卡片增量校验，
            // 避免全量重建时重新激活或清理原本已失效的卡片。
            note_title = old.title.clone();
            crate::review::sync::check_unchanged_cards(&old.content, &content)?;
            HistoryPolicy::Forced(NoteVersionSource::AiUpdate)
        }
    };
    if let Some(old_note) = &existing {
        if let Some(source) = history_source(history_policy) {
            crate::review::history::write_snapshot(
                conn,
                &old_note.id,
                &old_note.title,
                &old_note.content,
                source,
                None,
                now,
            )?;
        }
    }

    let note = if let Some(old_note) = existing {
        conn.execute(
            "UPDATE notes
             SET title = ?1, content = ?2, updated_at = ?3
             WHERE id = ?4",
            params![note_title, content, now_text, old_note.id],
        )
        .map_err(|e| db_error("保存笔记", e))?;
        load_note(conn, &old_note.id)?
    } else {
        let note = Note {
            id: allocated.unwrap_or_else(|| Uuid::new_v4().to_string()),
            knowledge_point_id,
            title: note_title,
            content,
            created_at: now_text.clone(),
            updated_at: now_text,
        };
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                note.id,
                note.knowledge_point_id,
                note.title,
                note.content,
                note.created_at,
                note.updated_at
            ],
        )
        .map_err(|e| db_error("创建笔记", e))?;
        note
    };

    let sync = if append {
        ReviewSyncSummary {
            notes_scanned: 1,
            ..Default::default()
        }
    } else {
        crate::review::sync::sync_note_cards(conn, &note.id, &note.content, now)?
    };
    Ok((note, sync))
}

pub(crate) fn save_note_in_transaction_with_history(
    conn: &Connection,
    note_id: Option<String>,
    knowledge_point_id: String,
    title: String,
    content: String,
    now: chrono::DateTime<chrono::Utc>,
    history_policy: HistoryPolicy,
) -> Result<(Note, ReviewSyncSummary), String> {
    save_note_with_summary_in_transaction(
        conn,
        SaveNotePayload {
            note_id,
            knowledge_point_id,
            title,
            content,
        },
        now,
        history_policy,
    )
}

#[cfg(test)]
pub(crate) fn save_note_with_history_and_hooks(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
    history_policy: HistoryPolicy,
    service: Option<&IndexService>,
) -> Result<(Note, ReviewSyncSummary), String> {
    commit_save(conn, payload, now, history_policy, None, service)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotePreview {
    updated_at: String,
    title: String,
    content: String,
    append: bool,
}

fn guarded_save(
    conn: &Connection,
    payload: SaveNotePayload,
    policy: HistoryPolicy,
    expected: Option<NotePreview>,
    service: Option<&IndexService>,
) -> Result<Note, String> {
    commit_save(conn, payload, chrono::Utc::now(), policy, expected, service).map(|r| r.0)
}

fn commit_save(
    conn: &Connection,
    payload: SaveNotePayload,
    now: chrono::DateTime<chrono::Utc>,
    history_policy: HistoryPolicy,
    expected: Option<NotePreview>,
    service: Option<&IndexService>,
) -> Result<(Note, ReviewSyncSummary), String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始保存笔记事务", e))?;
    if let Some(preview) = expected {
        let stale = "NOTE_STALE: 目标笔记已变化，请重新预览";
        let id = payload.note_id.as_deref().ok_or(stale)?;
        let old = find_active_note(&transaction, id)?.ok_or(stale)?;
        if old.knowledge_point_id != payload.knowledge_point_id
            || old.updated_at != preview.updated_at
            || old.title != preview.title
            || old.content != preview.content
            || (preview.append
                && (payload.title != old.title
                    || !payload.content.starts_with(&old.content)
                    || payload.content == old.content))
        {
            return Err(stale.into());
        }
    }
    let result = save_note_with_summary_in_transaction(&transaction, payload, now, history_policy)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交保存笔记事务", e))?;

    if let Err(error) = hooks::on_note_saved(conn, &result.0.id, service) {
        eprintln!("索引钩子（保存笔记）失败：{error}");
    }

    Ok(result)
}

#[cfg(test)]
pub(crate) fn save_note_with_hooks(
    conn: &Connection,
    note_id: Option<String>,
    knowledge_point_id: String,
    title: String,
    content: String,
    service: Option<&IndexService>,
) -> Result<Note, String> {
    let (note, _) = save_note_with_history_and_hooks(
        conn,
        SaveNotePayload {
            note_id,
            knowledge_point_id,
            title,
            content,
        },
        chrono::Utc::now(),
        HistoryPolicy::Auto,
        service,
    )?;
    Ok(note)
}

pub(crate) fn history_policy_for_save_reason(
    save_reason: Option<&str>,
) -> Result<HistoryPolicy, String> {
    match save_reason {
        None | Some("auto") => Ok(HistoryPolicy::Auto),
        Some("import") => Ok(HistoryPolicy::Forced(NoteVersionSource::ImportOverwrite)),
        Some(_) => Err("NOTE_SAVE_REASON_INVALID: saveReason 仅支持 auto 或 import".into()),
    }
}

#[derive(serde::Serialize)]
#[serde(tag = "status", content = "note", rename_all = "camelCase")]
pub enum CreationState {
    Missing,
    Invalid,
    Saved(Note),
}

fn check_creation(conn: &Connection, point: &str, id: &str) -> Result<CreationState, String> {
    let uuid = Uuid::parse_str(id).map_err(|_| "NOTE_CREATE_INVALID: 创建标识无效")?;
    if uuid.to_string() != id || uuid.as_bytes()[6] >> 4 != 4 || uuid.as_bytes()[8] >> 6 != 2 {
        return Err("NOTE_CREATE_INVALID: 需要 UUID v4".into());
    }
    if !conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM knowledge_points WHERE id=?1)",
            [point],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|e| db_error("核对知识点", e))?
    {
        return Ok(CreationState::Invalid);
    }
    use crate::review::trash::{NoteState, note_state};
    match note_state(conn, id)? {
        NoteState::Missing => Ok(CreationState::Missing),
        NoteState::Trashed => Ok(CreationState::Invalid),
        NoteState::Active => {
            let note = load_note(conn, id)?;
            if note.knowledge_point_id == point {
                Ok(CreationState::Saved(note))
            } else {
                Ok(CreationState::Invalid)
            }
        }
    }
}

#[tauri::command]
pub fn check_note_creation(
    app: AppHandle,
    knowledge_point_id: String,
    create_id: String,
) -> Result<CreationState, String> {
    let conn = get_connection(&app)?;
    let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Deferred)
        .map_err(|e| db_error("核对笔记", e))?;
    check_creation(&tx, &knowledge_point_id, &create_id)
}

fn create_unique(
    conn: &Connection,
    id: &str,
    mut payload: SaveNotePayload,
    service: Option<&IndexService>,
) -> Result<Note, String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始新建笔记", e))?;
    if payload.note_id.is_some() {
        return Err("NOTE_CREATE_INVALID: 新建不能携带原笔记标识".into());
    }
    let state = check_creation(&tx, &payload.knowledge_point_id, id)?;
    if payload.title.trim().is_empty() && !matches!(state, CreationState::Invalid) {
        payload.title = point_title(&tx, &payload.knowledge_point_id)?;
    }
    match state {
        CreationState::Saved(note)
            if note.title == payload.title.trim() && note.content == payload.content =>
        {
            return Ok(note);
        }
        CreationState::Missing => (),
        _ => return Err("NOTE_CREATE_CONFLICT: 创建标识冲突或目标已失效，请核对本机草稿".into()),
    }
    let (note, _) = write_note(
        &tx,
        payload,
        chrono::Utc::now(),
        WriteMode::Insert(Some(id.into())),
    )
    .map_err(|e| format!("NOTE_CREATE_ROLLED_BACK: {e}"))?;
    tx.commit().map_err(|e| db_error("提交新建笔记", e))?;
    if let Err(error) = hooks::on_note_saved(conn, &note.id, service) {
        eprintln!("索引钩子（新建笔记）失败：{error}");
    }
    Ok(note)
}

#[tauri::command]
pub fn create_independent_note(
    app: AppHandle,
    knowledge_point_id: String,
    create_id: String,
    title: String,
    content: String,
) -> Result<Note, String> {
    let conn = get_connection(&app)?;
    let service = app.try_state::<IndexService>();
    create_unique(
        &conn,
        &create_id,
        SaveNotePayload {
            note_id: None,
            knowledge_point_id,
            title,
            content,
        },
        service.as_deref(),
    )
}

/// 保存笔记：note_id 为空时新建（若该知识点已有活跃笔记则复用最近一条）
#[tauri::command]
pub fn save_note(
    app: AppHandle,
    note_id: Option<String>,
    knowledge_point_id: String,
    title: String,
    content: String,
    save_reason: Option<String>,
    expected: Option<NotePreview>,
) -> Result<Note, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    let history_policy = history_policy_for_save_reason(save_reason.as_deref())?;
    guarded_save(
        &conn,
        SaveNotePayload {
            note_id,
            knowledge_point_id,
            title,
            content,
        },
        history_policy,
        expected,
        service.as_ref(),
    )
}

/// 在事务内将笔记移入回收站；返回是否新移入（已入回收站幂等返回 false）
pub(crate) fn trash_note_at_in_transaction(
    conn: &Connection,
    note_id: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<bool, String> {
    match crate::review::trash::note_state(conn, note_id)? {
        crate::review::trash::NoteState::Missing => {
            return Err("NOTE_NOT_FOUND: 笔记不存在或已被删除".into());
        }
        crate::review::trash::NoteState::Trashed => return Ok(false),
        crate::review::trash::NoteState::Active => {}
    }
    let retention_days = crate::review::trash::select_retention_days(conn)?;
    let deleted_at = crate::review::trash::format_utc(now);
    let expire_at = crate::review::trash::format_utc(crate::review::trash::compute_expire_at(
        now,
        retention_days,
    ));
    conn.execute(
        "INSERT INTO note_trash (note_id, deleted_at, expire_at) VALUES (?1, ?2, ?3)",
        params![note_id, deleted_at, expire_at],
    )
    .map_err(|e| db_error("移入回收站", e))?;
    Ok(true)
}

pub(crate) fn delete_note_with_hooks(
    conn: &Connection,
    note_id: &str,
    service: Option<&IndexService>,
) -> Result<(), String> {
    delete_note_at_with_hooks(conn, note_id, chrono::Utc::now(), service)
}

pub(crate) fn delete_note_at_with_hooks(
    conn: &Connection,
    note_id: &str,
    now: chrono::DateTime<chrono::Utc>,
    service: Option<&IndexService>,
) -> Result<(), String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始移入回收站事务", e))?;
    let newly_trashed = trash_note_at_in_transaction(&transaction, note_id, now)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交移入回收站事务", e))?;
    if newly_trashed && let Err(error) = hooks::on_note_deleted(conn, note_id, service) {
        eprintln!("索引钩子（删除笔记）失败：{error}");
    }
    Ok(())
}

/// 删除笔记（移入回收站）
#[tauri::command]
pub fn delete_note(app: AppHandle, note_id: String) -> Result<(), String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    delete_note_with_hooks(&conn, &note_id, service.as_ref())
}

/// 从回收站恢复笔记（不重新同步卡片）
pub(crate) fn restore_note_with_hooks(
    conn: &Connection,
    note_id: &str,
    service: Option<&IndexService>,
) -> Result<Note, String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始恢复笔记事务", e))?;
    let trashed: bool = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM note_trash WHERE note_id = ?1)",
            [note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("检查回收站条目", e))?;
    if !trashed {
        return Err("TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已被清理".into());
    }
    transaction
        .execute("DELETE FROM note_trash WHERE note_id = ?1", [note_id])
        .map_err(|e| db_error("恢复回收站笔记", e))?;
    let note = load_note(&transaction, note_id)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交恢复笔记事务", e))?;
    if let Err(error) = hooks::on_note_saved(conn, note_id, service) {
        eprintln!("索引钩子（恢复笔记）失败：{error}");
    }
    Ok(note)
}

/// 彻底删除回收站中的笔记（物理删除并级联清理）
pub(crate) fn purge_note_with_hooks(
    conn: &Connection,
    note_id: &str,
    service: Option<&IndexService>,
) -> Result<(), String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始彻底删除事务", e))?;
    let trashed: bool = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM note_trash WHERE note_id = ?1)",
            [note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("检查回收站条目", e))?;
    if !trashed {
        return Err("TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已被清理".into());
    }
    transaction
        .execute("DELETE FROM notes WHERE id = ?1", [note_id])
        .map_err(|e| db_error("彻底删除笔记", e))?;
    transaction
        .commit()
        .map_err(|e| db_error("提交彻底删除事务", e))?;
    if let Err(error) = hooks::on_note_deleted(conn, note_id, service) {
        eprintln!("索引钩子（彻底删除笔记）失败：{error}");
    }
    Ok(())
}

/// 恢复指定笔记版本：先写 `pre_restore` 快照，再走保存核心同步卡片
pub(crate) fn restore_note_version_with_hooks(
    conn: &Connection,
    note_id: &str,
    version_id: &str,
    now: chrono::DateTime<chrono::Utc>,
    service: Option<&IndexService>,
) -> Result<RestoreNoteVersionResult, String> {
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始恢复版本事务", e))?;
    crate::review::trash::ensure_note_active(&transaction, note_id)?;
    let detail = crate::review::history::get_version(&transaction, version_id)?;
    if detail.note_id != note_id {
        return Err("NOTE_VERSION_NOT_FOUND: 历史版本不存在或不属于当前笔记".into());
    }
    let current = load_note(&transaction, note_id)?;
    let pre_restore_version_id = crate::review::history::write_snapshot(
        &transaction,
        note_id,
        &current.title,
        &current.content,
        NoteVersionSource::PreRestore,
        None,
        now,
    )?;
    let (note, sync) = save_note_in_transaction_with_history(
        &transaction,
        Some(note_id.to_string()),
        current.knowledge_point_id.clone(),
        detail.title,
        detail.content,
        now,
        HistoryPolicy::None,
    )?;
    transaction
        .commit()
        .map_err(|e| db_error("提交恢复版本事务", e))?;
    if let Err(error) = hooks::on_note_saved(conn, &note.id, service) {
        eprintln!("索引钩子（恢复版本）失败：{error}");
    }
    Ok(RestoreNoteVersionResult {
        note,
        sync,
        pre_restore_version_id,
    })
}

/// 查询全部笔记（笔记库列表，按更新时间倒序，可按标签筛选）
#[tauri::command]
pub fn list_notes(app: AppHandle, tag_id: Option<String>) -> Result<Vec<NoteSummary>, String> {
    let conn = get_connection(&app)?;
    list_summaries(&conn, None, tag_id.as_deref())
}

/// 按关键字搜索笔记标题与正文（空关键字等价于查询全部，可按标签筛选）
#[tauri::command]
pub fn search_notes(
    app: AppHandle,
    keyword: String,
    tag_id: Option<String>,
) -> Result<Vec<NoteSummary>, String> {
    let conn = get_connection(&app)?;
    list_summaries(&conn, Some(&keyword), tag_id.as_deref())
}

pub(crate) fn ensure_note_exportable(conn: &Connection, note_id: &str) -> Result<(), String> {
    match crate::review::trash::note_state(conn, note_id)? {
        crate::review::trash::NoteState::Missing => {
            Err("NOTE_NOT_FOUND: 笔记不存在或已被删除".into())
        }
        crate::review::trash::NoteState::Trashed => {
            Err("NOTE_TRASHED: 笔记已移入回收站，请恢复后再导出".into())
        }
        crate::review::trash::NoteState::Active => Ok(()),
    }
}

/// 把笔记导出为 Markdown 文件，返回实际写入的路径
#[tauri::command]
pub fn export_note_markdown(
    app: AppHandle,
    note_id: String,
    file_path: String,
) -> Result<String, String> {
    let conn = get_connection(&app)?;
    ensure_note_exportable(&conn, &note_id)?;
    let note = load_note(&conn, &note_id)?;
    let path = ensure_markdown_extension(PathBuf::from(&file_path));

    crate::note_images::export_markdown(&crate::db::database_path(&app)?, &path, &note.content)?;
    write_markdown(&note, &path)?;

    Ok(path.to_string_lossy().into_owned())
}

/// 读取本地 Markdown 文件（导入前预览，标题取首行一级标题或文件名）
#[tauri::command]
pub fn read_markdown_file(file_path: String) -> Result<MarkdownFile, String> {
    read_markdown(Path::new(&file_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("note_workspace_tests.rs");

    fn test_connection() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行数据库迁移失败");
        conn
    }

    #[test]
    fn point_titles_and_exact_note_respect_scope_and_recency() {
        let conn = test_connection();
        seed(&conn);
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('extra', 'kp1', '同一知识点', '', '2026-06-01', '2026-06-01')",
            [],
        )
        .unwrap();
        let list = point_note_titles(&conn, "kp1").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].0, "extra");
        assert_eq!(list[1].0, "n1");
        assert_eq!(
            resolve_point_note(&conn, "kp1", None).unwrap().unwrap().id,
            "extra"
        );
        let exact = resolve_point_note(&conn, "kp1", Some("n1"))
            .unwrap()
            .unwrap();
        assert_eq!(exact.id, "n1");
        assert_eq!(
            resolve_point_note(&conn, "kp1", Some("n2")).unwrap_err(),
            "笔记与知识点不匹配，请刷新后重试"
        );
        assert_eq!(
            resolve_point_note(&conn, "kp1", Some("missing")).unwrap_err(),
            "来源笔记已失效或已被删除，请刷新后重试"
        );
    }

    #[test]
    fn study_insert_never_reuses_the_editors_latest_note() {
        use crate::test_support::*;
        let db = open_fixture_db();
        let c = db.open_connection().unwrap();
        let original = find_latest_note_by_point(&c, FIXTURE_KP_LINKED)
            .unwrap()
            .unwrap();
        let payload = || SaveNotePayload {
            note_id: None,
            knowledge_point_id: FIXTURE_KP_LINKED.into(),
            title: "独立笔记".into(),
            content: "学习结果".into(),
        };
        let legacy = save_note_with_summary_in_transaction(
            &c,
            payload(),
            fixture_now(),
            HistoryPolicy::Auto,
        )
        .unwrap()
        .0;
        assert_eq!(legacy.id, original.id);
        let created = insert_note_in_transaction(&c, payload(), fixture_now())
            .unwrap()
            .0;
        assert_ne!(created.id, legacy.id);
        assert_eq!(
            find_active_note(&c, &legacy.id).unwrap().unwrap().content,
            legacy.content
        );
    }

    fn seed(conn: &Connection) {
        conn.execute(
            "INSERT INTO courses (id, name, description, created_at, updated_at)
             VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("插入课程失败");
        conn.execute(
            "INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES ('kp1', 'c1', NULL, '链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("插入知识点失败");
        conn.execute(
            "INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES ('kp2', 'c1', NULL, '排序算法', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("插入知识点失败");

        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n1', 'kp1', '链表笔记', '# 链表\n\n**单链表** 插入 O(1)。\n- 双向链表', '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z')",
            [],
        )
        .expect("插入笔记失败");
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp2', '快速排序', '分治思想，平均 O(n log n)。', '2026-01-01T00:00:00Z', '2026-01-03T00:00:00Z')",
            [],
        )
        .expect("插入笔记失败");
    }

    #[test]
    fn excerpt_strips_markdown_and_truncates() {
        let text = excerpt("# 标题\n\n**重点** 内容 `code`\n\n---\n第二段", 80);
        assert!(!text.contains('#'));
        assert!(!text.contains('*'));
        assert!(!text.contains('`'));
        assert!(text.contains("重点"));
        assert!(text.contains("第二段"));

        let long = excerpt(&"字".repeat(300), 20);
        assert_eq!(long.chars().count(), 21);
        assert!(long.ends_with('…'));

        assert_eq!(excerpt("   \n\n", 20), "");
    }

    #[test]
    fn escape_like_treats_wildcards_literally() {
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("c\\d"), "c\\\\d");
        assert_eq!(escape_like("普通"), "普通");
    }

    #[test]
    fn summaries_are_ordered_and_joined_with_point_and_course() {
        let conn = test_connection();
        seed(&conn);

        let summaries = list_summaries(&conn, None, None).expect("读取笔记列表失败");
        assert_eq!(
            summaries
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            vec!["n2", "n1"]
        );

        let first = &summaries[0];
        assert_eq!(first.knowledge_point_title, "排序算法");
        assert_eq!(first.course_name, "数据结构");
        assert_eq!(first.course_id, "c1");
        assert_eq!(first.character_count, 16, "忽略空白后的字符数");
        assert!(!first.excerpt.is_empty());
        assert!(first.tag_names.is_empty());
    }

    #[test]
    fn search_matches_title_and_content() {
        let conn = test_connection();
        seed(&conn);

        let by_title = list_summaries(&conn, Some("链表"), None).expect("搜索笔记失败");
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, "n1");

        let by_content = list_summaries(&conn, Some("分治"), None).expect("搜索笔记失败");
        assert_eq!(by_content.len(), 1);
        assert_eq!(by_content[0].id, "n2");

        // 标题命中的笔记排在内容命中的前面
        let both = list_summaries(&conn, Some("排序"), None).expect("搜索笔记失败");
        assert_eq!(both[0].id, "n2");

        assert!(
            list_summaries(&conn, Some("不存在的关键字"), None)
                .expect("搜索笔记失败")
                .is_empty()
        );
        // 通配符按字面量处理，不会匹配到所有笔记
        assert!(
            list_summaries(&conn, Some("%"), None)
                .expect("搜索笔记失败")
                .is_empty()
        );
        // 空白关键字等价于查询全部
        assert_eq!(
            list_summaries(&conn, Some("   "), None)
                .expect("搜索笔记失败")
                .len(),
            2
        );
    }

    #[test]
    fn summaries_include_tags_and_support_tag_filter() {
        let conn = test_connection();
        seed(&conn);

        conn.execute("INSERT INTO tags (id, name) VALUES ('tg1', '重点')", [])
            .expect("插入标签失败");
        conn.execute("INSERT INTO tags (id, name) VALUES ('tg2', '面试')", [])
            .expect("插入标签失败");
        for (note_id, tag_id) in [("n1", "tg1"), ("n1", "tg2"), ("n2", "tg1")] {
            conn.execute(
                "INSERT INTO note_tags (note_id, tag_id) VALUES (?1, ?2)",
                params![note_id, tag_id],
            )
            .expect("插入笔记标签失败");
        }

        let all = list_summaries(&conn, None, None).expect("读取笔记列表失败");
        let n1 = all.iter().find(|item| item.id == "n1").expect("缺少 n1");
        assert_eq!(n1.tag_names, vec!["重点", "面试"]);
        let n2 = all.iter().find(|item| item.id == "n2").expect("缺少 n2");
        assert_eq!(n2.tag_names, vec!["重点"]);

        let by_tag = list_summaries(&conn, None, Some("tg2")).expect("按标签筛选失败");
        assert_eq!(by_tag.len(), 1);
        assert_eq!(by_tag[0].id, "n1");

        // 关键字与标签同时生效
        let combined = list_summaries(&conn, Some("链表"), Some("tg1")).expect("组合筛选失败");
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].id, "n1");

        assert!(
            list_summaries(&conn, Some("分治"), Some("tg2"))
                .expect("组合筛选失败")
                .is_empty()
        );
        // 不存在的标签不会匹配任何笔记
        assert!(
            list_summaries(&conn, None, Some("missing"))
                .expect("按标签筛选失败")
                .is_empty()
        );
    }

    #[test]
    fn compose_markdown_adds_title_only_when_missing() {
        let mut note = Note {
            id: "n1".into(),
            knowledge_point_id: "kp1".into(),
            title: "链表笔记".into(),
            content: "正文内容".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };
        assert_eq!(compose_markdown(&note), "# 链表笔记\n\n正文内容\n");

        note.content = "# 已有标题\n\n正文".into();
        assert_eq!(compose_markdown(&note), "# 已有标题\n\n正文\n");

        note.content = "   ".into();
        assert_eq!(compose_markdown(&note), "# 链表笔记\n");
    }

    #[test]
    fn markdown_file_round_trip_uses_h1_as_title() {
        let conn = test_connection();
        seed(&conn);
        let note = load_note(&conn, "n1").expect("读取笔记失败");

        let path = std::env::temp_dir().join(format!("kgn-note-{}.md", Uuid::new_v4()));
        write_markdown(&note, &path).expect("导出 Markdown 失败");

        // 正文本身已有一级标题时优先使用它，不重复写入笔记标题
        let file = read_markdown(&path).expect("读取 Markdown 失败");
        assert_eq!(file.title, "链表");
        assert!(file.content.contains("双向链表"));
        assert!(!file.content.starts_with("# 链表"));

        // 正文没有一级标题时，导出的文件会把笔记标题写成一级标题
        let plain = Note {
            id: "n3".into(),
            knowledge_point_id: "kp1".into(),
            title: "新标题".into(),
            content: "只有正文".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        };
        write_markdown(&plain, &path).expect("导出 Markdown 失败");

        let file = read_markdown(&path).expect("读取 Markdown 失败");
        assert_eq!(file.title, "新标题");
        assert_eq!(file.content, "只有正文");
        assert!(file.file_name.ends_with(".md"));

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn read_markdown_falls_back_to_file_name() {
        let path = std::env::temp_dir().join(format!("kgn-import-{}.md", Uuid::new_v4()));
        std::fs::write(&path, "没有一级标题的正文").expect("写入临时文件失败");

        let file = read_markdown(&path).expect("读取 Markdown 失败");
        assert!(file.title.starts_with("kgn-import-"));
        assert_eq!(file.content, "没有一级标题的正文");

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn read_markdown_rejects_invalid_utf8() {
        let path = std::env::temp_dir().join(format!("kgn-bad-{}.md", Uuid::new_v4()));
        std::fs::write(&path, [0xff, 0xfe, 0xfd]).expect("写入临时文件失败");

        assert!(read_markdown(&path).is_err());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn ensure_markdown_extension_appends_md_only_when_needed() {
        assert_eq!(
            ensure_markdown_extension(PathBuf::from("C:/tmp/笔记")),
            PathBuf::from("C:/tmp/笔记.md")
        );
        assert_eq!(
            ensure_markdown_extension(PathBuf::from("C:/tmp/笔记.markdown")),
            PathBuf::from("C:/tmp/笔记.markdown")
        );
    }

    fn ensure_point(conn: &Connection, id: &str, title: &str) {
        conn.execute(
            "INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES (?1, 'c1', NULL, ?2, '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            params![id, title],
        )
        .expect("插入知识点失败");
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("统计数据失败")
    }

    fn load_card(conn: &Connection, card_id: &str) -> (String, String, String, String) {
        conn.query_row(
            "SELECT note_id, kind, front_md, back_md FROM review_cards WHERE id = ?1",
            [card_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("读取卡片失败")
    }

    #[test]
    fn save_new_note_syncs_basic_and_cloze_cards() {
        let conn = test_connection();
        seed(&conn);
        ensure_point(&conn, "kp3", "哈希表");

        let content = "哈希冲突如何解决？ :: 链地址法与开放寻址。 #card\n\n\
                       哈希表平均查询复杂度是 {{c1::O(1)}} #card/cloze";
        let note = save_note_with_hooks(
            &conn,
            None,
            "kp3".to_string(),
            "哈希表笔记".to_string(),
            content.to_string(),
            None,
        )
        .expect("保存新笔记失败");

        assert_eq!(count(&conn, "notes"), 3);
        assert_eq!(count(&conn, "review_cards"), 2);
        assert_eq!(count(&conn, "review_states"), 2);
        let kinds: Vec<String> = {
            let mut stmt = conn
                .prepare(
                    "SELECT kind FROM review_cards
                     WHERE note_id = ?1 AND status = 'active'
                     ORDER BY kind ASC",
                )
                .expect("准备查询失败");
            stmt.query_map([&note.id], |row| row.get(0))
                .expect("查询卡片失败")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("收集卡片失败")
        };
        assert_eq!(kinds, vec!["basic", "cloze"]);
        let new_states = conn
            .query_row(
                "SELECT COUNT(*) FROM review_states s
                 JOIN review_cards c ON c.id = s.card_id
                 WHERE c.note_id = ?1 AND s.phase = 'new' AND s.reps = 0 AND s.lapses = 0",
                [&note.id],
                |row| row.get::<_, i64>(0),
            )
            .expect("统计新卡状态失败");
        assert_eq!(new_states, 2);
    }

    #[test]
    fn save_without_note_id_reuses_existing_note_and_syncs_cards() {
        let conn = test_connection();
        seed(&conn);

        let note = save_note_with_hooks(
            &conn,
            None,
            "kp2".to_string(),
            "快速排序".to_string(),
            "快速排序的平均复杂度是？ :: O(n log n) #card".to_string(),
            None,
        )
        .expect("复用笔记保存失败");

        assert_eq!(note.id, "n2", "应复用该知识点已有笔记");
        assert_eq!(count(&conn, "notes"), 2);
        assert_eq!(count(&conn, "review_cards"), 1);
        let (note_id, kind, front_md, back_md): (String, String, String, String) = conn
            .query_row(
                "SELECT note_id, kind, front_md, back_md FROM review_cards",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("读取卡片失败");
        assert_eq!(note_id, "n2");
        assert_eq!(kind, "basic");
        assert_eq!(front_md, "快速排序的平均复杂度是？");
        assert_eq!(back_md, "O(n log n)");
    }

    #[test]
    fn malformed_card_save_succeeds_without_creating_cards() {
        let conn = test_connection();
        seed(&conn);
        ensure_point(&conn, "kp3", "异常卡片");

        let content = "普通段落\n\n问题 :: 答案 #card/both";
        let note = save_note_with_hooks(
            &conn,
            None,
            "kp3".to_string(),
            "异常卡片笔记".to_string(),
            content.to_string(),
            None,
        )
        .expect("含畸形卡片标记的笔记仍应保存成功");

        assert_eq!(note.content, content);
        assert_eq!(count(&conn, "notes"), 3);
        assert_eq!(count(&conn, "review_cards"), 0);
        assert_eq!(count(&conn, "review_states"), 0);
    }

    #[test]
    fn updating_note_content_keeps_existing_card_id() {
        let conn = test_connection();
        seed(&conn);
        ensure_point(&conn, "kp3", "更新卡片");

        let first = save_note_with_hooks(
            &conn,
            None,
            "kp3".to_string(),
            "更新卡片笔记".to_string(),
            "单链表插入头部的时间复杂度是？ :: O(1) #card".to_string(),
            None,
        )
        .expect("首次保存失败");
        let card_id: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = ?1 AND status = 'active'",
                [&first.id],
                |row| row.get(0),
            )
            .expect("读取卡片失败");

        let updated = save_note_with_hooks(
            &conn,
            Some(first.id.clone()),
            "kp3".to_string(),
            "更新卡片笔记".to_string(),
            "单链表插入头部的时间复杂度是？ :: O(1)，仅修改表头指针。 #card".to_string(),
            None,
        )
        .expect("更新保存失败");

        assert_eq!(updated.id, first.id);
        assert_eq!(count(&conn, "review_cards"), 1);
        let (note_id, _, front_md, back_md) = load_card(&conn, &card_id);
        assert_eq!(note_id, first.id);
        assert_eq!(front_md, "单链表插入头部的时间复杂度是？");
        assert_eq!(back_md, "O(1)，仅修改表头指针。");
        let state_card_id: String = conn
            .query_row(
                "SELECT card_id FROM review_states WHERE card_id = ?1",
                [&card_id],
                |row| row.get(0),
            )
            .expect("状态应保留在同一卡片下");
        assert_eq!(state_card_id, card_id);
    }

    #[test]
    fn sync_failure_rolls_back_note_and_cards() {
        let conn = test_connection();
        seed(&conn);
        ensure_point(&conn, "kp3", "同步失败");
        conn.execute_batch(
            "CREATE TRIGGER fail_review_card_insert
             BEFORE INSERT ON review_cards
             BEGIN
                 SELECT RAISE(ABORT, 'forced sync failure');
             END;",
        )
        .expect("创建失败触发器失败");

        let error = save_note_with_hooks(
            &conn,
            None,
            "kp3".to_string(),
            "同步失败笔记".to_string(),
            "问题 :: 答案 #card".to_string(),
            None,
        )
        .expect_err("同步失败应返回错误");

        assert!(
            error.contains("复习卡片") && error.contains("失败"),
            "{error}"
        );
        assert_eq!(count(&conn, "notes"), 2, "笔记写入应随事务回滚");
        assert_eq!(count(&conn, "review_cards"), 0);
        assert_eq!(count(&conn, "review_states"), 0);
        let content: String = conn
            .query_row("SELECT content FROM notes WHERE id = 'n1'", [], |row| {
                row.get(0)
            })
            .expect("读取原始笔记失败");
        assert_eq!(content, "# 链表\n\n**单链表** 插入 O(1)。\n- 双向链表");
    }

    #[test]
    fn save_note_invokes_rag_hook_after_commit() {
        let conn = test_connection();
        seed(&conn);
        ensure_point(&conn, "kp3", "钩子测试");
        conn.execute_batch(
            "
            INSERT INTO embedding_profiles
                (id, provider_id, label, model, dim, normalize, chunk_size, chunk_overlap,
                 scope, created_at, updated_at)
            VALUES ('p-hook', 'builtin-local-onnx', '钩子测试配置', 'bge-small-zh-v1.5', 512, 1,
                    400, 50, 'all', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO rag_index_status
                (profile_id, status, active_generation, chunk_count, updated_at)
            VALUES ('p-hook', 'ready', 1, 0, '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入索引配置失败");

        let note = save_note_with_hooks(
            &conn,
            None,
            "kp3".to_string(),
            "钩子测试笔记".to_string(),
            "问题 :: 答案 #card".to_string(),
            None,
        )
        .expect("保存笔记失败");

        let dirty: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rag_dirty_sources
                 WHERE profile_id = 'p-hook' AND source_kind = 'note' AND source_id = ?1",
                [&note.id],
                |row| row.get(0),
            )
            .expect("查询脏源失败");
        assert_eq!(dirty, 1, "提交后应调用保存笔记索引钩子");
        let status: String = conn
            .query_row(
                "SELECT status FROM rag_index_status WHERE profile_id = 'p-hook'",
                [],
                |row| row.get(0),
            )
            .expect("读取索引状态失败");
        assert_eq!(status, "stale");
    }

    #[test]
    fn delete_note_cascades_review_data_and_keeps_other_notes() {
        let conn = test_connection();
        seed(&conn);

        let note_one = save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "链表笔记".to_string(),
            "链表插入头部复杂度？ :: O(1) #card".to_string(),
            None,
        )
        .expect("保存笔记一失败");
        save_note_with_hooks(
            &conn,
            Some("n2".to_string()),
            "kp2".to_string(),
            "快速排序".to_string(),
            "快速排序平均复杂度？ :: O(n log n) #card".to_string(),
            None,
        )
        .expect("保存笔记二失败");

        let card_one: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = ?1",
                [&note_one.id],
                |row| row.get(0),
            )
            .expect("读取笔记一卡片失败");
        let card_two: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = 'n2'",
                [],
                |row| row.get(0),
            )
            .expect("读取笔记二卡片失败");
        conn.execute(
            "UPDATE review_states
             SET phase = 'learning', due_at = '2026-01-02T00:00:00Z',
                 last_reviewed_at = '2026-01-01T00:00:00Z',
                 stability = 1.0, stability_fast = 1.0, difficulty = 5.0,
                 interval_days = 1, reps = 1, updated_at = '2026-01-01T00:00:00Z'
             WHERE card_id = ?1",
            [&card_one],
        )
        .expect("更新笔记一状态失败");
        conn.execute(
            "INSERT INTO review_logs
                (id, card_id, request_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, state_after, model_version, parameters_hash)
             VALUES ('log-1', ?1, 'req-1', 3, 'new', 'learning',
                     '2026-01-01T00:00:00Z', '2026-01-01', '{}', 'fsrs-7', 'hash')",
            [&card_one],
        )
        .expect("写入笔记一日志失败");

        delete_note_with_hooks(&conn, &note_one.id, None).expect("删除笔记失败");

        assert_eq!(count(&conn, "notes"), 2, "软删除不物理删除笔记");
        assert_eq!(count(&conn, "note_trash"), 1, "应写入回收站标记");
        assert_eq!(count(&conn, "review_cards"), 2, "软删除保留卡片");
        assert_eq!(count(&conn, "review_states"), 2, "软删除保留复习状态");
        assert_eq!(count(&conn, "review_logs"), 1, "软删除保留复习日志");
        let trashed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM note_trash WHERE note_id = ?1",
                [&note_one.id],
                |row| row.get(0),
            )
            .expect("读取回收站标记失败");
        assert_eq!(trashed, 1);
        let remaining_card: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = 'n2'",
                [],
                |row| row.get(0),
            )
            .expect("读取剩余卡片失败");
        assert_eq!(remaining_card, card_two);
        let remaining_state: String = conn
            .query_row(
                "SELECT card_id FROM review_states WHERE card_id = ?1",
                [&card_two],
                |row| row.get(0),
            )
            .expect("读取剩余状态失败");
        assert_eq!(remaining_state, card_two);
        let kept_card: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM review_cards WHERE id = ?1",
                [&card_one],
                |row| row.get(0),
            )
            .expect("统计保留卡片失败");
        assert_eq!(kept_card, 1);
        let note_two_exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM notes WHERE id = 'n2'", [], |row| {
                row.get(0)
            })
            .expect("统计笔记二失败");
        assert_eq!(note_two_exists, 1);

        // 重复删除幂等成功
        delete_note_with_hooks(&conn, &note_one.id, None).expect("重复删除应幂等成功");
        assert_eq!(count(&conn, "note_trash"), 1);
    }
}
