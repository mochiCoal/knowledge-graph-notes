use super::*;
use super::{
    inventory,
    plan::{self, Plan},
};
use serde_json::{Value, json};
use std::collections::HashSet;

pub(super) struct Request {
    pub messages: Vec<PromptMessage>,
    pub links: Vec<Vec<usize>>,
    pub last: bool,
}

pub(super) struct MergeInput<'a> {
    pub stage: usize,
    pub text: &'a str,
    pub sources: &'a [usize],
}

// 保留阶段原答供回看，但不能让“本批未提及”等无出处的推断进入下一层。
// 预览与发送共用同一份顺序。整批无来源时只保留状态，不赋予它其他批的引用。
pub(super) fn merge_inputs<'a>(
    children: &[usize],
    results: &'a [Vec<Paragraph>],
) -> Res<Vec<MergeInput<'a>>> {
    let mut inputs = vec![];
    for &child in children {
        let rows = results.get(child).ok_or("阶段结果尚未生成")?;
        let stage = child + 1;
        let before = inputs.len();
        for row in rows.iter().filter(|row| !row.sources.is_empty()) {
            inputs.push(MergeInput {
                stage,
                text: &row.text,
                sources: &row.sources,
            });
        }
        if inputs.len() == before {
            inputs.push(MergeInput {
                stage,
                text: "本批没有带来源的要点",
                sources: &[],
            });
        }
    }
    Ok(inputs)
}

// 批次内编号从 1 开始。links 中的值始终是原始区间在本轮清单中的编号。
pub(super) fn request(
    c: &Connection,
    p: &Plan,
    results: &[Vec<Paragraph>],
    i: usize,
) -> Res<Request> {
    let n = p.nodes.get(i).ok_or("批次不存在")?;
    let mut items = vec![];
    let mut links = vec![];
    for k in n.start..n.end {
        let source = inventory::read(c, &p.refs, &p.pieces[k])?;
        items.push(plan::evidence(items.len() + 1, &source));
        links.push(vec![k + 1]);
    }
    for point in merge_inputs(&n.children, results)? {
        items.push(json!({"编号":items.len()+1,"阶段":point.stage,"结论":point.text,"有原文依据":!point.sources.is_empty()}));
        links.push(point.sources.to_vec());
    }
    let last = i + 1 == p.nodes.len();
    Ok(Request {
        messages: plan::prompt(&p.input, items, last, !n.children.is_empty()),
        links,
        last,
    })
}

fn numbers(row: &Value, links: &[Vec<usize>]) -> Vec<usize> {
    let mut result = vec![];
    for id in row["sources"].as_array().into_iter().flatten() {
        let n = id.as_u64().or_else(|| id.as_str()?.parse().ok());
        if let Some(source) = n
            .and_then(|v| v.checked_sub(1))
            .and_then(|i| links.get(i as usize))
        {
            result.extend_from_slice(source)
        }
    }
    result.sort_unstable();
    result.dedup();
    result
}
fn field<'a>(row: &'a Value, name: &str) -> Option<&'a str> {
    row[name].as_str().map(str::trim).filter(|s| !s.is_empty())
}
pub(super) fn decode(raw: &str, req: &Request, quiz: Option<usize>) -> Res<Vec<Paragraph>> {
    if req.last && quiz.is_none() {
        let mut out = parse_answer(raw, req.links.len())?;
        for point in &mut out {
            point.sources = point
                .sources
                .iter()
                .flat_map(|&i| req.links[i - 1].iter().copied())
                .collect();
            point.sources.sort_unstable();
            point.sources.dedup();
        }
        return Ok(out);
    }
    let invalid = "分批结果格式不完整，请重试本批";
    if !req.last
        && let (Some(a), Some(b)) = (raw.find('{'), raw.rfind('}'))
        && let Some(s) = raw.get(a..=b)
        && let Ok(obj) = serde_json::from_str::<Value>(s)
    {
        if obj["processed"] != json!((1..=req.links.len()).collect::<Vec<_>>()) {
            return Err(invalid.into());
        }
        let points = obj["points"]
            .as_array()
            .filter(|p| !p.is_empty() && p.len() <= 5)
            .ok_or(invalid)?;
        return points
            .iter()
            .map(|v| {
                Ok(Paragraph {
                    text: field(v, "text").ok_or(invalid)?.into(),
                    sources: numbers(v, &req.links),
                })
            })
            .collect();
    }
    let begin = raw.find('[').ok_or(invalid)?;
    let end = raw.rfind(']').ok_or(invalid)?;
    let rows: Vec<Value> =
        serde_json::from_str(raw.get(begin..=end).ok_or(invalid)?).map_err(|_| invalid)?;
    let mut output = vec![];
    let mut seen = HashSet::new();
    if let Some(count) = quiz {
        let mut topics = HashSet::new();
        for row in rows {
            let (Some(question), Some(answer), Some(topic)) = (
                field(&row, "question"),
                field(&row, "answer"),
                field(&row, "topic"),
            ) else {
                continue;
            };
            let sources = numbers(&row, &req.links);
            let key: String = question
                .to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect();
            if sources.is_empty()
                || key.is_empty()
                || !seen.insert(key)
                || !topics.insert((topic.to_lowercase(), sources.clone()))
            {
                continue;
            }
            output.push(Paragraph {
                text: format!(
                    "**第 {} 题 · {}**\n\n{}\n\n**参考答案** {}",
                    output.len() + 1,
                    topic,
                    question,
                    answer
                ),
                sources,
            });
            if output.len() == count {
                break;
            }
        }
        if output.is_empty() {
            return Err("缺少带依据的合格题目，请调整要求".into());
        }
    } else {
        if rows.len() != req.links.len() {
            return Err(invalid.into());
        }
        for (i, row) in rows.iter().enumerate() {
            if row["unit"].as_u64() != Some(i as u64 + 1) {
                return Err(invalid.into());
            }
            let text = field(row, "text").ok_or(invalid)?.to_string();
            let mut sources = numbers(row, &req.links);
            sources.retain(|id| req.links[i].contains(id));
            output.push(Paragraph { text, sources });
        }
        // 保留逐项出处。上层按子节点压缩，避免下一层的单元个数无限增长。
    }
    Ok(output)
}
