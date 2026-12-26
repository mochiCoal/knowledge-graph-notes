use super::*;
use crate::commands::tag::{find_tag, validate_tag_name};
use crate::models::course_transfer::{
    CoursePackage, PackageMaterialExcerpt, PackageMaterialLink, PackageMaterialTag,
};
use crate::models::tag::Tag;
use std::collections::{HashMap, HashSet};
use tauri::AppHandle;

pub(crate) const MAX_LINKS_PER_MATERIAL: i64 = 200;
pub(crate) const MAX_EXCERPTS_PER_MATERIAL: i64 = 500;
const MAX_QUOTE_CHARS: usize = 120_000;
const MAX_NOTE_CHARS: usize = 20_000;
const MAX_CHAPTER_CHARS: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct MaterialPointLink {
    pub(crate) material_id: String,
    pub(crate) knowledge_point_id: String,
    pub(crate) knowledge_point_title: String,
    pub(crate) course_id: String,
    pub(crate) locator: Option<String>,
    pub(crate) end_locator: Option<String>,
    pub(crate) created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct PointMaterialLink {
    pub(crate) material_id: String,
    pub(crate) material_name: String,
    pub(crate) kind: String,
    pub(crate) course_id: String,
    pub(crate) locator: Option<String>,
    pub(crate) end_locator: Option<String>,
    pub(crate) created_at: String,
}

#[derive(Serialize, Clone, Debug)]
pub(crate) struct MaterialMoveImpact {
    pub(crate) material_id: String,
    pub(crate) target_course_id: String,
    pub(crate) target_course_name: String,
    pub(crate) links: Vec<MaterialPointLink>,
}

#[derive(Serialize, Clone, Debug)]
pub(crate) struct PointMoveImpact {
    pub(crate) knowledge_point_id: String,
    pub(crate) target_course_id: String,
    pub(crate) target_course_name: String,
    pub(crate) links: Vec<PointMaterialLink>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct MaterialExcerpt {
    pub(crate) id: String,
    pub(crate) material_id: String,
    pub(crate) knowledge_point_id: Option<String>,
    pub(crate) locator: String,
    pub(crate) end_locator: Option<String>,
    pub(crate) chapter: String,
    pub(crate) quote: String,
    pub(crate) note: String,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
    #[serde(default)]
    pub(crate) material_name: String,
    #[serde(default)]
    pub(crate) kind: String,
}

#[derive(Deserialize)]
pub(crate) struct ExcerptInput {
    pub(crate) material_id: String,
    #[serde(default)]
    pub(crate) knowledge_point_id: Option<String>,
    pub(crate) locator: String,
    #[serde(default)]
    pub(crate) end_locator: Option<String>,
    #[serde(default)]
    pub(crate) chapter: String,
    pub(crate) quote: String,
    #[serde(default)]
    pub(crate) note: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct ReferenceResolution {
    pub(crate) status: String,
    pub(crate) reason: String,
    pub(crate) material_id: Option<String>,
    pub(crate) material_name: Option<String>,
    pub(crate) kind: Option<String>,
    pub(crate) course_id: Option<String>,
    pub(crate) course_name: Option<String>,
    pub(crate) locator: Option<String>,
    pub(crate) locator_label: String,
    pub(crate) href: Option<String>,
}

fn locator_number(locator: &str) -> Option<u64> {
    locator.split_once(':').and_then(|(_, n)| n.parse().ok())
}

fn normalise_optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(crate) fn validate_range(
    kind: &str,
    locator: Option<&str>,
    end_locator: Option<&str>,
) -> Res<(Option<String>, Option<String>)> {
    let start = normalise_optional(locator);
    let end = normalise_optional(end_locator);
    match (&start, &end) {
        (None, None) => Ok((None, None)),
        (Some(_), None) | (None, Some(_)) => Err("起止位置需要同时填写".into()),
        (Some(start), Some(end)) => {
            if !reading::locator_for_kind(kind, start) || !reading::locator_for_kind(kind, end) {
                return Err("范围定位无效，请检查页码或位置格式".into());
            }
            if locator_number(end) < locator_number(start) {
                return Err("结束位置不能早于起始位置".into());
            }
            Ok((Some(start.clone()), Some(end.clone())))
        }
    }
}

fn active_context(c: &Connection, material_id: &str) -> Res<(String, String)> {
    c.query_row(
        "SELECT kind,course_id FROM materials WHERE id=?1 AND course_id IS NOT NULL",
        [material_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|_| "资料已移除".to_owned())
}

fn point_course(c: &Connection, point_id: &str) -> Res<String> {
    c.query_row(
        "SELECT course_id FROM knowledge_points WHERE id=?1",
        [point_id],
        |r| r.get(0),
    )
    .map_err(|_| "知识点不存在或已被删除，请刷新后重试".to_owned())
}

fn course_name(c: &Connection, course_id: &str) -> Res<String> {
    c.query_row("SELECT name FROM courses WHERE id=?1", [course_id], |r| r.get(0))
        .map_err(|_| "目标课程不存在，请刷新后重试".to_owned())
}

pub(crate) fn cleanup_material_course_links(
    tx: &Connection,
    material_id: &str,
    target_course_id: &str,
) -> Res<()> {
    tx.execute(
        "DELETE FROM material_knowledge_points
         WHERE material_id=?1
           AND knowledge_point_id IN (
             SELECT id FROM knowledge_points WHERE course_id<>?2
           )",
        params![material_id, target_course_id],
    )
    .map_err(err)?;
    tx.execute(
        "UPDATE material_excerpts SET knowledge_point_id=NULL
         WHERE material_id=?1
           AND knowledge_point_id IN (
             SELECT id FROM knowledge_points WHERE course_id<>?2
           )",
        params![material_id, target_course_id],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn cleanup_point_course_links(
    tx: &Connection,
    point_ids: &[String],
    target_course_id: &str,
) -> Res<()> {
    for point_id in point_ids {
        tx.execute(
            "DELETE FROM material_knowledge_points
             WHERE knowledge_point_id=?1
               AND material_id IN (
                 SELECT id FROM materials
                 WHERE course_id IS NULL OR course_id<>?2
               )",
            params![point_id, target_course_id],
        )
        .map_err(err)?;
        tx.execute(
            "UPDATE material_excerpts SET knowledge_point_id=NULL
             WHERE knowledge_point_id=?1
               AND material_id IN (
                 SELECT id FROM materials
                 WHERE course_id IS NULL OR course_id<>?2
               )",
            params![point_id, target_course_id],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn get_material_link(c: &Connection, material_id: &str, point_id: &str) -> Res<MaterialPointLink> {
    c.query_row(
        "SELECT l.material_id,l.knowledge_point_id,k.title,k.course_id,
                l.locator,l.end_locator,l.created_at
         FROM material_knowledge_points l
         JOIN knowledge_points k ON k.id=l.knowledge_point_id
         WHERE l.material_id=?1 AND l.knowledge_point_id=?2",
        params![material_id, point_id],
        |r| {
            Ok(MaterialPointLink {
                material_id: r.get(0)?,
                knowledge_point_id: r.get(1)?,
                knowledge_point_title: r.get(2)?,
                course_id: r.get(3)?,
                locator: r.get(4)?,
                end_locator: r.get(5)?,
                created_at: r.get(6)?,
            })
        },
    )
    .map_err(|_| "资料关联不存在或已解除".to_owned())
}

pub(crate) fn link_material_point(
    c: &Connection,
    material_id: &str,
    point_id: &str,
    locator: Option<&str>,
    end_locator: Option<&str>,
) -> Res<MaterialPointLink> {
    let material_id = material_id.trim();
    let point_id = point_id.trim();
    let (kind, material_course) = active_context(c, material_id)?;
    let point_course_id = point_course(c, point_id)?;
    if material_course != point_course_id {
        return Err("只能关联同一课程的知识点".into());
    }
    let (locator, end_locator) = validate_range(&kind, locator, end_locator)?;
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM material_knowledge_points
             WHERE material_id=?1 AND knowledge_point_id=?2)",
            params![material_id, point_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !exists {
        let count: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM material_knowledge_points WHERE material_id=?1",
                [material_id],
                |r| r.get(0),
            )
            .map_err(err)?;
        if count >= MAX_LINKS_PER_MATERIAL {
            return Err(format!(
                "单份资料最多关联 {MAX_LINKS_PER_MATERIAL} 个知识点"
            ));
        }
    }
    c.execute(
        "INSERT INTO material_knowledge_points
             (material_id,knowledge_point_id,locator,end_locator,created_at)
         VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(material_id,knowledge_point_id) DO UPDATE SET
           locator=excluded.locator,end_locator=excluded.end_locator",
        params![material_id, point_id, locator, end_locator, now()],
    )
    .map_err(err)?;
    get_material_link(c, material_id, point_id)
}

pub(crate) fn unlink_material_point(c: &Connection, material_id: &str, point_id: &str) -> Res<()> {
    let changed = c
        .execute(
            "DELETE FROM material_knowledge_points WHERE material_id=?1 AND knowledge_point_id=?2",
            params![material_id.trim(), point_id.trim()],
        )
        .map_err(err)?;
    if changed == 0 {
        return Err("资料关联不存在或已解除".into());
    }
    Ok(())
}

pub(crate) fn list_material_links(c: &Connection, material_id: &str) -> Res<Vec<MaterialPointLink>> {
    active_context(c, material_id)?;
    let mut q = c
        .prepare(
            "SELECT l.material_id,l.knowledge_point_id,k.title,k.course_id,
                    l.locator,l.end_locator,l.created_at
             FROM material_knowledge_points l
             JOIN knowledge_points k ON k.id=l.knowledge_point_id
             WHERE l.material_id=?1
             ORDER BY l.created_at ASC, l.knowledge_point_id ASC",
        )
        .map_err(err)?;
    q.query_map([material_id], |r| {
        Ok(MaterialPointLink {
            material_id: r.get(0)?,
            knowledge_point_id: r.get(1)?,
            knowledge_point_title: r.get(2)?,
            course_id: r.get(3)?,
            locator: r.get(4)?,
            end_locator: r.get(5)?,
            created_at: r.get(6)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn list_point_links(c: &Connection, point_id: &str) -> Res<Vec<PointMaterialLink>> {
    let _ = point_course(c, point_id)?;
    let mut q = c
        .prepare(
            "SELECT l.material_id,m.name,m.kind,m.course_id,
                    l.locator,l.end_locator,l.created_at
             FROM material_knowledge_points l
             JOIN materials m ON m.id=l.material_id
             WHERE l.knowledge_point_id=?1 AND m.course_id IS NOT NULL
             ORDER BY l.created_at DESC, l.material_id ASC",
        )
        .map_err(err)?;
    q.query_map([point_id], |r| {
        Ok(PointMaterialLink {
            material_id: r.get(0)?,
            material_name: r.get(1)?,
            kind: r.get(2)?,
            course_id: r.get(3)?,
            locator: r.get(4)?,
            end_locator: r.get(5)?,
            created_at: r.get(6)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn material_move_impact(
    c: &Connection,
    material_id: &str,
    target_course_id: &str,
) -> Res<MaterialMoveImpact> {
    let target_course_id = target_course_id.trim();
    let target_course_name = course_name(c, target_course_id)?;
    let exists: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM materials WHERE id=?1)",
            [material_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !exists {
        return Err("资料已失效，请刷新".into());
    }
    let mut q = c
        .prepare(
            "SELECT l.material_id,l.knowledge_point_id,k.title,k.course_id,
                    l.locator,l.end_locator,l.created_at
             FROM material_knowledge_points l
             JOIN knowledge_points k ON k.id=l.knowledge_point_id
             WHERE l.material_id=?1 AND k.course_id<>?2
             ORDER BY l.created_at ASC, l.knowledge_point_id ASC",
        )
        .map_err(err)?;
    let links = q
        .query_map(params![material_id, target_course_id], |r| {
            Ok(MaterialPointLink {
                material_id: r.get(0)?,
                knowledge_point_id: r.get(1)?,
                knowledge_point_title: r.get(2)?,
                course_id: r.get(3)?,
                locator: r.get(4)?,
                end_locator: r.get(5)?,
                created_at: r.get(6)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(MaterialMoveImpact {
        material_id: material_id.to_string(),
        target_course_id: target_course_id.to_string(),
        target_course_name,
        links,
    })
}

fn collect_point_subtree(c: &Connection, root_id: &str) -> Res<Vec<String>> {
    let mut q = c
        .prepare("SELECT id,parent_id FROM knowledge_points")
        .map_err(err)?;
    let rows = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let mut exists = false;
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for (id, parent) in rows {
        if id == root_id {
            exists = true;
        }
        if let Some(parent) = parent {
            children.entry(parent).or_default().push(id);
        }
    }
    if !exists {
        return Err("知识点不存在或已被删除，请刷新后重试".into());
    }
    let mut ordered = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = vec![root_id.to_string()];
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        ordered.push(id.clone());
        if let Some(next) = children.get(&id) {
            pending.extend(next.iter().cloned());
        }
    }
    Ok(ordered)
}

pub(crate) fn point_move_impact(
    c: &Connection,
    point_id: &str,
    target_course_id: &str,
) -> Res<PointMoveImpact> {
    let target_course_id = target_course_id.trim();
    let target_course_name = course_name(c, target_course_id)?;
    let subtree = collect_point_subtree(c, point_id)?;
    let mut links = Vec::new();
    for id in &subtree {
        let mut q = c
            .prepare(
                "SELECT l.material_id,m.name,m.kind,m.course_id,
                        l.locator,l.end_locator,l.created_at
                 FROM material_knowledge_points l
                 JOIN materials m ON m.id=l.material_id
                 WHERE l.knowledge_point_id=?1
                   AND m.course_id IS NOT NULL
                   AND m.course_id<>?2
                 ORDER BY l.created_at DESC, l.material_id ASC",
            )
            .map_err(err)?;
        links.extend(
            q.query_map(params![id, target_course_id], |r| {
                Ok(PointMaterialLink {
                    material_id: r.get(0)?,
                    material_name: r.get(1)?,
                    kind: r.get(2)?,
                    course_id: r.get(3)?,
                    locator: r.get(4)?,
                    end_locator: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?,
        );
    }
    Ok(PointMoveImpact {
        knowledge_point_id: point_id.to_string(),
        target_course_id: target_course_id.to_string(),
        target_course_name,
        links,
    })
}

pub(crate) fn list_material_tags(c: &Connection, material_id: &str) -> Res<Vec<Tag>> {
    active_context(c, material_id)?;
    let mut q = c
        .prepare(
            "SELECT t.id,t.name
             FROM material_tags mt JOIN tags t ON t.id=mt.tag_id
             WHERE mt.material_id=?1
             ORDER BY t.name COLLATE NOCASE ASC",
        )
        .map_err(err)?;
    q.query_map([material_id], |r| {
        Ok(Tag {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn add_material_tag_link(c: &Connection, material_id: &str, tag_id: &str) -> Res<()> {
    active_context(c, material_id)?;
    if find_tag(c, tag_id)?.is_none() {
        return Err("标签不存在或已删除".into());
    }
    c.execute(
        "INSERT OR IGNORE INTO material_tags(material_id,tag_id,created_at) VALUES(?1,?2,?3)",
        params![material_id.trim(), tag_id, now()],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn remove_material_tag_link(c: &Connection, material_id: &str, tag_id: &str) -> Res<()> {
    active_context(c, material_id)?;
    let changed = c
        .execute(
            "DELETE FROM material_tags WHERE material_id=?1 AND tag_id=?2",
            params![material_id.trim(), tag_id],
        )
        .map_err(err)?;
    if changed == 0 {
        return Err("标签未关联或已移除".into());
    }
    Ok(())
}

fn clean_chapter(chapter: &str) -> Res<String> {
    let chapter = chapter.trim();
    if chapter.chars().any(|c| c.is_control()) {
        return Err("章节名称包含无效字符".into());
    }
    if chapter.chars().count() > MAX_CHAPTER_CHARS {
        return Err(format!("章节名称最多 {MAX_CHAPTER_CHARS} 个字符"));
    }
    Ok(chapter.to_string())
}

fn clean_note(note: &str) -> Res<String> {
    let note = note.trim();
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(format!("摘录笔记最多 {MAX_NOTE_CHARS} 个字符"));
    }
    Ok(note.to_string())
}

fn clean_quote(quote: &str) -> Res<String> {
    let quote = quote.trim();
    if quote.is_empty() {
        return Err("摘录内容不能为空".into());
    }
    if quote.chars().count() > MAX_QUOTE_CHARS {
        return Err(format!("摘录内容最多 {MAX_QUOTE_CHARS} 个字符"));
    }
    Ok(quote.to_string())
}

fn get_excerpt(c: &Connection, id: &str) -> Res<MaterialExcerpt> {
    c.query_row(
        "SELECT e.id,e.material_id,e.knowledge_point_id,e.locator,e.end_locator,
                e.chapter,e.quote,e.note,e.created_at,e.updated_at,m.name,m.kind
         FROM material_excerpts e JOIN materials m ON m.id=e.material_id
         WHERE e.id=?1",
        [id],
        |r| {
            Ok(MaterialExcerpt {
                id: r.get(0)?,
                material_id: r.get(1)?,
                knowledge_point_id: r.get(2)?,
                locator: r.get(3)?,
                end_locator: r.get(4)?,
                chapter: r.get(5)?,
                quote: r.get(6)?,
                note: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
                material_name: r.get(10)?,
                kind: r.get(11)?,
            })
        },
    )
    .map_err(|_| "摘录不存在或已删除".to_owned())
}

pub(crate) fn add_excerpt(c: &Connection, input: ExcerptInput) -> Res<MaterialExcerpt> {
    let material_id = input.material_id.trim();
    let (kind, material_course) = active_context(c, material_id)?;
    let locator = input.locator.trim().to_string();
    if !reading::locator_for_kind(&kind, &locator) {
        return Err("摘录定位无效，请重新选择内容".into());
    }
    let end_locator = normalise_optional(input.end_locator.as_deref());
    if let Some(end) = &end_locator {
        if !reading::locator_for_kind(&kind, end) {
            return Err("摘录结束位置无效".into());
        }
        if locator_number(end) < locator_number(&locator) {
            return Err("摘录结束位置不能早于起始位置".into());
        }
    }
    let quote = clean_quote(&input.quote)?;
    let note = clean_note(&input.note)?;
    let chapter = clean_chapter(&input.chapter)?;
    let point_id = normalise_optional(input.knowledge_point_id.as_deref());
    if let Some(point_id) = &point_id {
        let point_course_id = point_course(c, point_id)?;
        if point_course_id != material_course {
            return Err("摘录只能关联同一课程的知识点".into());
        }
    }
    let count: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM material_excerpts WHERE material_id=?1",
            [material_id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if count >= MAX_EXCERPTS_PER_MATERIAL {
        return Err(format!(
            "单份资料最多保存 {MAX_EXCERPTS_PER_MATERIAL} 条摘录"
        ));
    }
    let id = uuid();
    let stamp = now();
    c.execute(
        "INSERT INTO material_excerpts
             (id,material_id,knowledge_point_id,locator,end_locator,chapter,quote,note,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
        params![
            id,
            material_id,
            point_id,
            locator,
            end_locator,
            chapter,
            quote,
            note,
            stamp
        ],
    )
    .map_err(err)?;
    get_excerpt(c, &id)
}

pub(crate) fn list_excerpts(c: &Connection, material_id: &str) -> Res<Vec<MaterialExcerpt>> {
    active_context(c, material_id)?;
    let mut q = c
        .prepare(
            "SELECT e.id,e.material_id,e.knowledge_point_id,e.locator,e.end_locator,
                    e.chapter,e.quote,e.note,e.created_at,e.updated_at,m.name,m.kind
             FROM material_excerpts e JOIN materials m ON m.id=e.material_id
             WHERE e.material_id=?1
             ORDER BY e.created_at DESC, e.id DESC",
        )
        .map_err(err)?;
    q.query_map([material_id], |r| {
        Ok(MaterialExcerpt {
            id: r.get(0)?,
            material_id: r.get(1)?,
            knowledge_point_id: r.get(2)?,
            locator: r.get(3)?,
            end_locator: r.get(4)?,
            chapter: r.get(5)?,
            quote: r.get(6)?,
            note: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
            material_name: r.get(10)?,
            kind: r.get(11)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn delete_excerpt(c: &Connection, id: &str) -> Res<()> {
    let changed = c
        .execute("DELETE FROM material_excerpts WHERE id=?1", [id])
        .map_err(err)?;
    if changed == 0 {
        return Err("摘录不存在或已删除".into());
    }
    Ok(())
}

fn invalid_reference(reason: &str) -> ReferenceResolution {
    ReferenceResolution {
        status: "invalid".into(),
        reason: reason.into(),
        material_id: None,
        material_name: None,
        kind: None,
        course_id: None,
        course_name: None,
        locator: None,
        locator_label: String::new(),
        href: None,
    }
}

pub(crate) fn resolve_reference(c: &Connection, reference: &str) -> ReferenceResolution {
    let trimmed = reference.trim();
    let Some(rest) = trimmed.strip_prefix("material://") else {
        return invalid_reference("来源链接格式无效");
    };
    let (id, locator) = match rest.split_once('#') {
        Some((id, locator)) => (
            id.trim(),
            normalise_optional(Some(locator)),
        ),
        None => (rest.trim(), None),
    };
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c == '/' || c == '?') {
        return invalid_reference("来源链接缺少有效的资料标识");
    }
    let row = c
        .query_row(
            "SELECT m.name,m.kind,m.course_id,m.expire_at,m.batch_id,c.name
             FROM materials m LEFT JOIN courses c ON c.id=m.course_id
             WHERE m.id=?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()
        .ok()
        .flatten();
    let Some((name, kind, course_id, expire_at, batch_id, course_name)) = row else {
        return ReferenceResolution {
            status: "missing".into(),
            reason: "来源资料不存在或已被删除".into(),
            material_id: Some(id.to_string()),
            material_name: None,
            kind: None,
            course_id: None,
            course_name: None,
            locator,
            locator_label: String::new(),
            href: None,
        };
    };
    if expire_at.is_some() {
        return ReferenceResolution {
            status: "trashed".into(),
            reason: "来源资料已移入回收站".into(),
            material_id: Some(id.to_string()),
            material_name: Some(name),
            kind: Some(kind),
            course_id: None,
            course_name,
            locator,
            locator_label: String::new(),
            href: None,
        };
    }
    if batch_id.is_some() || course_id.is_none() {
        return ReferenceResolution {
            status: "trashed".into(),
            reason: "来源资料所在课程已移入回收站".into(),
            material_id: Some(id.to_string()),
            material_name: Some(name),
            kind: Some(kind),
            course_id: None,
            course_name,
            locator,
            locator_label: String::new(),
            href: None,
        };
    }
    if let Some(locator) = &locator {
        if !reading::locator_for_kind(&kind, locator) {
            return ReferenceResolution {
                status: "invalid".into(),
                reason: "来源定位与资料格式不匹配".into(),
                material_id: Some(id.to_string()),
                material_name: Some(name),
                kind: Some(kind.clone()),
                course_id,
                course_name,
                locator: Some(locator.clone()),
                locator_label: String::new(),
                href: None,
            };
        }
    }
    let label = locator
        .as_deref()
        .map(|loc| reading::locator_label(&kind, loc))
        .unwrap_or_else(|| "全文".to_string());
    let href = match &locator {
        Some(locator) => format!("/materials?material={id}&locator={locator}"),
        None => format!("/materials?material={id}"),
    };
    ReferenceResolution {
        status: "ok".into(),
        reason: String::new(),
        material_id: Some(id.to_string()),
        material_name: Some(name),
        kind: Some(kind),
        course_id,
        course_name,
        locator,
        locator_label: label,
        href: Some(href),
    }
}

pub(crate) fn export_course_metadata(
    c: &Connection,
    course_id: &str,
    pkg: &mut CoursePackage,
) -> Res<()> {
    pkg.material_links.clear();
    pkg.material_tags.clear();
    pkg.material_excerpts.clear();
    let mut q = c
        .prepare(
            "SELECT l.material_id,l.knowledge_point_id,l.locator,l.end_locator,l.created_at
             FROM material_knowledge_points l
             JOIN materials m ON m.id=l.material_id
             WHERE m.course_id=?1
             ORDER BY l.created_at ASC, l.material_id ASC, l.knowledge_point_id ASC",
        )
        .map_err(err)?;
    pkg.material_links = q
        .query_map([course_id], |r| {
            Ok(PackageMaterialLink {
                material_id: r.get(0)?,
                knowledge_point_id: r.get(1)?,
                locator: r.get(2)?,
                end_locator: r.get(3)?,
                created_at: r.get(4)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut q = c
        .prepare(
            "SELECT mt.material_id,t.name
             FROM material_tags mt
             JOIN tags t ON t.id=mt.tag_id
             JOIN materials m ON m.id=mt.material_id
             WHERE m.course_id=?1
             ORDER BY mt.created_at ASC, t.name ASC",
        )
        .map_err(err)?;
    pkg.material_tags = q
        .query_map([course_id], |r| {
            Ok(PackageMaterialTag {
                material_id: r.get(0)?,
                tag: r.get(1)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut q = c
        .prepare(
            "SELECT e.id,e.material_id,e.knowledge_point_id,e.locator,e.end_locator,
                    e.chapter,e.quote,e.note,e.created_at,e.updated_at
             FROM material_excerpts e JOIN materials m ON m.id=e.material_id
             WHERE m.course_id=?1
             ORDER BY e.created_at ASC, e.id ASC",
        )
        .map_err(err)?;
    pkg.material_excerpts = q
        .query_map([course_id], |r| {
            Ok(PackageMaterialExcerpt {
                id: r.get(0)?,
                material_id: r.get(1)?,
                knowledge_point_id: r.get(2)?,
                locator: r.get(3)?,
                end_locator: r.get(4)?,
                chapter: r.get(5)?,
                quote: r.get(6)?,
                note: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    Ok(())
}

fn resolve_tag_in_tx(tx: &Connection, name: &str) -> Res<String> {
    let name = validate_tag_name(name)?;
    if let Some(id) = tx
        .query_row("SELECT id FROM tags WHERE name=?1", [&name], |r| r.get::<_, String>(0))
        .optional()
        .map_err(err)?
    {
        return Ok(id);
    }
    let id = uuid();
    tx.execute("INSERT INTO tags(id,name) VALUES(?1,?2)", params![id, name])
        .map_err(err)?;
    Ok(id)
}

pub(crate) fn attach_course_metadata(
    tx: &Connection,
    pkg: &CoursePackage,
    material_map: &HashMap<String, String>,
    point_map: &HashMap<String, String>,
) -> Res<()> {
    for link in &pkg.material_links {
        let Some(material_id) = material_map.get(&link.material_id) else {
            continue;
        };
        let Some(point_id) = point_map.get(&link.knowledge_point_id) else {
            continue;
        };
        let kind: String = tx
            .query_row("SELECT kind FROM materials WHERE id=?1", [material_id], |r| r.get(0))
            .map_err(|_| "课程包中的资料关联指向不存在的资料".to_string())?;
        let (locator, end_locator) = validate_range(
            &kind,
            link.locator.as_deref(),
            link.end_locator.as_deref(),
        )
        .map_err(|e| format!("课程包中的资料关联定位无效：{e}"))?;
        tx.execute(
            "INSERT INTO material_knowledge_points
                 (material_id,knowledge_point_id,locator,end_locator,created_at)
             VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(material_id,knowledge_point_id) DO UPDATE SET
               locator=excluded.locator,end_locator=excluded.end_locator",
            params![
                material_id,
                point_id,
                locator,
                end_locator,
                if link.created_at.trim().is_empty() {
                    now()
                } else {
                    link.created_at.clone()
                }
            ],
        )
        .map_err(err)?;
    }
    for tag_link in &pkg.material_tags {
        let Some(material_id) = material_map.get(&tag_link.material_id) else {
            continue;
        };
        let Some(tag_name) = normalise_optional(Some(&tag_link.tag)) else {
            continue;
        };
        let tag_id = resolve_tag_in_tx(tx, &tag_name)?;
        tx.execute(
            "INSERT OR IGNORE INTO material_tags(material_id,tag_id,created_at) VALUES(?1,?2,?3)",
            params![material_id, tag_id, now()],
        )
        .map_err(err)?;
    }
    for excerpt in &pkg.material_excerpts {
        let Some(material_id) = material_map.get(&excerpt.material_id) else {
            continue;
        };
        let kind: String = tx
            .query_row("SELECT kind FROM materials WHERE id=?1", [material_id], |r| r.get(0))
            .map_err(|_| "课程包中的摘录指向不存在的资料".to_string())?;
        let locator = excerpt.locator.trim();
        if !reading::locator_for_kind(&kind, locator) {
            return Err("课程包中的摘录定位无效".into());
        }
        let end_locator = normalise_optional(excerpt.end_locator.as_deref());
        if let Some(end) = &end_locator {
            if !reading::locator_for_kind(&kind, end)
                || locator_number(end) < locator_number(locator)
            {
                return Err("课程包中的摘录结束位置无效".into());
            }
        }
        let point_id = excerpt
            .knowledge_point_id
            .as_ref()
            .and_then(|id| point_map.get(id))
            .cloned();
        let quote = clean_quote(&excerpt.quote)?;
        let note = clean_note(&excerpt.note)?;
        let chapter = clean_chapter(&excerpt.chapter)?;
        tx.execute(
            "INSERT INTO material_excerpts
                 (id,material_id,knowledge_point_id,locator,end_locator,chapter,quote,note,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                uuid(),
                material_id,
                point_id,
                locator,
                end_locator,
                chapter,
                quote,
                note,
                if excerpt.created_at.trim().is_empty() {
                    now()
                } else {
                    excerpt.created_at.clone()
                },
                if excerpt.updated_at.trim().is_empty() {
                    now()
                } else {
                    excerpt.updated_at.clone()
                }
            ],
        )
        .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_material_links(app: AppHandle, material_id: String) -> Result<Vec<MaterialPointLink>, String> {
    list_material_links(&db::get_connection(&app)?, &material_id)
}

#[tauri::command]
pub fn add_material_link(
    app: AppHandle,
    material_id: String,
    knowledge_point_id: String,
    locator: Option<String>,
    end_locator: Option<String>,
) -> Result<MaterialPointLink, String> {
    let c = db::get_connection(&app)?;
    link_material_point(
        &c,
        &material_id,
        &knowledge_point_id,
        locator.as_deref(),
        end_locator.as_deref(),
    )
}

#[tauri::command]
pub fn remove_material_link(
    app: AppHandle,
    material_id: String,
    knowledge_point_id: String,
) -> Result<(), String> {
    unlink_material_point(&db::get_connection(&app)?, &material_id, &knowledge_point_id)
}

#[tauri::command]
pub fn list_point_materials(app: AppHandle, knowledge_point_id: String) -> Result<Vec<PointMaterialLink>, String> {
    list_point_links(&db::get_connection(&app)?, &knowledge_point_id)
}

#[tauri::command]
pub fn get_material_move_impact(
    app: AppHandle,
    material_id: String,
    target_course_id: String,
) -> Result<MaterialMoveImpact, String> {
    material_move_impact(&db::get_connection(&app)?, &material_id, &target_course_id)
}

#[tauri::command]
pub fn get_knowledge_point_move_impact(
    app: AppHandle,
    knowledge_point_id: String,
    target_course_id: String,
) -> Result<PointMoveImpact, String> {
    point_move_impact(&db::get_connection(&app)?, &knowledge_point_id, &target_course_id)
}

#[tauri::command]
pub fn get_material_tags(app: AppHandle, material_id: String) -> Result<Vec<Tag>, String> {
    list_material_tags(&db::get_connection(&app)?, &material_id)
}

#[tauri::command]
pub fn attach_material_tag(
    app: AppHandle,
    material_id: String,
    tag_id: String,
) -> Result<(), String> {
    add_material_tag_link(&db::get_connection(&app)?, &material_id, &tag_id)
}

#[tauri::command]
pub fn detach_material_tag(
    app: AppHandle,
    material_id: String,
    tag_id: String,
) -> Result<(), String> {
    remove_material_tag_link(&db::get_connection(&app)?, &material_id, &tag_id)
}

#[tauri::command]
pub fn list_material_excerpts(app: AppHandle, material_id: String) -> Result<Vec<MaterialExcerpt>, String> {
    list_excerpts(&db::get_connection(&app)?, &material_id)
}

#[tauri::command]
pub fn add_material_excerpt(app: AppHandle, input: ExcerptInput) -> Result<MaterialExcerpt, String> {
    add_excerpt(&db::get_connection(&app)?, input)
}

#[tauri::command]
pub fn remove_material_excerpt(app: AppHandle, excerpt_id: String) -> Result<(), String> {
    delete_excerpt(&db::get_connection(&app)?, &excerpt_id)
}

#[tauri::command]
pub fn resolve_material_reference(app: AppHandle, reference: String) -> Result<ReferenceResolution, String> {
    Ok(resolve_reference(&db::get_connection(&app)?, &reference))
}
