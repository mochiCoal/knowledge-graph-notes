use std::collections::{HashMap, HashSet};

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde_json::Value;

use crate::models::rag::{CloudScopePreview, PrivacySettings};
use crate::point_path;
use crate::rag::chunker;
use crate::rag::profiles::{IndexStatusWrite, set_index_status};
use crate::rag::settings::get_backend_settings;

pub const SCOPE_CHANGED_STALE_MESSAGE: &str =
    "仅本地范围或云端索引范围已变更，请刷新云端索引";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScopeSpec {
    pub all: bool,
    pub course_ids: Vec<String>,
    pub tag_ids: Vec<String>,
}

impl ScopeSpec {
    pub fn all() -> Self {
        Self {
            all: true,
            course_ids: Vec::new(),
            tag_ids: Vec::new(),
        }
    }
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn index_not_ready(message: impl AsRef<str>) -> String {
    format!("INDEX_NOT_READY: {}", message.as_ref())
}

fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub fn normalize_scope_ids(raw: &[String], field: &str) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(raw.len());
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            return Err(validation_error(format!(
                "scope.{field} 不能包含空字符串"
            )));
        }
        if seen.insert(trimmed.to_string()) {
            normalized.push(trimmed.to_string());
        }
    }
    Ok(normalized)
}

pub fn validate_scope_ids_exist(
    conn: &Connection,
    course_ids: &[String],
    tag_ids: &[String],
) -> Result<(), String> {
    for course_id in course_ids {
        let exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM courses WHERE id = ?1)",
                [course_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("校验课程失败：{e}"))?;
        if exists == 0 {
            return Err(validation_error(format!("课程不存在：{course_id}")));
        }
    }
    for tag_id in tag_ids {
        let exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tags WHERE id = ?1)",
                [tag_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("校验标签失败：{e}"))?;
        if exists == 0 {
            return Err(validation_error(format!("标签不存在：{tag_id}")));
        }
    }
    Ok(())
}

/// 生成规范 scope 字符串：键固定顺序、无多余空白；两数组为空时为 `"all"`。
pub fn encode_scope(course_ids: &[String], tag_ids: &[String]) -> String {
    if course_ids.is_empty() && tag_ids.is_empty() {
        return "all".to_string();
    }
    let courses = serde_json::to_string(course_ids).unwrap_or_else(|_| "[]".to_string());
    let tags = serde_json::to_string(tag_ids).unwrap_or_else(|_| "[]".to_string());
    format!("{{\"course_ids\":{courses},\"tag_ids\":{tags}}}")
}

pub fn canonical_scope_for_cloud(
    conn: &Connection,
    course_ids: &[String],
    tag_ids: &[String],
) -> Result<String, String> {
    let courses = normalize_scope_ids(course_ids, "course_ids")?;
    let tags = normalize_scope_ids(tag_ids, "tag_ids")?;
    validate_scope_ids_exist(conn, &courses, &tags)?;
    Ok(encode_scope(&courses, &tags))
}

