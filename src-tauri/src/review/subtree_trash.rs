//! 课程 / 知识点子树回收站：快照捕获、物理删除、预览、带选项恢复与清理。

use chrono::{DateTime, Utc};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::db::db_error;
use crate::models::knowledge_point::KnowledgePointDeletion;
use crate::models::notes::{
    ParentIdChoice, TrashSubtreeItem, TrashSubtreeRestoreOptions,
    TrashSubtreeRestorePreview, TrashSubtreeRestoreResult,
};
use crate::review::trash::{
    compute_expire_at, format_utc, parse_utc, remaining_days, select_retention_days,
};

pub const SNAPSHOT_FORMAT_VERSION: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtreeSnapshot {
    pub format_version: i64,
    pub entity_type: String,
    pub root_id: String,
    pub course_id: Option<String>,
    pub parent_id: Option<String>,
    pub root_title: String,
    pub course: Option<Map<String, Value>>,
    pub knowledge_points: Vec<Map<String, Value>>,
    pub notes: Vec<Map<String, Value>>,
    pub note_versions: Vec<Map<String, Value>>,
    pub note_trash: Vec<Map<String, Value>>,
    pub note_tags: Vec<Map<String, Value>>,
    pub review_cards: Vec<Map<String, Value>>,
    pub review_states: Vec<Map<String, Value>>,
    pub review_logs: Vec<Map<String, Value>>,
    pub knowledge_relations: Vec<Map<String, Value>>,
    #[serde(default)]
    pub material_links: Vec<Map<String, Value>>,
    #[serde(default)]
    pub material_excerpt_kps: Vec<Map<String, Value>>,
}

impl SubtreeSnapshot {
    fn point_ids(&self) -> Vec<String> {
        self.knowledge_points
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
            .collect()
    }

    fn note_ids(&self) -> Vec<String> {
        self.notes
            .iter()
            .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
            .collect()
    }
}

struct TrashSubtreeRow {
    id: String,
    entity_type: String,
    root_id: String,
    course_id: Option<String>,
    parent_id: Option<String>,
    root_title: String,
    deleted_at: String,
    expire_at: String,
    format_version: i64,
    snapshot_json: String,
}

fn value_ref_to_json(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => Value::String(format!("blob:{}bytes", bytes.len())),
    }
}

