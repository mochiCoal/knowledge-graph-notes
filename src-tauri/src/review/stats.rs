//! 复习概览、连续天数与统计聚合。
//!
//! 所有函数只读；查询显式接收设置、当前时刻与时区。

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDate, Utc};
use rusqlite::{Connection, params};

use crate::db::db_error;
use crate::models::review::{
    ReviewDailyStat, ReviewForecastDay, ReviewOverview, ReviewPhaseCounts, ReviewSettingsRow,
    ReviewStatsResult, ReviewTotals,
};
use crate::review::queue::{next_due_at, today_review_counts};
use crate::review::scheduler::{SchedulerSettings, TimeZoneSpec, review_day_key};

pub const DEFAULT_STATS_DAYS: i64 = 30;
pub const MIN_STATS_DAYS: i64 = 7;
pub const MAX_STATS_DAYS: i64 = 365;
pub const FORECAST_DAYS: i64 = 7;

fn validation_error(message: impl std::fmt::Display) -> String {
    format!("REVIEW_VALIDATION_FAILED: {message}")
}

fn parse_day_key(day_key: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(day_key, "%Y-%m-%d")
        .map_err(|e| validation_error(format!("复习日 key「{day_key}」非法：{e}")))
}

fn add_days(date: NaiveDate, days: i64) -> Result<NaiveDate, String> {
    let days = u64::try_from(days)
        .map_err(|_| validation_error("日期偏移不能为负数"))?;
    date.checked_add_days(Days::new(days))
        .ok_or_else(|| validation_error("复习日期溢出"))
}

fn load_totals(conn: &Connection) -> Result<ReviewTotals, String> {
    let (active_cards, new_cards, orphaned_cards): (i64, i64, i64) = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM review_cards rc WHERE rc.status = 'active' AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)),
                (SELECT COUNT(*)
                 FROM review_cards rc
                 JOIN review_states rs ON rs.card_id = rc.id
                 WHERE rc.status = 'active' AND rs.phase = 'new' AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)),
                (SELECT COUNT(*) FROM review_cards rc WHERE rc.status = 'orphaned' AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id))",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|e| db_error("统计复习卡片总数", e))?;

    Ok(ReviewTotals {
        active_cards,
        new_cards,
        orphaned_cards,
    })
}

/// 连续复习天数：今日有日志从今日向前数；否则若昨日有日志从昨日向前数；否则 0。
pub fn compute_streak_days(conn: &Connection, today_key: &str) -> Result<i64, String> {
    let today = parse_day_key(today_key)?;
    let mut statement = conn
        .prepare(
            "SELECT DISTINCT l.day_key
             FROM review_logs l
             JOIN review_cards rc ON rc.id = l.card_id
             WHERE l.day_key <= ?1
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
        )
        .map_err(|e| db_error("统计连续复习天数", e))?;
    let rows = statement
        .query_map(params![today_key], |row| row.get::<_, String>(0))
        .map_err(|e| db_error("统计连续复习天数", e))?;

    let mut days = HashSet::new();
    for row in rows {
        let raw = row.map_err(|e| db_error("统计连续复习天数", e))?;
        if let Ok(date) = NaiveDate::parse_from_str(&raw, "%Y-%m-%d") {
            days.insert(date);
        }
    }

    let start = if days.contains(&today) {
        today
    } else {
        let yesterday = today
            .checked_sub_days(Days::new(1))
            .ok_or_else(|| validation_error("复习日期溢出"))?;
        if days.contains(&yesterday) {
            yesterday
        } else {
            return Ok(0);
        }
    };

    let mut count = 0_i64;
    let mut cursor = start;
    while days.contains(&cursor) {
        count += 1;
        match cursor.checked_sub_days(Days::new(1)) {
            Some(previous) => cursor = previous,
            None => break,
        }
    }
    Ok(count)
}

