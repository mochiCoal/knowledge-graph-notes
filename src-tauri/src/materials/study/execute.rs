use super::*;
use super::{
    evidence, inventory,
    plan::{self, Input, Plan},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tauri::{Emitter, WebviewWindow};

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Work {
    #[serde(default)]
    pub splits: Vec<usize>,
    pub results: Vec<Vec<Paragraph>>,
    pub sent: usize,
    pub reported: usize,
    pub input: u64,
    pub output: u64,
    pub unknown: bool,
}
struct Progress {
    work: Work,
    token: String,
    allowed: usize,
    busy: bool,
    viewed: Option<usize>,
    expires: Instant,
}
pub(super) struct Job {
    owner: String,
    pub id: String,
    pub plan: Plan,
    state: Mutex<Progress>,
    pub closed: AtomicBool,
}
static PLANS: LazyLock<Mutex<HashMap<String, Arc<Job>>>> = LazyLock::new(Default::default);
const LIFE: Duration = Duration::from_secs(3600);

// 展示与保存必须使用相同的编号。numbers 中存的是从 1 开始的原文片段号。
fn map_sources(items: &[Paragraph]) -> (Vec<Paragraph>, Vec<usize>) {
    let mut numbers = vec![];
    let mut positions = HashMap::new();
    let points = items
        .iter()
        .map(|item| Paragraph {
            text: item.text.clone(),
            sources: item
                .sources
                .iter()
                .map(|&id| {
                    *positions.entry(id).or_insert_with(|| {
                        numbers.push(id);
                        numbers.len()
                    })
                })
                .collect(),
        })
        .collect();
    (points, numbers)
}

pub(super) fn final_result(c: &Connection, owner: &str, id: &str) -> Res<save::Snapshot> {
    let job = find(owner, id)?;
    let plan = &job.plan;
    let (answer, numbers) = {
        let state = job.state.lock().map_err(err)?;
        if state.busy
            || state.expires <= Instant::now()
            || plan.problem.is_some()
            || state.work.results.len() != plan.nodes.len()
        {
            return Err("全文任务未完成或已过期".into());
        }
        map_sources(state.work.results.last().ok_or("没有最终结果")?)
    };
    let sources = numbers
        .into_iter()
        .map(|n| {
            let piece = plan.pieces.get(n.wrapping_sub(1)).ok_or("原文编号无效")?;
            inventory::read(c, &plan.refs, piece).map(save::reference)
        })
        .collect::<Res<_>>()?;
    Ok(save::Snapshot {
        query: plan.input.query.clone(),
        stamp: plan.stamp.clone(),
        answer,
        sources,
        scope_label: if plan.coverage.iter().any(|f| !f.problems.is_empty()) {
            "仅处理已有文字"
        } else {
            ""
        },
    })
}
impl Job {
    pub fn new(owner: String, plan: Plan, work: Work) -> Self {
        Self {
            owner,
            id: uuid(),
            plan,
            state: Mutex::new(Progress {
                work,
                token: uuid(),
                busy: false,
                allowed: 0,
                viewed: None,
                expires: Instant::now() + LIFE,
            }),
            closed: AtomicBool::new(false),
        }
    }
    fn check(&self, c: &Connection, store: &dyn CredentialStore) -> Res<ResolvedChatProvider> {
        let tx = Transaction::new_unchecked(c, TransactionBehavior::Deferred).map_err(err)?;
        if self.closed.load(Ordering::SeqCst)
            || inventory::stamp(&tx, &self.plan.input.query)?.1 != self.plan.stamp
        {
            return Err("资料范围或索引已变化，请重新预览".into());
        }
        let (p, _, key) = plan::identity(&tx, store, &self.plan.refs)?;
        if key != self.plan.identity {
            return Err("模型或容量已变化，请重新预览".into());
        }
        Ok(p)
    }
    fn snapshot(&self) -> Res<Value> {
        let state = self.state.lock().map_err(err)?;
        let p = &self.plan;
        let w = &state.work;
        let done = w.results.len();
        let total = p.nodes.len();
        let input: usize = p.nodes.iter().skip(done).map(|n| n.estimated).sum();
        let output: usize = (done..total)
            .map(|i| p.capacity.reserve(i + 1 == total))
            .sum();
        let price = p.capacity.options.pricing.as_ref();
        let used = p.nodes.iter().take(done).map(|n| n.chars).sum::<usize>();
        Ok(
            json!({"id":self.id,"done":done,"total":total,"reads":p.reads,"sent":w.sent,"reported":w.reported,
          "input":w.input,"output":w.output,"unknown":w.unknown,"chars":used,"busy":state.busy,
          "remaining":state.allowed.saturating_sub(w.sent),"estimate_input":input,"estimate_output":output,
          "cost":price.map(|r|r.micros(input,output)),"token":if p.problem.is_none()&&!state.busy&&done<total{Some(&state.token)}else{None},
          "complete":done==total&&total>0}),
        )
    }
    pub fn overview(&self) -> Res<Value> {
        Ok(
            json!({"status":self.snapshot()?,"coverage":self.plan.coverage,"destination":self.plan.destination,
          "problem":self.plan.problem,"capacity":self.plan.capacity,"input":self.plan.input,
          "nodes":self.plan.nodes.iter().enumerate().map(|(i,n)|json!({"file":self.plan.pieces.get(n.start).filter(|_|n.children.is_empty()).map(|p|p.file),
          "chars":n.chars,"cost":self.plan.capacity.options.pricing.as_ref().map(|r|r.micros(n.estimated,self.plan.capacity.reserve(i+1==self.plan.nodes.len()))),"children":n.children,"count":n.end-n.start})).collect::<Vec<_>>() }),
        )
    }
    fn page(&self, c: &Connection, index: usize, page: usize) -> Res<Value> {
        if inventory::stamp(c, &self.plan.input.query)?.1 != self.plan.stamp {
            return Err("原文已变化，请重新预览".into());
        }
        let p = &self.plan;
        let n = p.nodes.get(index).ok_or("批次不存在")?;
        let mut state = self.state.lock().map_err(err)?;
        let result = state.work.results.get(index);
        let mut sources = vec![];
        let mut points = vec![];
        let mut inputs = vec![];
        let count;
        if let Some(items) = result {
            let (mapped, numbers) = map_sources(items);
            points = mapped;
            count = numbers.len();
            for id in numbers.iter().skip(page.saturating_mul(12)).take(12) {
                sources.push(inventory::read(c, &p.refs, &p.pieces[id - 1])?);
            }
        } else if !n.children.is_empty() {
            count = 0;
            for row in evidence::merge_inputs(&n.children, &state.work.results)? {
                inputs.push(
                    json!({"stage":row.stage,"text":row.text,"verified":!row.sources.is_empty()}),
                );
            }
        } else {
            count = n.end - n.start;
            for piece in p.pieces[n.start..n.end]
                .iter()
                .skip(page.saturating_mul(12))
                .take(12)
            {
                sources.push(inventory::read(c, &p.refs, piece)?);
            }
        }
        if index == state.work.results.len() {
            state.viewed = Some(index)
        }
        Ok(json!({"points":points,"inputs":inputs,"sources":sources,"count":count,"page":page}))
    }
}

pub(super) fn register(job: Job) -> Res<Value> {
    let data = job.overview()?;
    let mut plans = PLANS.lock().map_err(err)?;
    plans.retain(|_, j| {
        j.state
            .lock()
            .is_ok_and(|s| s.busy || s.expires > Instant::now())
    });
    if plans.len() >= 32 {
        return Err("临时任务过多，请退出资料范围后重试".into());
    }
    if plans.contains_key(&job.id) {
        return Err("任务已在当前窗口打开".into());
    }
    plans.insert(job.id.clone(), Arc::new(job));
    Ok(data)
}
pub(super) fn active(id: &str) -> bool {
    PLANS.lock().is_ok_and(|p| p.contains_key(id))
}
pub(crate) fn invalidate(file: Option<&str>) {
    save::invalidate(file);
    crate::materials::outline::task::invalidate(file);
    if file.is_none()
        && let Ok(mut tickets) = TICKETS.lock()
    {
        tickets.clear()
    }
    if let Ok(mut plans) = PLANS.lock() {
        plans.retain(|id, j| {
            if file.is_some_and(|f| !j.plan.refs.iter().any(|r| r.id == f)) {
                return true;
            }
            j.closed.store(true, Ordering::SeqCst);
            let _ = jobs::cancel_material_job(id.clone());
            false
        });
    }
}
pub(super) fn release_window(owner: &str) {
    if let Ok(mut plans) = PLANS.lock() {
        plans.retain(|_, job| {
            if job.owner != owner {
                return true;
            }
            job.closed.store(true, Ordering::SeqCst);
            let _ = jobs::cancel_material_job(job.id.clone());
            false
        });
    }
}
fn find(owner: &str, id: &str) -> Res<Arc<Job>> {
    PLANS
        .lock()
        .map_err(err)?
        .get(id)
        .filter(|j| j.owner == owner && !j.closed.load(Ordering::SeqCst))
        .cloned()
        .ok_or("临时任务已失效，请重新预览".into())
}
#[tauri::command]
pub async fn preview_full_study(
    app: AppHandle,
    window: WebviewWindow,
    input: Input,
    job_id: String,
) -> Res<Value> {
    let owner = window.label().to_string();
    jobs::run(job_id, move |cancel| {
        let p = plan::build(
            &db::get_connection(&app)?,
            &SystemCredentialStore::new(),
            input,
            &cancel,
        )?;
        if cancel.load(Ordering::SeqCst) {
            return Err("已取消".into());
        }
        register(Job::new(owner, p, Work::default()))
    })
    .await
}
#[tauri::command]
pub async fn split_material_study_batch(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    token: String,
) -> Res<Value> {
    let job = find(window.label(), &id)?;
    let owner = window.label().to_string();
    jobs::run(id.clone(), move |cancel| {
        let c = db::get_connection(&app)?;
        let store = SystemCredentialStore::new();
        job.check(&c, &store)?;
        let mut work = {
            let s = job.state.lock().map_err(err)?;
            if s.busy
                || s.token != token
                || s.expires < Instant::now()
                || job.plan.problem.is_some()
                || s.work.splits.len() >= 32
            {
                return Err("无法拆分，请重新预览".into());
            }
            s.work.clone()
        };
        let mut plan = job.plan.clone();
        plan::split(&c, &mut plan, work.results.len())?;
        work.splits.push(work.results.len());
        let mut revised = Job::new(owner, plan, work);
        revised.id = id.clone();
        let dto = revised.overview()?;
        job.check(&c, &store)?;
        let mut plans = PLANS.lock().map_err(err)?;
        if cancel.load(Ordering::SeqCst)
            || job.closed.load(Ordering::SeqCst)
            || !plans.get(&id).is_some_and(|j| Arc::ptr_eq(j, &job))
        {
            return Err("已取消".into());
        }
        job.closed.store(true, Ordering::SeqCst);
        plans.insert(id, Arc::new(revised));
        Ok(dto)
    })
    .await
}
#[tauri::command]
pub fn get_material_study_status(window: WebviewWindow, id: String) -> Res<Value> {
    find(window.label(), &id)?.snapshot()
}
#[tauri::command]
pub async fn get_material_study_batch(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    index: usize,
    page: usize,
) -> Res<Value> {
    let job = find(window.label(), &id)?;
    tauri::async_runtime::spawn_blocking(move || job.page(&db::get_connection(&app)?, index, page))
        .await
        .map_err(err)?
}
#[tauri::command]
pub fn drop_material_study(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    keep: bool,
) -> Res<()> {
    let job = find(window.label(), &id)?;
    job.closed.store(true, Ordering::SeqCst);
    save::release_result(window.label(), &id);
    PLANS.lock().map_err(err)?.remove(&id);
    jobs::cancel_material_job(id.clone())?;
    if !keep {
        checkpoint::remove(
            &db::database_path(&app)?,
            &SystemCredentialStore::new(),
            &id,
        )?
    }
    Ok(())
}
#[derive(Deserialize)]
pub(crate) struct Approval {
    pub token: String,
    pub index: usize,
    pub confirm: bool,
    pub limit: usize,
    #[serde(default)]
    pub persist: bool,
}
fn begin(job: &Job, approval: &Approval) -> Res<()> {
    let mut s = job.state.lock().map_err(err)?;
    let p = &job.plan;
    let n = s.work.results.len();
    if s.busy
        || s.expires <= Instant::now()
        || p.problem.is_some()
        || s.token != approval.token
        || approval.index != n
        || n >= p.nodes.len()
        || job.closed.load(Ordering::SeqCst)
    {
        return Err("任务或确认已失效，请重新预览".into());
    }
    if approval.confirm {
        if p.input.per_step && s.viewed != Some(n) {
            return Err("请先查看本批明细".into());
        }
        let max = if p.input.per_step {
            1
        } else {
            p.nodes.len() - n
        };
        if approval.limit == 0 || approval.limit > max {
            return Err("授权次数与当前计划不符".into());
        }
        s.allowed = s.work.sent + approval.limit;
    }
    if s.work.sent >= s.allowed {
        return Err("请先核对并确认本次发送范围".into());
    }
    s.busy = true;
    s.token = uuid();
    s.viewed = None;
    Ok(())
}
fn step(
    c: &Connection,
    store: &dyn CredentialStore,
    transport: &dyn ChatTransport,
    job: &Job,
    approval: Approval,
    cancel: Arc<AtomicBool>,
    mut save: impl FnMut(&Work) -> Res<()>,
) -> Res<Value> {
    begin(job, &approval)?;
    let i = approval.index;
    let p = &job.plan;
    let running = || {
        if cancel.load(Ordering::SeqCst) || job.closed.load(Ordering::SeqCst) {
            Err("已取消".to_string())
        } else {
            Ok(())
        }
    };
    let run = || -> Res<Vec<Paragraph>> {
        running()?;
        let provider = job.check(c, store)?;
        let req = {
            let s = job.state.lock().map_err(err)?;
            evidence::request(c, p, &s.work.results, i)?
        };
        let mut request = ChatTransportRequest::from_resolved_provider(
            &provider,
            store,
            req.messages.clone(),
            None,
            cancel.clone(),
        )?;
        p.capacity.apply(&mut request, req.last)?;
        if let Some(limit) = p.input.batch_limit
            && budget::count(&request.messages)? > limit
        {
            return Err("本批实际输入超过指定上限，请调整后重新规划".into());
        }
        {
            let mut s = job.state.lock().map_err(err)?;
            let was_unknown = s.work.unknown;
            s.work.sent += 1;
            s.work.unknown = true;
            if let Err(e) = save(&s.work) {
                s.work.sent -= 1;
                s.work.unknown = was_unknown;
                return Err(e);
            }
        }
        job.check(c, store)?;
        running()?;
        let mut stream = transport
            .stream_chat(&request)
            .map_err(study_transport_error)?;
        let raw = read_study_response(stream.as_mut(), &running, |known, usage| {
            let mut s = job.state.lock().map_err(err)?;
            s.work.unknown = !known;
            if let Some((input, output)) = usage {
                s.work.input = s.work.input.saturating_add(input);
                s.work.output = s.work.output.saturating_add(output);
                s.work.reported += 1;
            }
            Ok(())
        })?;
        let points = evidence::decode(
            &raw,
            &req,
            (p.input.query.mode == Mode::Quiz).then_some(p.input.question_count),
        )?;
        job.check(c, store)?;
        running()?;
        Ok(points)
    };
    let mut run = run;
    let result = run();
    let mut s = job.state.lock().map_err(err)?;
    s.busy = false;
    s.expires = Instant::now() + LIFE;
    if result.is_err() || p.input.per_step {
        s.allowed = 0
    }
    let points = match result {
        Ok(points) => points,
        Err(e) => {
            if s.work.sent > 0 && !job.closed.load(Ordering::SeqCst) {
                save(&s.work)?
            }
            return Err(e);
        }
    };
    running()?;
    s.work.results.push(points);
    s.work.unknown = false;
    if let Err(reason) = save(&s.work) {
        s.allowed = 0;
        return Err(reason);
    }
    drop(s);
    job.snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::transport::{ScriptedChatTransport, ScriptedResponse, ScriptedStep};
    use crate::rag::credentials::MemoryCredentialStore;
    use crate::test_support::*;
    fn approve(job: &Job, confirm: bool) -> Approval {
        let s = job.state.lock().unwrap();
        Approval {
            token: s.token.clone(),
            index: s.work.results.len(),
            confirm,
            persist: false,
            limit: if job.plan.input.per_step {
                1
            } else {
                job.plan.nodes.len() - s.work.results.len()
            },
        }
    }
    #[test]
    fn course_charges_authorized_steps_and_links_to_last_file() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let q = super::super::checks::seed(&c, 13, 1100, 8192);
        let p = plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap();
        let job = Job::new("test".into(), p, Work::default());
        let t = ScriptedChatTransport::new();
        let send = |a| {
            step(
                &c,
                &store,
                &t,
                &job,
                a,
                Arc::new(AtomicBool::new(false)),
                |_| Ok(()),
            )
        };
        assert!(send(approve(&job, false)).is_err());
        let old = approve(&job, true);
        for i in 0..job.plan.nodes.len() {
            let n = &job.plan.nodes[i];
            let count = n.children.len().max(n.end - n.start);
            let raw = if i + 1 == job.plan.nodes.len() {
                json!([{"text":"最终","sources":[count]}])
            } else {
                json!({"processed":(1..=count).collect::<Vec<_>>(),"points":[{"text":"要点","sources":[count]}]})
            };
            t.push_response(fixture_text_stream(&raw.to_string()));
            send(approve(&job, i == 0)).unwrap();
        }
        assert!(send(old).is_err());
        assert_eq!(t.requests().len(), job.plan.nodes.len());
        let dto = job.page(&c, job.plan.nodes.len() - 1, 0).unwrap();
        assert_eq!(dto["sources"][0]["id"], "m013");
        assert_eq!(job.snapshot().unwrap()["complete"], true);
    }
    #[test]
    fn failure_retry_and_source_change_do_not_resend_previous_batches() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let mut q = super::super::checks::seed(&c, 3, 1800, 4096);
        q.per_step = true;
        let p = plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap();
        let job = Job::new("test".into(), p, Work::default());
        let t = ScriptedChatTransport::new();
        let send = |confirm| {
            step(
                &c,
                &store,
                &t,
                &job,
                approve(&job, confirm),
                Arc::new(AtomicBool::new(false)),
                |_| Ok(()),
            )
        };
        assert!(send(true).is_err());
        job.page(&c, 0, 0).unwrap();
        let ok = r#"{"processed":[1],"points":[{"text":"内容","sources":[1]}]}"#;
        t.push_response(fixture_text_stream(ok));
        send(true).unwrap();
        assert!(send(false).is_err());
        job.page(&c, 1, 0).unwrap();
        t.push_response(ScriptedResponse::Stream(
            vec![ScriptedStep::network_error()],
        ));
        assert!(send(true).is_err());
        assert_eq!(job.snapshot().unwrap()["done"], 1);
        assert!(send(false).is_err());
        job.page(&c, 1, 0).unwrap();
        t.push_response(fixture_text_stream(ok));
        send(true).unwrap();
        job.page(&c, 2, 0).unwrap();
        c.execute("UPDATE materials SET name='改名' WHERE id='m001'", [])
            .unwrap();
        assert!(send(true).is_err());
        assert_eq!(t.requests().len(), 3);
    }
    #[test]
    fn ninth_failure_and_save_failure_never_duplicate_completed_reads() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let q = super::super::checks::seed(&c, 13, 1100, 8192);
        let job = Job::new(
            "test".into(),
            plan::build(&c, &store, q, &AtomicBool::new(false)).unwrap(),
            Work::default(),
        );
        let t = ScriptedChatTransport::new();
        let send = |confirm, fail_save| {
            step(
                &c,
                &store,
                &t,
                &job,
                approve(&job, confirm),
                Arc::new(AtomicBool::new(false)),
                |_| {
                    if fail_save {
                        Err("写入失败".into())
                    } else {
                        Ok(())
                    }
                },
            )
        };
        assert!(send(true, true).is_err());
        assert_eq!(job.snapshot().unwrap()["sent"], 0);
        let ok = r#"{"processed":[1],"points":[{"text":"内容","sources":[1]}]}"#;
        for i in 0..8 {
            t.push_response(fixture_text_stream(ok));
            send(i == 0, false).unwrap();
        }
        t.push_response(ScriptedResponse::Stream(
            vec![ScriptedStep::network_error()],
        ));
        assert!(send(false, false).is_err());
        let s = job.snapshot().unwrap();
        assert_eq!(s["done"], 8);
        assert_eq!(s["sent"], 9);
        assert_eq!(s["unknown"], true);
        assert!(send(false, false).is_err());
        t.push_response(fixture_text_stream(ok));
        send(true, false).unwrap();
        assert_eq!(t.requests().len(), 10);
        assert_eq!(t.requests()[8].messages, t.requests()[9].messages);
        assert_eq!(job.snapshot().unwrap()["done"], 9);
        assert_eq!(job.snapshot().unwrap()["sent"], 10);
    }
    #[test]
    fn merge_preview_and_request_exclude_unverified_claims_and_keep_original_links() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let input = super::super::checks::seed(&c, 13, 1100, 8192);
        let p = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        let index = p.reads;
        let missing = Paragraph {
            text: "本批未提及终点编号".into(),
            sources: vec![],
        };
        let mut work = Work::default();
        work.results = vec![vec![missing]; index];
        for (child, text) in [(0, "起始编号172"), (2, "终点编号958")] {
            work.results[child].push(Paragraph {
                text: text.into(),
                sources: vec![child + 1],
            });
        }
        let req = evidence::request(&c, &p, &work.results, index).unwrap();
        let body = &req.messages[1].content;
        assert!(!body.contains("未提及终点"));
        let sent: Value = serde_json::from_str(body).unwrap();
        let job = Job::new("test".into(), p, work);
        let preview = job.page(&c, index, 0).unwrap();
        let rows = preview["inputs"].as_array().unwrap();
        assert_eq!(rows.len(), req.links.len());
        assert_eq!(rows.len(), sent["材料"].as_array().unwrap().len());
        for (i, row) in rows.iter().enumerate() {
            let item = &sent["材料"][i];
            assert_eq!(item["编号"], i + 1);
            assert_eq!(item["阶段"], row["stage"]);
            assert_eq!(item["结论"], row["text"]);
            assert_eq!(item["有原文依据"], row["verified"]);
        }
        assert_eq!(rows[0]["text"], "起始编号172");
        assert_eq!(rows[1]["verified"], false);
        assert_eq!(rows[2]["text"], "终点编号958");
        assert_eq!(&req.links[..3], &[vec![1], vec![], vec![3]]);
        let original = job.page(&c, 0, 0).unwrap();
        assert_eq!(original["points"][0]["text"], "本批未提及终点编号");
    }
    #[test]
    fn remote_merge_rechecks_consent_and_all_members() {
        let f = open_fixture_db();
        let mut c = f.open_connection().unwrap();
        let input = super::super::checks::seed(&c, 13, 1100, 8192);
        let store = enable_fixture_cloud_provider(&mut c).unwrap().credentials;
        c.execute(
            "DELETE FROM inference_providers WHERE id=?1",
            [FIXTURE_OLLAMA_PROVIDER],
        )
        .unwrap();
        c.execute("UPDATE inference_providers SET capabilities=json_set(capabilities,'$.context_window',8192) WHERE id=?1",[FIXTURE_CLOUD_PROVIDER]).unwrap();
        let p = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        assert_eq!(p.problem, None);
        assert!(!p.capacity.local);
        assert!(p.reads < p.nodes.len());
        let mut w = Work::default();
        w.results = vec![
            vec![Paragraph {
                text: "摘要".into(),
                sources: vec![1]
            }];
            p.reads
        ];
        let job = Job::new("test".into(), p, w);
        let t = ScriptedChatTransport::new();
        let send = |c: &Connection| {
            step(
                c,
                &store,
                &t,
                &job,
                approve(&job, true),
                Arc::new(AtomicBool::new(false)),
                |_| Ok(()),
            )
        };
        c.execute(
            "INSERT INTO material_ocr_pages VALUES('m013',1,'后加 OCR','new')",
            [],
        )
        .unwrap();
        assert!(send(&c).is_err());
        c.execute(
            "DELETE FROM material_ocr_pages WHERE material_id='m013'",
            [],
        )
        .unwrap();
        c.execute(
            "UPDATE materials SET course_id=?1 WHERE id='m013'",
            [FIXTURE_COURSE_OS],
        )
        .unwrap();
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at) VALUES('other',?1,'m013','m013','pdf',1,'key','t','t')",[FIXTURE_COURSE_DS]).unwrap();
        assert!(send(&c).is_err());
        c.execute("DELETE FROM materials WHERE id='other'", [])
            .unwrap();
        c.execute(
            "UPDATE materials SET course_id=?1 WHERE id='m013'",
            [FIXTURE_COURSE_DS],
        )
        .unwrap();
        let key = crate::rag::credentials::default_api_key_ref(FIXTURE_CLOUD_PROVIDER);
        let credential = store.get_secret(&key).unwrap().unwrap();
        store.delete_secret(&key).unwrap();
        assert!(send(&c).is_err());
        store.set_secret(&key, &credential).unwrap();
        assert!(job.check(&c, &store).is_ok());
        crate::rag::settings::revoke_cloud_consent(&mut c).unwrap();
        assert!(send(&c).is_err());
        assert!(t.requests().is_empty());
    }
    #[test]
    fn split_preserves_previous_work_and_replays_from_checkpoint() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let q = super::super::checks::seed(&c, 13, 1100, 8192);
        let mut p = plan::build(&c, &store, q.clone(), &AtomicBool::new(false)).unwrap();
        let expected = inventory::read(&c, &p.refs, &p.pieces[8]).unwrap().excerpt;
        let before = evidence::request(&c, &p, &[], 7).unwrap().messages;
        plan::split(&c, &mut p, 8).unwrap();
        assert_eq!(p.reads, 14);
        assert_eq!(p.nodes.len(), 19);
        assert_eq!(evidence::request(&c, &p, &[], 7).unwrap().messages, before);
        assert_eq!(
            p.pieces[8..10]
                .iter()
                .map(|x| inventory::read(&c, &p.refs, x).unwrap().excerpt)
                .collect::<String>(),
            expected
        );
        plan::split(&c, &mut p, 15).unwrap();
        assert!(
            p.nodes
                .iter()
                .enumerate()
                .all(|(i, n)| n.children.iter().all(|&v| v < i))
        );
        let mut work = Work::default();
        work.splits = vec![8, 15];
        work.sent = 17;
        work.results = vec![
            vec![Paragraph {
                text: "要点".into(),
                sources: vec![1]
            }];
            15
        ];
        let job = Job::new("test".into(), p, work.clone());
        checkpoint::save(&f.db_path, &store, &job, &work).unwrap();
        let (restored, w) = checkpoint::restore(&f.db_path, &store, &job.id).unwrap();
        assert_eq!(restored.nodes.len(), 20);
        assert_eq!(w.results.len(), 15);
        assert_eq!(w.sent, 17);
        let mut used = vec![0; restored.nodes.len()];
        for n in &restored.nodes {
            for &i in &n.children {
                used[i] += 1
            }
        }
        assert!(used[..used.len() - 1].iter().all(|&n| n == 1));
    }
    #[test]
    fn empty_length_response_records_usage_once_without_completing_the_step() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let store = MemoryCredentialStore::new();
        let input = super::super::checks::seed(&c, 1, 30, 8192);
        let p = plan::build(&c, &store, input, &AtomicBool::new(false)).unwrap();
        let job = Job::new("test".into(), p, Work::default());
        let t = ScriptedChatTransport::new();
        t.push_response(ScriptedResponse::Stream(vec![
            ScriptedStep::frame(r#"{"choices":[{"delta":{"reasoning_content":"test"},"finish_reason":"length"}],"usage":{"prompt_tokens":145,"completion_tokens":16}}"#),
            ScriptedStep::frame("[DONE]"),
        ]));
        let reason = step(
            &c,
            &store,
            &t,
            &job,
            approve(&job, true),
            Arc::new(AtomicBool::new(false)),
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(reason.contains("截断"), "{reason}");
        let s = job.snapshot().unwrap();
        assert_eq!(s["sent"], 1);
        assert_eq!(s["done"], 0);
        assert_eq!(s["unknown"], false);
        assert_eq!(s["input"], 145);
        assert_eq!(s["output"], 16);
        assert_eq!(s["reported"], 1);
        assert_eq!(s["remaining"], 0);
    }
    #[test]
    fn quiz_deduplicates_and_rejects_missing_sources() {
        let req = evidence::Request {
            last: true,
            messages: vec![],
            links: vec![vec![12], vec![]],
        };
        let raw = r#"[{"question":"甲?","topic":"A","answer":"甲","sources":[1]},{"question":"甲？","topic":"A","answer":"乙","sources":[1]},{"question":"乙","topic":"B","answer":"乙","sources":[2]}]"#;
        let items = evidence::decode(raw, &req, Some(3)).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].sources, [12]);
    }
}

#[tauri::command]
pub async fn run_material_study_step(
    app: AppHandle,
    window: WebviewWindow,
    id: String,
    approval: Approval,
) -> Res<Value> {
    let job = find(window.label(), &id)?;
    jobs::run(id,move |cancel|{
        let path=db::database_path(&app)?;
        let store=SystemCredentialStore::new();
        let persist=approval.persist;
        let result=step(&db::get_connection(&app)?,&store,&UreqChatTransport::new(),&job,approval,cancel,|work|{
            if persist{checkpoint::save(&path,&store,&job,work)}else{checkpoint::remove(&path,&store,&job.id)}
        });
        if let Ok(status)=&result{
            let _=app.emit_to(window.label(),"material-study://progress",json!({"job_id":job.id,"event_seq":status["done"],"total":status["total"],"chars":status["chars"]}));
        }
        result
    }).await
}
