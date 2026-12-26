//! 助手动作提案、应用与拒绝（B3 / §5.1–§5.4）。
//!
//! 提案阶段只做规范化、业务前置校验、去重、限额与预览冻结，只写 `chat_actions`；
//! 业务表写入只发生在 `apply_action` 的单事务内，并在事务内复核业务前置条件。

use std::collections::BTreeMap;

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::assistant::tools::ToolArguments;
use crate::commands::{course, knowledge_point, note, relation, tag};
use crate::db::db_error;
use crate::models::assistant::ChatAction;
use crate::rag::hooks;
use crate::rag::indexer::IndexService;
use crate::text::truncate_chars;

pub(crate) const MAX_PROPOSALS_PER_RUN: usize = 10;
const MAX_ERROR_MESSAGE_CHARS: usize = 200;
const CORRUPT_ACTION_MESSAGE: &str = "动作数据损坏，无法执行";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProposalOutcome {
    Pending {
        action_id: String,
        created: bool,
    },
    Rejected {
        code: &'static str,
        message: String,
    },
    Failed,
}

fn now_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn bound_message(message: impl AsRef<str>) -> String {
    truncate_chars(message.as_ref(), MAX_ERROR_MESSAGE_CHARS)
}

fn rejected(code: &'static str, message: impl AsRef<str>) -> ProposalOutcome {
    ProposalOutcome::Rejected {
        code,
        message: bound_message(message),
    }
}

/// 与 `assistant/service.rs` 循环检测共用的规范化 JSON（键名升序紧凑序列化）。
pub(crate) fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let entries: BTreeMap<&String, &Value> = map.iter().collect();
            let mut output = String::from("{");
            for (position, (key, item)) in entries.into_iter().enumerate() {
                if position > 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key).unwrap_or_default());
                output.push(':');
                output.push_str(&canonical_json(item));
            }
            output.push('}');
            output
        }
        Value::Array(items) => {
            let mut output = String::from("[");
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    output.push(',');
                }
                output.push_str(&canonical_json(item));
            }
            output.push(']');
            output
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

pub(crate) fn action_type_for_tool(tool_name: &str) -> Option<&'static str> {
    match tool_name {
        "propose_create_knowledge_point" => Some("create_knowledge_point"),
        "propose_update_note" => Some("update_note"),
        "propose_create_relation" => Some("create_relation"),
        "propose_attach_tag" => Some("attach_tag"),
        _ => None,
    }
}

fn dedupe_value(action_type: &str, input: &Value) -> Value {
    let mut value = input.clone();
    if action_type == "update_note"
        && let Some(object) = value.as_object_mut()
    {
        object.remove("reason");
    }
    value
}

struct NormalizedProposal {
    input: Value,
    title: String,
    preview: Value,
}

fn normalize_proposal(
    conn: &Connection,
    action_type: &str,
    arguments: &ToolArguments,
) -> Result<NormalizedProposal, ProposalOutcome> {
    let mut input = Map::new();
    let (title, preview) = match action_type {
        "create_knowledge_point" => {
            let course_id = arguments.string("course_id").unwrap_or("");
            let parent_id = arguments
                .string("parent_id")
                .filter(|value| !value.is_empty());
            let (title, description) =
                knowledge_point::validate_point_input(
                    arguments.string("title").unwrap_or(""),
                    arguments.string("description").unwrap_or(""),
                )
                .map_err(|message| rejected("VALIDATION_FAILED", message))?;
            let course = course::find_course(conn, course_id)
                .map_err(|_| ProposalOutcome::Failed)?
                .ok_or_else(|| rejected("NOT_FOUND", format!("未找到课程：{course_id}")))?;
            let parent_preview = match parent_id {
                Some(parent_id) => {
                    let parent = knowledge_point::find_point(conn, parent_id)
                        .map_err(|_| ProposalOutcome::Failed)?
                        .ok_or_else(|| {
                            rejected("NOT_FOUND", format!("未找到父知识点：{parent_id}"))
                        })?;
                    if parent.course_id != course_id {
                        return Err(rejected(
                            "CONFLICT",
                            "父知识点不属于该课程，请重新选择",
                        ));
                    }
                    json!({ "id": parent.id, "title": parent.title })
                }
                None => Value::Null,
            };
            if knowledge_point::sibling_title_exists(conn, course_id, parent_id, &title)
                .map_err(|_| ProposalOutcome::Failed)?
            {
                return Err(rejected(
                    "CONFLICT",
                    "同课程同父节点下已存在同名知识点",
                ));
            }

            input.insert("course_id".to_string(), json!(course_id));
            if let Some(parent_id) = parent_id {
                input.insert("parent_id".to_string(), json!(parent_id));
            }
            input.insert("title".to_string(), json!(title));
            if !description.is_empty() {
                input.insert("description".to_string(), json!(description));
            }
            let preview = json!({
                "course": { "id": course.id, "name": course.name },
                "parent": parent_preview,
                "title": title,
                "description": description,
            });
            (format!("新建知识点：{title}"), preview)
        }
        "update_note" => {
            let note_id = arguments.string("note_id").unwrap_or("");
            let content = arguments.string("content").unwrap_or("");
            let current = note::find_active_note(conn, note_id)
                .map_err(|_| ProposalOutcome::Failed)?
                .ok_or_else(|| rejected("NOT_FOUND", format!("未找到笔记：{note_id}")))?;
            if content == current.content {
                return Err(rejected(
                    "VALIDATION_FAILED",
                    "笔记内容与现有内容相同，无需改写",
                ));
            }
            let title = arguments
                .string("title")
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| current.title.clone());

            input.insert("note_id".to_string(), json!(note_id));
            input.insert("title".to_string(), json!(title));
            input.insert("content".to_string(), json!(content));
            if let Some(reason) = arguments
                .string("reason")
                .filter(|value| !value.is_empty())
            {
                input.insert("reason".to_string(), json!(reason));
            }
            let preview = json!({
                "before": { "title": current.title, "content": current.content },
                "after": { "title": title, "content": content },
            });
            (format!("改写笔记：{title}"), preview)
        }
        "create_relation" => {
            let source_point_id = arguments.string("source_point_id").unwrap_or("");
            let target_point_id = arguments.string("target_point_id").unwrap_or("");
            let relation_type = arguments.string("relation_type").unwrap_or("");
            let description = relation::normalize_description(
                arguments.string("description").unwrap_or(""),
            )
            .map_err(|message| rejected("VALIDATION_FAILED", message))?;
            if source_point_id == target_point_id {
                return Err(rejected("CONFLICT", "不能把知识点关联到自身"));
            }
            let source = knowledge_point::find_point(conn, source_point_id)
                .map_err(|_| ProposalOutcome::Failed)?
                .ok_or_else(|| {
                    rejected("NOT_FOUND", format!("未找到源知识点：{source_point_id}"))
                })?;
            let target = knowledge_point::find_point(conn, target_point_id)
                .map_err(|_| ProposalOutcome::Failed)?
                .ok_or_else(|| {
                    rejected("NOT_FOUND", format!("未找到目标知识点：{target_point_id}"))
                })?;
            let (label, directed) =
                relation::find_relation_type_info(conn, relation_type)
                    .map_err(|_| ProposalOutcome::Failed)?
                    .ok_or_else(|| {
                        rejected("NOT_FOUND", format!("未找到关联类型：{relation_type}"))
                    })?;
            if relation::relation_pair_exists(
                conn,
                source_point_id,
                target_point_id,
                relation_type,
                directed,
                None,
            )
            .map_err(|_| ProposalOutcome::Failed)?
            {
                return Err(rejected(
                    "CONFLICT",
                    "这两个知识点之间已存在该类型的关联，请勿重复创建",
                ));
            }
            let relation_label = if label.trim().is_empty() {
                relation_type.to_string()
            } else {
                label
            };

            input.insert("source_point_id".to_string(), json!(source_point_id));
            input.insert("target_point_id".to_string(), json!(target_point_id));
            input.insert("relation_type".to_string(), json!(relation_type));
            if !description.is_empty() {
                input.insert("description".to_string(), json!(description));
            }
            let preview = json!({
                "source": { "id": source.id, "title": source.title },
                "target": { "id": target.id, "title": target.title },
                "relation_type": relation_type,
                "relation_label": relation_label,
                "description": description,
            });
            let title = format!(
                "新建关联：{} → {} → {}",
                source.title, relation_label, target.title
            );
            (title, preview)
        }
        "attach_tag" => {
            let note_id = arguments.string("note_id").unwrap_or("");
            let note = note::find_active_note(conn, note_id)
                .map_err(|_| ProposalOutcome::Failed)?
                .ok_or_else(|| rejected("NOT_FOUND", format!("未找到笔记：{note_id}")))?;

            input.insert("note_id".to_string(), json!(note_id));
            let (tag_id, tag_name, tag_will_be_created) =
                if let Some(tag_id) = arguments.string("tag_id").filter(|value| !value.is_empty())
                {
                    let tag = tag::find_tag(conn, tag_id)
                        .map_err(|_| ProposalOutcome::Failed)?
                        .ok_or_else(|| rejected("NOT_FOUND", format!("未找到标签：{tag_id}")))?;
                    if tag::is_tag_attached(conn, note_id, &tag.id)
                        .map_err(|_| ProposalOutcome::Failed)?
                    {
                        return Err(rejected("CONFLICT", "该笔记已绑定该标签"));
                    }
                    input.insert("tag_id".to_string(), json!(tag.id));
                    (Some(tag.id), tag.name, false)
                } else {
                    let tag_name = tag::validate_tag_name(
                        arguments.string("tag_name").unwrap_or(""),
                    )
                    .map_err(|message| rejected("VALIDATION_FAILED", message))?;
                    match tag::find_tag_by_name_exact(conn, &tag_name)
                        .map_err(|_| ProposalOutcome::Failed)?
                    {
                        Some(existing) => {
                            if tag::is_tag_attached(conn, note_id, &existing.id)
                                .map_err(|_| ProposalOutcome::Failed)?
                            {
                                return Err(rejected("CONFLICT", "该笔记已绑定该标签"));
                            }
                            input.insert("tag_id".to_string(), json!(existing.id));
                            (Some(existing.id), existing.name, false)
                        }
                        None => {
                            input.insert("tag_name".to_string(), json!(tag_name));
                            (None, tag_name, true)
                        }
                    }
                };

            let preview = json!({
                "note": { "id": note.id, "title": note.title },
                "tag": { "id": tag_id, "name": tag_name },
                "tag_will_be_created": tag_will_be_created,
            });
            (
                format!("给笔记「{}」贴标签：{}", note.title, tag_name),
                preview,
            )
        }
        _ => {
            return Err(rejected("VALIDATION_FAILED", "不支持的提案类型"));
        }
    };

    Ok(NormalizedProposal {
        input: Value::Object(input),
        title,
        preview,
    })
}

