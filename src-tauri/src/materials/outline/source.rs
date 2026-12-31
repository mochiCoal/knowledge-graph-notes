use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Deserialize, Default)]
pub(crate) struct Hints {
    layout: Vec<Layout>,
    native: Vec<Native>,
}
#[derive(Deserialize)]
pub(super) struct Layout {
    page: usize,
    line: usize,
    rank: usize,
    strong: bool,
}
#[derive(Deserialize)]
pub(super) struct Native {
    page: usize,
    title: String,
}
#[derive(Debug, Clone, Serialize)]
pub(super) struct Candidate {
    #[serde(rename = "sourceId")]
    pub id: String,
    pub page: usize,
    pub line: usize,
    pub title: String,
    pub hint: Option<usize>,
    pub printed: Option<String>,
    pub ocr: bool,
    pub context: String,
    pub reasons: Vec<String>,
}
pub(super) struct Inventory {
    pub items: Vec<Candidate>,
    pub coverage: Coverage,
    pub stamp: String,
    pub unmatched: usize,
}

pub(super) fn stamp(c: &Connection, d: &Document) -> Res<(usize, String)> {
    let (visited,revision)=c.query_row(
 "SELECT visited_units,index_revision FROM material_extraction_state WHERE material_id=?1 AND digest=?2 AND total_units=?3 AND unit_kind='page' AND parse_version=?4",
 params![d.id,d.digest,d.total as i64,reading::PARSE_VERSION],|r|Ok((r.get::<_,u32>(0)? as usize,r.get::<_,String>(1)?))).map_err(|_|"索引缺失、过期或解析未完成，请等待或重建索引")?;
    if visited > 20000 || visited > d.total {
        return Err("提取范围异常，请重建索引".into());
    }
    let mut fingerprint = Sha256::new();
    fingerprint.update(revision);
    let mut ocr=c.prepare("SELECT page,updated_at,length(content) FROM material_ocr_pages WHERE material_id=?1 ORDER BY page").map_err(err)?;
    let rows = ocr
        .query_map([&d.id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(err)?;
    for row in rows {
        fingerprint.update(serde_json::to_vec(&row.map_err(err)?).map_err(err)?)
    }
    Ok((visited, format!("{:x}", fingerprint.finalize())))
}
fn ranges(pages: impl Iterator<Item = usize>) -> Vec<[usize; 2]> {
    let mut out = Vec::<[usize; 2]>::new();
    for p in pages {
        match out.last_mut() {
            Some([_, end]) if *end + 1 == p => *end = p,
            _ => out.push([p, p]),
        }
    }
    out
}
pub(super) fn running(cancel: &AtomicBool) -> Res<()> {
    if cancel.load(Ordering::SeqCst) {
        Err("已停止，已发送请求可能计费".into())
    } else {
        Ok(())
    }
}
pub(super) fn collect(
    c: &Connection,
    d: &Document,
    hints: Hints,
    cancel: &AtomicBool,
) -> Res<Inventory> {
    running(cancel)?;
    d.check(c, true)?;
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Deferred).map_err(err)?;
    let (visited, stamp) = stamp(&tx, d)?;
    let mut pages = BTreeMap::new();
    let mut size = 0;
    {
        let mut stmt=tx.prepare("SELECT locator,content,ocr FROM material_search_sections WHERE material_id=?1 ORDER BY ocr,seq").map_err(err)?;
        let mut rows = stmt.query([&d.id]).map_err(err)?;
        while let Some(row) = rows.next().map_err(err)? {
            running(cancel)?;
            let p = row
                .get::<_, String>(0)
                .map_err(err)?
                .strip_prefix("page:")
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|p| *p > 0 && *p <= d.total)
                .ok_or("索引页码错误")?;
            let ocr = row.get::<_, bool>(2).map_err(err)?;
            if ocr && pages.contains_key(&p) {
                continue;
            }
            let body = row.get::<_, String>(1).map_err(err)?;
            if body.trim().is_empty() {
                continue;
            }
            size += body.len();
            if body.len() > 512 * 1024
                || size > 16 * 1024 * 1024
                || (!ocr && p > visited)
                || pages.len() >= 20000
            {
                return Err(
                    "文字与 OCR 超过分析上限（20000 页、16 MiB、单页 512 KiB），请拆分资料".into(),
                );
            }
            if pages.insert(p, (body, ocr)).is_some() {
                return Err("正文页重复，请重建索引".into());
            }
        }
    }
    tx.commit().map_err(err)?;
    let coverage = Coverage {
        visited,
        missing: ranges((1..=visited).filter(|p| !pages.contains_key(p))),
        ocr: ranges(pages.iter().filter_map(|(p, (_, o))| o.then_some(*p))),
        gaps: vec![],
    };
    let (items, unmatched) = extract(pages, hints, cancel)?;
    Ok(Inventory {
        items,
        coverage,
        stamp,
        unmatched,
    })
}
fn normalized(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '、' | '。' => '.',
            _ => c,
        })
        .collect::<String>()
        .to_lowercase()
}
fn printed(line: &str) -> Option<(&str, &str)> {
    let end = line.trim_end_matches(|c: char| c.is_ascii_digit() || "ivxlIVXL".contains(c));
    let tail = &line[end.len()..];
    let name = end.trim_end_matches(|c: char| c.is_whitespace() || ".…⋯·．".contains(c));
    (!tail.is_empty()
        && !name.is_empty()
        && name.len() < end.len()
        && end[name.len()..].chars().count() >= 2
        && end[name.len()..].contains(['.', '…', '⋯', '·', '．']))
    .then_some((name, tail))
}
fn number(s: &str) -> Option<usize> {
    let key = normalized(s);
    if key.starts_with('第') && key.chars().take(12).any(|c| "章篇部卷节".contains(c)) {
        return Some(usize::from(key.contains('节') && !key.contains('章')));
    }
    if ["chapter", "part ", "section ", "appendix "]
        .iter()
        .any(|p| s.to_ascii_lowercase().starts_with(p))
    {
        return Some(0);
    }
    let prefix = key
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()?
        .trim_end_matches('.');
    if prefix.is_empty()
        || prefix.starts_with('.')
        || prefix.split('.').any(|n| n.is_empty() || n.len() > 3)
    {
        return None;
    }
    Some(prefix.matches('.').count())
}
fn noise(line: &str) -> bool {
    line.chars().count() > 200
        || line.is_empty()
        || line.ends_with(['。', '；', '！', '？', ';', ',', '，'])
        || line.contains("://")
        || line.contains("……")
        || line.contains("⋯⋯")
        || [
            "图",
            "表",
            "参见",
            "见第",
            "参考第",
            "figure ",
            "fig. ",
            "table ",
            "see ",
            "ignore ",
            "如图",
        ]
        .iter()
        .any(|p| line.to_ascii_lowercase().starts_with(p))
}
fn extract(
    pages: BTreeMap<usize, (String, bool)>,
    hints: Hints,
    cancel: &AtomicBool,
) -> Res<(Vec<Candidate>, usize)> {
    if hints.layout.len() > 100000
        || hints.native.len() > 5000
        || hints.native.iter().any(|m| m.title.len() > 1000)
    {
        return Err("版面提示过多，请简化资料".into());
    }
    let layout: HashMap<_, _> = hints
        .layout
        .into_iter()
        .map(|l| ((l.page, l.line), l))
        .collect();
    let mut native: HashMap<String, Vec<usize>> = HashMap::new();
    for n in hints.native {
        native.entry(normalized(&n.title)).or_default().push(n.page)
    }
    let mut headers = HashMap::<String, usize>::new();
    let mut toc = HashMap::<String, Vec<String>>::new();
    let mut contents = HashSet::new();
    for (&p, (body, _)) in &pages {
        running(cancel)?;
        let mut lines = body.lines().map(str::trim).filter(|s| !s.is_empty());
        for line in lines
            .clone()
            .take(2)
            .chain(lines.clone().rev().take(2))
            .collect::<HashSet<_>>()
        {
            if line.len() <= 800 {
                *headers.entry(normalized(line)).or_default() += 1
            }
        }
        let named = lines.any(|l| {
            matches!(
                normalized(l).as_str(),
                "目录" | "contents" | "tableofcontents"
            )
        });
        let entries: Vec<_> = body
            .lines()
            .map(str::trim)
            .filter(|s| s.len() <= 800)
            .filter_map(printed)
            .collect();
        if named || entries.len() >= 2 {
            contents.insert(p);
            for (title, num) in entries {
                toc.entry(normalized(title))
                    .or_default()
                    .push(num.to_string())
            }
            if toc.len() > 20000 {
                return Err("印刷目录超过分析上限".into());
            }
        }
    }
    let mut items = Vec::new();
    let mut matches = HashMap::<String, usize>::new();
    for (page, (body, ocr)) in pages {
        running(cancel)?;
        if contents.contains(&page) {
            continue;
        }
        let mut lines: Vec<_> = body
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .enumerate()
            .collect();
        lines.sort_by_key(|(i, _)| layout.get(&(page, *i)).map_or(*i, |h| h.rank));
        let mut iter = lines.into_iter().peekable();
        while let Some((line, s)) = iter.next() {
            if noise(s) || printed(s).is_some() {
                continue;
            }
            let strong = |i| layout.get(&(page, i)).is_some_and(|l| l.strong);
            let mut title = s.split_whitespace().collect::<Vec<_>>().join(" ");
            let key = normalized(s);
            let hint = number(s);
            let mut known = toc.contains_key(&key) || native.contains_key(&key);
            let bare = key.chars().all(|c| c.is_ascii_digit() || c == '.')
                || (key.starts_with('第') && key.ends_with(['节', '章']))
                || (key.starts_with("section") && key[7..].chars().all(|c| c.is_ascii_digit()))
                || (key.starts_with("chapter") && key[7..].chars().all(|c| c.is_ascii_digit()));
            if let Some(&(j, next)) = iter.peek() {
                let joined = format!(
                    "{title}{}{}",
                    if s.ends_with(|c: char| c.is_ascii_alphanumeric()) {
                        " "
                    } else {
                        ""
                    },
                    next
                );
                let found = toc.contains_key(&normalized(&joined))
                    || native.contains_key(&normalized(&joined));
                if !noise(next)
                    && number(next).is_none()
                    && (found
                        || bare && (!key.chars().all(|c| c.is_ascii_digit()) || strong(line))
                        || strong(line) && strong(j) && !known && hint.is_some())
                {
                    title = joined;
                    iter.next();
                    known = found;
                } else if bare {
                    continue;
                }
            } else if bare {
                continue;
            }
            if title.chars().count() > 200
                || (!known
                    && headers.get(&key).copied().unwrap_or(0) >= 3
                    && !strong(line)
                    && !matches!(s, "习题" | "小结" | "总结"))
            {
                continue;
            }
            if !known
                && hint.is_none()
                && !strong(line)
                && !matches!(
                    s,
                    "习题" | "小结" | "总结" | "前言" | "Introduction" | "References" | "Abstract"
                )
            {
                continue;
            }
            let k = normalized(&title);
            let mut reasons = vec![];
            if ocr {
                reasons.push("仅有 OCR 证据".into())
            }
            if native.get(&k).is_some_and(|pages| !pages.contains(&page)) {
                reasons.push("与内嵌目录页码冲突".into())
            }
            if !known && hint.is_none() {
                reasons.push("缺少明确编号".into())
            }
            if items.len() >= 10000 {
                return Err("候选超过 10000 项，请拆分资料".into());
            }
            *matches.entry(k.clone()).or_default() += 1;
            items.push(Candidate {
                id: format!("S{}", items.len() + 1),
                page,
                line,
                title,
                hint,
                ocr,
                printed: toc.get(&k).and_then(|v| v.first()).cloned(),
                context: iter
                    .peek()
                    .map_or(String::new(), |(_, s)| s.chars().take(50).collect()),
                reasons,
            });
        }
    }
    // Offsets are corroborating evidence only. Never manufacture a PDF destination.
    let mut offsets = HashMap::new();
    for i in &items {
        if matches[&normalized(&i.title)] == 1
            && let Some(n) = i.printed.as_ref().and_then(|s| s.parse::<i32>().ok())
        {
            *offsets.entry(i.page as i32 - n).or_insert(0usize) += 1;
        }
    }
    for i in &mut items {
        if matches[&normalized(&i.title)] > 1 {
            i.reasons.push("同名标题多处出现".into())
        }
        if let Some(n) = i.printed.as_ref().and_then(|s| s.parse::<i32>().ok())
            && offsets.get(&(i.page as i32 - n)).copied().unwrap_or(0) < 2
        {
            i.reasons.push("印刷页码偏移缺少交叉验证".into())
        }
    }
    let absent = toc
        .keys()
        .chain(native.keys())
        .filter(|key| !matches.contains_key(*key))
        .collect::<HashSet<_>>()
        .len();
    Ok((items, absent))
}

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;
    #[test]
    fn printed_offsets_only_point_at_body() {
        let pages = [
            (
                1,
                "目录\n前言 … iii\n第一章 绪论 …… 1\n第二章 线性表 …… 18\n第三章 栈 …… 30\n第四章 树 …… 50\n第五章 缺失 …… 99",
            ),
            (3, "前言"),
            (9, "第一章 绪论\n习题"),
            (26, "第二章\n线性表\n２．１ 定义\n2.2 顺序表\n习题"),
            (40, "第三章 栈"),
            (60, "第四章 树"),
        ];
        let (out, absent) = extract(
            pages
                .into_iter()
                .map(|(p, s)| (p, (s.into(), false)))
                .collect(),
            Hints::default(),
            &false.into(),
        )
        .unwrap();
        assert_eq!(absent, 1);
        assert_eq!(
            out.iter().map(|i| i.page).collect::<Vec<_>>(),
            [3, 9, 9, 26, 26, 26, 26, 40, 60]
        );
        assert_eq!(out[3].printed.as_deref(), Some("18"));
        assert_eq!(out[4].hint, Some(1));
        for i in [2, 6] {
            assert!(!out[i].reasons.is_empty())
        }
        for i in [1, 3, 7, 8] {
            assert!(out[i].reasons.is_empty())
        }
    }
    #[test]
    fn fragments_noise_and_layout() {
        let mut pages = BTreeMap::new();
        for p in 1..=4 {
            pages.insert(
                p,
                (
                    "重复页眉\n图 1 文本\n表 2 文本\n参见第二章\n42".to_owned(),
                    false,
                ),
            );
        }
        pages.insert(
            5,
            (
                "1 Introduction\n1.2 Results\n1.1\nMethods\nSection 2\n数据分析".into(),
                false,
            ),
        );
        let hints = Hints {
            layout: [0, 3, 1, 2, 4, 5]
                .into_iter()
                .enumerate()
                .map(|(line, rank)| Layout {
                    line,
                    rank,
                    page: 5,
                    strong: line >= 4,
                })
                .collect(),
            native: vec![],
        };
        let (out, _) = extract(pages, hints, &false.into()).unwrap();
        assert_eq!(
            out.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(),
            [
                "1 Introduction",
                "1.1 Methods",
                "1.2 Results",
                "Section 2 数据分析"
            ]
        );
    }
    #[test]
    fn coverage_ocr_and_cancel() {
        let (_dir, c, doc) = fixture();
        let read = || collect(&c, &doc, Hints::default(), &false.into());
        assert!(read().is_err());
        let index = |text: &str| {
            reading::write_index(
                &c,
                &doc.id,
                vec![reading::SectionInput {
                    locator: "page:1".into(),
                    title: "".into(),
                    content: text.into(),
                }],
                Some(reading::Extraction {
                    digest: doc.digest.clone(),
                    total: 3,
                    visited: 2,
                }),
            )
            .unwrap()
        };
        index("");
        assert!(read().unwrap().items.is_empty());
        index("第一章 观测");
        let before = read().unwrap();
        assert_eq!(before.coverage.missing, [[2, 2]]);
        c.execute_batch(
            "INSERT INTO material_ocr_pages VALUES('pdf',1,'错误','t'),('pdf',2,'第二章 测量','t')",
        )
        .unwrap();
        let after = read().unwrap();
        assert_eq!(after.coverage.ocr, [[2, 2]]);
        assert!(after.coverage.partial(3));
        assert_ne!(before.stamp, after.stamp);
        assert_eq!(after.items.len(), 2);
        assert!(!after.items[0].ocr);
        assert!(after.items[1].ocr);
        assert!(collect(&c, &doc, Hints::default(), &true.into()).is_err());
    }
    #[test]
    fn index_byte_and_count_limits() {
        let (_dir, c, d) = fixture();
        let put = |n: usize, size: usize| {
            reading::index_sections(
                &c,
                &d.id,
                (1..=n)
                    .map(|p| reading::SectionInput {
                        locator: format!("page:{p}"),
                        title: String::new(),
                        content: "x".repeat(size),
                    })
                    .collect(),
            )
        };
        assert!(put(20000, 0).is_ok());
        assert!(put(20001, 0).is_err());
        assert!(put(1, 524289).is_err());
        assert!(put(32, 524288).is_ok());
        assert!(put(33, 524288).is_err());
    }
}