fn query_rows_json(
    conn: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<Map<String, Value>>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| db_error("读取子树快照数据", e))?;
    let columns: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    let rows = stmt
        .query_map(params_from_iter(params.iter()), |row| {
            let mut map = Map::new();
            for (index, column) in columns.iter().enumerate() {
                let value = row.get_ref(index)?;
                map.insert(column.clone(), value_ref_to_json(value));
            }
            Ok(map)
        })
        .map_err(|e| db_error("读取子树快照数据", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取子树快照数据", e))
}

fn in_clause(count: usize) -> String {
    if count == 0 {
        return String::new();
    }
    vec!["?"; count].join(", ")
}

fn collect_subtree_preorder(conn: &Connection, root_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT id, parent_id FROM knowledge_points")
        .map_err(|e| db_error("读取知识点层级", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|e| db_error("读取知识点层级", e))?;
    let mut all = Vec::new();
    for row in rows {
        all.push(row.map_err(|e| db_error("读取知识点层级", e))?);
    }
    let mut children: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut exists = false;
    for (id, parent_id) in all {
        if id == root_id {
            exists = true;
        }
        if let Some(parent_id) = parent_id {
            children.entry(parent_id).or_default().push(id);
        }
    }
    if !exists {
        return Err("知识点不存在或已被删除，请刷新后重试".into());
    }
    let mut ordered = Vec::new();
    let mut visited = std::collections::HashSet::new();
    let mut pending = vec![root_id.to_string()];
    while let Some(id) = pending.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        ordered.push(id.clone());
        if let Some(next) = children.get(&id) {
            pending.extend(next.iter().rev().cloned());
        }
    }
    Ok(ordered)
}

fn capture_snapshot_rows(
    conn: &Connection,
    entity_type: &str,
    root_id: &str,
    course_id: Option<String>,
    parent_id: Option<String>,
    root_title: String,
    course: Option<Map<String, Value>>,
    point_ids: &[String],
) -> Result<SubtreeSnapshot, String> {
    let points = if point_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM knowledge_points WHERE id IN ({}) ORDER BY created_at ASC, id ASC",
            in_clause(point_ids.len())
        );
        query_rows_json(conn, &sql, point_ids)?
    };

    let notes = if point_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM notes WHERE knowledge_point_id IN ({}) ORDER BY created_at ASC, id ASC",
            in_clause(point_ids.len())
        );
        query_rows_json(conn, &sql, point_ids)?
    };
    let note_ids: Vec<String> = notes
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();

    let note_versions = if note_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM note_versions WHERE note_id IN ({}) ORDER BY created_at ASC, id ASC",
            in_clause(note_ids.len())
        );
        query_rows_json(conn, &sql, &note_ids)?
    };
    let note_trash = if note_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM note_trash WHERE note_id IN ({}) ORDER BY note_id ASC",
            in_clause(note_ids.len())
        );
        query_rows_json(conn, &sql, &note_ids)?
    };
    let note_tags = if note_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM note_tags WHERE note_id IN ({}) ORDER BY note_id ASC, tag_id ASC",
            in_clause(note_ids.len())
        );
        query_rows_json(conn, &sql, &note_ids)?
    };
    let review_cards = if note_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM review_cards WHERE note_id IN ({}) ORDER BY created_at ASC, id ASC",
            in_clause(note_ids.len())
        );
        query_rows_json(conn, &sql, &note_ids)?
    };
    let card_ids: Vec<String> = review_cards
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let review_states = if card_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM review_states WHERE card_id IN ({}) ORDER BY card_id ASC",
            in_clause(card_ids.len())
        );
        query_rows_json(conn, &sql, &card_ids)?
    };
    let review_logs = if card_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM review_logs WHERE card_id IN ({}) ORDER BY reviewed_at ASC, id ASC",
            in_clause(card_ids.len())
        );
        query_rows_json(conn, &sql, &card_ids)?
    };

    let knowledge_relations = if point_ids.is_empty() {
        Vec::new()
    } else {
        let placeholders = in_clause(point_ids.len());
        let mut values: Vec<String> = Vec::with_capacity(point_ids.len() * 2);
        values.extend(point_ids.iter().cloned());
        values.extend(point_ids.iter().cloned());
        let sql = format!(
            "SELECT * FROM knowledge_relations
             WHERE source_id IN ({placeholders}) OR target_id IN ({placeholders})
             ORDER BY created_at ASC, id ASC"
        );
        query_rows_json(conn, &sql, &values)?
    };

    let material_links = if point_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT * FROM material_knowledge_points
             WHERE knowledge_point_id IN ({})
             ORDER BY material_id ASC, knowledge_point_id ASC",
            in_clause(point_ids.len())
        );
        query_rows_json(conn, &sql, point_ids)?
    };
    let material_excerpt_kps = if point_ids.is_empty() {
        Vec::new()
    } else {
        let sql = format!(
            "SELECT id, knowledge_point_id FROM material_excerpts
             WHERE knowledge_point_id IN ({})
             ORDER BY id ASC",
            in_clause(point_ids.len())
        );
        query_rows_json(conn, &sql, point_ids)?
    };

    Ok(SubtreeSnapshot {
        format_version: SNAPSHOT_FORMAT_VERSION,
        entity_type: entity_type.to_string(),
        root_id: root_id.to_string(),
        course_id,
        parent_id,
        root_title,
        course,
        knowledge_points: points,
        notes,
        note_versions,
        note_trash,
        note_tags,
        review_cards,
        review_states,
        review_logs,
        knowledge_relations,
        material_links,
        material_excerpt_kps,
    })
}

fn insert_trash_row(
    tx: &Connection,
    snapshot: &SubtreeSnapshot,
    now: DateTime<Utc>,
) -> Result<String, String> {
    let retention_days = select_retention_days(tx)?;
    let deleted_at = format_utc(now);
    let expire_at = format_utc(compute_expire_at(now, retention_days));
    let batch_id = Uuid::new_v4().to_string();
    let snapshot_json =
        serde_json::to_string(snapshot).map_err(|e| db_error("序列化子树快照", e))?;
    tx.execute(
        "INSERT INTO trash_subtrees
            (id, entity_type, root_id, course_id, parent_id, root_title,
             deleted_at, expire_at, format_version, snapshot_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?7)",
        params![
            batch_id,
            snapshot.entity_type,
            snapshot.root_id,
            snapshot.course_id,
            snapshot.parent_id,
            snapshot.root_title,
            deleted_at,
            expire_at,
            SNAPSHOT_FORMAT_VERSION,
            snapshot_json
        ],
    )
    .map_err(|e| db_error("写入子树快照", e))?;
    Ok(batch_id)
}

pub struct PointDeleteCapture {
    pub deletion: KnowledgePointDeletion,
    pub batch_id: String,
    pub point_ids: Vec<String>,
    pub note_ids: Vec<String>,
}

