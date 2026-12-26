//! 复习队列、每日限额与今日计数查询。
//!
//! 所有函数均为只读聚合查询，显式接收设置、当前时刻与时区，不读取系统时钟。

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::db_error;
use crate::models::review::{
    ReviewQueueCounts, ReviewQueueItem, ReviewQueueResult, ReviewQueueScope, ReviewSettingsRow,
    TodayReviewCounts,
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

/// 校验并归一化队列知识点作用域。
///
/// 未提供知识点时保持全局行为；`includeDescendants = true` 但未指定知识点、
/// 或知识点 ID 为空视为非法组合（`REVIEW_SCOPE_INVALID`）。
pub fn resolve_queue_scope(
    conn: &Connection,
    knowledge_point_id: Option<&str>,
    include_descendants: bool,
) -> Result<Option<ReviewQueueScope>, String> {
    let Some(raw_id) = knowledge_point_id else {
        if include_descendants {
            return Err(
                "REVIEW_SCOPE_INVALID: 未指定知识点时不能包含子知识点".to_string(),
            );
        }
        return Ok(None);
    };
    let point_id = raw_id.trim();
    if point_id.is_empty() {
        return Err("REVIEW_SCOPE_INVALID: 知识点作用域参数无效".to_string());
    }
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM knowledge_points WHERE id = ?1",
            params![point_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("校验知识点作用域", e))?;
    if exists == 0 {
        return Err("MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除".to_string());
    }
    Ok(Some(ReviewQueueScope {
        knowledge_point_id: point_id.to_string(),
        include_descendants,
    }))
}

fn scope_predicate(scope: &Option<ReviewQueueScope>, param_index: usize) -> String {
    match scope {
        None => String::new(),
        Some(scope) if scope.include_descendants => format!(
            " AND n.knowledge_point_id IN (
                WITH RECURSIVE subtree(id) AS (
                    SELECT id FROM knowledge_points WHERE id = ?{param_index}
                    UNION ALL
                    SELECT child.id FROM knowledge_points child
                    JOIN subtree parent ON child.parent_id = parent.id
                )
                SELECT id FROM subtree
            )"
        ),
        Some(_) => format!(" AND n.knowledge_point_id = ?{param_index}"),
    }
}

/// 作用域内候选池计数：(active_new, due_learning, due_review)，不做每日额度截断。
fn scoped_pool_counts(
    conn: &Connection,
    now_text: &str,
    scope: &ReviewQueueScope,
) -> Result<(i64, i64, i64), String> {
    let predicate = scope_predicate(&Some(scope.clone()), 2);
    let sql = format!(
        "SELECT COALESCE(SUM(CASE WHEN rs.phase = 'new' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN rs.phase IN ('learning', 'relearning')
                                       AND rs.due_at IS NOT NULL AND rs.due_at <= ?1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN rs.phase = 'review'
                                       AND rs.due_at IS NOT NULL AND rs.due_at <= ?1 THEN 1 ELSE 0 END), 0)
         FROM review_cards rc
         JOIN review_states rs ON rs.card_id = rc.id
         JOIN notes n ON n.id = rc.note_id
         WHERE rc.status = 'active'
           AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
           {predicate}"
    );
    conn.query_row(
        &sql,
        params![now_text, scope.knowledge_point_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .map_err(|e| db_error("统计作用域候选卡片", e))
}

/// 当前时刻之后最早到期的非新卡（active 且 phase != new 且 due_at > now）。
/// 无作用域时与既有全局行为一致。
fn next_due_at_scoped(
    conn: &Connection,
    now: DateTime<Utc>,
    scope: &Option<ReviewQueueScope>,
) -> Result<Option<String>, String> {
    let now_text = now.to_rfc3339();
    let predicate = scope_predicate(scope, 2);
    let sql = format!(
        "SELECT rs.due_at
         FROM review_cards rc
         JOIN review_states rs ON rs.card_id = rc.id
         JOIN notes n ON n.id = rc.note_id
         WHERE rc.status = 'active'
           AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
           AND rs.phase != 'new'
           AND rs.due_at IS NOT NULL
           AND rs.due_at > ?1
           {predicate}
         ORDER BY rs.due_at ASC, rc.id ASC
         LIMIT 1"
    );
    let scope_id = scope
        .as_ref()
        .map(|scope| scope.knowledge_point_id.clone());
    let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&now_text];
    if let Some(id) = &scope_id {
        bound.push(id);
    }
    conn.query_row(&sql, bound.as_slice(), |row| row.get::<_, String>(0))
        .optional()
        .map_err(|e| db_error("读取下次到期时间", e))
}

