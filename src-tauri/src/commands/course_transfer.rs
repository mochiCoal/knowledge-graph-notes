//! 课程包导出与导入
//!
//! 完整课程包与 JSON 课程包均携带当前课程的笔记图片。
//! 课程信息、知识点层级、笔记正文与标签、课程内知识点关联，
//! 以及关联实际用到的关联类型定义。
//!
//! 导入时统一重新生成 UUID，并按名称复用已存在的标签与关联类型，
//! 因此课程包可以在不同数据库之间来回迁移；同名课程会自动重命名。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::db::{db_error, get_connection};
use crate::models::course_transfer::{
    COURSE_PACKAGE_FORMAT, COURSE_PACKAGE_VERSION, CourseExportResult, CourseImportResult,
    CoursePackage, PackageCourse, PackageKnowledgePoint, PackageNote, PackageRelation,
    PackageRelationType,
};
use crate::rag::hooks;
use crate::rag::indexer::IndexService;

/// 课程名称上限，与 create_course 的校验保持一致
const COURSE_NAME_LIMIT: usize = 60;

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 时间等字段为空时回退到当前时间，避免脏数据破坏排序
fn or_now(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// 没有扩展名时补上 `.json`；用户显式填写的其它扩展名保持原样
fn ensure_json_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("json")
    } else {
        path
    }
}

