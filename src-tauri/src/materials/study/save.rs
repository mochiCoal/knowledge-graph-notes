//! 资料学习结果的保存。模型的发送凭证和本地写入凭证相互独立。
use super::*;
use crate::{
    commands::{knowledge_point as kp, note, tag},
    point_path::{load_point_index, path_titles},
    rag::{hooks, indexer::IndexService},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
    time::{Duration, Instant},
};
use tauri::WebviewWindow;
mod content;
#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(super) struct Snapshot {
    pub query: Query,
    pub stamp: String,
    pub answer: Vec<Paragraph>,
    pub sources: Vec<Source>,
    pub scope_label: &'static str,
}

// 只保留回跳所需信息，原文由现有阅读器按定位打开。
pub(super) fn reference(mut s: Source) -> Source {
    s.excerpt = String::new();
    s.title = String::new();
    s
}

#[derive(Serialize)]
pub(crate) struct Generated {
    result_id: String,
    answer: Vec<Paragraph>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    result_id: String,
    course_id: String,
    target: Target,
    parts: Vec<Part>,
    #[serde(default)]
    reference_only: Vec<String>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    CreatePoint {
        parent_id: Option<String>,
        name: String,
        description: String,
        title: String,
    },
    CreateNote {
        point_id: String,
        title: String,
    },
    AppendNote {
        point_id: String,
        note_id: String,
        heading: String,
    },
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    index: usize,
    text: String,
    sources: Vec<usize>,
}

#[derive(Serialize, PartialEq, Debug)]
struct Link {
    id: String,
    name: String,
    action: &'static str,
    locator: Option<String>,
    end_locator: Option<String>,
}

#[derive(Serialize, PartialEq, Debug)]
struct Plan {
    path: String,
    title: String,
    before: String,
    content: String,
    links: Vec<Link>,
    #[serde(skip)]
    version: String,
}

#[derive(Serialize, Clone, Debug)]
pub(crate) struct Receipt {
    course_id: String,
    point_id: String,
    note_id: String,
    created_point: bool,
    appended: bool,
    linked: usize,
    retained: usize,
    index_pending: bool,
}

enum Status {
    Pending(Draft, Plan),
    Done(Receipt),
    Invalid,
}
struct Ticket {
    owner: String,
    result_id: String,
    expires: Instant,
    state: Mutex<Status>,
}
struct ResultEntry {
    owner: String,
    expires: Instant,
    data: Arc<Snapshot>,
}
#[derive(Default)]
struct Cache {
    results: HashMap<String, ResultEntry>,
    tickets: HashMap<String, Arc<Ticket>>,
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);
const EXPIRED: &str = "保存预览已失效，请重新预览";
const CHANGED: &str = "资料或原文已变化，请重新核对并生成";
const CONFLICT: &str = "目标或笔记已更新，请重新预览";

impl Cache {
    fn prune(&mut self) {
        let now = Instant::now();
        self.results.retain(|_, v| v.expires > now);
        self.tickets.retain(|_, v| v.expires > now);
    }
}

pub(super) fn remember(owner: &str, data: Snapshot) -> Res<Generated> {
    let mut cache = CACHE.lock().map_err(err)?;
    cache.prune();
    if cache.results.len() >= 128
        && let Some(key) = cache
            .results
            .iter()
            .min_by_key(|(_, v)| v.expires)
            .map(|(id, _)| id.clone())
    {
        cache.results.remove(&key);
    }
    let result_id = uuid();
    let answer = data.answer.clone();
    cache.results.insert(
        result_id.clone(),
        ResultEntry {
            owner: owner.into(),
            expires: Instant::now() + Duration::from_secs(3600),
            data: Arc::new(data),
        },
    );
    Ok(Generated { result_id, answer })
}

pub(super) fn release_result(owner: &str, id: &str) {
    if let Ok(mut cache) = CACHE.lock() {
        cache.results.retain(|key, v| key != id || v.owner != owner);
        cache
            .tickets
            .retain(|_, v| v.result_id != id || v.owner != owner);
    }
}
pub(crate) fn release_window(owner: &str) {
    if let Ok(mut cache) = CACHE.lock() {
        cache.results.retain(|_, v| v.owner != owner);
        cache.tickets.retain(|_, v| v.owner != owner);
    }
    execute::release_window(owner);
}
pub(super) fn invalidate(file: Option<&str>) {
    if let Ok(mut cache) = CACHE.lock() {
        if let Some(id) = file {
            cache
                .results
                .retain(|_, v| !v.data.sources.iter().any(|s| s.id == id));
        } else {
            cache.results.clear();
            cache.tickets.clear();
        }
    }
}

