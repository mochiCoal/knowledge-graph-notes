//! 知识掌握度（3.3）模型与返回 DTO。
//!
//! 约定与 `models/review.rs` 一致：返回字段 `snake_case`，命令入参使用 `camelCase`。

use serde::{Deserialize, Serialize};

/// 掌握度统计范围
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasteryScope {
    Direct,
    Subtree,
}

impl MasteryScope {
    pub fn from_include_descendants(include_descendants: bool) -> Self {
        if include_descendants {
            Self::Subtree
        } else {
            Self::Direct
        }
    }
}

/// 图谱节点学习状态（严格按 §4.5 优先级求值，不在前端重复推导）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MasteryStatus {
    NoCards,
    NeedsConsolidation,
    Due,
    Insufficient,
    Stable,
}

impl MasteryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoCards => "no_cards",
            Self::NeedsConsolidation => "needs_consolidation",
            Self::Due => "due",
            Self::Insufficient => "insufficient",
            Self::Stable => "stable",
        }
    }
}

/// 状态阈值常量（随接口返回供界面解释）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryThresholds {
    pub min_reviews_for_stable: i64,
    pub recent_again_min: i64,
    pub recent_again_force: i64,
    pub recent_again_ratio: f64,
    pub window_days: i64,
}

/// 可解释证据
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasteryEvidence {
    pub active_card_count: i64,
    pub due_card_count: i64,
    pub new_card_count: i64,
    pub reviewed_card_count: i64,
    pub total_reviews: i64,
    pub recent_reviews: i64,
    pub recent_again_count: i64,
    pub recent_again_rate: f64,
    pub last_reviewed_at: Option<String>,
    pub window_days: i64,
    pub window_start_day: String,
    pub window_end_day: String,
    pub computed_at: String,
}

/// 单个知识点的掌握度摘要
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MasterySummary {
    pub point_id: String,
    pub course_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub depth: i64,
    pub status: MasteryStatus,
    pub evidence: MasteryEvidence,
}

/// `get_course_mastery` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CourseMasteryView {
    pub course_id: String,
    pub scope: MasteryScope,
    pub window_days: i64,
    pub thresholds: MasteryThresholds,
    pub computed_at: String,
    pub points: Vec<MasterySummary>,
}

/// 7 日趋势中的单日聚合
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasteryDailyPoint {
    pub day_key: String,
    pub total: i64,
    pub again: i64,
}

/// 错卡 / 到期卡列表项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasteryCardItem {
    pub card_id: String,
    pub note_id: String,
    pub knowledge_point_id: String,
    pub knowledge_point_title: String,
    pub note_title: String,
    pub front_md: String,
    pub phase: String,
    pub due_at: Option<String>,
    pub recent_again_count: i64,
    pub recent_reviews: i64,
    pub total_reviews: i64,
    pub last_reviewed_at: Option<String>,
}

/// `get_point_mastery_detail` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointMasteryDetailView {
    pub summary: MasterySummary,
    pub scope: MasteryScope,
    pub thresholds: MasteryThresholds,
    pub computed_at: String,
    pub daily: Vec<MasteryDailyPoint>,
    pub weak_cards: Vec<MasteryCardItem>,
    pub due_cards: Vec<MasteryCardItem>,
}

/// `get_course_mastery` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCourseMasteryInput {
    pub course_id: String,
    #[serde(default)]
    pub include_descendants: Option<bool>,
    #[serde(default)]
    pub now: Option<String>,
}

/// `get_point_mastery_detail` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetPointMasteryDetailInput {
    pub point_id: String,
    #[serde(default)]
    pub include_descendants: Option<bool>,
    #[serde(default)]
    pub now: Option<String>,
}