/// 读取课程及其下全部内容，组装成课程包
pub(crate) fn load_package(conn: &Connection, course_id: &str) -> Result<CoursePackage, String> {
    let course = conn
        .query_row(
            "SELECT name, description, created_at, updated_at FROM courses WHERE id = ?1",
            [course_id],
            |row| {
                Ok(PackageCourse {
                    name: row.get(0)?,
                    description: row.get(1)?,
                    created_at: row.get(2)?,
                    updated_at: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(|e| db_error("读取课程", e))?
        .ok_or_else(|| "课程不存在或已被删除".to_string())?;

    let knowledge_points = {
        let mut stmt = conn
            .prepare(
                "SELECT id, parent_id, title, description, created_at, updated_at
                   FROM knowledge_points
                  WHERE course_id = ?1
                  ORDER BY created_at ASC, id ASC",
            )
            .map_err(|e| db_error("读取课程知识点", e))?;

        stmt.query_map([course_id], |row: &Row<'_>| {
            Ok(PackageKnowledgePoint {
                id: row.get(0)?,
                parent_id: row.get(1)?,
                title: row.get(2)?,
                description: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })
        .map_err(|e| db_error("读取课程知识点", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| db_error("读取课程知识点", e))?
    };

    let mut notes = {
        let mut stmt = conn
            .prepare(
                "SELECT n.id, n.knowledge_point_id, n.title, n.content, n.created_at, n.updated_at
                   FROM notes n
                   JOIN knowledge_points kp ON n.knowledge_point_id = kp.id
                  WHERE kp.course_id = ?1
                    AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
                  ORDER BY n.created_at ASC, n.id ASC",
            )
            .map_err(|e| db_error("读取课程笔记", e))?;

        stmt.query_map([course_id], |row: &Row<'_>| {
            Ok(PackageNote {
                id: row.get(0)?,
                knowledge_point_id: row.get(1)?,
                title: row.get(2)?,
                content: row.get(3)?,
                tags: Vec::new(),
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })
        .map_err(|e| db_error("读取课程笔记", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| db_error("读取课程笔记", e))?
    };

    // 一次性收集课程内所有笔记的标签，再回填到笔记上
    let mut tags_by_note: HashMap<String, Vec<String>> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT nt.note_id, t.name
                   FROM note_tags nt
                   JOIN tags t ON nt.tag_id = t.id
                   JOIN notes n ON nt.note_id = n.id
                   JOIN knowledge_points kp ON n.knowledge_point_id = kp.id
                  WHERE kp.course_id = ?1
                    AND NOT EXISTS (SELECT 1 FROM note_trash tr WHERE tr.note_id = n.id)
                  ORDER BY t.name ASC",
            )
            .map_err(|e| db_error("读取课程标签", e))?;

        let rows = stmt
            .query_map([course_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| db_error("读取课程标签", e))?;

        for row in rows {
            let (note_id, tag_name) = row.map_err(|e| db_error("读取课程标签", e))?;
            tags_by_note.entry(note_id).or_default().push(tag_name);
        }
    }

    for note in &mut notes {
        if let Some(tags) = tags_by_note.remove(&note.id) {
            note.tags = tags;
        }
    }

    // 只导出两端都在本课程内的关联，避免导入到其它数据库后出现悬空端点
    let relations = {
        let mut stmt = conn
            .prepare(
                "SELECT kr.source_id, kr.target_id, kr.relation_type, kr.description, kr.created_at
                   FROM knowledge_relations kr
                   JOIN knowledge_points source ON kr.source_id = source.id
                   JOIN knowledge_points target ON kr.target_id = target.id
                  WHERE source.course_id = ?1 AND target.course_id = ?1
                  ORDER BY kr.created_at ASC, kr.id ASC",
            )
            .map_err(|e| db_error("读取课程关联", e))?;

        stmt.query_map([course_id], |row| {
            Ok(PackageRelation {
                source_id: row.get(0)?,
                target_id: row.get(1)?,
                relation_type: row.get(2)?,
                description: row.get(3)?,
                created_at: row.get(4)?,
            })
        })
        .map_err(|e| db_error("读取课程关联", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| db_error("读取课程关联", e))?
    };

    // 随包带上用到的关联类型定义（内置类型通常已存在，自定义类型会被补齐）
    let used_types: HashSet<&str> = relations
        .iter()
        .map(|relation| relation.relation_type.as_str())
        .collect();
    let relation_types = {
        let mut stmt = conn
            .prepare(
                "SELECT id, label, color, directed, description, sort_order
                   FROM relation_types",
            )
            .map_err(|e| db_error("读取关联类型", e))?;

        stmt.query_map([], |row: &Row<'_>| {
            Ok(PackageRelationType {
                id: row.get(0)?,
                label: row.get(1)?,
                color: row.get(2)?,
                directed: row.get::<_, i64>(3)? != 0,
                description: row.get(4)?,
                sort_order: row.get(5)?,
            })
        })
        .map_err(|e| db_error("读取关联类型", e))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| db_error("读取关联类型", e))?
        .into_iter()
        .filter(|relation_type| used_types.contains(relation_type.id.as_str()))
        .collect()
    };

    Ok(CoursePackage {
        format: COURSE_PACKAGE_FORMAT.to_string(),
        // 不带图片时仍可用旧版应用导入。
        version: if crate::note_images::course_names(&notes).is_empty() {
            1
        } else {
            COURSE_PACKAGE_VERSION
        },
        exported_at: now(),
        course,
        knowledge_points,
        notes,
        note_images: Default::default(),
        relations,
        relation_types,
        material_links: Vec::new(),
        material_tags: Vec::new(),
        material_excerpts: Vec::new(),
    })
}

/// 校验课程包结构；拒绝其它应用的 JSON 或引用不完整的包
fn validate_package(package: &CoursePackage) -> Result<(), String> {
    if package.format != COURSE_PACKAGE_FORMAT {
        return Err("所选文件不是本应用的课程包".into());
    }
    if package.version > COURSE_PACKAGE_VERSION {
        return Err("课程包版本高于当前应用支持的版本，请升级应用后再导入".into());
    }

    let name = package.course.name.trim();
    if name.is_empty() {
        return Err("课程包缺少课程名称".into());
    }
    if name.chars().count() > COURSE_NAME_LIMIT {
        return Err("课程包中的课程名称过长（最多 60 个字符）".into());
    }

    let mut point_ids: HashSet<&str> = HashSet::new();
    for point in &package.knowledge_points {
        if point.id.trim().is_empty() {
            return Err("课程包中的知识点缺少标识".into());
        }
        if point.title.trim().is_empty() {
            return Err("课程包中存在没有标题的知识点".into());
        }
        if !point_ids.insert(point.id.as_str()) {
            return Err("课程包中存在重复的知识点标识".into());
        }
    }

    for note in &package.notes {
        if !point_ids.contains(note.knowledge_point_id.as_str()) {
            return Err("课程包中的笔记指向了不存在的知识点".into());
        }
        if note.title.trim().is_empty() {
            return Err("课程包中存在没有标题的笔记".into());
        }
    }

    for relation in &package.relations {
        if !point_ids.contains(relation.source_id.as_str())
            || !point_ids.contains(relation.target_id.as_str())
        {
            return Err("课程包中的知识点关联指向了不存在的知识点".into());
        }
        if relation.source_id == relation.target_id {
            return Err("课程包中存在指向自身的知识点关联".into());
        }
    }

    let mut link_keys: HashSet<(&str, &str)> = HashSet::new();
    for link in &package.material_links {
        if link.material_id.trim().is_empty() {
            return Err("课程包中的资料关联缺少资料标识".into());
        }
        if !point_ids.contains(link.knowledge_point_id.as_str()) {
            return Err("课程包中的资料关联指向了不存在的知识点".into());
        }
        if link.locator.is_some() != link.end_locator.is_some() {
            return Err("课程包中的资料关联起止范围不完整".into());
        }
        if !link_keys.insert((link.material_id.as_str(), link.knowledge_point_id.as_str())) {
            return Err("课程包中存在重复的资料关联".into());
        }
    }
    for tag in &package.material_tags {
        if tag.material_id.trim().is_empty() {
            return Err("课程包中的资料标签缺少资料标识".into());
        }
        crate::commands::tag::validate_tag_name(&tag.tag)?;
    }
    for excerpt in &package.material_excerpts {
        if excerpt.material_id.trim().is_empty() {
            return Err("课程包中的摘录缺少资料标识".into());
        }
        if excerpt.locator.trim().is_empty() || excerpt.quote.trim().is_empty() {
            return Err("课程包中的摘录缺少定位或内容".into());
        }
        if let Some(point_id) = &excerpt.knowledge_point_id
            && !point_ids.contains(point_id.as_str())
        {
            return Err("课程包中的摘录指向了不存在的知识点".into());
        }
    }

    Ok(())
}

fn validate_material_refs(
    package: &CoursePackage,
    material_ids: &HashSet<String>,
) -> Result<(), String> {
    for link in &package.material_links {
        if !material_ids.contains(&link.material_id) {
            return Err("课程包中的资料关联指向了不存在的资料".into());
        }
    }
    for tag in &package.material_tags {
        if !material_ids.contains(&tag.material_id) {
            return Err("课程包中的资料标签指向了不存在的资料".into());
        }
    }
    for excerpt in &package.material_excerpts {
        if !material_ids.contains(&excerpt.material_id) {
            return Err("课程包中的摘录指向了不存在的资料".into());
        }
    }
    Ok(())
}

/// 把课程包写入用户选择的路径
fn write_package(package: &CoursePackage, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        return Err("目标文件夹不存在，请重新选择保存位置".into());
    }

    let json = serde_json::to_string_pretty(package)
        .map_err(|e| format!("生成课程包失败：{e}"))?;
    fs::write(path, json).map_err(|e| format!("写入课程包失败：{e}"))
}

/// 读取并校验用户选择的课程包文件
fn read_package(path: &Path) -> Result<CoursePackage, String> {
    let metadata = fs::metadata(path).map_err(|e| format!("读取课程包失败：{e}"))?;
    if !metadata.is_file() {
        return Err("请选择一个课程包文件".into());
    }
    if metadata.len() == 0 {
        return Err("课程包为空，无法导入".into());
    }

    let text = fs::read_to_string(path).map_err(|e| format!("读取课程包失败：{e}"))?;
    let package: CoursePackage =
        serde_json::from_str(&text).map_err(|e| format!("解析课程包失败：{e}"))?;

    validate_package(&package)?;

    Ok(package)
}

fn course_name_exists(conn: &Connection, name: &str) -> Result<bool, String> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM courses WHERE name = ?1 COLLATE NOCASE",
            [name],
            |row| row.get(0),
        )
        .map_err(|e| db_error("校验课程名称", e))?;

    Ok(count > 0)
}

/// 在长度上限内追加后缀，避免重命名后超出课程名称限制
fn append_suffix(base: &str, suffix: &str) -> String {
    let max_base = COURSE_NAME_LIMIT.saturating_sub(suffix.chars().count());
    let mut name: String = base.chars().take(max_base).collect();
    name.push_str(suffix);
    name
}

/// 生成可用的课程名称：同名时依次尝试「课程名（导入）」「课程名（导入 2）」…
fn unique_course_name(conn: &Connection, base: &str) -> Result<(String, bool), String> {
    if !course_name_exists(conn, base)? {
        return Ok((base.to_string(), false));
    }

    for index in 1..=999 {
        let suffix = if index == 1 {
            "（导入）".to_string()
        } else {
            format!("（导入 {index}）")
        };
        let candidate = append_suffix(base, &suffix);

        if !course_name_exists(conn, &candidate)? {
            return Ok((candidate, true));
        }
    }

    Err("同名课程过多，无法自动命名，请先整理现有课程".into())
}

/// 按名称查找标签，不存在时创建；返回标签 ID
fn resolve_tag(conn: &Connection, name: &str) -> Result<String, String> {
    let existing: Option<String> = conn
        .query_row("SELECT id FROM tags WHERE name = ?1", [name], |row| row.get(0))
        .optional()
        .map_err(|e| db_error("读取标签", e))?;

    if let Some(id) = existing {
        return Ok(id);
    }

    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO tags (id, name) VALUES (?1, ?2)",
        params![id, name],
    )
    .map_err(|e| db_error("创建标签", e))?;

    Ok(id)
}

/// 在一个事务内写入课程包，任何一步失败都会整体回滚
fn import_package(conn: &mut Connection, package: CoursePackage) -> Result<CourseImportResult, String> {
    if !package.material_links.is_empty()
        || !package.material_tags.is_empty()
        || !package.material_excerpts.is_empty()
    {
        return Err("纯结构课程包不含资料关联、标签或摘录，请使用完整课程包导入".into());
    }
    import_full(conn, package, None)
}

pub(crate) fn import_full(conn: &mut Connection, mut package: CoursePackage, files: Option<(Vec<crate::materials::Item>,Connection)>) -> Result<CourseImportResult,String> {
    let now_at = chrono::Utc::now();
    let timestamp = now_at.to_rfc3339();
    let tx = conn
        .transaction()
        .map_err(|e| db_error("开始导入事务", e))?;

    let base_name = package.course.name.trim();
    let (course_name, renamed) = unique_course_name(&tx, base_name)?;
    let course_id = Uuid::new_v4().to_string();

    tx.execute(
        "INSERT INTO courses (id, name, description, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            course_id,
            course_name,
            package.course.description.trim(),
            or_now(&package.course.created_at, &timestamp),
            or_now(&package.course.updated_at, &timestamp),
        ],
    )
    .map_err(|e| db_error("写入课程", e))?;

    // 旧知识点 ID → 新 UUID；先全部插入再回填 parent_id，避免依赖包内顺序
    let mut point_ids: HashMap<String, String> = HashMap::new();
    for point in &package.knowledge_points {
        point_ids.insert(point.id.clone(), Uuid::new_v4().to_string());
    }

    for point in &package.knowledge_points {
        tx.execute(
            "INSERT INTO knowledge_points
                 (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6)",
            params![
                point_ids[&point.id],
                course_id,
                point.title.trim(),
                point.description.trim(),
                or_now(&point.created_at, &timestamp),
                or_now(&point.updated_at, &timestamp),
            ],
        )
        .map_err(|e| db_error("写入知识点", e))?;
    }

    for point in &package.knowledge_points {
        let Some(parent_id) = point
            .parent_id
            .as_ref()
            .and_then(|parent| point_ids.get(parent))
        else {
            continue;
        };

        tx.execute(
            "UPDATE knowledge_points SET parent_id = ?1 WHERE id = ?2",
            params![parent_id, point_ids[&point.id]],
        )
        .map_err(|e| db_error("建立知识点层级", e))?;
    }

    let archive = if let Some((items, source)) = files {
        crate::materials::attach_course(&tx, &mut package, &course_id, &source, items, &point_ids)?;
        Some(source)
    } else {
        None
    };
    let mut note_count = 0_i64;
    let mut tag_names: HashSet<String> = HashSet::new();

    for note in &package.notes {
        let note_id = Uuid::new_v4().to_string();

        tx.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                note_id,
                point_ids[&note.knowledge_point_id],
                note.title.trim(),
                note.content,
                or_now(&note.created_at, &timestamp),
                or_now(&note.updated_at, &timestamp),
            ],
        )
        .map_err(|e| db_error("写入笔记", e))?;

        note_count += 1;
        crate::review::sync::sync_note_cards(&tx, &note_id, note.content.as_str(), now_at)?;

        for tag_name in &note.tags {
            let tag_name = tag_name.trim();
            if tag_name.is_empty() {
                continue;
            }

            tag_names.insert(tag_name.to_string());
            let tag_id = resolve_tag(&tx, tag_name)?;
            tx.execute(
                "INSERT OR IGNORE INTO note_tags (note_id, tag_id) VALUES (?1, ?2)",
                params![note_id, tag_id],
            )
            .map_err(|e| db_error("关联笔记标签", e))?;
        }
    }

    // 先补齐课程包携带的关联类型，再写入关联
    for relation_type in &package.relation_types {
        tx.execute(
            "INSERT OR IGNORE INTO relation_types
                 (id, label, color, directed, description, is_builtin, sort_order, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
            params![
                relation_type.id,
                relation_type.label,
                relation_type.color,
                i64::from(relation_type.directed),
                relation_type.description,
                relation_type.sort_order,
                timestamp,
            ],
        )
        .map_err(|e| db_error("写入关联类型", e))?;
    }

    let mut relation_count = 0_i64;
    for relation in &package.relations {
        let type_exists: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM relation_types WHERE id = ?1",
                [&relation.relation_type],
                |row| row.get(0),
            )
            .map_err(|e| db_error("校验关联类型", e))?;

        // 未知类型回退为「相关知识」，避免个别脏数据阻断整个导入
        let relation_type = if type_exists > 0 {
            relation.relation_type.clone()
        } else {
            "related".to_string()
        };

        let changed = tx
            .execute(
                "INSERT OR IGNORE INTO knowledge_relations
                     (id, source_id, target_id, relation_type, description, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Uuid::new_v4().to_string(),
                    point_ids[&relation.source_id],
                    point_ids[&relation.target_id],
                    relation_type,
                    relation.description.trim(),
                    or_now(&relation.created_at, &timestamp),
                ],
            )
            .map_err(|e| db_error("写入知识点关联", e))?;

        relation_count += changed as i64;
    }

    crate::note_images::restore_course(&tx, &package, archive.as_ref())?;
    tx.commit().map_err(|e| db_error("提交导入事务", e))?;

    Ok(CourseImportResult {
        course_id,
        course_name,
        renamed,
        knowledge_point_count: package.knowledge_points.len() as i64,
        note_count,
        relation_count,
        tag_count: tag_names.len() as i64,
    })
}