#[tauri::command]
pub fn release_study_save(
    window: WebviewWindow,
    result_id: Option<String>,
    preview_id: Option<String>,
) -> Res<()> {
    if let Some(id) = result_id {
        release_result(window.label(), &id);
    }
    if let Some(id) = preview_id {
        let mut cache = CACHE.lock().map_err(err)?;
        cache
            .tickets
            .retain(|key, v| key != &id || v.owner != window.label());
    }
    Ok(())
}

fn snapshot(c: &Connection, owner: &str, id: &str) -> Res<Arc<Snapshot>> {
    let quick = {
        let mut cache = CACHE.lock().map_err(err)?;
        cache.prune();
        cache
            .results
            .get(id)
            .filter(|v| v.owner == owner)
            .map(|v| v.data.clone())
    };
    let data = match quick {
        Some(data) => data,
        None => Arc::new(execute::final_result(c, owner, id)?),
    };
    if data.answer.is_empty() || inventory::stamp(c, &data.query)?.1 != data.stamp {
        return Err(CHANGED.into());
    }
    Ok(data)
}

// 推荐使用本地关联与名称。只返回目录、已引用资料的关系和可展示的来源，不返回其它笔记正文。
fn context(c: &Connection, owner: &str, id: &str) -> Res<Value> {
    let s = snapshot(c, owner, id)?;
    let refs = list_files(c, &s.query.scope)?;
    let mut courses = vec![];
    let mut points = vec![];
    let mut seen = HashSet::new();
    let index = load_point_index(c)?;
    for f in &refs {
        if !seen.insert(&f.course_id) {
            continue;
        }
        let course = course::find_course(c, &f.course_id)?.ok_or(CHANGED)?;
        courses.push(json!({"id":course.id,"name":course.name}));
        for p in kp::list_by_course(c, &f.course_id)? {
            points.push(
                json!({"id":p.id,"title":p.title,"parent_id":p.parent_id,"course_id":p.course_id,
                "path":path_titles(&index,Some(&p.id)).join(" / ")}),
            );
        }
    }
    let mut linked = HashMap::new();
    for n in s.answer.iter().flat_map(|a| &a.sources) {
        let src = s.sources.get(n.wrapping_sub(1)).ok_or(CHANGED)?;
        // 推荐项不影响用户手动选目录。提交所需的关联仍在 build 内严格复核。
        if !linked.contains_key(&src.id)
            && let Ok(rows) = links::list_material_links(c, &src.id)
        {
            linked.insert(
                src.id.clone(),
                rows.into_iter()
                    .map(|l| l.knowledge_point_id)
                    .collect::<Vec<_>>(),
            );
        }
    }
    Ok(
        json!({"courses":courses,"points":points,"linked":linked,"parts":s.answer,"sources":s.sources,"scope_label":s.scope_label}),
    )
}

#[tauri::command]
pub async fn study_save_context(
    app: AppHandle,
    window: WebviewWindow,
    result_id: String,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = db::get_connection(&app)?;
        let tx = Transaction::new_unchecked(&c, TransactionBehavior::Deferred).map_err(err)?;
        context(&tx, window.label(), &result_id)
    })
    .await
    .map_err(err)?
}

fn notes(c: &Connection, point: &str) -> Res<Vec<Value>> {
    let mut stmt = c
        .prepare(
            "SELECT id,title,updated_at,substr(content,1,100) FROM notes
        WHERE knowledge_point_id=?1 AND NOT EXISTS(SELECT 1 FROM note_trash WHERE note_id=notes.id)
        ORDER BY updated_at DESC,rowid DESC",
        )
        .map_err(err)?;
    stmt.query_map([point],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,
        "updated_at":r.get::<_,String>(2)?,"first":r.get::<_,String>(3)?.lines().next().unwrap_or_default()})))
        .map_err(err)?.collect::<Result<_,_>>().map_err(err)
}
#[tauri::command]
pub async fn study_save_notes(app: AppHandle, point_id: String) -> Res<Vec<Value>> {
    tauri::async_runtime::spawn_blocking(move || notes(&db::get_connection(&app)?, &point_id))
        .await
        .map_err(err)?
}