pub fn parse_scope(raw: &str) -> Result<ScopeSpec, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "all" {
        return Ok(ScopeSpec::all());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|e| validation_error(format!("scope 不是合法的 JSON：{e}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| validation_error("scope 必须是 JSON 对象或 all"))?;
    for key in object.keys() {
        if key != "course_ids" && key != "tag_ids" {
            return Err(validation_error(format!("scope 包含未知字段：{key}")));
        }
    }
    let read_ids = |key: &str| -> Result<Vec<String>, String> {
        match object.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => {
                let mut ids = Vec::with_capacity(items.len());
                for item in items {
                    let id = item.as_str().ok_or_else(|| {
                        validation_error(format!("scope.{key} 的元素必须是字符串"))
                    })?;
                    ids.push(id.to_string());
                }
                normalize_scope_ids(&ids, key)
            }
            Some(_) => Err(validation_error(format!("scope.{key} 必须是数组"))),
        }
    };
    let course_ids = read_ids("course_ids")?;
    let tag_ids = read_ids("tag_ids")?;
    if course_ids.is_empty() && tag_ids.is_empty() {
        return Err(validation_error(
            "scope 的 course_ids 与 tag_ids 不能同时为空",
        ));
    }
    Ok(ScopeSpec {
        all: false,
        course_ids,
        tag_ids,
    })
}

/// 视图展示用解析：异常值降级为空数组（不阻断列表加载）。
pub fn scope_arrays_for_view(raw: &str) -> (Vec<String>, Vec<String>) {
    match parse_scope(raw) {
        Ok(scope) if !scope.all => (scope.course_ids, scope.tag_ids),
        _ => (Vec::new(), Vec::new()),
    }
}

pub struct ScopeMatcher {
    all: bool,
    course_ids: HashSet<String>,
    tag_ids: HashSet<String>,
    local_only_course_ids: HashSet<String>,
    local_only_tag_ids: HashSet<String>,
}

impl ScopeMatcher {
    pub fn new(scope: &ScopeSpec, privacy: &PrivacySettings) -> Self {
        Self {
            all: scope.all,
            course_ids: scope.course_ids.iter().cloned().collect(),
            tag_ids: scope.tag_ids.iter().cloned().collect(),
            local_only_course_ids: privacy.local_only_course_ids.iter().cloned().collect(),
            local_only_tag_ids: privacy.local_only_tag_ids.iter().cloned().collect(),
        }
    }

    pub fn course_in_scope(&self, course_id: &str) -> bool {
        self.all || self.course_ids.contains(course_id)
    }

    pub fn note_in_scope(&self, course_id: &str, note_tags: &HashSet<String>) -> bool {
        self.course_in_scope(course_id)
            || note_tags.iter().any(|tag| self.tag_ids.contains(tag))
    }

    pub fn is_local_only_course(&self, course_id: &str) -> bool {
        self.local_only_course_ids.contains(course_id)
    }

    pub fn is_local_only_note(&self, course_id: &str, note_tags: &HashSet<String>) -> bool {
        self.is_local_only_course(course_id)
            || note_tags
                .iter()
                .any(|tag| self.local_only_tag_ids.contains(tag))
    }

    pub fn allows_course_source(&self, course_id: &str) -> bool {
        self.course_in_scope(course_id) && !self.is_local_only_course(course_id)
    }

    pub fn allows_note_source(&self, course_id: &str, note_tags: &HashSet<String>) -> bool {
        self.note_in_scope(course_id, note_tags) && !self.is_local_only_note(course_id, note_tags)
    }
}

/// 查询时二次范围 / 隐私过滤：块被排除时不得计入分支 Top-K。
pub struct CloudQueryScopeFilter {
    matcher: ScopeMatcher,
    note_tags: HashMap<String, HashSet<String>>,
}

impl CloudQueryScopeFilter {
    pub fn load(
        conn: &Connection,
        scope_raw: &str,
        privacy: &PrivacySettings,
    ) -> Result<Self, String> {
        let scope = parse_scope(scope_raw)?;
        Ok(Self {
            matcher: ScopeMatcher::new(&scope, privacy),
            note_tags: load_note_tags(conn)?,
        })
    }

    pub fn allows_chunk(
        &self,
        source_kind: &str,
        course_id: Option<&str>,
        note_id: Option<&str>,
    ) -> bool {
        match source_kind {
            "course" | "point" => course_id
                .map(|id| self.matcher.allows_course_source(id))
                .unwrap_or(false),
            "note" => {
                let empty = HashSet::new();
                let tags = note_id
                    .and_then(|id| self.note_tags.get(id))
                    .unwrap_or(&empty);
                let course_allowed = course_id
                    .map(|id| self.matcher.course_in_scope(id))
                    .unwrap_or(false);
                let tag_allowed = tags.iter().any(|tag| self.matcher.tag_ids.contains(tag));
                let scope_allowed = self.matcher.all || course_allowed || tag_allowed;
                let excluded = course_id
                    .map(|id| self.matcher.is_local_only_course(id))
                    .unwrap_or(false)
                    || tags
                        .iter()
                        .any(|tag| self.matcher.local_only_tag_ids.contains(tag));
                scope_allowed && !excluded
            }
            _ => false,
        }
    }
}

fn placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
}