enum DuplicateMatch {
    Pending(String),
    Applied,
}

fn find_duplicate_action(
    conn: &Connection,
    conversation_id: &str,
    action_type: &str,
    dedupe_key: &str,
) -> Result<Option<DuplicateMatch>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, status, input_json
             FROM chat_actions
             WHERE conversation_id = ?1
               AND action_type = ?2
               AND status IN ('pending', 'applied')
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|error| db_error("读取动作", error))?;
    let rows = statement
        .query_map(params![conversation_id, action_type], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|error| db_error("读取动作", error))?;

    let mut applied_match = false;
    for row in rows {
        let (id, status, raw_input) = row.map_err(|error| db_error("读取动作", error))?;
        let Ok(existing_input) = serde_json::from_str::<Value>(&raw_input) else {
            continue;
        };
        if canonical_json(&dedupe_value(action_type, &existing_input)) != dedupe_key {
            continue;
        }
        if status == "pending" {
            return Ok(Some(DuplicateMatch::Pending(id)));
        }
        if status == "applied" {
            applied_match = true;
        }
    }

    Ok(applied_match.then_some(DuplicateMatch::Applied))
}

/// 提案入口：规范化 + 业务前置校验 + 去重 + 限额 + 写入 `pending` 动作行。
pub(crate) fn create_pending_action(
    conn: &Connection,
    conversation_id: &str,
    message_id: &str,
    action_type: &str,
    arguments: &ToolArguments,
    created_count: &mut usize,
) -> ProposalOutcome {
    let normalized = match normalize_proposal(conn, action_type, arguments) {
        Ok(normalized) => normalized,
        Err(outcome) => return outcome,
    };
    let dedupe_key = canonical_json(&dedupe_value(action_type, &normalized.input));

    let duplicate =
        match find_duplicate_action(conn, conversation_id, action_type, &dedupe_key) {
            Ok(duplicate) => duplicate,
            Err(_) => return ProposalOutcome::Failed,
        };
    match duplicate {
        Some(DuplicateMatch::Pending(action_id)) => {
            return ProposalOutcome::Pending {
                action_id,
                created: false,
            };
        }
        Some(DuplicateMatch::Applied) => {
            return rejected("CONFLICT", "相同提案已应用，无需重复创建");
        }
        None => {}
    }

    if *created_count >= MAX_PROPOSALS_PER_RUN {
        return rejected(
            "LIMIT_EXCEEDED",
            format!("本次运行新建提案已达上限（{MAX_PROPOSALS_PER_RUN} 条）"),
        );
    }

    let action_id = format!("act_{}", Uuid::new_v4());
    let input_json = serde_json::to_string(&normalized.input).unwrap_or_else(|_| "{}".to_string());
    let preview_json =
        serde_json::to_string(&normalized.preview).unwrap_or_else(|_| "{}".to_string());
    let now = now_timestamp();
    let inserted = conn.execute(
        "INSERT INTO chat_actions
            (id, conversation_id, message_id, action_type, title, input_json,
             preview_json, status, result_json, undo_json, error_message,
             created_at, updated_at, decided_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', NULL, NULL, NULL, ?8, ?8, NULL)",
        params![
            action_id,
            conversation_id,
            message_id,
            action_type,
            normalized.title,
            input_json,
            preview_json,
            now
        ],
    );
    match inserted {
        Ok(_) => {
            *created_count += 1;
            ProposalOutcome::Pending {
                action_id,
                created: true,
            }
        }
        Err(_) => ProposalOutcome::Failed,
    }
}

fn parse_json_value(raw: Option<&str>) -> Value {
    raw.and_then(|text| serde_json::from_str::<Value>(text).ok())
        .unwrap_or(Value::Null)
}

fn load_action(conn: &Connection, action_id: &str) -> Result<Option<ChatAction>, String> {
    conn.query_row(
        "SELECT id, conversation_id, message_id, action_type, title,
                input_json, preview_json, status, result_json, undo_json,
                error_message, created_at, updated_at, decided_at
         FROM chat_actions
         WHERE id = ?1",
        params![action_id],
        |row| {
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
        },
    )
    .optional()
    .map_err(|error| db_error("读取动作", error))
}

enum ApplyFailure {
    Conflict(String),
    Execution(String),
}

impl ApplyFailure {
    fn conflict(reason: impl Into<String>) -> Self {
        Self::Conflict(reason.into())
    }
}

struct ApplyOutcome {
    result: Value,
    undo: Value,
}

fn corrupt_action() -> ApplyFailure {
    ApplyFailure::Execution(CORRUPT_ACTION_MESSAGE.to_string())
}

fn required_str<'a>(value: &'a Value, key: &str) -> Result<&'a str, ApplyFailure> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(corrupt_action)
}

fn required_bool(value: &Value, key: &str) -> Result<bool, ApplyFailure> {
    value
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(corrupt_action)
}

fn execution_error(error: String) -> ApplyFailure {
    ApplyFailure::Execution(error)
}