pub fn capture_and_delete_point(
    conn: &Connection,
    point_id: &str,
    now: DateTime<Utc>,
) -> Result<PointDeleteCapture, String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始删除知识点事务", e))?;
    let root: Option<(String, Option<String>, String)> = tx
        .query_row(
            "SELECT course_id, parent_id, title FROM knowledge_points WHERE id = ?1",
            [point_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|e| db_error("读取知识点", e))?;
    let Some((course_id, parent_id, root_title)) = root else {
        return Err("知识点不存在或已被删除，请刷新后重试".into());
    };
    let preorder = collect_subtree_preorder(&tx, point_id)?;
    let snapshot = capture_snapshot_rows(
        &tx,
        "knowledge_point",
        point_id,
        Some(course_id),
        parent_id,
        root_title,
        None,
        &preorder,
    )?;
    let batch_id = insert_trash_row(&tx, &snapshot, now)?;

    let deleted_points = preorder.len() as i64;
    let deleted_notes = snapshot.notes.len() as i64;
    let mut stmt = tx
        .prepare("DELETE FROM knowledge_points WHERE id = ?1")
        .map_err(|e| db_error("删除知识点", e))?;
    for id in preorder.iter().rev() {
        stmt.execute([id])
            .map_err(|e| db_error("删除知识点", e))?;
    }
    drop(stmt);
    tx.commit()
        .map_err(|e| db_error("提交删除知识点事务", e))?;

    Ok(PointDeleteCapture {
        deletion: KnowledgePointDeletion {
            deleted_points,
            deleted_notes,
        },
        batch_id,
        point_ids: preorder,
        note_ids: snapshot.note_ids(),
    })
}

pub struct CourseDeleteCapture {
    pub batch_id: String,
    pub point_ids: Vec<String>,
    pub note_ids: Vec<String>,
}

pub fn capture_and_delete_course(
    conn: &Connection,
    course_id: &str,
    now: DateTime<Utc>,
) -> Result<CourseDeleteCapture, String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始删除课程事务", e))?;
    let course_rows = query_rows_json(
        &tx,
        "SELECT * FROM courses WHERE id = ?1",
        &[course_id.to_string()],
    )?;
    let Some(course_row) = course_rows.into_iter().next() else {
        return Err("课程不存在或已被删除，请刷新后重试".into());
    };
    let root_title = course_row
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let point_ids = query_rows_json(
        &tx,
        "SELECT id FROM knowledge_points WHERE course_id = ?1 ORDER BY created_at ASC, id ASC",
        &[course_id.to_string()],
    )?
    .into_iter()
    .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
    .collect::<Vec<_>>();
    let snapshot = capture_snapshot_rows(
        &tx,
        "course",
        course_id,
        Some(course_id.to_string()),
        None,
        root_title,
        Some(course_row),
        &point_ids,
    )?;
    let batch_id = insert_trash_row(&tx, &snapshot, now)?;
    tx.execute("UPDATE materials SET course_id=NULL,batch_id=?1 WHERE course_id=?2",params![batch_id,course_id])
        .map_err(|e| db_error("归档课程资料",e))?;
    let changed = tx
        .execute("DELETE FROM courses WHERE id = ?1", [course_id])
        .map_err(|e| db_error("删除课程", e))?;
    if changed == 0 {
        return Err("课程不存在或已被删除，请刷新后重试".into());
    }
    tx.commit()
        .map_err(|e| db_error("提交删除课程事务", e))?;
    Ok(CourseDeleteCapture {
        batch_id,
        point_ids,
        note_ids: snapshot.note_ids(),
    })
}

fn load_trash_row(conn: &Connection, batch_id: &str) -> Result<Option<TrashSubtreeRow>, String> {
    conn.query_row(
        "SELECT id, entity_type, root_id, course_id, parent_id, root_title,
                deleted_at, expire_at, format_version, snapshot_json
         FROM trash_subtrees WHERE id = ?1",
        [batch_id],
        |row| {
            Ok(TrashSubtreeRow {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                root_id: row.get(2)?,
                course_id: row.get(3)?,
                parent_id: row.get(4)?,
                root_title: row.get(5)?,
                deleted_at: row.get(6)?,
                expire_at: row.get(7)?,
                format_version: row.get(8)?,
                snapshot_json: row.get(9)?,
            })
        },
    )
    .optional()
    .map_err(|e| db_error("读取子树快照", e))
}

fn parse_snapshot(row: &TrashSubtreeRow) -> Result<SubtreeSnapshot, String> {
    if row.format_version != SNAPSHOT_FORMAT_VERSION {
        return Err("TRASH_RESTORE_CONFLICT: 快照格式版本不受支持".into());
    }
    let snapshot: SubtreeSnapshot = serde_json::from_str(&row.snapshot_json)
        .map_err(|_| "TRASH_RESTORE_CONFLICT: 子树快照损坏，无法恢复".to_string())?;
    if snapshot.format_version != SNAPSHOT_FORMAT_VERSION {
        return Err("TRASH_RESTORE_CONFLICT: 快照格式版本不受支持".into());
    }
    Ok(snapshot)
}

fn is_expired(row: &TrashSubtreeRow, now: DateTime<Utc>) -> bool {
    parse_utc(&row.expire_at)
        .map(|expire| expire <= now)
        .unwrap_or(true)
}