fn build_disallowed_predicate(
    scope: &ScopeSpec,
    privacy: &PrivacySettings,
) -> Option<(String, Vec<SqlValue>)> {
    let has_privacy = !privacy.local_only_course_ids.is_empty()
        || !privacy.local_only_tag_ids.is_empty();
    if scope.all && !has_privacy {
        return None;
    }

    let mut params_vec: Vec<SqlValue> = Vec::new();
    let mut allowed_parts: Vec<String> = Vec::new();

    if !scope.all {
        if !scope.course_ids.is_empty() {
            let course_ph = placeholders(scope.course_ids.len());
            allowed_parts.push(format!(
                "(c.source_kind IN ('course','point') AND c.course_id IN ({course_ph}))"
            ));
            params_vec.extend(scope.course_ids.iter().cloned().map(SqlValue::Text));

            let mut note_part =
                format!("(c.source_kind = 'note' AND (c.course_id IN ({course_ph})");
            params_vec.extend(scope.course_ids.iter().cloned().map(SqlValue::Text));
            if !scope.tag_ids.is_empty() {
                let tag_ph = placeholders(scope.tag_ids.len());
                note_part.push_str(&format!(
                    " OR EXISTS (SELECT 1 FROM note_tags nt WHERE nt.note_id = c.note_id AND nt.tag_id IN ({tag_ph}))"
                ));
                params_vec.extend(scope.tag_ids.iter().cloned().map(SqlValue::Text));
            }
            note_part.push_str("))");
            allowed_parts.push(note_part);
        } else if !scope.tag_ids.is_empty() {
            let tag_ph = placeholders(scope.tag_ids.len());
            allowed_parts.push(format!(
                "(c.source_kind = 'note' AND EXISTS (SELECT 1 FROM note_tags nt WHERE nt.note_id = c.note_id AND nt.tag_id IN ({tag_ph})))"
            ));
            params_vec.extend(scope.tag_ids.iter().cloned().map(SqlValue::Text));
        }
    }

    let mut excluded_parts: Vec<String> = Vec::new();
    if !privacy.local_only_course_ids.is_empty() {
        let course_ph = placeholders(privacy.local_only_course_ids.len());
        excluded_parts.push(format!("c.course_id IN ({course_ph})"));
        params_vec.extend(
            privacy
                .local_only_course_ids
                .iter()
                .cloned()
                .map(SqlValue::Text),
        );
    }
    if !privacy.local_only_tag_ids.is_empty() {
        let tag_ph = placeholders(privacy.local_only_tag_ids.len());
        excluded_parts.push(format!(
            "(c.source_kind = 'note' AND EXISTS (SELECT 1 FROM note_tags nt WHERE nt.note_id = c.note_id AND nt.tag_id IN ({tag_ph})))"
        ));
        params_vec.extend(
            privacy
                .local_only_tag_ids
                .iter()
                .cloned()
                .map(SqlValue::Text),
        );
    }

    let disallowed_scope = if scope.all {
        None
    } else if allowed_parts.is_empty() {
        Some("1=1".to_string())
    } else {
        Some(format!("NOT ({})", allowed_parts.join(" OR ")))
    };

    let predicate = match (disallowed_scope, excluded_parts.is_empty()) {
        (Some(scope_cond), true) => Some(scope_cond),
        (Some(scope_cond), false) => Some(format!(
            "(({scope_cond}) OR ({}))",
            excluded_parts.join(" OR ")
        )),
        (None, false) => Some(format!("({})", excluded_parts.join(" OR "))),
        (None, true) => None,
    }?;

    Some((predicate, params_vec))
}

struct CloudProfileRow {
    profile_id: String,
    scope: String,
    status: String,
    active_generation: i64,
    building_generation: Option<i64>,
    last_indexed_at: Option<String>,
}

fn load_active_cloud_profiles(conn: &Connection) -> Result<Vec<CloudProfileRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT p.id, p.scope, s.status, s.active_generation, s.building_generation, s.last_indexed_at
             FROM embedding_profiles p
             JOIN inference_providers pr ON pr.id = p.provider_id
             JOIN rag_index_status s ON s.profile_id = p.id
             WHERE pr.kind = 'openai_compatible' AND s.active_generation > 0
             ORDER BY p.created_at ASC, p.id ASC",
        )
        .map_err(|e| format!("读取云端索引配置失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(CloudProfileRow {
                profile_id: row.get(0)?,
                scope: row.get(1)?,
                status: row.get(2)?,
                active_generation: row.get(3)?,
                building_generation: row.get(4)?,
                last_indexed_at: row.get(5)?,
            })
        })
        .map_err(|e| format!("读取云端索引配置失败：{e}"))?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row.map_err(|e| format!("读取云端索引配置失败：{e}"))?);
    }
    Ok(result)
}

