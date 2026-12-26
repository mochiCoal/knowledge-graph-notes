//! 资料使用阅读器的分段全文索引。范围由本次请求显式给定，绝不回退到笔记或全库。
use crate::materials::reading::locator_for_kind;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Deserialize, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scope {
    Course(String),
    Files(Vec<FileRef>),
}

#[derive(Deserialize, Serialize, Debug)]
pub(crate) struct FileRef {
    pub id: String,
    pub course_id: String,
}

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Qa,
    Summary,
    Quiz,
}

#[derive(Deserialize, Serialize, Debug)]
pub(crate) struct Query {
    pub scope: Scope,
    pub mode: Mode,
    pub question: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct Source {
    pub id: String,
    pub course_id: String,
    pub name: String,
    pub kind: String,
    pub locator: String,
    pub ocr: bool,
    pub excerpt: String,
}

fn db_err(e: rusqlite::Error) -> String {
    format!("读取资料索引失败，{e}")
}

fn files(c: &Connection, scope: &Scope) -> Result<Vec<FileRef>, String> {
    match scope {
        Scope::Course(course) if !course.trim().is_empty() => {
            let mut q = c
                .prepare("SELECT id FROM materials WHERE course_id=?1 ORDER BY id")
                .map_err(db_err)?;
            q.query_map([course], |r| {
                Ok(FileRef {
                    id: r.get(0)?,
                    course_id: course.clone(),
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)
        }
        Scope::Files(selected) if !selected.is_empty() && selected.len() <= 100 => {
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for file in selected {
                if file.id.is_empty() || file.course_id.is_empty() || !seen.insert(&file.id) {
                    return Err("资料选择无效，请重新选择".into());
                }
                out.push(FileRef {
                    id: file.id.clone(),
                    course_id: file.course_id.clone(),
                });
            }
            Ok(out)
        }
        _ => Err("请选择一门课程或 1–100 份资料".into()),
    }
}

// 连续中文词组和英文单词优先。保留中文双字词，便于匹配自然语言问句。
fn terms(question: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cleaned = question.to_lowercase();
    for stop in [
        "请问",
        "请解释",
        "什么是",
        "是什么",
        "为什么",
        "有哪些",
        "如何",
        "怎么",
        "的定义",
        "？",
    ] {
        cleaned = cleaned.replace(stop, " ");
    }
    for word in cleaned
        .split(|v: char| !v.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        out.push(word.to_owned());
        if word.chars().count() > 2 && !word.is_ascii() {
            for pair in word.chars().collect::<Vec<_>>().windows(2) {
                if pair
                    .iter()
                    .all(|v| !v.is_ascii() && !"的吗呢了是与和在".contains(*v))
                {
                    out.push(pair.iter().collect());
                }
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|s| {
        !matches!(
            s.as_str(),
            "的" | "吗" | "呢" | "是" | "和" | "与" | "what" | "is" | "the" | "a"
        ) && seen.insert(s.clone())
    });
    out.truncate(32);
    out
}

const LIMIT: usize = 10;
pub(crate) fn retrieve(c: &Connection, input: &Query) -> Result<Vec<Source>, String> {
    if input.question.chars().count() > 600
        || (input.mode == Mode::Qa && input.question.trim().is_empty())
    {
        return Err("请输入问题，最多 600 字".into());
    }
    let words = terms(&input.question);
    let mut candidates = Vec::new();
    let mut stmt = c
        .prepare(
            "SELECT m.name,m.kind,s.locator,s.content,s.ocr FROM materials m
        JOIN material_search_sections s ON s.material_id=m.id
        WHERE m.id=?1 AND m.course_id=?2 ORDER BY s.seq,s.ocr",
        )
        .map_err(db_err)?;
    for file in files(c, &input.scope)? {
        // 总结、出题均匀抽取全文，避免长文只读开头。
        let count = if input.mode == Mode::Qa {
            0
        } else {
            c.query_row("SELECT count(*) FROM material_search_sections s JOIN materials m ON m.id=s.material_id
                WHERE m.id=?1 AND m.course_id=?2",params![file.id,file.course_id],|row|row.get::<_,i64>(0)).map_err(db_err)? as usize
        };
        let mut index = 0;
        let mut rows = stmt
            .query(params![file.id, file.course_id])
            .map_err(db_err)?;
        let mut best = Vec::new();
        while let Some(row) = rows.next().map_err(db_err)? {
            let position = index;
            index += 1;
            if count > LIMIT && position != best.len() * (count - 1) / (LIMIT - 1) {
                continue;
            }
            let content: String = row.get(3).map_err(db_err)?;
            let kind: String = row.get(1).map_err(db_err)?;
            let locator: String = row.get(2).map_err(db_err)?;
            if content.trim().is_empty() || !locator_for_kind(&kind, &locator) {
                continue;
            }
            let mut score = 0usize;
            let mut center = 0;
            if input.mode == Mode::Qa {
                let lower = content.to_lowercase();
                for word in &words {
                    if let Some(pos) = lower.find(word) {
                        if score == 0 {
                            center = lower[..pos].chars().count();
                        }
                        score += word.chars().count().min(16).pow(2);
                    }
                }
                if score == 0 {
                    continue;
                }
            }
            let source = Source {
                id: file.id.clone(),
                course_id: file.course_id.clone(),
                name: row.get(0).map_err(db_err)?,
                kind,
                locator,
                ocr: row.get(4).map_err(db_err)?,
                excerpt: content
                    .chars()
                    .skip(center.saturating_sub(100))
                    .take(360)
                    .collect(),
            };
            best.push((score, source));
            best.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
            best.truncate(LIMIT);
        }
        // 先取各份资料最匹配的一段，再按轮次和匹配度补齐。
        candidates.extend(best.into_iter().enumerate());
        candidates.sort_by_key(|(rank, (score, _))| (*rank, std::cmp::Reverse(*score)));
        candidates.truncate(LIMIT);
    }
    Ok(candidates
        .into_iter()
        .take(LIMIT)
        .map(|(_, (_, s))| s)
        .collect())
}
