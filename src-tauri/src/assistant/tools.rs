//! 助手工具注册表与只读工具（B1 / B0 冻结协议 §4）。

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde_json::{json, Map, Value};

use crate::assistant::prompt::{
    compose_source_label, lookup_course_name, lookup_note_title, lookup_point_title,
    truncate_chars,
};
use crate::commands::{course, knowledge_point, note, rag, relation, tag};
use crate::models::note::Note;
use crate::models::rag::BackendSettings;
use crate::rag::embedding::EmbeddingEngineRegistry;

pub const MAX_TOOL_RESULT_CHARS: usize = 4000;
pub const MAX_LIST_ITEMS: usize = 200;
pub const GET_NOTE_MAX_CONTENT_CHARS: usize = 12000;
pub const RETRIEVE_SNIPPET_MAX_CHARS: usize = 500;
pub const MAX_TOOL_MESSAGE_CHARS: usize = 200;
pub const MAX_UNKNOWN_TOOL_NAME_CHARS: usize = 80;

const RETRIEVE_NOTES_DEFAULT_TOP_K: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolTier {
    Read,
    Proposal,
}

impl ToolTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Proposal => "proposal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
}

impl ToolError {
    pub fn invalid_arguments(reason: impl AsRef<str>) -> Self {
        Self {
            code: "INVALID_ARGUMENTS",
            message: bound_message(format!("参数校验失败：{}", reason.as_ref())),
        }
    }

    pub fn unknown_tool(name: &str) -> Self {
        Self {
            code: "UNKNOWN_TOOL",
            message: bound_message(format!(
                "未知工具：{}",
                truncate_chars(name, MAX_UNKNOWN_TOOL_NAME_CHARS)
            )),
        }
    }

    pub fn not_found(entity: &str, id: &str) -> Self {
        Self {
            code: "NOT_FOUND",
            message: bound_message(format!("未找到{entity}：{}", sanitize_identifier(id))),
        }
    }