fn cleanup_cloud_row(
    conn: &Connection,
    row: &CloudProfileRow,
    scope_raw: &str,
    privacy: &PrivacySettings,
) -> Result<(), String> {
    let scope = parse_scope(scope_raw)?;
    let remaining_chunks: i64 = if let Some((predicate, predicate_params)) =
        build_disallowed_predicate(&scope, privacy)
    {
        let sql = format!(
            "DELETE FROM rag_chunks
             WHERE profile_id = ?1 AND generation = ?2
               AND id IN (SELECT c.id FROM rag_chunks c WHERE {predicate})"
        );
        let mut values: Vec<SqlValue> = vec![
            SqlValue::Text(row.profile_id.clone()),
            SqlValue::Integer(row.active_generation),
        ];
        values.extend(predicate_params);
        conn.execute(&sql, params_from_iter(values))
            .map_err(|e| format!("清理云端索引范围外的块失败：{e}"))?;
        conn.query_row(
            "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1 AND generation = ?2",
            params![row.profile_id, row.active_generation],
            |r| r.get(0),
        )
        .map_err(|e| format!("统计云端索引块失败：{e}"))?
    } else {
        conn.query_row(
            "SELECT COUNT(*) FROM rag_chunks WHERE profile_id = ?1 AND generation = ?2",
            params![row.profile_id, row.active_generation],
            |r| r.get(0),
        )
        .map_err(|e| format!("统计云端索引块失败：{e}"))?
    };

    if matches!(row.status.as_str(), "ready" | "stale") {
        let write = IndexStatusWrite {
            status: "stale",
            active_generation: row.active_generation,
            building_generation: row.building_generation,
            chunk_count: remaining_chunks,
            last_indexed_at: row.last_indexed_at.as_deref(),
            last_error: Some(SCOPE_CHANGED_STALE_MESSAGE),
        };
        set_index_status(conn, &row.profile_id, &write)?;
    } else {
        let now = now_string();
        conn.execute(
            "UPDATE rag_index_status SET chunk_count = ?1, updated_at = ?2 WHERE profile_id = ?3",
            params![remaining_chunks, now, row.profile_id],
        )
        .map_err(|e| format!("更新云端索引块数量失败：{e}"))?;
    }
    Ok(())
}

pub(crate) fn cleanup_cloud_chunks_for_privacy(
    conn: &Connection,
    privacy: &PrivacySettings,
) -> Result<(), String> {
    let rows = load_active_cloud_profiles(conn)?;
    for row in &rows {
        cleanup_cloud_row(conn, row, &row.scope, privacy)?;
    }
    Ok(())
}

pub(crate) fn cleanup_cloud_chunks_for_profile(
    conn: &Connection,
    profile_id: &str,
    scope_raw: &str,
    privacy: &PrivacySettings,
) -> Result<(), String> {
    let rows = load_active_cloud_profiles(conn)?;
    for row in rows.iter().filter(|row| row.profile_id == profile_id) {
        cleanup_cloud_row(conn, row, scope_raw, privacy)?;
    }
    Ok(())
}

fn load_note_tags(conn: &Connection) -> Result<HashMap<String, HashSet<String>>, String> {
    let mut stmt = conn
        .prepare("SELECT note_id, tag_id FROM note_tags")
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("读取笔记标签失败：{e}"))?;
    let mut map: HashMap<String, HashSet<String>> = HashMap::new();
    for row in rows {
        let (note_id, tag_id) = row.map_err(|e| format!("读取笔记标签失败：{e}"))?;
        map.entry(note_id).or_default().insert(tag_id);
    }
    Ok(map)
}

