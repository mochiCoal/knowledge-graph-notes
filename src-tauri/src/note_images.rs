//! 笔记、历史版本与复习卡共用不可变的图片附件。正文仅保存相对路径。
use crate::models::course_transfer::{CoursePackage, PackageNote};
use base64::{Engine, engine::general_purpose::STANDARD};
use pulldown_cmark::{Event, Options, Parser, Tag};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::{
    AppHandle,
    http::Response,
    ipc::{InvokeBody, Request},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const SIZE_ERROR: &str = "单张图片不能超过 16 MB";
const FORMAT_ERROR: &str = "请选择 PNG、JPEG、GIF 或 WebP 图片";

fn extension(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.len() > MAX_BYTES {
        return Err(SIZE_ERROR.into());
    }
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        Ok("png")
    } else if bytes.len() >= 12 && bytes.starts_with(b"\xff\xd8\xff") {
        Ok("jpg")
    } else if bytes.len() >= 13 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        Ok("gif")
    } else if bytes.len() >= 20 && bytes.starts_with(b"RIFF") && &bytes[8..15] == b"WEBPVP8" {
        Ok("webp")
    } else {
        Err(FORMAT_ERROR.into())
    }
}

fn filename(bytes: &[u8]) -> Result<String, String> {
    let ext = extension(bytes)?;
    Ok(format!("{:x}.{ext}", Sha256::digest(bytes)))
}

fn valid_name(name: &str) -> bool {
    name.split_once('.').is_some_and(|(id, ext)| {
        id.len() == 64
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && matches!(ext, "png" | "jpg" | "gif" | "webp")
    })
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|_| "找不到图片文件")?;
    if !meta.is_file() {
        return Err(FORMAT_ERROR.into());
    }
    if meta.len() > MAX_BYTES as u64 {
        return Err(SIZE_ERROR.into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|_| "读取图片失败，请检查文件权限")?;
    Ok(data)
}

fn store(dir: &Path, bytes: &[u8]) -> Result<String, String> {
    let name = filename(bytes)?;
    let mut pending = PendingImages::default();
    pending.write(dir, &name, bytes)?;
    pending.install()?;
    Ok(format!("attachments/{name}"))
}

#[cfg(test)]
pub(crate) fn test_image(db: &Path, bytes: &[u8]) -> String {
    store(&db.with_file_name("attachments"), bytes).unwrap()
}

#[tauri::command]
pub async fn save_note_image(app: AppHandle, request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(FORMAT_ERROR.into());
    };
    store(
        &crate::db::database_path(&app)?.with_file_name("attachments"),
        bytes,
    )
}

// 原生 WebView 拖放提供文件路径。只导入识别出的图片，不向前端返回任意文件内容。
#[tauri::command]
pub async fn import_note_image(app: AppHandle, path: String) -> Result<String, String> {
    let path = Path::new(&path);
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !path.is_absolute() || !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp") {
        return Err(FORMAT_ERROR.into());
    }
    store(
        &crate::db::database_path(&app)?.with_file_name("attachments"),
        &read_file(path)?,
    )
}

fn load(dir: &Path, name: &str) -> Option<Vec<u8>> {
    if !valid_name(name) {
        return None;
    }
    let bytes = read_file(&dir.join(name)).ok()?;
    (filename(&bytes).ok()? == name).then_some(bytes)
}

pub fn serve(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    let name = path.strip_prefix('/').unwrap_or(path);
    let bytes = crate::db::database_path(app)
        .ok()
        .and_then(|db| load(&db.with_file_name("attachments"), name));
    let Some(bytes) = bytes else {
        return Response::builder().status(404).body(Vec::new()).unwrap();
    };
    let mime = match name.rsplit('.').next() {
        Some("png") => "image/png",
        Some("jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        _ => "image/webp",
    };
    Response::builder()
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "private, max-age=31536000, immutable")
        .body(bytes)
        .unwrap()
}

fn references(content: &str) -> impl Iterator<Item = String> + '_ {
    Parser::new_ext(content, Options::ENABLE_TABLES | Options::ENABLE_MATH).filter_map(|event| {
        let Event::Start(Tag::Image { dest_url, .. }) = event else {
            return None;
        };
        let name = dest_url.strip_prefix("attachments/")?;
        valid_name(name).then(|| name.to_owned())
    })
}

/// 仅复制正文实际引用的附件。没有同名附件时不访问外部路径。
pub fn export_markdown(db: &Path, markdown: &Path, content: &str) -> Result<(), String> {
    let dir = db.with_file_name("attachments");
    let out = markdown.with_file_name("attachments");
    for name in references(content).collect::<BTreeSet<_>>() {
        let Some(data) = load(&dir, &name) else {
            return Err(format!("本地图片缺失或损坏，无法导出：{name}"));
        };
        if out.join(&name).exists() && load(&out, &name).is_none() {
            return Err(format!("目标文件夹存在同名文件，请更换导出位置：{name}"));
        }
        store(&out, &data)?;
    }
    Ok(())
}