fn apply_create_knowledge_point(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<ApplyOutcome, ApplyFailure> {
    let course_id = required_str(&action.input, "course_id")?;
    let title_raw = required_str(&action.input, "title")?;
    let parent_id = action
        .input
        .get("parent_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let description = action
        .input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let (title, description) =
        knowledge_point::validate_point_input(title_raw, description)
            .map_err(ApplyFailure::conflict)?;

    course::find_course(conn, course_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("课程不存在或已被删除"))?;
    if let Some(parent_id) = parent_id {
        let parent = knowledge_point::find_point(conn, parent_id)
            .map_err(execution_error)?
            .ok_or_else(|| ApplyFailure::conflict("父知识点不存在或已被删除"))?;
        if parent.course_id != course_id {
            return Err(ApplyFailure::conflict("父知识点不属于该课程，请重新选择"));
        }
    }
    if knowledge_point::sibling_title_exists(conn, course_id, parent_id, &title)
        .map_err(execution_error)?
    {
        return Err(ApplyFailure::conflict(
            "同课程同父节点下已存在同名知识点",
        ));
    }

    let point = knowledge_point::create_point(
        conn,
        course_id,
        parent_id,
        &title,
        &description,
    )
    .map_err(execution_error)?;
    hooks::on_point_changed(conn, &point.id, service).map_err(execution_error)?;

    let created = json!({ "created_id": point.id });
    Ok(ApplyOutcome {
        result: created.clone(),
        undo: created,
    })
}

fn apply_update_note(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<ApplyOutcome, ApplyFailure> {
    let note_id = required_str(&action.input, "note_id")?;
    let after_title = required_str(&action.input, "title")?;
    let after_content = required_str(&action.input, "content")?;
    let before = action
        .preview
        .get("before")
        .filter(|value| value.is_object())
        .ok_or_else(corrupt_action)?;
    let before_title = required_str(before, "title")?;
    let before_content = required_str(before, "content")?;

    let existing = note::find_active_note(conn, note_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("笔记不存在或已被删除"))?;
    if existing.title != before_title || existing.content != before_content {
        return Err(ApplyFailure::conflict(
            "笔记内容已发生变化，请重新发起提案",
        ));
    }

    let (updated, _) = note::save_note_in_transaction_with_history(
        conn,
        Some(note_id.to_string()),
        existing.knowledge_point_id.clone(),
        after_title.to_string(),
        after_content.to_string(),
        chrono::Utc::now(),
        crate::models::notes::HistoryPolicy::Forced(
            crate::models::notes::NoteVersionSource::AiUpdate,
        ),
    )
    .map_err(execution_error)?;
    hooks::on_note_saved(conn, &updated.id, service).map_err(execution_error)?;

    Ok(ApplyOutcome {
        result: json!({ "note_id": note_id }),
        undo: json!({
            "note_id": note_id,
            "before": { "title": before_title, "content": before_content },
            "after": { "title": after_title, "content": after_content },
        }),
    })
}

fn apply_create_relation(
    conn: &Connection,
    action: &ChatAction,
) -> Result<ApplyOutcome, ApplyFailure> {
    let source_id = required_str(&action.input, "source_point_id")?;
    let target_id = required_str(&action.input, "target_point_id")?;
    let relation_type = required_str(&action.input, "relation_type")?;
    let raw_description = action
        .input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");

    if source_id == target_id {
        return Err(ApplyFailure::conflict("不能把知识点关联到自身"));
    }
    let description =
        relation::normalize_description(raw_description).map_err(ApplyFailure::conflict)?;
    knowledge_point::find_point(conn, source_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("源知识点不存在或已被删除"))?;
    knowledge_point::find_point(conn, target_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("目标知识点不存在或已被删除"))?;
    let (_, directed) = relation::find_relation_type_info(conn, relation_type)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("关联类型不存在，请重新选择"))?;
    if relation::relation_pair_exists(
        conn,
        source_id,
        target_id,
        relation_type,
        directed,
        None,
    )
    .map_err(execution_error)?
    {
        return Err(ApplyFailure::conflict(
            "这两个知识点之间已存在该类型的关联，请勿重复创建",
        ));
    }

    let relation = relation::create_relation_in_conn(
        conn,
        source_id,
        target_id,
        relation_type,
        &description,
    )
    .map_err(execution_error)?;
    let created = json!({ "relation_id": relation.id });
    Ok(ApplyOutcome {
        result: created.clone(),
        undo: created,
    })
}

fn apply_attach_tag(
    conn: &Connection,
    action: &ChatAction,
) -> Result<ApplyOutcome, ApplyFailure> {
    let note_id = required_str(&action.input, "note_id")?;
    note::find_note(conn, note_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("笔记不存在或已被删除"))?;

    let (tag_id, tag_created) = if let Some(tag_id) = action
        .input
        .get("tag_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        let tag = tag::find_tag(conn, tag_id)
            .map_err(execution_error)?
            .ok_or_else(|| ApplyFailure::conflict("标签不存在或已被删除"))?;
        if tag::is_tag_attached(conn, note_id, &tag.id).map_err(execution_error)? {
            return Err(ApplyFailure::conflict("该笔记已绑定该标签"));
        }
        tag::attach_tag(conn, note_id, &tag.id).map_err(execution_error)?;
        (tag.id, false)
    } else if let Some(tag_name) = action
        .input
        .get("tag_name")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        let tag_name = tag::validate_tag_name(tag_name).map_err(ApplyFailure::conflict)?;
        if let Some(existing) = tag::find_tag_by_name_exact(conn, &tag_name)
            .map_err(execution_error)?
        {
            if tag::is_tag_attached(conn, note_id, &existing.id).map_err(execution_error)? {
                return Err(ApplyFailure::conflict("该笔记已绑定该标签"));
            }
            tag::attach_tag(conn, note_id, &existing.id).map_err(execution_error)?;
            (existing.id, false)
        } else {
            let (created, is_new) =
                tag::resolve_tag_for_attach(conn, &tag_name).map_err(execution_error)?;
            tag::attach_tag(conn, note_id, &created.id).map_err(execution_error)?;
            (created.id, is_new)
        }
    } else {
        return Err(corrupt_action());
    };

    let payload = json!({
        "note_id": note_id,
        "tag_id": tag_id,
        "tag_created": tag_created,
    });
    Ok(ApplyOutcome {
        result: payload.clone(),
        undo: payload,
    })
}

fn dispatch_apply(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<ApplyOutcome, ApplyFailure> {
    match action.action_type.as_str() {
        "create_knowledge_point" => apply_create_knowledge_point(conn, action, service),
        "update_note" => apply_update_note(conn, action, service),
        "create_relation" => apply_create_relation(conn, action),
        "attach_tag" => apply_attach_tag(conn, action),
        _ => Err(corrupt_action()),
    }
}

fn action_not_found() -> String {
    "ACTION_NOT_FOUND: 动作不存在".to_string()
}

fn action_already_decided() -> String {
    "ACTION_ALREADY_DECIDED: 动作已处理，无法重复操作".to_string()
}

/// 应用动作：单事务内复核并写入业务表，同步更新动作状态与快照。
pub(crate) fn apply_action(
    conn: &Connection,
    action_id: &str,
    service: Option<&IndexService>,
) -> Result<ChatAction, String> {
    let id = action_id.trim();
    if id.is_empty() {
        return Err(action_not_found());
    }

    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|error| db_error("开始应用动作事务", error))?;
    let action = load_action(&tx, id)
        .map_err(|error| db_error("读取动作", error))?
        .ok_or_else(action_not_found)?;
    if action.status != "pending" {
        return Err(action_already_decided());
    }

    tx.execute_batch("SAVEPOINT action_apply_work")
        .map_err(|error| db_error("开始动作子事务", error))?;
    let now = now_timestamp();

    match dispatch_apply(&tx, &action, None) {
        Ok(outcome) => {
            tx.execute_batch("RELEASE SAVEPOINT action_apply_work")
                .map_err(|error| db_error("提交动作子事务", error))?;
            let result_json = serde_json::to_string(&outcome.result)
                .map_err(|_| "动作结果序列化失败".to_string())?;
            let undo_json = serde_json::to_string(&outcome.undo)
                .map_err(|_| "动作快照序列化失败".to_string())?;
            tx.execute(
                "UPDATE chat_actions
                 SET status = 'applied', result_json = ?1, undo_json = ?2,
                     error_message = NULL, decided_at = ?3, updated_at = ?3
                 WHERE id = ?4 AND status = 'pending'",
                params![result_json, undo_json, now, id],
            )
            .map_err(|error| db_error("更新动作状态", error))?;
            let updated = load_action(&tx, id)
                .map_err(|error| db_error("读取动作", error))?
                .ok_or_else(action_not_found)?;
            tx.commit()
                .map_err(|error| db_error("提交应用动作事务", error))?;
            if let Err(error) = hooks::wake_auto_update_after_commit(conn, service, false) {
                eprintln!("索引钩子（应用动作后唤醒）失败：{error}");
            }
            Ok(updated)
        }
        Err(ApplyFailure::Conflict(reason)) => {
            tx.execute_batch("ROLLBACK TO SAVEPOINT action_apply_work; RELEASE SAVEPOINT action_apply_work")
                .map_err(|error| db_error("回滚动作子事务", error))?;
            tx.execute(
                "UPDATE chat_actions
                 SET error_message = ?1, updated_at = ?2
                 WHERE id = ?3 AND status = 'pending'",
                params![reason, now, id],
            )
            .map_err(|error| db_error("更新动作状态", error))?;
            tx.commit()
                .map_err(|error| db_error("提交应用动作事务", error))?;
            Err(format!("ACTION_CONFLICT: {reason}"))
        }
        Err(ApplyFailure::Execution(reason)) => {
            tx.execute_batch("ROLLBACK TO SAVEPOINT action_apply_work; RELEASE SAVEPOINT action_apply_work")
                .map_err(|error| db_error("回滚动作子事务", error))?;
            tx.execute(
                "UPDATE chat_actions
                 SET status = 'failed', error_message = ?1,
                     decided_at = ?2, updated_at = ?2
                 WHERE id = ?3 AND status = 'pending'",
                params![reason, now, id],
            )
            .map_err(|error| db_error("更新动作状态", error))?;
            tx.commit()
                .map_err(|error| db_error("提交应用动作事务", error))?;
            Err(reason)
        }
    }
}

/// 拒绝动作：仅 `pending → rejected`，不修改业务表。
pub(crate) fn reject_action(conn: &Connection, action_id: &str) -> Result<ChatAction, String> {
    let id = action_id.trim();
    if id.is_empty() {
        return Err(action_not_found());
    }

    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|error| db_error("开始拒绝动作事务", error))?;
    let action = load_action(&tx, id)
        .map_err(|error| db_error("读取动作", error))?
        .ok_or_else(action_not_found)?;
    if action.status != "pending" {
        return Err(action_already_decided());
    }

    let now = now_timestamp();
    tx.execute(
        "UPDATE chat_actions
         SET status = 'rejected', error_message = NULL,
             decided_at = ?1, updated_at = ?1
         WHERE id = ?2 AND status = 'pending'",
        params![now, id],
    )
    .map_err(|error| db_error("更新动作状态", error))?;
    let updated = load_action(&tx, id)
        .map_err(|error| db_error("读取动作", error))?
        .ok_or_else(action_not_found)?;
    tx.commit()
        .map_err(|error| db_error("提交拒绝动作事务", error))?;
    Ok(updated)
}