/// 将课程内容与笔记图片导出为完整课程包或 JSON 文件。
#[tauri::command]
pub fn export_course_package(
    app: AppHandle,
    course_id: String,
    destination: String,
) -> Result<CourseExportResult, String> {
    let destination = destination.trim();
    if destination.is_empty() {
        return Err("请选择课程包的保存位置".into());
    }

    let conn = get_connection(&app)?;
    let mut package = load_package(&conn, &course_id)?;
    let path = ensure_json_extension(PathBuf::from(destination));

    if path.extension().is_some_and(|x|x.eq_ignore_ascii_case("kgn")) {
        crate::materials::write_course(&conn, &course_id, &package, &path)?;
    } else {
        crate::note_images::embed_json(&conn, &mut package)?;
        write_package(&package, &path)?;
    }

    let tag_count = package
        .notes
        .iter()
        .flat_map(|note| note.tags.iter())
        .collect::<HashSet<_>>()
        .len() as i64;

    Ok(CourseExportResult {
        path: path.to_string_lossy().into_owned(),
        course_name: package.course.name.clone(),
        knowledge_point_count: package.knowledge_points.len() as i64,
        note_count: package.notes.len() as i64,
        relation_count: package.relations.len() as i64,
        tag_count,
    })
}

/// 从完整课程包或 JSON 课程包导入课程，同名课程自动重命名。
#[tauri::command]
pub fn import_course_package(app: AppHandle, source: String) -> Result<CourseImportResult, String> {
    let source = source.trim();
    if source.is_empty() {
        return Err("请选择要导入的课程包".into());
    }

    let mut conn = get_connection(&app)?;
    if Path::new(source).extension().is_some_and(|x|x.eq_ignore_ascii_case("kgn")) {
        let (package,items,archive) = crate::materials::read_course(Path::new(source))?;
        validate_package(&package)?;
        let material_ids = crate::materials::item_ids(&items);
        validate_material_refs(&package, &material_ids)?;
        let guard = crate::materials::FILES.lock().map_err(|e|e.to_string())?;
        let result=import_full(&mut conn,package,Some((items,archive)))?;
        drop(guard);
        let service=app.try_state::<IndexService>();
        let _=hooks::on_course_imported(&conn, service.as_deref());
        return Ok(result)
    }
    let package = read_package(Path::new(source))?;
    let service = app
        .try_state::<IndexService>()
        .map(|state| state.inner().clone());
    import_package_with_hooks(&mut conn, package, service.as_ref())
}