fn check_privacy(c: &Connection, s: &Snapshot, d: &Draft) -> Res<()> {
    let files = list_files(c, &s.query.scope)?;
    if !files.iter().any(|f| f.course_id == d.course_id) {
        return Err("请选择来源课程".into());
    }
    let privacy = get_backend_settings(c)?.privacy;
    if privacy.local_only_course_ids.contains(&d.course_id) {
        return Ok(());
    }
    let mut private = false;
    for f in &files {
        if privacy.local_only_course_ids.contains(&f.course_id)
            || (!privacy.local_only_tag_ids.is_empty()
                && links::list_material_tags(c, &f.id)?
                    .iter()
                    .any(|t| privacy.local_only_tag_ids.contains(&t.id)))
        {
            private = true;
            break;
        }
    }
    if private {
        if let Target::AppendNote { note_id, .. } = &d.target
            && tag::tags_of_note(c, note_id)?
                .iter()
                .any(|t| privacy.local_only_tag_ids.contains(&t.id))
        {
            return Ok(());
        }
        return Err("本轮包含仅本地资料，请选择仅本地课程或带仅本地标签的笔记".into());
    }
    Ok(())
}

fn build(c: &Connection, s: &Snapshot, d: &Draft) -> Res<Plan> {
    check_privacy(c, s, d)?;
    let course = course::find_course(c, &d.course_id)?.ok_or(CONFLICT)?;
    let mut path = vec![course.name];
    let mut old = String::new();
    let mut version = String::new();
    let mut section = "";
    let mut current = None;
    let parent = match &d.target {
        Target::CreatePoint { parent_id, .. } => parent_id.as_deref(),
        Target::CreateNote { point_id, .. } | Target::AppendNote { point_id, .. } => {
            Some(point_id.as_str())
        }
    };
    if let Some(id) = parent {
        let point = kp::find_point(c, id)?
            .filter(|p| p.course_id == d.course_id)
            .ok_or(CONFLICT)?;
        path.extend(path_titles(&load_point_index(c)?, Some(id)));
        version.push_str(&point.updated_at);
    }
    let title = match &d.target {
        Target::CreatePoint {
            parent_id,
            name,
            description,
            title,
        } => {
            let (name, _) = kp::validate_point_input(name, description)?;
            if kp::sibling_title_exists(c, &d.course_id, parent_id.as_deref(), &name)? {
                return Err("此位置已有同名知识点，请改为补充".into());
            }
            path.push(name);
            title.trim().to_owned()
        }
        Target::CreateNote { point_id, title } => {
            current = Some(point_id.as_str());
            title.trim().to_owned()
        }
        Target::AppendNote {
            point_id,
            note_id,
            heading,
        } => {
            current = Some(point_id.as_str());
            let note = note::find_active_note(c, note_id)?
                .filter(|n| n.knowledge_point_id == *point_id)
                .ok_or(CONFLICT)?;
            old = note.content;
            version.push_str(&note.updated_at);
            section = heading.trim();
            if section.chars().count() > 200 || section.contains(['\r', '\n']) {
                return Err("小节标题须在一行内，最多 200 字".into());
            }
            note.title
        }
    };
    if title.trim().is_empty() || title.chars().count() > 200 {
        return Err("笔记标题必填，最多 200 字".into());
    }
    let (content, links) = content::compose(c, s, d, current, &old, section)?;
    Ok(Plan {
        path: path.join(" / "),
        title,
        before: old,
        content,
        links,
        version,
    })
}

fn preview(c: &Connection, owner: &str, d: Draft) -> Res<Value> {
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Deferred).map_err(err)?;
    let s = snapshot(&tx, owner, &d.result_id)?;
    let plan = build(&tx, &s, &d)?;
    let mut response = serde_json::to_value(&plan).map_err(err)?;
    if !plan.links.iter().any(|l| l.action == "limit") {
        let id = uuid();
        let mut cache = CACHE.lock().map_err(err)?;
        cache.prune();
        if cache.tickets.len() >= 128 {
            return Err("预览过多，请关闭其他保存窗口后重试".into());
        }
        cache.tickets.insert(
            id.clone(),
            Arc::new(Ticket {
                owner: owner.into(),
                result_id: d.result_id.clone(),
                expires: Instant::now() + Duration::from_secs(900),
                state: Mutex::new(Status::Pending(d, plan)),
            }),
        );
        response["preview_id"] = json!(id);
    }
    Ok(response)
}

#[tauri::command]
pub async fn preview_study_knowledge_save(
    app: AppHandle,
    window: WebviewWindow,
    draft: Draft,
) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        preview(&db::get_connection(&app)?, window.label(), draft)
    })
    .await
    .map_err(err)?
}

