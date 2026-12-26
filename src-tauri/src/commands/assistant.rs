//! 学习助手（对话）命令层与可注入连接的查询核心。
//!
//! Tauri 命令只负责参数接收、获取连接 / 服务并调用核心逻辑；核心逻辑拆为
//! `*_in_conn` 与 [`AssistantService`] 方法，便于离线单测。

use std::collections::HashMap;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::assistant::actions::{apply_action, reject_action, undo_action};
use crate::assistant::service::AssistantService;
use crate::db::{db_error, get_connection};
use crate::models::assistant::{
    ChatAction, ChatConversation, ChatConversationDetail, ChatConversationSummary, ChatMessage,
    ChatMessageMention, ChatRunOptions, ChatRunStartResult, ChatSource,
};
use crate::rag::indexer::IndexService;

const TITLE_MAX_CHARS: usize = 60;
const PREVIEW_MAX_CHARS: usize = 60;

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn now_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn normalize_preview(content: &str) -> Option<String> {
    let single_line = content.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.is_empty() {
        None
    } else {
        Some(single_line.chars().take(PREVIEW_MAX_CHARS).collect())
    }
}

fn parse_sources_json(raw: Option<&str>) -> Option<Vec<ChatSource>> {
    raw.and_then(|text| serde_json::from_str::<Vec<ChatSource>>(text).ok())
}

fn parse_json_value(raw: Option<&str>) -> Value {
    raw.and_then(|text| serde_json::from_str::<Value>(text).ok())
        .unwrap_or(Value::Null)
}

fn load_conversation(
    conn: &Connection,
    conversation_id: &str,
) -> Result<Option<ChatConversation>, String> {
    conn.query_row(
        "SELECT id, title, provider_id, created_at, updated_at
         FROM chat_conversations
         WHERE id = ?1",
        params![conversation_id],
        |row| {
            Ok(ChatConversation {
                id: row.get(0)?,
                title: row.get(1)?,
                provider_id: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(|error| db_error("读取会话", error))
}

fn load_messages(conn: &Connection, conversation_id: &str) -> Result<Vec<ChatMessage>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, conversation_id, role, mode, content, status,
                    provider_id, model, retrieval_status, sources_json,
                    error_code, error_message, created_at, updated_at
             FROM chat_messages
             WHERE conversation_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|error| db_error("读取会话消息", error))?;
    let rows = statement
        .query_map(params![conversation_id], |row| {
            let sources_json: Option<String> = row.get(9)?;
            Ok(ChatMessage {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                role: row.get(2)?,
                mode: row.get(3)?,
                content: row.get(4)?,
                status: row.get(5)?,
                provider_id: row.get(6)?,
                model: row.get(7)?,
                retrieval_status: row.get(8)?,
                sources: parse_sources_json(sources_json.as_deref()),
                error_code: row.get(10)?,
                error_message: row.get(11)?,
                created_at: row.get(12)?,
                updated_at: row.get(13)?,
                actions: Vec::new(),
                mentions: Vec::new(),
            })
        })
        .map_err(|error| db_error("读取会话消息", error))?;
    let mut messages = Vec::new();
    for row in rows {
        messages.push(row.map_err(|error| db_error("读取会话消息", error))?);
    }
    let mut mentions_by_message = load_mentions_by_message(conn, conversation_id)?;
    for message in &mut messages {
        if let Some(mentions) = mentions_by_message.remove(&message.id) {
            message.mentions = mentions;
        }
    }
    Ok(messages)
}

fn load_mentions_by_message(
    conn: &Connection,
    conversation_id: &str,
) -> Result<HashMap<String, Vec<ChatMessageMention>>, String> {
    let mut statement = conn
        .prepare(
            "SELECT m.id, m.message_id, m.note_id, m.note_title, m.role,
                    m.start_offset, m.end_offset,
                    CASE
                        WHEN n.id IS NULL THEN 'missing'
                        WHEN nt.note_id IS NOT NULL THEN 'trashed'
                        ELSE 'available'
                    END
             FROM chat_message_mentions m
             LEFT JOIN notes n ON n.id = m.note_id
             LEFT JOIN note_trash nt ON nt.note_id = m.note_id
             WHERE m.conversation_id = ?1
             ORDER BY m.message_id ASC, m.start_offset ASC, m.id ASC",
        )
        .map_err(|error| db_error("读取消息提及", error))?;
    let rows = statement
        .query_map(params![conversation_id], |row| {
            Ok(ChatMessageMention {
                id: row.get(0)?,
                message_id: row.get(1)?,
                note_id: row.get(2)?,
                note_title: row.get(3)?,
                role: row.get(4)?,
                start_offset: row.get(5)?,
                end_offset: row.get(6)?,
                note_status: row.get(7)?,
            })
        })
        .map_err(|error| db_error("读取消息提及", error))?;
    let mut grouped: HashMap<String, Vec<ChatMessageMention>> = HashMap::new();
    for row in rows {
        let mention = row.map_err(|error| db_error("读取消息提及", error))?;
        grouped
            .entry(mention.message_id.clone())
            .or_default()
            .push(mention);
    }
    Ok(grouped)
}

fn load_actions(conn: &Connection, conversation_id: &str) -> Result<Vec<ChatAction>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, conversation_id, message_id, action_type, title,
                    input_json, preview_json, status, result_json, undo_json,
                    error_message, created_at, updated_at, decided_at
             FROM chat_actions
             WHERE conversation_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|error| db_error("读取会话动作", error))?;
    let rows = statement
        .query_map(params![conversation_id], |row| {
            let input_json: String = row.get(5)?;
            let preview_json: Option<String> = row.get(6)?;
            let result_json: Option<String> = row.get(8)?;
            let undo_json: Option<String> = row.get(9)?;
            Ok(ChatAction {
                id: row.get(0)?,
                conversation_id: row.get(1)?,
                message_id: row.get(2)?,
                action_type: row.get(3)?,
                title: row.get(4)?,
                input: parse_json_value(Some(&input_json)),
                preview: parse_json_value(preview_json.as_deref()),
                status: row.get(7)?,
                result: parse_json_value(result_json.as_deref()),
                undo: parse_json_value(undo_json.as_deref()),
                error_message: row.get(10)?,
                created_at: row.get(11)?,
                updated_at: row.get(12)?,
                decided_at: row.get(13)?,
            })
        })
        .map_err(|error| db_error("读取会话动作", error))?;
    let mut actions = Vec::new();
    for row in rows {
        actions.push(row.map_err(|error| db_error("读取会话动作", error))?);
    }
    Ok(actions)
}