pub(crate) fn import_package_with_hooks(
    conn: &mut Connection,
    package: CoursePackage,
    service: Option<&IndexService>,
) -> Result<CourseImportResult, String> {
    let result = import_package(conn, package)?;
    if let Err(error) = hooks::on_course_imported(conn, service) {
        eprintln!("索引钩子（导入课程包）失败：{error}");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_connection() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行数据库迁移失败");
        conn
    }

    fn seed_course(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '课程描述', '2026-01-01T00:00:00Z', '2026-01-02T00:00:00Z');

            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                   ('kp2', 'c1', 'kp1', '链表', '链表说明', '2026-01-01T01:00:00Z', '2026-01-01T01:00:00Z');

            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '线性表', '正文 A', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                   ('n2', 'kp2', '链表操作', '正文 B', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO tags (id, name) VALUES ('t1', '算法');
            INSERT INTO note_tags (note_id, tag_id) VALUES ('n2', 't1');

            INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
            VALUES ('r1', 'kp1', 'kp2', 'contains', '包含', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    fn count_rows(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
            .expect("统计数据失败")
    }

    #[test]
    fn note_images_round_trip_in_both_package_formats_and_sync_cards() {
        let source = tempfile::tempdir().unwrap();
        let db = source.path().join("notes.db");
        crate::db::initialize_database_at(&db).unwrap();
        let conn = crate::db::open_connection(&db).unwrap();
        seed_course(&conn);
        let png = include_bytes!("../../icons/32x32.png");
        let link = crate::note_images::test_image(&db, png);
        let other = crate::note_images::test_image(&db, include_bytes!("../../icons/128x128.png"));
        let content = format!("![题图]({link}) :: $x^2$ ![答案]({link}) #card");
        conn.execute("UPDATE notes SET content=?1 WHERE id='n1'", [&content]).unwrap();
        conn.execute("UPDATE notes SET content=?1 WHERE id='n2'", [format!("~~~\n![无关]({other})\n~~~")]).unwrap();
        let mut package = load_package(&conn, "c1").unwrap();
        assert_eq!(package.version, 2);
        let full = source.path().join("课程.kgn");
        crate::materials::write_course(&conn, "c1", &package, &full).unwrap();
        let json = source.path().join("课程.json");
        crate::note_images::embed_json(&conn, &mut package).unwrap();
        assert_eq!(package.note_images.len(), 1);
        write_package(&package, &json).unwrap();
        drop(conn);
        fs::remove_file(source.path().join(&link)).unwrap();

        for is_full in [true, false] {
            let target = tempfile::tempdir().unwrap();
            let dest = target.path().join("target.db");
            crate::db::initialize_database_at(&dest).unwrap();
            let mut conn = crate::db::open_connection(&dest).unwrap();
            for _ in 0..2 {
                if is_full {
                    let (pkg, items, archive) = crate::materials::read_course(&full).unwrap();
                    validate_package(&pkg).unwrap();
                    import_full(&mut conn, pkg, Some((items, archive))).unwrap();
                } else {
                    import_package(&mut conn, read_package(&json).unwrap()).unwrap();
                }
            }
            assert_eq!(fs::read(target.path().join(&link)).unwrap(), png);
            assert_eq!(fs::read_dir(target.path().join("attachments")).unwrap().count(), 1);
            assert!(!target.path().join(&other).exists());
            assert_eq!(count_rows(&conn, "courses"), 2);
            assert_eq!(count_rows(&conn, "review_cards"), 2);
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM review_cards WHERE instr(front_md, ?1)>0 AND instr(back_md, ?1)>0",
                [&link], |row| row.get(0),
            ).unwrap();
            assert_eq!(count, 2);
        }
    }

    #[test]
    fn note_images_invalid_or_missing_attachments_roll_back_course() {
        let src = tempfile::tempdir().unwrap();
        let db = src.path().join("source.db");
        crate::db::initialize_database_at(&db).unwrap();
        let conn = crate::db::open_connection(&db).unwrap();
        seed_course(&conn);
        let link = crate::note_images::test_image(&db, include_bytes!("../../icons/32x32.png"));
        let link2 = crate::note_images::test_image(&db, include_bytes!("../../icons/128x128.png"));
        conn.execute("UPDATE notes SET content=?1", [format!("![1]({link}) ![2]({link2})")]).unwrap();
        let mut package = load_package(&conn, "c1").unwrap();
        let file = src.path().join("bad.kgn");
        crate::materials::write_course(&conn, "c1", &package, &file).unwrap();
        Connection::open(&file).unwrap().execute(
            "DELETE FROM note_images_v1 WHERE name=(SELECT max(name) FROM note_images_v1)", [],
        ).unwrap();
        let dst = tempfile::tempdir().unwrap();
        let target = dst.path().join("dest.db");
        crate::db::initialize_database_at(&target).unwrap();
        let mut dest = crate::db::open_connection(&target).unwrap();
        let (pkg, items, archive) = crate::materials::read_course(&file).unwrap();
        assert!(import_full(&mut dest, pkg, Some((items, archive))).is_err());
        crate::note_images::embed_json(&conn, &mut package).unwrap();
        *package.note_images.values_mut().next_back().unwrap() = "not base64".into();
        assert!(import_package(&mut dest, package.clone()).is_err());
        package.note_images.insert("../unexpected.png".into(), "abcd".into());
        assert!(import_package(&mut dest, package).is_err());
        assert_eq!(count_rows(&dest, "courses"), 0);
        assert_eq!(count_rows(&dest, "notes"), 0);
        assert_eq!(fs::read_dir(dst.path().join("attachments")).unwrap().count(), 0);
        fs::remove_file(src.path().join(link)).unwrap();
        let incomplete = load_package(&conn, "c1").unwrap();
        let out = src.path().join("incomplete.kgn");
        assert!(crate::materials::write_course(&conn, "c1", &incomplete, &out).is_err());
        assert!(!out.exists());
    }

    #[test]
    fn export_and_import_round_trip() {
        let mut conn = test_connection();
        seed_course(&conn);

        let package = load_package(&conn, "c1").expect("导出课程包失败");
        assert_eq!(package.knowledge_points.len(), 2);
        assert_eq!(package.notes.len(), 2);
        assert_eq!(package.relations.len(), 1);
        assert!(
            package
                .relation_types
                .iter()
                .any(|relation_type| relation_type.id == "contains")
        );

        let tagged = package
            .notes
            .iter()
            .find(|note| note.id == "n2")
            .expect("应包含链表笔记");
        assert_eq!(tagged.tags, vec!["算法"]);

        let json = serde_json::to_string_pretty(&package).expect("序列化课程包失败");
        let parsed: CoursePackage = serde_json::from_str(&json).expect("反序列化课程包失败");
        let result = import_package(&mut conn, parsed).expect("导入课程包失败");

        assert!(result.renamed);
        assert_eq!(result.course_name, "数据结构（导入）");
        assert_eq!(result.knowledge_point_count, 2);
        assert_eq!(result.note_count, 2);
        assert_eq!(result.relation_count, 1);
        assert_eq!(result.tag_count, 1);
        assert_eq!(count_rows(&conn, "courses"), 2);

        // 标签按名称复用，不应产生重复的「算法」
        let tag_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tags WHERE name = '算法'",
                [],
                |row| row.get(0),
            )
            .expect("统计标签失败");
        assert_eq!(tag_count, 1);

        // 知识点层级应保持：链表 仍是 线性结构 的子节点
        let hierarchy: i64 = conn
            .query_row(
                "SELECT COUNT(*)
                   FROM knowledge_points child
                   JOIN knowledge_points parent ON child.parent_id = parent.id
                  WHERE child.course_id = ?1
                    AND child.title = '链表'
                    AND parent.title = '线性结构'",
                [&result.course_id],
                |row| row.get(0),
            )
            .expect("校验知识点层级失败");
        assert_eq!(hierarchy, 1);

        // 笔记正文应完整保留
        let content: String = conn
            .query_row(
                "SELECT n.content
                   FROM notes n
                   JOIN knowledge_points kp ON n.knowledge_point_id = kp.id
                  WHERE kp.course_id = ?1 AND n.title = '链表操作'",
                [&result.course_id],
                |row| row.get(0),
            )
            .expect("读取导入笔记失败");
        assert_eq!(content, "正文 B");
    }

    #[test]
    fn repeated_import_renames_with_index() {
        let mut conn = test_connection();
        seed_course(&conn);

        let package = load_package(&conn, "c1").expect("导出课程包失败");
        let json = serde_json::to_string(&package).expect("序列化课程包失败");

        let first = import_package(&mut conn, serde_json::from_str(&json).unwrap())
            .expect("第一次导入失败");
        let second = import_package(&mut conn, serde_json::from_str(&json).unwrap())
            .expect("第二次导入失败");

        assert_eq!(first.course_name, "数据结构（导入）");
        assert_eq!(second.course_name, "数据结构（导入 2）");
        assert_eq!(count_rows(&conn, "courses"), 3);
    }

    #[test]
    fn cross_course_relations_are_not_exported() {
        let conn = test_connection();
        seed_course(&conn);
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c2', '操作系统', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp3', 'c2', NULL, '进程', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_relations
                (id, source_id, target_id, relation_type, description, created_at)
            VALUES ('r2', 'kp1', 'kp3', 'related', '跨课程', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入跨课程数据失败");

        let package = load_package(&conn, "c1").expect("导出课程包失败");
        assert_eq!(package.relations.len(), 1, "只应导出课程内关联");
        assert_eq!(package.relations[0].relation_type, "contains");
    }

    #[test]
    fn invalid_packages_are_rejected() {
        let conn = test_connection();
        seed_course(&conn);
        let package = load_package(&conn, "c1").expect("导出课程包失败");

        let mut foreign = package.clone();
        foreign.format = "other-app".into();
        assert!(validate_package(&foreign).is_err());

        let mut dangling_note = package.clone();
        dangling_note.notes[0].knowledge_point_id = "missing".into();
        assert!(validate_package(&dangling_note).is_err());

        let mut dangling_relation = package.clone();
        dangling_relation.relations[0].target_id = "missing".into();
        assert!(validate_package(&dangling_relation).is_err());

        let mut self_relation = package.clone();
        self_relation.relations[0].target_id = self_relation.relations[0].source_id.clone();
        assert!(validate_package(&self_relation).is_err());
    }

    #[test]
    fn package_file_round_trip_preserves_unicode() {
        let conn = test_connection();
        seed_course(&conn);
        let package = load_package(&conn, "c1").expect("导出课程包失败");

        let dir = std::env::temp_dir().join(format!("kgn-course-package-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("创建临时目录失败");
        let path = dir.join("课程包.json");

        write_package(&package, &path).expect("写入课程包失败");
        let loaded = read_package(&path).expect("读取课程包失败");

        assert_eq!(loaded.course.name, "数据结构");
        assert_eq!(loaded.notes[1].content, "正文 B");
        assert_eq!(loaded.notes[1].tags, vec!["算法"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_keeps_course_name_within_limit() {
        let long_name = "课".repeat(COURSE_NAME_LIMIT);
        let renamed = append_suffix(&long_name, "（导入）");

        assert!(renamed.chars().count() <= COURSE_NAME_LIMIT);
        assert!(renamed.ends_with("（导入）"));
    }

    #[test]
    fn export_and_import_regenerates_new_cards_and_keeps_source_progress() {
        use crate::commands::note::save_note_with_hooks;

        let mut conn = test_connection();
        seed_course(&conn);

        save_note_with_hooks(
            &conn,
            Some("n1".to_string()),
            "kp1".to_string(),
            "线性表".to_string(),
            "线性表插入头部复杂度？ :: O(1) #card\n\n线性表平均查找复杂度是 {{c1::O(n)}} #card/cloze"
                .to_string(),
            None,
        )
        .expect("保存源笔记一失败");
        save_note_with_hooks(
            &conn,
            Some("n2".to_string()),
            "kp2".to_string(),
            "链表操作".to_string(),
            "链表节点包含什么？ :: 数据域与指针域 #card".to_string(),
            None,
        )
        .expect("保存源笔记二失败");
        assert_eq!(count_rows(&conn, "review_cards"), 3);
        assert_eq!(count_rows(&conn, "review_states"), 3);

        let source_cards_before: Vec<(String, String, String, i64, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, note_id, kind, cloze_index, status
                     FROM review_cards
                     WHERE note_id IN ('n1', 'n2')
                     ORDER BY note_id ASC, kind ASC, cloze_index ASC, id ASC",
                )
                .expect("准备查询源卡片失败");
            stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })
            .expect("查询源卡片失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集源卡片失败")
        };
        let source_card_id = source_cards_before[0].0.clone();
        conn.execute(
            "UPDATE review_states
             SET phase = 'learning', due_at = '2026-01-02T00:00:00Z',
                 last_reviewed_at = '2026-01-01T00:00:00Z',
                 stability = 1.0, stability_fast = 1.0, difficulty = 5.0,
                 interval_days = 1, reps = 1, updated_at = '2026-01-01T00:00:00Z'
             WHERE card_id = ?1",
            [&source_card_id],
        )
        .expect("更新源卡片状态失败");
        conn.execute(
            "INSERT INTO review_logs
                (id, card_id, request_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, state_after, model_version, parameters_hash)
             VALUES ('source-log', ?1, 'source-req', 3, 'new', 'learning',
                     '2026-01-01T00:00:00Z', '2026-01-01', '{}', 'fsrs-7', 'hash')",
            [&source_card_id],
        )
        .expect("写入源卡片日志失败");

        let source_states_before: Vec<(String, String, i64, i64)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT card_id, phase, reps, lapses
                     FROM review_states
                     ORDER BY card_id ASC",
                )
                .expect("准备查询源状态失败");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .expect("查询源状态失败")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("收集源状态失败")
        };
        let source_logs_before: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare("SELECT id, card_id FROM review_logs ORDER BY id ASC")
                .expect("准备查询源日志失败");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .expect("查询源日志失败")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("收集源日志失败")
        };

        let package = load_package(&conn, "c1").expect("导出课程包失败");
        let package_json = serde_json::to_value(&package).expect("序列化课程包失败");
        let serialized = package_json.to_string();
        for field in ["review_cards", "review_states", "review_logs", "review_settings"] {
            assert!(!serialized.contains(field), "课程包不应携带复习数据字段 {field}");
        }
        for note_json in package_json["notes"].as_array().expect("课程包 notes 应为数组") {
            let keys = note_json.as_object().expect("笔记应为对象").keys();
            for key in keys {
                assert!(
                    !key.contains("review")
                        && !matches!(key.as_str(), "phase" | "due_at" | "reps" | "lapses"),
                    "课程包笔记不应包含复习字段 {key}"
                );
            }
        }

        let imported = import_package(&mut conn, package).expect("导入课程包失败");
        assert_eq!(imported.note_count, 2);
        assert_eq!(count_rows(&conn, "review_cards"), 6);
        assert_eq!(count_rows(&conn, "review_states"), 6);

        let imported_active_cards: i64 = conn
            .query_row(
                "SELECT COUNT(*)
                   FROM review_cards c
                   JOIN notes n ON n.id = c.note_id
                   JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
                  WHERE kp.course_id = ?1 AND c.status = 'active'",
                [&imported.course_id],
                |row| row.get(0),
            )
            .expect("统计导入卡片失败");
        assert_eq!(imported_active_cards, 3);

        let imported_new_states: i64 = conn
            .query_row(
                "SELECT COUNT(*)
                   FROM review_states s
                   JOIN review_cards c ON c.id = s.card_id
                   JOIN notes n ON n.id = c.note_id
                   JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
                  WHERE kp.course_id = ?1
                    AND s.phase = 'new'
                    AND s.reps = 0
                    AND s.lapses = 0
                    AND s.due_at IS NULL
                    AND s.last_reviewed_at IS NULL",
                [&imported.course_id],
                |row| row.get(0),
            )
            .expect("统计导入新卡状态失败");
        assert_eq!(imported_new_states, 3, "导入后的卡片应全部从新卡开始");

        let imported_card_kinds: (i64, i64) = conn
            .query_row(
                "SELECT
                    SUM(CASE WHEN c.kind = 'basic' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN c.kind = 'cloze' THEN 1 ELSE 0 END)
                   FROM review_cards c
                   JOIN notes n ON n.id = c.note_id
                   JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
                  WHERE kp.course_id = ?1",
                [&imported.course_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("统计导入卡片类型失败");
        assert_eq!(imported_card_kinds, (2, 1));

        let imported_logs: i64 = conn
            .query_row(
                "SELECT COUNT(*)
                   FROM review_logs l
                   JOIN review_cards c ON c.id = l.card_id
                   JOIN notes n ON n.id = c.note_id
                   JOIN knowledge_points kp ON kp.id = n.knowledge_point_id
                  WHERE kp.course_id = ?1",
                [&imported.course_id],
                |row| row.get(0),
            )
            .expect("统计导入日志失败");
        assert_eq!(imported_logs, 0, "导入不应携带源课程复习日志");

        let source_cards_after: Vec<(String, String, String, i64, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT id, note_id, kind, cloze_index, status
                     FROM review_cards
                     WHERE note_id IN ('n1', 'n2')
                     ORDER BY note_id ASC, kind ASC, cloze_index ASC, id ASC",
                )
                .expect("准备查询源卡片失败");
            stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })
            .expect("查询源卡片失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集源卡片失败")
        };
        assert_eq!(source_cards_before, source_cards_after);
        let source_states_after: Vec<(String, String, i64, i64)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT s.card_id, s.phase, s.reps, s.lapses
                     FROM review_states s
                     JOIN review_cards c ON c.id = s.card_id
                     WHERE c.note_id IN ('n1', 'n2')
                     ORDER BY s.card_id ASC",
                )
                .expect("准备查询源状态失败");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
                .expect("查询源状态失败")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("收集源状态失败")
        };
        assert_eq!(source_states_before, source_states_after);
        let source_logs_after: Vec<(String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT l.id, l.card_id
                     FROM review_logs l
                     JOIN review_cards c ON c.id = l.card_id
                     WHERE c.note_id IN ('n1', 'n2')
                     ORDER BY l.id ASC",
                )
                .expect("准备查询源日志失败");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .expect("查询源日志失败")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("收集源日志失败")
        };
        assert_eq!(source_logs_before, source_logs_after);
        let source_phase_after: String = conn
            .query_row(
                "SELECT phase FROM review_states WHERE card_id = ?1",
                [&source_card_id],
                |row| row.get(0),
            )
            .expect("读取源卡片状态失败");
        assert_eq!(source_phase_after, "learning");
    }
}