/// 当前时刻之后最早到期的非新卡（全局）
pub fn next_due_at(conn: &Connection, now: DateTime<Utc>) -> Result<Option<String>, String> {
    next_due_at_scoped(conn, now, &None)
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
            "SELECT COALESCE(SUM(CASE WHEN l.phase_before = 'new' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN l.phase_before = 'review' THEN 1 ELSE 0 END), 0)
             FROM review_logs l
             JOIN review_cards rc ON rc.id = l.card_id
             WHERE l.day_key = ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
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
             WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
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

/// 按 4.4 口径组装全局复习队列（保持既有签名与行为）。
///
/// `items` 受 `limit` 截断；`counts` 为每日限额截断后的可入队数量（不受单批 `limit` 影响）。
pub fn get_review_queue(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    limit: Option<i64>,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewQueueResult, String> {
    get_review_queue_scoped(conn, settings, limit, None, false, now, timezone)
}

/// 带可选知识点作用域的队列查询。
///
/// 有作用域时只缩小候选池、返回计数与 `next_due_at`；每日额度及今日已完成计数
/// 仍取自全局 `today_review_counts`。
pub fn get_review_queue_scoped(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    limit: Option<i64>,
    knowledge_point_id: Option<&str>,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewQueueResult, String> {
    let scope = resolve_queue_scope(conn, knowledge_point_id, include_descendants)?;
    let batch_limit = clamp_queue_limit(limit);
    let today = today_review_counts(conn, settings, now, timezone)?;
    let now_text = now.to_rfc3339();

    let (due_learning_eligible, due_review_eligible, new_eligible) = match &scope {
        Some(scoped) => {
            let (scoped_new, scoped_due_learning, scoped_due_review) =
                scoped_pool_counts(conn, &now_text, scoped)?;
            (
                scoped_due_learning,
                scoped_due_review.min(today.review_remaining),
                today.new_remaining.min(scoped_new),
            )
        }
        None => (
            today.due_learning,
            today.due_review.min(today.review_remaining),
            today.new_available,
        ),
    };

    let due_scope = scope_predicate(&scope, 3);
    let new_scope = scope_predicate(&scope, 2);
    let scope_id = scope
        .as_ref()
        .map(|scoped| scoped.knowledge_point_id.clone());

    let mut items = Vec::new();
    if due_learning_eligible > 0 {
        let fetch_limit = batch_limit;
        let sql = format!(
            "WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
               AND rs.phase IN ('learning', 'relearning')
               AND rs.due_at IS NOT NULL
               AND rs.due_at <= ?1
               {due_scope}
             ORDER BY rs.due_at ASC, rc.id ASC
             LIMIT ?2"
        );
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&now_text, &fetch_limit];
        if let Some(id) = &scope_id {
            bound.push(id);
        }
        let due_learning = query_queue_items(conn, &sql, bound.as_slice())?;
        items.extend(due_learning);
    }

    if due_review_eligible > 0 && items.len() < batch_limit as usize {
        let fetch_limit = due_review_eligible.min(batch_limit);
        let sql = format!(
            "WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
               AND rs.phase = 'review'
               AND rs.due_at IS NOT NULL
               AND rs.due_at <= ?1
               {due_scope}
             ORDER BY rs.due_at ASC, rc.id ASC
             LIMIT ?2"
        );
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&now_text, &fetch_limit];
        if let Some(id) = &scope_id {
            bound.push(id);
        }
        let due_review = query_queue_items(conn, &sql, bound.as_slice())?;
        items.extend(due_review);
    }

    if new_eligible > 0 && items.len() < batch_limit as usize {
        let fetch_limit = new_eligible.min(batch_limit);
        let sql = format!(
            "WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
               AND rs.phase = 'new'
               {new_scope}
             ORDER BY rc.created_at ASC, rc.note_id ASC, rc.block_index ASC,
                      rc.cloze_index ASC, rc.id ASC
             LIMIT ?1"
        );
        let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&fetch_limit];
        if let Some(id) = &scope_id {
            bound.push(id);
        }
        let new_cards = query_queue_items(conn, &sql, bound.as_slice())?;
        items.extend(new_cards);
    }

    items.truncate(batch_limit as usize);

    let counts = ReviewQueueCounts {
        due_learning: due_learning_eligible,
        due_review: due_review_eligible,
        new_available: new_eligible,
    };

    Ok(ReviewQueueResult {
        items,
        counts,
        next_due_at: next_due_at_scoped(conn, now, &scope)?,
        scope,
    })
}