fn write(c: &Connection, owner: &str, d: &Draft, plan: &Plan) -> Res<Receipt> {
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    let s = snapshot(&tx, owner, &d.result_id)?;
    if &build(&tx, &s, d)? != plan {
        return Err(CONFLICT.into());
    }
    let (point_id, note_id, created_point) = match &d.target {
        Target::CreatePoint {
            parent_id,
            name,
            description,
            ..
        } => {
            let p = kp::create_point(&tx, &d.course_id, parent_id.as_deref(), name, description)?;
            (p.id, None, true)
        }
        Target::CreateNote { point_id, .. } => (point_id.clone(), None, false),
        Target::AppendNote {
            point_id, note_id, ..
        } => (point_id.clone(), Some(note_id.clone()), false),
    };
    let appended = note_id.is_some();
    let payload = note::SaveNotePayload {
        note_id,
        knowledge_point_id: point_id.clone(),
        title: plan.title.clone(),
        content: plan.content.clone(),
    };
    let now = chrono::Utc::now();
    let (saved, _) = if appended {
        note::append_study_note_in_transaction(&tx, payload, now)?
    } else {
        note::insert_note_in_transaction(&tx, payload, now)?
    };
    for link in plan.links.iter().filter(|l| l.action == "add") {
        // 关联表要求起止成对，单页关联的起点和终点相同。
        let loc = link.locator.as_deref();
        links::link_material_point(&tx, &link.id, &point_id, loc, loc)?;
    }
    if created_point {
        hooks::on_point_changed(&tx, &point_id, None)?;
    }
    hooks::on_note_saved(&tx, &saved.id, None)?;
    tx.commit().map_err(err)?;
    Ok(Receipt {
        course_id: d.course_id.clone(),
        point_id,
        note_id: saved.id,
        created_point,
        appended,
        linked: plan.links.iter().filter(|l| l.action == "add").count(),
        retained: plan.links.iter().filter(|l| l.action == "keep").count(),
        index_pending: false,
    })
}

fn ticket(owner: &str, id: &str) -> Res<Arc<Ticket>> {
    let mut cache = CACHE.lock().map_err(err)?;
    cache.prune();
    cache
        .tickets
        .get(id)
        .filter(|v| v.owner == owner)
        .cloned()
        .ok_or(EXPIRED.into())
}

#[tauri::command]
pub async fn study_save_receipt(window: WebviewWindow, preview_id: String) -> Res<Option<Receipt>> {
    tauri::async_runtime::spawn_blocking(move || {
        let t = ticket(window.label(), &preview_id)?;
        let state = t.state.lock().map_err(err)?;
        Ok(match &*state {
            Status::Done(receipt) => Some(receipt.clone()),
            _ => None,
        })
    })
    .await
    .map_err(err)?
}

// 只串行化相同预览的提交，不在全局缓存锁内执行数据库或索引操作。
fn apply(
    c: &Connection,
    owner: &str,
    id: &str,
    confirm: bool,
    service: Option<&IndexService>,
) -> Res<Receipt> {
    apply_with_wake(c, owner, id, confirm, || {
        hooks::wake_auto_update_after_commit(c, service, false)
    })
}

fn apply_with_wake(
    c: &Connection,
    owner: &str,
    id: &str,
    confirm: bool,
    wake: impl FnOnce() -> Res<()>,
) -> Res<Receipt> {
    if !confirm {
        return Err("请先确认保存".into());
    }
    let ticket = ticket(owner, id)?;
    let mut state = ticket.state.lock().map_err(err)?;
    match &*state {
        Status::Done(receipt) => return Ok(receipt.clone()),
        Status::Invalid => return Err(EXPIRED.into()),
        _ => {}
    }
    let Status::Pending(d, plan) = std::mem::replace(&mut *state, Status::Invalid) else {
        unreachable!()
    };
    let mut result = write(c, owner, &d, &plan)?;
    *state = Status::Done(result.clone());
    if wake().is_err() {
        result.index_pending = true;
        *state = Status::Done(result.clone());
    }
    Ok(result)
}

#[tauri::command]
pub async fn apply_study_knowledge_save(
    app: AppHandle,
    window: WebviewWindow,
    preview_id: String,
    confirm: bool,
) -> Res<Receipt> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.try_state::<IndexService>();
        apply(
            &db::get_connection(&app)?,
            window.label(),
            &preview_id,
            confirm,
            service.as_deref(),
        )
    })
    .await
    .map_err(err)?
}
