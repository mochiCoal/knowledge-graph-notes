//! 间隔重复（FSRS）数据模型。
//!
//! 约定：
//! 1. 行模型与数据库列同名，字段使用 `snake_case`，时间字段为 UTC RFC 3339 文本；
//! 2. 返回 DTO 沿用 `snake_case`（`Serialize` 默认），命令入参在 T7 起使用
//!    `camelCase` 并 `#[serde(deny_unknown_fields)]`；
//! 3. `ReviewStateSnapshot` 对应 `review_logs.state_before/state_after` 的固定 JSON 结构；
//! 4. `CardKind`、`ExtractedCard`、`CardDiagnostic` 为解析器产物，不访问数据库。

use serde::{Deserialize, Serialize};

/// 卡片类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Basic,
    Cloze,
}

impl CardKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Cloze => "cloze",
        }
    }
}

/// `review_settings` 行（单行配置，`id = 1`）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewSettingsRow {
    pub id: i64,
    pub desired_retention: f64,
    pub daily_new_limit: i64,
    pub daily_review_limit: i64,
    pub day_cutoff_hour: i64,
    pub again_delay_minutes: i64,
    pub max_interval_days: i64,
    pub model_version: String,
    pub fsrs_parameters: Option<String>,
    pub updated_at: String,
}

/// `review_cards` 行
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCardRow {
    pub id: String,
    pub note_id: String,
    pub kind: String,
    pub cloze_index: i64,
    pub block_index: i64,
    pub heading_path: String,
    pub front_md: String,
    pub back_md: String,
    pub content_hash: String,
    pub front_hash: String,
    pub status: String,
    pub orphaned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// `review_states` 行
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewStateRow {
    pub card_id: String,
    pub phase: String,
    pub due_at: Option<String>,
    pub last_reviewed_at: Option<String>,
    pub stability: Option<f64>,
    pub stability_fast: Option<f64>,
    pub difficulty: Option<f64>,
    pub interval_days: f64,
    pub reps: i64,
    pub lapses: i64,
    pub model_version: String,
    pub updated_at: String,
}

/// `review_logs` 行
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewLogRow {
    pub id: String,
    pub card_id: String,
    pub request_id: String,
    pub session_id: Option<String>,
    pub rating: i64,
    pub phase_before: String,
    pub phase_after: String,
    pub reviewed_at: String,
    pub day_key: String,
    pub elapsed_days: f64,
    pub scheduled_days: f64,
    pub duration_ms: Option<i64>,
    pub state_before: Option<String>,
    pub state_after: String,
    pub model_version: String,
    pub parameters_hash: String,
}

/// 复习状态 JSON 快照（`review_logs.state_before/state_after`）
///
/// 字段固定且与 `review_states` 行同名；`new` 状态所有可空字段为 `null`，
/// `interval_days = 0.0`、`reps = 0`、`lapses = 0`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewStateSnapshot {
    pub phase: String,
    pub due_at: Option<String>,
    pub last_reviewed_at: Option<String>,
    pub stability: Option<f64>,
    pub stability_fast: Option<f64>,
    pub difficulty: Option<f64>,
    pub interval_days: f64,
    pub reps: i64,
    pub lapses: i64,
    pub model_version: String,
}

impl ReviewStateSnapshot {
    /// 构造 `phase = 'new'` 的空状态快照
    pub fn new(model_version: impl Into<String>) -> Self {
        Self {
            phase: "new".to_string(),
            due_at: None,
            last_reviewed_at: None,
            stability: None,
            stability_fast: None,
            difficulty: None,
            interval_days: 0.0,
            reps: 0,
            lapses: 0,
            model_version: model_version.into(),
        }
    }

    /// 由 `review_states` 行生成快照
    pub fn from_state_row(row: &ReviewStateRow) -> Self {
        Self {
            phase: row.phase.clone(),
            due_at: row.due_at.clone(),
            last_reviewed_at: row.last_reviewed_at.clone(),
            stability: row.stability,
            stability_fast: row.stability_fast,
            difficulty: row.difficulty,
            interval_days: row.interval_days,
            reps: row.reps,
            lapses: row.lapses,
            model_version: row.model_version.clone(),
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| format!("序列化复习状态快照失败：{e}"))
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("解析复习状态快照失败：{e}"))
    }
}

