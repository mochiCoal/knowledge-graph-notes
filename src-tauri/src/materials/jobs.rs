use super::*;
use std::collections::HashMap;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};

static JOBS: LazyLock<Mutex<HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) async fn run<T: Send + 'static>(
    id: String,
    task: impl FnOnce(Arc<AtomicBool>) -> Res<T> + Send + 'static,
) -> Res<T> {
    let flag = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = JOBS.lock().map_err(err)?;
        if id.is_empty() || jobs.contains_key(&id) || jobs.len() >= 4 {
            return Err("资料任务正在运行，请稍后重试".into());
        }
        jobs.insert(id.clone(), flag.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || task(flag)).await;
    JOBS.lock().map_err(err)?.remove(&id);
    result.map_err(|_| "资料任务中断，请重试".to_string())?
}

#[tauri::command]
pub fn cancel_material_job(job_id: String) -> Res<()> {
    if let Some(flag) = JOBS.lock().map_err(err)?.get(&job_id) {
        flag.store(true, Ordering::SeqCst);
    }
    Ok(())
}
