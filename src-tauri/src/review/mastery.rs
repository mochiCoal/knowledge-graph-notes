//! 知识掌握度聚合查询（§4.5）。
//!
//! 只读查询，显式接收 `now` 与 `TimeZoneSpec`；所有状态只在后端按固定优先级推导，
//! 返回完整证据与阈值供界面解释。

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::db_error;
use crate::models::mastery::{
    CourseMasteryView, MasteryCardItem, MasteryDailyPoint, MasteryEvidence, MasteryScope,
    MasteryStatus, MasterySummary, MasteryThresholds, PointMasteryDetailView,
};
use crate::review::queue::load_review_settings_row;
use crate::review::scheduler::{TimeZoneSpec, review_day_key};

pub const MASTERY_WINDOW_DAYS: i64 = 7;
pub const MIN_REVIEWS_FOR_STABLE: i64 = 6;
pub const RECENT_AGAIN_MIN: i64 = 2;
pub const RECENT_AGAIN_FORCE: i64 = 3;
pub const RECENT_AGAIN_RATIO: f64 = 0.25;
pub const MASTERY_CARD_LIST_LIMIT: usize = 20;

pub fn mastery_thresholds() -> MasteryThresholds {
    MasteryThresholds {
        min_reviews_for_stable: MIN_REVIEWS_FOR_STABLE,
        recent_again_min: RECENT_AGAIN_MIN,
        recent_again_force: RECENT_AGAIN_FORCE,
        recent_again_ratio: RECENT_AGAIN_RATIO,
        window_days: MASTERY_WINDOW_DAYS,
    }
}

fn mastery_point_not_found() -> String {
    "MASTERY_POINT_NOT_FOUND: 知识点不存在或已删除".to_string()
}

fn course_not_found() -> String {
    "COURSE_NOT_FOUND: 课程不存在或已删除".to_string()
}

fn mastery_query_error(action: &str, error: impl std::fmt::Display) -> String {
    format!("MASTERY_QUERY_FAILED: {action}失败（{error}）")
}

/// 状态优先级与阈值判定（纯函数，便于边界测试）。
pub fn evaluate_mastery_status(
    active_card_count: i64,
    due_card_count: i64,
    total_reviews: i64,
    recent_reviews: i64,
    recent_again_count: i64,
    thresholds: &MasteryThresholds,
) -> MasteryStatus {
    if active_card_count <= 0 {
        return MasteryStatus::NoCards;
    }
    let denominator = recent_reviews.max(1) as f64;
    let recent_again_ratio = recent_again_count as f64 / denominator;
    if recent_again_count >= thresholds.recent_again_min
        && (recent_again_count >= thresholds.recent_again_force
            || recent_again_ratio >= thresholds.recent_again_ratio)
    {
        return MasteryStatus::NeedsConsolidation;
    }
    if due_card_count > 0 {
        return MasteryStatus::Due;
    }
    if total_reviews < thresholds.min_reviews_for_stable {
        return MasteryStatus::Insufficient;
    }
    MasteryStatus::Stable
}

#[derive(Debug, Clone)]
struct CardStat {
    card_id: String,
    note_id: String,
    knowledge_point_id: String,
    knowledge_point_title: String,
    note_title: String,
    front_md: String,
    phase: String,
    due_at: Option<String>,
    total_reviews: i64,
    recent_reviews: i64,
    recent_again_count: i64,
    last_reviewed_at: Option<String>,
}

