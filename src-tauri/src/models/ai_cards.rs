//! AI 选文制卡 DTO 与存储结构。

use serde::{Deserialize, Serialize};

use crate::models::note::Note;
use crate::models::review::{CardDiagnostic, ReviewSyncSummary};

/// 前端可见的候选卡片视图（响应字段 snake_case）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardCandidateView {
    pub index: usize,
    pub kind: String,
    pub front: Option<String>,
    pub back: Option<String>,
    pub text: Option<String>,
    pub evidence: String,
    pub evidence_verified: bool,
    pub duplicate_of_card_id: Option<String>,
    pub duplicate_of_front_md: Option<String>,
    pub duplicate_of_index: Option<usize>,
    pub front_md: String,
    pub back_md: String,
    pub diagnostics: Vec<CardDiagnostic>,
    pub selectable_default: bool,
}

/// 持久化在 `ai_card_proposals.candidates_json` 中的候选记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardCandidateRecord {
    #[serde(flatten)]
    pub view: AiCardCandidateView,
    pub paragraph: String,
    pub front_hash: String,
    pub cloze_index: i64,
}

/// `candidates_json` 文档结构（含整批解析 / 截断 / 丢弃诊断）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardCandidatesDocument {
    pub version: u32,
    pub candidates: Vec<AiCardCandidateRecord>,
    #[serde(default)]
    pub diagnostics: Vec<CardDiagnostic>,
}

impl AiCardCandidatesDocument {
    pub fn new(
        candidates: Vec<AiCardCandidateRecord>,
        diagnostics: Vec<CardDiagnostic>,
    ) -> Self {
        Self {
            version: 1,
            candidates,
            diagnostics,
        }
    }
}

/// 提案详情响应
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardProposalView {
    pub id: String,
    pub note_id: String,
    pub selection_start: i64,
    pub selection_end: i64,
    pub selected_text: String,
    pub card_kind: String,
    pub requested_count: i64,
    pub base_content_hash: String,
    pub status: String,
    pub candidates: Vec<AiCardCandidateView>,
    pub diagnostics: Vec<CardDiagnostic>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub decided_at: Option<String>,
}

/// `apply_ai_card_proposal` 返回的同步结果摘要
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardApplyResultRecord {
    pub inserted_count: i64,
    pub sync: ReviewSyncSummary,
}

/// 应用提案时保存的撤销快照
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardUndoRecord {
    pub previous_content: String,
    pub applied_content: String,
    pub previous_title: String,
}

/// `start_ai_card_generation` 入参（camelCase）
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartAiCardGenerationInput {
    pub note_id: String,
    pub selection_start: i64,
    pub selection_end: i64,
    pub selected_text: String,
    #[serde(default)]
    pub base_content_hash: Option<String>,
    pub card_kind: String,
    pub requested_count: i64,
    #[serde(default)]
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartAiCardGenerationResult {
    pub job_id: String,
    pub note_id: String,
}

/// 后台生成结束事件 `ai-cards://generation-finished`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCardGenerationFinishedEvent {
    pub job_id: String,
    pub note_id: String,
    pub status: String,
    pub proposal_id: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
}

/// `apply_ai_card_proposal` 中前端提交的候选编辑结果（camelCase）
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AiCardSelectionInput {
    pub candidate_index: i64,
    pub kind: String,
    #[serde(default)]
    pub front: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyAiCardProposalResult {
    pub note: Note,
    pub proposal_id: String,
    pub inserted_count: i64,
    pub actual_new_count: i64,
    pub restored_count: i64,
    pub sync: ReviewSyncSummary,
    pub undo_available: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UndoAiCardProposalResult {
    pub note: Note,
    pub sync: ReviewSyncSummary,
}
