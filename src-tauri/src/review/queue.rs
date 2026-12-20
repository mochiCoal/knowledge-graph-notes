//! 复习队列、每日限额与今日计数查询。
//!
//! 所有函数均为只读聚合查询，显式接收设置、当前时刻与时区，不读取系统时钟。

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::db_error;
use crate::models::review::{
    ReviewQueueCounts, ReviewQueueItem, ReviewQueueResult, ReviewSettingsRow, TodayReviewCounts,
};
use crate::review::scheduler::{
    SchedulerError, SchedulerSettings, TimeZoneSpec, next_reset_at, review_day_key,
};

pub const DEFAULT_QUEUE_LIMIT: i64 = 50;
pub const MIN_QUEUE_LIMIT: i64 = 1;
pub const MAX_QUEUE_LIMIT: i64 = 200;

const QUEUE_SELECT: &str = "
SELECT rc.id, rc.note_id, n.knowledge_point_id, kp.course_id,
       n.title, kp.title, c.name, rc.kind, rc.cloze_index, rc.front_md,
       rc.heading_path, rs.phase, rs.due_at
FROM review_states rs
JOIN review_cards rc ON rc.id = rs.card_id
JOIN notes n ON n.id = rc.note_id
JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
JOIN courses c ON c.id = kp.course_id
";

fn scheduler_error(error: SchedulerError) -> String {
    error.to_prefixed_message()
}

/// 将 `limit` 缺省值设为 50，并钳制到 1..=200
pub fn clamp_queue_limit(limit: Option<i64>) -> i64 {
    limit
        .unwrap_or(DEFAULT_QUEUE_LIMIT)
        .clamp(MIN_QUEUE_LIMIT, MAX_QUEUE_LIMIT)
}

/// 读取单行 `review_settings`（`id = 1`）
pub fn load_review_settings_row(conn: &Connection) -> Result<ReviewSettingsRow, String> {
    conn.query_row(
        "SELECT id, desired_retention, daily_new_limit, daily_review_limit,
                day_cutoff_hour, again_delay_minutes, max_interval_days,
                model_version, fsrs_parameters, updated_at
         FROM review_settings
         WHERE id = 1",
        [],
        |row| {
            Ok(ReviewSettingsRow {
                id: row.get(0)?,
                desired_retention: row.get(1)?,
                daily_new_limit: row.get(2)?,
                daily_review_limit: row.get(3)?,
                day_cutoff_hour: row.get(4)?,
                again_delay_minutes: row.get(5)?,
                max_interval_days: row.get(6)?,
                model_version: row.get(7)?,
                fsrs_parameters: row.get(8)?,
                updated_at: row.get(9)?,
            })
        },
    )
    .map_err(|e| db_error("读取复习设置", e))
}

/// 当前时刻之后最早到期的非新卡（active 且 phase != new 且 due_at > now）
pub fn next_due_at(conn: &Connection, now: DateTime<Utc>) -> Result<Option<String>, String> {
    let now_text = now.to_rfc3339();
    conn.query_row(
        "SELECT rs.due_at
         FROM review_cards rc
         JOIN review_states rs ON rs.card_id = rc.id
         WHERE rc.status = 'active'
           AND rs.phase != 'new'
           AND rs.due_at IS NOT NULL
           AND rs.due_at > ?1
         ORDER BY rs.due_at ASC, rc.id ASC
         LIMIT 1",
        params![now_text],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|e| db_error("读取下次到期时间", e))
}