/// 同步摘要（单笔记同步与全量重建共用）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSyncSummary {
    pub notes_scanned: i64,
    pub cards_created: i64,
    pub cards_updated: i64,
    pub cards_orphaned: i64,
    pub cards_restored: i64,
    pub orphans_purged: i64,
}

/// 解析器产出的卡片（不直接入库，由同步层映射为 `review_cards` 行）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedCard {
    pub kind: CardKind,
    pub cloze_index: i64,
    pub block_index: i64,
    pub heading_path: String,
    pub front_md: String,
    pub back_md: String,
    pub source_text: String,
    pub prefix_hash: String,
    pub content_hash: String,
    /// 解析时记录的 1 起始行号（不参与 T2 卡片 JSON 序列化）
    #[serde(skip)]
    pub line: u32,
}

/// 解析诊断（永不阻止笔记保存）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDiagnostic {
    pub code: String,
    pub message: String,
    pub line: u32,
    pub column: u32,
    pub severity: String,
}

/// `preview_note_cards` 入参（`camelCase`；`noteId` 为预留参数）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewNoteCardsInput {
    pub content: String,
    #[serde(default)]
    pub note_id: Option<String>,
}

/// 草稿预览中的单张卡片
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewNoteCard {
    pub kind: String,
    pub cloze_index: i64,
    pub block_index: i64,
    pub heading_path: String,
    pub front_md: String,
    pub back_md: String,
    pub line: u32,
}

/// 草稿预览卡片数量汇总
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewNoteCardsCounts {
    pub basic: i64,
    pub cloze: i64,
    pub total: i64,
}

/// `preview_note_cards` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewNoteCardsResult {
    pub cards: Vec<PreviewNoteCard>,
    pub diagnostics: Vec<CardDiagnostic>,
    pub counts: PreviewNoteCardsCounts,
}

/// 已保存笔记的复习摘要
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteReviewSummary {
    pub note_id: String,
    pub active_count: i64,
    pub basic_count: i64,
    pub cloze_count: i64,
    pub orphaned_count: i64,
    pub due_count: i64,
    pub new_count: i64,
    pub diagnostics: Vec<CardDiagnostic>,
}

/// 当日计数（`TodayReviewCounts`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayReviewCounts {
    pub day_key: String,
    pub new_done: i64,
    pub new_limit: i64,
    pub new_remaining: i64,
    pub new_available: i64,
    pub due_learning: i64,
    pub due_review: i64,
    pub review_done: i64,
    pub review_limit: i64,
    pub review_remaining: i64,
    pub next_reset_at: String,
}

/// 概览中的卡片总数
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewTotals {
    pub active_cards: i64,
    pub new_cards: i64,
    pub orphaned_cards: i64,
}

/// `get_review_overview` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewOverview {
    pub today: TodayReviewCounts,
    pub totals: ReviewTotals,
    pub next_due_at: Option<String>,
    pub streak_days: i64,
}

/// 复习队列项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewQueueItem {
    pub card_id: String,
    pub note_id: String,
    pub knowledge_point_id: String,
    pub course_id: String,
    pub note_title: String,
    pub knowledge_point_title: String,
    pub course_name: String,
    pub kind: String,
    pub cloze_index: i64,
    pub front_md: String,
    pub heading_path: String,
    pub phase: String,
    pub due_at: Option<String>,
    pub is_new: bool,
}

/// 队列中各类截断后的可入队数量
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewQueueCounts {
    pub due_learning: i64,
    pub due_review: i64,
    pub new_available: i64,
}

/// 队列知识点作用域（`get_review_queue` 可选参数）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewQueueScope {
    pub knowledge_point_id: String,
    pub include_descendants: bool,
}

/// `get_review_queue` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewQueueResult {
    pub items: Vec<ReviewQueueItem>,
    pub counts: ReviewQueueCounts,
    pub next_due_at: Option<String>,
    pub scope: Option<ReviewQueueScope>,
}

/// `get_review_queue` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetReviewQueueInput {
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub knowledge_point_id: Option<String>,
    #[serde(default)]
    pub include_descendants: Option<bool>,
}