    pub fn internal() -> Self {
        Self {
            code: "INTERNAL_ERROR",
            message: "工具执行失败，请稍后重试".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValidatedArgument {
    String(String),
    Integer(i64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolArguments {
    values: BTreeMap<String, ValidatedArgument>,
}

impl ToolArguments {
    pub fn string(&self, name: &str) -> Option<&str> {
        match self.values.get(name) {
            Some(ValidatedArgument::String(value)) => Some(value.as_str()),
            _ => None,
        }
    }

    pub fn integer(&self, name: &str) -> Option<i64> {
        match self.values.get(name) {
            Some(ValidatedArgument::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    /// 规范化后的参数对象（字符串已 trim，缺省整数已填充，按字段名升序）。
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        for (name, value) in &self.values {
            let value = match value {
                ValidatedArgument::String(text) => Value::String(text.clone()),
                ValidatedArgument::Integer(number) => json!(*number),
            };
            object.insert(name.clone(), value);
        }
        Value::Object(object)
    }
}

pub type ToolExecutor =
    for<'a, 'b, 'c> fn(&'a ToolContext<'b>, &'c ToolArguments) -> Result<String, ToolError>;

pub struct ToolContext<'a> {
    pub conn: &'a Connection,
    pub registry: &'a EmbeddingEngineRegistry,
    pub settings: &'a BackendSettings,
    pub target_note_id: Option<&'a str>,
}

impl ToolContext<'_> {
    /// 提案目标保护：存在显式整理目标时，`propose_update_note` 只能提交该目标笔记。
    pub fn ensure_proposal_target_allowed(
        &self,
        tool_name: &str,
        arguments: &ToolArguments,
    ) -> Result<(), ToolError> {
        if tool_name != "propose_update_note" {
            return Ok(());
        }
        let Some(target_id) = self
            .target_note_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
        else {
            return Ok(());
        };
        let proposed_id = arguments.string("note_id").unwrap_or("").trim();
        if proposed_id == target_id {
            return Ok(());
        }
        let raw_title = lookup_note_title(self.conn, Some(target_id))
            .unwrap_or_else(|| "目标笔记".to_string());
        let single_line = raw_title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = truncate_chars(&single_line, 80);
        let display_title = if title.is_empty() {
            "目标笔记".to_string()
        } else {
            title
        };
        Err(ToolError {
            code: "VALIDATION_FAILED",
            message: bound_message(format!(
                "当前整理目标为 @{display_title}，只能改写目标笔记"
            )),
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum ToolFieldKind {
    String {
        min_length: usize,
        max_length: Option<usize>,
    },
    Integer {
        min: i64,
        max: i64,
        default: Option<i64>,
    },
}

#[derive(Debug, Clone, Copy)]
struct ToolField {
    name: &'static str,
    description: &'static str,
    kind: ToolFieldKind,
    required: bool,
}

const fn string_field(
    name: &'static str,
    description: &'static str,
    required: bool,
    min_length: usize,
    max_length: Option<usize>,
) -> ToolField {
    ToolField {
        name,
        description,
        kind: ToolFieldKind::String {
            min_length,
            max_length,
        },
        required,
    }
}

const fn integer_field(
    name: &'static str,
    description: &'static str,
    required: bool,
    min: i64,
    max: i64,
    default: Option<i64>,
) -> ToolField {
    ToolField {
        name,
        description,
        kind: ToolFieldKind::Integer { min, max, default },
        required,
    }
}

const RETRIEVE_NOTES_FIELDS: &[ToolField] = &[
    string_field("query", "检索查询语句，非空。", true, 1, None),
    integer_field("top_k", "返回片段数量，1–12，缺省 8。", false, 1, 12, Some(8)),
];
const GET_NOTE_FIELDS: &[ToolField] = &[string_field("note_id", "笔记 id。", true, 1, None)];
const GET_NOTE_BY_POINT_FIELDS: &[ToolField] = &[string_field(
    "knowledge_point_id",
    "知识点 id。",
    true,
    1,
    None,
)];
const SEARCH_NOTES_FIELDS: &[ToolField] = &[string_field(
    "keyword",
    "搜索关键词，非空。",
    true,
    1,
    None,
)];
const LIST_KNOWLEDGE_POINTS_FIELDS: &[ToolField] = &[string_field(
    "course_id",
    "可选课程 id；省略时列出全部课程的知识点。",
    false,
    1,
    None,
)];
const LIST_RELATIONS_FIELDS: &[ToolField] = &[string_field(
    "knowledge_point_id",
    "知识点 id。",
    true,
    1,
    None,
)];
const EMPTY_FIELDS: &[ToolField] = &[];
const PROPOSE_CREATE_KNOWLEDGE_POINT_FIELDS: &[ToolField] = &[
    string_field("course_id", "所属课程 id。", true, 1, None),
    string_field(
        "parent_id",
        "可选父知识点 id；省略表示顶层。",
        false,
        1,
        None,
    ),
    string_field("title", "知识点标题，1–80 字。", true, 1, Some(80)),
    string_field("description", "可选知识点说明。", false, 0, None),
];
const PROPOSE_UPDATE_NOTE_FIELDS: &[ToolField] = &[
    string_field("note_id", "要改写的笔记 id。", true, 1, None),
    string_field(
        "content",
        "改写后的完整 Markdown 正文，必须与现有正文不同。",
        true,
        0,
        None,
    ),
    string_field(
        "title",
        "可选的新标题，1–100 字；省略表示保持原标题。",
        false,
        1,
        Some(100),
    ),
    string_field(
        "reason",
        "可选改写理由，用于说明修改意图。",
        false,
        0,
        None,
    ),
];
const PROPOSE_CREATE_RELATION_FIELDS: &[ToolField] = &[
    string_field("source_point_id", "源知识点 id。", true, 1, None),
    string_field(
        "target_point_id",
        "目标知识点 id，必须与源知识点不同。",
        true,
        1,
        None,
    ),
    string_field(
        "relation_type",
        "关联类型 id（来自 list_relation_types）。",
        true,
        1,
        None,
    ),
    string_field("description", "可选关联说明。", false, 0, None),
];
const PROPOSE_ATTACH_TAG_FIELDS: &[ToolField] = &[
    string_field("note_id", "笔记 id。", true, 1, None),
    string_field("tag_id", "已有标签 id；与 tag_name 二选一。", false, 1, None),
    string_field(
        "tag_name",
        "标签名（1–30 字）；不存在时将在应用动作时新建。与 tag_id 二选一。",
        false,
        1,
        Some(30),
    ),
];

pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub tier: ToolTier,
    parameters: Value,
    fields: &'static [ToolField],
    executor: Option<ToolExecutor>,
}

impl ToolDefinition {
    fn new(
        name: &'static str,
        description: &'static str,
        tier: ToolTier,
        fields: &'static [ToolField],
        executor: Option<ToolExecutor>,
    ) -> Self {
        Self {
            name,
            description,
            tier,
            parameters: build_parameters(fields),
            fields,
            executor,
        }
    }

    pub fn parameters(&self) -> &Value {
        &self.parameters
    }

    pub fn executor(&self) -> Option<ToolExecutor> {
        self.executor
    }

    fn to_openai_schema(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            }
        })
    }
}

pub struct ToolRegistry {
    tools: Vec<ToolDefinition>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self {
            tools: vec![
                ToolDefinition::new(
                    "retrieve_notes",
                    "按语义检索笔记片段，返回匹配来源与摘要。整理模式中需要查找相关笔记时优先调用。",
                    ToolTier::Read,
                    RETRIEVE_NOTES_FIELDS,
                    Some(run_retrieve_notes),
                ),
                ToolDefinition::new(
                    "get_note",
                    "读取指定笔记的完整内容与标签。修改笔记前必须先调用本工具确认当前内容。",
                    ToolTier::Read,
                    GET_NOTE_FIELDS,
                    Some(run_get_note),
                ),
                ToolDefinition::new(
                    "get_note_by_point",
                    "按知识点读取其所挂载的笔记（含正文）；该知识点暂无笔记时返回 note=null。",
                    ToolTier::Read,
                    GET_NOTE_BY_POINT_FIELDS,
                    Some(run_get_note_by_point),
                ),
                ToolDefinition::new(
                    "search_notes",
                    "按关键词搜索笔记，返回摘要列表。",
                    ToolTier::Read,
                    SEARCH_NOTES_FIELDS,
                    Some(run_search_notes),
                ),
                ToolDefinition::new(
                    "list_courses",
                    "列出全部课程及其 id、名称。",
                    ToolTier::Read,
                    EMPTY_FIELDS,
                    Some(run_list_courses),
                ),
                ToolDefinition::new(
                    "list_knowledge_points",
                    "列出知识点（可按课程过滤），返回 id、所属课程、父节点与标题。",
                    ToolTier::Read,
                    LIST_KNOWLEDGE_POINTS_FIELDS,
                    Some(run_list_knowledge_points),
                ),
                ToolDefinition::new(
                    "list_relations",
                    "列出与指定知识点相关的已有语义关联。",
                    ToolTier::Read,
                    LIST_RELATIONS_FIELDS,
                    Some(run_list_relations),
                ),
                ToolDefinition::new(
                    "list_tags",
                    "列出全部标签 id 与名称。",
                    ToolTier::Read,
                    EMPTY_FIELDS,
                    Some(run_list_tags),
                ),
                ToolDefinition::new(
                    "list_relation_types",
                    "列出全部可选关联类型（id、名称、是否有向、说明）。创建关联前先调用。",
                    ToolTier::Read,
                    EMPTY_FIELDS,
                    Some(run_list_relation_types),
                ),
                ToolDefinition::new(
                    "propose_create_knowledge_point",
                    r#"提议新建知识点，生成待用户确认的动作；不会直接写入。先调用 list_courses / list_knowledge_points 避免重复。例：{"course_id":"c1","title":"栈"}"#,
                    ToolTier::Proposal,
                    PROPOSE_CREATE_KNOWLEDGE_POINT_FIELDS,
                    None,
                ),
                ToolDefinition::new(
                    "propose_update_note",
                    r#"提议改写指定笔记的标题或正文，生成待用户确认的动作；不会直接写入。修改前先调用 get_note 读取当前内容。例：{"note_id":"n1","content":"改写后的正文"}"#,
                    ToolTier::Proposal,
                    PROPOSE_UPDATE_NOTE_FIELDS,
                    None,
                ),
                ToolDefinition::new(
                    "propose_create_relation",
                    r#"提议在两个不同知识点之间新建关联，生成待用户确认的动作；不会直接写入。relation_type 必须来自 list_relation_types。例：{"source_point_id":"kp1","target_point_id":"kp2","relation_type":"rt1"}"#,
                    ToolTier::Proposal,
                    PROPOSE_CREATE_RELATION_FIELDS,
                    None,
                ),
                ToolDefinition::new(
                    "propose_attach_tag",
                    r#"提议为指定笔记添加标签，生成待用户确认的动作；不会直接写入。tag_id 与 tag_name 二选一，优先复用已有 tag_id。例：{"note_id":"n1","tag_id":"t1"}"#,
                    ToolTier::Proposal,
                    PROPOSE_ATTACH_TAG_FIELDS,
                    None,
                ),
            ],
        }
    }

    pub fn schemas(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(ToolDefinition::to_openai_schema)
            .collect()
    }

    pub fn get(&self, name: &str) -> Option<&ToolDefinition> {
        self.tools.iter().find(|tool| tool.name == name)
    }

    pub fn tools(&self) -> &[ToolDefinition] {
        &self.tools
    }

    /// 校验工具名与参数但不执行，供提案路径复用统一的 schema / 参数校验。
    pub fn validate_call(
        &self,
        name: &str,
        raw_arguments: &str,
    ) -> Result<(&ToolDefinition, ToolArguments), ToolError> {
        let tool = self.get(name).ok_or_else(|| ToolError::unknown_tool(name))?;
        let arguments = validate_arguments(tool, raw_arguments)?;
        Ok((tool, arguments))
    }

    /// 执行一次工具调用，始终返回紧凑 JSON 字符串（成功结果或两种冻结错误信封之一）。
    pub fn execute(&self, name: &str, raw_arguments: &str, ctx: &ToolContext<'_>) -> String {
        let (tool, arguments) = match self.validate_call(name, raw_arguments) {
            Ok(resolved) => resolved,
            Err(error) => return serialize_error_json(&error),
        };
        let Some(executor) = tool.executor else {
            return serialize_error_json(&ToolError::internal());
        };
        match executor(ctx, &arguments) {
            Ok(content) => content,
            Err(error) => serialize_error_json(&error),
        }
    }
}

fn build_parameters(fields: &[ToolField]) -> Value {
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for field in fields {
        if field.required {
            required.push(Value::String(field.name.to_string()));
        }
        let mut property = Map::new();
        match field.kind {
            ToolFieldKind::String {
                min_length,
                max_length,
            } => {
                property.insert("type".to_string(), Value::String("string".to_string()));
                if min_length > 0 {
                    property.insert("minLength".to_string(), json!(min_length));
                }
                if let Some(max_length) = max_length {
                    property.insert("maxLength".to_string(), json!(max_length));
                }
            }
            ToolFieldKind::Integer { min, max, default } => {
                property.insert("type".to_string(), Value::String("integer".to_string()));
                property.insert("minimum".to_string(), json!(min));
                property.insert("maximum".to_string(), json!(max));
                if let Some(default) = default {
                    property.insert("default".to_string(), json!(default));
                }
            }
        }
        property.insert(
            "description".to_string(),
            Value::String(field.description.to_string()),
        );
        properties.insert(field.name.to_string(), Value::Object(property));
    }

    let mut parameters = Map::new();
    parameters.insert("type".to_string(), Value::String("object".to_string()));
    parameters.insert("properties".to_string(), Value::Object(properties));
    if !required.is_empty() {
        parameters.insert("required".to_string(), Value::Array(required));
    }
    parameters.insert("additionalProperties".to_string(), Value::Bool(false));
    Value::Object(parameters)
}

fn validate_arguments(
    tool: &ToolDefinition,
    raw_arguments: &str,
) -> Result<ToolArguments, ToolError> {
    let trimmed = raw_arguments.trim();
    let parsed: Value = if trimmed.is_empty() {
        json!({})
    } else {
        serde_json::from_str(trimmed)
            .map_err(|_| ToolError::invalid_arguments("参数不是合法的 JSON"))?
    };
    let Value::Object(map) = parsed else {
        return Err(ToolError::invalid_arguments("参数必须是 JSON 对象"));
    };

    for key in map.keys() {
        if !tool.fields.iter().any(|field| field.name == key) {
            return Err(ToolError::invalid_arguments(format!(
                "未知字段：{}",
                truncate_chars(key, MAX_UNKNOWN_TOOL_NAME_CHARS)
            )));
        }
    }
    for field in tool.fields {
        if field.required && !map.contains_key(field.name) {
            return Err(ToolError::invalid_arguments(format!(
                "缺少必填字段 {}",
                field.name
            )));
        }
    }

    let mut values = BTreeMap::new();
    for field in tool.fields {
        let Some(value) = map.get(field.name) else {
            continue;
        };
        match field.kind {
            ToolFieldKind::String {
                min_length,
                max_length,
            } => {
                let Value::String(raw) = value else {
                    return Err(ToolError::invalid_arguments(format!(
                        "字段 {} 必须是字符串",
                        field.name
                    )));
                };
                let normalized = raw.trim();
                let length = normalized.chars().count();
                if length < min_length {
                    let reason = if min_length == 1 {
                        format!("字段 {} 不能为空", field.name)
                    } else {
                        format!("字段 {} 不能少于 {min_length} 个字符", field.name)
                    };
                    return Err(ToolError::invalid_arguments(reason));
                }
                if let Some(max_length) = max_length
                    && length > max_length
                {
                    return Err(ToolError::invalid_arguments(format!(
                        "字段 {} 不能超过 {max_length} 个字符",
                        field.name
                    )));
                }
                values.insert(
                    field.name.to_string(),
                    ValidatedArgument::String(normalized.to_string()),
                );
            }
            ToolFieldKind::Integer { min, max, .. } => {
                let Some(number) = value.as_i64() else {
                    return Err(ToolError::invalid_arguments(format!(
                        "字段 {} 必须是 {min}..{max} 的整数",
                        field.name
                    )));
                };
                if number < min || number > max {
                    return Err(ToolError::invalid_arguments(format!(
                        "字段 {} 必须是 {min}..{max} 的整数",
                        field.name
                    )));
                }
                values.insert(
                    field.name.to_string(),
                    ValidatedArgument::Integer(number),
                );
            }
        }
    }
    for field in tool.fields {
        if let ToolFieldKind::Integer {
            default: Some(default),
            ..
        } = field.kind
        {
            values
                .entry(field.name.to_string())
                .or_insert(ValidatedArgument::Integer(default));
        }
    }

    if tool.name == "propose_attach_tag" {
        let has_tag_id = map.contains_key("tag_id");
        let has_tag_name = map.contains_key("tag_name");
        if has_tag_id == has_tag_name {
            return Err(ToolError::invalid_arguments(
                "字段 tag_id 与 tag_name 必须且只能提供一个",
            ));
        }
    }

    Ok(ToolArguments { values })
}

pub(crate) fn serialize_error_json(error: &ToolError) -> String {
    let message = bound_message(error.message.clone());
    serde_json::to_string(&json!({
        "error": {
            "code": error.code,
            "message": message,
        }
    }))
    .unwrap_or_else(|_| {
        r#"{"error":{"code":"INTERNAL_ERROR","message":"工具执行失败，请稍后重试"}}"#.to_string()
    })
}

fn bound_message(message: String) -> String {
    truncate_chars(&message, MAX_TOOL_MESSAGE_CHARS)
}

fn sanitize_identifier(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_UNKNOWN_TOOL_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

fn serialize_value(value: &Value) -> Result<String, ToolError> {
    serde_json::to_string(value).map_err(|_| ToolError::internal())
}

fn ok_json(value: Value) -> Result<String, ToolError> {
    serialize_value(&value)
}

fn truncate_field(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() > max_chars {
        (truncate_chars(text, max_chars), true)
    } else {
        (text.to_string(), false)
    }
}

fn list_result_value(items: &[Value], total: usize, truncated: bool) -> Value {
    json!({
        "items": items,
        "total": total,
        "truncated": truncated,
    })
}

fn finalize_list_result(
    mut items: Vec<Value>,
    total: usize,
    mut truncated: bool,
    shrink_fields: &[&str],
) -> Result<String, ToolError> {
    if items.len() > MAX_LIST_ITEMS {
        items.truncate(MAX_LIST_ITEMS);
        truncated = true;
    }
    if total > items.len() {
        truncated = true;
    }

    let mut value = list_result_value(&items, total, truncated);
    let mut serialized = serialize_value(&value)?;
    while serialized.chars().count() > MAX_TOOL_RESULT_CHARS && items.len() > 1 {
        items.pop();
        truncated = true;
        value = list_result_value(&items, total, truncated);
        serialized = serialize_value(&value)?;
    }

    if serialized.chars().count() > MAX_TOOL_RESULT_CHARS && items.len() == 1 {
        while serialized.chars().count() > MAX_TOOL_RESULT_CHARS {
            let Some((field_name, field_len)) =
                longest_shrinkable_field(&items[0], shrink_fields)
            else {
                items.clear();
                truncated = true;
                value = list_result_value(&items, total, truncated);
                serialized = serialize_value(&value)?;
                break;
            };
            let excess = serialized.chars().count() - MAX_TOOL_RESULT_CHARS;
            let cut = excess.max(1).min(field_len);
            let existing = items[0]
                .get(field_name)
                .and_then(Value::as_str)
                .unwrap_or_default();
            let shortened = truncate_chars(existing, field_len - cut);
            if let Some(object) = items[0].as_object_mut() {
                object.insert(field_name.to_string(), Value::String(shortened));
            }
            truncated = true;
            value = list_result_value(&items, total, truncated);
            serialized = serialize_value(&value)?;
        }
    }

    Ok(serialized)
}

fn longest_shrinkable_field<'a>(
    item: &Value,
    shrink_fields: &[&'a str],
) -> Option<(&'a str, usize)> {
    shrink_fields
        .iter()
        .filter_map(|field| {
            let length = item.get(*field)?.as_str()?.chars().count();
            (length > 0).then_some((*field, length))
        })
        .max_by_key(|(_, length)| *length)
}

fn run_retrieve_notes(
    ctx: &ToolContext<'_>,
    args: &ToolArguments,
) -> Result<String, ToolError> {
    let query = args.string("query").unwrap_or_default();
    let top_k = args
        .integer("top_k")
        .unwrap_or(RETRIEVE_NOTES_DEFAULT_TOP_K);
    let route = rag::query_retrieval_in_conn(
        ctx.conn,
        ctx.registry,
        query,
        Some(top_k),
        Some(ctx.settings.retrieval.routing.as_str()),
        None,
    )
    .map_err(|_| ToolError::internal())?;

    let total = route.hits.len();
    let mut snippet_truncated = false;
    let mut items = Vec::with_capacity(total);
    for hit in route.hits {
        let course_name = lookup_course_name(ctx.conn, hit.course_id.as_deref());
        let point_title = lookup_point_title(ctx.conn, hit.knowledge_point_id.as_deref());
        let note_title = lookup_note_title(ctx.conn, hit.note_id.as_deref());
        let label = compose_source_label(
            course_name.as_deref(),
            point_title.as_deref(),
            note_title.as_deref(),
            &hit.heading,
        );
        let (snippet, clipped) = truncate_field(&hit.content, RETRIEVE_SNIPPET_MAX_CHARS);
        snippet_truncated |= clipped;
        items.push(json!({
            "source_kind": hit.source_kind,
            "label": label,
            "note_id": hit.note_id,
            "knowledge_point_id": hit.knowledge_point_id,
            "course_id": hit.course_id,
            "heading": hit.heading,
            "snippet": snippet,
            "stale": hit.stale,
        }));
    }

    finalize_list_result(
        items,
        total,
        snippet_truncated,
        &["label", "heading", "snippet"],
    )
}

fn run_get_note(ctx: &ToolContext<'_>, args: &ToolArguments) -> Result<String, ToolError> {
    let note_id = args.string("note_id").unwrap_or_default();
    let note = note::find_active_note(ctx.conn, note_id)
        .map_err(|_| ToolError::internal())?
        .ok_or_else(|| ToolError::not_found("笔记", note_id))?;
    ok_json(build_note_value(ctx.conn, &note)?)
}

fn build_note_value(conn: &Connection, note: &Note) -> Result<Value, ToolError> {
    let tags = tag::tags_of_note(conn, &note.id).map_err(|_| ToolError::internal())?;
    let (content, truncated) = truncate_field(&note.content, GET_NOTE_MAX_CONTENT_CHARS);
    let tags: Vec<Value> = tags
        .into_iter()
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect();
    Ok(json!({
        "id": note.id,
        "title": note.title,
        "knowledge_point_id": note.knowledge_point_id,
        "tags": tags,
        "content": content,
        "truncated": truncated,
    }))
}

fn run_get_note_by_point(
    ctx: &ToolContext<'_>,
    args: &ToolArguments,
) -> Result<String, ToolError> {
    let point_id = args.string("knowledge_point_id").unwrap_or_default();
    knowledge_point::find_point(ctx.conn, point_id)
        .map_err(|_| ToolError::internal())?
        .ok_or_else(|| ToolError::not_found("知识点", point_id))?;
    let note = note::find_latest_note_by_point(ctx.conn, point_id)
        .map_err(|_| ToolError::internal())?;
    match note {
        Some(note) => ok_json(json!({ "note": build_note_value(ctx.conn, &note)? })),
        None => ok_json(json!({ "note": null })),
    }
}

fn run_search_notes(ctx: &ToolContext<'_>, args: &ToolArguments) -> Result<String, ToolError> {
    let keyword = args.string("keyword").unwrap_or_default();
    let summaries =
        note::list_summaries(ctx.conn, Some(keyword), None).map_err(|_| ToolError::internal())?;
    let total = summaries.len();
    let items: Vec<Value> = summaries
        .into_iter()
        .map(|summary| {
            json!({
                "id": summary.id,
                "title": summary.title,
                "knowledge_point_id": summary.knowledge_point_id,
                "course_id": summary.course_id,
                "excerpt": summary.excerpt,
                "updated_at": summary.updated_at,
            })
        })
        .collect();
    finalize_list_result(items, total, false, &["excerpt", "title"])
}

fn run_list_courses(ctx: &ToolContext<'_>, _args: &ToolArguments) -> Result<String, ToolError> {
    let courses = course::list_all_courses(ctx.conn).map_err(|_| ToolError::internal())?;
    let total = courses.len();
    let items: Vec<Value> = courses
        .into_iter()
        .map(|course| json!({ "id": course.id, "name": course.name }))
        .collect();
    finalize_list_result(items, total, false, &["name"])
}

fn run_list_knowledge_points(
    ctx: &ToolContext<'_>,
    args: &ToolArguments,
) -> Result<String, ToolError> {
    let points = match args.string("course_id") {
        Some(course_id) => {
            course::find_course(ctx.conn, course_id)
                .map_err(|_| ToolError::internal())?
                .ok_or_else(|| ToolError::not_found("课程", course_id))?;
            knowledge_point::list_by_course(ctx.conn, course_id)
                .map_err(|_| ToolError::internal())?
        }
        None => knowledge_point::list_all(ctx.conn).map_err(|_| ToolError::internal())?,
    };
    let total = points.len();
    let items: Vec<Value> = points
        .into_iter()
        .map(|point| {
            json!({
                "id": point.id,
                "course_id": point.course_id,
                "parent_id": point.parent_id,
                "title": point.title,
            })
        })
        .collect();
    finalize_list_result(items, total, false, &["title"])
}

fn run_list_relations(
    ctx: &ToolContext<'_>,
    args: &ToolArguments,
) -> Result<String, ToolError> {
    let point_id = args.string("knowledge_point_id").unwrap_or_default();
    knowledge_point::find_point(ctx.conn, point_id)
        .map_err(|_| ToolError::internal())?
        .ok_or_else(|| ToolError::not_found("知识点", point_id))?;
    let details =
        relation::list_details_for_point_asc(ctx.conn, point_id).map_err(|_| ToolError::internal())?;
    let total = details.len();
    let items: Vec<Value> = details
        .into_iter()
        .map(|detail| {
            json!({
                "id": detail.relation.id,
                "source_id": detail.relation.source_id,
                "target_id": detail.relation.target_id,
                "relation_type": detail.relation.relation_type,
                "relation_label": detail.relation_label,
            })
        })
        .collect();
    finalize_list_result(items, total, false, &["relation_label"])
}

fn run_list_tags(ctx: &ToolContext<'_>, _args: &ToolArguments) -> Result<String, ToolError> {
    let tags = tag::list_all(ctx.conn).map_err(|_| ToolError::internal())?;
    let total = tags.len();
    let items: Vec<Value> = tags
        .into_iter()
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect();
    finalize_list_result(items, total, false, &["name"])
}

fn run_list_relation_types(
    ctx: &ToolContext<'_>,
    _args: &ToolArguments,
) -> Result<String, ToolError> {
    let types = relation::list_types(ctx.conn).map_err(|_| ToolError::internal())?;
    let total = types.len();
    let items: Vec<Value> = types
        .into_iter()
        .map(|relation_type| {
            json!({
                "id": relation_type.id,
                "label": relation_type.label,
                "directed": relation_type.directed,
                "description": relation_type.description,
            })
        })
        .collect();
    finalize_list_result(items, total, false, &["description", "label"])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use rusqlite::params;
    use uuid::Uuid;

    use super::*;
    use crate::models::rag::{CreateEmbeddingProfileInput, EmbeddingProfile};
    use crate::rag::cloud_embedding::ScriptedCloudHttpTransport;
    use crate::rag::credentials::{CredentialStore, MemoryCredentialStore};
    use crate::rag::embedding::{
        EmbeddingEngine, SharedEmbeddingEngine, encode_embedding_blob,
    };
    use crate::rag::profiles::create_embedding_profile;
    use crate::rag::settings::{
        ensure_defaults, get_backend_settings, grant_cloud_consent, update_backend_settings,
        write_managed_embedding_state, write_managed_retrieval_cloud_profile,
    };

    const EXPECTED_SCHEMAS: &str = r#"[
  {
    "type": "function",
    "function": {
      "name": "retrieve_notes",
      "description": "按语义检索笔记片段，返回匹配来源与摘要。整理模式中需要查找相关笔记时优先调用。",
      "parameters": {
        "type": "object",
        "properties": {
          "query": { "type": "string", "minLength": 1, "description": "检索查询语句，非空。" },
          "top_k": { "type": "integer", "minimum": 1, "maximum": 12, "default": 8, "description": "返回片段数量，1–12，缺省 8。" }
        },
        "required": ["query"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "get_note",
      "description": "读取指定笔记的完整内容与标签。修改笔记前必须先调用本工具确认当前内容。",
      "parameters": {
        "type": "object",
        "properties": {
          "note_id": { "type": "string", "minLength": 1, "description": "笔记 id。" }
        },
        "required": ["note_id"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "get_note_by_point",
      "description": "按知识点读取其所挂载的笔记（含正文）；该知识点暂无笔记时返回 note=null。",
      "parameters": {
        "type": "object",
        "properties": {
          "knowledge_point_id": { "type": "string", "minLength": 1, "description": "知识点 id。" }
        },
        "required": ["knowledge_point_id"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "search_notes",
      "description": "按关键词搜索笔记，返回摘要列表。",
      "parameters": {
        "type": "object",
        "properties": {
          "keyword": { "type": "string", "minLength": 1, "description": "搜索关键词，非空。" }
        },
        "required": ["keyword"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "list_courses",
      "description": "列出全部课程及其 id、名称。",
      "parameters": {
        "type": "object",
        "properties": {},
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "list_knowledge_points",
      "description": "列出知识点（可按课程过滤），返回 id、所属课程、父节点与标题。",
      "parameters": {
        "type": "object",
        "properties": {
          "course_id": { "type": "string", "minLength": 1, "description": "可选课程 id；省略时列出全部课程的知识点。" }
        },
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "list_relations",
      "description": "列出与指定知识点相关的已有语义关联。",
      "parameters": {
        "type": "object",
        "properties": {
          "knowledge_point_id": { "type": "string", "minLength": 1, "description": "知识点 id。" }
        },
        "required": ["knowledge_point_id"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "list_tags",
      "description": "列出全部标签 id 与名称。",
      "parameters": {
        "type": "object",
        "properties": {},
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "list_relation_types",
      "description": "列出全部可选关联类型（id、名称、是否有向、说明）。创建关联前先调用。",
      "parameters": {
        "type": "object",
        "properties": {},
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "propose_create_knowledge_point",
      "description": "提议新建知识点，生成待用户确认的动作；不会直接写入。先调用 list_courses / list_knowledge_points 避免重复。例：{\"course_id\":\"c1\",\"title\":\"栈\"}",
      "parameters": {
        "type": "object",
        "properties": {
          "course_id": { "type": "string", "minLength": 1, "description": "所属课程 id。" },
          "parent_id": { "type": "string", "minLength": 1, "description": "可选父知识点 id；省略表示顶层。" },
          "title": { "type": "string", "minLength": 1, "maxLength": 80, "description": "知识点标题，1–80 字。" },
          "description": { "type": "string", "description": "可选知识点说明。" }
        },
        "required": ["course_id", "title"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "propose_update_note",
      "description": "提议改写指定笔记的标题或正文，生成待用户确认的动作；不会直接写入。修改前先调用 get_note 读取当前内容。例：{\"note_id\":\"n1\",\"content\":\"改写后的正文\"}",
      "parameters": {
        "type": "object",
        "properties": {
          "note_id": { "type": "string", "minLength": 1, "description": "要改写的笔记 id。" },
          "content": { "type": "string", "description": "改写后的完整 Markdown 正文，必须与现有正文不同。" },
          "title": { "type": "string", "minLength": 1, "maxLength": 100, "description": "可选的新标题，1–100 字；省略表示保持原标题。" },
          "reason": { "type": "string", "description": "可选改写理由，用于说明修改意图。" }
        },
        "required": ["note_id", "content"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "propose_create_relation",
      "description": "提议在两个不同知识点之间新建关联，生成待用户确认的动作；不会直接写入。relation_type 必须来自 list_relation_types。例：{\"source_point_id\":\"kp1\",\"target_point_id\":\"kp2\",\"relation_type\":\"rt1\"}",
      "parameters": {
        "type": "object",
        "properties": {
          "source_point_id": { "type": "string", "minLength": 1, "description": "源知识点 id。" },
          "target_point_id": { "type": "string", "minLength": 1, "description": "目标知识点 id，必须与源知识点不同。" },
          "relation_type": { "type": "string", "minLength": 1, "description": "关联类型 id（来自 list_relation_types）。" },
          "description": { "type": "string", "description": "可选关联说明。" }
        },
        "required": ["source_point_id", "target_point_id", "relation_type"],
        "additionalProperties": false
      }
    }
  },
  {
    "type": "function",
    "function": {
      "name": "propose_attach_tag",
      "description": "提议为指定笔记添加标签，生成待用户确认的动作；不会直接写入。tag_id 与 tag_name 二选一，优先复用已有 tag_id。例：{\"note_id\":\"n1\",\"tag_id\":\"t1\"}",
      "parameters": {
        "type": "object",
        "properties": {
          "note_id": { "type": "string", "minLength": 1, "description": "笔记 id。" },
          "tag_id": { "type": "string", "minLength": 1, "description": "已有标签 id；与 tag_name 二选一。" },
          "tag_name": { "type": "string", "minLength": 1, "maxLength": 30, "description": "标签名（1–30 字）；不存在时将在应用动作时新建。与 tag_id 二选一。" }
        },
        "required": ["note_id"],
        "additionalProperties": false
      }
    }
  }
]"#;

    struct FixedQueryEngine {
        model_id: String,
        dimension: usize,
        vector: Vec<f32>,
        queries: Arc<Mutex<Vec<String>>>,
    }

    impl EmbeddingEngine for FixedQueryEngine {
        fn model_id(&self) -> &str {
            &self.model_id
        }

        fn dimension(&self) -> usize {
            self.dimension
        }

        fn embed_batch(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(vec![self.vector.clone(); texts.len()])
        }

        fn embed_query(&mut self, query: &str) -> Result<Vec<f32>, String> {
            self.queries
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(query.to_string());
            Ok(self.vector.clone())
        }
    }

    struct Harness {
        conn: Connection,
        registry: EmbeddingEngineRegistry,
        settings: BackendSettings,
        tools: ToolRegistry,
    }

    fn setup_db() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        ensure_defaults(&conn).expect("初始化默认设置失败");
        conn.execute(
            "UPDATE inference_providers
                SET capabilities = '{\"embedding_dim\":4}'
              WHERE id = 'builtin-local-onnx'",
            [],
        )
        .expect("写入本地模型维度失败");
        conn
    }

    fn seed(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at) VALUES
                ('c1', '数据结构', '课程一', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('c2', '操作系统', '课程二', '2025-12-31T00:00:00Z', '2025-12-31T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at) VALUES
                ('kp1', 'c1', NULL, '线性表', '线性表定义', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('kp2', 'c1', 'kp1', '链表', '链式存储', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z'),
                ('kp3', 'c2', NULL, '进程', '进程定义', '2026-01-03T00:00:00Z', '2026-01-03T00:00:00Z'),
                ('kp_empty', 'c2', NULL, '空知识点', '', '2026-01-04T00:00:00Z', '2026-01-04T00:00:00Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at) VALUES
                ('n1', 'kp1', '链表笔记', '链表正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('n2', 'kp2', '快速排序', '分区与递归', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z');
            INSERT INTO tags (id, name) VALUES
                ('t1', '重点'), ('t2', 'algo'), ('t3', '基础');
            INSERT INTO note_tags (note_id, tag_id) VALUES
                ('n1', 't1'), ('n1', 't2'), ('n2', 't2');
            INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at) VALUES
                ('rel_2', 'kp2', 'kp3', 'custom_type', '', '2026-01-02T00:00:00Z'),
                ('rel_b', 'kp2', 'kp1', 'prerequisite', '', '2026-01-03T00:00:00Z'),
                ('rel_a', 'kp1', 'kp2', 'related', '', '2026-01-03T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    fn missing_registry() -> EmbeddingEngineRegistry {
        EmbeddingEngineRegistry::with_env_override(
            Some(PathBuf::from(format!(
                "kgn-tools-missing-{}",
                Uuid::new_v4()
            ))),
            None,
            None,
        )
    }

    fn harness() -> Harness {
        let conn = setup_db();
        seed(&conn);
        let settings = get_backend_settings(&conn).expect("读取默认设置失败");
        Harness {
            conn,
            registry: missing_registry(),
            settings,
            tools: ToolRegistry::new(),
        }
    }

    fn call(harness: &Harness, name: &str, arguments: &str) -> String {
        let ctx = ToolContext {
            conn: &harness.conn,
            registry: &harness.registry,
            settings: &harness.settings,
            target_note_id: None,
        };
        harness.tools.execute(name, arguments, &ctx)
    }

    fn call_with(
        conn: &Connection,
        registry: &EmbeddingEngineRegistry,
        settings: &BackendSettings,
        name: &str,
        arguments: &str,
    ) -> String {
        let tools = ToolRegistry::new();
        let ctx = ToolContext {
            conn,
            registry,
            settings,
            target_note_id: None,
        };
        tools.execute(name, arguments, &ctx)
    }

    fn parse_json(output: &str) -> Value {
        serde_json::from_str(output).expect("工具结果必须是合法 JSON")
    }

    fn assert_tool_error(output: &str, expected_code: &str, expected_message: &str) {
        let value = parse_json(output);
        let root = value.as_object().expect("错误信封必须是 JSON 对象");
        assert_eq!(root.len(), 1, "错误信封只能包含 error 键：{output}");
        let error = root
            .get("error")
            .and_then(Value::as_object)
            .expect("错误信封缺少 error 对象");
        assert_eq!(error.len(), 2, "error 只能包含 code/message：{output}");
        let code = error
            .get("code")
            .and_then(Value::as_str)
            .expect("error.code 缺失");
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .expect("error.message 缺失");
        assert_eq!(code, expected_code, "错误码不符：{output}");
        assert_eq!(message, expected_message, "错误消息不符：{output}");
        assert!(message.chars().count() <= MAX_TOOL_MESSAGE_CHARS);
    }

    fn create_profile(
        conn: &mut Connection,
        label: &str,
        model: &str,
        dim: i64,
    ) -> EmbeddingProfile {
        create_embedding_profile(
            conn,
            &CreateEmbeddingProfileInput {
                label: label.to_string(),
                provider_id: None,
                model: Some(model.to_string()),
                normalize: Some(true),
                chunk_size: Some(100),
                chunk_overlap: Some(0),
                allowed_course_ids: None,
                allowed_tag_ids: None,
            },
            |_| Ok(dim),
        )
        .expect("创建索引配置失败")
        .profile
    }

    fn force_status(
        conn: &Connection,
        profile_id: &str,
        status: &str,
        active_generation: i64,
        chunk_count: i64,
    ) {
        conn.execute(
            "UPDATE rag_index_status
                SET status = ?1, active_generation = ?2, building_generation = NULL,
                    chunk_count = ?3, last_indexed_at = '2026-01-02T00:00:00Z',
                    last_error = NULL, updated_at = '2026-01-02T00:00:00Z'
              WHERE profile_id = ?4",
            params![status, active_generation, chunk_count, profile_id],
        )
        .expect("强制写入索引状态失败");
    }

    fn set_active(conn: &Connection, profile_id: &str) {
        write_managed_embedding_state(conn, Some(profile_id), "local")
            .expect("设置生效索引配置失败");
    }

    fn insert_chunk(
        conn: &Connection,
        profile_id: &str,
        chunk_id: &str,
        chunk_index: i64,
        heading: &str,
        content: &str,
        vector: &[f32],
    ) {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id, note_id,
                 knowledge_point_id, course_id, chunk_index, heading, content,
                 content_hash, embedding, token_count, updated_at)
             VALUES (?1, ?2, 1, 'note', 'n1', 'n1', 'kp1', 'c1', ?3, ?4, ?5, ?6, ?7, 1,
                     '2026-01-02T00:00:00Z')",
            params![
                chunk_id,
                profile_id,
                chunk_index,
                heading,
                content,
                format!("hash-{chunk_id}"),
                encode_embedding_blob(vector)
            ],
        )
        .expect("写入测试索引块失败");
    }

    fn register_fixed(
        registry: &EmbeddingEngineRegistry,
        profile: &EmbeddingProfile,
        vector: Vec<f32>,
    ) -> Arc<Mutex<Vec<String>>> {
        let queries = Arc::new(Mutex::new(Vec::new()));
        let engine = FixedQueryEngine {
            model_id: profile.model.clone(),
            dimension: 4,
            vector,
            queries: Arc::clone(&queries),
        };
        let boxed: SharedEmbeddingEngine =
            Arc::new(Mutex::new(Box::new(engine) as Box<dyn EmbeddingEngine>));
        registry
            .register_engine(profile, boxed)
            .expect("注册测试引擎失败");
        queries
    }

    #[test]
    fn registry_schemas_match_frozen_b0_contract_and_metadata() {
        let registry = ToolRegistry::new();
        let expected: Value = serde_json::from_str(EXPECTED_SCHEMAS).expect("解析基准 schema 失败");
        assert_eq!(Value::Array(registry.schemas()), expected);

        let expected_tools = [
            ("retrieve_notes", ToolTier::Read, true),
            ("get_note", ToolTier::Read, true),
            ("get_note_by_point", ToolTier::Read, true),
            ("search_notes", ToolTier::Read, true),
            ("list_courses", ToolTier::Read, true),
            ("list_knowledge_points", ToolTier::Read, true),
            ("list_relations", ToolTier::Read, true),
            ("list_tags", ToolTier::Read, true),
            ("list_relation_types", ToolTier::Read, true),
            ("propose_create_knowledge_point", ToolTier::Proposal, false),
            ("propose_update_note", ToolTier::Proposal, false),
            ("propose_create_relation", ToolTier::Proposal, false),
            ("propose_attach_tag", ToolTier::Proposal, false),
        ];
        assert_eq!(registry.tools().len(), expected_tools.len());
        for (index, (name, tier, has_executor)) in expected_tools.into_iter().enumerate() {
            let tool = &registry.tools()[index];
            assert_eq!(tool.name, name);
            assert_eq!(tool.tier, tier);
            assert_eq!(tool.executor().is_some(), has_executor);
            assert_eq!(
                tool.parameters(),
                &expected[index]["function"]["parameters"],
                "工具 {name} 的参数 schema 必须与 B0 基准一致"
            );
            assert_eq!(registry.get(name).map(|found| found.name), Some(name));
        }
        assert_eq!(ToolTier::Read.as_str(), "read");
        assert_eq!(ToolTier::Proposal.as_str(), "proposal");
        assert!(registry.get("missing_tool").is_none());
        assert_eq!(ToolRegistry::default().tools().len(), 13);
    }

    #[test]
    fn proposal_tool_descriptions_are_chinese_with_examples_and_compact() {
        let registry = ToolRegistry::new();
        for name in [
            "propose_create_knowledge_point",
            "propose_update_note",
            "propose_create_relation",
            "propose_attach_tag",
        ] {
            let tool = registry.get(name).expect("提案工具应已注册");
            assert_eq!(tool.tier, ToolTier::Proposal);
            assert!(tool.executor().is_none(), "提案工具不得直接执行写操作");
            assert!(tool.description.contains("例："), "{name} 缺少参数示例");
            assert!(tool.description.contains('{'), "{name} 示例应为 JSON 对象");
            assert!(
                tool.description.chars().count() <= 180,
                "{name} 描述过长：{} 字",
                tool.description.chars().count()
            );
        }
    }

    #[test]
    fn unknown_tool_not_found_and_internal_errors_are_sanitized() {
        let harness = harness();

        assert_tool_error(
            &call(&harness, "delete_note", "{}"),
            "UNKNOWN_TOOL",
            "未知工具：delete_note",
        );

        let long_name = "x".repeat(120);
        let expected = format!("未知工具：{}", "x".repeat(MAX_UNKNOWN_TOOL_NAME_CHARS));
        assert_tool_error(
            &call(&harness, &long_name, "{}"),
            "UNKNOWN_TOOL",
            &expected,
        );

        assert_tool_error(
            &call(&harness, "get_note", r#"{"note_id":"bad\nid"}"#),
            "NOT_FOUND",
            "未找到笔记：bad id",
        );

        harness
            .conn
            .execute_batch("DROP TABLE notes;")
            .expect("删除测试表失败");
        let output = call(&harness, "get_note", r#"{"note_id":"n1"}"#);
        assert_tool_error(
            &output,
            "INTERNAL_ERROR",
            "工具执行失败，请稍后重试",
        );
        assert!(!output.contains("no such table"));
        assert!(!output.contains("SELECT"));
        assert!(!output.contains("notes"));
    }

    #[test]
    fn argument_validation_matrix_returns_invalid_arguments_without_panicking() {
        let harness = harness();
        let long_title = "题".repeat(81);
        let long_note_title = "题".repeat(101);
        let long_tag_name = "标".repeat(31);

        let cases: Vec<(&str, String, &str)> = vec![
            ("get_note", String::new(), "参数校验失败：缺少必填字段 note_id"),
            ("get_note", "   ".to_string(), "参数校验失败：缺少必填字段 note_id"),
            ("get_note", "{bad".to_string(), "参数校验失败：参数不是合法的 JSON"),
            ("get_note", "[]".to_string(), "参数校验失败：参数必须是 JSON 对象"),
            ("get_note", "null".to_string(), "参数校验失败：参数必须是 JSON 对象"),
            (
                "get_note",
                r#"{"note_id":"n1","extra":1}"#.to_string(),
                "参数校验失败：未知字段：extra",
            ),
            (
                "get_note",
                r#"{"note_id":1}"#.to_string(),
                "参数校验失败：字段 note_id 必须是字符串",
            ),
            (
                "get_note",
                r#"{"note_id":"   "}"#.to_string(),
                "参数校验失败：字段 note_id 不能为空",
            ),
            (
                "retrieve_notes",
                r#"{"query":"x","top_k":0}"#.to_string(),
                "参数校验失败：字段 top_k 必须是 1..12 的整数",
            ),
            (
                "retrieve_notes",
                r#"{"query":"x","top_k":13}"#.to_string(),
                "参数校验失败：字段 top_k 必须是 1..12 的整数",
            ),
            (
                "retrieve_notes",
                r#"{"query":"x","top_k":1.5}"#.to_string(),
                "参数校验失败：字段 top_k 必须是 1..12 的整数",
            ),
            (
                "retrieve_notes",
                r#"{"query":"x","top_k":"8"}"#.to_string(),
                "参数校验失败：字段 top_k 必须是 1..12 的整数",
            ),
            (
                "retrieve_notes",
                r#"{"query":"x","top_k":null}"#.to_string(),
                "参数校验失败：字段 top_k 必须是 1..12 的整数",
            ),
            (
                "retrieve_notes",
                r#"{"query":"   "}"#.to_string(),
                "参数校验失败：字段 query 不能为空",
            ),
            (
                "search_notes",
                r#"{"keyword":"   "}"#.to_string(),
                "参数校验失败：字段 keyword 不能为空",
            ),
            (
                "list_knowledge_points",
                r#"{"course_id":null}"#.to_string(),
                "参数校验失败：字段 course_id 必须是字符串",
            ),
            (
                "list_knowledge_points",
                r#"{"course_id":"   "}"#.to_string(),
                "参数校验失败：字段 course_id 不能为空",
            ),
            (
                "list_relations",
                "{}".to_string(),
                "参数校验失败：缺少必填字段 knowledge_point_id",
            ),
            (
                "list_tags",
                r#"{"unexpected":1}"#.to_string(),
                "参数校验失败：未知字段：unexpected",
            ),
            (
                "propose_create_knowledge_point",
                r#"{"title":"标题"}"#.to_string(),
                "参数校验失败：缺少必填字段 course_id",
            ),
            (
                "propose_create_knowledge_point",
                format!(r#"{{"course_id":"c1","title":"{long_title}"}}"#),
                "参数校验失败：字段 title 不能超过 80 个字符",
            ),
            (
                "propose_update_note",
                r#"{"note_id":"n1"}"#.to_string(),
                "参数校验失败：缺少必填字段 content",
            ),
            (
                "propose_update_note",
                format!(r#"{{"note_id":"n1","content":"新正文","title":"{long_note_title}"}}"#),
                "参数校验失败：字段 title 不能超过 100 个字符",
            ),
            (
                "propose_update_note",
                r#"{"note_id":"n1","content":"新正文","title":"   "}"#.to_string(),
                "参数校验失败：字段 title 不能为空",
            ),
            (
                "propose_attach_tag",
                r#"{"note_id":"n1"}"#.to_string(),
                "参数校验失败：字段 tag_id 与 tag_name 必须且只能提供一个",
            ),
            (
                "propose_attach_tag",
                r#"{"note_id":"n1","tag_id":"t1","tag_name":"重点"}"#.to_string(),
                "参数校验失败：字段 tag_id 与 tag_name 必须且只能提供一个",
            ),
            (
                "propose_attach_tag",
                format!(r#"{{"note_id":"n1","tag_name":"{long_tag_name}"}}"#),
                "参数校验失败：字段 tag_name 不能超过 30 个字符",
            ),
            (
                "propose_attach_tag",
                r#"{"note_id":"n1","tag_name":"   "}"#.to_string(),
                "参数校验失败：字段 tag_name 不能为空",
            ),
        ];
        for (name, arguments, message) in cases {
            assert_tool_error(
                &call(&harness, name, &arguments),
                "INVALID_ARGUMENTS",
                message,
            );
        }

        // 字符串参数会 trim，空/纯空白 arguments 按 {} 解析
        let trimmed = parse_json(&call(&harness, "get_note", r#"{"note_id":"  n1  "}"#));
        assert_eq!(trimmed["id"], "n1");
        let courses = parse_json(&call(&harness, "list_courses", "  \n "));
        assert_eq!(courses["total"], 2);

        let retrieve = harness.tools.get("retrieve_notes").expect("工具缺失");
        let parsed = validate_arguments(retrieve, r#"{"query":"  链表  "}"#)
            .expect("查询参数应校验通过");
        assert_eq!(parsed.string("query"), Some("链表"));
        assert_eq!(parsed.integer("top_k"), Some(8));

        let update = harness
            .tools
            .get("propose_update_note")
            .expect("提案工具缺失");
        let parsed = validate_arguments(
            update,
            r#"{"note_id":" n1 ","content":"新正文","title":" 新标题 ","reason":" 理由 "}"#,
        )
        .expect("提案参数应校验通过");
        assert_eq!(parsed.string("note_id"), Some("n1"));
        assert_eq!(parsed.string("title"), Some("新标题"));
        assert_eq!(parsed.string("reason"), Some("理由"));

        let attach = harness
            .tools
            .get("propose_attach_tag")
            .expect("提案工具缺失");
        assert!(validate_arguments(attach, r#"{"note_id":"n1","tag_id":"t1"}"#).is_ok());
        assert!(
            validate_arguments(attach, r#"{"note_id":"n1","tag_name":" 新标签 "}"#).is_ok()
        );
    }

    #[test]
    fn list_result_truncation_enforces_item_count_chars_and_utf8_shrinking() {
        let many_short: Vec<Value> = (0..205).map(|index| json!({ "id": index })).collect();
        let output =
            finalize_list_result(many_short, 205, false, &["name"]).expect("截断失败");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["items"].as_array().unwrap().len(), MAX_LIST_ITEMS);
        assert_eq!(value["total"], 205);
        assert_eq!(value["truncated"], true);

        let many_long: Vec<Value> = (0..40)
            .map(|index| json!({ "id": format!("n{index}"), "text": "汉".repeat(300) }))
            .collect();
        let output =
            finalize_list_result(many_long, 40, false, &["text"]).expect("截断失败");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        let items = value["items"].as_array().unwrap();
        assert!(!items.is_empty());
        assert!(items.len() < 40);
        assert_eq!(value["total"], 40);
        assert_eq!(value["truncated"], true);

        let long_text = "汉".repeat(5000);
        let output = finalize_list_result(
            vec![json!({ "id": "n1", "text": long_text })],
            1,
            false,
            &["text"],
        )
        .expect("单条截断失败");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        let shortened = items[0]["text"].as_str().unwrap();
        assert!(shortened.chars().count() < 5000);
        assert!(long_text.starts_with(shortened));
        assert_eq!(value["total"], 1);
        assert_eq!(value["truncated"], true);

        let output = finalize_list_result(
            vec![json!({ "id": "x".repeat(5000) })],
            1,
            false,
            &[],
        )
        .expect("不可收缩的单条截断失败");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["items"], json!([]));
        assert_eq!(value["total"], 1);
        assert_eq!(value["truncated"], true);
    }

    #[test]
    fn get_note_returns_tags_and_applies_12000_char_content_limit() {
        let harness = harness();
        let output = call(&harness, "get_note", r#"{"note_id":" n1 "}"#);
        assert!(!output.contains('\n'));
        assert!(!output.contains("\\u"));
        assert_eq!(
            parse_json(&output),
            json!({
                "id": "n1",
                "title": "链表笔记",
                "knowledge_point_id": "kp1",
                "tags": [
                    { "id": "t2", "name": "algo" },
                    { "id": "t1", "name": "重点" }
                ],
                "content": "链表正文",
                "truncated": false
            })
        );

        let content_12000 = "汉".repeat(12000);
        harness
            .conn
            .execute(
                "UPDATE notes SET content = ?1 WHERE id = 'n1'",
                [&content_12000],
            )
            .expect("更新笔记正文失败");
        let output = call(&harness, "get_note", r#"{"note_id":"n1"}"#);
        assert!(output.chars().count() > MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["content"].as_str().unwrap().chars().count(), 12000);
        assert_eq!(value["truncated"], false);

        let content_12001 = "汉".repeat(12001);
        harness
            .conn
            .execute(
                "UPDATE notes SET content = ?1 WHERE id = 'n1'",
                [&content_12001],
            )
            .expect("更新笔记正文失败");
        let value = parse_json(&call(&harness, "get_note", r#"{"note_id":"n1"}"#));
        assert_eq!(value["content"].as_str().unwrap(), content_12000);
        assert_eq!(value["truncated"], true);

        harness
            .conn
            .execute("UPDATE notes SET content = '' WHERE id = 'n1'", [])
            .expect("清空笔记正文失败");
        let value = parse_json(&call(&harness, "get_note", r#"{"note_id":"n1"}"#));
        assert_eq!(value["content"], "");
        assert_eq!(value["truncated"], false);

        assert_tool_error(
            &call(&harness, "get_note", r#"{"note_id":"note_404"}"#),
            "NOT_FOUND",
            "未找到笔记：note_404",
        );
    }

    #[test]
    fn get_note_by_point_selects_latest_note_by_updated_at_then_rowid() {
        let harness = harness();
        insert_note(
            &harness.conn,
            "n_old",
            "kp1",
            "旧更新",
            "旧正文",
            "2026-01-05T00:00:00Z",
        );
        insert_note(
            &harness.conn,
            "n_new",
            "kp1",
            "新更新",
            "新正文",
            "2026-01-05T00:00:00Z",
        );

        let value = parse_json(&call(
            &harness,
            "get_note_by_point",
            r#"{"knowledge_point_id":" kp1 "}"#,
        ));
        assert_eq!(value["note"]["id"], "n_new");
        assert_eq!(value["note"]["title"], "新更新");
        assert_eq!(value["note"]["content"], "新正文");
        assert_eq!(value["note"]["truncated"], false);

        let empty = parse_json(&call(
            &harness,
            "get_note_by_point",
            r#"{"knowledge_point_id":"kp_empty"}"#,
        ));
        assert_eq!(empty, json!({ "note": null }));

        let content_12001 = "长".repeat(12001);
        harness
            .conn
            .execute(
                "UPDATE notes SET content = ?1 WHERE id = 'n_new'",
                [&content_12001],
            )
            .expect("更新笔记正文失败");
        let truncated = parse_json(&call(
            &harness,
            "get_note_by_point",
            r#"{"knowledge_point_id":"kp1"}"#,
        ));
        assert_eq!(
            truncated["note"]["content"].as_str().unwrap(),
            "长".repeat(12000)
        );
        assert_eq!(truncated["note"]["truncated"], true);

        assert_tool_error(
            &call(
                &harness,
                "get_note_by_point",
                r#"{"knowledge_point_id":"kp_404"}"#,
            ),
            "NOT_FOUND",
            "未找到知识点：kp_404",
        );
    }

    #[test]
    fn search_notes_reuses_keyword_matching_and_truncates_large_result_sets() {
        let harness = harness();
        let value = parse_json(&call(
            &harness,
            "search_notes",
            r#"{"keyword":"  链表  "}"#,
        ));
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(value["total"], 1);
        assert_eq!(value["truncated"], false);
        let item = items[0].as_object().unwrap();
        assert_eq!(item.len(), 6);
        assert_eq!(item["id"], "n1");
        assert_eq!(item["title"], "链表笔记");
        assert_eq!(item["knowledge_point_id"], "kp1");
        assert_eq!(item["course_id"], "c1");
        assert_eq!(item["updated_at"], "2026-01-01T00:00:00Z");
        assert!(item["excerpt"].is_string());

        assert_eq!(
            parse_json(&call(
                &harness,
                "search_notes",
                r#"{"keyword":"不存在关键词"}"#
            )),
            json!({ "items": [], "total": 0, "truncated": false })
        );
        assert_eq!(
            parse_json(&call(&harness, "search_notes", r#"{"keyword":"%"}"#)),
            json!({ "items": [], "total": 0, "truncated": false })
        );

        for index in 0..60 {
            insert_note(
                &harness.conn,
                &format!("bulk-{index:03}"),
                "kp1",
                &format!("批量笔记{index:03}"),
                &format!("批量{}", "内容".repeat(100)),
                "2026-02-01T00:00:00Z",
            );
        }
        let output = call(&harness, "search_notes", r#"{"keyword":"批量"}"#);
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 60);
        assert_eq!(value["truncated"], true);
        let items = value["items"].as_array().unwrap();
        assert!(!items.is_empty());
        assert!(items.len() < 60);
        for item in items {
            assert_eq!(item.as_object().unwrap().len(), 6);
        }
    }

    #[test]
    fn list_courses_returns_created_order_empty_result_and_truncation() {
        let harness = harness();
        assert_eq!(
            parse_json(&call(&harness, "list_courses", "{}")),
            json!({
                "items": [
                    { "id": "c2", "name": "操作系统" },
                    { "id": "c1", "name": "数据结构" }
                ],
                "total": 2,
                "truncated": false
            })
        );

        let empty = setup_db();
        let settings = get_backend_settings(&empty).expect("读取设置失败");
        let empty_output = call_with(
            &empty,
            &missing_registry(),
            &settings,
            "list_courses",
            "{}",
        );
        assert_eq!(
            parse_json(&empty_output),
            json!({ "items": [], "total": 0, "truncated": false })
        );

        assert_tool_error(
            &call(&harness, "list_courses", r#"{"unexpected":true}"#),
            "INVALID_ARGUMENTS",
            "参数校验失败：未知字段：unexpected",
        );

        for index in 0..40 {
            harness
                .conn
                .execute(
                    "INSERT INTO courses (id, name, description, created_at, updated_at)
                     VALUES (?1, ?2, '', '2027-01-01T00:00:00Z', '2027-01-01T00:00:00Z')",
                    params![
                        format!("bulk-c{index:02}"),
                        format!("批量课程{index:02}{}", "长".repeat(100))
                    ],
                )
                .expect("插入批量课程失败");
        }
        let output = call(&harness, "list_courses", "{}");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 42);
        assert_eq!(value["truncated"], true);
        assert!(value["items"].as_array().unwrap().len() < 42);
        assert_eq!(value["items"][0]["id"], "c2");
    }

    #[test]
    fn list_tags_returns_sorted_names_empty_result_and_truncation() {
        let harness = harness();
        assert_eq!(
            parse_json(&call(&harness, "list_tags", "{}")),
            json!({
                "items": [
                    { "id": "t2", "name": "algo" },
                    { "id": "t3", "name": "基础" },
                    { "id": "t1", "name": "重点" }
                ],
                "total": 3,
                "truncated": false
            })
        );

        let empty = setup_db();
        let settings = get_backend_settings(&empty).expect("读取设置失败");
        let empty_output = call_with(
            &empty,
            &missing_registry(),
            &settings,
            "list_tags",
            "{}",
        );
        assert_eq!(
            parse_json(&empty_output),
            json!({ "items": [], "total": 0, "truncated": false })
        );

        assert_tool_error(
            &call(&harness, "list_tags", r#"{"x":1}"#),
            "INVALID_ARGUMENTS",
            "参数校验失败：未知字段：x",
        );

        for index in 0..80 {
            harness
                .conn
                .execute(
                    "INSERT INTO tags (id, name) VALUES (?1, ?2)",
                    params![
                        format!("bulk-t{index:02}"),
                        format!("标签{index:02}{}", "长".repeat(70))
                    ],
                )
                .expect("插入批量标签失败");
        }
        let output = call(&harness, "list_tags", "{}");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 83);
        assert_eq!(value["truncated"], true);
        assert!(value["items"].as_array().unwrap().len() < 83);
    }

    #[test]
    fn list_knowledge_points_filters_by_course_and_validates_course_id() {
        let harness = harness();
        assert_eq!(
            parse_json(&call(&harness, "list_knowledge_points", "{}")),
            json!({
                "items": [
                    { "id": "kp1", "course_id": "c1", "parent_id": null, "title": "线性表" },
                    { "id": "kp2", "course_id": "c1", "parent_id": "kp1", "title": "链表" },
                    { "id": "kp3", "course_id": "c2", "parent_id": null, "title": "进程" },
                    { "id": "kp_empty", "course_id": "c2", "parent_id": null, "title": "空知识点" }
                ],
                "total": 4,
                "truncated": false
            })
        );
        assert_eq!(
            parse_json(&call(
                &harness,
                "list_knowledge_points",
                r#"{"course_id":"  c1  "}"#
            )),
            json!({
                "items": [
                    { "id": "kp1", "course_id": "c1", "parent_id": null, "title": "线性表" },
                    { "id": "kp2", "course_id": "c1", "parent_id": "kp1", "title": "链表" }
                ],
                "total": 2,
                "truncated": false
            })
        );
        assert_tool_error(
            &call(
                &harness,
                "list_knowledge_points",
                r#"{"course_id":"c404"}"#,
            ),
            "NOT_FOUND",
            "未找到课程：c404",
        );

        harness
            .conn
            .execute(
                "INSERT INTO courses (id, name, description, created_at, updated_at)
                 VALUES ('c_empty', '空课程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("插入空课程失败");
        assert_eq!(
            parse_json(&call(
                &harness,
                "list_knowledge_points",
                r#"{"course_id":"c_empty"}"#
            )),
            json!({ "items": [], "total": 0, "truncated": false })
        );

        for index in 0..60 {
            harness
                .conn
                .execute(
                    "INSERT INTO knowledge_points
                        (id, course_id, parent_id, title, description, created_at, updated_at)
                     VALUES (?1, 'c_empty', NULL, ?2, '', '2026-03-01T00:00:00Z',
                             '2026-03-01T00:00:00Z')",
                    params![
                        format!("bulk-kp{index:02}"),
                        format!("批量知识点{index:02}{}", "长".repeat(80))
                    ],
                )
                .expect("插入批量知识点失败");
        }
        let output = call(
            &harness,
            "list_knowledge_points",
            r#"{"course_id":"c_empty"}"#,
        );
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 60);
        assert_eq!(value["truncated"], true);
        assert!(value["items"].as_array().unwrap().len() < 60);
    }

    #[test]
    fn list_relations_preserves_direction_order_fallback_label_and_truncates() {
        let harness = harness();
        assert_eq!(
            parse_json(&call(
                &harness,
                "list_relations",
                r#"{"knowledge_point_id":"kp2"}"#
            )),
            json!({
                "items": [
                    {
                        "id": "rel_2",
                        "source_id": "kp2",
                        "target_id": "kp3",
                        "relation_type": "custom_type",
                        "relation_label": "custom_type"
                    },
                    {
                        "id": "rel_a",
                        "source_id": "kp1",
                        "target_id": "kp2",
                        "relation_type": "related",
                        "relation_label": "相关知识"
                    },
                    {
                        "id": "rel_b",
                        "source_id": "kp2",
                        "target_id": "kp1",
                        "relation_type": "prerequisite",
                        "relation_label": "前置知识"
                    }
                ],
                "total": 3,
                "truncated": false
            })
        );
        assert_eq!(
            parse_json(&call(
                &harness,
                "list_relations",
                r#"{"knowledge_point_id":"kp_empty"}"#
            )),
            json!({ "items": [], "total": 0, "truncated": false })
        );
        assert_tool_error(
            &call(
                &harness,
                "list_relations",
                r#"{"knowledge_point_id":"kp_404"}"#,
            ),
            "NOT_FOUND",
            "未找到知识点：kp_404",
        );
        assert_tool_error(
            &call(
                &harness,
                "list_relations",
                r#"{"knowledge_point_id":"   "}"#,
            ),
            "INVALID_ARGUMENTS",
            "参数校验失败：字段 knowledge_point_id 不能为空",
        );

        harness
            .conn
            .execute(
                "INSERT INTO knowledge_points
                    (id, course_id, parent_id, title, description, created_at, updated_at)
                 VALUES ('kp_hub', 'c2', NULL, '中心', '', '2026-04-01T00:00:00Z',
                         '2026-04-01T00:00:00Z')",
                [],
            )
            .expect("插入中心知识点失败");
        for index in 0..55 {
            let point_id = format!("kp_t{index:02}");
            harness
                .conn
                .execute(
                    "INSERT INTO knowledge_points
                        (id, course_id, parent_id, title, description, created_at, updated_at)
                     VALUES (?1, 'c2', NULL, ?1, '', '2026-04-01T00:00:00Z',
                             '2026-04-01T00:00:00Z')",
                    params![point_id],
                )
                .expect("插入关联目标知识点失败");
            harness
                .conn
                .execute(
                    "INSERT INTO knowledge_relations
                        (id, source_id, target_id, relation_type, description, created_at)
                     VALUES (?1, 'kp_hub', ?2, ?3, '', '2026-04-01T00:00:00Z')",
                    params![
                        format!("rel_bulk_{index:02}"),
                        point_id,
                        format!("类型{index:02}{}", "长".repeat(80))
                    ],
                )
                .expect("插入批量关联失败");
        }
        let output = call(
            &harness,
            "list_relations",
            r#"{"knowledge_point_id":"kp_hub"}"#,
        );
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 55);
        assert_eq!(value["truncated"], true);
        assert!(value["items"].as_array().unwrap().len() < 55);
    }

    #[test]
    fn list_relation_types_returns_builtin_order_empty_result_and_truncation() {
        let harness = harness();
        assert_eq!(
            parse_json(&call(&harness, "list_relation_types", "{}")),
            json!({
                "items": [
                    {
                        "id": "prerequisite",
                        "label": "前置知识",
                        "directed": true,
                        "description": "学习目标知识点之前需要先掌握源知识点"
                    },
                    {
                        "id": "related",
                        "label": "相关知识",
                        "directed": false,
                        "description": "两个知识点内容相关，可以相互参照"
                    },
                    {
                        "id": "contains",
                        "label": "包含关系",
                        "directed": true,
                        "description": "源知识点在内容上包含目标知识点"
                    },
                    {
                        "id": "contrast",
                        "label": "对比辨析",
                        "directed": false,
                        "description": "两个知识点容易混淆，需要对比辨析"
                    },
                    {
                        "id": "extends",
                        "label": "延伸拓展",
                        "directed": true,
                        "description": "源知识点可以进一步延伸到目标知识点"
                    }
                ],
                "total": 5,
                "truncated": false
            })
        );
        assert_tool_error(
            &call(&harness, "list_relation_types", r#"{"extra":1}"#),
            "INVALID_ARGUMENTS",
            "参数校验失败：未知字段：extra",
        );

        let empty_harness = self::harness();
        empty_harness
            .conn
            .execute("DELETE FROM relation_types", [])
            .expect("清空关联类型失败");
        assert_eq!(
            parse_json(&call(&empty_harness, "list_relation_types", "{}")),
            json!({ "items": [], "total": 0, "truncated": false })
        );

        let bulk_harness = self::harness();
        for index in 0..60 {
            bulk_harness
                .conn
                .execute(
                    "INSERT INTO relation_types
                        (id, label, color, directed, description, is_builtin, sort_order, created_at)
                     VALUES (?1, ?2, '#337ea9', 1, ?3, 0, ?4, '2026-01-01T00:00:00Z')",
                    params![
                        format!("custom-{index:02}"),
                        format!("自定义类型{index:02}"),
                        "说".repeat(100),
                        100 + index
                    ],
                )
                .expect("插入批量关联类型失败");
        }
        let output = call(&bulk_harness, "list_relation_types", "{}");
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 65);
        assert_eq!(value["truncated"], true);
        assert!(value["items"].as_array().unwrap().len() < 65);
    }

    fn insert_note(
        conn: &Connection,
        id: &str,
        point_id: &str,
        title: &str,
        content: &str,
        updated_at: &str,
    ) {
        conn.execute(
            "INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![id, point_id, title, content, updated_at],
        )
        .expect("插入笔记失败");
    }

    #[test]
    fn retrieve_notes_returns_labeled_hits_uses_settings_and_sanitizes_internal_errors() {
        let mut harness = harness();
        let profile = create_profile(&mut harness.conn, "本地检索", "mock-local", 4);
        force_status(&harness.conn, &profile.id, "ready", 1, 1);
        set_active(&harness.conn, &profile.id);
        insert_chunk(
            &harness.conn,
            &profile.id,
            "chunk-1",
            0,
            "第一章",
            "链表正文",
            &[1.0, 0.0, 0.0, 0.0],
        );
        let queries = register_fixed(
            &harness.registry,
            &profile,
            vec![1.0, 0.0, 0.0, 0.0],
        );
        harness.settings = get_backend_settings(&harness.conn).expect("读取设置失败");

        let output = call(&harness, "retrieve_notes", r#"{"query":"  链表  "}"#);
        assert_eq!(
            parse_json(&output),
            json!({
                "items": [{
                    "source_kind": "note",
                    "label": "数据结构 / 线性表 / 链表笔记 · 第一章",
                    "note_id": "n1",
                    "knowledge_point_id": "kp1",
                    "course_id": "c1",
                    "heading": "第一章",
                    "snippet": "链表正文",
                    "stale": false
                }],
                "total": 1,
                "truncated": false
            })
        );
        assert_eq!(
            queries
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_slice(),
            ["链表".to_string()]
        );

        let mut injected_settings = get_backend_settings(&harness.conn).expect("读取设置失败");
        injected_settings.retrieval.routing = "not-a-route".to_string();
        let output = call_with(
            &harness.conn,
            &harness.registry,
            &injected_settings,
            "retrieve_notes",
            r#"{"query":"链表"}"#,
        );
        assert_tool_error(
            &output,
            "INTERNAL_ERROR",
            "工具执行失败，请稍后重试",
        );
        assert!(!output.contains("not-a-route"));

        let no_index = harness_without_index();
        let output = call(&no_index, "retrieve_notes", r#"{"query":"链表"}"#);
        assert_tool_error(
            &output,
            "INTERNAL_ERROR",
            "工具执行失败，请稍后重试",
        );
    }

    fn harness_without_index() -> Harness {
        let conn = setup_db();
        seed(&conn);
        let settings = get_backend_settings(&conn).expect("读取设置失败");
        Harness {
            conn,
            registry: missing_registry(),
            settings,
            tools: ToolRegistry::new(),
        }
    }

    #[test]
    fn retrieve_notes_limits_snippet_to_500_chars_and_truncates_to_4000_chars() {
        let mut harness = harness();
        let profile = create_profile(&mut harness.conn, "批量检索", "mock-local", 4);
        force_status(&harness.conn, &profile.id, "ready", 1, 12);
        set_active(&harness.conn, &profile.id);
        for index in 0..12 {
            insert_chunk(
                &harness.conn,
                &profile.id,
                &format!("chunk-{index:02}"),
                index,
                &format!("标题{index:02}"),
                &format!("片段{index:02}{}", "长".repeat(600)),
                &[1.0, 0.0, 0.0, 0.0],
            );
        }
        register_fixed(
            &harness.registry,
            &profile,
            vec![1.0, 0.0, 0.0, 0.0],
        );
        harness.settings = get_backend_settings(&harness.conn).expect("读取设置失败");

        let output = call(
            &harness,
            "retrieve_notes",
            r#"{"query":"长","top_k":12}"#,
        );
        assert!(output.chars().count() <= MAX_TOOL_RESULT_CHARS);
        let value = parse_json(&output);
        assert_eq!(value["total"], 12);
        assert_eq!(value["truncated"], true);
        let items = value["items"].as_array().unwrap();
        assert!(!items.is_empty());
        assert!(items.len() < 12);
        for item in items {
            assert!(
                item["snippet"].as_str().unwrap().chars().count()
                    <= RETRIEVE_SNIPPET_MAX_CHARS
            );
        }
        assert_eq!(
            items[0]["snippet"].as_str().unwrap().chars().count(),
            RETRIEVE_SNIPPET_MAX_CHARS
        );
    }

    #[test]
    fn retrieve_notes_returns_empty_list_when_cloud_scope_excludes_all_chunks() {
        let mut harness = harness();
        let now = "2026-01-01T00:00:00Z";
        harness
            .conn
            .execute(
                "INSERT INTO inference_providers
                    (id, kind, label, base_url, model, api_key_ref, capabilities,
                     timeout_ms, enabled, is_builtin, created_at, updated_at)
                 VALUES ('prov-cloud', 'openai_compatible', '测试云端',
                         'https://api.example.test/v1', 'cloud-model', 'key-ref-cloud', '{}',
                         1000, 1, 0, ?1, ?1)",
                [now],
            )
            .expect("写入云端提供方失败");
        harness
            .conn
            .execute(
                "INSERT INTO embedding_profiles
                    (id, provider_id, label, model, dim, normalize, chunk_size,
                     chunk_overlap, scope, created_at, updated_at)
                 VALUES ('cloud-profile', 'prov-cloud', '云端配置', 'cloud-model', 4, 1,
                         100, 0, ?1, ?2, ?2)",
                params![r#"{"course_ids":["c404"]}"#, now],
            )
            .expect("写入云端配置失败");
        harness
            .conn
            .execute(
                "INSERT INTO rag_index_status
                    (profile_id, status, active_generation, building_generation,
                     chunk_count, last_indexed_at, last_error, updated_at)
                 VALUES ('cloud-profile', 'ready', 1, NULL, 1,
                         '2026-01-02T00:00:00Z', NULL, '2026-01-02T00:00:00Z')",
                [],
            )
            .expect("写入云端状态失败");
        insert_chunk(
            &harness.conn,
            "cloud-profile",
            "cloud-chunk",
            0,
            "云端标题",
            "不可见云端块",
            &[1.0, 0.0, 0.0, 0.0],
        );
        grant_cloud_consent(&mut harness.conn).expect("授权云端失败");
        update_backend_settings(
            &mut harness.conn,
            &json!({ "chat": { "cloud_enabled": true } }),
        )
        .expect("启用云端失败");
        write_managed_retrieval_cloud_profile(&harness.conn, Some("cloud-profile"))
            .expect("绑定云端配置失败");

        let store: Arc<dyn CredentialStore> = Arc::new(
            MemoryCredentialStore::new()
                .with_secret("key-ref-cloud", "sk-test-DUMMY-1234567890"),
        );
        let transport = Arc::new(ScriptedCloudHttpTransport::new());
        transport.set_echo_dim(4);
        transport.push_vectors(&[vec![1.0, 0.0, 0.0, 0.0]]);
        harness.registry = missing_registry().with_cloud(store, transport);

        let mut settings = get_backend_settings(&harness.conn).expect("读取设置失败");
        settings.retrieval.routing = "cloud_first".to_string();
        harness.settings = settings;

        let output = call(&harness, "retrieve_notes", r#"{"query":"链表"}"#);
        assert_eq!(
            parse_json(&output),
            json!({ "items": [], "total": 0, "truncated": false })
        );
    }
}