fn archive_error(error: rusqlite::Error) -> String {
    format!("处理备份中的笔记图片失败：{error}")
}

/// 从已经裁剪完毕的数据库副本收集引用，不扫描整个附件目录。
fn database_names(copy: &Connection) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for (table, column) in [
        ("notes", "content"),
        ("note_versions", "content"),
        ("material_note_drafts", "content"),
        ("review_cards", "front_md"),
        ("review_cards", "back_md"),
    ] {
        if !copy.table_exists(None, table).map_err(archive_error)? {
            continue;
        }
        let mut stmt = copy
            .prepare(&format!(
                "SELECT {column} FROM {table} WHERE instr({column}, 'attachments/') > 0"
            ))
            .map_err(archive_error)?;
        let mut rows = stmt.query([]).map_err(archive_error)?;
        while let Some(row) = rows.next().map_err(archive_error)? {
            names.extend(references(&row.get::<_, String>(0).map_err(archive_error)?));
        }
    }
    Ok(names)
}

pub(crate) fn course_names(notes: &[PackageNote]) -> BTreeSet<String> {
    notes
        .iter()
        .filter(|note| note.content.contains("attachments/"))
        .flat_map(|note| references(&note.content))
        .collect()
}

fn image_dir(conn: &Connection) -> Result<PathBuf, String> {
    let db = conn
        .path()
        .filter(|p| !p.is_empty())
        .ok_or("找不到笔记图片目录")?;
    Ok(Path::new(db).with_file_name("attachments"))
}

fn required_image(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    load(dir, name).ok_or_else(|| format!("笔记图片缺失或已损坏，请检查附件：{name}"))
}

pub fn embed_json(conn: &Connection, package: &mut CoursePackage) -> Result<(), String> {
    let names = course_names(&package.notes);
    if names.is_empty() {
        return Ok(());
    }
    let dir = image_dir(conn)?;
    for name in names {
        let bytes = required_image(&dir, &name)?;
        package.note_images.insert(name, STANDARD.encode(bytes));
    }
    Ok(())
}

pub fn pack_course(
    conn: &Connection,
    out: &Connection,
    package: &CoursePackage,
) -> Result<(), String> {
    embed(out, &image_dir(conn)?, course_names(&package.notes))
}

pub fn pack_cloud(copy: &Connection, db: &Path) -> Result<(), String> {
    embed(
        copy,
        &db.with_file_name("attachments"),
        database_names(copy)?,
    )
}

pub fn pack(copy: &Connection, db: &Path) -> Result<(), String> {
    let dir = db.with_file_name("attachments");
    if !dir.is_dir() {
        return Ok(());
    }
    // 恢复前的本机安全副本允许保留旧笔记的失效链接，否则无法用备份找回缺失图片。
    let mut names = database_names(copy)?;
    names.retain(|name| dir.join(name).exists());
    embed(copy, &dir, names)
}

fn embed(copy: &Connection, dir: &Path, names: BTreeSet<String>) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    let tx = copy.unchecked_transaction().map_err(archive_error)?;
    tx.execute_batch("CREATE TABLE note_images_v1(name TEXT PRIMARY KEY, data BLOB NOT NULL)")
        .map_err(archive_error)?;
    for name in names {
        let bytes = required_image(dir, &name)?;
        tx.execute(
            "INSERT INTO note_images_v1 VALUES (?1,?2)",
            rusqlite::params![name, bytes],
        )
        .map_err(archive_error)?;
    }
    tx.commit().map_err(archive_error)
}

/// 每次只解码一张，整批校验通过后才将临时文件放到可显示的正式路径。
#[derive(Default)]
struct PendingImages(Vec<(PathBuf, PathBuf)>);

impl Drop for PendingImages {
    fn drop(&mut self) {
        for (temp, _) in &self.0 {
            let _ = fs::remove_file(temp);
        }
    }
}

impl PendingImages {
    fn stage(&mut self, dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
        if filename(bytes)? != name {
            return Err("笔记图片校验失败，附件已损坏或文件名不匹配".into());
        }
        self.write(dir, name, bytes)
    }

    fn write(&mut self, dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
        let dest = dir.join(name);
        if read_file(&dest).is_ok_and(|current| current == bytes) {
            return Ok(());
        }
        let temp = dir.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let mut file = fs::create_dir_all(dir)
            .and_then(|_| fs::File::create_new(&temp))
            .map_err(|e| format!("创建图片附件失败：{e}"))?;
        self.0.push((temp, dest));
        file.write_all(bytes)
            .map_err(|e| format!("写入图片附件失败：{e}"))
    }

    fn install(mut self) -> Result<(), String> {
        while let Some((temp, dest)) = self.0.last() {
            fs::rename(temp, dest).map_err(|e| format!("恢复图片附件失败：{e}"))?;
            self.0.pop();
        }
        Ok(())
    }
}

