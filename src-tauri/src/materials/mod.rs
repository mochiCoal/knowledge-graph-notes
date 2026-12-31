pub(crate) mod archive;
pub(crate) mod convert;
pub(crate) mod links;
pub(crate) mod reading;
pub(crate) mod jobs;
pub(crate) mod ocr;
pub(crate) mod outline;
pub(crate) mod study;
pub(crate) mod structure;
#[cfg(test)]
mod links_tests;
#[cfg(test)]
mod tests;
use crate::{commands::course, db, review::trash};
pub(crate) use archive::{attach_course, pack, read_course, unpack, write_course};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

type Res<T> = Result<T, String>;
const LIMIT: u64 = 100 * 1024 * 1024;
const CHUNK: usize = 1024 * 1024;
pub(crate) static FILES: Mutex<()> = Mutex::new(());
fn err(e: impl std::fmt::Display) -> String {
    format!("资料操作失败，{e}")
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
fn uuid() -> String {
    Uuid::new_v4().to_string()
}
fn valid_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn valid_kind(s: &str) -> bool {
    matches!(s, "pdf" | "docx" | "pptx" | "md" | "txt")
}
fn name_ok(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= 255
        && !s
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !matches!(s, "." | "..")
}
fn root(db: &Path) -> PathBuf {
    db.with_file_name("materials")
}
fn file(base: &Path, key: &str) -> Res<PathBuf> {
    if !valid_key(key) {
        return Err("无效的资料标识".into());
    }
    Ok(base.join("originals").join(key))
}
fn stage(base: &Path, id: &str) -> Res<PathBuf> {
    if !Uuid::parse_str(id).is_ok_and(|x| x.to_string() == id) {
        return Err("无效的暂存编号".into());
    }
    Ok(base.join("staging").join(id))
}
fn digest(path: &Path) -> Res<String> {
    let mut input = fs::File::open(path).map_err(|_| "原件缺失，请重新关联文件")?;
    let mut hash = Sha256::new();
    std::io::copy(&mut input, &mut hash).map_err(err)?;
    Ok(format!("{:x}", hash.finalize()))
}
// 边复制边校验。文本校验在分块边界保留尚未完整的 UTF-8 字符。
fn copy_checked(kind: &str, mut input: impl Read, mut output: impl Write) -> Res<(String, u64)> {
    if !valid_kind(kind) {
        return Err("请选择 PDF、DOCX、PPTX、MD 或 TXT，旧版 Office 请先另存为新格式".into());
    }
    let marker: &[u8] = match kind {
        "docx" => b"word/document.xml",
        "pptx" => b"ppt/presentation.xml",
        "pdf" => b"%%EOF",
        _ => b"",
    };
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; CHUNK + 32];
    let (mut size, mut carry, mut found) = (0u64, 0usize, false);
    let mut head: Vec<u8> = Vec::new();
    loop {
        let n = input.read(&mut buffer[carry..]).map_err(err)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > LIMIT {
            return Err("文件超过 100 MB".into());
        }
        let fresh = &buffer[carry..carry + n];
        head.extend(fresh.iter().take(5 - head.len()));
        output.write_all(fresh).map_err(err)?;
        hash.update(fresh);
        let end = carry + n;
        let data = &buffer[..end];
        if marker.is_empty() {
            if data.contains(&0) {
                return Err("请选择 UTF-8 编码文本".into());
            }
            carry = match std::str::from_utf8(data) {
                Ok(_) => 0,
                Err(e) if e.error_len().is_none() => end - e.valid_up_to(),
                _ => return Err("请选择 UTF-8 编码文本".into()),
            };
        } else {
            if !found {
                found = data.windows(marker.len()).any(|s| s == marker)
            }
            carry = end.min(marker.len() - 1);
        }
        buffer.copy_within(end - carry..end, 0);
    }
    if size == 0 {
        return Err("文件为空".into());
    }
    match kind {
        "pdf" if !head.starts_with(b"%PDF-") || !found => {
            return Err("PDF 文件格式错误或不完整".into());
        }
        "docx" | "pptx" if !head.starts_with(b"PK\x03\x04") || !found => {
            return Err("Office 格式不符、文件损坏或已加密".into());
        }
        "txt" | "md" if carry > 0 => return Err("请选择 UTF-8 编码文本".into()),
        _ => (),
    }
    Ok((format!("{:x}", hash.finalize()), size))
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Item {
    id: String,
    name: String,
    original: String,
    #[serde(default)]
    original_only: bool,
    #[serde(default)]
    missing: bool,
    kind: String,
    digest: String,
    size: u64,
    course_id: Option<String>,
    course_name: Option<String>,
    created_at: String,
    expire_at: Option<String>,
}
pub(crate) fn item_ids(items: &[Item]) -> std::collections::HashSet<String> {
    items.iter().map(|item| item.id.clone()).collect()
}
fn list(conn: &Connection, deleted: bool) -> Res<Vec<Item>> {
    let mut q = conn
        .prepare(
            "SELECT m.id,m.name,m.original,m.kind,m.digest,m.size,
         coalesce(m.course_id,m.previous_course),coalesce(c.name,m.previous_name),
         m.created_at,m.expire_at,m.original_only
         FROM materials m LEFT JOIN courses c ON m.course_id=c.id
         WHERE m.batch_id IS NULL AND (m.expire_at IS NOT NULL)=?1 ORDER BY m.created_at DESC",
        )
        .map_err(err)?;
    q.query_map([deleted], |r| {
        Ok(Item {
            id: r.get(0)?,
            name: r.get(1)?,
            original: r.get(2)?,
            kind: r.get(3)?,
            digest: r.get(4)?,
            size: r.get::<_, i64>(5)? as u64,
            course_id: r.get(6)?,
            course_name: r.get(7)?,
            created_at: r.get(8)?,
            expire_at: r.get(9)?,
            original_only: r.get(10)?,
            missing: false,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}
fn insert(c: &Connection, i: &Item, target: &str) -> Res<()> {
    if !valid_key(&i.digest)
        || !valid_kind(&i.kind)
        || !name_ok(&i.name)
        || !name_ok(&i.original)
        || !(1..=LIMIT).contains(&i.size)
    {
        return Err("资料信息无效".into());
    }
    c.execute(
        "INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at,original_only)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8,?9)",
        params![i.id,target,i.name,i.original,i.kind,i.size as i64,i.digest,now(),i.original_only],
    ).map_err(err)?;
    Ok(())
}
fn prepare(base: &Path, source: &Path) -> Res<Item> {
    prepare_with(base, source, convert::find_converter())
}
fn prepare_with(base: &Path, source: &Path, converter: Option<PathBuf>) -> Res<Item> {
    let original = source
        .file_name()
        .and_then(|x| x.to_str())
        .filter(|s| name_ok(s))
        .ok_or("文件名无效")?
        .to_owned();
    let ext = source
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_lowercase();
    let meta = source.metadata().map_err(|_| "无法读取文件，请重新选择")?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("仅支持不超过 100 MB 的普通文件".into());
    }
    let id = uuid();
    let dest = stage(base, &id)?;
    fs::create_dir_all(dest.parent().unwrap()).map_err(err)?;
    let mut temp_dir: Option<PathBuf> = None;
    let result = (|| {
        let (kind, item_name, item_original, input_path): (String, String, String, PathBuf) =
            if let Some(target) = convert::converter_target(&ext) {
                let converter = converter.filter(|path| path.is_file()).ok_or(
                    "旧版 Office 格式需要本地转换组件（LibreOffice），未检测到转换组件。请另存为 DOCX、PPTX 或 PDF 后再导入",
                )?;
                let dir = std::env::temp_dir().join(format!("kgn-office-{}", uuid()));
                fs::create_dir_all(&dir).map_err(err)?;
                temp_dir = Some(dir.clone());
                let input = dir.join(format!("input.{ext}"));
                fs::copy(source, &input).map_err(|_| "无法读取文件，请重新选择".to_string())?;
                let converted = convert::convert_legacy(&ext, &input, &dir, &converter)?;
                let stem = source
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .filter(|value| name_ok(value))
                    .ok_or("文件名无效")?;
                let name = format!("{stem}.{target}");
                (target.to_string(), name.clone(), name, converted)
            } else {
                (ext.clone(), original.clone(), original.clone(), source.to_path_buf())
            };
        let (digest, size) = copy_checked(
            &kind,
            fs::File::open(&input_path).map_err(err)?,
            fs::File::create(&dest).map_err(err)?,
        )?;
        let item = Item {
            id,
            name: item_name,
            original: item_original,
            kind,
            digest,
            size,
            original_only: false,
            missing: false,
            course_id: None,
            course_name: None,
            created_at: now(),
            expire_at: None,
        };
        fs::write(
            dest.with_extension("json"),
            serde_json::to_vec(&item).map_err(err)?,
        )
        .map_err(err)?;
        Ok(item)
    })();
    if let Some(dir) = temp_dir {
        let _ = fs::remove_dir_all(dir);
    }
    if result.is_err() {
        discard(&dest)
    }
    result
}
fn discard(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("json"));
}
fn staged(base: &Path, id: &str) -> Res<Item> {
    let p = stage(base, id)?;
    let i: Item = serde_json::from_slice(
        &fs::read(p.with_extension("json")).map_err(|_| "暂存已过期，请重新选择")?,
    )
    .map_err(err)?;
    if i.id != id || digest(&p)? != i.digest {
        return Err("暂存文件已改变，请重新选择".into());
    }
    Ok(i)
}
// 原件以摘要寻址。先记录待清理键，写入中断后由启动清理核对数据库引用。
fn install(c: &Connection, base: &Path, src: &Path, key: &str) -> Res<()> {
    let dest = file(base, key)?;
    if dest.exists() && digest(&dest)? == key {
        return Ok(());
    }
    c.execute("INSERT OR IGNORE INTO material_gc VALUES(?1)", [key])
        .map_err(err)?;
    fs::create_dir_all(dest.parent().unwrap()).map_err(err)?;
    let tmp = stage(base, &uuid())?;
    fs::create_dir_all(tmp.parent().unwrap()).map_err(err)?;
    let result = (|| {
        fs::copy(src, &tmp).map_err(err)?;
        if digest(&tmp)? != key {
            return Err("资料摘要校验失败".into());
        }
        fs::rename(&tmp, dest).map_err(err)
    })();
    let _ = fs::remove_file(tmp);
    result
}
pub(crate) fn collect(c: &Connection, base: &Path) -> Res<()> {
    let _guard = FILES.lock().map_err(err)?;
    let mut q = c.prepare("SELECT digest FROM material_gc").map_err(err)?;
    let keys = q
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    for k in keys {
        if !c
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM materials WHERE digest=?1)",
                [&k],
                |r| r.get::<_, bool>(0),
            )
            .map_err(err)?
        {
            let path = file(base, &k)?;
            if path.exists() && fs::remove_file(path).is_err() {
                continue;
            }
        }
        c.execute("DELETE FROM material_gc WHERE digest=?1", [k])
            .map_err(err)?;
    }
    Ok(())
}
pub(crate) fn startup(db: &Path) -> Res<()> {
    let base = root(db);
    for dir in ["staging", "external"] {
        if let Ok(files) = fs::read_dir(base.join(dir)) {
            for e in files.flatten() {
                let p = e.path();
                if p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| Uuid::parse_str(s).is_ok())
                {
                    if dir == "staging" && e.file_type().is_ok_and(|ty| ty.is_dir()) {
                        // 恢复中断时只清理该次暂存的摘要文件，保留其他内容。
                        if let Ok(children) = fs::read_dir(&p) {
                            for child in children.flatten() {
                                if child.file_name().to_str().is_some_and(valid_key) {
                                    let _ = fs::remove_file(child.path());
                                }
                            }
                        }
                        let _ = fs::remove_dir(&p);
                    } else {
                        let _ = fs::remove_file(p);
                    }
                }
            }
        }
    }
    collect(&db::open_connection(db)?, &base)
}
#[derive(Deserialize)]
pub struct Commit {
    id: String,
    target: Option<String>,
    course: String,
    description: String,
    name: String,
    keep: bool,
    original_only: bool,
}
fn commit(c: &Connection, base: &Path, input: Commit) -> Res<String> {
    let _guard = FILES.lock().map_err(err)?;
    if let Some(id) = c
        .query_row(
            "SELECT course_id FROM materials WHERE id=?1 AND course_id IS NOT NULL",
            [&input.id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(err)?
    {
        return Ok(id);
    }
    let mut item = staged(base, &input.id)?;
    item.original_only = input.original_only;
    item.name = input.name.trim().to_owned();
    let p = stage(base, &input.id)?;
    install(c, base, &p, &item.digest)?;
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    let target = if let Some(id) = input.target {
        if course::find_course(&tx, &id)?.is_none() {
            return Err("课程已失效，请重新选课".into());
        }
        id
    } else {
        let (name, desc) = course::validate_course_input(&input.course, &input.description)?;
        course::ensure_name_available(&tx, &name, None)?;
        let id = uuid();
        tx.execute(
            "INSERT INTO courses(id,name,description,created_at,updated_at) VALUES(?1,?2,?3,?4,?4)",
            params![id, name, desc, now()],
        )
        .map_err(err)?;
        id
    };
    let duplicate = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM materials
         WHERE course_id=?1 AND (digest=?2 OR name=?3 COLLATE NOCASE))",
            params![target, item.digest, item.name],
            |r| r.get::<_, bool>(0),
        )
        .map_err(err)?;
    if !input.keep && duplicate {
        return Err("已有同名或相同内容资料，请改名或选择保留副本".into());
    }
    insert(&tx, &item, &target)?;
    tx.commit().map_err(err)?;
    discard(&p);
    Ok(target)
}
#[tauri::command]
pub async fn prepare_material_import(app: AppHandle, path: String) -> Result<Item, String> {
    let base = root(&db::database_path(&app)?);
    tauri::async_runtime::spawn_blocking(move || prepare(&base, Path::new(&path)))
        .await
        .map_err(err)?
}
#[tauri::command]
pub async fn commit_material_import(app: AppHandle, input: Commit) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = db::get_connection(&app)?;
        let base = root(&db::database_path(&app)?);
        let new = input.target.is_none();
        let result = commit(&c, &base, input);
        let _ = collect(&c, &base);
        if new && let Ok(id) = &result {
            let service = app.try_state::<crate::rag::indexer::IndexService>();
            let _ = crate::rag::hooks::on_course_changed(&c, id, &[], &[], service.as_deref());
        }
        result
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub fn cancel_material_import(app: AppHandle, id: String) -> Result<(), String> {
    discard(&stage(&root(&db::database_path(&app)?), &id)?);
    Ok(())
}
#[tauri::command]
pub fn list_materials(app: AppHandle, deleted: bool) -> Result<Vec<Item>, String> {
    let c = db::get_connection(&app)?;
    collect(&c, &root(&db::database_path(&app)?))?;
    let base = root(&db::database_path(&app)?);
    let mut rows = list(&c, deleted)?;
    for row in &mut rows {
        row.missing = !file(&base, &row.digest)?.is_file();
    }
    Ok(rows)
}
fn active(c: &Connection, id: &str) -> Res<(String, String)> {
    c.query_row(
        "SELECT digest,kind FROM materials WHERE id=?1 AND course_id IS NOT NULL",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|_| "资料已移除".to_owned())
}
#[tauri::command]
pub async fn read_material(
    app: AppHandle,
    id: String,
    temporary: bool,
    offset: u64,
) -> Result<tauri::ipc::Response, String> {
    let base = root(&db::database_path(&app)?);
    let path = if temporary {
        stage(&base, &id)?
    } else {
        file(&base, &active(&db::get_connection(&app)?, &id)?.0)?
    };
    let mut f = fs::File::open(path).map_err(|_| "原件缺失，请重新关联文件")?;
    f.seek(SeekFrom::Start(offset)).map_err(err)?;
    let mut b = Vec::new();
    f.take(CHUNK as u64).read_to_end(&mut b).map_err(err)?;
    Ok(tauri::ipc::Response::new(b))
}
fn change(c: &Connection, id: &str, action: &str, value: &str) -> Res<()> {
    match action {
        "move" | "restore" => {
            let target = value.trim();
            let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM courses WHERE id=?1)",
                    [target],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !exists {
                return Err("目标课程不存在，请刷新后重试".into());
            }
            let n = if action == "move" {
                tx.execute(
                    "UPDATE materials SET course_id=?2,updated_at=?3 WHERE id=?1 AND course_id IS NOT NULL",
                    params![id, target, now()],
                )
            } else {
                tx.execute(
                    "UPDATE materials SET course_id=?2,previous_course=NULL,previous_name=NULL,
                     expire_at=NULL,updated_at=?3 WHERE id=?1 AND julianday(expire_at)>julianday('now')",
                    params![id, target, now()],
                )
            }
            .map_err(err)?;
            if n == 0 {
                return Err("资料已失效，请刷新".into());
            }
            links::cleanup_material_course_links(&tx, id, target)?;
            tx.commit().map_err(err)?;
            return Ok(());
        }
        _ => {}
    }
    let n = match action {
        "rename" if name_ok(value) => c.execute(
            "UPDATE materials SET name=?2,updated_at=?3 WHERE id=?1 AND course_id IS NOT NULL",
            params![id, value, now()],
        ),
        "trash" => {
            let expiry =
                trash::compute_expire_at(chrono::Utc::now(), trash::select_retention_days(c)?);
            c.execute(
                "UPDATE materials SET previous_course=course_id,
                   previous_name=(SELECT name FROM courses WHERE id=materials.course_id),
                   course_id=NULL,expire_at=?2 WHERE id=?1 AND course_id IS NOT NULL",
                params![id, trash::format_utc(expiry)],
            )
        }
        "purge" => c.execute(
            "DELETE FROM materials WHERE id=?1 AND expire_at IS NOT NULL",
            [id],
        ),
        _ => return Err("请检查文件名或操作类型".into()),
    }
    .map_err(err)?;
    if n == 0 {
        return Err("资料已失效，请刷新".into());
    }
    Ok(())
}
#[tauri::command]
pub async fn manage_material(
    app: AppHandle,
    id: String,
    action: String,
    value: String,
) -> Result<(), String> {
    let c = db::get_connection(&app)?;
    let base = root(&db::database_path(&app)?);
    match action.as_str() {
        "open" | "export" | "repair" => {
            let (key, kind) = active(&c, &id)?;
            if !valid_kind(&kind) {
                return Err("不支持此类型".into());
            }
            let source = file(&base, &key)?;
            if action == "repair" {
                let _guard = FILES.lock().map_err(err)?;
                let p = Path::new(&value);
                if digest(p)? != key {
                    return Err("文件与原件内容不一致，请重新选择".into());
                }
                return install(&c, &base, p, &key);
            }
            let external = action == "open";
            let dest = if external {
                let dir = base.join("external");
                fs::create_dir_all(&dir).map_err(err)?;
                dir.join(format!("{}.{}", uuid(), kind))
            } else {
                PathBuf::from(value)
            };
            if !dest
                .extension()
                .and_then(|x| x.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(&kind))
            {
                return Err(format!("请保存为 .{kind} 文件"));
            }
            fs::copy(source, &dest).map_err(err)?;
            if external {
                app.opener()
                    .open_path(dest.to_string_lossy().to_string(), None::<&str>)
                    .map_err(|_| "无法打开，请导出原件后查看")?
            }
        }
        _ => {
            change(&c, &id, &action, value.trim())?;
            if matches!(action.as_str(),"trash"|"purge"|"move"){
                study::execute::invalidate(Some(&id));
                study::checkpoint::cleanup(&db::database_path(&app)?,false)?;
            }
            collect(&c, &base)?;
        }
    }
    Ok(())
}
