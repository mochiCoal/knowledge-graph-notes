//! 单篇笔记历史版本、笔记回收站与子树回收站 DTO。

use serde::{Deserialize, Serialize};

use crate::models::note::Note;
use crate::models::review::ReviewSyncSummary;

/// 历史快照来源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteVersionSource {
    Auto,
    Manual,
    ImportOverwrite,
    AiUpdate,
    AiCards,
    PreRestore,
}

impl NoteVersionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::ImportOverwrite => "import_overwrite",
            Self::AiUpdate => "ai_update",
            Self::AiCards => "ai_cards",
            Self::PreRestore => "pre_restore",
        }
    }
}

/// 保存时历史快照策略
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryPolicy {
    /// 普通保存：按自动保存合并与去重规则写入 `auto`
    Auto,
    /// 强制写入指定来源快照（仅做内容去重）
    Forced(NoteVersionSource),
    /// 不写快照
    None,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteVersionSummary {
    pub id: String,
    pub note_id: String,
    pub title: String,
    pub source: String,
    pub label: Option<String>,
    pub created_at: String,
    pub char_count: i64,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteVersionDetail {
    pub id: String,
    pub note_id: String,
    pub title: String,
    pub content: String,
    pub source: String,
    pub label: Option<String>,
    pub created_at: String,
    pub char_count: i64,
    pub content_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreNoteVersionResult {
    pub note: Note,
    pub sync: ReviewSyncSummary,
    pub pre_restore_version_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashNoteItem {
    pub note_id: String,
    pub title: String,
    pub excerpt: String,
    pub course_id: String,
    pub course_name: String,
    pub knowledge_point_id: String,
    pub knowledge_point_title: String,
    pub deleted_at: String,
    pub expire_at: String,
    pub remaining_days: i64,
    pub active_card_count: i64,
    pub version_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashEmptyResult {
    pub notes_purged: i64,
    pub subtrees_purged: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashSettingsView {
    pub retention_days: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashSubtreeItem {
    pub batch_id: String,
    pub entity_type: String,
    pub root_id: String,
    pub root_title: String,
    pub course_id: Option<String>,
    pub course_name: Option<String>,
    pub parent_id: Option<String>,
    pub deleted_at: String,
    pub expire_at: String,
    pub remaining_days: i64,
    pub note_count: i64,
    pub card_count: i64,
    pub relation_count: i64,
}

/// 恢复时父节点选择：未传（默认）、显式 null（根节点）、指定现存知识点 ID。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ParentIdChoice {
    #[default]
    Unset,
    Root,
    Existing(String),
}

impl Serialize for ParentIdChoice {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            ParentIdChoice::Existing(id) => serializer.serialize_some(id),
            ParentIdChoice::Unset | ParentIdChoice::Root => serializer.serialize_none(),
        }
    }
}

impl<'de> Deserialize<'de> for ParentIdChoice {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ParentIdVisitor;

        impl<'de> serde::de::Visitor<'de> for ParentIdVisitor {
            type Value = ParentIdChoice;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("null 或知识点 ID 字符串")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(ParentIdChoice::Root)
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(ParentIdChoice::Root)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                let value = String::deserialize(deserializer)?;
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    Ok(ParentIdChoice::Root)
                } else {
                    Ok(ParentIdChoice::Existing(trimmed.to_string()))
                }
            }
        }

        deserializer.deserialize_option(ParentIdVisitor)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashSubtreeRestoreOptions {
    #[serde(default)]
    pub parent_id: ParentIdChoice,
    #[serde(default)]
    pub on_duplicate_title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashSubtreeRestorePreview {
    pub entity_type: String,
    pub root_id: String,
    pub root_title: String,
    pub course_exists: bool,
    pub original_parent_id: Option<String>,
    pub original_parent_exists: bool,
    pub duplicate_titles: Vec<String>,
    pub relation_total: i64,
    pub internal_relation_count: i64,
    pub external_valid_count: i64,
    pub missing_relation_count: i64,
    pub tags_missing_count: i64,
    pub note_count: i64,
    pub card_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashSubtreeRestoreResult {
    pub restored_points: i64,
    pub restored_notes: i64,
    pub restored_cards: i64,
    pub restored_relations: i64,
    pub skipped_relations: i64,
    pub renamed_root: bool,
    pub root_id: String,
}
