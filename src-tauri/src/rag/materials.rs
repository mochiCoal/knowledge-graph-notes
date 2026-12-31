//! 资料使用阅读器的分段全文索引。范围由本次请求显式给定，绝不回退到笔记或全库。
use crate::materials::reading::locator_for_kind;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Scope {
    Course(String),
    Files(Vec<FileRef>),
}

#[derive(Clone, Deserialize, Serialize, Debug)]
pub(crate) struct FileRef {
    pub id: String,
    pub course_id: String,
}

#[derive(Clone, Deserialize, Serialize, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Qa,
    Summary,
    Quiz,
}

#[derive(Clone, Deserialize, Serialize, Debug)]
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
    pub title: String,
    pub selection: &'static str,
}

fn db_err(e: rusqlite::Error) -> String {
    format!("读取资料索引失败，{e}")
}

pub(crate) fn files(c: &Connection, scope: &Scope) -> Result<Vec<FileRef>, String> {
    match scope {
        Scope::Course(course) if !course.trim().is_empty() => {
            let mut q = c
                .prepare("SELECT id FROM materials WHERE course_id=?1 ORDER BY created_at,name,id")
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
            let mut exists = c
                .prepare("SELECT EXISTS(SELECT 1 FROM materials WHERE id=?1 AND course_id=?2)")
                .map_err(db_err)?;
            for file in selected {
                if file.id.is_empty() || file.course_id.is_empty() || !seen.insert(&file.id) {
                    return Err("资料选择无效，请重新选择".into());
                }
                if !exists
                    .query_row(params![file.id, file.course_id], |r| r.get::<_, bool>(0))
                    .map_err(db_err)?
                {
                    return Err("资料已移动或删除，请重新选择".into());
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

#[derive(Debug)]
struct Term {
    text: String,
    weight: f64,
    weak: bool,
}

fn terms(question: &str, sample: bool) -> Vec<Term> {
    let mut text = question.to_lowercase();
    for filler in [
        "请问",
        "请解释",
        "请说明",
        "帮我",
        "麻烦",
        "一下",
        "为什么",
        "什么是",
        "是什么",
        "什么叫",
        "有哪些",
        "如何",
        "怎么",
    ] {
        text = text.replace(filler, " ");
    }
    if sample {
        for filler in [
            "分点列出",
            "重点总结",
            "出三道题",
            "出三道",
            "出题",
            "重点",
            "总结",
            "分点",
            "要求",
            "请",
            "练习题",
            "自测题",
            "参考答案",
        ] {
            text = text.replace(filler, " ");
        }
    }
    let mut words: Vec<Term> = Vec::new();
    let mut add = |word: String, weight: f64| {
        if matches!(
            word.as_str(),
            "is" | "what"
                | "the"
                | "a"
                | "an"
                | "of"
                | "to"
                | "in"
                | "on"
                | "and"
                | "or"
                | "for"
                | "how"
                | "why"
                | "which"
                | "are"
                | "do"
                | "does"
                | "是"
                | "在"
                | "请"
        ) {
            return;
        }
        let weak = matches!(
            word.as_str(),
            "资料" | "关于" | "方法" | "区别" | "定义" | "内容" | "文档"
        );
        let weight = if weak { weight * 0.2 } else { weight };
        if let Some(existing) = words.iter_mut().find(|t| t.text == word) {
            existing.weight = existing.weight.max(weight);
        } else {
            words.push(Term {
                text: word,
                weight,
                weak,
            });
        }
    };
    for part in text.split(|c: char| !c.is_alphanumeric() || "的吗呢了和与及或".contains(c))
    {
        let chars: Vec<_> = part.chars().collect();
        for run in chars.chunk_by(|a, b| a.is_ascii() == b.is_ascii()) {
            if run[0].is_ascii() {
                add(run.iter().collect(), 1.0);
                continue;
            }
            match run.len() {
                1 => add(run.iter().collect(), 0.8),
                2 => add(run.iter().collect(), 1.5),
                3..=8 => add(run.iter().collect(), 2.0),
                _ => {}
            }
            if run.len() >= 3 {
                for pair in run.windows(2) {
                    add(pair.iter().collect(), 1.0)
                }
            }
        }
    }
    words.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    words.truncate(24);
    words
}

const MAX_WINDOW: usize = 800;
#[derive(Clone, Copy)]
pub(crate) struct SelectionLimits {
    pub chars: usize,
    pub samples: usize,
    pub max_qa: usize,
    pub per_file: usize,
}
#[cfg(test)]
const BASELINE: SelectionLimits = SelectionLimits {
    chars: 6000,
    samples: 12,
    max_qa: 8,
    per_file: 4,
};
const SAMPLE_CHARS: usize = 500;

fn sentence_end(ch: char) -> bool {
    "。！？；.!?;\n".contains(ch)
}

// 所有界限用字符计数，返回可安全切片的 UTF-8 字节范围。一个分段对应一个原始定位。
fn windows(body: &str) -> Vec<std::ops::Range<usize>> {
    let chars: Vec<_> = body.char_indices().collect();
    let offset = |i: usize| chars.get(i).map_or(body.len(), |c| c.0);
    let mut start = 0;
    let mut result = Vec::new();
    while start < chars.len() {
        let end = if chars.len() - start <= MAX_WINDOW {
            chars.len()
        } else {
            (start + 400..=start + MAX_WINDOW)
                .filter(|i| sentence_end(chars[i - 1].1))
                .min_by_key(|i| i.abs_diff(start + 750))
                .unwrap_or(start + MAX_WINDOW)
        };
        result.push(offset(start)..offset(end));
        if end == chars.len() {
            break;
        }
        start = (end - 120..end)
            .find(|i| sentence_end(chars[i - 1].1))
            .unwrap_or(end - 120);
    }
    result
}

// 候选不持有页正文。选定后按主键回取，避免整课文字常驻内存。
struct Window {
    file: usize,
    seq: i64,
    ocr: bool,
    range: std::ops::Range<usize>,
    len: usize,
    fingerprint: u64,
    freq: Vec<(usize, usize, bool)>,
    first: usize,
    last: usize,
    score: f64,
}

fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    for word in text.split_whitespace() {
        word.hash(&mut hash);
    }
    hash.finish()
}

fn candidates(
    c: &Connection,
    files: &[FileRef],
    terms: &[Term],
    sample: bool,
) -> Result<Vec<Window>, String> {
    let mut rows = c
        .prepare(
            "SELECT m.kind,s.seq,s.ocr,s.locator,s.title,s.content
        FROM materials m JOIN material_search_sections s ON s.material_id=m.id
        WHERE m.id=?1 AND m.course_id=?2 ORDER BY s.ocr,s.seq",
        )
        .map_err(db_err)?;
    let mut all = Vec::new();
    let mut df = vec![0usize; terms.len()];
    let mut sum = 0usize;
    for (file, f) in files.iter().enumerate() {
        let mut native = HashSet::new();
        let mut cursor = rows.query(params![f.id, f.course_id]).map_err(db_err)?;
        while let Some(row) = cursor.next().map_err(db_err)? {
            let kind: String = row.get(0).map_err(db_err)?;
            let seq: i64 = row.get(1).map_err(db_err)?;
            let ocr: bool = row.get(2).map_err(db_err)?;
            let locator: String = row.get(3).map_err(db_err)?;
            let title: String = row.get::<_, String>(4).map_err(db_err)?.to_lowercase();
            let body: String = row.get(5).map_err(db_err)?;
            if !locator_for_kind(&kind, &locator) || body.trim().is_empty() {
                continue;
            }
            if kind == "pdf" {
                let page = (locator, fingerprint(&body.to_lowercase()));
                if ocr && native.contains(&page) {
                    continue;
                }
                if !ocr {
                    native.insert(page);
                }
            }
            for range in windows(&body) {
                let raw = &body[range.clone()];
                let lower = raw.to_lowercase();
                let len = raw.trim().chars().count();
                if len == 0 {
                    continue;
                }
                let (mut first, mut last) = (usize::MAX, 0);
                let mut freq = Vec::new();
                for (i, term) in terms.iter().enumerate() {
                    let mut matches = lower.match_indices(&term.text);
                    let Some((pos, _)) = matches.next() else {
                        continue;
                    };
                    let mut end = pos;
                    let mut count = 1;
                    for (p, _) in matches {
                        count += 1;
                        end = p;
                    }
                    df[i] += 1;
                    freq.push((i, count, title.contains(&term.text)));
                    if !term.weak {
                        first = first.min(range.start + pos);
                        last = last.max(range.start + end);
                    }
                }
                // 不同长段可能截出同一段导语，抽样按实际可见的摘录去重。
                let digest = if sample && len > SAMPLE_CHARS {
                    fingerprint(
                        &sample_excerpt(raw.trim(), terms, first != usize::MAX).to_lowercase(),
                    )
                } else {
                    fingerprint(&lower)
                };
                sum += len;
                all.push(Window {
                    file,
                    seq,
                    ocr,
                    range,
                    len,
                    first,
                    last,
                    freq,
                    fingerprint: digest,
                    score: 0.,
                });
            }
        }
    }
    let n = all.len() as f64;
    let avg = sum as f64 / n.max(1.);
    let idf: Vec<_> = df
        .iter()
        .map(|&count| ((n + 1.) / (count as f64 + 0.5)).ln())
        .collect();
    for w in &mut all {
        if w.first == usize::MAX {
            continue;
        }
        for &(i, count, in_title) in &w.freq {
            let tf = count as f64;
            let norm = 1.2 * (0.25 + 0.75 * w.len as f64 / avg);
            w.score +=
                terms[i].weight * idf[i] * tf * 2.2 / (tf + norm) * if in_title { 1.2 } else { 1. };
        }
        w.freq = Vec::new();
    }
    all.sort_by_key(|w| (w.file, w.seq, w.ocr, w.range.start));
    Ok(all)
}

fn read_window(c: &Connection, f: &FileRef, w: &Window, focused: bool) -> Result<Source, String> {
    c.query_row(
        "SELECT m.name,m.kind,s.locator,s.title,substr(CAST(s.content AS BLOB),?5,?6)
        FROM materials m JOIN material_search_sections s ON s.material_id=m.id
        WHERE m.id=?1 AND m.course_id=?2 AND s.seq=?3 AND s.ocr=?4",
        params![
            f.id,
            f.course_id,
            w.seq,
            w.ocr,
            w.range.start as i64 + 1,
            w.range.len() as i64
        ],
        |row| {
            let text = String::from_utf8(row.get::<_, Vec<u8>>(4)?)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            Ok(Source {
                id: f.id.clone(),
                course_id: f.course_id.clone(),
                name: row.get(0)?,
                kind: row.get(1)?,
                locator: row.get(2)?,
                title: row.get(3)?,
                ocr: w.ocr,
                excerpt: text.trim().into(),
                selection: if focused { "match" } else { "sample" },
            })
        },
    )
    .map_err(db_err)
}

fn qa_windows(all: &[Window], reasons: &mut [&'static str], limits: SelectionLimits) -> Vec<usize> {
    let mut order: Vec<_> = (0..all.len()).filter(|&i| all[i].score > 0.).collect();
    order.sort_by(|&a, &b| all[b].score.total_cmp(&all[a].score));
    let min = order.first().map_or(0., |&i| all[i].score * 0.25);
    let mut chosen: Vec<usize> = Vec::new();
    let mut seen = HashSet::new();
    let mut used = 0;
    let mut locations = HashSet::new();
    let mut counts = vec![0; reasons.len()];
    for i in order {
        let w = &all[i];
        if w.score < min {
            break;
        }
        let location = (w.file, w.seq, w.ocr, w.first, w.last);
        if seen.contains(&w.fingerprint) || locations.contains(&location) {
            if reasons[w.file] == "no_match" {
                reasons[w.file] = "duplicate";
            }
            continue;
        }
        reasons[w.file] = "budget";
        if chosen.len() >= limits.max_qa
            || (used + w.len > limits.chars && !chosen.is_empty())
            || counts[w.file] >= limits.per_file
        {
            continue;
        }
        counts[w.file] += 1;
        locations.insert(location);
        seen.insert(w.fingerprint);
        used += w.len;
        chosen.push(i);
    }
    chosen
}

pub(crate) struct Retrieval {
    pub sources: Vec<Source>,
    pub files: Vec<FileRef>,
    pub reasons: Vec<&'static str>,
    pub focus_missed: bool,
}

#[cfg(test)]
pub(crate) fn search(c: &Connection, input: &Query) -> Result<Retrieval, String> {
    search_limited(c, input, BASELINE)
}

pub(crate) fn search_limited(
    c: &Connection,
    input: &Query,
    limits: SelectionLimits,
) -> Result<Retrieval, String> {
    if input.question.chars().count() > 600
        || (input.mode == Mode::Qa && input.question.trim().is_empty())
    {
        return Err("请输入问题，最多 600 字".into());
    }
    let files = files(c, &input.scope)?;
    let sample = input.mode != Mode::Qa;
    let terms = terms(&input.question, sample);
    let all = candidates(c, &files, &terms, sample)?;
    let mut reasons = vec!["no_text"; files.len()];
    for w in &all {
        reasons[w.file] = if sample { "sample" } else { "no_match" };
    }
    let mut sources = Vec::new();
    let focus_missed = sample && terms.iter().any(|t| !t.weak) && all.iter().all(|w| w.score == 0.);
    let chosen = if sample {
        sample_windows(&all, files.len(), limits.samples.min(all.len()))
    } else {
        qa_windows(&all, &mut reasons, limits)
    };
    for i in chosen {
        let w = &all[i];
        let mut src = read_window(c, &files[w.file], w, w.score > 0.)?;
        if sample {
            src.excerpt = sample_excerpt(&src.excerpt, &terms, w.score > 0.);
        }
        sources.push(src);
    }
    Ok(Retrieval {
        sources,
        files,
        reasons,
        focus_missed,
    })
}

#[cfg(test)]
pub(crate) fn retrieve(c: &Connection, input: &Query) -> Result<Vec<Source>, String> {
    Ok(search(c, input)?.sources)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FIXTURE_COURSE_DS, open_fixture_db};
    fn seed(c: &Connection, n: usize) -> Query {
        for i in 0..n {
            let id = format!("file-{i:03}");
            c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
                VALUES(?1,?2,?1,?1,'pdf',1,'test','t','t')",params![id,FIXTURE_COURSE_DS]).unwrap();
            c.execute(
                "INSERT INTO material_ocr_pages VALUES(?1,1,?2,'t')",
                params![id, format!("讲义{i}")],
            )
            .unwrap();
        }
        Query {
            scope: Scope::Course(FIXTURE_COURSE_DS.into()),
            mode: Mode::Summary,
            question: String::new(),
        }
    }

    #[test]
    fn query_terms_limits_and_boundaries() {
        let words = terms("BFS与树的遍历，栈和队列的区别 IPv6", false);
        for key in ["bfs", "树", "遍历", "栈", "队列", "区别", "ipv6"] {
            assert!(words.iter().any(|w| w.text == key));
        }
        assert!(terms("请问什么是？", false).is_empty());
        assert_eq!(terms("地理", false)[0].text, "地理");
        assert_eq!(
            terms(
                &(0..60).map(|i| format!("k{i} ")).collect::<String>(),
                false
            )
            .len(),
            24
        );
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let mut q = seed(&c, 1);
        q.mode = Mode::Qa;
        q.question = "树".repeat(600);
        assert!(search(&c, &q).is_ok());
        q.question.push('树');
        assert!(search(&c, &q).is_err());
        let body = format!("{}遍历😀{}尾", "树".repeat(795), "段".repeat(2300));
        let ranges = windows(&body);
        assert!(
            ranges
                .iter()
                .all(|r| body[r.clone()].chars().count() <= 800)
        );
        assert_eq!(ranges.last().unwrap().end, body.len());
        assert!(ranges.iter().any(|r| body[r.clone()].contains("遍历😀")));
    }

    #[test]
    fn stable_threshold_caps_and_ocr_deduplication() {
        let scores = [100., 25., 24., 90., 80., 70., 60., 50., 40., 30.];
        let all: Vec<_> = scores
            .iter()
            .enumerate()
            .map(|(i, &score)| Window {
                file: if i >= 3 { 0 } else { i },
                seq: i as i64,
                ocr: false,
                range: 0..600,
                len: 600,
                fingerprint: i as u64,
                freq: vec![],
                first: 0,
                last: 5,
                score,
            })
            .collect();
        assert_eq!(
            qa_windows(&all, &mut ["no_match"; 3], BASELINE),
            vec![0, 3, 4, 5, 1]
        );
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let mut q = seed(&c, 3);
        q.mode = Mode::Qa;
        q.question = "邻接表 方法".into();
        c.execute("UPDATE material_ocr_pages SET content='方法'", [])
            .unwrap();
        for i in 1..=5 {
            c.execute("INSERT INTO material_sections VALUES('file-000',?1,'page:'||?1,'标题','邻接表 节点'||?1,1,'t')",[i]).unwrap();
        }
        c.execute(
            "UPDATE material_ocr_pages SET content='邻接表  节点1' WHERE material_id='file-000'",
            [],
        )
        .unwrap();
        c.execute(
            "UPDATE material_ocr_pages SET content='邻接表 节点6' WHERE material_id='file-002'",
            [],
        )
        .unwrap();
        let result = search(&c, &q).unwrap();
        assert_eq!(result.sources.len(), 5);
        assert_eq!(result.sources.iter().filter(|s| s.ocr).count(), 1);
        assert_eq!(result.sources[0].id, "file-000");
        assert_eq!(result.reasons[1], "no_match");
        q.scope = Scope::Files(
            ["file-002", "file-000"]
                .map(|s| FileRef {
                    id: s.into(),
                    course_id: FIXTURE_COURSE_DS.into(),
                })
                .into(),
        );
        assert_eq!(retrieve(&c, &q).unwrap()[0].id, "file-002");
    }

    #[test]
    fn sample_deduplication_uses_visible_excerpt_within_each_file() {
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        let mut q = seed(&c, 2);
        let intro = "讲义导语。".repeat(105);
        c.execute(
            "UPDATE material_ocr_pages SET content=?1 || '第一章'",
            [&intro],
        )
        .unwrap();
        c.execute(
            "INSERT INTO material_ocr_pages VALUES('file-000',2,?1 || '拓扑排序','t')",
            [&intro],
        )
        .unwrap();
        let samples = retrieve(&c, &q).unwrap();
        assert_eq!(samples.len(), 2);
        assert_ne!(samples[0].id, samples[1].id);
        assert_eq!(samples[0].excerpt, samples[1].excerpt);
        q.question = "重点总结拓扑排序".into();
        let focused = retrieve(&c, &q).unwrap();
        assert_eq!(focused.len(), 3);
        assert!(focused[0].excerpt.contains("拓扑排序"));
    }

    #[test]
    fn samples_keep_endpoints_focus_and_missing_text_counts() {
        for n in [1, 3, 12, 13, 100, 101] {
            let f = open_fixture_db();
            let c = f.open_connection().unwrap();
            let mut q = seed(&c, n);
            let result = search(&c, &q).unwrap();
            assert_eq!(result.sources.len(), n.min(12));
            assert_eq!(
                result.sources.last().unwrap().id,
                format!("file-{:03}", n - 1)
            );
            q.mode = Mode::Quiz;
            q.question = "重点总结拓扑排序".into();
            assert!(search(&c, &q).unwrap().focus_missed);
            if n == 13 {
                c.execute(
                    "DELETE FROM material_ocr_pages WHERE material_id IN ('file-003','file-012')",
                    [],
                )
                .unwrap();
                let body = format!("{}拓扑排序在末尾。", "开头".repeat(370));
                c.execute(
                    "UPDATE material_ocr_pages SET content=?1 WHERE material_id='file-011'",
                    [body],
                )
                .unwrap();
                let result = search(&c, &q).unwrap();
                assert_eq!(result.files.len(), 13);
                assert_eq!(
                    result.reasons.iter().filter(|s| **s == "no_text").count(),
                    2
                );
                assert_eq!(result.sources.len(), 11);
                assert!(result.sources[0].excerpt.contains("拓扑排序"));
                assert!(
                    result
                        .sources
                        .iter()
                        .all(|s| s.excerpt.chars().count() <= 500)
                );
            }
        }
    }
}

fn spread(indices: &[usize], count: usize) -> Vec<usize> {
    let count = count.min(indices.len());
    if count < 2 {
        return indices[..count].to_vec();
    }
    (0..count)
        .map(|k| indices[k * (indices.len() - 1) / (count - 1)])
        .collect()
}

fn sample_windows(all: &[Window], file_count: usize, limit: usize) -> Vec<usize> {
    let mut groups = vec![Vec::new(); file_count];
    let mut seen = HashSet::new();
    for (i, w) in all.iter().enumerate() {
        if seen.insert((w.file, w.fingerprint)) {
            groups[w.file].push(i);
        }
    }
    let files: Vec<_> = (0..file_count).filter(|&i| !groups[i].is_empty()).collect();
    let mut focused = Vec::new();
    let mut remaining = Vec::new();
    for file in files {
        let score = groups[file]
            .iter()
            .map(|&i| all[i].score)
            .fold(0., f64::max);
        if score > 0. {
            focused.push((file, score))
        } else {
            remaining.push(file)
        }
    }
    focused.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut selected: Vec<_> = focused.into_iter().take(limit).map(|(f, _)| f).collect();
    selected.extend(spread(&remaining, limit - selected.len()));
    // 先给每个文件一个名额。最后按轮次输出，收紧模型预算时优先移除额外段。
    let mut quota = vec![0; file_count];
    let mut left = limit;
    while left > 0 {
        let before = left;
        for &file in &selected {
            if quota[file] < groups[file].len() {
                quota[file] += 1;
                left -= 1;
                if left == 0 {
                    break;
                }
            }
        }
        if before == left {
            break;
        }
    }
    let mut picks = Vec::new();
    for file in selected {
        let mut group = std::mem::take(&mut groups[file]);
        let mut pick = Vec::new();
        if let Some((pos, _)) = group
            .iter()
            .enumerate()
            .filter(|&(_, &i)| all[i].score > 0.)
            .min_by(|a, b| all[*b.1].score.total_cmp(&all[*a.1].score))
        {
            pick.push(group.remove(pos));
        }
        pick.extend(spread(&group, quota[file] - pick.len()));
        picks.push(pick);
    }
    (0..picks.iter().map(Vec::len).max().unwrap_or(0))
        .flat_map(|round| picks.iter().filter_map(move |v| v.get(round).copied()))
        .collect()
}

fn sample_excerpt(text: &str, terms: &[Term], focused: bool) -> String {
    let chars: Vec<_> = text.chars().collect();
    if chars.len() <= SAMPLE_CHARS {
        return text.to_owned();
    }
    let mut hit = 0;
    if focused {
        let lower = text.to_lowercase();
        for t in terms.iter().filter(|t| !t.weak) {
            if let Some(pos) = lower.find(&t.text) {
                hit = lower[..pos].chars().count().min(chars.len() - 1);
                break;
            }
        }
    }
    let mut start = hit.saturating_sub(160).min(chars.len() - SAMPLE_CHARS);
    if start > 0
        && let Some(pos) = (start..=hit).find(|i| sentence_end(chars[i - 1]))
    {
        start = pos;
    }
    let limit = (start + SAMPLE_CHARS).min(chars.len());
    let end = if limit == chars.len() {
        limit
    } else {
        (hit + 1..=limit)
            .rev()
            .find(|i| sentence_end(chars[i - 1]))
            .unwrap_or(limit)
    };
    chars[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
}