/// `list_chat_conversations` 核心查询：按 `updated_at` 倒序并附摘要统计。
pub fn list_chat_conversations_in_conn(
    conn: &Connection,
) -> Result<Vec<ChatConversationSummary>, String> {
    let mut statement = conn
        .prepare(
            "SELECT c.id, c.title, c.provider_id, c.created_at, c.updated_at,
                    (SELECT COUNT(*)
                       FROM chat_messages m
                      WHERE m.conversation_id = c.id),
                    (SELECT m.content
                       FROM chat_messages m
                      WHERE m.conversation_id = c.id
                      ORDER BY m.created_at DESC, m.rowid DESC
                      LIMIT 1),
                    (SELECT COUNT(*)
                       FROM chat_actions a
                      WHERE a.conversation_id = c.id
                        AND a.status = 'pending')
             FROM chat_conversations c
             ORDER BY c.updated_at DESC, c.rowid DESC",
        )
        .map_err(|error| db_error("读取会话列表", error))?;
    let rows = statement
        .query_map([], |row| {
            let last_content: Option<String> = row.get(6)?;
            Ok(ChatConversationSummary {
                conversation: ChatConversation {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    provider_id: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                },
                message_count: row.get(5)?,
                last_message_preview: last_content.as_deref().and_then(normalize_preview),
                pending_action_count: row.get(7)?,
            })
        })
        .map_err(|error| db_error("读取会话列表", error))?;
    let mut summaries = Vec::new();
    for row in rows {
        summaries.push(row.map_err(|error| db_error("读取会话列表", error))?);
    }
    Ok(summaries)
}

/// `get_chat_conversation` 核心查询：消息升序、解析来源并关联动作。
pub fn get_chat_conversation_in_conn(
    conn: &Connection,
    conversation_id: &str,
) -> Result<ChatConversationDetail, String> {
    let id = conversation_id.trim();
    if id.is_empty() {
        return Err(validation_error("conversationId 不能为空"));
    }
    let conversation = load_conversation(conn, id)?
        .ok_or_else(|| validation_error(format!("会话不存在：{id}")))?;
    let mut messages = load_messages(conn, id)?;
    let actions = load_actions(conn, id)?;

    let mut actions_by_message: HashMap<String, Vec<ChatAction>> = HashMap::new();
    for action in &actions {
        actions_by_message
            .entry(action.message_id.clone())
            .or_default()
            .push(action.clone());
    }
    for message in &mut messages {
        if let Some(message_actions) = actions_by_message.remove(&message.id) {
            message.actions = message_actions;
        }
    }

    Ok(ChatConversationDetail {
        conversation,
        messages,
        actions,
    })
}