/// 计算今日计数（日志聚合 + active 状态计数 + 下次日界重置时刻）
pub fn today_review_counts(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<TodayReviewCounts, String> {
    let scheduler_settings = SchedulerSettings::from(settings);
    scheduler_settings.validate().map_err(scheduler_error)?;
    let day_key =
        review_day_key(now, settings.day_cutoff_hour, timezone).map_err(scheduler_error)?;
    let reset_at =
        next_reset_at(now, settings.day_cutoff_hour, timezone).map_err(scheduler_error)?;
    let now_text = now.to_rfc3339();

    let (new_done, review_done): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN phase_before = 'new' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN phase_before = 'review' THEN 1 ELSE 0 END), 0)
             FROM review_logs
             WHERE day_key = ?1",
            params![day_key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| db_error("统计今日复习日志", e))?;

    let (active_new, due_learning, due_review): (i64, i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN rs.phase = 'new' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rs.phase IN ('learning', 'relearning')
                                       AND rs.due_at IS NOT NULL AND rs.due_at <= ?1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN rs.phase = 'review'
                                       AND rs.due_at IS NOT NULL AND rs.due_at <= ?1 THEN 1 ELSE 0 END), 0)
             FROM review_cards rc
             JOIN review_states rs ON rs.card_id = rc.id
             WHERE rc.status = 'active'",
            params![now_text],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|e| db_error("统计今日到期卡片", e))?;

    let new_remaining = (settings.daily_new_limit - new_done).max(0);
    let review_remaining = (settings.daily_review_limit - review_done).max(0);
    let new_available = new_remaining.min(active_new);

    Ok(TodayReviewCounts {
        day_key,
        new_done,
        new_limit: settings.daily_new_limit,
        new_remaining,
        new_available,
        due_learning,
        due_review,
        review_done,
        review_limit: settings.daily_review_limit,
        review_remaining,
        next_reset_at: reset_at.to_rfc3339(),
    })
}

fn map_queue_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewQueueItem> {
    let phase: String = row.get(11)?;
    Ok(ReviewQueueItem {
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
        heading_path: row.get(10)?,
        is_new: phase == "new",
        phase,
        due_at: row.get(12)?,
    })
}

fn query_queue_items(
    conn: &Connection,
    filter_and_order: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<ReviewQueueItem>, String> {
    let sql = format!("{QUEUE_SELECT} {filter_and_order}");
    let mut statement = conn
        .prepare(&sql)
        .map_err(|e| db_error("准备复习队列查询", e))?;
    let rows = statement
        .query_map(params, map_queue_row)
        .map_err(|e| db_error("查询复习队列", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("查询复习队列", e))
}

/// 按 4.4 口径组装复习队列。
///
/// `items` 受 `limit` 截断；`counts` 为每日限额截断后的可入队数量（不受单批 `limit` 影响）。
pub fn get_review_queue(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    limit: Option<i64>,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewQueueResult, String> {
    let batch_limit = clamp_queue_limit(limit);
    let today = today_review_counts(conn, settings, now, timezone)?;
    let now_text = now.to_rfc3339();

    let due_review_eligible = today.due_review.min(today.review_remaining);
    let new_eligible = today.new_available;

    let mut items = Vec::new();
    if today.due_learning > 0 {
        let fetch_limit = batch_limit;
        let due_learning = query_queue_items(
            conn,
            "WHERE rc.status = 'active'
               AND rs.phase IN ('learning', 'relearning')
               AND rs.due_at IS NOT NULL
               AND rs.due_at <= ?1
             ORDER BY rs.due_at ASC, rc.id ASC
             LIMIT ?2",
            &[&now_text, &fetch_limit],
        )?;
        items.extend(due_learning);
    }

    if due_review_eligible > 0 && items.len() < batch_limit as usize {
        let fetch_limit = due_review_eligible.min(batch_limit);
        let due_review = query_queue_items(
            conn,
            "WHERE rc.status = 'active'
               AND rs.phase = 'review'
               AND rs.due_at IS NOT NULL
               AND rs.due_at <= ?1
             ORDER BY rs.due_at ASC, rc.id ASC
             LIMIT ?2",
            &[&now_text, &fetch_limit],
        )?;
        items.extend(due_review);
    }

    if new_eligible > 0 && items.len() < batch_limit as usize {
        let fetch_limit = new_eligible.min(batch_limit);
        let new_cards = query_queue_items(
            conn,
            "WHERE rc.status = 'active'
               AND rs.phase = 'new'
             ORDER BY rc.created_at ASC, rc.note_id ASC, rc.block_index ASC,
                      rc.cloze_index ASC, rc.id ASC
             LIMIT ?1",
            &[&fetch_limit],
        )?;
        items.extend(new_cards);
    }

    items.truncate(batch_limit as usize);

    let counts = ReviewQueueCounts {
        due_learning: today.due_learning,
        due_review: due_review_eligible,
        new_available: new_eligible,
    };

    Ok(ReviewQueueResult {
        items,
        counts,
        next_due_at: next_due_at(conn, now)?,
    })
}
