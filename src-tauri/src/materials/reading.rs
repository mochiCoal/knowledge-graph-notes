use super::*;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

pub(crate) const PARSE_VERSION: i64 = 1;
const MAX_SECTIONS: usize = 20_000;
const MAX_CONTENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_SECTION_BYTES: usize = 512 * 1024;
const MAX_TITLE_CHARS: usize = 200;
pub(crate) const MAX_BOOKMARKS: i64 = 500;
const MAX_DRAFT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct Progress {
    pub(crate) material_id: String,
    pub(crate) locator: String,
    pub(crate) zoom: f64,
    pub(crate) updated_at: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct Bookmark {
    pub(crate) id: String,
    pub(crate) material_id: String,
    pub(crate) title: String,
    pub(crate) locator: String,
    pub(crate) created_at: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub(crate) struct ReadingState {
    pub(crate) progress: Option<Progress>,
    pub(crate) bookmarks: Vec<Bookmark>,
    pub(crate) indexed: bool,
    pub(crate) section_count: i64,
    pub(crate) parse_version: i64,
}

#[derive(Deserialize)]
pub(crate) struct SectionInput {
    pub(crate) locator: String,
    #[serde(default)]
    pub(crate) title: String,
    pub(crate) content: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct NoteDraft {
    pub(crate) content: String,
    pub(crate) updated_at: String,
}

fn locator_tag(kind: &str) -> &'static str {
    match kind {
        "pdf" => "page",
        "pptx" => "slide",
        "docx" => "block",
        _ => "offset",
    }
}

pub(crate) fn locator_for_kind(kind: &str, locator: &str) -> bool {
    let Some((tag, number)) = locator.split_once(':') else {
        return false;
    };
    if tag != locator_tag(kind)
        || number.is_empty()
        || number.len() > 10
        || !number.bytes().all(|byte| byte.is_ascii_digit())
        || (number.len() > 1 && number.starts_with('0'))
    {
        return false;
    }
    let Ok(value) = number.parse::<u64>() else {
        return false;
    };
    match tag {
        "page" | "slide" => (1..=2_000_000).contains(&value),
        _ => value <= 20_000_000,
    }
}

pub(crate) fn locator_label(kind: &str, locator: &str) -> String {
    let value = locator
        .split_once(':')
        .and_then(|(_, number)| number.parse::<u64>().ok());
    match (kind, value) {
        ("pdf", Some(number)) => format!("第 {number} 页"),
        ("pptx", Some(number)) => format!("第 {number} 张"),
        ("docx", Some(number)) => format!("第 {} 段", number + 1),
        (_, Some(number)) => format!("文本第 {number} 字"),
        _ => "文档位置".to_string(),
    }
}

fn default_bookmark_title(kind: &str, locator: &str) -> String {
    locator_label(kind, locator)
}

fn clean_title(title: &str) -> Res<String> {
    let trimmed = title.trim();
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("书签标题包含无效字符".into());
    }
    Ok(trimmed.chars().take(120).collect())
}

fn get_bookmarks(c: &Connection, id: &str) -> Res<Vec<Bookmark>> {
    let mut q = c
        .prepare(
            "SELECT id,material_id,title,locator,created_at FROM material_bookmarks
             WHERE material_id=?1 ORDER BY created_at ASC, id ASC",
        )
        .map_err(err)?;
    q.query_map([id], |r| {
        Ok(Bookmark {
            id: r.get(0)?,
            material_id: r.get(1)?,
            title: r.get(2)?,
            locator: r.get(3)?,
            created_at: r.get(4)?,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn get_state(c: &Connection, id: &str) -> Res<ReadingState> {
    let (_digest, _kind) = active(c, id)?;
    let progress = c
        .query_row(
            "SELECT material_id,locator,zoom,updated_at FROM material_reading_progress WHERE material_id=?1",
            [id],
            |r| {
                Ok(Progress {
                    material_id: r.get(0)?,
                    locator: r.get(1)?,
                    zoom: r.get(2)?,
                    updated_at: r.get(3)?,
                })
            },
        )
        .optional()
        .map_err(err)?;
    let bookmarks = get_bookmarks(c, id)?;
    let state: Option<(i64, i64)> = c
        .query_row(
            "SELECT parse_version,section_count FROM material_index_state WHERE material_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(err)?;
    let indexed = state.is_some_and(|(version, _)| version == PARSE_VERSION);
    let section_count = state.map(|(_, count)| count).unwrap_or(0);
    Ok(ReadingState {
        progress,
        bookmarks,
        indexed,
        section_count,
        parse_version: PARSE_VERSION,
    })
}

pub(crate) fn save_progress(c: &Connection, id: &str, locator: &str, zoom: f64) -> Res<()> {
    let (_digest, kind) = active(c, id)?;
    if !locator_for_kind(&kind, locator) {
        return Err("阅读位置无效，请刷新后重试".into());
    }
    if !zoom.is_finite() || !(0.5..=3.0).contains(&zoom) {
        return Err("缩放比例需在 50% 到 300% 之间".into());
    }
    c.execute(
        "INSERT INTO material_reading_progress(material_id,locator,zoom,updated_at)
         VALUES(?1,?2,?3,?4)
         ON CONFLICT(material_id) DO UPDATE SET
           locator=excluded.locator,zoom=excluded.zoom,updated_at=excluded.updated_at",
        params![id, locator, zoom, now()],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn add_bookmark(c: &Connection, id: &str, title: &str, locator: &str) -> Res<Bookmark> {
    let (_digest, kind) = active(c, id)?;
    if !locator_for_kind(&kind, locator) {
        return Err("书签位置无效，请刷新后重试".into());
    }
    let title = clean_title(title)?;
    let title = if title.is_empty() {
        default_bookmark_title(&kind, locator)
    } else {
        title
    };
    let count: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM material_bookmarks WHERE material_id=?1",
            [id],
            |r| r.get(0),
        )
        .map_err(err)?;
    if count >= MAX_BOOKMARKS {
        return Err("单份资料最多保存 500 个书签".into());
    }
    let bookmark = Bookmark {
        id: uuid(),
        material_id: id.to_string(),
        title,
        locator: locator.to_string(),
        created_at: now(),
    };
    c.execute(
        "INSERT INTO material_bookmarks(id,material_id,title,locator,created_at)
         VALUES(?1,?2,?3,?4,?5)",
        params![
            bookmark.id,
            bookmark.material_id,
            bookmark.title,
            bookmark.locator,
            bookmark.created_at
        ],
    )
    .map_err(err)?;
    Ok(bookmark)
}

pub(crate) fn delete_bookmark(c: &Connection, bookmark_id: &str) -> Res<()> {
    let changed = c
        .execute("DELETE FROM material_bookmarks WHERE id=?1", [bookmark_id])
        .map_err(err)?;
    if changed == 0 {
        return Err("书签不存在或已删除".into());
    }
    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct Extraction {
    pub digest: String,
    pub total: usize,
    pub visited: usize,
}

#[cfg(test)]
pub(crate) fn index_sections(c: &Connection, id: &str, sections: Vec<SectionInput>) -> Res<i64> {
    write_index(c, id, sections, None)
}
pub(crate) fn write_index(
    c: &Connection,
    id: &str,
    sections: Vec<SectionInput>,
    report: Option<Extraction>,
) -> Res<i64> {
    let (digest, kind) = active(c, id)?;
    if sections.len() > MAX_SECTIONS {
        return Err("资料分段超过 20000 个，无法建立全文索引".into());
    }
    let mut total = 0usize;
    let mut rows = Vec::with_capacity(sections.len());
    for section in sections {
        if !locator_for_kind(&kind, &section.locator) {
            return Err("资料分段定位无效".into());
        }
        let content = section.content.trim();
        if content.is_empty() {
            continue;
        }
        if content.len() > MAX_SECTION_BYTES {
            return Err("单个分段内容过大，无法建立全文索引".into());
        }
        total += content.len();
        if total > MAX_CONTENT_BYTES {
            return Err("资料文本超过 16 MB 的索引上限".into());
        }
        let title: String = section
            .title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_TITLE_CHARS)
            .collect();
        rows.push((section.locator, title, content.to_string()));
    }
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    if active(&tx, id)?.0 != digest {
        return Err("原件已变化，请重新建立索引".into());
    }
    tx.execute(
        "DELETE FROM material_extraction_state WHERE material_id=?1",
        [id],
    )
    .map_err(err)?;
    if let Some(r) = report {
        if r.digest != digest
            || r.total < r.visited
            || r.total > 20_000_000
            || r.visited > 20_000_000
        {
            return Err("资料提取范围已过期或无效".into());
        }
        let mut missing = Vec::new();
        if matches!(kind.as_str(), "pdf" | "pptx" | "docx") {
            let start = usize::from(kind != "docx");
            if r.visited > MAX_SECTIONS {
                return Err("资料页或段数超出索引上限，请拆分文件".into());
            }
            let mut seen = vec![false; r.visited];
            for (locator, _, _) in &rows {
                let n = locator
                    .split_once(':')
                    .and_then(|(_, s)| s.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(start))
                    .ok_or("定位异常")?;
                *seen.get_mut(n).ok_or("定位超出原件范围")? = true;
            }
            missing.extend(
                seen.iter()
                    .enumerate()
                    .filter_map(|(i, ok)| (!ok).then_some(i + start)),
            );
        }
        let chars: usize = rows.iter().map(|(_, _, s)| s.chars().count()).sum();
        tx.execute(
            "INSERT INTO material_extraction_state VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                id,
                digest,
                PARSE_VERSION,
                locator_tag(&kind),
                r.total as i64,
                r.visited as i64,
                serde_json::to_string(&missing).map_err(err)?,
                rows.len() as i64,
                chars as i64,
                uuid(),
                now()
            ],
        )
        .map_err(err)?;
    }
    tx.execute("DELETE FROM material_sections WHERE material_id=?1", [id])
        .map_err(err)?;
    for (seq, (locator, title, content)) in rows.iter().enumerate() {
        tx.execute(
            "INSERT INTO material_sections(material_id,seq,locator,title,content,parse_version,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                id,
                seq as i64,
                locator,
                title,
                content,
                PARSE_VERSION,
                now()
            ],
        )
        .map_err(err)?;
    }
    tx.execute(
        "INSERT INTO material_index_state(material_id,parse_version,section_count,updated_at)
         VALUES(?1,?2,?3,?4)
         ON CONFLICT(material_id) DO UPDATE SET
           parse_version=excluded.parse_version,
           section_count=excluded.section_count,
           updated_at=excluded.updated_at",
        params![id, PARSE_VERSION, rows.len() as i64, now()],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    outline::task::invalidate(Some(id));
    Ok(rows.len() as i64)
}

pub(crate) fn clear_sections(c: &Connection, id: &str) -> Res<()> {
    let (_digest, _kind) = active(c, id)?;
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    tx.execute("DELETE FROM material_sections WHERE material_id=?1", [id])
        .map_err(err)?;
    tx.execute("DELETE FROM material_ocr_pages WHERE material_id=?1", [id])
        .map_err(err)?;
    tx.execute(
        "DELETE FROM material_extraction_state WHERE material_id=?1",
        [id],
    )
    .map_err(err)?;
    tx.execute(
        "DELETE FROM material_index_state WHERE material_id=?1",
        [id],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    outline::task::invalidate(Some(id));
    Ok(())
}

pub(crate) fn get_draft(c: &Connection, id: &str) -> Res<Option<NoteDraft>> {
    let (_digest, _kind) = active(c, id)?;
    c.query_row(
        "SELECT content,updated_at FROM material_note_drafts WHERE material_id=?1",
        [id],
        |r| {
            Ok(NoteDraft {
                content: r.get(0)?,
                updated_at: r.get(1)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

pub(crate) fn save_draft(c: &Connection, id: &str, content: &str) -> Res<String> {
    let (_digest, _kind) = active(c, id)?;
    if content.len() > MAX_DRAFT_BYTES {
        return Err("分屏笔记草稿超过 2 MB，请精简后再保存".into());
    }
    let stamp = now();
    c.execute(
        "INSERT INTO material_note_drafts(material_id,content,updated_at)
         VALUES(?1,?2,?3)
         ON CONFLICT(material_id) DO UPDATE SET
           content=excluded.content,updated_at=excluded.updated_at",
        params![id, content, stamp],
    )
    .map_err(err)?;
    Ok(stamp)
}

#[tauri::command]
pub fn get_material_reading_state(app: AppHandle, id: String) -> Result<ReadingState, String> {
    get_state(&db::get_connection(&app)?, &id)
}

#[tauri::command]
pub fn save_material_progress(
    app: AppHandle,
    id: String,
    locator: String,
    zoom: f64,
) -> Result<(), String> {
    save_progress(&db::get_connection(&app)?, &id, &locator, zoom)
}

#[tauri::command]
pub fn add_material_bookmark(
    app: AppHandle,
    id: String,
    title: String,
    locator: String,
) -> Result<Bookmark, String> {
    add_bookmark(&db::get_connection(&app)?, &id, &title, &locator)
}

#[tauri::command]
pub fn delete_material_bookmark(app: AppHandle, bookmark_id: String) -> Result<(), String> {
    delete_bookmark(&db::get_connection(&app)?, &bookmark_id)
}

#[tauri::command]
pub fn index_material_sections(
    app: AppHandle,
    id: String,
    sections: Vec<SectionInput>,
    report: Option<Extraction>,
) -> Result<i64, String> {
    write_index(&db::get_connection(&app)?, &id, sections, report)
}

#[tauri::command]
pub fn clear_material_sections(app: AppHandle, id: String) -> Result<(), String> {
    clear_sections(&db::get_connection(&app)?, &id)
}

#[tauri::command]
pub fn get_material_note_draft(app: AppHandle, id: String) -> Result<Option<NoteDraft>, String> {
    get_draft(&db::get_connection(&app)?, &id)
}

#[tauri::command]
pub fn save_material_note_draft(
    app: AppHandle,
    id: String,
    content: String,
) -> Result<String, String> {
    save_draft(&db::get_connection(&app)?, &id, &content)
}