pub fn preview_cloud_scope(
    conn: &Connection,
    profile_id: Option<&str>,
) -> Result<CloudScopePreview, String> {
    let settings = get_backend_settings(conn)?;
    let target_id = match profile_id {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(validation_error("profileId 不能为空字符串"));
            }
            trimmed.to_string()
        }
        None => settings
            .retrieval
            .cloud_profile_id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| validation_error("尚未绑定云端索引配置"))?,
    };

    let (provider_kind, scope_raw, chunk_size, chunk_overlap): (String, String, i64, i64) = conn
        .query_row(
            "SELECT pr.kind, p.scope, p.chunk_size, p.chunk_overlap
             FROM embedding_profiles p
             JOIN inference_providers pr ON pr.id = p.provider_id
             WHERE p.id = ?1",
            [&target_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|e| format!("读取云端索引配置失败：{e}"))?
        .ok_or_else(|| index_not_ready(format!("索引配置不存在：{target_id}")))?;

    if provider_kind != "openai_compatible" {
        return Err(validation_error("仅支持预览云端索引配置"));
    }

    let scope = parse_scope(&scope_raw)?;
    let matcher = ScopeMatcher::new(&scope, &settings.privacy);
    let chunk_size = usize::try_from(chunk_size)
        .map_err(|_| validation_error("chunk_size 不合法"))?;
    let chunk_overlap = usize::try_from(chunk_overlap)
        .map_err(|_| validation_error("chunk_overlap 不合法"))?;

    let note_tags = load_note_tags(conn)?;
    let point_index = point_path::load_point_index(conn)?;

    let mut allowed_course_count = 0i64;
    let mut excluded_course_count = 0i64;
    let mut allowed_point_count = 0i64;
    let mut excluded_point_count = 0i64;
    let mut allowed_note_count = 0i64;
    let mut excluded_note_count = 0i64;
    let mut estimated_chunk_count = 0i64;
    let mut estimated_char_count = 0i64;

    {
        let mut stmt = conn
            .prepare("SELECT id, name, description FROM courses")
            .map_err(|e| format!("读取课程失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("读取课程失败：{e}"))?;
        for row in rows {
            let (course_id, name, description) = row.map_err(|e| format!("读取课程失败：{e}"))?;
            if !matcher.course_in_scope(&course_id) {
                continue;
            }
            if matcher.is_local_only_course(&course_id) {
                excluded_course_count += 1;
                continue;
            }
            allowed_course_count += 1;
            let chunks = chunker::chunk_course(&name, &description, chunk_size, chunk_overlap)?;
            estimated_chunk_count += chunks.len() as i64;
            estimated_char_count += chunks
                .iter()
                .map(|chunk| chunk.content.chars().count() as i64)
                .sum::<i64>();
        }
    }

    {
        let mut stmt = conn
            .prepare("SELECT id, course_id, title, description FROM knowledge_points")
            .map_err(|e| format!("读取知识点失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| format!("读取知识点失败：{e}"))?;
        for row in rows {
            let (point_id, course_id, _title, description) =
                row.map_err(|e| format!("读取知识点失败：{e}"))?;
            if !matcher.course_in_scope(&course_id) {
                continue;
            }
            if matcher.is_local_only_course(&course_id) {
                excluded_point_count += 1;
                continue;
            }
            allowed_point_count += 1;
            let titles = point_path::path_titles(&point_index, Some(&point_id));
            let chunks = chunker::chunk_point(&titles, &description, chunk_size, chunk_overlap)?;
            estimated_chunk_count += chunks.len() as i64;
            estimated_char_count += chunks
                .iter()
                .map(|chunk| chunk.content.chars().count() as i64)
                .sum::<i64>();
        }
    }

    {
        let mut stmt = conn
            .prepare(
                "SELECT n.id, n.knowledge_point_id, kp.course_id, n.title, n.content
                 FROM notes n
                 JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
                 WHERE NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
            )
            .map_err(|e| format!("读取笔记失败：{e}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })
            .map_err(|e| format!("读取笔记失败：{e}"))?;
        let empty_tags: HashSet<String> = HashSet::new();
        for row in rows {
            let (note_id, _point_id, course_id, title, content) =
                row.map_err(|e| format!("读取笔记失败：{e}"))?;
            let tags = note_tags.get(&note_id).unwrap_or(&empty_tags);
            if !matcher.note_in_scope(&course_id, tags) {
                continue;
            }
            if matcher.is_local_only_note(&course_id, tags) {
                excluded_note_count += 1;
                continue;
            }
            allowed_note_count += 1;
            let chunks = chunker::chunk_note(&title, &content, chunk_size, chunk_overlap)?;
            estimated_chunk_count += chunks.len() as i64;
            estimated_char_count += chunks
                .iter()
                .map(|chunk| chunk.content.chars().count() as i64)
                .sum::<i64>();
        }
    }

    let batch_size = settings.index.batch_size.max(1);
    let estimated_batch_count = if estimated_chunk_count == 0 {
        0
    } else {
        (estimated_chunk_count + batch_size - 1) / batch_size
    };

    Ok(CloudScopePreview {
        profile_id: Some(target_id),
        scope: scope_raw,
        allowed_course_count,
        allowed_point_count,
        allowed_note_count,
        excluded_course_count,
        excluded_point_count,
        excluded_note_count,
        estimated_chunk_count,
        estimated_char_count,
        estimated_batch_count,
        local_only_course_ids: settings.privacy.local_only_course_ids,
        local_only_tag_ids: settings.privacy.local_only_tag_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_scope_db() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at) VALUES
                ('c1', '课程一', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('c2', '课程二', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('c3', '课程三', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at) VALUES
                ('kp1', 'c1', NULL, '知识点一', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('kp2', 'c2', NULL, '知识点二', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes
                (id, knowledge_point_id, title, content, created_at, updated_at) VALUES
                ('n1', 'kp1', '笔记一', '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('n2', 'kp2', '笔记二', '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('n4', 'kp1', '笔记四', '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO tags (id, name) VALUES ('t1', '标签一'), ('t2', '标签二');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n1', 't2'), ('n2', 't1');
            ",
        )
        .expect("写入测试数据失败");
        conn
    }

    #[test]
    fn query_scope_filter_unions_course_and_tag_scope() {
        let conn = setup_scope_db();
        let scope = r#"{"course_ids":["c1"],"tag_ids":["t1"]}"#;
        let privacy = PrivacySettings {
            local_only_course_ids: vec!["c2".to_string()],
            ..PrivacySettings::default()
        };
        let filter = CloudQueryScopeFilter::load(&conn, scope, &privacy).expect("加载范围过滤失败");
        assert!(filter.allows_chunk("course", Some("c1"), None));
        assert!(!filter.allows_chunk("course", Some("c2"), None));
        assert!(!filter.allows_chunk("point", Some("c3"), None));
        assert!(filter.allows_chunk("note", Some("c1"), Some("n1")));
        assert!(filter.allows_chunk("note", Some("c1"), Some("n4")));
        assert!(
            !filter.allows_chunk("note", Some("c2"), Some("n2")),
            "local_only_course 优先于标签允许范围"
        );
        assert!(!filter.allows_chunk("point", Some("c2"), None));
        assert!(!filter.allows_chunk("unknown", Some("c1"), None));

        let union_filter = CloudQueryScopeFilter::load(
            &conn,
            r#"{"course_ids":["c1"],"tag_ids":["t1"]}"#,
            &PrivacySettings::default(),
        )
        .expect("加载无隐私范围失败");
        assert!(union_filter.allows_chunk("note", Some("c1"), Some("n1")));
        assert!(union_filter.allows_chunk("note", Some("c2"), Some("n2")));
        assert!(!union_filter.allows_chunk("course", Some("c2"), None));
        assert!(!union_filter.allows_chunk("point", Some("c2"), None));
    }

    #[test]
    fn query_scope_filter_exclusion_has_priority_over_allowed_scope() {
        let conn = setup_scope_db();
        let privacy = PrivacySettings {
            local_only_course_ids: vec!["c2".to_string()],
            local_only_tag_ids: vec!["t2".to_string()],
            ..PrivacySettings::default()
        };
        let filter = CloudQueryScopeFilter::load(
            &conn,
            r#"{"course_ids":["c1"],"tag_ids":["t1"]}"#,
            &privacy,
        )
        .expect("加载范围过滤失败");
        assert!(filter.allows_chunk("course", Some("c1"), None));
        assert!(filter.allows_chunk("point", Some("c1"), None));
        assert!(!filter.allows_chunk("course", Some("c2"), None));
        assert!(!filter.allows_chunk("point", Some("c2"), None));
        assert!(!filter.allows_chunk("note", Some("c1"), Some("n1")));
        assert!(!filter.allows_chunk("note", Some("c2"), Some("n2")));
        assert!(filter.allows_chunk("note", Some("c1"), Some("n4")));

        let all_filter =
            CloudQueryScopeFilter::load(&conn, "all", &privacy).expect("加载 all 范围失败");
        assert!(all_filter.allows_chunk("course", Some("c1"), None));
        assert!(all_filter.allows_chunk("point", Some("c1"), None));
        assert!(!all_filter.allows_chunk("note", Some("c1"), Some("n1")));
        assert!(!all_filter.allows_chunk("course", Some("c2"), None));
        assert!(!all_filter.allows_chunk("point", Some("c2"), None));
        assert!(!all_filter.allows_chunk("note", Some("c2"), Some("n2")));

        let tag_only = CloudQueryScopeFilter::load(
            &conn,
            r#"{"tag_ids":["t1"]}"#,
            &PrivacySettings::default(),
        )
        .expect("加载标签范围失败");
        assert!(!tag_only.allows_chunk("course", Some("c1"), None));
        assert!(!tag_only.allows_chunk("point", Some("c1"), None));
        assert!(!tag_only.allows_chunk("note", Some("c1"), Some("n1")));
        assert!(tag_only.allows_chunk("note", Some("c2"), Some("n2")));
    }
}
