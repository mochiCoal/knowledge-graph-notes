use super::*;
use crate::models::course_transfer::CoursePackage;
use std::collections::{BTreeMap, HashMap};

type Keys = BTreeMap<String, u64>;
fn manifest(c: &Connection) -> Res<Keys> {
    let mut keys = Keys::new();
    if !c.table_exists(None, "materials").map_err(err)? {
        return Ok(keys);
    }
    let mut q = c
        .prepare("SELECT digest,size,kind FROM materials")
        .map_err(err)?;
    let mut rows = q.query([]).map_err(err)?;
    while let Some(r) = rows.next().map_err(err)? {
        let key: String = r.get(0).map_err(err)?;
        let size: u64 = r.get::<_, i64>(1).map_err(err)? as u64;
        let kind: String = r.get(2).map_err(err)?;
        if !valid_key(&key)
            || !valid_kind(&kind)
            || !(1..=LIMIT).contains(&size)
            || keys.insert(key, size).is_some_and(|s| s != size)
        {
            return Err("资料清单无效".into());
        }
    }
    Ok(keys)
}

fn embed(c: &Connection, base: &Path, keys: Keys) -> Res<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let tx = c.unchecked_transaction().map_err(err)?;
    tx.execute_batch("CREATE TABLE material_chunks_v1(digest TEXT,seq INTEGER,data BLOB,PRIMARY KEY(digest,seq)) WITHOUT ROWID;").map_err(err)?;
    let mut buffer = vec![0; CHUNK];
    for (key, size) in keys {
        let mut f = fs::File::open(file(base, &key)?).map_err(|_| "缺少资料原件，请先修复")?;
        let mut hash = Sha256::new();
        let mut read = 0u64;
        let mut seq = 0;
        loop {
            let n = f.read(&mut buffer).map_err(err)?;
            if n == 0 {
                break;
            }
            read += n as u64;
            if read > size {
                return Err("资料长度异常".into());
            }
            hash.update(&buffer[..n]);
            tx.execute(
                "INSERT INTO material_chunks_v1 VALUES(?1,?2,?3)",
                params![key, seq, &buffer[..n]],
            )
            .map_err(err)?;
            seq += 1;
        }
        if read != size || format!("{:x}", hash.finalize()) != key {
            return Err("原件校验失败，请重新关联".into());
        }
    }
    tx.commit().map_err(err)
}
fn extract(c: &Connection, base: &Path, keys: &Keys) -> Res<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let dir = base.join("staging").join(uuid());
    fs::create_dir_all(&dir).map_err(err)?;
    let result = (|| {
        let mut q = c
            .prepare("SELECT seq,data FROM material_chunks_v1 WHERE digest=?1 ORDER BY seq")
            .map_err(|_| "缺少原件数据，无法恢复资料")?;
        let mut total = 0;
        for (key, size) in keys {
            if !valid_key(key) || !(1..=LIMIT).contains(size) {
                return Err("无效的原件清单".into());
            }
            let mut f = fs::File::create(dir.join(key)).map_err(err)?;
            let mut rows = q.query([key]).map_err(err)?;
            let mut seq = 0;
            let mut written = 0;
            while let Some(row) = rows.next().map_err(err)? {
                let bytes = row.get_ref(1).map_err(err)?.as_blob().map_err(err)?;
                written += bytes.len() as u64;
                if row.get::<_, i64>(0).map_err(err)? != seq
                    || bytes.is_empty()
                    || bytes.len() > CHUNK
                    || written > *size
                {
                    return Err("资料分块异常".into());
                }
                f.write_all(bytes).map_err(err)?;
                seq += 1;
                total += 1;
            }
            drop(f);
            if written != *size || digest(&dir.join(key))? != *key {
                return Err("原件不完整或已损坏".into());
            }
        }
        if c.query_row("SELECT count(*) FROM material_chunks_v1", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(err)?
            != total
        {
            return Err("原件清单不匹配".into());
        }
        fs::create_dir_all(base.join("originals")).map_err(err)?;
        for key in keys.keys() {
            let dest = file(base, key)?;
            if !dest.exists() || digest(&dest)? != *key {
                fs::rename(dir.join(key), dest).map_err(err)?
            }
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(dir);
    result
}
pub(crate) fn pack(snapshot: &Connection, db_path: &Path, cloud: bool) -> Res<()> {
    let base = root(db_path);
    if snapshot.table_exists(None, "material_gc").map_err(err)? {
        snapshot
            .execute("DELETE FROM material_gc", [])
            .map_err(err)?;
    }
    if cloud
        && snapshot.table_exists(None, "materials").map_err(err)?
        && !base.join("cloud-opt-in").is_file()
    {
        snapshot.execute("DELETE FROM materials", []).map_err(err)?;
        snapshot
            .execute("DELETE FROM material_gc", [])
            .map_err(err)?;
        return Ok(());
    }
    embed(snapshot, &base, manifest(snapshot)?)
}
pub(crate) fn unpack(temp: &Path, db_path: &Path) -> Res<()> {
    let c = db::open_connection(temp)?;
    let keys = manifest(&c)?;
    extract(&c, &root(db_path), &keys)?;
    if c.table_exists(None, "material_chunks_v1").map_err(err)? {
        c.execute_batch("DROP TABLE material_chunks_v1; VACUUM;")
            .map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
pub fn material_cloud_policy(app: AppHandle, allow: Option<bool>) -> Result<(bool, u64), String> {
    let base = root(&db::database_path(&app)?);
    let flag = base.join("cloud-opt-in");
    if let Some(allow) = allow {
        fs::create_dir_all(&base).map_err(err)?;
        if allow {
            fs::write(&flag, b"yes").map_err(err)?
        } else if flag.exists() {
            fs::remove_file(&flag).map_err(err)?
        }
    }
    Ok((
        flag.is_file(),
        manifest(&db::get_connection(&app)?)?.values().sum(),
    ))
}

// 完整课程包只携带单门课程的 JSON 和按摘要分块的原件。
pub(crate) fn write_course(
    c: &Connection,
    course_id: &str,
    pkg: &CoursePackage,
    path: &Path,
) -> Res<()> {
    let _guard = FILES.lock().map_err(err)?;
    let items = list(c, false)?
        .into_iter()
        .filter(|i| i.course_id.as_deref() == Some(course_id))
        .collect::<Vec<_>>();
    let mut pkg = pkg.clone();
    links::export_course_metadata(c, course_id, &mut pkg)?;
    let pkg = &pkg;
    let tmp = path.with_file_name(format!(".{}.tmp", uuid()));
    let result = (|| {
        let out = Connection::open(&tmp).map_err(err)?;
        out.execute_batch("CREATE TABLE course_v1(payload TEXT,items TEXT);")
            .map_err(err)?;
        out.execute(
            "INSERT INTO course_v1 VALUES(?1,?2)",
            params![
                serde_json::to_string(pkg).map_err(err)?,
                serde_json::to_string(&items).map_err(err)?
            ],
        )
        .map_err(err)?;
        embed(
            &out,
            &root(Path::new(c.path().ok_or("找不到数据库")?)),
            items.into_iter().map(|i| (i.digest, i.size)).collect(),
        )?;
        crate::note_images::pack_course(c, &out, pkg)?;
        drop(out);
        fs::rename(&tmp, path).map_err(err)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub(crate) fn read_course(path: &Path) -> Res<(CoursePackage, Vec<Item>, Connection)> {
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(err)?;
    let (json, items): (String, String) = c
        .query_row("SELECT payload,items FROM course_v1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(err)?;
    let items: Vec<Item> = serde_json::from_str(&items).map_err(err)?;
    let mut seen = std::collections::HashSet::new();
    let mut sizes = BTreeMap::new();
    for i in &items {
        if !seen.insert(&i.id)
            || !(1..=LIMIT).contains(&i.size)
            || sizes
                .insert(&i.digest, i.size)
                .is_some_and(|prev| prev != i.size)
            || !valid_key(&i.digest)
            || !valid_kind(&i.kind)
            || !name_ok(&i.original)
            || !name_ok(&i.name)
            || Uuid::parse_str(&i.id).is_err()
        {
            return Err("课程包资料信息异常".into());
        }
    }
    Ok((serde_json::from_str(&json).map_err(err)?, items, c))
}
pub(crate) fn attach_course(
    tx: &Connection,
    pkg: &mut CoursePackage,
    target: &str,
    source: &Connection,
    items: Vec<Item>,
    point_ids: &HashMap<String, String>,
) -> Res<()> {
    let base = root(Path::new(tx.path().ok_or("找不到数据库")?));
    let keys = items.iter().map(|i| (i.digest.clone(), i.size)).collect();
    let mut material_map = HashMap::new();
    for mut i in items {
        let old = i.id;
        i.id = uuid();
        material_map.insert(old.clone(), i.id.clone());
        for note in &mut pkg.notes {
            note.content = note.content.replace(
                &format!("material://{old}"),
                &format!("material://{}", i.id),
            );
        }
        insert(tx, &i, target)?;
    }
    links::attach_course_metadata(tx, pkg, &material_map, point_ids)?;
    extract(source, &base, &keys)
}