/// `get_review_overview` 核心查询：今日计数 + 卡片总数 + 下次到期 + 连续天数。
pub fn get_review_overview(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewOverview, String> {
    let today = today_review_counts(conn, settings, now, timezone)?;
    let totals = load_totals(conn)?;
    let streak_days = compute_streak_days(conn, &today.day_key)?;
    Ok(ReviewOverview {
        today,
        totals,
        next_due_at: next_due_at(conn, now)?,
        streak_days,
    })
}

/// 校验并返回统计区间天数（缺省 30，允许 7..=365）
pub fn resolve_stats_days(days: Option<i64>) -> Result<i64, String> {
    let value = days.unwrap_or(DEFAULT_STATS_DAYS);
    if !(MIN_STATS_DAYS..=MAX_STATS_DAYS).contains(&value) {
        return Err(validation_error(format!(
            "统计区间 days 必须在 {MIN_STATS_DAYS}..={MAX_STATS_DAYS} 范围内"
        )));
    }
    Ok(value)
}

fn load_daily(
    conn: &Connection,
    start_date: NaiveDate,
    today: NaiveDate,
    days: i64,
) -> Result<Vec<ReviewDailyStat>, String> {
    let start_key = start_date.format("%Y-%m-%d").to_string();
    let today_key = today.format("%Y-%m-%d").to_string();
    let mut statement = conn
        .prepare(
            "SELECT l.day_key,
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN l.phase_before = 'new' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN l.phase_before = 'review' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN l.phase_before IN ('learning', 'relearning') THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN l.rating = 1 THEN 1 ELSE 0 END), 0)
             FROM review_logs l
             JOIN review_cards rc ON rc.id = l.card_id
             WHERE l.day_key >= ?1 AND l.day_key <= ?2
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
             GROUP BY l.day_key",
        )
        .map_err(|e| db_error("统计每日复习数据", e))?;
    let rows = statement
        .query_map(params![start_key, today_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .map_err(|e| db_error("统计每日复习数据", e))?;

    let mut aggregated = HashMap::new();
    for row in rows {
        let (day_key, total, new_learned, review_done, learning_reviews, again_count) =
            row.map_err(|e| db_error("统计每日复习数据", e))?;
        aggregated.insert(
            day_key,
            (total, new_learned, review_done, learning_reviews, again_count),
        );
    }

    let mut daily = Vec::with_capacity(days as usize);
    for offset in 0..days {
        let date = add_days(start_date, offset)?;
        let key = date.format("%Y-%m-%d").to_string();
        let (reviewed_total, new_learned, review_done, learning_reviews, again_count) =
            aggregated.get(&key).copied().unwrap_or((0, 0, 0, 0, 0));
        let again_rate = if reviewed_total > 0 {
            Some(again_count as f64 / reviewed_total as f64)
        } else {
            None
        };
        daily.push(ReviewDailyStat {
            day_key: key,
            reviewed_total,
            new_learned,
            review_done,
            learning_reviews,
            again_count,
            again_rate,
        });
    }
    Ok(daily)
}

fn load_forecast(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    today: NaiveDate,
    timezone: TimeZoneSpec,
) -> Result<Vec<ReviewForecastDay>, String> {
    let mut buckets: Vec<(NaiveDate, String, i64)> = Vec::with_capacity(FORECAST_DAYS as usize);
    for offset in 0..FORECAST_DAYS {
        let date = add_days(today, offset)?;
        buckets.push((date, date.format("%Y-%m-%d").to_string(), 0));
    }

    let mut statement = conn
        .prepare(
            "SELECT rs.due_at
             FROM review_cards rc
             JOIN review_states rs ON rs.card_id = rc.id
             WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
               AND rs.phase IN ('learning', 'relearning', 'review')
               AND rs.due_at IS NOT NULL",
        )
        .map_err(|e| db_error("统计到期预测", e))?;
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| db_error("统计到期预测", e))?;

    for row in rows {
        let due_text = row.map_err(|e| db_error("统计到期预测", e))?;
        let due_at = DateTime::parse_from_rfc3339(&due_text)
            .map(|value| value.with_timezone(&Utc))
            .map_err(|e| validation_error(format!("卡片到期时间「{due_text}」非法：{e}")))?;
        let due_key = review_day_key(due_at, settings.day_cutoff_hour, timezone)
            .map_err(|e| e.to_prefixed_message())?;
        let due_date = parse_day_key(&due_key)?;
        let bucket_index = if due_date <= today {
            Some(0_usize)
        } else {
            let diff = (due_date - today).num_days();
            (1..FORECAST_DAYS).contains(&diff).then_some(diff as usize)
        };
        if let Some(index) = bucket_index {
            buckets[index].2 += 1;
        }
    }

    Ok(buckets
        .into_iter()
        .map(|(_, day_key, due_count)| ReviewForecastDay { day_key, due_count })
        .collect())
}

fn load_phase_counts(conn: &Connection) -> Result<ReviewPhaseCounts, String> {
    let mut counts = ReviewPhaseCounts::default();
    let mut statement = conn
        .prepare(
            "SELECT rs.phase, COUNT(*)
             FROM review_cards rc
             JOIN review_states rs ON rs.card_id = rc.id
             WHERE rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
             GROUP BY rs.phase",
        )
        .map_err(|e| db_error("统计卡片阶段分布", e))?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        .map_err(|e| db_error("统计卡片阶段分布", e))?;

    for row in rows {
        let (phase, count) = row.map_err(|e| db_error("统计卡片阶段分布", e))?;
        match phase.as_str() {
            "new" => counts.new = count,
            "learning" => counts.learning = count,
            "relearning" => counts.relearning = count,
            "review" => counts.review = count,
            _ => {}
        }
    }

    counts.orphaned = conn
        .query_row(
            "SELECT COUNT(*) FROM review_cards rc WHERE rc.status = 'orphaned' AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)",
            [],
            |row| row.get(0),
        )
        .map_err(|e| db_error("统计孤儿卡片数量", e))?;
    Ok(counts)
}

/// `get_review_stats` 核心查询：每日聚合（补齐区间）、未来 7 天预测与阶段分布。
pub fn get_review_stats(
    conn: &Connection,
    settings: &ReviewSettingsRow,
    days: Option<i64>,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<ReviewStatsResult, String> {
    let days = resolve_stats_days(days)?;
    let scheduler_settings = SchedulerSettings::from(settings);
    scheduler_settings
        .validate()
        .map_err(|e| e.to_prefixed_message())?;
    let today_key = review_day_key(now, settings.day_cutoff_hour, timezone)
        .map_err(|e| e.to_prefixed_message())?;
    let today = parse_day_key(&today_key)?;
    let start_date = today
        .checked_sub_days(Days::new((days - 1) as u64))
        .ok_or_else(|| validation_error("统计区间起点溢出"))?;

    let daily = load_daily(conn, start_date, today, days)?;
    let forecast = load_forecast(conn, settings, today, timezone)?;
    let phase_counts = load_phase_counts(conn)?;

    Ok(ReviewStatsResult {
        days,
        daily,
        forecast,
        phase_counts,
    })
}
