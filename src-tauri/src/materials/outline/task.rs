use super::*;
#[cfg(test)]
mod tests;
use super::plan::{Input, Plan};
use crate::{
    assistant::transport::{ChatTransport, ChatTransportRequest, UreqChatTransport},
    rag::credentials::{CredentialStore, SystemCredentialStore},
};
use serde_json::{Value, json};
use source::running;
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Job {
    owner: String,
    doc: Document,
    cancel: Arc<AtomicBool>,
    work: Mutex<Option<Work>>,
    created: Instant,
}
struct Work {
    plan: Plan,
    token: String,
    done: usize,
    sent: usize,
    allowed: usize,
    busy: bool,
    picks: Vec<(usize, usize)>,
    result: Option<output::Draft>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    index: usize,
    token: String,
    limit: usize,
}
static JOBS: LazyLock<Mutex<HashMap<String, Arc<Job>>>> = LazyLock::new(Default::default);

fn remove_if(test: impl Fn(&Job) -> bool) {
    if let Ok(mut jobs) = JOBS.lock() {
        jobs.retain(|_, job| {
            if test(job) {
                job.cancel.store(true, Ordering::SeqCst);
                false
            } else {
                true
            }
        })
    }
}
pub(crate) fn release_window(owner: &str) {
    remove_if(|job| job.owner == owner)
}
pub(crate) fn invalidate(id: Option<&str>) {
    remove_if(|job| id.is_none_or(|id| job.doc.id == id))
}
fn find(owner: &str, id: &str) -> Res<Arc<Job>> {
    let jobs = JOBS.lock().map_err(err)?;
    jobs.get(id)
        .filter(|job| job.owner == owner)
        .cloned()
        .ok_or("当前窗口没有该任务，或资料已变更，请重新分析".into())
}
fn reserve(owner: &str, id: &str, doc: &Document) -> Res<Arc<Job>> {
    if Uuid::parse_str(id).is_err() {
        return Err("无效的任务标识".into());
    }
    remove_if(|job| job.created.elapsed() > Duration::from_secs(7200));
    let mut jobs = JOBS.lock().map_err(err)?;
    if jobs.len() >= 8
        || jobs.contains_key(id)
        || jobs
            .values()
            .any(|j| j.doc.id == doc.id && j.doc.digest == doc.digest)
    {
        return Err("资料已有生成任务，请先停止原任务".into());
    }
    let job = Arc::new(Job {
        owner: owner.into(),
        doc: doc.clone(),
        cancel: Arc::new(false.into()),
        work: Mutex::new(None),
        created: Instant::now(),
    });
    jobs.insert(id.into(), job.clone());
    Ok(job)
}
impl Job {
    fn with<T>(&self, f: impl FnOnce(&mut Work) -> Res<T>) -> Res<T> {
        running(&self.cancel)?;
        let mut lock = self.work.lock().map_err(err)?;
        let w = lock.as_mut().ok_or("正在分析，请稍后")?;
        f(w)
    }
    fn install(&self, plan: Plan) -> Res<Value> {
        running(&self.cancel)?;
        let w = Work {
            plan,
            token: String::new(),
            done: 0,
            sent: 0,
            allowed: 0,
            busy: false,
            picks: vec![],
            result: None,
        };
        let page = w.status();
        *self.work.lock().map_err(err)? = Some(w);
        Ok(page)
    }
}
impl Work {
    fn status(&self) -> Value {
        let mut page = self.plan.summary(self.done);
        page["done"] = json!(self.done);
        page["sent"] = json!(self.sent);
        page["busy"] = json!(self.busy);
        page["result"] = json!(self.result);
        page
    }
    fn inspect(&mut self, index: usize) -> Res<Value> {
        let b = *self.plan.batches.get(index).ok_or("批次不存在")?;
        let token = if index == self.done && !self.busy {
            if self.token.is_empty() {
                self.token = uuid()
            }
            Some(&self.token)
        } else {
            None
        };
        Ok(json!({"messages":self.plan.messages(b),"token":token}))
    }
    fn split(&mut self, index: usize) -> Res<Value> {
        if index != self.done || self.busy {
            return Err("只能拆分当前未完成批次".into());
        }
        self.plan.split(index)?;
        self.token.clear();
        self.allowed = 0;
        Ok(self.status())
    }
    fn begin(&mut self, a: &Approval) -> Res<()> {
        let left = self.plan.batches.len() - self.done;
        if self.busy
            || self.done != a.index
            || self.token.is_empty()
            || a.token != self.token
            || left == 0
        {
            return Err("批次已执行或确认已失效，请重新查看".into());
        }
        let limit = if self.plan.input.per_step { 1 } else { left };
        if self.allowed == 0 {
            if a.limit != limit {
                return Err("请确认当前预览中的请求上限".into());
            }
            self.allowed = limit
        } else if a.limit != 0 {
            return Err("请勿重复确认或扩大授权".into());
        }
        self.busy = true;
        self.token.clear();
        self.allowed -= 1;
        Ok(())
    }
}
fn step(
    c: &Connection,
    store: &dyn CredentialStore,
    transport: &dyn ChatTransport,
    job: &Job,
    a: Approval,
) -> Res<Value> {
    job.with(|w| w.begin(&a))?;
    let result: Res<()> = (|| {
        let request = job.with(|w| {
            let p = w.plan.provider(c, store)?;
            let b = w.plan.batches[w.done];
            let mut request = ChatTransportRequest::from_resolved_provider(
                &p,
                store,
                w.plan.messages(b),
                None,
                job.cancel.clone(),
            )?;
            w.plan.capacity.apply(&mut request, true)?;
            running(&job.cancel)?;
            w.sent += 1;
            Ok(request)
        })?;
        running(&job.cancel)?;
        let mut stream = transport
            .stream_chat(&request)
            .map_err(study::study_transport_error)?;
        let raw =
            study::read_study_response(stream.as_mut(), || running(&job.cancel), |_, _| Ok(()))?;
        job.with(|w| {
            w.plan.provider(c, store)?;
            let picked = output::decode(&raw, &w.plan, w.done, &w.picks)?;
            if w.done + 1 == w.plan.batches.len() {
                let draft = output::merge(&w.plan, &picked, &job.cancel)?;
                running(&job.cancel)?;
                w.result = Some(draft)
            }
            w.picks = picked;
            w.done += 1;
            Ok(())
        })
    })();
    job.with(|w| {
        w.busy = false;
        if let Err(e) = result {
            w.allowed = 0;
            return Err(format!(
                "第 {} 批未完成，{e}。已发出 {} 次请求，可能已计费，请检查后重新确认",
                a.index + 1,
                w.sent
            ));
        }
        Ok(w.status())
    })
}
pub(super) fn draft(c: &Connection, owner: &str, id: &str, doc: &Document) -> Res<Version> {
    let job = find(owner, id)?;
    if &job.doc != doc {
        return Err("目录任务与资料不符".into());
    }
    job.with(|w| {
        w.plan.check_source(c)?;
        Ok(w.result.as_ref().ok_or("还未完成生成")?.version.clone())
    })
}
#[tauri::command]
pub async fn preview_pdf_outline(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    input: Input,
    hints: source::Hints,
) -> Res<Value> {
    let job = reserve(window.label(), &id, &input.doc)?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let c = db::get_connection(&app)?;
        let inv = source::collect(&c, &job.doc, hints, &job.cancel)?;
        let coverage = inv.coverage.clone();
        let count = inv.items.len();
        match Plan::build(&c, &SystemCredentialStore::new(), input, inv, &job.cancel) {
            Ok(plan) => job.install(plan),
            Err(problem) => Ok(json!({"problem":problem,"coverage":coverage,"count":count})),
        }
    })
    .await
    .map_err(err)
    .and_then(|r| r);
    if !result.as_ref().is_ok_and(|v| v.get("problem").is_none()) {
        let _ = cancel_pdf_outline(window, id);
    }
    result
}
#[tauri::command]
pub fn get_pdf_outline_status(window: WebviewWindow, id: String) -> Res<Value> {
    find(window.label(), &id)?.with(|w| Ok(w.status()))
}
#[tauri::command]
pub fn get_pdf_outline_batch(window: WebviewWindow, id: String, index: usize) -> Res<Value> {
    find(window.label(), &id)?.with(|w| w.inspect(index))
}
#[tauri::command]
pub fn split_pdf_outline_batch(window: WebviewWindow, id: String, index: usize) -> Res<Value> {
    find(window.label(), &id)?.with(|w| w.split(index))
}
#[tauri::command]
pub fn cancel_pdf_outline(window: WebviewWindow, id: String) -> Res<()> {
    let mut jobs = JOBS.lock().map_err(err)?;
    if let Some(j) = jobs.get(&id) {
        if j.owner != window.label() {
            return Err("仅任务所属窗口可以停止".into());
        }
        j.cancel.store(true, Ordering::SeqCst);
        jobs.remove(&id);
    }
    Ok(())
}
#[tauri::command]
pub async fn run_pdf_outline_step(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    approval: Approval,
) -> Res<Value> {
    let job = find(window.label(), &id)?;
    tauri::async_runtime::spawn_blocking(move || {
        step(
            &db::get_connection(&app)?,
            &SystemCredentialStore::new(),
            &UreqChatTransport::new(),
            &job,
            approval,
        )
    })
    .await
    .map_err(err)?
}