fn extract(
    source: &Connection,
    dir: &Path,
    mut expected: BTreeSet<String>,
    require_all: bool,
) -> Result<(), String> {
    let mut pending = PendingImages::default();
    let mut stmt = source
        .prepare("SELECT name, data FROM note_images_v1")
        .map_err(archive_error)?;
    let mut rows = stmt.query([]).map_err(archive_error)?;
    while let Some(row) = rows.next().map_err(archive_error)? {
        let name: String = row.get(0).map_err(archive_error)?;
        if !expected.remove(&name) {
            return Err("图片附件重复或未被笔记引用".into());
        }
        let bytes = row
            .get_ref(1)
            .map_err(archive_error)?
            .as_blob()
            .map_err(|_| "无效的图片数据")?;
        pending.stage(dir, &name, bytes)?;
    }
    if require_all && !expected.is_empty() {
        return Err("课程包中的笔记图片不完整".into());
    }
    pending.install()
}

pub fn restore_course(
    conn: &Connection,
    package: &CoursePackage,
    archive: Option<&Connection>,
) -> Result<(), String> {
    let names = course_names(&package.notes);
    if let Some(source) = archive {
        if !package.note_images.is_empty() {
            return Err("完整课程包的图片存储格式异常".into());
        }
        if source
            .table_exists(None, "note_images_v1")
            .map_err(archive_error)?
        {
            return extract(source, &image_dir(conn)?, names, true);
        }
    }
    // 旧版包没有图片字段，继续按原逻辑导入其 Markdown 正文。
    if package.version < 2 && package.note_images.is_empty() {
        return Ok(());
    }
    if !names.iter().eq(package.note_images.keys()) {
        return Err("课程包中的笔记图片与正文引用不匹配".into());
    }
    if names.is_empty() {
        return Ok(());
    }
    let dir = image_dir(conn)?;
    let mut pending = PendingImages::default();
    for (name, encoded) in &package.note_images {
        if encoded.len() > MAX_BYTES.div_ceil(3) * 4 {
            return Err(SIZE_ERROR.into());
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| "课程包中的图片编码无效")?;
        pending.stage(&dir, name, &bytes)?;
    }
    pending.install()
}

pub fn unpack(temp: &Path, db: &Path) -> Result<(), String> {
    let copy = crate::db::open_connection(temp)?;
    if !copy
        .table_exists(None, "note_images_v1")
        .map_err(archive_error)?
    {
        return Ok(());
    }
    extract(
        &copy,
        &db.with_file_name("attachments"),
        database_names(&copy)?,
        false,
    )?;
    copy.execute_batch("DROP TABLE note_images_v1; VACUUM;")
        .map_err(archive_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = include_bytes!("../icons/32x32.png");

    #[test]
    fn attachments_survive_reopen_and_deduplicate() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("attachments");
        let link = store(&dir, PNG).unwrap();
        assert_eq!(store(&dir, PNG).unwrap(), link);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let name = link.strip_prefix("attachments/").unwrap();
        assert_eq!(load(&dir, name).unwrap(), PNG);
        fs::write(dir.join(name), b"bad").unwrap();
        assert!(load(&dir, name).is_none());
        assert_eq!(store(&dir, PNG).unwrap(), link);
    }

    #[test]
    fn backup_and_export_keep_only_linked_images() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("test.db");
        let dir = db.with_file_name("attachments");
        let link = store(&dir, PNG).unwrap();
        store(&dir, include_bytes!("../icons/128x128.png")).unwrap();
        let note = format!("![图]({link}) :: $x^2$ #card");
        let export = root.path().join("export/test.md");
        export_markdown(&db, &export, &note).unwrap();
        assert_eq!(fs::read(export.parent().unwrap().join(&link)).unwrap(), PNG);
        let temp = root.path().join("copy.db");
        let conn = Connection::open(&temp).unwrap();
        conn.execute_batch("CREATE TABLE notes(content TEXT)")
            .unwrap();
        conn.execute("INSERT INTO notes VALUES (?1)", [&note])
            .unwrap();
        pack(&conn, &db).unwrap();
        drop(conn);
        let restore = root.path().join("restore");
        unpack(&temp, &restore.join("test.db")).unwrap();
        assert_eq!(fs::read(restore.join(link)).unwrap(), PNG);
        assert_eq!(
            fs::read_dir(restore.join("attachments")).unwrap().count(),
            1
        );
    }

    #[test]
    fn refuses_non_images_oversize_and_external_paths() {
        assert!(extension(b"<svg onload=alert(1)>").is_err());
        assert!(extension(&vec![0; MAX_BYTES + 1]).is_err());
        assert!(!valid_name(&format!("../{}.png", "a".repeat(64))));
        assert!(!valid_name(&format!("{}.svg", "a".repeat(64))));
        assert!(!valid_name("knowledge_graph.db"));
    }
}