/// `rename_chat_conversation` 核心：标题去空白后 1–60 字。
pub fn rename_chat_conversation_in_conn(
    conn: &Connection,
    conversation_id: &str,
    title: &str,
) -> Result<ChatConversation, String> {
    let id = conversation_id.trim();
    if id.is_empty() {
        return Err(validation_error("conversationId 不能为空"));
    }
    let title = title.trim();
    if title.is_empty() {
        return Err(validation_error("标题不能为空"));
    }
    if title.chars().count() > TITLE_MAX_CHARS {
        return Err(validation_error(format!(
            "标题不能超过 {TITLE_MAX_CHARS} 字"
        )));
    }

    let updated_at = now_timestamp();
    let affected = conn
        .execute(
            "UPDATE chat_conversations
             SET title = ?1, updated_at = ?2
             WHERE id = ?3",
            params![title, updated_at, id],
        )
        .map_err(|error| db_error("重命名会话", error))?;
    if affected == 0 {
        return Err(validation_error(format!("会话不存在：{id}")));
    }

    load_conversation(conn, id)?
        .ok_or_else(|| db_error("读取会话", "更新后会话不存在"))
}

/// `apply_chat_action` 核心：事务内复核并应用动作，返回更新后的动作行。
pub fn apply_chat_action_in_conn(
    conn: &Connection,
    action_id: &str,
    service: Option<&IndexService>,
) -> Result<ChatAction, String> {
    apply_action(conn, action_id, service)
}

/// `reject_chat_action` 核心：仅 `pending → rejected`，不写业务表。
pub fn reject_chat_action_in_conn(
    conn: &Connection,
    action_id: &str,
) -> Result<ChatAction, String> {
    reject_action(conn, action_id)
}

/// `undo_chat_action` 核心：仅 `applied → undone`，按动作快照执行逆操作。
pub fn undo_chat_action_in_conn(
    conn: &Connection,
    action_id: &str,
    service: Option<&IndexService>,
) -> Result<ChatAction, String> {
    undo_action(conn, action_id, service)
}

fn assistant_service_from_app(app: &AppHandle) -> Result<AssistantService, String> {
    app.try_state::<AssistantService>()
        .map(|state| state.inner().clone())
        .ok_or_else(|| "CHAT_UNAVAILABLE: 助手服务尚未初始化".to_string())
}

#[tauri::command]
pub fn list_chat_conversations(app: AppHandle) -> Result<Vec<ChatConversationSummary>, String> {
    let conn = get_connection(&app)?;
    list_chat_conversations_in_conn(&conn)
}

#[tauri::command]
pub fn get_chat_conversation(
    app: AppHandle,
    conversation_id: String,
) -> Result<ChatConversationDetail, String> {
    let conn = get_connection(&app)?;
    get_chat_conversation_in_conn(&conn, &conversation_id)
}

#[tauri::command]
pub fn rename_chat_conversation(
    app: AppHandle,
    conversation_id: String,
    title: String,
) -> Result<ChatConversation, String> {
    let conn = get_connection(&app)?;
    rename_chat_conversation_in_conn(&conn, &conversation_id, &title)
}

#[tauri::command]
pub fn delete_chat_conversation(app: AppHandle, conversation_id: String) -> Result<(), String> {
    let service = assistant_service_from_app(&app)?;
    service.delete_chat_conversation(&conversation_id)
}

#[tauri::command]
pub fn start_chat_run(
    app: AppHandle,
    conversation_id: Option<String>,
    content: String,
    options: Option<ChatRunOptions>,
) -> Result<ChatRunStartResult, String> {
    let service = assistant_service_from_app(&app)?;
    let options = options.unwrap_or_default();
    service.start_chat_run(conversation_id.as_deref(), &content, &options)
}

#[tauri::command]
pub fn cancel_chat_run(app: AppHandle, run_id: String) -> Result<(), String> {
    let service = assistant_service_from_app(&app)?;
    service.cancel_chat_run(&run_id)
}

#[tauri::command]
pub fn apply_chat_action(app: AppHandle, action_id: String) -> Result<ChatAction, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    apply_chat_action_in_conn(&conn, &action_id, service.as_ref())
}

#[tauri::command]
pub fn reject_chat_action(app: AppHandle, action_id: String) -> Result<ChatAction, String> {
    let conn = get_connection(&app)?;
    reject_chat_action_in_conn(&conn, &action_id)
}

#[tauri::command]
pub fn undo_chat_action(app: AppHandle, action_id: String) -> Result<ChatAction, String> {
    let conn = get_connection(&app)?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    undo_chat_action_in_conn(&conn, &action_id, service.as_ref())
}
