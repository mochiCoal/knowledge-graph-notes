//! 断点只属于本机。文件内无请求凭证，重新规划和用户新授权是恢复的必要条件。
use super::*;
use super::{
    execute::{self, Job, Work},
    inventory::hash,
    plan::{self, Plan},
};
use age::{pq::Identity, secrecy::ExposeSecret};
use serde_json::{Value, json};
use std::time::Duration;
use tauri::WebviewWindow;

const SIZE: u64 = 32 * 1024 * 1024;
const BAD: &str = "断点不可用或已损坏，请重新预览";
const IO: &str = "无法保存本机进度，请检查磁盘和系统凭据库";
static LOCK: Mutex<()> = Mutex::new(());
#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    input: plan::Input,
    fingerprint: String,
    members: Vec<crate::rag::materials::FileRef>,
    work: Work,
}

fn fingerprint(p: &Plan) -> Res<String> {
    Ok(hash(serde_json::to_vec(&("study-2", p)).map_err(err)?))
}
fn dir(db: &Path) -> PathBuf {
    db.with_file_name("material-study-progress")
}
fn key(id: &str) -> Res<String> {
    if Uuid::parse_str(id).is_err() {
        return Err(BAD.into());
    }
    Ok(format!("kgn:study:{id}"))
}
fn erase(db: &Path, store: &dyn CredentialStore, id: &str) -> Res<()> {
    let name = key(id)?;
    let path = dir(db).join(id);
    if path.exists() {
        store.delete_secret(&name)?;
        fs::remove_file(path).map_err(|_| "无法删除已过期进度")?;
    }
    Ok(())
}
pub(super) fn remove(db: &Path, store: &dyn CredentialStore, id: &str) -> Res<()> {
    let _guard = LOCK.lock().map_err(err)?;
    erase(db, store, id)
}
pub(super) fn save(db: &Path, store: &dyn CredentialStore, job: &Job, work: &Work) -> Res<()> {
    let _guard = LOCK.lock().map_err(err)?;
    if job.closed.load(Ordering::SeqCst) {
        return Err("已取消".into());
    }
    let id = &job.id;
    if work.results.len() == job.plan.nodes.len() {
        return erase(db, store, id);
    }
    let folder = dir(db);
    fs::create_dir_all(&folder).map_err(|_| IO)?;
    let path = folder.join(id);
    let name = key(id)?;
    let identity = match store.get_secret(&name)? {
        Some(v) => v.parse::<Identity>().map_err(|_| BAD)?,
        None if !path.exists() => {
            let k = Identity::generate();
            store.set_secret(&name, k.to_string().expose_secret())?;
            k
        }
        _ => return Err(BAD.into()),
    };
    let tmp = path.with_extension("tmp");
    let write = || -> Res<()> {
        let bytes = serde_json::to_vec(&Saved {
            id: id.clone(),
            input: job.plan.input.clone(),
            fingerprint: fingerprint(&job.plan)?,
            members: job.plan.refs.clone(),
            work: work.clone(),
        })
        .map_err(|_| IO)?;
        let bytes = age::encrypt(&identity.to_public(), &bytes).map_err(|_| IO)?;
        if bytes.len() as u64 > SIZE {
            return Err("进度超过本机保存上限，请改为仅在内存中继续".into());
        }
        {
            let mut out = fs::File::create(&tmp).map_err(|_| IO)?;
            out.write_all(&bytes)
                .and_then(|_| out.sync_all())
                .map_err(|_| IO)?;
        }
        fs::rename(&tmp, &path).map_err(|_| IO.to_string())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
        if !path.exists() {
            let _ = store.delete_secret(&name);
        }
    }
    result
}
fn read(db: &Path, store: &dyn CredentialStore, id: &str) -> Res<Saved> {
    let name = key(id)?;
    let path = dir(db).join(id);
    let info = fs::symlink_metadata(&path).map_err(|_| BAD)?;
    if !info.is_file()
        || info.len() > SIZE
        || info
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(7 * 86400))
    {
        return Err(BAD.into());
    }
    let k = store
        .get_secret(&name)?
        .ok_or(BAD)?
        .parse::<Identity>()
        .map_err(|_| BAD)?;
    let bytes = age::decrypt(&k, &fs::read(path).map_err(|_| BAD)?).map_err(|_| BAD)?;
    let data: Saved = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
    if data.id != id {
        return Err(BAD.into());
    }
    Ok(data)
}

fn ids(db: &Path) -> Res<Vec<String>> {
    let folder = dir(db);
    if !folder.exists() {
        return Ok(vec![]);
    }
    Ok(fs::read_dir(folder)
        .map_err(|_| BAD)?
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().into_string().ok()?;
            (Uuid::parse_str(&id).is_ok() && e.file_type().is_ok_and(|t| t.is_file())).then_some(id)
        })
        .collect())
}

