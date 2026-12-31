use super::*;
use plan::Plan;
use source::Candidate;
use std::sync::atomic::AtomicBool;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    entries: Vec<Pick>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pick {
    source_id: String,
    depth: usize,
}
#[derive(Serialize)]
pub(super) struct Draft {
    pub version: Version,
    evidence: HashMap<String, Candidate>,
    omitted: usize,
}
pub(super) fn decode(
    raw: &str,
    plan: &Plan,
    i: usize,
    prior: &[(usize, usize)],
) -> Res<Vec<(usize, usize)>> {
    if raw.len() > 65536 {
        return Err("响应超过 64 KiB".into());
    }
    let response: Response =
        serde_json::from_str(raw).map_err(|_| "返回的 JSON、字段或类型不符合目录协议")?;
    let b = plan.batches[i];
    if response.entries.is_empty() {
        return Err("本批没有可信标题，请检查候选或拆分".into());
    }
    if response.entries.len() > b.end - b.start || prior.len() + response.entries.len() > 5000 {
        return Err("条目过多，请降低详细程度或拆分文件".into());
    }
    let mut picks = prior.to_vec();
    for e in response.entries {
        let Some(idx) = e
            .source_id
            .strip_prefix('S')
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
        else {
            return Err("无法识别来源".into());
        };
        if !(b.start..b.end).contains(&idx) || plan.inv.items[idx].id != e.source_id {
            return Err("候选编号不属于当前批次".into());
        }
        if picks.last().is_some_and(|(last, _)| *last >= idx) {
            return Err("来源重复或顺序错误".into());
        }
        if e.depth >= plan.input.levels || e.depth > picks.last().map_or(0, |(_, d)| d + 1) {
            return Err("层级跳跃或超过档位，请检查前后标题".into());
        }
        picks.push((idx, e.depth));
    }
    Ok(picks)
}
fn chapter(title: &str) -> Option<usize> {
    let prefix = title
        .strip_prefix('第')
        .and_then(|s| s.split_once('章'))
        .map(|p| p.0)
        .unwrap_or_else(|| title.split_whitespace().next().unwrap_or(""));
    prefix.parse().ok().or_else(|| {
        [
            "零", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十",
        ]
        .iter()
        .position(|s| *s == prefix)
    })
}
pub(super) fn merge(plan: &Plan, picks: &[(usize, usize)], cancel: &AtomicBool) -> Res<Draft> {
    let mut evidence = HashMap::new();
    let mut entries = Vec::new();
    let mut coverage = plan.inv.coverage.clone();
    let mut previous = 0;
    let mut number: Option<usize> = None;
    for &(index, depth) in picks {
        source::running(cancel)?;
        let mut c = plan.inv.items[index].clone();
        if c.hint.is_some_and(|hint| hint != depth) {
            c.reasons.push("编号和模型层级不一致".into())
        }
        // A new explicit numbered chapter restarts the hierarchy across batches.
        // Retain the disagreement for review. Never invent a heading or change its page.
        let depth = if c.hint == Some(0) && chapter(&c.title).is_some() {
            0
        } else {
            depth
        };
        if depth == 0 {
            let n = chapter(&c.title);
            if let (Some(last), Some(this)) = (number, n)
                && Some(this) != last.checked_add(1)
            {
                c.reasons.push("章号不连续".into())
            }
            number = n;
        }
        if c.page > previous + 30 {
            coverage.gaps.push([previous + 1, c.page - 1])
        }
        previous = c.page;
        let id = uuid();
        entries.push(Entry {
            id: id.clone(),
            page: c.page,
            title: c.title.clone(),
            depth,
            origin: if c.ocr { Origin::Ocr } else { Origin::Text },
            edited: false,
            reviewed: c.reasons.is_empty(),
        });
        evidence.insert(id, c);
    }
    if coverage.visited > previous + 30 {
        coverage.gaps.push([previous + 1, coverage.visited])
    }
    let version = Version {
        levels: plan.input.levels,
        coverage,
        entries,
    };
    version.validate(plan.input.doc.total, false)?;
    let selected: HashSet<_> = picks.iter().map(|p| p.0).collect();
    let omitted = plan.inv.unmatched
        + plan
            .inv
            .items
            .iter()
            .enumerate()
            .filter(|(i, c)| !selected.contains(i) && (c.printed.is_some() || c.hint == Some(0)))
            .count();
    Ok(Draft {
        version,
        evidence,
        omitted,
    })
}