fn point_exists(conn: &Connection, point_id: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM knowledge_points WHERE id = ?1)",
        [point_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .map_err(|e| db_error("检查知识点存在性", e))
}

fn course_exists(conn: &Connection, course_id: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM courses WHERE id = ?1)",
        [course_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .map_err(|e| db_error("检查课程存在性", e))
}

fn duplicate_root_titles(
    conn: &Connection,
    course_id: &str,
    target_parent_id: Option<&str>,
    root_title: &str,
) -> Result<Vec<String>, String> {
    let exists: bool = match target_parent_id {
        Some(parent_id) => conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM knowledge_points
                    WHERE course_id = ?1 AND parent_id = ?2 AND title = ?3
                )",
                params![course_id, parent_id, root_title],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value != 0)
            .map_err(|e| db_error("检查知识点重名", e))?,
        None => conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM knowledge_points
                    WHERE course_id = ?1 AND parent_id IS NULL AND title = ?2
                )",
                params![course_id, root_title],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| value != 0)
            .map_err(|e| db_error("检查知识点重名", e))?,
    };
    Ok(if exists {
        vec![root_title.to_string()]
    } else {
        Vec::new()
    })
}

struct PreviewComputation {
    preview: TrashSubtreeRestorePreview,
    target_parent_id: Option<String>,
}