pub(crate) fn cleanup(db: &Path, reset: bool) -> Res<()> {
    clean_with_store(db, reset, &SystemCredentialStore::new())
}
fn clean_with_store(db: &Path, reset: bool, store: &dyn CredentialStore) -> Res<()> {
    let _guard = LOCK.lock().map_err(err)?;
    if !dir(db).exists() {
        return Ok(());
    }
    let conn = if reset {
        None
    } else {
        Some(db::open_connection(db)?)
    };
    for id in ids(db)? {
        let expired = fs::metadata(dir(db).join(&id))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > Duration::from_secs(7 * 86400));
        let missing =
            conn.as_ref().is_some_and(|c| {
                read(db, store, &id).is_ok_and(|s| {
                    s.members.iter().any(|member| {
                        c.query_row(
                    "SELECT NOT EXISTS(SELECT 1 FROM materials WHERE id=?1 AND course_id=?2)",
                    params![member.id, member.course_id],|r|r.get::<_,bool>(0)
                ).unwrap_or(false)
                    })
                })
            });
        if reset || expired || missing {
            erase(db, store, &id)?
        }
    }
    for e in fs::read_dir(dir(db)).map_err(|_| BAD)?.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|v| v == "tmp")
            && let Some(id) = path.file_stem().and_then(|s| s.to_str())
            && let Ok(name) = key(id)
        {
            if !dir(db).join(id).exists() {
                store.delete_secret(&name)?
            }
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn list_material_study_checkpoints(app: AppHandle) -> Res<Vec<Value>> {
    tauri::async_runtime::spawn_blocking(move||{
        let db=db::database_path(&app)?;
        cleanup(&db,false)?;
        let store=SystemCredentialStore::new();
        Ok(ids(&db)?.into_iter().map(|id|match read(&db,&store,&id){
            Ok(s)=>json!({"id":id,"question":s.input.query.question,"done":s.work.results.len(),"sent":s.work.sent,"unknown":s.work.unknown}),
            Err(_)=>json!({"id":id,"broken":true})
        }).collect())
    }).await.map_err(err)?
}
#[tauri::command]
pub async fn delete_material_study_checkpoint(app: AppHandle, id: String) -> Res<()> {
    if execute::active(&id) {
        return Err("请先停止正在进行的任务".into());
    }
    remove(
        &db::database_path(&app)?,
        &SystemCredentialStore::new(),
        &id,
    )
}
pub(super) fn restore(db: &Path, store: &dyn CredentialStore, id: &str) -> Res<(Plan, Work)> {
    let saved = read(db, store, id)?;
    let c = db::open_connection(db)?;
    let mut p = plan::build(&c, store, saved.input, &AtomicBool::new(false))?;
    let stale = "原件、选区、授权或模型配置已变化，请重新预览";
    if p.problem.is_some() || saved.work.splits.len() > 32 {
        return Err(stale.into());
    }
    for &i in &saved.work.splits {
        plan::split(&c, &mut p, i).map_err(|_| stale)?;
    }
    if fingerprint(&p)? != saved.fingerprint || saved.work.results.len() >= p.nodes.len() {
        return Err(stale.into());
    }
    Ok((p, saved.work))
}
#[tauri::command]
pub async fn resume_material_study(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let db = db::database_path(&app)?;
        let store = SystemCredentialStore::new();
        let (p, work) = restore(&db, &store, &id)?;
        let mut job = Job::new(window.label().into(), p, work);
        job.id = id;
        execute::register(job)
    })
    .await
    .map_err(err)?
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rag::credentials::MemoryCredentialStore, test_support::*};
    #[test]
    fn expiry_missing_key_deleted_member_and_restore_clean_up() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let db = &f.db_path;
        let store = MemoryCredentialStore::new();
        let input = super::super::checks::seed(&c, 4, 1600, 4096);
        let plan = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        let job = Job::new("test".into(), plan, Work::default());
        let w = Work::default();
        store.inject_fault(crate::rag::credentials::MemoryFault::Set);
        assert!(save(db, &store, &job, &w).is_err());
        assert!(ids(db).unwrap().is_empty());
        save(db, &store, &job, &w).unwrap();
        fs::File::options()
            .write(true)
            .open(dir(db).join(&job.id))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(8 * 86400))
            .unwrap();
        clean_with_store(db, false, &store).unwrap();
        assert!(ids(db).unwrap().is_empty());
        save(db, &store, &job, &w).unwrap();
        c.execute(
            "UPDATE materials SET course_id=?1 WHERE id='m001'",
            [FIXTURE_COURSE_OS],
        )
        .unwrap();
        clean_with_store(db, false, &store).unwrap();
        assert!(ids(db).unwrap().is_empty());
        save(db, &store, &job, &w).unwrap();
        clean_with_store(db, true, &store).unwrap();
        assert!(ids(db).unwrap().is_empty());
        assert!(!store.exists(&key(&job.id).unwrap()).unwrap());
    }
    #[test]
    fn encrypted_work_roundtrip_and_corruption() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let input = super::super::checks::seed(&c, 4, 1600, 4096);
        let plan = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        let job = Job::new("test".into(), plan, Work::default());
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("test.db");
        let mut work = Work::default();
        work.sent = 1;
        work.unknown = true;
        save(&db, &store, &job, &work).unwrap();
        assert!(read(&db, &store, &job.id).unwrap().work.unknown);
        work.results.push(vec![Paragraph {
            text: "private-canary".into(),
            sources: vec![1],
        }]);
        save(&db, &store, &job, &work).unwrap();
        let saved = read(&db, &store, &job.id).unwrap();
        assert_eq!(saved.work.results.len(), 1);
        let path = dir(&db).join(&job.id);
        assert!(!String::from_utf8_lossy(&fs::read(&path).unwrap()).contains("private-canary"));
        fs::write(path, b"broken").unwrap();
        assert!(read(&db, &store, &job.id).is_err());
        remove(&db, &store, &job.id).unwrap();
        assert!(ids(&db).unwrap().is_empty());
        assert!(!store.exists(&key(&job.id).unwrap()).unwrap());
    }
}
