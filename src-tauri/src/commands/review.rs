//! 复习核心命令层与可注入时钟/时区的内部服务函数。
//!
//! Tauri 命令只负责参数接收、获取连接、调用核心函数与错误包装；核心逻辑接受
//! 显式的 `now` 与 `TimeZoneSpec`，便于单元测试固定时钟。

use chrono::{DateTime, Utc};
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior, params, params_from_iter,
    types::Value,
};
use tauri::AppHandle;
use uuid::Uuid;

use crate::db::{db_error, get_connection};
use crate::models::mastery::{CourseMasteryView, PointMasteryDetailView};
use crate::models::review::{
    CardKind, ListReviewCardsInput, ListReviewCardsResult, NoteReviewSummary, PreviewNoteCard,
    PreviewNoteCardsCounts, PreviewNoteCardsResult, PreviewReviewResult, PreviewRating,
    PurgeOrphanedReviewCardsInput, PurgeOrphanedReviewCardsResult, ResyncReviewCardsInput,
    ResyncReviewCardsResult, ReviewCardListItem, ReviewOverview, ReviewQueueResult, ReviewSettingsRow,
    ReviewSettingsView, ReviewStatsResult, ReviewStateRow, ReviewStateSnapshot, SubmitReviewInput,
    SubmitReviewResult, UndoLastReviewResult, UpdateReviewSettingsInput,
};
use crate::review::markdown::parse_note_cards;
use crate::review::mastery::{
    get_course_mastery as query_course_mastery,
    get_point_mastery_detail as query_point_mastery_detail,
};
use crate::review::queue::{
    get_review_queue_scoped as query_review_queue_scoped, load_review_settings_row,
    today_review_counts,
};
#[cfg(test)]
use crate::review::queue::get_review_queue as query_review_queue;
use crate::review::scheduler::{
    FsrsEngine, Rating, ReviewCardState, SchedulerError, SchedulerSettings, TimeZoneSpec,
    compute_review_outcome,
};
use crate::review::stats::{
    get_review_overview as query_review_overview, get_review_stats as query_review_stats,
};
use crate::review::retention::ORPHAN_CARDS;
use crate::review::sync::{purge_orphaned_cards, resync_all};

const DURATION_MAX_MS: i64 = 600_000;
const DEFAULT_CARD_LIST_LIMIT: i64 = 50;
const MAX_CARD_LIST_LIMIT: i64 = 200;

fn review_error(code: &str, message: impl std::fmt::Display) -> String {
    format!("{code}: {message}")
}

fn map_scheduler_error(error: SchedulerError) -> String {
    error.to_prefixed_message()
}

fn map_state_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewStateRow> {
    Ok(ReviewStateRow {
        card_id: row.get(0)?,
        phase: row.get(1)?,
        due_at: row.get(2)?,
        last_reviewed_at: row.get(3)?,
        stability: row.get(4)?,
        stability_fast: row.get(5)?,
        difficulty: row.get(6)?,
        interval_days: row.get(7)?,
        reps: row.get(8)?,
        lapses: row.get(9)?,
        model_version: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn load_state_row(conn: &Connection, card_id: &str) -> Result<Option<ReviewStateRow>, String> {
    conn.query_row(
        "SELECT card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                difficulty, interval_days, reps, lapses, model_version, updated_at
         FROM review_states
         WHERE card_id = ?1",
        params![card_id],
        map_state_row,
    )
    .optional()
    .map_err(|e| db_error("读取复习状态", e))
}

fn card_kind_string(kind: CardKind) -> String {
    kind.as_str().to_string()
}

/// 草稿预览核心：不访问数据库、不写库，`noteId` 为预留参数。
pub fn preview_note_cards_service(
    content: &str,
    note_id: Option<&str>,
) -> PreviewNoteCardsResult {
    let _ = note_id;
    let parsed = parse_note_cards(content);
    let mut basic = 0_i64;
    let mut cloze = 0_i64;
    let cards: Vec<PreviewNoteCard> = parsed
        .cards
        .into_iter()
        .map(|card| {
            match card.kind {
                CardKind::Basic => basic += 1,
                CardKind::Cloze => cloze += 1,
            }
            PreviewNoteCard {
                kind: card_kind_string(card.kind),
                cloze_index: card.cloze_index,
                block_index: card.block_index,
                heading_path: card.heading_path,
                front_md: card.front_md,
                back_md: card.back_md,
                line: card.line,
            }
        })
        .collect();
    let total = basic + cloze;
    PreviewNoteCardsResult {
        cards,
        diagnostics: parsed.diagnostics,
        counts: PreviewNoteCardsCounts {
            basic,
            cloze,
            total,
        },
    }
}

/// 已保存笔记的复习摘要核心查询
pub fn get_note_review_summary_at(
    conn: &Connection,
    note_id: &str,
    now: DateTime<Utc>,
) -> Result<NoteReviewSummary, String> {
    let content: Option<String> = conn
        .query_row(
            "SELECT content FROM notes n
             WHERE n.id = ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
            params![note_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| db_error("读取笔记", e))?;
    let Some(content) = content else {
        return Err(review_error("REVIEW_NOTE_NOT_FOUND", "笔记不存在"));
    };

    let (active_count, basic_count, cloze_count, orphaned_count): (i64, i64, i64, i64) = conn
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN status = 'active' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'active' AND kind = 'basic' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'active' AND kind = 'cloze' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'orphaned' THEN 1 ELSE 0 END), 0)
             FROM review_cards
             WHERE note_id = ?1",
            params![note_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| db_error("统计笔记复习卡片", e))?;

    let now_text = now.to_rfc3339();
    let (due_count, new_count): (i64, i64) = conn
        .query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN rc.status = 'active'
                                       AND rs.phase IN ('learning', 'relearning', 'review')
                                       AND rs.due_at IS NOT NULL AND rs.due_at <= ?2 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN rc.status = 'active' AND rs.phase = 'new' THEN 1 ELSE 0 END), 0)
             FROM review_cards rc
             JOIN review_states rs ON rs.card_id = rc.id
             WHERE rc.note_id = ?1",
            params![note_id, now_text],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| db_error("统计笔记到期卡片", e))?;

    let parsed = parse_note_cards(&content);

    Ok(NoteReviewSummary {
        note_id: note_id.to_string(),
        active_count,
        basic_count,
        cloze_count,
        orphaned_count,
        due_count,
        new_count,
        diagnostics: parsed.diagnostics,
    })
}