/// `preview_review` 入参
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewReviewInput {
    pub card_id: String,
}

/// 四档评分预览项
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewRating {
    pub rating: i64,
    pub label: String,
    pub interval_days: f64,
    pub interval_label: String,
    pub due_at: String,
}

/// `preview_review` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewReviewResult {
    pub card_id: String,
    pub note_id: String,
    pub phase: String,
    pub front_md: String,
    pub back_md: String,
    pub ratings: Vec<PreviewRating>,
}

/// `submit_review` 入参（`camelCase`，拒绝未知字段）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitReviewInput {
    pub card_id: String,
    pub rating: i64,
    pub request_id: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
}

/// `submit_review` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubmitReviewResult {
    pub card_id: String,
    pub phase: String,
    pub due_at: String,
    pub interval_days: f64,
    pub already_applied: bool,
    pub today: TodayReviewCounts,
}

/// `undo_last_review` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoLastReviewResult {
    pub card_id: String,
    pub phase: String,
    pub due_at: Option<String>,
    pub today: TodayReviewCounts,
}

/// 设置视图（`get_review_settings` / `update_review_settings` 返回）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewSettingsView {
    pub desired_retention: f64,
    pub daily_new_limit: i64,
    pub daily_review_limit: i64,
    pub day_cutoff_hour: i64,
    pub again_delay_minutes: i64,
    pub max_interval_days: i64,
    pub model_version: String,
    pub uses_default_parameters: bool,
    pub parameters_hash: String,
    pub updated_at: String,
}

/// `update_review_settings` 入参：必须提供全部 6 个可编辑字段
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateReviewSettingsInput {
    pub desired_retention: f64,
    pub daily_new_limit: i64,
    pub daily_review_limit: i64,
    pub day_cutoff_hour: i64,
    pub again_delay_minutes: i64,
    pub max_interval_days: i64,
}

/// 统计每日聚合行
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewDailyStat {
    pub day_key: String,
    pub reviewed_total: i64,
    pub new_learned: i64,
    pub review_done: i64,
    pub learning_reviews: i64,
    pub again_count: i64,
    pub again_rate: Option<f64>,
}

/// 未来 7 天到期预测项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewForecastDay {
    pub day_key: String,
    pub due_count: i64,
}

/// 卡片阶段分布
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPhaseCounts {
    pub new: i64,
    pub learning: i64,
    pub relearning: i64,
    pub review: i64,
    pub orphaned: i64,
}

/// `get_review_stats` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewStatsResult {
    pub days: i64,
    pub daily: Vec<ReviewDailyStat>,
    pub forecast: Vec<ReviewForecastDay>,
    pub phase_counts: ReviewPhaseCounts,
}

/// `get_review_stats` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetReviewStatsInput {
    #[serde(default)]
    pub days: Option<i64>,
}

/// `resync_review_cards` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResyncReviewCardsInput {
    #[serde(default)]
    pub note_id: Option<String>,
}

/// `resync_review_cards` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResyncReviewCardsResult {
    pub note_id: Option<String>,
    pub notes_scanned: i64,
    pub cards_created: i64,
    pub cards_updated: i64,
    pub cards_orphaned: i64,
    pub cards_restored: i64,
    pub orphans_purged: i64,
}

impl ResyncReviewCardsResult {
    pub fn from_summary(note_id: Option<String>, summary: ReviewSyncSummary) -> Self {
        Self {
            note_id,
            notes_scanned: summary.notes_scanned,
            cards_created: summary.cards_created,
            cards_updated: summary.cards_updated,
            cards_orphaned: summary.cards_orphaned,
            cards_restored: summary.cards_restored,
            orphans_purged: summary.orphans_purged,
        }
    }
}

/// `list_review_cards` 入参（支持按状态、阶段、课程、知识点、笔记、关键字过滤）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListReviewCardsInput {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub course_id: Option<String>,
    #[serde(default)]
    pub knowledge_point_id: Option<String>,
    #[serde(default)]
    pub note_id: Option<String>,
    #[serde(default)]
    pub keyword: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