fn compute_preview(
    conn: &Connection,
    snapshot: &SubtreeSnapshot,
) -> Result<PreviewComputation, String> {
    let point_ids = snapshot.point_ids();
    let point_set: std::collections::HashSet<String> = point_ids.iter().cloned().collect();
    let course_id = snapshot
        .course_id
        .clone()
        .or_else(|| {
            snapshot.knowledge_points.iter().find_map(|row| {
                row.get("course_id").and_then(Value::as_str).map(str::to_string)
            })
        })
        .unwrap_or_default();

    let (course_ok, original_parent_id, original_parent_ok, target_parent_id, duplicate_titles) =
        if snapshot.entity_type == "knowledge_point" {
            let course_ok = course_exists(conn, &course_id)?;
            let original_parent_id = snapshot
                .parent_id
                .clone()
                .or_else(|| {
                    snapshot
                        .knowledge_points
                        .iter()
                        .find(|row| row.get("id").and_then(Value::as_str) == Some(&snapshot.root_id))
                        .and_then(|row| row.get("parent_id"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            let original_parent_ok = match original_parent_id.as_deref() {
                None => true,
                Some(parent_id) => point_exists(conn, parent_id)?,
            };
            let target_parent_id = original_parent_id
                .clone()
                .filter(|id| point_exists(conn, id).unwrap_or(false));
            let duplicate_titles = if course_ok {
                duplicate_root_titles(
                    conn,
                    &course_id,
                    target_parent_id.as_deref(),
                    &snapshot.root_title,
                )?
            } else {
                Vec::new()
            };
            (
                course_ok,
                original_parent_id,
                original_parent_ok,
                target_parent_id,
                duplicate_titles,
            )
        } else {
            let course_ok = snapshot.course.is_some();
            (
                course_ok,
                None,
                true,
                None,
                Vec::new(),
            )
        };

    let mut internal_relation_count = 0_i64;
    let mut external_valid_count = 0_i64;
    let mut missing_relation_count = 0_i64;
    for relation in &snapshot.knowledge_relations {
        let source = relation
            .get("source_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let target = relation
            .get("target_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let source_internal = point_set.contains(&source);
        let target_internal = point_set.contains(&target);
        if source_internal && target_internal {
            internal_relation_count += 1;
            continue;
        }
        let source_ok = source_internal || point_exists(conn, &source)?;
        let target_ok = target_internal || point_exists(conn, &target)?;
        if source_ok && target_ok {
            external_valid_count += 1;
        } else {
            missing_relation_count += 1;
        }
    }

    let tags_missing_count = if snapshot.note_tags.is_empty() {
        0
    } else {
        let tag_ids: Vec<String> = snapshot
            .note_tags
            .iter()
            .filter_map(|row| row.get("tag_id").and_then(Value::as_str).map(str::to_string))
            .collect();
        let placeholders = in_clause(tag_ids.len());
        let mut stmt = conn
            .prepare(&format!("SELECT id FROM tags WHERE id IN ({placeholders})"))
            .map_err(|e| db_error("统计标签存在性", e))?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map(params_from_iter(tag_ids.iter()), |row| row.get::<_, String>(0))
            .map_err(|e| db_error("统计标签存在性", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| db_error("统计标签存在性", e))?;
        snapshot
            .note_tags
            .iter()
            .filter(|row| {
                row.get("tag_id")
                    .and_then(Value::as_str)
                    .map(|tag_id| !existing.contains(tag_id))
                    .unwrap_or(true)
            })
            .count() as i64
    };

    let relation_total = snapshot.knowledge_relations.len() as i64;
    Ok(PreviewComputation {
        preview: TrashSubtreeRestorePreview {
            entity_type: snapshot.entity_type.clone(),
            root_id: snapshot.root_id.clone(),
            root_title: snapshot.root_title.clone(),
            course_exists: course_ok,
            original_parent_id,
            original_parent_exists: original_parent_ok,
            duplicate_titles,
            relation_total,
            internal_relation_count,
            external_valid_count,
            missing_relation_count,
            tags_missing_count,
            note_count: snapshot.notes.len() as i64,
            card_count: snapshot.review_cards.len() as i64,
        },
        target_parent_id,
    })
}

pub fn get_trash_subtree_restore_preview_at(
    conn: &Connection,
    batch_id: &str,
) -> Result<TrashSubtreeRestorePreview, String> {
    let row = load_trash_row(conn, batch_id)?
        .ok_or_else(|| "TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已被清理".to_string())?;
    let snapshot = parse_snapshot(&row)?;
    Ok(compute_preview(conn, &snapshot)?.preview)
}

pub fn list_trash_subtrees_at(
    conn: &Connection,
    now: DateTime<Utc>,
) -> Result<Vec<TrashSubtreeItem>, String> {
    let rows = {
        let mut stmt = conn
            .prepare(
                "SELECT id, entity_type, root_id, course_id, parent_id, root_title,
                        deleted_at, expire_at, format_version, snapshot_json
                 FROM trash_subtrees
                 ORDER BY deleted_at DESC, rowid DESC",
            )
            .map_err(|e| db_error("读取子树回收站", e))?;
        let mapped = stmt
            .query_map([], |row| {
                Ok(TrashSubtreeRow {
                    id: row.get(0)?,
                    entity_type: row.get(1)?,
                    root_id: row.get(2)?,
                    course_id: row.get(3)?,
                    parent_id: row.get(4)?,
                    root_title: row.get(5)?,
                    deleted_at: row.get(6)?,
                    expire_at: row.get(7)?,
                    format_version: row.get(8)?,
                    snapshot_json: row.get(9)?,
                })
            })
            .map_err(|e| db_error("读取子树回收站", e))?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取子树回收站", e))?
    };

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let snapshot = parse_snapshot(&row)?;
        let course_name = if let Some(course) = &snapshot.course {
            course
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else if let Some(course_id) = row.course_id.as_deref() {
            conn.query_row(
                "SELECT name FROM courses WHERE id = ?1",
                [course_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| db_error("读取课程名称", e))?
        } else {
            None
        };
        items.push(TrashSubtreeItem {
            batch_id: row.id,
            entity_type: row.entity_type,
            root_id: row.root_id,
            root_title: row.root_title,
            course_id: row.course_id,
            course_name,
            parent_id: row.parent_id,
            remaining_days: remaining_days(&row.expire_at, now),
            deleted_at: row.deleted_at,
            expire_at: row.expire_at,
            note_count: snapshot.notes.len() as i64,
            card_count: snapshot.review_cards.len() as i64,
            relation_count: snapshot.knowledge_relations.len() as i64,
        });
    }
    Ok(items)
}

fn json_to_sql(value: &Value) -> rusqlite::types::Value {
    match value {
        Value::Null => rusqlite::types::Value::Null,
        Value::Bool(flag) => rusqlite::types::Value::Integer(if *flag { 1 } else { 0 }),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                rusqlite::types::Value::Integer(integer)
            } else {
                rusqlite::types::Value::Real(number.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(text) => rusqlite::types::Value::Text(text.clone()),
        other => rusqlite::types::Value::Text(other.to_string()),
    }
}

fn insert_row(
    conn: &Connection,
    table: &str,
    row: &Map<String, Value>,
    overrides: &[(&str, Value)],
) -> Result<(), String> {
    let mut columns: Vec<String> = row.keys().cloned().collect();
    columns.sort();
    let mut values: Vec<rusqlite::types::Value> = columns
        .iter()
        .map(|column| {
            if let Some((_, value)) = overrides.iter().find(|(key, _)| key == column) {
                return json_to_sql(value);
            }
            json_to_sql(row.get(column).unwrap_or(&Value::Null))
        })
        .collect();
    // 覆盖列必须存在于行中，否则补列
    for (key, value) in overrides {
        if !columns.iter().any(|column| column == key) {
            columns.push((*key).to_string());
            values.push(json_to_sql(value));
        }
    }
    let placeholders = vec!["?"; columns.len()].join(", ");
    let sql = format!(
        "INSERT INTO {table} ({}) VALUES ({placeholders})",
        columns
            .iter()
            .map(|column| format!("\"{column}\""))
            .collect::<Vec<_>>()
            .join(", ")
    );
    conn.execute(&sql, params_from_iter(values.iter()))
        .map_err(|e| db_error("恢复子树数据", e))?;
    Ok(())
}

fn sort_points_parent_first(rows: &[Map<String, Value>]) -> Vec<Map<String, Value>> {
    let ids: std::collections::HashSet<String> = rows
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut remaining: Vec<&Map<String, Value>> = rows.iter().collect();
    let mut ordered: Vec<Map<String, Value>> = Vec::with_capacity(rows.len());
    let mut placed: std::collections::HashSet<String> = std::collections::HashSet::new();
    while !remaining.is_empty() {
        let mut progressed = false;
        let mut next_remaining = Vec::new();
        for row in remaining {
            let id = row
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let parent_id = row
                .get("parent_id")
                .and_then(Value::as_str)
                .map(str::to_string);
            let ready = match parent_id.as_deref() {
                None => true,
                Some(parent) => !ids.contains(parent) || placed.contains(parent),
            };
            if ready {
                placed.insert(id);
                ordered.push(row.clone());
                progressed = true;
            } else {
                next_remaining.push(row);
            }
        }
        if !progressed {
            // 数据异常（环）：保持剩余原始顺序，避免死循环
            ordered.extend(next_remaining.into_iter().cloned());
            break;
        }
        remaining = next_remaining;
    }
    ordered
}

fn existing_ids(conn: &Connection, table: &str, ids: &[String]) -> Result<Vec<String>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = in_clause(ids.len());
    let sql = format!("SELECT id FROM {table} WHERE id IN ({placeholders}) LIMIT 1");
    let found: Option<String> = conn
        .query_row(&sql, params_from_iter(ids.iter()), |row| row.get(0))
        .optional()
        .map_err(|e| db_error("检查恢复记录冲突", e))?;
    Ok(found.into_iter().collect())
}

fn row_id(row: &Map<String, Value>, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[derive(Debug)]
pub struct SubtreeRestoreOutcome {
    pub result: TrashSubtreeRestoreResult,
    pub course_id: Option<String>,
    pub point_ids: Vec<String>,
    pub note_ids: Vec<String>,
}

pub fn restore_trash_subtree_at(
    conn: &Connection,
    batch_id: &str,
    options: &TrashSubtreeRestoreOptions,
    now: DateTime<Utc>,
) -> Result<SubtreeRestoreOutcome, String> {
    let on_duplicate = options.on_duplicate_title.as_deref().unwrap_or("keep");
    if !matches!(on_duplicate, "keep" | "rename") {
        return Err("TRASH_RESTORE_CONFLICT: onDuplicateTitle 仅支持 keep 或 rename".into());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| db_error("开始恢复子树事务", e))?;
    let row = load_trash_row(&tx, batch_id)?
        .ok_or_else(|| "TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已被清理".to_string())?;
    if is_expired(&row, now) {
        return Err("TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已过期".into());
    }
    let snapshot = parse_snapshot(&row)?;
    let preview_calc = compute_preview(&tx, &snapshot)?;
    let point_ids = snapshot.point_ids();
    let point_set: std::collections::HashSet<String> = point_ids.iter().cloned().collect();
    let course_id = snapshot.course_id.clone().unwrap_or_default();

    let target_parent_id = if snapshot.entity_type == "knowledge_point" {
        if !preview_calc.preview.course_exists {
            return Err("TRASH_RESTORE_CONFLICT: 原课程已不存在，无法恢复该知识点".into());
        }
        match &options.parent_id {
            ParentIdChoice::Unset => {
                if preview_calc.preview.original_parent_exists {
                    preview_calc.preview.original_parent_id.clone()
                } else {
                    return Err(
                        "TRASH_RESTORE_CONFLICT: 原父节点已不存在，请选择新的父节点或恢复为根节点"
                            .into(),
                    );
                }
            }
            ParentIdChoice::Root => None,
            ParentIdChoice::Existing(parent_id) => {
                if point_set.contains(parent_id) {
                    return Err(
                        "TRASH_RESTORE_CONFLICT: 不能将恢复的知识点挂入本次恢复的子树内".into(),
                    );
                }
                if !point_exists(&tx, parent_id)? {
                    return Err("TRASH_RESTORE_CONFLICT: 指定的父知识点不存在".into());
                }
                let parent_course: String = tx
                    .query_row(
                        "SELECT course_id FROM knowledge_points WHERE id = ?1",
                        [parent_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| db_error("读取父知识点", e))?;
                if parent_course != course_id {
                    return Err(
                        "TRASH_RESTORE_CONFLICT: 父知识点不属于原课程，无法恢复".into(),
                    );
                }
                Some(parent_id.clone())
            }
        }
    } else {
        None
    };

    let duplicate_root = if snapshot.entity_type == "knowledge_point" {
        !duplicate_root_titles(
            &tx,
            &course_id,
            target_parent_id.as_deref(),
            &snapshot.root_title,
        )?
        .is_empty()
    } else {
        false
    };
    let mut root_title = snapshot.root_title.clone();
    let mut renamed_root = false;
    if duplicate_root && on_duplicate == "rename" {
        let mut suffix = 1_usize;
        loop {
            let candidate = if suffix == 1 {
                format!("{root_title}（已恢复）")
            } else {
                format!("{root_title}（已恢复 {suffix}）")
            };
            let taken = duplicate_root_titles(
                &tx,
                &course_id,
                target_parent_id.as_deref(),
                &candidate,
            )?
            .len()
                > 0;
            if !taken {
                root_title = candidate;
                renamed_root = true;
                break;
            }
            suffix += 1;
        }
    }

    if snapshot.entity_type == "course" {
        if let Some(course_row) = &snapshot.course {
            let id = row_id(course_row, "id").unwrap_or_default();
            if !existing_ids(&tx, "courses", &[id])?.is_empty() {
                return Err("TRASH_RESTORE_CONFLICT: 待恢复的课程已存在".into());
            }
        }
    }
    if !existing_ids(&tx, "knowledge_points", &point_ids)?.is_empty() {
        return Err("TRASH_RESTORE_CONFLICT: 待恢复的知识点记录已存在".into());
    }
    let note_ids = snapshot.note_ids();
    if !existing_ids(&tx, "notes", &note_ids)?.is_empty() {
        return Err("TRASH_RESTORE_CONFLICT: 待恢复的笔记记录已存在".into());
    }
    let card_ids: Vec<String> = snapshot
        .review_cards
        .iter()
        .filter_map(|row| row_id(row, "id"))
        .collect();
    if !existing_ids(&tx, "review_cards", &card_ids)?.is_empty() {
        return Err("TRASH_RESTORE_CONFLICT: 待恢复的卡片记录已存在".into());
    }
    let relation_ids: Vec<String> = snapshot
        .knowledge_relations
        .iter()
        .filter_map(|row| row_id(row, "id"))
        .collect();
    if !existing_ids(&tx, "knowledge_relations", &relation_ids)?.is_empty() {
        return Err("TRASH_RESTORE_CONFLICT: 待恢复的关联记录已存在".into());
    }

    let mut restored_points = 0_i64;
    let mut restored_notes = 0_i64;
    let mut restored_cards = 0_i64;
    let mut restored_relations = 0_i64;
    let mut skipped_relations = 0_i64;

    if snapshot.entity_type == "course"
        && let Some(course_row) = &snapshot.course
    {
        insert_row(&tx, "courses", course_row, &[])?;
        tx.execute("UPDATE materials SET course_id=?1,batch_id=NULL WHERE batch_id=?2",params![course_id,batch_id])
            .map_err(|e| db_error("恢复课程资料",e))?;
    }

    let ordered_points = sort_points_parent_first(&snapshot.knowledge_points);
    for point in &ordered_points {
        let point_id = row_id(point, "id").unwrap_or_default();
        let mut overrides: Vec<(&str, Value)> = Vec::new();
        if point_id == snapshot.root_id && snapshot.entity_type == "knowledge_point" {
            overrides.push((
                "parent_id",
                target_parent_id
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            ));
            if renamed_root {
                overrides.push(("title", Value::String(root_title.clone())));
            }
        }
        insert_row(&tx, "knowledge_points", point, &overrides)?;
        restored_points += 1;
    }

    let existing_tags: std::collections::HashSet<String> = {
        let mut set = std::collections::HashSet::new();
        let mut stmt = tx
            .prepare("SELECT id FROM tags")
            .map_err(|e| db_error("读取标签", e))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| db_error("读取标签", e))?;
        for row in rows {
            set.insert(row.map_err(|e| db_error("读取标签", e))?);
        }
        set
    };

    for note in &snapshot.notes {
        insert_row(&tx, "notes", note, &[])?;
        restored_notes += 1;
    }
    for version in &snapshot.note_versions {
        insert_row(&tx, "note_versions", version, &[])?;
    }
    for trash_mark in &snapshot.note_trash {
        insert_row(&tx, "note_trash", trash_mark, &[])?;
    }
    for tag_link in &snapshot.note_tags {
        let Some(tag_id) = row_id(tag_link, "tag_id") else {
            continue;
        };
        if existing_tags.contains(&tag_id) && row_id(tag_link, "note_id").is_some() {
            insert_row(&tx, "note_tags", tag_link, &[])?;
        }
    }
    for card in &snapshot.review_cards {
        insert_row(&tx, "review_cards", card, &[])?;
        restored_cards += 1;
    }
    for state in &snapshot.review_states {
        insert_row(&tx, "review_states", state, &[])?;
    }
    for log in &snapshot.review_logs {
        insert_row(&tx, "review_logs", log, &[])?;
    }

    for relation in &snapshot.knowledge_relations {
        let source = row_id(relation, "source_id").unwrap_or_default();
        let target = row_id(relation, "target_id").unwrap_or_default();
        if point_exists(&tx, &source)? && point_exists(&tx, &target)? {
            insert_row(&tx, "knowledge_relations", relation, &[])?;
            restored_relations += 1;
        } else {
            skipped_relations += 1;
        }
    }

    // 仅重建仍然有效的资料关联：资料与知识点都仍存在、处于活动状态且属于同一课程
    for link in &snapshot.material_links {
        let material_id = row_id(link, "material_id").unwrap_or_default();
        let point_id = row_id(link, "knowledge_point_id").unwrap_or_default();
        let material_course: Option<Option<String>> = tx
            .query_row(
                "SELECT course_id FROM materials WHERE id = ?1",
                [&material_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| db_error("读取资料", e))?;
        let point_course: Option<String> = tx
            .query_row(
                "SELECT course_id FROM knowledge_points WHERE id = ?1",
                [&point_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| db_error("读取知识点", e))?;
        let (Some(Some(material_course)), Some(point_course)) = (material_course, point_course)
        else {
            continue;
        };
        if material_course != point_course {
            continue;
        }
        let locator = link.get("locator").and_then(Value::as_str);
        let end_locator = link.get("end_locator").and_then(Value::as_str);
        if locator.is_some() != end_locator.is_some() {
            continue;
        }
        let created_at = link
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        tx.execute(
            "INSERT OR IGNORE INTO material_knowledge_points
                 (material_id,knowledge_point_id,locator,end_locator,created_at)
             VALUES(?1,?2,?3,?4,?5)",
            params![material_id, point_id, locator, end_locator, created_at],
        )
        .map_err(|e| db_error("恢复资料关联", e))?;
    }
    for row in &snapshot.material_excerpt_kps {
        let Some(excerpt_id) = row_id(row, "id") else {
            continue;
        };
        let Some(point_id) = row_id(row, "knowledge_point_id") else {
            continue;
        };
        let Some(point_course) = tx
            .query_row(
                "SELECT course_id FROM knowledge_points WHERE id = ?1",
                [&point_id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| db_error("读取知识点", e))?
        else {
            continue;
        };
        let excerpt_material_course: Option<Option<String>> = tx
            .query_row(
                "SELECT m.course_id FROM material_excerpts e
                 JOIN materials m ON m.id = e.material_id
                 WHERE e.id = ?1 AND e.knowledge_point_id IS NULL",
                [&excerpt_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| db_error("读取摘录", e))?;
        if let Some(Some(material_course)) = excerpt_material_course
            && material_course == point_course
        {
            tx.execute(
                "UPDATE material_excerpts SET knowledge_point_id = ?2
                 WHERE id = ?1 AND knowledge_point_id IS NULL",
                params![excerpt_id, point_id],
            )
            .map_err(|e| db_error("恢复摘录知识点关联", e))?;
        }
    }

    tx.execute("DELETE FROM trash_subtrees WHERE id = ?1", [batch_id])
        .map_err(|e| db_error("删除子树快照", e))?;
    tx.commit()
        .map_err(|e| db_error("提交恢复子树事务", e))?;

    let restored_course_id = if snapshot.entity_type == "course" {
        snapshot.course.as_ref().and_then(|row| row_id(row, "id"))
    } else {
        snapshot.course_id.clone()
    };
    Ok(SubtreeRestoreOutcome {
        result: TrashSubtreeRestoreResult {
            restored_points,
            restored_notes,
            restored_cards,
            restored_relations,
            skipped_relations,
            renamed_root,
            root_id: snapshot.root_id.clone(),
        },
        course_id: restored_course_id,
        point_ids,
        note_ids,
    })
}

pub fn purge_trash_subtree_at(conn: &Connection, batch_id: &str) -> Result<(), String> {
    let deleted = conn
        .execute("DELETE FROM trash_subtrees WHERE id = ?1", [batch_id])
        .map_err(|e| db_error("彻底删除子树快照", e))?;
    if deleted == 0 {
        return Err("TRASH_ITEM_NOT_FOUND: 回收站条目不存在或已被清理".into());
    }
    Ok(())
}

pub fn purge_expired_subtrees(conn: &Connection, now: DateTime<Utc>) -> Result<i64, String> {
    let rows = {
        let mut stmt = conn
            .prepare("SELECT id, expire_at FROM trash_subtrees")
            .map_err(|e| db_error("读取子树快照", e))?;
        let mapped = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| db_error("读取子树快照", e))?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取子树快照", e))?
    };
    let mut removed = 0_i64;
    for (id, expire_at) in rows {
        if parse_utc(&expire_at)
            .map(|expire| expire <= now)
            .unwrap_or(true)
        {
            removed += conn
                .execute("DELETE FROM trash_subtrees WHERE id = ?1", [&id])
                .map_err(|e| db_error("清理过期子树快照", e))?
                as i64;
        }
    }
    Ok(removed)
}