/// 概览核心查询（委托统计内核）
pub fn get_review_overview_at(
    conn: &Connection,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewOverview, String> {
    let settings = load_review_settings_row(conn)?;
    query_review_overview(conn, &settings, now, timezone)
}

/// 统计核心查询（委托统计内核）
pub fn get_review_stats_at(
    conn: &Connection,
    days: Option<i64>,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewStatsResult, String> {
    let settings = load_review_settings_row(conn)?;
    query_review_stats(conn, &settings, days, now, timezone)
}

/// 队列核心查询（委托队列内核）
#[cfg(test)]
pub fn get_review_queue_at(
    conn: &Connection,
    limit: Option<i64>,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewQueueResult, String> {
    let settings = load_review_settings_row(conn)?;
    query_review_queue(conn, &settings, limit, now, timezone)
}

/// 带知识点作用域的队列核心查询
pub fn get_review_queue_scoped_at(
    conn: &Connection,
    limit: Option<i64>,
    knowledge_point_id: Option<&str>,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewQueueResult, String> {
    let settings = load_review_settings_row(conn)?;
    query_review_queue_scoped(
        conn,
        &settings,
        limit,
        knowledge_point_id,
        include_descendants,
        now,
        timezone,
    )
}

/// 课程掌握度核心查询
pub fn get_course_mastery_at(
    conn: &Connection,
    course_id: &str,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<CourseMasteryView, String> {
    query_course_mastery(conn, course_id, include_descendants, now, timezone)
}

/// 知识点掌握度详情核心查询
pub fn get_point_mastery_detail_at(
    conn: &Connection,
    point_id: &str,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<PointMasteryDetailView, String> {
    query_point_mastery_detail(conn, point_id, include_descendants, now, timezone)
}

fn parse_optional_now(now: Option<String>) -> Result<DateTime<Utc>, String> {
    match now {
        None => Ok(Utc::now()),
        Some(raw) => DateTime::parse_from_rfc3339(raw.trim())
            .map(|value| value.with_timezone(&Utc))
            .map_err(|_| "MASTERY_QUERY_FAILED: now 参数不是合法的 RFC3339 时间".to_string()),
    }
}

/// `preview_review` 核心查询：只允许 active 卡、不写库。
pub fn preview_review_at(
    conn: &Connection,
    card_id: &str,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<PreviewReviewResult, String> {
    let card_id = card_id.trim();
    if card_id.is_empty() {
        return Err(review_error("REVIEW_REQUEST_INVALID", "卡片 ID 不能为空"));
    }

    let card: Option<(String, String, String, String, String)> = conn
        .query_row(
            "SELECT rc.id, rc.note_id, rc.status, rc.front_md, rc.back_md
             FROM review_cards rc
             WHERE rc.id = ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
            params![card_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(|e| db_error("读取复习卡片", e))?;
    let Some((id, note_id, status, front_md, back_md)) = card else {
        return Err(review_error("REVIEW_CARD_NOT_FOUND", "卡片不存在或已删除"));
    };
    if status != "active" {
        return Err(review_error(
            "REVIEW_CARD_ORPHANED",
            "卡片当前为孤儿态，不能预览",
        ));
    }

    let state_row = load_state_row(conn, &id)?
        .ok_or_else(|| review_error("REVIEW_VALIDATION_FAILED", "卡片缺少复习状态"))?;
    let settings_row = load_review_settings_row(conn)?;
    let settings = SchedulerSettings::from(&settings_row);
    let state = ReviewCardState::from_state_row(&state_row).map_err(map_scheduler_error)?;
    let outcome = compute_review_outcome(&state, Rating::Good, now, &settings, timezone)
        .map_err(map_scheduler_error)?;

    let ratings = outcome
        .previews
        .iter()
        .map(|preview| PreviewRating {
            rating: preview.rating.value(),
            label: preview.label.to_string(),
            interval_days: preview.interval_days,
            interval_label: preview.interval_label.clone(),
            due_at: preview.due_at.to_rfc3339(),
        })
        .collect();

    Ok(PreviewReviewResult {
        card_id: id,
        note_id,
        phase: state.phase.as_str().to_string(),
        front_md,
        back_md,
        ratings,
    })
}

fn validate_submit_input(
    input: &SubmitReviewInput,
) -> Result<(String, Rating, String, Option<i64>), String> {
    let card_id = input.card_id.trim().to_string();
    if card_id.is_empty() {
        return Err(review_error("REVIEW_REQUEST_INVALID", "卡片 ID 不能为空"));
    }
    let rating = Rating::from_i64(input.rating).map_err(map_scheduler_error)?;
    let request_id = input.request_id.trim().to_string();
    if request_id.is_empty() || Uuid::parse_str(&request_id).is_err() {
        return Err(review_error(
            "REVIEW_REQUEST_INVALID",
            "requestId 必须是合法的 UUID",
        ));
    }
    let duration_ms = input
        .duration_ms
        .map(|value| value.clamp(0, DURATION_MAX_MS));
    Ok((card_id, rating, request_id, duration_ms))
}

/// `submit_review` 核心事务：幂等检查先于卡片加载；任何错误回滚。
pub fn submit_review_at(
    conn: &Connection,
    input: &SubmitReviewInput,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<SubmitReviewResult, String> {
    let (card_id, rating, request_id, duration_ms) = validate_submit_input(input)?;
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始提交复习事务", e))?;

    // 幂等检查必须先于卡片加载，保证重复请求在卡片后续变孤儿后仍可返回历史结果。
    let existing: Option<(String, i64, String)> = transaction
        .query_row(
            "SELECT card_id, rating, state_after
             FROM review_logs
             WHERE request_id = ?1",
            params![request_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| db_error("查询复习请求日志", e))?;

    if let Some((existing_card_id, existing_rating, state_after_json)) = existing {
        if existing_card_id != card_id || existing_rating != rating.value() {
            return Err(review_error(
                "REVIEW_REQUEST_CONFLICT",
                format!(
                    "requestId 已用于其他卡片或评分（原卡片 {}，原评分 {}）",
                    existing_card_id, existing_rating
                ),
            ));
        }
        let snapshot = ReviewStateSnapshot::from_json(&state_after_json).map_err(|e| {
            review_error("REVIEW_VALIDATION_FAILED", format!("历史评分状态快照非法：{e}"))
        })?;
        let due_at = snapshot.due_at.clone().ok_or_else(|| {
            review_error("REVIEW_VALIDATION_FAILED", "历史评分状态快照缺少 due_at")
        })?;
        let settings_row = load_review_settings_row(&transaction)?;
        let today = today_review_counts(&transaction, &settings_row, now, timezone)?;
        transaction
            .commit()
            .map_err(|e| db_error("提交复习事务", e))?;
        return Ok(SubmitReviewResult {
            card_id,
            phase: snapshot.phase,
            due_at,
            interval_days: snapshot.interval_days,
            already_applied: true,
            today,
        });
    }

    let card: Option<(String, String, String)> = transaction
        .query_row(
            "SELECT id, note_id, status FROM review_cards WHERE id = ?1",
            params![card_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| db_error("读取复习卡片", e))?;
    let Some((id, note_id, status)) = card else {
        return Err(review_error("REVIEW_CARD_NOT_FOUND", "卡片不存在或已删除"));
    };
    if status != "active" {
        return Err(review_error(
            "REVIEW_CARD_ORPHANED",
            "卡片当前为孤儿态，不能评分",
        ));
    }

    let note_exists: bool = transaction
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM notes n
                WHERE n.id = ?1
                  AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
            )",
            params![note_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("读取笔记", e))?;
    if !note_exists {
        return Err(review_error("REVIEW_CARD_NOT_FOUND", "卡片对应笔记不存在"));
    }

    let state_row = load_state_row(&transaction, &id)?
        .ok_or_else(|| review_error("REVIEW_VALIDATION_FAILED", "卡片缺少复习状态"))?;
    let settings_row = load_review_settings_row(&transaction)?;
    let settings = SchedulerSettings::from(&settings_row);
    let state = ReviewCardState::from_state_row(&state_row).map_err(map_scheduler_error)?;
    let outcome = compute_review_outcome(&state, rating, now, &settings, timezone)
        .map_err(map_scheduler_error)?;
    let engine = FsrsEngine::from_settings(&settings).map_err(map_scheduler_error)?;

    let state_before_json = if state_row.phase == "new" {
        None
    } else {
        Some(
            ReviewStateSnapshot::from_state_row(&state_row)
                .to_json()
                .map_err(|e| review_error("REVIEW_VALIDATION_FAILED", e))?,
        )
    };

    let new_state_row = outcome.new_state.to_state_row(&id, now);
    let state_after_json = ReviewStateSnapshot::from_state_row(&new_state_row)
        .to_json()
        .map_err(|e| review_error("REVIEW_VALIDATION_FAILED", e))?;
    let due_at = new_state_row.due_at.clone().ok_or_else(|| {
        review_error("REVIEW_VALIDATION_FAILED", "计算得到的新状态缺少 due_at")
    })?;

    let affected = transaction
        .execute(
            "UPDATE review_states
             SET phase = ?1, due_at = ?2, last_reviewed_at = ?3,
                 stability = ?4, stability_fast = ?5, difficulty = ?6,
                 interval_days = ?7, reps = ?8, lapses = ?9,
                 model_version = ?10, updated_at = ?11
             WHERE card_id = ?12",
            params![
                new_state_row.phase,
                new_state_row.due_at,
                new_state_row.last_reviewed_at,
                new_state_row.stability,
                new_state_row.stability_fast,
                new_state_row.difficulty,
                new_state_row.interval_days,
                new_state_row.reps,
                new_state_row.lapses,
                new_state_row.model_version,
                new_state_row.updated_at,
                id,
            ],
        )
        .map_err(|e| db_error("更新复习状态", e))?;
    if affected != 1 {
        return Err(review_error(
            "REVIEW_VALIDATION_FAILED",
            "复习状态未找到或已被删除",
        ));
    }

    transaction
        .execute(
            "INSERT INTO review_logs
                (id, card_id, request_id, session_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                 state_before, state_after, model_version, parameters_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                Uuid::new_v4().to_string(),
                id,
                request_id,
                input.session_id,
                rating.value(),
                state_row.phase,
                outcome.new_state.phase.as_str(),
                now.to_rfc3339(),
                outcome.day_key,
                outcome.elapsed_days as f64,
                outcome.scheduled_days,
                duration_ms,
                state_before_json,
                state_after_json,
                outcome.new_state.model_version,
                engine.parameters_hash(),
            ],
        )
        .map_err(|e| db_error("写入复习日志", e))?;

    let today = today_review_counts(&transaction, &settings_row, now, timezone)?;
    transaction
        .commit()
        .map_err(|e| db_error("提交复习事务", e))?;

    Ok(SubmitReviewResult {
        card_id: id,
        phase: outcome.new_state.phase.as_str().to_string(),
        due_at,
        interval_days: outcome.scheduled_days,
        already_applied: false,
        today,
    })
}

/// 设置视图构造（校验自定义参数并计算参数指纹）
fn build_settings_view(row: &ReviewSettingsRow, engine: &FsrsEngine) -> ReviewSettingsView {
    ReviewSettingsView {
        desired_retention: row.desired_retention,
        daily_new_limit: row.daily_new_limit,
        daily_review_limit: row.daily_review_limit,
        day_cutoff_hour: row.day_cutoff_hour,
        again_delay_minutes: row.again_delay_minutes,
        max_interval_days: row.max_interval_days,
        model_version: row.model_version.clone(),
        uses_default_parameters: row.fsrs_parameters.is_none(),
        parameters_hash: engine.parameters_hash().to_string(),
        updated_at: row.updated_at.clone(),
    }
}

/// `get_review_settings` 核心查询
pub fn get_review_settings_view(conn: &Connection) -> Result<ReviewSettingsView, String> {
    let row = load_review_settings_row(conn)?;
    let settings = SchedulerSettings::from(&row);
    let engine = FsrsEngine::from_settings(&settings).map_err(map_scheduler_error)?;
    Ok(build_settings_view(&row, &engine))
}

const UNDO_WINDOW_MS: i64 = 300_000;

fn validate_restored_snapshot(snapshot: &ReviewStateSnapshot) -> Result<(), String> {
    let invalid = |reason: &str| {
        review_error(
            "REVIEW_UNDO_NOT_ALLOWED",
            format!("撤销失败：历史状态快照损坏（{reason}）"),
        )
    };
    if !matches!(snapshot.phase.as_str(), "new" | "learning" | "relearning" | "review") {
        return Err(invalid("phase 非法"));
    }
    if !matches!(snapshot.model_version.as_str(), "fsrs-7" | "fsrs-6") {
        return Err(invalid("model_version 非法"));
    }
    if snapshot.reps < 0
        || snapshot.lapses < 0
        || !snapshot.interval_days.is_finite()
        || snapshot.interval_days < 0.0
    {
        return Err(invalid("间隔或次数非法"));
    }
    if snapshot.phase == "new" {
        if snapshot.due_at.is_some()
            || snapshot.last_reviewed_at.is_some()
            || snapshot.stability.is_some()
            || snapshot.stability_fast.is_some()
            || snapshot.difficulty.is_some()
            || snapshot.reps != 0
            || snapshot.lapses != 0
        {
            return Err(invalid("new 状态字段非空"));
        }
        return Ok(());
    }
    let due_at = snapshot
        .due_at
        .as_deref()
        .ok_or_else(|| invalid("缺少 due_at"))?;
    let last_reviewed_at = snapshot
        .last_reviewed_at
        .as_deref()
        .ok_or_else(|| invalid("缺少 last_reviewed_at"))?;
    DateTime::parse_from_rfc3339(due_at).map_err(|_| invalid("due_at 非法"))?;
    DateTime::parse_from_rfc3339(last_reviewed_at)
        .map_err(|_| invalid("last_reviewed_at 非法"))?;
    let stability = snapshot
        .stability
        .ok_or_else(|| invalid("缺少 stability"))?;
    let stability_fast = snapshot
        .stability_fast
        .ok_or_else(|| invalid("缺少 stability_fast"))?;
    let difficulty = snapshot
        .difficulty
        .ok_or_else(|| invalid("缺少 difficulty"))?;
    if !stability.is_finite() || stability <= 0.0 {
        return Err(invalid("stability 非法"));
    }
    if !stability_fast.is_finite() || stability_fast <= 0.0 {
        return Err(invalid("stability_fast 非法"));
    }
    if !difficulty.is_finite() || !(1.0..=10.0).contains(&difficulty) {
        return Err(invalid("difficulty 非法"));
    }
    Ok(())
}

/// `undo_last_review` 核心事务：只允许撤销该卡最近一条日志，300 秒内有效。
pub fn undo_last_review_at(
    conn: &Connection,
    card_id: &str,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<UndoLastReviewResult, String> {
    let card_id = card_id.trim();
    if card_id.is_empty() {
        return Err(review_error("REVIEW_REQUEST_INVALID", "卡片 ID 不能为空"));
    }
    let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始撤销复习事务", e))?;

    let card_status: Option<String> = transaction
        .query_row(
            "SELECT rc.status FROM review_cards rc
             WHERE rc.id = ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
            params![card_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| db_error("读取复习卡片", e))?;
    let Some(status) = card_status else {
        return Err(review_error("REVIEW_CARD_NOT_FOUND", "卡片不存在或已删除"));
    };
    if status != "active" {
        return Err(review_error(
            "REVIEW_CARD_ORPHANED",
            "卡片当前为孤儿态，不能撤销",
        ));
    }

    let latest_log: Option<(String, String, Option<String>, String)> = transaction
        .query_row(
            "SELECT id, reviewed_at, state_before, model_version
             FROM review_logs
             WHERE card_id = ?1
             ORDER BY reviewed_at DESC, rowid DESC
             LIMIT 1",
            params![card_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| db_error("读取最近复习日志", e))?;
    let Some((log_id, reviewed_at_raw, state_before, log_model_version)) = latest_log else {
        return Err(review_error(
            "REVIEW_UNDO_NOT_ALLOWED",
            "仅可撤销 5 分钟内最近一次评分",
        ));
    };

    let reviewed_at = DateTime::parse_from_rfc3339(&reviewed_at_raw)
        .map_err(|_| {
            review_error(
                "REVIEW_UNDO_NOT_ALLOWED",
                "仅可撤销 5 分钟内最近一次评分（评分时间记录损坏）",
            )
        })?
        .with_timezone(&Utc);
    let elapsed_ms = now.signed_duration_since(reviewed_at).num_milliseconds();
    if elapsed_ms < 0 || elapsed_ms > UNDO_WINDOW_MS {
        return Err(review_error(
            "REVIEW_UNDO_NOT_ALLOWED",
            "仅可撤销 5 分钟内最近一次评分",
        ));
    }

    let snapshot = match state_before {
        None => ReviewStateSnapshot::new(log_model_version),
        Some(json) => ReviewStateSnapshot::from_json(&json).map_err(|e| {
            review_error(
                "REVIEW_UNDO_NOT_ALLOWED",
                format!("撤销失败：历史状态快照损坏（{e}）"),
            )
        })?,
    };
    validate_restored_snapshot(&snapshot)?;

    let updated_at = now.to_rfc3339();
    let affected = transaction
        .execute(
            "UPDATE review_states
             SET phase = ?1, due_at = ?2, last_reviewed_at = ?3,
                 stability = ?4, stability_fast = ?5, difficulty = ?6,
                 interval_days = ?7, reps = ?8, lapses = ?9,
                 model_version = ?10, updated_at = ?11
             WHERE card_id = ?12",
            params![
                snapshot.phase,
                snapshot.due_at,
                snapshot.last_reviewed_at,
                snapshot.stability,
                snapshot.stability_fast,
                snapshot.difficulty,
                snapshot.interval_days,
                snapshot.reps,
                snapshot.lapses,
                snapshot.model_version,
                updated_at,
                card_id,
            ],
        )
        .map_err(|e| db_error("恢复复习状态", e))?;
    if affected != 1 {
        return Err(review_error(
            "REVIEW_VALIDATION_FAILED",
            "复习状态未找到或已被删除",
        ));
    }

    let deleted = transaction
        .execute("DELETE FROM review_logs WHERE id = ?1", params![log_id])
        .map_err(|e| db_error("删除复习日志", e))?;
    if deleted != 1 {
        return Err(review_error(
            "REVIEW_VALIDATION_FAILED",
            "复习日志未找到或已被删除",
        ));
    }

    let settings_row = load_review_settings_row(&transaction)?;
    let today = today_review_counts(&transaction, &settings_row, now, timezone)?;
    transaction
        .commit()
        .map_err(|e| db_error("撤销复习事务", e))?;

    Ok(UndoLastReviewResult {
        card_id: card_id.to_string(),
        phase: snapshot.phase,
        due_at: snapshot.due_at,
        today,
    })
}

fn validate_update_review_settings_input(input: &UpdateReviewSettingsInput) -> Result<(), String> {
    let invalid = |field: &str, reason: String| {
        review_error(
            "REVIEW_SETTINGS_INVALID",
            format!("复习设置项 {field} 非法：{reason}"),
        )
    };
    if !input.desired_retention.is_finite()
        || !(crate::review::scheduler::MIN_DESIRED_RETENTION
            ..=crate::review::scheduler::MAX_DESIRED_RETENTION)
            .contains(&input.desired_retention)
    {
        return Err(invalid(
            "desired_retention",
            format!(
                "{} 不在 0.70..=0.97 范围内",
                input.desired_retention
            ),
        ));
    }
    if !(0..=100_000).contains(&input.daily_new_limit) {
        return Err(invalid(
            "daily_new_limit",
            format!("{} 不在 0..=100000 范围内", input.daily_new_limit),
        ));
    }
    if !(0..=100_000).contains(&input.daily_review_limit) {
        return Err(invalid(
            "daily_review_limit",
            format!("{} 不在 0..=100000 范围内", input.daily_review_limit),
        ));
    }
    if !(crate::review::scheduler::MIN_DAY_CUTOFF_HOUR
        ..=crate::review::scheduler::MAX_DAY_CUTOFF_HOUR)
        .contains(&input.day_cutoff_hour)
    {
        return Err(invalid(
            "day_cutoff_hour",
            format!("{} 不在 0..=23 范围内", input.day_cutoff_hour),
        ));
    }
    if !(crate::review::scheduler::MIN_AGAIN_DELAY_MINUTES
        ..=crate::review::scheduler::MAX_AGAIN_DELAY_MINUTES)
        .contains(&input.again_delay_minutes)
    {
        return Err(invalid(
            "again_delay_minutes",
            format!("{} 不在 1..=180 范围内", input.again_delay_minutes),
        ));
    }
    if !(crate::review::scheduler::MIN_MAX_INTERVAL_DAYS
        ..=crate::review::scheduler::MAX_MAX_INTERVAL_DAYS)
        .contains(&input.max_interval_days)
    {
        return Err(invalid(
            "max_interval_days",
            format!("{} 不在 1..=36500 范围内", input.max_interval_days),
        ));
    }
    Ok(())
}

/// `update_review_settings` 核心：先全量校验，再一次性更新 6 个可编辑字段。
pub fn update_review_settings_at(
    conn: &Connection,
    input: &UpdateReviewSettingsInput,
    now: DateTime<Utc>,
) -> Result<ReviewSettingsView, String> {
    validate_update_review_settings_input(input)?;
    let current = load_review_settings_row(conn)?;
    let updated_row = ReviewSettingsRow {
        id: current.id,
        desired_retention: input.desired_retention,
        daily_new_limit: input.daily_new_limit,
        daily_review_limit: input.daily_review_limit,
        day_cutoff_hour: input.day_cutoff_hour,
        again_delay_minutes: input.again_delay_minutes,
        max_interval_days: input.max_interval_days,
        model_version: current.model_version.clone(),
        fsrs_parameters: current.fsrs_parameters.clone(),
        updated_at: now.to_rfc3339(),
    };
    let settings = SchedulerSettings::from(&updated_row);
    let engine = FsrsEngine::from_settings(&settings).map_err(map_scheduler_error)?;

    let affected = conn
        .execute(
            "UPDATE review_settings
             SET desired_retention = ?1, daily_new_limit = ?2, daily_review_limit = ?3,
                 day_cutoff_hour = ?4, again_delay_minutes = ?5, max_interval_days = ?6,
                 updated_at = ?7
             WHERE id = 1",
            params![
                updated_row.desired_retention,
                updated_row.daily_new_limit,
                updated_row.daily_review_limit,
                updated_row.day_cutoff_hour,
                updated_row.again_delay_minutes,
                updated_row.max_interval_days,
                updated_row.updated_at,
            ],
        )
        .map_err(|e| db_error("更新复习设置", e))?;
    if affected != 1 {
        return Err(db_error("更新复习设置", "默认设置行不存在"));
    }

    Ok(build_settings_view(&updated_row, &engine))
}

fn normalize_optional_filter(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|trimmed| !trimmed.is_empty())
        .map(str::to_string)
}

fn escape_like_pattern(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn collect_knowledge_point_subtree(
    conn: &Connection,
    root_id: &str,
) -> Result<Vec<String>, String> {
    let mut statement = conn
        .prepare(
            "WITH RECURSIVE subtree(id) AS (
                SELECT id FROM knowledge_points WHERE id = ?1
                UNION ALL
                SELECT child.id
                FROM knowledge_points child
                JOIN subtree parent ON child.parent_id = parent.id
            )
            SELECT id FROM subtree ORDER BY id ASC",
        )
        .map_err(|e| db_error("读取知识点子树", e))?;
    let rows = statement
        .query_map(params![root_id], |row| row.get::<_, String>(0))
        .map_err(|e| db_error("读取知识点子树", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取知识点子树", e))
}

/// `list_review_cards` 核心查询：只读、不写库。
pub fn list_review_cards_at(
    conn: &Connection,
    input: &ListReviewCardsInput,
) -> Result<ListReviewCardsResult, String> {
    let status = normalize_optional_filter(input.status.as_deref());
    if let Some(status) = status.as_deref() {
        if !matches!(status, "active" | "orphaned") {
            return Err(review_error(
                "REVIEW_REQUEST_INVALID",
                "status 必须是 active 或 orphaned",
            ));
        }
    }

    let phase = normalize_optional_filter(input.phase.as_deref());
    if let Some(phase) = phase.as_deref() {
        if !matches!(phase, "new" | "learning" | "relearning" | "review") {
            return Err(review_error(
                "REVIEW_REQUEST_INVALID",
                "phase 必须是 new、learning、relearning 或 review",
            ));
        }
    }

    let course_id = normalize_optional_filter(input.course_id.as_deref());
    let knowledge_point_id = normalize_optional_filter(input.knowledge_point_id.as_deref());
    let note_id = normalize_optional_filter(input.note_id.as_deref());
    let keyword = normalize_optional_filter(input.keyword.as_deref());

    let limit = input
        .limit
        .unwrap_or(DEFAULT_CARD_LIST_LIMIT)
        .clamp(1, MAX_CARD_LIST_LIMIT);
    let offset = input.offset.unwrap_or(0).max(0);

    let mut conditions: Vec<String> = vec![
        "NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)".to_string(),
    ];
    let mut values: Vec<Value> = Vec::new();

    if let Some(status) = status {
        conditions.push("rc.status = ?".to_string());
        values.push(Value::Text(status));
    }
    if let Some(phase) = phase {
        conditions.push("rs.phase = ?".to_string());
        values.push(Value::Text(phase));
    }
    if let Some(course_id) = course_id {
        conditions.push("kp.course_id = ?".to_string());
        values.push(Value::Text(course_id));
    }
    if let Some(knowledge_point_id) = knowledge_point_id {
        let subtree = collect_knowledge_point_subtree(conn, &knowledge_point_id)?;
        if subtree.is_empty() {
            conditions.push("1 = 0".to_string());
        } else {
            let placeholders = vec!["?"; subtree.len()].join(", ");
            conditions.push(format!("n.knowledge_point_id IN ({placeholders})"));
            values.extend(subtree.into_iter().map(Value::Text));
        }
    }
    if let Some(note_id) = note_id {
        conditions.push("rc.note_id = ?".to_string());
        values.push(Value::Text(note_id));
    }
    if let Some(keyword) = keyword {
        let pattern = format!("%{}%", escape_like_pattern(&keyword));
        conditions.push(
            "(LOWER(rc.front_md) LIKE LOWER(?) ESCAPE '\\'
              OR LOWER(rc.back_md) LIKE LOWER(?) ESCAPE '\\'
              OR LOWER(rc.heading_path) LIKE LOWER(?) ESCAPE '\\')"
                .to_string(),
        );
        values.push(Value::Text(pattern.clone()));
        values.push(Value::Text(pattern.clone()));
        values.push(Value::Text(pattern));
    }

    let where_clause = format!(" WHERE {}", conditions.join(" AND "));

    let from_clause = "FROM review_cards rc
        JOIN review_states rs ON rs.card_id = rc.id
        JOIN notes n ON n.id = rc.note_id
        JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
        JOIN courses c ON c.id = kp.course_id";

    let count_sql = format!("SELECT COUNT(*) {from_clause}{where_clause}");
    let total: i64 = conn
        .query_row(&count_sql, params_from_iter(values.iter()), |row| row.get(0))
        .map_err(|e| db_error("统计复习卡片", e))?;

    let list_sql = format!(
        "SELECT rc.id, rc.note_id, n.knowledge_point_id, kp.course_id,
                n.title, kp.title, c.name,
                rc.kind, rc.cloze_index, rc.front_md, rc.back_md, rc.heading_path,
                rc.block_index, rc.status, rc.orphaned_at,
                rs.phase, rs.due_at, rs.interval_days, rs.reps, rs.lapses, rs.last_reviewed_at
         {from_clause}{where_clause}
         ORDER BY CASE rc.status WHEN 'active' THEN 0 ELSE 1 END ASC,
                  COALESCE(rc.orphaned_at, rc.updated_at) DESC,
                  rc.note_id ASC,
                  rc.block_index ASC,
                  rc.cloze_index ASC,
                  rc.kind ASC,
                  rc.id ASC
         LIMIT ? OFFSET ?"
    );

    let mut list_values = values;
    list_values.push(Value::Integer(limit));
    list_values.push(Value::Integer(offset));

    let mut statement = conn
        .prepare(&list_sql)
        .map_err(|e| db_error("查询复习卡片列表", e))?;
    let rows = statement
        .query_map(params_from_iter(list_values.iter()), |row| {
            Ok(ReviewCardListItem {
                card_id: row.get(0)?,
                note_id: row.get(1)?,
                knowledge_point_id: row.get(2)?,
                course_id: row.get(3)?,
                note_title: row.get(4)?,
                knowledge_point_title: row.get(5)?,
                course_name: row.get(6)?,
                kind: row.get(7)?,
                cloze_index: row.get(8)?,
                front_md: row.get(9)?,
                back_md: row.get(10)?,
                heading_path: row.get(11)?,
                block_index: row.get(12)?,
                status: row.get(13)?,
                orphaned_at: row.get(14)?,
                phase: row.get(15)?,
                due_at: row.get(16)?,
                interval_days: row.get(17)?,
                reps: row.get(18)?,
                lapses: row.get(19)?,
                last_reviewed_at: row.get(20)?,
            })
        })
        .map_err(|e| db_error("查询复习卡片列表", e))?;
    let items = rows
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("查询复习卡片列表", e))?;

    Ok(ListReviewCardsResult { total, items })
}

/// `resync_review_cards` 核心：复用全量/单笔记同步，不重置调度状态。
pub fn resync_review_cards_at(
    conn: &Connection,
    input: &ResyncReviewCardsInput,
    now: DateTime<Utc>,
) -> Result<ResyncReviewCardsResult, String> {
    let note_id = normalize_optional_filter(input.note_id.as_deref());
    let note_ids = note_id.as_ref().map(|id| vec![id.clone()]);
    let summary = resync_all(conn, note_ids.as_deref(), now)?;
    Ok(ResyncReviewCardsResult::from_summary(note_id, summary))
}

/// 未指定天数时使用保存的期限，显式传入 0 时清理全部孤儿卡片。
pub fn purge_orphaned_review_cards_at(
    conn: &Connection,
    input: &PurgeOrphanedReviewCardsInput,
    now: DateTime<Utc>,
) -> Result<PurgeOrphanedReviewCardsResult, String> {
    let older_than_days = match input.older_than_days {
        Some(days) => days,
        None => ORPHAN_CARDS.read(conn)?,
    };
    if older_than_days < 0 {
        return Err(review_error(
            "REVIEW_REQUEST_INVALID",
            "olderThanDays 不能为负数",
        ));
    }
    let purged_cards = purge_orphaned_cards(conn, older_than_days, now)?;
    Ok(PurgeOrphanedReviewCardsResult { purged_cards })
}

#[tauri::command]
pub fn preview_note_cards(
    content: String,
    note_id: Option<String>,
) -> Result<PreviewNoteCardsResult, String> {
    Ok(preview_note_cards_service(&content, note_id.as_deref()))
}

#[tauri::command]
pub fn get_note_review_summary(
    app: AppHandle,
    note_id: String,
) -> Result<NoteReviewSummary, String> {
    let conn = get_connection(&app)?;
    get_note_review_summary_at(&conn, &note_id, Utc::now())
}

#[tauri::command]
pub fn get_review_overview(app: AppHandle) -> Result<ReviewOverview, String> {
    let conn = get_connection(&app)?;
    get_review_overview_at(&conn, Utc::now(), TimeZoneSpec::System)
}

#[tauri::command]
pub fn get_review_queue(
    app: AppHandle,
    limit: Option<i64>,
    knowledge_point_id: Option<String>,
    include_descendants: Option<bool>,
) -> Result<ReviewQueueResult, String> {
    let conn = get_connection(&app)?;
    get_review_queue_scoped_at(
        &conn,
        limit,
        knowledge_point_id.as_deref(),
        include_descendants.unwrap_or(false),
        Utc::now(),
        TimeZoneSpec::System,
    )
}

#[tauri::command]
pub fn get_course_mastery(
    app: AppHandle,
    course_id: String,
    include_descendants: Option<bool>,
    now: Option<String>,
) -> Result<CourseMasteryView, String> {
    let conn = get_connection(&app)?;
    let now = parse_optional_now(now)?;
    get_course_mastery_at(
        &conn,
        &course_id,
        include_descendants.unwrap_or(false),
        now,
        TimeZoneSpec::System,
    )
}

#[tauri::command]
pub fn get_point_mastery_detail(
    app: AppHandle,
    point_id: String,
    include_descendants: Option<bool>,
    now: Option<String>,
) -> Result<PointMasteryDetailView, String> {
    let conn = get_connection(&app)?;
    let now = parse_optional_now(now)?;
    get_point_mastery_detail_at(
        &conn,
        &point_id,
        include_descendants.unwrap_or(false),
        now,
        TimeZoneSpec::System,
    )
}

#[tauri::command]
pub fn preview_review(app: AppHandle, card_id: String) -> Result<PreviewReviewResult, String> {
    let conn = get_connection(&app)?;
    preview_review_at(&conn, &card_id, Utc::now(), TimeZoneSpec::System)
}

#[tauri::command]
pub fn submit_review(
    app: AppHandle,
    card_id: String,
    rating: i64,
    request_id: String,
    session_id: Option<String>,
    duration_ms: Option<i64>,
) -> Result<SubmitReviewResult, String> {
    let conn = get_connection(&app)?;
    let input = SubmitReviewInput {
        card_id,
        rating,
        request_id,
        session_id,
        duration_ms,
    };
    submit_review_at(&conn, &input, Utc::now(), TimeZoneSpec::System)
}

#[tauri::command]
pub fn get_review_settings(app: AppHandle) -> Result<ReviewSettingsView, String> {
    let conn = get_connection(&app)?;
    get_review_settings_view(&conn)
}

#[tauri::command]
pub fn update_review_settings(
    app: AppHandle,
    desired_retention: f64,
    daily_new_limit: i64,
    daily_review_limit: i64,
    day_cutoff_hour: i64,
    again_delay_minutes: i64,
    max_interval_days: i64,
) -> Result<ReviewSettingsView, String> {
    let conn = get_connection(&app)?;
    let input = UpdateReviewSettingsInput {
        desired_retention,
        daily_new_limit,
        daily_review_limit,
        day_cutoff_hour,
        again_delay_minutes,
        max_interval_days,
    };
    update_review_settings_at(&conn, &input, Utc::now())
}

#[tauri::command]
pub fn list_review_cards(
    app: AppHandle,
    status: Option<String>,
    phase: Option<String>,
    course_id: Option<String>,
    knowledge_point_id: Option<String>,
    note_id: Option<String>,
    keyword: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<ListReviewCardsResult, String> {
    let conn = get_connection(&app)?;
    let input = ListReviewCardsInput {
        status,
        phase,
        course_id,
        knowledge_point_id,
        note_id,
        keyword,
        limit,
        offset,
    };
    list_review_cards_at(&conn, &input)
}

#[tauri::command]
pub fn resync_review_cards(
    app: AppHandle,
    note_id: Option<String>,
) -> Result<ResyncReviewCardsResult, String> {
    let conn = get_connection(&app)?;
    let input = ResyncReviewCardsInput { note_id };
    resync_review_cards_at(&conn, &input, Utc::now())
}

#[tauri::command]
pub fn get_orphan_retention_days(app: AppHandle) -> Result<i64, String> {
    ORPHAN_CARDS.read(&get_connection(&app)?)
}

#[tauri::command]
pub fn update_orphan_retention_days(app: AppHandle, retention_days: i64) -> Result<i64, String> {
    ORPHAN_CARDS.save(&get_connection(&app)?, retention_days, Utc::now())
}

#[tauri::command]
pub fn purge_orphaned_review_cards(
    app: AppHandle,
    older_than_days: Option<i64>,
) -> Result<PurgeOrphanedReviewCardsResult, String> {
    let conn = get_connection(&app)?;
    let input = PurgeOrphanedReviewCardsInput { older_than_days };
    purge_orphaned_review_cards_at(&conn, &input, Utc::now())
}

#[tauri::command]
pub fn get_review_stats(
    app: AppHandle,
    days: Option<i64>,
) -> Result<ReviewStatsResult, String> {
    let conn = get_connection(&app)?;
    get_review_stats_at(&conn, days, Utc::now(), TimeZoneSpec::System)
}

#[tauri::command]
pub fn undo_last_review(
    app: AppHandle,
    card_id: String,
) -> Result<UndoLastReviewResult, String> {
    let conn = get_connection(&app)?;
    undo_last_review_at(&conn, &card_id, Utc::now(), TimeZoneSpec::System)
}