/// 卡片浏览列表项
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewCardListItem {
    pub card_id: String,
    pub note_id: String,
    pub knowledge_point_id: String,
    pub course_id: String,
    pub note_title: String,
    pub knowledge_point_title: String,
    pub course_name: String,
    pub kind: String,
    pub cloze_index: i64,
    pub front_md: String,
    pub back_md: String,
    pub heading_path: String,
    pub block_index: i64,
    pub status: String,
    pub orphaned_at: Option<String>,
    pub phase: String,
    pub due_at: Option<String>,
    pub interval_days: f64,
    pub reps: i64,
    pub lapses: i64,
    pub last_reviewed_at: Option<String>,
}

/// `list_review_cards` 返回结果
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListReviewCardsResult {
    pub total: i64,
    pub items: Vec<ReviewCardListItem>,
}

/// `purge_orphaned_review_cards` 入参
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurgeOrphanedReviewCardsInput {
    #[serde(default)]
    pub older_than_days: Option<i64>,
}

/// `purge_orphaned_review_cards` 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgeOrphanedReviewCardsResult {
    pub purged_cards: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn review_state_snapshot_new_matches_nullable_conventions() {
        let snapshot = ReviewStateSnapshot::new("fsrs-7");
        assert_eq!(snapshot.phase, "new");
        assert_eq!(snapshot.due_at, None);
        assert_eq!(snapshot.last_reviewed_at, None);
        assert_eq!(snapshot.stability, None);
        assert_eq!(snapshot.stability_fast, None);
        assert_eq!(snapshot.difficulty, None);
        assert_eq!(snapshot.interval_days, 0.0);
        assert_eq!(snapshot.reps, 0);
        assert_eq!(snapshot.lapses, 0);
        assert_eq!(snapshot.model_version, "fsrs-7");

        let value = serde_json::to_value(&snapshot).expect("序列化快照失败");
        let object = value.as_object().expect("快照应为 JSON 对象");
        assert_eq!(object.len(), 10);
        for key in [
            "phase",
            "due_at",
            "last_reviewed_at",
            "stability",
            "stability_fast",
            "difficulty",
            "interval_days",
            "reps",
            "lapses",
            "model_version",
        ] {
            assert!(object.contains_key(key), "快照缺少字段：{key}");
        }
        for key in [
            "due_at",
            "last_reviewed_at",
            "stability",
            "stability_fast",
            "difficulty",
        ] {
            assert!(object[key].is_null(), "new 状态的 {key} 应为 null");
        }
        assert_eq!(object["phase"], json!("new"));
        assert_eq!(object["interval_days"], json!(0.0));
        assert_eq!(object["reps"], json!(0));
        assert_eq!(object["lapses"], json!(0));
        assert_eq!(object["model_version"], json!("fsrs-7"));

        let json_text = snapshot.to_json().expect("快照转 JSON 失败");
        assert!(json_text.contains("\"due_at\":null"));
        let parsed = ReviewStateSnapshot::from_json(&json_text).expect("解析快照失败");
        assert_eq!(parsed, snapshot);
    }

    #[test]
    fn review_state_snapshot_roundtrips_fixed_field_schema() {
        let raw = r#"{
            "phase": "review",
            "due_at": "2026-12-20T04:00:00+00:00",
            "last_reviewed_at": "2026-12-19T10:00:00+00:00",
            "stability": 3.9221,
            "stability_fast": 3.13768,
            "difficulty": 3.5307243,
            "interval_days": 4.0,
            "reps": 1,
            "lapses": 0,
            "model_version": "fsrs-7"
        }"#;

        let snapshot = ReviewStateSnapshot::from_json(raw).expect("解析快照失败");
        assert_eq!(snapshot.phase, "review");
        assert_eq!(
            snapshot.due_at.as_deref(),
            Some("2026-12-20T04:00:00+00:00")
        );
        assert_eq!(
            snapshot.last_reviewed_at.as_deref(),
            Some("2026-12-19T10:00:00+00:00")
        );
        assert!((snapshot.stability.unwrap() - 3.9221).abs() < 1e-9);
        assert!((snapshot.stability_fast.unwrap() - 3.13768).abs() < 1e-9);
        assert!((snapshot.difficulty.unwrap() - 3.5307243).abs() < 1e-9);
        assert_eq!(snapshot.interval_days, 4.0);
        assert_eq!(snapshot.reps, 1);
        assert_eq!(snapshot.lapses, 0);
        assert_eq!(snapshot.model_version, "fsrs-7");

        let value: Value = serde_json::from_str(&snapshot.to_json().expect("快照转 JSON 失败"))
            .expect("解析序列化结果失败");
        let object = value.as_object().expect("快照应为 JSON 对象");
        assert_eq!(object.len(), 10);
        assert_eq!(object["phase"], json!("review"));
        assert_eq!(object["due_at"], json!("2026-12-20T04:00:00+00:00"));
        assert_eq!(object["interval_days"], json!(4.0));
        assert_eq!(object["model_version"], json!("fsrs-7"));

        let row = ReviewStateRow {
            card_id: "c1".to_string(),
            phase: "review".to_string(),
            due_at: Some("2026-12-20T04:00:00+00:00".to_string()),
            last_reviewed_at: Some("2026-12-19T10:00:00+00:00".to_string()),
            stability: Some(3.9221),
            stability_fast: Some(3.13768),
            difficulty: Some(3.5307243),
            interval_days: 4.0,
            reps: 1,
            lapses: 0,
            model_version: "fsrs-7".to_string(),
            updated_at: "2026-12-19T10:00:00+00:00".to_string(),
        };
        assert_eq!(ReviewStateSnapshot::from_state_row(&row), snapshot);

        let new_row = ReviewStateRow {
            card_id: "c2".to_string(),
            phase: "new".to_string(),
            due_at: None,
            last_reviewed_at: None,
            stability: None,
            stability_fast: None,
            difficulty: None,
            interval_days: 0.0,
            reps: 0,
            lapses: 0,
            model_version: "fsrs-7".to_string(),
            updated_at: "2026-12-19T10:00:00+00:00".to_string(),
        };
        assert_eq!(
            ReviewStateSnapshot::from_state_row(&new_row),
            ReviewStateSnapshot::new("fsrs-7")
        );
    }

    #[test]
    fn review_state_snapshot_rejects_invalid_json_and_unknown_fields() {
        assert!(ReviewStateSnapshot::from_json("not json").is_err());
        assert!(
            ReviewStateSnapshot::from_json(r#"{"phase":"new"}"#).is_err(),
            "缺少固定字段应反序列化失败"
        );
        let with_extra = r#"{
            "phase": "new",
            "due_at": null,
            "last_reviewed_at": null,
            "stability": null,
            "stability_fast": null,
            "difficulty": null,
            "interval_days": 0.0,
            "reps": 0,
            "lapses": 0,
            "model_version": "fsrs-7",
            "extra": 1
        }"#;
        assert!(
            ReviewStateSnapshot::from_json(with_extra).is_err(),
            "未知字段应反序列化失败"
        );
    }

    #[test]
    fn extracted_card_and_diagnostic_serialize_complete_fields() {
        let card = ExtractedCard {
            kind: CardKind::Cloze,
            cloze_index: 2,
            block_index: 3,
            heading_path: "第三章 / B+ 树".to_string(),
            front_md: "TCP 是 {{c1::面向连接}}的、[…]传输层协议。".to_string(),
            back_md: "TCP 是 {{c1::面向连接}}的、**可靠的**传输层协议。".to_string(),
            source_text: "TCP 是 {{c1::面向连接}}的、{{c2::可靠的}}传输层协议。".to_string(),
            prefix_hash: "prefix-hash".to_string(),
            content_hash: "content-hash".to_string(),
            line: 0,
        };
        let value = serde_json::to_value(&card).expect("序列化卡片失败");
        let object = value.as_object().expect("卡片应为 JSON 对象");
        assert_eq!(object.len(), 9);
        assert_eq!(object["kind"], json!("cloze"));
        assert_eq!(object["cloze_index"], json!(2));
        assert_eq!(object["block_index"], json!(3));
        assert_eq!(object["heading_path"], json!("第三章 / B+ 树"));
        assert_eq!(object["front_md"], json!(card.front_md));
        assert_eq!(object["back_md"], json!(card.back_md));
        assert_eq!(object["source_text"], json!(card.source_text));
        assert_eq!(object["prefix_hash"], json!("prefix-hash"));
        assert_eq!(object["content_hash"], json!("content-hash"));

        assert_eq!(
            serde_json::to_value(CardKind::Basic).expect("序列化卡片类型失败"),
            json!("basic")
        );

        let diagnostic = CardDiagnostic {
            code: "CLOZE_INVALID_INDEX".to_string(),
            message: "挖空编号必须为 1–99 的整数".to_string(),
            line: 12,
            column: 8,
            severity: "warning".to_string(),
        };
        let value = serde_json::to_value(&diagnostic).expect("序列化诊断失败");
        let object = value.as_object().expect("诊断应为 JSON 对象");
        assert_eq!(object.len(), 5);
        assert_eq!(object["code"], json!("CLOZE_INVALID_INDEX"));
        assert_eq!(object["message"], json!("挖空编号必须为 1–99 的整数"));
        assert_eq!(object["line"], json!(12));
        assert_eq!(object["column"], json!(8));
        assert_eq!(object["severity"], json!("warning"));
    }

    #[test]
    fn row_models_serialize_with_columns_as_snake_case_fields() {
        let settings = ReviewSettingsRow {
            id: 1,
            desired_retention: 0.9,
            daily_new_limit: 20,
            daily_review_limit: 200,
            day_cutoff_hour: 4,
            again_delay_minutes: 10,
            max_interval_days: 36500,
            model_version: "fsrs-7".to_string(),
            fsrs_parameters: None,
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let value = serde_json::to_value(&settings).expect("序列化设置失败");
        assert_eq!(value.as_object().unwrap().len(), 10);

        let card = ReviewCardRow {
            id: "c1".to_string(),
            note_id: "n1".to_string(),
            kind: "basic".to_string(),
            cloze_index: 0,
            block_index: 1,
            heading_path: String::new(),
            front_md: "正面".to_string(),
            back_md: "背面".to_string(),
            content_hash: "ch".to_string(),
            front_hash: "fh".to_string(),
            status: "active".to_string(),
            orphaned_at: None,
            created_at: "t".to_string(),
            updated_at: "t".to_string(),
        };
        let value = serde_json::to_value(&card).expect("序列化卡片行失败");
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 14);
        assert!(object.contains_key("note_id"));
        assert!(object.contains_key("orphaned_at"));

        let state = ReviewStateRow {
            card_id: "c1".to_string(),
            phase: "new".to_string(),
            due_at: None,
            last_reviewed_at: None,
            stability: None,
            stability_fast: None,
            difficulty: None,
            interval_days: 0.0,
            reps: 0,
            lapses: 0,
            model_version: "fsrs-7".to_string(),
            updated_at: "t".to_string(),
        };
        let value = serde_json::to_value(&state).expect("序列化状态行失败");
        assert_eq!(value.as_object().unwrap().len(), 12);

        let log = ReviewLogRow {
            id: "l1".to_string(),
            card_id: "c1".to_string(),
            request_id: "req-1".to_string(),
            session_id: None,
            rating: 3,
            phase_before: "new".to_string(),
            phase_after: "review".to_string(),
            reviewed_at: "t".to_string(),
            day_key: "2026-12-19".to_string(),
            elapsed_days: 0.0,
            scheduled_days: 1.0,
            duration_ms: Some(1200),
            state_before: None,
            state_after: "{}".to_string(),
            model_version: "fsrs-7".to_string(),
            parameters_hash: "ph".to_string(),
        };
        let value = serde_json::to_value(&log).expect("序列化日志行失败");
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 16);
        assert!(object.contains_key("request_id"));
        assert!(object.contains_key("state_after"));

        let summary = ReviewSyncSummary {
            notes_scanned: 1,
            cards_created: 2,
            cards_updated: 3,
            cards_orphaned: 4,
            cards_restored: 5,
            orphans_purged: 6,
        };
        let value = serde_json::to_value(&summary).expect("序列化同步摘要失败");
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 6);
        assert_eq!(object["notes_scanned"], json!(1));
        assert_eq!(object["orphans_purged"], json!(6));
    }
}
