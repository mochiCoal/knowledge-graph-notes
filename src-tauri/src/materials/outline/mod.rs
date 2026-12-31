use super::*;
use std::collections::{HashMap, HashSet};
use tauri::WebviewWindow;
mod output;
mod plan;
mod source;
pub(crate) mod storage;
pub(crate) mod task;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Document {
    id: String,
    digest: String,
    total: usize,
}
impl Document {
    fn check(&self, c: &Connection, verify_file: bool) -> Res<()> {
        if self.total == 0
            || self.total > 20_000_000
            || active(c, &self.id)? != (self.digest.clone(), "pdf".into())
        {
            return Err("PDF 已变更或不再可读，请重新打开".into());
        }
        if verify_file {
            let base = root(Path::new(c.path().ok_or("资料库未打开")?));
            if digest(&file(&base, &self.digest)?)? != self.digest {
                return Err("原件摘要不符，请重新导入".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Coverage {
    visited: usize,
    missing: Vec<[usize; 2]>,
    ocr: Vec<[usize; 2]>,
    gaps: Vec<[usize; 2]>,
}
impl Coverage {
    fn partial(&self, total: usize) -> bool {
        !self.missing.is_empty() || self.visited < total
    }
    fn valid(&self, total: usize) -> bool {
        self.visited <= total
            && [&self.missing, &self.ocr, &self.gaps].iter().all(|ranges| {
                ranges.len() <= 20000
                    && ranges.iter().all(|[a, b]| *a > 0 && a <= b && *b <= total)
                    && ranges.windows(2).all(|w| w[0][1] < w[1][0])
            })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Origin {
    Text,
    Ocr,
    Manual,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    title: String,
    page: usize,
    depth: usize,
    origin: Origin,
    edited: bool,
    reviewed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Version {
    levels: usize,
    coverage: Coverage,
    entries: Vec<Entry>,
}
impl Version {
    fn validate(&self, total: usize, confirmed: bool) -> Res<()> {
        if !(2..=4).contains(&self.levels) || !self.coverage.valid(total) {
            return Err("目录范围或档位无效".into());
        }
        if !(1..=5000).contains(&self.entries.len()) {
            return Err("目录须有 1–5000 项，请调整档位".into());
        }
        let mut ids = HashSet::new();
        let (mut page, mut allowed) = (1, 0);
        for (i, e) in self.entries.iter().enumerate() {
            let msg = if e.title.trim() != e.title
                || e.title.is_empty()
                || e.title.chars().count() > 200
                || e.title.chars().any(char::is_control)
            {
                "标题为空、含控制字符或超过 200 字"
            } else if e.page < page || e.page > total {
                "页码越界或逆序"
            } else if e.depth >= self.levels || e.depth > allowed {
                "层级过深、跳级或首项非根"
            } else if Uuid::parse_str(&e.id).is_err() || !ids.insert(&e.id) {
                "条目标识无效或重复"
            } else if confirmed && !e.reviewed {
                "请先核对来源"
            } else if e.origin == Origin::Manual && !e.edited {
                "人工定位缺少修改标志"
            } else {
                page = e.page;
                allowed = e.depth + 1;
                continue;
            };
            return Err(format!("第 {} 项，{msg}", i + 1));
        }
        Ok(())
    }
    fn check_edits(&self, base: &Version) -> Res<()> {
        if self.levels != base.levels || self.coverage != base.coverage {
            return Err("分析范围或档位已变化，请重新生成".into());
        }
        let originals: HashMap<_, _> = base
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (&e.id, (i, e)))
            .collect();
        let mut prev = None;
        for entry in &self.entries {
            if entry.origin == Origin::Manual {
                continue;
            }
            let &(i, source) = originals.get(&entry.id).ok_or("条目来源不属于当前目录")?;
            if prev.is_some_and(|p| p >= i)
                || entry.origin != source.origin
                || entry.page != source.page
                || (!entry.edited
                    && (source.edited
                        || entry.title != source.title
                        || entry.depth != source.depth))
            {
                return Err("条目与原文不符，请标记手动校正或重新分析".into());
            }
            prev = Some(i);
        }
        Ok(())
    }
}
