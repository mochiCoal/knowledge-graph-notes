use super::*;
use crate::materials::reading::locator_for_kind;
use crate::rag::materials::{FileRef, files};
use std::collections::HashSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Piece {
    pub file: usize,
    pub seq: i64,
    pub ocr: bool,
    pub start: usize,
    pub end: usize,
    pub chars: usize,
    pub digest: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Coverage {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub total: Option<usize>,
    pub visited: usize,
    pub chars: usize,
    pub gaps: Vec<usize>,
    pub problems: Vec<String>,
}
pub(super) fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes.as_ref()))
}
pub(super) fn stamp(c: &Connection, q: &Query) -> Res<(Vec<FileRef>, String)> {
    let refs = files(c, &q.scope)?;
    if refs.is_empty() {
        return Err("范围内没有可用资料".into());
    }
    let mut hasher = Sha256::new();
    let mut stmt=c.prepare("SELECT m.digest,m.name,m.kind,m.updated_at, coalesce(e.index_revision,''),coalesce(i.updated_at,''),
      coalesce((SELECT group_concat(page||':'||updated_at,',') FROM (SELECT page,updated_at FROM material_ocr_pages WHERE material_id=m.id ORDER BY page)),''),
      coalesce((SELECT group_concat(tag_id,',') FROM (SELECT tag_id FROM material_tags WHERE material_id=m.id ORDER BY tag_id)),'')
      FROM materials m LEFT JOIN material_extraction_state e ON e.material_id=m.id LEFT JOIN material_index_state i ON i.material_id=m.id WHERE m.id=?1 AND m.course_id=?2").map_err(err)?;
    for file in &refs {
        let row = stmt
            .query_row(params![file.id, file.course_id], |r| {
                (0..8)
                    .map(|i| r.get::<_, String>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(err)?;
        hasher.update(serde_json::to_vec(&(file, row)).map_err(err)?);
    }
    Ok((refs, format!("{:x}", hasher.finalize())))
}

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
pub(super) fn scan(
    c: &Connection,
    refs: &[FileRef],
    cancel: &AtomicBool,
    mut push: impl FnMut(usize, i64, &Source) -> Res<()>,
) -> Res<Vec<Coverage>> {
    let mut coverage = vec![];
    let mut rows=c.prepare("SELECT seq,ocr,locator,title,content FROM material_search_sections WHERE material_id=?1
        ORDER BY CAST(substr(locator,instr(locator,':')+1) AS INTEGER),ocr,seq").map_err(err)?;
    for (i, f) in refs.iter().enumerate() {
        let (name,kind,total,visited,gaps):(String,String,Option<i64>,i64,String)=c.query_row(
            "SELECT m.name,m.kind,e.total_units,coalesce(e.visited_units,0),coalesce(e.empty_ranges,'[]')
             FROM materials m LEFT JOIN material_extraction_state e ON e.material_id=m.id AND e.digest=m.digest AND e.parse_version=?2 WHERE m.id=?1",
            params![f.id,reading::PARSE_VERSION],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).map_err(err)?;
        let mut report = Coverage {
            id: f.id.clone(),
            name: name.clone(),
            kind: kind.clone(),
            total: total.map(|x| x as usize),
            visited: visited as usize,
            chars: 0,
            gaps: serde_json::from_str(&gaps).map_err(err)?,
            problems: vec![],
        };
        let mut ocr_pages = HashSet::new();
        let mut cursor = rows.query([&f.id]).map_err(err)?;
        let mut previous = String::new();
        let mut native = String::new();
        while let Some(r) = cursor.next().map_err(err)? {
            if cancel.load(Ordering::SeqCst) {
                return Err("已取消".into());
            }
            let seq = r.get(0).map_err(err)?;
            let ocr = r.get(1).map_err(err)?;
            let locator: String = r.get(2).map_err(err)?;
            let body: String = r.get(4).map_err(err)?;
            if !locator_for_kind(&kind, &locator) || body.trim().is_empty() {
                if report.problems.is_empty() {
                    report.problems.push("存在无效分段".into())
                }
                continue;
            }
            if kind == "pdf" {
                if locator != previous {
                    native.clear();
                    previous = locator.clone()
                }
                if ocr {
                    if let Ok(n) = locator[5..].parse::<usize>() {
                        ocr_pages.insert(n);
                    }
                    if normalized(&body) == normalized(&native) {
                        continue;
                    }
                } else {
                    native.push_str(&body)
                }
            }
            report.chars += body.chars().count();
            push(
                i,
                seq,
                &Source {
                    id: f.id.clone(),
                    course_id: f.course_id.clone(),
                    name: name.clone(),
                    kind: kind.clone(),
                    ocr,
                    locator,
                    title: r.get(3).map_err(err)?,
                    excerpt: body,
                    selection: "full",
                },
            )?;
        }
        report.gaps.retain(|n| !ocr_pages.contains(n));
        if total.is_none() {
            report.problems.push("未核实提取范围，请重建索引".into())
        } else if let Some(n) = report.total
            && n > report.visited
        {
            report
                .problems
                .push(format!("未读取第 {} 至 {} 个单元", report.visited + 1, n))
        }
        if !report.gaps.is_empty() {
            report
                .problems
                .push(format!("{} 处缺少文字", report.gaps.len()))
        }
        if report.chars == 0 {
            report.problems.push("无可用正文".into())
        }
        coverage.push(report);
    }
    Ok(coverage)
}
pub(super) fn read(c: &Connection, refs: &[FileRef], p: &Piece) -> Res<Source> {
    let f = refs.get(p.file).ok_or("来源不存在")?;
    let s = c
        .query_row(
            "SELECT m.name,m.kind,s.locator,s.title,substr(CAST(s.content AS BLOB),?5,?6)
       FROM materials m JOIN material_search_sections s ON m.id=s.material_id
       WHERE m.id=?1 AND m.course_id=?2 AND s.seq=?3 AND s.ocr=?4",
            params![
                f.id,
                f.course_id,
                p.seq,
                p.ocr,
                p.start as i64 + 1,
                (p.end - p.start) as i64
            ],
            |r| {
                let bytes: Vec<u8> = r.get(4)?;
                Ok(Source {
                    id: f.id.clone(),
                    course_id: f.course_id.clone(),
                    name: r.get(0)?,
                    kind: r.get(1)?,
                    locator: r.get(2)?,
                    title: r.get(3)?,
                    ocr: p.ocr,
                    excerpt: String::from_utf8(bytes).map_err(|_| rusqlite::Error::InvalidQuery)?,
                    selection: "full",
                })
            },
        )
        .map_err(|_| "来源已失效，请重新预览")?;
    if hash(&s.excerpt) != p.digest {
        return Err("原文已变化，请重新预览".into());
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::materials::Scope;
    use crate::test_support::*;
    #[test]
    fn page_order_and_ocr_gaps() {
        let db = open_fixture_db();
        let c = db.open_connection().unwrap();
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at) VALUES('book',?1,'教材','书','pdf',1,'key','t','t')",[FIXTURE_COURSE_DS]).unwrap();
        let q = Query {
            mode: Mode::Summary,
            question: String::new(),
            scope: Scope::Course(FIXTURE_COURSE_DS.into()),
        };
        let (refs, before) = stamp(&c, &q).unwrap();
        reading::write_index(
            &c,
            "book",
            vec![10, 2]
                .into_iter()
                .map(|n| reading::SectionInput {
                    locator: format!("page:{n}"),
                    title: String::new(),
                    content: format!("内容{n}"),
                })
                .collect(),
            Some(reading::Extraction {
                digest: "key".into(),
                total: 10,
                visited: 10,
            }),
        )
        .unwrap();
        c.execute_batch(
            "INSERT INTO material_ocr_pages VALUES('book',2,'内容2','t'),('book',3,'扫描','t')",
        )
        .unwrap();
        assert_ne!(stamp(&c, &q).unwrap().1, before);
        let mut locators = vec![];
        let report = scan(&c, &refs, &AtomicBool::new(false), |_, _, s| {
            locators.push(s.locator.clone());
            Ok(())
        })
        .unwrap();
        assert_eq!(locators, ["page:2", "page:3", "page:10"]);
        assert_eq!(report[0].gaps, [1, 4, 5, 6, 7, 8, 9]);
        reading::clear_sections(&c, "book").unwrap();
        assert!(
            scan(&c, &refs, &AtomicBool::new(false), |_, _, _| Ok(())).unwrap()[0]
                .total
                .is_none()
        );
    }
}