fn undo_create_knowledge_point(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<(), ApplyFailure> {
    let created_id = required_str(&action.undo, "created_id")?;
    knowledge_point::find_point(conn, created_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("知识点不存在或已被删除，无法撤销"))?;
    if knowledge_point::point_has_content(conn, created_id).map_err(execution_error)? {
        return Err(ApplyFailure::conflict(
            "该知识点下仍有子知识点、笔记或关联，无法撤销",
        ));
    }

    knowledge_point::delete_point_in_conn(conn, created_id).map_err(execution_error)?;
    hooks::on_points_deleted(conn, &[created_id.to_string()], &[], service)
        .map_err(execution_error)?;
    Ok(())
}

fn undo_update_note(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<(), ApplyFailure> {
    let note_id = required_str(&action.undo, "note_id")?;
    let before = action
        .undo
        .get("before")
        .filter(|value| value.is_object())
        .ok_or_else(corrupt_action)?;
    let after = action
        .undo
        .get("after")
        .filter(|value| value.is_object())
        .ok_or_else(corrupt_action)?;
    let before_title = required_str(before, "title")?;
    let before_content = required_str(before, "content")?;
    let after_title = required_str(after, "title")?;
    let after_content = required_str(after, "content")?;

    let existing = note::find_active_note(conn, note_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("笔记不存在或已被删除，无法撤销"))?;
    if existing.title != after_title || existing.content != after_content {
        return Err(ApplyFailure::conflict("笔记内容已发生变化，无法撤销"));
    }

    let (restored, _) = note::save_note_in_transaction_with_history(
        conn,
        Some(note_id.to_string()),
        existing.knowledge_point_id.clone(),
        before_title.to_string(),
        before_content.to_string(),
        chrono::Utc::now(),
        crate::models::notes::HistoryPolicy::Forced(
            crate::models::notes::NoteVersionSource::PreRestore,
        ),
    )
    .map_err(execution_error)?;
    hooks::on_note_saved(conn, &restored.id, service).map_err(execution_error)?;
    Ok(())
}

fn undo_create_relation(conn: &Connection, action: &ChatAction) -> Result<(), ApplyFailure> {
    let relation_id = required_str(&action.undo, "relation_id")?;
    relation::find_relation(conn, relation_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("关联不存在或已被删除，无法撤销"))?;
    relation::delete_relation_in_conn(conn, relation_id).map_err(execution_error)?;
    Ok(())
}

fn undo_attach_tag(conn: &Connection, action: &ChatAction) -> Result<(), ApplyFailure> {
    let note_id = required_str(&action.undo, "note_id")?;
    let tag_id = required_str(&action.undo, "tag_id")?;
    let tag_created = required_bool(&action.undo, "tag_created")?;

    note::find_note(conn, note_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("笔记不存在或已被删除，无法撤销"))?;
    tag::find_tag(conn, tag_id)
        .map_err(execution_error)?
        .ok_or_else(|| ApplyFailure::conflict("标签不存在或已被删除，无法撤销"))?;
    if !tag::is_tag_attached(conn, note_id, tag_id).map_err(execution_error)? {
        return Err(ApplyFailure::conflict("笔记与标签的绑定已不存在，无法撤销"));
    }

    tag::detach_tag(conn, note_id, tag_id).map_err(execution_error)?;
    if tag_created && tag::tag_reference_count(conn, tag_id).map_err(execution_error)? == 0 {
        tag::remove_tag(conn, tag_id).map_err(execution_error)?;
    }
    Ok(())
}

fn dispatch_undo(
    conn: &Connection,
    action: &ChatAction,
    service: Option<&IndexService>,
) -> Result<(), ApplyFailure> {
    match action.action_type.as_str() {
        "create_knowledge_point" => undo_create_knowledge_point(conn, action, service),
        "update_note" => undo_update_note(conn, action, service),
        "create_relation" => undo_create_relation(conn, action),
        "attach_tag" => undo_attach_tag(conn, action),
        _ => Err(corrupt_action()),
    }
}

/// 撤销动作：仅 `applied → undone`，单事务内复核并执行逆操作，保留结果 / 快照供审计。
pub(crate) fn undo_action(
    conn: &Connection,
    action_id: &str,
    service: Option<&IndexService>,
) -> Result<ChatAction, String> {
    let id = action_id.trim();
    if id.is_empty() {
        return Err(action_not_found());
    }

    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|error| db_error("开始撤销动作事务", error))?;
    let action = load_action(&tx, id)
        .map_err(|error| db_error("读取动作", error))?
        .ok_or_else(action_not_found)?;
    if action.status != "applied" {
        return Err(action_already_decided());
    }

    tx.execute_batch("SAVEPOINT action_undo_work")
        .map_err(|error| db_error("开始撤销子事务", error))?;
    let now = now_timestamp();

    let full_scan = action.action_type == "create_knowledge_point";
    match dispatch_undo(&tx, &action, None) {
        Ok(()) => {
            tx.execute_batch("RELEASE SAVEPOINT action_undo_work")
                .map_err(|error| db_error("提交撤销子事务", error))?;
            tx.execute(
                "UPDATE chat_actions
                 SET status = 'undone', decided_at = ?1, updated_at = ?1
                 WHERE id = ?2 AND status = 'applied'",
                params![now, id],
            )
            .map_err(|error| db_error("更新动作状态", error))?;
            let updated = load_action(&tx, id)
                .map_err(|error| db_error("读取动作", error))?
                .ok_or_else(action_not_found)?;
            tx.commit()
                .map_err(|error| db_error("提交撤销动作事务", error))?;
            if let Err(error) = hooks::wake_auto_update_after_commit(conn, service, full_scan) {
                eprintln!("索引钩子（撤销动作后唤醒）失败：{error}");
            }
            Ok(updated)
        }
        Err(ApplyFailure::Conflict(reason)) => {
            tx.execute_batch(
                "ROLLBACK TO SAVEPOINT action_undo_work; RELEASE SAVEPOINT action_undo_work",
            )
            .map_err(|error| db_error("回滚撤销子事务", error))?;
            Err(format!("ACTION_CONFLICT: {reason}"))
        }
        Err(ApplyFailure::Execution(reason)) => {
            tx.execute_batch(
                "ROLLBACK TO SAVEPOINT action_undo_work; RELEASE SAVEPOINT action_undo_work",
            )
            .map_err(|error| db_error("回滚撤销子事务", error))?;
            Err(reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::tools::ToolRegistry;
    use crate::db;
    use crate::rag::settings::ensure_defaults;
    use rusqlite::params;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("初始化默认设置失败");
        conn
    }

    fn seed(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                   ('c2', '操作系统', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                   ('kp2', 'c1', NULL, '树', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                   ('kp3', 'c2', NULL, '进程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '链表正文',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO tags (id, name) VALUES ('t1', '考研'), ('t2', 'DP');
            INSERT INTO chat_conversations (id, title, provider_id, created_at, updated_at)
            VALUES ('conv-1', '会话', 'p-ollama', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status, created_at, updated_at)
            VALUES ('msg-1', 'conv-1', 'assistant', 'agent', '提案', 'complete',
                    '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试基础数据失败");
    }

    fn seed_rag(conn: &Connection) {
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
    }

    fn arguments(tool: &str, value: Value) -> ToolArguments {
        ToolRegistry::new()
            .validate_call(tool, &value.to_string())
            .unwrap_or_else(|error| panic!("参数校验应通过 {tool}: {error:?}"))
            .1
    }

    fn propose(
        conn: &Connection,
        tool: &str,
        value: Value,
        created: &mut usize,
    ) -> ProposalOutcome {
        let arguments = arguments(tool, value);
        let action_type = action_type_for_tool(tool).expect("工具应映射到动作类型");
        create_pending_action(conn, "conv-1", "msg-1", action_type, &arguments, created)
    }

    fn expect_pending(outcome: ProposalOutcome, expected_created: bool) -> String {
        match outcome {
            ProposalOutcome::Pending {
                action_id,
                created,
            } => {
                assert_eq!(created, expected_created, "created 标志不符");
                action_id
            }
            other => panic!("预期 Pending，实际 {other:?}"),
        }
    }

    fn expect_rejected(outcome: ProposalOutcome, expected_code: &str) -> String {
        match outcome {
            ProposalOutcome::Rejected { code, message } => {
                assert_eq!(code, expected_code);
                message
            }
            other => panic!("预期 Rejected，实际 {other:?}"),
        }
    }

    fn count_all(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("统计数据表失败")
    }

    fn note_row(conn: &Connection, note_id: &str) -> (String, String) {
        conn.query_row(
            "SELECT title, content FROM notes WHERE id = ?1",
            params![note_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("读取笔记失败")
    }

    fn rag_status(conn: &Connection) -> String {
        conn.query_row(
            "SELECT status FROM rag_index_status WHERE profile_id = 'p-hook'",
            [],
            |row| row.get(0),
        )
        .expect("读取索引状态失败")
    }

    fn load(conn: &Connection, action_id: &str) -> ChatAction {
        load_action(conn, action_id)
            .expect("读取动作失败")
            .expect("动作应存在")
    }

    fn active_cards(conn: &Connection, note_id: &str) -> Vec<(String, String)> {
        let mut statement = conn
            .prepare(
                "SELECT front_md, back_md
                 FROM review_cards
                 WHERE note_id = ?1 AND status = 'active'
                 ORDER BY created_at ASC, id ASC",
            )
            .expect("准备读取活动卡片失败");
        let rows = statement
            .query_map(params![note_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("读取活动卡片失败");
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集活动卡片失败")
    }

    fn assert_undo_failed(conn: &Connection, action_id: &str) -> String {
        let before = load(conn, action_id);
        let error = undo_action(conn, action_id, None).expect_err("撤销应失败");
        let after = load(conn, action_id);
        assert_eq!(after.status, "applied");
        assert_eq!(after.decided_at, before.decided_at);
        assert_eq!(after.updated_at, before.updated_at);
        assert_eq!(after.result, before.result);
        assert_eq!(after.undo, before.undo);
        assert_eq!(after.error_message, before.error_message);
        error
    }

    #[test]
    fn propose_and_apply_create_knowledge_point_updates_tables_hooks_and_undo() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({
                    "course_id": "c1",
                    "parent_id": "kp1",
                    "title": " 二叉树 ",
                    "description": " 定义 "
                }),
                &mut created,
            ),
            true,
        );
        assert_eq!(created, 1);
        assert_eq!(count_all(&conn, "knowledge_points"), 3, "提案阶段不应写业务表");
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);

        let action = load(&conn, &action_id);
        assert_eq!(action.status, "pending");
        assert_eq!(action.title, "新建知识点：二叉树");
        assert_eq!(
            action.input,
            json!({
                "course_id": "c1",
                "parent_id": "kp1",
                "title": "二叉树",
                "description": "定义"
            })
        );
        assert_eq!(
            action.preview,
            json!({
                "course": { "id": "c1", "name": "数据结构" },
                "parent": { "id": "kp1", "title": "线性表" },
                "title": "二叉树",
                "description": "定义"
            })
        );
        assert_eq!(action.result, Value::Null);
        assert_eq!(action.undo, Value::Null);
        assert_eq!(action.decided_at, None);

        let applied = apply_action(&conn, &action_id, None).expect("应用创建知识点失败");
        assert_eq!(applied.status, "applied");
        assert!(applied.decided_at.is_some());
        assert_eq!(applied.error_message, None);
        let created_id = applied.result["created_id"]
            .as_str()
            .expect("应返回 created_id")
            .to_string();
        assert_eq!(applied.undo, json!({ "created_id": created_id }));

        let (course_id, parent_id, title, description): (
            String,
            Option<String>,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT course_id, parent_id, title, description
                 FROM knowledge_points WHERE id = ?1",
                params![created_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("读取新建知识点失败");
        assert_eq!(course_id, "c1");
        assert_eq!(parent_id.as_deref(), Some("kp1"));
        assert_eq!(title, "二叉树");
        assert_eq!(description, "定义");

        let (kind, source_id): (String, String) = conn
            .query_row(
                "SELECT source_kind, source_id FROM rag_dirty_sources WHERE profile_id = 'p-hook'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("应写入知识点脏源");
        assert_eq!(kind, "point");
        assert_eq!(source_id, created_id);
        assert_eq!(rag_status(&conn), "stale");

        let error = apply_action(&conn, &action_id, None).expect_err("重复应用应被拒绝");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let error = reject_action(&conn, &action_id).expect_err("已应用动作不可拒绝");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        assert_eq!(count_all(&conn, "knowledge_points"), 4, "业务表只应写入一次");
    }

    #[test]
    fn propose_and_apply_update_note_syncs_cards_rag_and_records_snapshot() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": " 链表笔记（整理） ",
                    "content": "链表是什么？ :: 线性结构 #card",
                    "reason": " 补充卡片 "
                }),
                &mut created,
            ),
            true,
        );
        let action = load(&conn, &action_id);
        assert_eq!(action.title, "改写笔记：链表笔记（整理）");
        assert_eq!(
            action.input,
            json!({
                "note_id": "n1",
                "title": "链表笔记（整理）",
                "content": "链表是什么？ :: 线性结构 #card",
                "reason": "补充卡片"
            })
        );
        assert_eq!(
            action.preview,
            json!({
                "before": { "title": "链表笔记", "content": "链表正文" },
                "after": { "title": "链表笔记（整理）", "content": "链表是什么？ :: 线性结构 #card" }
            })
        );
        assert_eq!(note_row(&conn, "n1"), ("链表笔记".to_string(), "链表正文".to_string()));
        assert_eq!(count_all(&conn, "review_cards"), 0);
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);

        let applied = apply_action(&conn, &action_id, None).expect("应用改写笔记失败");
        assert_eq!(applied.status, "applied");
        assert_eq!(applied.result, json!({ "note_id": "n1" }));
        assert_eq!(
            applied.undo,
            json!({
                "note_id": "n1",
                "before": { "title": "链表笔记", "content": "链表正文" },
                "after": {
                    "title": "链表笔记（整理）",
                    "content": "链表是什么？ :: 线性结构 #card"
                }
            })
        );
        assert_eq!(applied.error_message, None);
        assert_eq!(
            note_row(&conn, "n1"),
            (
                "链表笔记（整理）".to_string(),
                "链表是什么？ :: 线性结构 #card".to_string()
            )
        );

        assert_eq!(count_all(&conn, "review_cards"), 1);
        let (card_note, front, back): (String, String, String) = conn
            .query_row(
                "SELECT note_id, front_md, back_md FROM review_cards",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("读取复习卡片失败");
        assert_eq!(card_note, "n1");
        assert_eq!(front, "链表是什么？");
        assert_eq!(back, "线性结构");

        let (kind, source_id): (String, String) = conn
            .query_row(
                "SELECT source_kind, source_id FROM rag_dirty_sources WHERE profile_id = 'p-hook'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("应写入笔记脏源");
        assert_eq!(kind, "note");
        assert_eq!(source_id, "n1");
        assert_eq!(rag_status(&conn), "stale");

        let next_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "第二版正文" }),
                &mut created,
            ),
            true,
        );
        let next = load(&conn, &next_id);
        assert_eq!(next.title, "改写笔记：链表笔记（整理）");
        assert_eq!(
            next.input,
            json!({ "note_id": "n1", "title": "链表笔记（整理）", "content": "第二版正文" })
        );
        assert_eq!(
            next.preview,
            json!({
                "before": {
                    "title": "链表笔记（整理）",
                    "content": "链表是什么？ :: 线性结构 #card"
                },
                "after": { "title": "链表笔记（整理）", "content": "第二版正文" }
            })
        );
    }

    #[test]
    fn propose_and_apply_create_relation_writes_relation_and_undo() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "prerequisite",
                    "description": " 先学线性表 "
                }),
                &mut created,
            ),
            true,
        );
        let action = load(&conn, &action_id);
        assert_eq!(action.title, "新建关联：线性表 → 前置知识 → 树");
        assert_eq!(
            action.input,
            json!({
                "source_point_id": "kp1",
                "target_point_id": "kp2",
                "relation_type": "prerequisite",
                "description": "先学线性表"
            })
        );
        assert_eq!(
            action.preview,
            json!({
                "source": { "id": "kp1", "title": "线性表" },
                "target": { "id": "kp2", "title": "树" },
                "relation_type": "prerequisite",
                "relation_label": "前置知识",
                "description": "先学线性表"
            })
        );
        assert_eq!(count_all(&conn, "knowledge_relations"), 0, "提案阶段不应写业务表");

        let applied = apply_action(&conn, &action_id, None).expect("应用创建关联失败");
        assert_eq!(applied.status, "applied");
        assert!(applied.decided_at.is_some());
        assert_eq!(applied.error_message, None);
        let relation_id = applied.result["relation_id"]
            .as_str()
            .expect("应返回 relation_id")
            .to_string();
        assert_eq!(applied.undo, json!({ "relation_id": relation_id }));

        let (source_id, target_id, relation_type, description): (
            String,
            String,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT source_id, target_id, relation_type, description
                 FROM knowledge_relations WHERE id = ?1",
                params![relation_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("读取新建关联失败");
        assert_eq!(source_id, "kp1");
        assert_eq!(target_id, "kp2");
        assert_eq!(relation_type, "prerequisite");
        assert_eq!(description, "先学线性表");
    }

    #[test]
    fn propose_and_apply_attach_tag_normalizes_existing_and_creates_new() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let existing_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": " 考研 " }),
                &mut created,
            ),
            true,
        );
        let existing = load(&conn, &existing_id);
        assert_eq!(existing.title, "给笔记「链表笔记」贴标签：考研");
        assert_eq!(existing.input, json!({ "note_id": "n1", "tag_id": "t1" }));
        assert_eq!(
            existing.preview,
            json!({
                "note": { "id": "n1", "title": "链表笔记" },
                "tag": { "id": "t1", "name": "考研" },
                "tag_will_be_created": false
            })
        );
        assert_eq!(count_all(&conn, "note_tags"), 0);

        let applied = apply_action(&conn, &existing_id, None).expect("应用已有标签失败");
        assert_eq!(applied.status, "applied");
        assert_eq!(
            applied.result,
            json!({ "note_id": "n1", "tag_id": "t1", "tag_created": false })
        );
        assert_eq!(applied.undo, applied.result);
        assert_eq!(count_all(&conn, "note_tags"), 1);
        assert_eq!(count_all(&conn, "tags"), 2);

        let new_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "dp" }),
                &mut created,
            ),
            true,
        );
        let created_tag = load(&conn, &new_id);
        assert_eq!(created_tag.title, "给笔记「链表笔记」贴标签：dp");
        assert_eq!(
            created_tag.input,
            json!({ "note_id": "n1", "tag_name": "dp" })
        );
        assert_eq!(
            created_tag.preview,
            json!({
                "note": { "id": "n1", "title": "链表笔记" },
                "tag": { "id": null, "name": "dp" },
                "tag_will_be_created": true
            })
        );
        assert_eq!(count_all(&conn, "tags"), 2, "提案阶段不应新建标签");

        let applied = apply_action(&conn, &new_id, None).expect("应用新建标签失败");
        let new_tag_id = applied.result["tag_id"]
            .as_str()
            .expect("应返回 tag_id")
            .to_string();
        assert_ne!(new_tag_id, "t2", "大小写不同应视为新标签");
        assert_eq!(
            applied.result,
            json!({ "note_id": "n1", "tag_id": new_tag_id, "tag_created": true })
        );
        assert_eq!(applied.undo, applied.result);
        let tag_name: String = conn
            .query_row(
                "SELECT name FROM tags WHERE id = ?1",
                params![new_tag_id],
                |row| row.get(0),
            )
            .expect("读取新标签失败");
        assert_eq!(tag_name, "dp");
        assert_eq!(count_all(&conn, "tags"), 3);
        assert_eq!(count_all(&conn, "note_tags"), 2);

        let message = expect_rejected(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "考研" }),
                &mut created,
            ),
            "CONFLICT",
        );
        assert!(message.contains("该笔记已绑定该标签"), "{message}");
        assert_eq!(count_all(&conn, "chat_actions"), 2);
    }

    #[test]
    fn proposal_validation_matrix_rejects_without_side_effects() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let cases: Vec<(&str, Value, &str, &str)> = vec![
            (
                "propose_create_knowledge_point",
                json!({ "course_id": "missing", "title": "新点" }),
                "NOT_FOUND",
                "未找到课程",
            ),
            (
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "parent_id": "missing", "title": "新点" }),
                "NOT_FOUND",
                "未找到父知识点",
            ),
            (
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "parent_id": "kp3", "title": "新点" }),
                "CONFLICT",
                "父知识点不属于该课程",
            ),
            (
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "title": "线性表" }),
                "CONFLICT",
                "同名知识点",
            ),
            (
                "propose_update_note",
                json!({ "note_id": "missing", "content": "x" }),
                "NOT_FOUND",
                "未找到笔记",
            ),
            (
                "propose_update_note",
                json!({ "note_id": "n1", "content": "链表正文" }),
                "VALIDATION_FAILED",
                "笔记内容与现有内容相同，无需改写",
            ),
            (
                "propose_create_relation",
                json!({
                    "source_point_id": "missing",
                    "target_point_id": "kp2",
                    "relation_type": "related"
                }),
                "NOT_FOUND",
                "未找到源知识点",
            ),
            (
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "missing",
                    "relation_type": "related"
                }),
                "NOT_FOUND",
                "未找到目标知识点",
            ),
            (
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp1",
                    "relation_type": "related"
                }),
                "CONFLICT",
                "不能把知识点关联到自身",
            ),
            (
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "nope"
                }),
                "NOT_FOUND",
                "未找到关联类型",
            ),
            (
                "propose_attach_tag",
                json!({ "note_id": "missing", "tag_id": "t1" }),
                "NOT_FOUND",
                "未找到笔记",
            ),
            (
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_id": "missing" }),
                "NOT_FOUND",
                "未找到标签",
            ),
        ];
        for (tool, value, code, needle) in cases {
            let message = expect_rejected(propose(&conn, tool, value, &mut created), code);
            assert!(message.contains(needle), "{tool}: {message}");
        }

        let long_description = "字".repeat(501);
        let message = expect_rejected(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "related",
                    "description": long_description
                }),
                &mut created,
            ),
            "VALIDATION_FAILED",
        );
        assert!(message.contains("关联描述不能超过 500 个字符"), "{message}");

        conn.execute_batch(
            "
            INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
            VALUES ('r-existing', 'kp1', 'kp2', 'related', '', '2026-01-01T00:00:00Z');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't1');
            ",
        )
        .expect("写入既有关系与标签失败");

        let message = expect_rejected(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "related"
                }),
                &mut created,
            ),
            "CONFLICT",
        );
        assert!(message.contains("已存在该类型的关联"), "{message}");
        let message = expect_rejected(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp2",
                    "target_point_id": "kp1",
                    "relation_type": "related"
                }),
                &mut created,
            ),
            "CONFLICT",
        );
        assert!(message.contains("已存在该类型的关联"), "{message}");
        let message = expect_rejected(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_id": "t1" }),
                &mut created,
            ),
            "CONFLICT",
        );
        assert!(message.contains("该笔记已绑定该标签"), "{message}");

        assert_eq!(created, 0);
        assert_eq!(count_all(&conn, "chat_actions"), 0, "校验失败不应创建提案");
        assert_eq!(count_all(&conn, "knowledge_points"), 3);
        assert_eq!(count_all(&conn, "knowledge_relations"), 1);
        assert_eq!(count_all(&conn, "note_tags"), 1);
        assert_eq!(count_all(&conn, "tags"), 2);
        assert_eq!(count_all(&conn, "notes"), 1);
    }

    #[test]
    fn proposal_dedupe_limit_and_applied_conflict_rules() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let first_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "整理稿", "reason": "理由一" }),
                &mut created,
            ),
            true,
        );
        assert_eq!(created, 1);
        let duplicate_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": "链表笔记",
                    "content": "整理稿",
                    "reason": "理由二"
                }),
                &mut created,
            ),
            false,
        );
        assert_eq!(duplicate_id, first_id, "reason 不参与去重且标题规范化后一致");
        assert_eq!(created, 1);
        assert_eq!(count_all(&conn, "chat_actions"), 1);

        let rejected = reject_action(&conn, &first_id).expect("拒绝动作失败");
        assert_eq!(rejected.status, "rejected");
        let second_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "整理稿" }),
                &mut created,
            ),
            true,
        );
        assert_ne!(second_id, first_id, "rejected 不参与去重，应新建 pending");
        assert_eq!(created, 2);
        assert_eq!(count_all(&conn, "chat_actions"), 2);

        let applied = apply_action(&conn, &second_id, None).expect("应用第二条提案失败");
        assert_eq!(applied.status, "applied");
        conn.execute(
            "UPDATE notes SET content = '链表正文' WHERE id = 'n1'",
            [],
        )
        .expect("模拟外部恢复笔记正文失败");
        let message = expect_rejected(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "整理稿" }),
                &mut created,
            ),
            "CONFLICT",
        );
        assert_eq!(message, "相同提案已应用，无需重复创建");
        assert_eq!(count_all(&conn, "chat_actions"), 2);

        let mut last_id = String::new();
        let mut last_value = Value::Null;
        for index in 0..8 {
            let value = json!({ "course_id": "c1", "title": format!("新增知识点{index}") });
            last_id = expect_pending(
                propose(&conn, "propose_create_knowledge_point", value.clone(), &mut created),
                true,
            );
            last_value = value;
        }
        assert_eq!(created, MAX_PROPOSALS_PER_RUN);
        let deduped_at_limit = expect_pending(
            propose(&conn, "propose_create_knowledge_point", last_value, &mut created),
            false,
        );
        assert_eq!(deduped_at_limit, last_id, "pending 去重不触发上限");
        assert_eq!(created, MAX_PROPOSALS_PER_RUN);
        let message = expect_rejected(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "title": "第十一个新点" }),
                &mut created,
            ),
            "LIMIT_EXCEEDED",
        );
        assert!(message.contains("上限"), "{message}");
        assert_eq!(count_all(&conn, "chat_actions"), 10);
        assert_eq!(count_all(&conn, "knowledge_points"), 3, "提案不应创建知识点");
    }

    #[test]
    fn update_note_conflict_keeps_pending_and_allows_retry_after_restore() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;
        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "改写正文" }),
                &mut created,
            ),
            true,
        );

        conn.execute("UPDATE notes SET content = '外部修改' WHERE id = 'n1'", [])
            .expect("模拟外部修改失败");
        let error = apply_action(&conn, &action_id, None).expect_err("快照不一致应冲突");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        let pending = load(&conn, &action_id);
        assert_eq!(pending.status, "pending");
        assert_eq!(pending.decided_at, None);
        assert_eq!(pending.result, Value::Null);
        assert_eq!(pending.undo, Value::Null);
        assert!(
            pending
                .error_message
                .as_deref()
                .is_some_and(|message| message.contains("笔记内容已发生变化")),
            "{:?}",
            pending.error_message
        );
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "外部修改".to_string()),
            "冲突不应修改业务表"
        );

        conn.execute(
            "UPDATE notes SET content = '链表正文', title = '外部标题' WHERE id = 'n1'",
            [],
        )
        .expect("模拟外部修改标题失败");
        let error = apply_action(&conn, &action_id, None).expect_err("标题变化应冲突");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert_eq!(load(&conn, &action_id).status, "pending");

        conn.execute("UPDATE notes SET title = '链表笔记' WHERE id = 'n1'", [])
            .expect("恢复笔记标题失败");
        let applied = apply_action(&conn, &action_id, None).expect("恢复快照后应可应用");
        assert_eq!(applied.status, "applied");
        assert_eq!(applied.error_message, None);
        assert!(applied.decided_at.is_some());
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "改写正文".to_string())
        );
    }

    #[test]
    fn apply_conflicts_for_changed_targets_keep_pending_and_business_tables() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let relation_action = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "prerequisite"
                }),
                &mut created,
            ),
            true,
        );
        conn.execute(
            "INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
             VALUES ('r-duplicate', 'kp1', 'kp2', 'prerequisite', '', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入重复关系失败");
        let error = apply_action(&conn, &relation_action, None).expect_err("重复关系应冲突");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        let pending = load(&conn, &relation_action);
        assert_eq!(pending.status, "pending");
        assert_eq!(pending.decided_at, None);
        assert!(pending.error_message.is_some());
        assert_eq!(count_all(&conn, "knowledge_relations"), 1);

        let tag_action = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_id": "t1" }),
                &mut created,
            ),
            true,
        );
        conn.execute("DELETE FROM tags WHERE id = 't1'", [])
            .expect("删除目标标签失败");
        let error = apply_action(&conn, &tag_action, None).expect_err("标签已删除应冲突");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        let pending = load(&conn, &tag_action);
        assert_eq!(pending.status, "pending");
        assert_eq!(pending.decided_at, None);
        assert!(pending.error_message.as_deref().is_some_and(|m| m.contains("标签")));
        assert_eq!(count_all(&conn, "note_tags"), 0);
        assert_eq!(count_all(&conn, "tags"), 1);

        let point_action = expect_pending(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "parent_id": "kp2", "title": "BST" }),
                &mut created,
            ),
            true,
        );
        conn.execute("DELETE FROM knowledge_points WHERE id = 'kp2'", [])
            .expect("删除父知识点失败");
        let error = apply_action(&conn, &point_action, None).expect_err("父知识点已删除应冲突");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        let pending = load(&conn, &point_action);
        assert_eq!(pending.status, "pending");
        assert_eq!(pending.decided_at, None);
        assert!(
            pending
                .error_message
                .as_deref()
                .is_some_and(|m| m.contains("父知识点不存在")),
            "{:?}",
            pending.error_message
        );
        assert_eq!(count_all(&conn, "knowledge_points"), 2, "失败不应创建知识点");
    }

    #[test]
    fn apply_execution_failure_rolls_back_business_writes_and_marks_failed() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": "新标题",
                    "content": "问题 :: 答案 #card"
                }),
                &mut created,
            ),
            true,
        );
        conn.execute_batch(
            "CREATE TRIGGER forced_sync_failure BEFORE INSERT ON review_cards
             BEGIN SELECT RAISE(ABORT, 'forced sync failure'); END;",
        )
        .expect("创建失败触发器失败");

        let error = apply_action(&conn, &action_id, None).expect_err("同步卡片失败应报错");
        assert!(error.contains("forced sync failure"), "{error}");
        let failed = load(&conn, &action_id);
        assert_eq!(failed.status, "failed");
        assert!(failed.decided_at.is_some());
        assert_eq!(failed.updated_at, failed.decided_at.clone().unwrap());
        assert!(
            failed
                .error_message
                .as_deref()
                .is_some_and(|message| !message.is_empty()),
            "失败应写入中文原因"
        );
        assert_eq!(failed.result, Value::Null);
        assert_eq!(failed.undo, Value::Null);
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "链表正文".to_string()),
            "失败应回滚笔记修改"
        );
        assert_eq!(count_all(&conn, "review_cards"), 0);
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);
        assert_eq!(rag_status(&conn), "ready", "失败不应触发索引变脏");

        let error = apply_action(&conn, &action_id, None).expect_err("failed 后不可重试");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let error = reject_action(&conn, &action_id).expect_err("failed 后不可拒绝");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");

        conn.execute_batch(
            "DROP TRIGGER forced_sync_failure;
             CREATE TRIGGER forced_rag_failure BEFORE INSERT ON rag_dirty_sources
             BEGIN SELECT RAISE(ABORT, 'forced rag failure'); END;",
        )
        .expect("替换失败触发器失败");
        let second_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": "第二次改写",
                    "content": "问题二 :: 答案二 #card"
                }),
                &mut created,
            ),
            true,
        );
        let error = apply_action(&conn, &second_id, None).expect_err("索引钩子失败应报错");
        assert!(error.contains("forced rag failure"), "{error}");
        let failed = load(&conn, &second_id);
        assert_eq!(failed.status, "failed");
        assert!(failed.decided_at.is_some());
        assert!(
            failed
                .error_message
                .as_deref()
                .is_some_and(|message| !message.is_empty())
        );
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "链表正文".to_string()),
            "钩子失败应回滚笔记修改"
        );
        assert_eq!(count_all(&conn, "review_cards"), 0, "钩子失败应回滚卡片同步");
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);
        assert_eq!(rag_status(&conn), "ready");
    }

    #[test]
    fn reject_action_marks_rejected_without_touching_business_tables() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "新正文" }),
                &mut created,
            ),
            true,
        );
        let rejected = reject_action(&conn, &action_id).expect("拒绝动作失败");
        assert_eq!(rejected.status, "rejected");
        assert!(rejected.decided_at.is_some());
        assert_eq!(rejected.updated_at, rejected.decided_at.clone().unwrap());
        assert_eq!(rejected.error_message, None);
        assert_eq!(rejected.result, Value::Null);
        assert_eq!(rejected.undo, Value::Null);
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "链表正文".to_string()),
            "拒绝不应修改业务表"
        );

        let error = reject_action(&conn, &action_id).expect_err("重复拒绝应报错");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let error = apply_action(&conn, &action_id, None).expect_err("拒绝后不可应用");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");

        let conflicted_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "另一正文" }),
                &mut created,
            ),
            true,
        );
        conn.execute("UPDATE notes SET content = '外部修改' WHERE id = 'n1'", [])
            .expect("模拟外部修改失败");
        let error = apply_action(&conn, &conflicted_id, None).expect_err("冲突应失败");
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(load(&conn, &conflicted_id).error_message.is_some());
        let rejected_after_conflict =
            reject_action(&conn, &conflicted_id).expect("pending 冲突后应可拒绝");
        assert_eq!(rejected_after_conflict.status, "rejected");
        assert_eq!(rejected_after_conflict.error_message, None);
        assert_eq!(rejected_after_conflict.result, Value::Null);
        assert_eq!(rejected_after_conflict.undo, Value::Null);

        for invalid in ["", "   ", "missing"] {
            assert!(
                reject_action(&conn, invalid)
                    .expect_err("不存在应报错")
                    .starts_with("ACTION_NOT_FOUND:")
            );
            assert!(
                apply_action(&conn, invalid, None)
                    .expect_err("不存在应报错")
                    .starts_with("ACTION_NOT_FOUND:")
            );
            assert!(
                undo_action(&conn, invalid, None)
                    .expect_err("不存在应报错")
                    .starts_with("ACTION_NOT_FOUND:")
            );
        }
    }

    #[test]
    fn undo_create_knowledge_point_removes_point_and_refreshes_index_hooks() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "parent_id": "kp1", "title": "队列" }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &action_id, None).expect("应用创建知识点失败");
        let created_id = applied.result["created_id"]
            .as_str()
            .expect("应返回 created_id")
            .to_string();
        assert_eq!(rag_status(&conn), "stale");

        conn.execute_batch(
            "DELETE FROM rag_dirty_sources;
             UPDATE rag_index_status SET status = 'ready' WHERE profile_id = 'p-hook';",
        )
        .expect("重置索引状态失败");

        let undone = undo_action(&conn, &action_id, None).expect("撤销创建知识点失败");
        assert_eq!(undone.status, "undone");
        assert!(undone.decided_at.is_some());
        assert_eq!(undone.updated_at, undone.decided_at.clone().unwrap());
        assert_eq!(undone.result, applied.result);
        assert_eq!(undone.undo, applied.undo);
        assert_eq!(undone.error_message, None);

        assert!(
            knowledge_point::find_point(&conn, &created_id)
                .expect("查询知识点失败")
                .is_none(),
            "撤销后知识点应被删除"
        );
        assert_eq!(count_all(&conn, "knowledge_points"), 3);
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);
        assert_eq!(rag_status(&conn), "stale", "撤销应触发索引钩子");
    }

    #[test]
    fn undo_update_note_restores_note_cards_and_index_hooks() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        conn.execute("UPDATE notes SET content = '旧问题 :: 旧答案 #card' WHERE id = 'n1'", [])
            .expect("预置旧卡片正文失败");
        crate::review::sync::sync_note_cards(
            &conn,
            "n1",
            "旧问题 :: 旧答案 #card",
            chrono::Utc::now(),
        )
        .expect("同步旧卡片失败");
        let old_card_id: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = 'n1' AND status = 'active'",
                [],
                |row| row.get(0),
            )
            .expect("读取旧卡片失败");
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": "链表笔记（改写）",
                    "content": "新问题 :: 新答案 #card"
                }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &action_id, None).expect("应用改写笔记失败");
        assert_eq!(
            note_row(&conn, "n1"),
            (
                "链表笔记（改写）".to_string(),
                "新问题 :: 新答案 #card".to_string()
            )
        );
        assert_eq!(
            active_cards(&conn, "n1"),
            vec![("新问题".to_string(), "新答案".to_string())]
        );
        assert_eq!(rag_status(&conn), "stale");

        conn.execute_batch(
            "DELETE FROM rag_dirty_sources;
             UPDATE rag_index_status SET status = 'ready' WHERE profile_id = 'p-hook';",
        )
        .expect("重置索引状态失败");

        let undone = undo_action(&conn, &action_id, None).expect("撤销改写笔记失败");
        assert_eq!(undone.status, "undone");
        assert_eq!(undone.result, applied.result);
        assert_eq!(undone.undo, applied.undo);
        assert_eq!(undone.error_message, None);
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "旧问题 :: 旧答案 #card".to_string()),
            "撤销应恢复 before 快照"
        );
        assert_eq!(
            active_cards(&conn, "n1"),
            vec![("旧问题".to_string(), "旧答案".to_string())],
            "旧卡片应恢复为活动状态"
        );
        let (old_status, old_orphaned_at): (String, Option<String>) = conn
            .query_row(
                "SELECT status, orphaned_at FROM review_cards WHERE id = ?1",
                params![old_card_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取旧卡片状态失败");
        assert_eq!(old_status, "active");
        assert_eq!(old_orphaned_at, None);
        assert_eq!(count_all(&conn, "review_cards"), 1, "同块卡片应复用原记录恢复");

        let (kind, source_id): (String, String) = conn
            .query_row(
                "SELECT source_kind, source_id FROM rag_dirty_sources WHERE profile_id = 'p-hook'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("撤销应重新写入笔记脏源");
        assert_eq!(kind, "note");
        assert_eq!(source_id, "n1");
        assert_eq!(rag_status(&conn), "stale");
    }

    #[test]
    fn undo_create_relation_deletes_relation_and_clears_suggestion() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "prerequisite"
                }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &action_id, None).expect("应用创建关联失败");
        let relation_id = applied.result["relation_id"]
            .as_str()
            .expect("应返回 relation_id")
            .to_string();
        conn.execute(
            "INSERT INTO relation_suggestions
                (id, source_id, target_id, relation_type, score, reasons, status, created_at, updated_at)
             VALUES ('s-rel', 'kp1', 'kp2', 'related', 0.9, '[]', 'pending',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入关联建议失败");

        let undone = undo_action(&conn, &action_id, None).expect("撤销创建关联失败");
        assert_eq!(undone.status, "undone");
        assert_eq!(undone.result, applied.result);
        assert_eq!(undone.undo, applied.undo);
        assert!(
            relation::find_relation(&conn, &relation_id)
                .expect("查询关联失败")
                .is_none(),
            "撤销后关联应被删除"
        );
        assert_eq!(count_all(&conn, "knowledge_relations"), 0);
        assert_eq!(count_all(&conn, "relation_suggestions"), 0, "撤销应清理关联建议");
    }

    #[test]
    fn undo_attach_tag_detaches_and_removes_only_unreferenced_created_tag() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let existing_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "考研" }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &existing_id, None).expect("应用已有标签失败");
        assert_eq!(applied.result["tag_created"], json!(false));
        assert_eq!(count_all(&conn, "note_tags"), 1);
        let undone = undo_action(&conn, &existing_id, None).expect("撤销已有标签失败");
        assert_eq!(undone.status, "undone");
        assert_eq!(undone.result, applied.result);
        assert_eq!(undone.undo, applied.undo);
        assert_eq!(count_all(&conn, "note_tags"), 0);
        assert!(
            tag::find_tag(&conn, "t1").expect("查询标签失败").is_some(),
            "既有标签不应被删除"
        );

        let new_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "dp" }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &new_id, None).expect("应用新建标签失败");
        let new_tag_id = applied.result["tag_id"]
            .as_str()
            .expect("应返回 tag_id")
            .to_string();
        assert_eq!(applied.result["tag_created"], json!(true));
        let undone = undo_action(&conn, &new_id, None).expect("撤销新建标签失败");
        assert_eq!(undone.status, "undone");
        assert_eq!(count_all(&conn, "note_tags"), 0);
        assert!(
            tag::find_tag(&conn, &new_tag_id)
                .expect("查询标签失败")
                .is_none(),
            "无引用的新建标签应随撤销删除"
        );
        assert_eq!(count_all(&conn, "tags"), 2);

        let shared_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "树" }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &shared_id, None).expect("应用共享标签失败");
        let shared_tag_id = applied.result["tag_id"]
            .as_str()
            .expect("应返回 tag_id")
            .to_string();
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n2', 'kp1', '树笔记', '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入第二条笔记失败");
        conn.execute(
            "INSERT INTO note_tags (note_id, tag_id) VALUES ('n2', ?1)",
            params![shared_tag_id],
        )
        .expect("写入其他笔记引用失败");
        let undone = undo_action(&conn, &shared_id, None).expect("撤销共享标签失败");
        assert_eq!(undone.status, "undone");
        let remaining: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM note_tags WHERE tag_id = ?1",
                params![shared_tag_id],
                |row| row.get(0),
            )
            .expect("统计标签引用失败");
        assert_eq!(remaining, 1);
        assert!(
            tag::find_tag(&conn, &shared_tag_id)
                .expect("查询标签失败")
                .is_some(),
            "仍被其他笔记引用的新建标签应保留"
        );
    }

    #[test]
    fn undo_conflicts_keep_applied_and_do_not_modify_data() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let point_action = expect_pending(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "title": "撤销测试点" }),
                &mut created,
            ),
            true,
        );
        let point_applied = apply_action(&conn, &point_action, None).expect("应用创建知识点失败");
        let point_id = point_applied.result["created_id"]
            .as_str()
            .expect("应返回 created_id")
            .to_string();

        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n-guard', ?1, '引用笔记', '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            params![point_id],
        )
        .expect("写入引用笔记失败");
        let error = assert_undo_failed(&conn, &point_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("子知识点、笔记或关联"), "{error}");
        assert_eq!(count_all(&conn, "knowledge_points"), 4);
        assert_eq!(count_all(&conn, "notes"), 2);
        conn.execute("DELETE FROM notes WHERE id = 'n-guard'", [])
            .expect("清理引用笔记失败");

        conn.execute(
            "INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
             VALUES ('r-guard', 'kp1', ?1, 'related', '', '2026-01-01T00:00:00Z')",
            params![point_id],
        )
        .expect("写入引用关联失败");
        let error = assert_undo_failed(&conn, &point_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert_eq!(count_all(&conn, "knowledge_relations"), 1);
        conn.execute("DELETE FROM knowledge_relations WHERE id = 'r-guard'", [])
            .expect("清理引用关联失败");

        conn.execute(
            "INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES ('kp-guard', 'c1', ?1, '子知识点', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            params![point_id],
        )
        .expect("写入子知识点失败");
        let error = assert_undo_failed(&conn, &point_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert_eq!(count_all(&conn, "knowledge_points"), 5);
        conn.execute("DELETE FROM knowledge_points WHERE id = 'kp-guard'", [])
            .expect("清理子知识点失败");

        let undone = undo_action(&conn, &point_action, None).expect("清理依赖后应可撤销");
        assert_eq!(undone.status, "undone");
        assert!(
            knowledge_point::find_point(&conn, &point_id)
                .expect("查询知识点失败")
                .is_none()
        );

        let gone_action = expect_pending(
            propose(
                &conn,
                "propose_create_knowledge_point",
                json!({ "course_id": "c1", "title": "外部删除点" }),
                &mut created,
            ),
            true,
        );
        let gone_applied = apply_action(&conn, &gone_action, None).expect("应用创建知识点失败");
        let gone_id = gone_applied.result["created_id"]
            .as_str()
            .expect("应返回 created_id")
            .to_string();
        conn.execute("DELETE FROM knowledge_points WHERE id = ?1", params![gone_id])
            .expect("模拟外部删除知识点失败");
        let error = assert_undo_failed(&conn, &gone_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("知识点不存在"), "{error}");

        let note_action = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "title": "新标题", "content": "新正文" }),
                &mut created,
            ),
            true,
        );
        apply_action(&conn, &note_action, None).expect("应用改写笔记失败");
        conn.execute("UPDATE notes SET content = '外部修改' WHERE id = 'n1'", [])
            .expect("模拟外部修改笔记失败");
        let error = assert_undo_failed(&conn, &note_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("笔记内容已发生变化"), "{error}");
        assert_eq!(
            note_row(&conn, "n1"),
            ("新标题".to_string(), "外部修改".to_string()),
            "冲突不应改写笔记"
        );

        let update_missing_action = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "删除前改写" }),
                &mut created,
            ),
            true,
        );
        apply_action(&conn, &update_missing_action, None).expect("应用改写笔记失败");

        let relation_action = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "prerequisite"
                }),
                &mut created,
            ),
            true,
        );
        let relation_applied =
            apply_action(&conn, &relation_action, None).expect("应用创建关联失败");
        let relation_id = relation_applied.result["relation_id"]
            .as_str()
            .expect("应返回 relation_id")
            .to_string();
        conn.execute(
            "DELETE FROM knowledge_relations WHERE id = ?1",
            params![relation_id],
        )
        .expect("模拟外部删除关联失败");
        let error = assert_undo_failed(&conn, &relation_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("关联不存在"), "{error}");

        let tag_action = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "考研" }),
                &mut created,
            ),
            true,
        );
        apply_action(&conn, &tag_action, None).expect("应用已有标签失败");
        conn.execute(
            "DELETE FROM note_tags WHERE note_id = 'n1' AND tag_id = 't1'",
            [],
        )
        .expect("模拟外部解绑标签失败");
        let error = assert_undo_failed(&conn, &tag_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("绑定已不存在"), "{error}");

        let tag_gone_action = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "外部删除标签" }),
                &mut created,
            ),
            true,
        );
        let tag_gone_applied =
            apply_action(&conn, &tag_gone_action, None).expect("应用新建标签失败");
        let tag_gone_id = tag_gone_applied.result["tag_id"]
            .as_str()
            .expect("应返回 tag_id")
            .to_string();
        conn.execute(
            "DELETE FROM note_tags WHERE tag_id = ?1",
            params![tag_gone_id],
        )
        .expect("清理标签绑定失败");
        conn.execute("DELETE FROM tags WHERE id = ?1", params![tag_gone_id])
            .expect("模拟外部删除标签失败");
        let error = assert_undo_failed(&conn, &tag_gone_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("标签不存在"), "{error}");

        let note_missing_action = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "DP" }),
                &mut created,
            ),
            true,
        );
        apply_action(&conn, &note_missing_action, None).expect("应用已有标签失败");
        conn.execute("DELETE FROM notes WHERE id = 'n1'", [])
            .expect("模拟外部删除笔记失败");
        let error = assert_undo_failed(&conn, &update_missing_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("笔记不存在"), "{error}");
        let error = assert_undo_failed(&conn, &note_missing_action);
        assert!(error.starts_with("ACTION_CONFLICT:"), "{error}");
        assert!(error.contains("笔记不存在"), "{error}");
    }

    #[test]
    fn undo_enforces_state_machine() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let pending_id = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "related"
                }),
                &mut created,
            ),
            true,
        );
        let pending_before = load(&conn, &pending_id);
        let error = undo_action(&conn, &pending_id, None).expect_err("pending 不可撤销");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let pending_after = load(&conn, &pending_id);
        assert_eq!(pending_after.status, "pending");
        assert_eq!(pending_after.updated_at, pending_before.updated_at);
        assert_eq!(pending_after.decided_at, None);

        let rejected_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "考研" }),
                &mut created,
            ),
            true,
        );
        reject_action(&conn, &rejected_id).expect("拒绝动作失败");
        let error = undo_action(&conn, &rejected_id, None).expect_err("rejected 不可撤销");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        assert_eq!(load(&conn, &rejected_id).status, "rejected");

        let failed_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({ "note_id": "n1", "content": "问题 :: 答案 #card" }),
                &mut created,
            ),
            true,
        );
        conn.execute_batch(
            "CREATE TRIGGER forced_apply_failure BEFORE INSERT ON review_cards
             BEGIN SELECT RAISE(ABORT, 'forced apply failure'); END;",
        )
        .expect("创建失败触发器失败");
        let error = apply_action(&conn, &failed_id, None).expect_err("应用应失败");
        assert!(error.contains("forced apply failure"), "{error}");
        conn.execute_batch("DROP TRIGGER forced_apply_failure;")
            .expect("删除失败触发器失败");
        assert_eq!(load(&conn, &failed_id).status, "failed");
        let error = undo_action(&conn, &failed_id, None).expect_err("failed 不可撤销");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");

        let undone_id = expect_pending(
            propose(
                &conn,
                "propose_create_relation",
                json!({
                    "source_point_id": "kp1",
                    "target_point_id": "kp2",
                    "relation_type": "prerequisite"
                }),
                &mut created,
            ),
            true,
        );
        apply_action(&conn, &undone_id, None).expect("应用创建关联失败");
        let undone = undo_action(&conn, &undone_id, None).expect("撤销创建关联失败");
        assert_eq!(undone.status, "undone");
        assert_eq!(count_all(&conn, "knowledge_relations"), 0);

        let error = undo_action(&conn, &undone_id, None).expect_err("undone 不可重复撤销");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let error = apply_action(&conn, &undone_id, None).expect_err("undone 不可应用");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        let error = reject_action(&conn, &undone_id).expect_err("undone 不可拒绝");
        assert!(error.starts_with("ACTION_ALREADY_DECIDED:"), "{error}");
        assert_eq!(count_all(&conn, "knowledge_relations"), 0, "业务表只应撤销一次");
    }

    #[test]
    fn undo_execution_failure_rolls_back_business_changes_and_keeps_applied() {
        let conn = test_conn();
        seed(&conn);
        seed_rag(&conn);
        conn.execute("UPDATE notes SET content = '旧问 :: 旧答 #card' WHERE id = 'n1'", [])
            .expect("预置旧卡片正文失败");
        crate::review::sync::sync_note_cards(
            &conn,
            "n1",
            "旧问 :: 旧答 #card",
            chrono::Utc::now(),
        )
        .expect("同步旧卡片失败");
        let old_card_id: String = conn
            .query_row(
                "SELECT id FROM review_cards WHERE note_id = 'n1' AND status = 'active'",
                [],
                |row| row.get(0),
            )
            .expect("读取旧卡片失败");
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_update_note",
                json!({
                    "note_id": "n1",
                    "title": "新标题",
                    "content": "新问 :: 新答 #card"
                }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &action_id, None).expect("应用改写笔记失败");
        conn.execute_batch(
            "DELETE FROM rag_dirty_sources;
             UPDATE rag_index_status SET status = 'ready' WHERE profile_id = 'p-hook';
             CREATE TRIGGER forced_undo_failure BEFORE INSERT ON rag_dirty_sources
             BEGIN SELECT RAISE(ABORT, 'forced undo failure'); END;",
        )
        .expect("创建撤销失败触发器失败");

        let error = assert_undo_failed(&conn, &action_id);
        assert!(error.contains("forced undo failure"), "{error}");
        assert_eq!(
            note_row(&conn, "n1"),
            ("新标题".to_string(), "新问 :: 新答 #card".to_string()),
            "撤销失败应回滚笔记恢复"
        );
        assert_eq!(
            active_cards(&conn, "n1"),
            vec![("新问".to_string(), "新答".to_string())],
            "撤销失败应回滚卡片同步"
        );
        let (old_status, old_orphaned_at): (String, Option<String>) = conn
            .query_row(
                "SELECT status, orphaned_at FROM review_cards WHERE id = ?1",
                params![old_card_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取旧卡片状态失败");
        assert_eq!(old_status, "active");
        assert_eq!(old_orphaned_at, None);
        assert_eq!(count_all(&conn, "review_cards"), 1);
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 0);
        assert_eq!(rag_status(&conn), "ready");
        assert_eq!(load(&conn, &action_id).error_message, None);

        conn.execute_batch("DROP TRIGGER forced_undo_failure;")
            .expect("删除撤销失败触发器失败");
        let undone = undo_action(&conn, &action_id, None).expect("移除故障后应可撤销");
        assert_eq!(undone.status, "undone");
        assert_eq!(undone.result, applied.result);
        assert_eq!(undone.undo, applied.undo);
        assert_eq!(
            note_row(&conn, "n1"),
            ("链表笔记".to_string(), "旧问 :: 旧答 #card".to_string())
        );
        assert_eq!(
            active_cards(&conn, "n1"),
            vec![("旧问".to_string(), "旧答".to_string())]
        );
        assert_eq!(count_all(&conn, "rag_dirty_sources"), 1);
        assert_eq!(rag_status(&conn), "stale");
    }

    #[test]
    fn undo_attach_tag_failure_rolls_back_detach_when_tag_delete_fails() {
        let conn = test_conn();
        seed(&conn);
        let mut created = 0;

        let action_id = expect_pending(
            propose(
                &conn,
                "propose_attach_tag",
                json!({ "note_id": "n1", "tag_name": "回滚标签" }),
                &mut created,
            ),
            true,
        );
        let applied = apply_action(&conn, &action_id, None).expect("应用新建标签失败");
        let tag_id = applied.result["tag_id"]
            .as_str()
            .expect("应返回 tag_id")
            .to_string();
        conn.execute_batch(
            "CREATE TRIGGER forced_tag_delete BEFORE DELETE ON tags
             BEGIN SELECT RAISE(ABORT, 'forced tag delete'); END;",
        )
        .expect("创建删除失败触发器失败");

        let error = assert_undo_failed(&conn, &action_id);
        assert!(error.contains("forced tag delete"), "{error}");
        assert_eq!(count_all(&conn, "note_tags"), 1, "撤销失败应回滚解绑");
        assert!(
            tag::find_tag(&conn, &tag_id).expect("查询标签失败").is_some(),
            "标签删除失败后应仍存在"
        );

        conn.execute_batch("DROP TRIGGER forced_tag_delete;")
            .expect("删除失败触发器失败");
        let undone = undo_action(&conn, &action_id, None).expect("移除故障后应可撤销");
        assert_eq!(undone.status, "undone");
        assert_eq!(count_all(&conn, "note_tags"), 0);
        assert!(
            tag::find_tag(&conn, &tag_id)
                .expect("查询标签失败")
                .is_none()
        );
    }
}