impl CardStat {
    fn to_item(&self) -> MasteryCardItem {
        MasteryCardItem {
            card_id: self.card_id.clone(),
            note_id: self.note_id.clone(),
            knowledge_point_id: self.knowledge_point_id.clone(),
            knowledge_point_title: self.knowledge_point_title.clone(),
            note_title: self.note_title.clone(),
            front_md: self.front_md.clone(),
            phase: self.phase.clone(),
            due_at: self.due_at.clone(),
            recent_again_count: self.recent_again_count,
            recent_reviews: self.recent_reviews,
            total_reviews: self.total_reviews,
            last_reviewed_at: self.last_reviewed_at.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct WindowInfo {
    start_day: String,
    end_day: String,
}

fn compute_window(
    settings: &crate::models::review::ReviewSettingsRow,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<WindowInfo, String> {
    let end_day = review_day_key(now, settings.day_cutoff_hour, timezone)
        .map_err(|e| e.to_prefixed_message())?;
    let end_date = NaiveDate::parse_from_str(&end_day, "%Y-%m-%d")
        .map_err(|e| mastery_query_error("解析统计窗口", e))?;
    let start_date = end_date
        .checked_sub_days(Days::new((MASTERY_WINDOW_DAYS - 1) as u64))
        .ok_or_else(|| mastery_query_error("计算统计窗口", "日期溢出"))?;
    Ok(WindowInfo {
        start_day: start_date.format("%Y-%m-%d").to_string(),
        end_day,
    })
}

fn parse_utc(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

fn is_card_due(card: &CardStat, now: DateTime<Utc>) -> bool {
    if card.phase == "new" {
        return false;
    }
    card.due_at
        .as_deref()
        .and_then(parse_utc)
        .is_some_and(|due| due <= now)
}

#[derive(Debug, Clone, Default)]
struct Accumulator {
    active_card_count: i64,
    due_card_count: i64,
    new_card_count: i64,
    reviewed_card_count: i64,
    total_reviews: i64,
    recent_reviews: i64,
    recent_again_count: i64,
    last_reviewed_at: Option<(DateTime<Utc>, String)>,
}

impl Accumulator {
    fn add_card(&mut self, card: &CardStat, now: DateTime<Utc>) {
        self.active_card_count += 1;
        if is_card_due(card, now) {
            self.due_card_count += 1;
        }
        if card.phase == "new" {
            self.new_card_count += 1;
        }
        if card.total_reviews > 0 {
            self.reviewed_card_count += 1;
        }
        self.total_reviews += card.total_reviews;
        self.recent_reviews += card.recent_reviews;
        self.recent_again_count += card.recent_again_count;
        if let Some(raw) = card.last_reviewed_at.as_deref() {
            if let Some(parsed) = parse_utc(raw) {
                let replace = self
                    .last_reviewed_at
                    .as_ref()
                    .is_none_or(|(current, _)| parsed > *current);
                if replace {
                    self.last_reviewed_at = Some((parsed, raw.to_string()));
                }
            }
        }
    }

    fn merge(&mut self, other: &Accumulator) {
        self.active_card_count += other.active_card_count;
        self.due_card_count += other.due_card_count;
        self.new_card_count += other.new_card_count;
        self.reviewed_card_count += other.reviewed_card_count;
        self.total_reviews += other.total_reviews;
        self.recent_reviews += other.recent_reviews;
        self.recent_again_count += other.recent_again_count;
        match (&self.last_reviewed_at, &other.last_reviewed_at) {
            (None, Some(candidate)) => self.last_reviewed_at = Some(candidate.clone()),
            (Some(current), Some(candidate)) if candidate.0 > current.0 => {
                self.last_reviewed_at = Some(candidate.clone());
            }
            _ => {}
        }
    }

    fn to_evidence(
        &self,
        window: &WindowInfo,
        thresholds: &MasteryThresholds,
        computed_at: &str,
    ) -> MasteryEvidence {
        let recent_again_rate = if self.recent_reviews <= 0 {
            0.0
        } else {
            self.recent_again_count as f64 / self.recent_reviews as f64
        };
        MasteryEvidence {
            active_card_count: self.active_card_count,
            due_card_count: self.due_card_count,
            new_card_count: self.new_card_count,
            reviewed_card_count: self.reviewed_card_count,
            total_reviews: self.total_reviews,
            recent_reviews: self.recent_reviews,
            recent_again_count: self.recent_again_count,
            recent_again_rate,
            last_reviewed_at: self
                .last_reviewed_at
                .as_ref()
                .map(|(_, raw)| raw.clone()),
            window_days: thresholds.window_days,
            window_start_day: window.start_day.clone(),
            window_end_day: window.end_day.clone(),
            computed_at: computed_at.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
struct PointRow {
    id: String,
    course_id: String,
    parent_id: Option<String>,
    title: String,
    created_at: String,
}

struct CoursePoints {
    points: Vec<PointRow>,
    children: Vec<Vec<usize>>,
    ordered: Vec<(usize, i64)>,
    index_by_id: HashMap<String, usize>,
}

fn load_course_points(conn: &Connection, course_id: &str) -> Result<CoursePoints, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, course_id, parent_id, title, created_at
             FROM knowledge_points
             WHERE course_id = ?1
             ORDER BY created_at ASC, id ASC",
        )
        .map_err(|e| db_error("准备知识点查询", e))?;
    let points = statement
        .query_map(params![course_id], |row| {
            Ok(PointRow {
                id: row.get(0)?,
                course_id: row.get(1)?,
                parent_id: row.get(2)?,
                title: row.get(3)?,
                created_at: row.get(4)?,
            })
        })
        .map_err(|e| db_error("查询知识点", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("查询知识点", e))?;

    let index_by_id: HashMap<String, usize> = points
        .iter()
        .enumerate()
        .map(|(index, point)| (point.id.clone(), index))
        .collect();
    let mut children = vec![Vec::new(); points.len()];
    let mut roots = Vec::new();
    for (index, point) in points.iter().enumerate() {
        match point
            .parent_id
            .as_deref()
            .and_then(|parent| index_by_id.get(parent))
        {
            Some(&parent_index) if parent_index != index => children[parent_index].push(index),
            _ => roots.push(index),
        }
    }

    let mut ordered = Vec::with_capacity(points.len());
    let mut visited = vec![false; points.len()];
    fn walk(
        index: usize,
        depth: i64,
        children: &[Vec<usize>],
        visited: &mut [bool],
        ordered: &mut Vec<(usize, i64)>,
    ) {
        if visited[index] {
            return;
        }
        visited[index] = true;
        ordered.push((index, depth));
        for &child in &children[index] {
            walk(child, depth + 1, children, visited, ordered);
        }
    }
    for root in roots {
        walk(root, 0, &children, &mut visited, &mut ordered);
    }
    for index in 0..points.len() {
        if !visited[index] {
            walk(index, 0, &children, &mut visited, &mut ordered);
        }
    }

    Ok(CoursePoints {
        points,
        children,
        ordered,
        index_by_id,
    })
}

fn load_course_cards(
    conn: &Connection,
    course_id: &str,
    window: &WindowInfo,
) -> Result<Vec<CardStat>, String> {
    let mut statement = conn
        .prepare(
            "SELECT rc.id, rc.note_id, n.knowledge_point_id, kp.title, n.title,
                    rc.front_md, rs.phase, rs.due_at,
                    (SELECT COUNT(*) FROM review_logs l WHERE l.card_id = rc.id),
                    (SELECT COUNT(*) FROM review_logs l
                     WHERE l.card_id = rc.id AND l.day_key >= ?2 AND l.day_key <= ?3),
                    (SELECT COUNT(*) FROM review_logs l
                     WHERE l.card_id = rc.id AND l.day_key >= ?2 AND l.day_key <= ?3
                       AND l.rating = 1),
                    (SELECT MAX(l.reviewed_at) FROM review_logs l WHERE l.card_id = rc.id)
             FROM review_cards rc
             JOIN review_states rs ON rs.card_id = rc.id
             JOIN notes n ON n.id = rc.note_id
             JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
             WHERE kp.course_id = ?1
               AND rc.status = 'active'
               AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
             ORDER BY rc.id ASC",
        )
        .map_err(|e| db_error("准备掌握度卡片查询", e))?;
    let cards = statement
        .query_map(params![course_id, window.start_day, window.end_day], |row| {
            Ok(CardStat {
                card_id: row.get(0)?,
                note_id: row.get(1)?,
                knowledge_point_id: row.get(2)?,
                knowledge_point_title: row.get(3)?,
                note_title: row.get(4)?,
                front_md: row.get(5)?,
                phase: row.get(6)?,
                due_at: row.get(7)?,
                total_reviews: row.get(8)?,
                recent_reviews: row.get(9)?,
                recent_again_count: row.get(10)?,
                last_reviewed_at: row.get(11)?,
            })
        })
        .map_err(|e| db_error("查询掌握度卡片", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("查询掌握度卡片", e))?;
    Ok(cards)
}

fn build_summary(
    point: &PointRow,
    depth: i64,
    accumulator: &Accumulator,
    window: &WindowInfo,
    thresholds: &MasteryThresholds,
    computed_at: &str,
    now: DateTime<Utc>,
) -> MasterySummary {
    let _ = now;
    let evidence = accumulator.to_evidence(window, thresholds, computed_at);
    let status = evaluate_mastery_status(
        accumulator.active_card_count,
        accumulator.due_card_count,
        accumulator.total_reviews,
        accumulator.recent_reviews,
        accumulator.recent_again_count,
        thresholds,
    );
    MasterySummary {
        point_id: point.id.clone(),
        course_id: point.course_id.clone(),
        parent_id: point.parent_id.clone(),
        title: point.title.clone(),
        depth,
        status,
        evidence,
    }
}

fn accumulate_subtree(
    index: usize,
    children: &[Vec<usize>],
    own: &[Accumulator],
    memo: &mut Vec<Option<Accumulator>>,
) -> Accumulator {
    if let Some(cached) = memo[index].as_ref() {
        return cached.clone();
    }
    let mut total = own[index].clone();
    for &child in &children[index] {
        let child_total = accumulate_subtree(child, children, own, memo);
        total.merge(&child_total);
    }
    memo[index] = Some(total.clone());
    total
}

fn course_exists(conn: &Connection, course_id: &str) -> Result<bool, String> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM courses WHERE id = ?1",
            params![course_id],
            |row| row.get(0),
        )
        .map_err(|e| db_error("读取课程", e))?;
    Ok(count > 0)
}

/// `get_course_mastery` 核心查询。
pub fn get_course_mastery(
    conn: &Connection,
    course_id: &str,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<CourseMasteryView, String> {
    if !course_exists(conn, course_id)? {
        return Err(course_not_found());
    }
    let settings = load_review_settings_row(conn)?;
    let window = compute_window(&settings, now, timezone)?;
    let thresholds = mastery_thresholds();
    let computed_at = now.to_rfc3339();
    let course_points = load_course_points(conn, course_id)?;
    let cards = load_course_cards(conn, course_id, &window)?;

    let mut own = vec![Accumulator::default(); course_points.points.len()];
    for card in &cards {
        if let Some(&index) = course_points.index_by_id.get(&card.knowledge_point_id) {
            own[index].add_card(card, now);
        }
    }

    let mut memo: Vec<Option<Accumulator>> = vec![None; course_points.points.len()];
    let mut summaries = Vec::with_capacity(course_points.ordered.len());
    for &(index, depth) in &course_points.ordered {
        let accumulator = if include_descendants {
            accumulate_subtree(index, &course_points.children, &own, &mut memo)
        } else {
            own[index].clone()
        };
        summaries.push(build_summary(
            &course_points.points[index],
            depth,
            &accumulator,
            &window,
            &thresholds,
            &computed_at,
            now,
        ));
    }

    Ok(CourseMasteryView {
        course_id: course_id.to_string(),
        scope: MasteryScope::from_include_descendants(include_descendants),
        window_days: MASTERY_WINDOW_DAYS,
        thresholds,
        computed_at,
        points: summaries,
    })
}

fn load_point(conn: &Connection, point_id: &str) -> Result<Option<PointRow>, String> {
    conn.query_row(
        "SELECT id, course_id, parent_id, title, created_at
         FROM knowledge_points
         WHERE id = ?1",
        params![point_id],
        |row| {
            Ok(PointRow {
                id: row.get(0)?,
                course_id: row.get(1)?,
                parent_id: row.get(2)?,
                title: row.get(3)?,
                created_at: row.get(4)?,
            })
        },
    )
    .optional()
    .map_err(|e| db_error("读取知识点", e))
}

fn collect_subtree_indices(
    root_index: usize,
    children: &[Vec<usize>],
    allowed: &mut HashSet<usize>,
) {
    if !allowed.insert(root_index) {
        return;
    }
    for &child in &children[root_index] {
        collect_subtree_indices(child, children, allowed);
    }
}

fn due_sort_key(card: &CardStat) -> DateTime<Utc> {
    card.due_at
        .as_deref()
        .and_then(parse_utc)
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

fn last_reviewed_sort_key(card: &CardStat) -> Option<DateTime<Utc>> {
    card.last_reviewed_at.as_deref().and_then(parse_utc)
}

fn load_daily_trend(
    conn: &Connection,
    point_id: &str,
    include_descendants: bool,
    window: &WindowInfo,
) -> Result<Vec<MasteryDailyPoint>, String> {
    let scope_clause = if include_descendants {
        "n.knowledge_point_id IN (
            WITH RECURSIVE subtree(id) AS (
                SELECT id FROM knowledge_points WHERE id = ?1
                UNION ALL
                SELECT child.id FROM knowledge_points child
                JOIN subtree parent ON child.parent_id = parent.id
            )
            SELECT id FROM subtree
        )"
    } else {
        "n.knowledge_point_id = ?1"
    };
    let sql = format!(
        "SELECT l.day_key,
                COUNT(*),
                COALESCE(SUM(CASE WHEN l.rating = 1 THEN 1 ELSE 0 END), 0)
         FROM review_logs l
         JOIN review_cards rc ON rc.id = l.card_id
         JOIN notes n ON n.id = rc.note_id
         WHERE rc.status = 'active'
           AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = rc.note_id)
           AND {scope_clause}
           AND l.day_key >= ?2
           AND l.day_key <= ?3
         GROUP BY l.day_key"
    );
    let mut statement = conn
        .prepare(&sql)
        .map_err(|e| db_error("准备掌握度每日趋势查询", e))?;
    let rows = statement
        .query_map(
            params![point_id, window.start_day, window.end_day],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)),
        )
        .map_err(|e| db_error("查询掌握度每日趋势", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("查询掌握度每日趋势", e))?;

    let by_day: HashMap<String, (i64, i64)> = rows
        .into_iter()
        .map(|(day, total, again)| (day, (total, again)))
        .collect();
    let start_date = NaiveDate::parse_from_str(&window.start_day, "%Y-%m-%d")
        .map_err(|e| mastery_query_error("解析统计窗口起始日", e))?;
    let mut daily = Vec::with_capacity(MASTERY_WINDOW_DAYS as usize);
    for offset in 0..MASTERY_WINDOW_DAYS {
        let date = start_date
            .checked_add_days(Days::new(offset as u64))
            .ok_or_else(|| mastery_query_error("计算趋势日期", "日期溢出"))?;
        let day_key = date.format("%Y-%m-%d").to_string();
        let (total, again) = by_day.get(&day_key).copied().unwrap_or((0, 0));
        daily.push(MasteryDailyPoint {
            day_key,
            total,
            again,
        });
    }
    Ok(daily)
}

/// `get_point_mastery_detail` 核心查询。
pub fn get_point_mastery_detail(
    conn: &Connection,
    point_id: &str,
    include_descendants: bool,
    now: DateTime<Utc>,
    timezone: TimeZoneSpec,
) -> Result<PointMasteryDetailView, String> {
    let Some(point) = load_point(conn, point_id)? else {
        return Err(mastery_point_not_found());
    };
    let settings = load_review_settings_row(conn)?;
    let window = compute_window(&settings, now, timezone)?;
    let thresholds = mastery_thresholds();
    let computed_at = now.to_rfc3339();

    let course_points = load_course_points(conn, &point.course_id)?;
    let root_index = course_points
        .index_by_id
        .get(point_id)
        .copied()
        .ok_or_else(mastery_point_not_found)?;

    let mut allowed_indices = HashSet::new();
    if include_descendants {
        collect_subtree_indices(root_index, &course_points.children, &mut allowed_indices);
    } else {
        allowed_indices.insert(root_index);
    }
    let allowed_ids: HashSet<&str> = allowed_indices
        .iter()
        .map(|&index| course_points.points[index].id.as_str())
        .collect();

    let cards = load_course_cards(conn, &point.course_id, &window)?;
    let scoped_cards: Vec<&CardStat> = cards
        .iter()
        .filter(|card| allowed_ids.contains(card.knowledge_point_id.as_str()))
        .collect();

    let mut accumulator = Accumulator::default();
    for card in &scoped_cards {
        accumulator.add_card(card, now);
    }

    let depth = course_points
        .ordered
        .iter()
        .find_map(|&(index, depth)| (index == root_index).then_some(depth))
        .unwrap_or(0);
    let summary = build_summary(
        &course_points.points[root_index],
        depth,
        &accumulator,
        &window,
        &thresholds,
        &computed_at,
        now,
    );

    let mut weak: Vec<&CardStat> = scoped_cards
        .iter()
        .copied()
        .filter(|card| card.recent_again_count >= 1)
        .collect();
    weak.sort_by(|a, b| {
        b.recent_again_count
            .cmp(&a.recent_again_count)
            .then_with(|| last_reviewed_sort_key(b).cmp(&last_reviewed_sort_key(a)))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    let weak_cards = weak
        .into_iter()
        .take(MASTERY_CARD_LIST_LIMIT)
        .map(CardStat::to_item)
        .collect();

    let mut due: Vec<&CardStat> = scoped_cards
        .iter()
        .copied()
        .filter(|card| is_card_due(card, now))
        .collect();
    due.sort_by(|a, b| {
        due_sort_key(a)
            .cmp(&due_sort_key(b))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    let due_cards = due
        .into_iter()
        .take(MASTERY_CARD_LIST_LIMIT)
        .map(CardStat::to_item)
        .collect();

    let daily = load_daily_trend(conn, point_id, include_descendants, &window)?;

    Ok(PointMasteryDetailView {
        summary,
        scope: MasteryScope::from_include_descendants(include_descendants),
        thresholds,
        computed_at,
        daily,
        weak_cards,
        due_cards,
    })
}
