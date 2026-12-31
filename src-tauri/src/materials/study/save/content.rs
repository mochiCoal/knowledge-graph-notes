use super::*;

// 新增文字不接受模型构造的链接。保留标题、表格、列表、强调、代码和数学括号的显示。
// 仅从后端核对过的元数据另行拼接 material:// 链接。
fn safe_line(line: &str) -> String {
    line.replace('&', "&amp;")
        .replace('\\', "&#92;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace("://", "：//")
        .replace("#card", "＃card")
}
fn fence(line: &str, open: &mut Option<(char, usize)>) -> bool {
    // 四空格缩进和制表符不属于顶层围栏，不能因此跳过下一行的安全处理。
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let line = trimmed;
    let Some(ch @ ('`' | '~')) = line.chars().next() else {
        return false;
    };
    let len = line.chars().take_while(|&c| c == ch).count();
    if len < 3 {
        return false;
    }
    if let Some((marker, size)) = *open {
        if ch != marker || len < size || !line[len..].trim().is_empty() {
            return false;
        }
        *open = None;
    } else {
        if ch == '`' && line[len..].contains('`') {
            return false;
        }
        *open = Some((ch, len));
    }
    true
}
fn clean(text: &str) -> Res<String> {
    let mut open = None;
    let mut lines = Vec::new();
    for line in text.lines() {
        if fence(line, &mut open) || open.is_some() {
            lines.push(line.to_string())
        } else {
            lines.push(safe_line(line))
        }
    }
    if open.is_some() {
        return Err("新增内容有未闭合的代码围栏，请先修复".into());
    }
    Ok(lines.join("\n"))
}

fn source_link(c: &Connection, src: &Source) -> Res<String> {
    if !src
        .id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(CHANGED.into());
    }
    let href = format!("material://{}#{}", src.id, src.locator);
    let reference = links::resolve_reference(c, &href);
    if reference.status != "ok"
        || reference.course_id.as_ref() != Some(&src.course_id)
        || reference.kind.as_ref() != Some(&src.kind)
        || reference.material_name.as_ref() != Some(&src.name)
    {
        return Err(CHANGED.into());
    }
    let name = safe_line(&src.name.replace(|ch: char| ch.is_control(), " "))
        .replace('`', "&#96;")
        .replace('*', "&#42;")
        .replace('_', "&#95;")
        .replace('~', "&#126;");
    Ok(format!(
        "[来源：{}（{}{}）]({})",
        name,
        reference.locator_label,
        if src.ocr { " · OCR" } else { "" },
        href
    ))
}

fn link_plan(
    c: &Connection,
    course: &str,
    point: Option<&str>,
    src: &Source,
    only: bool,
) -> Res<Link> {
    let mut link = Link {
        id: src.id.clone(),
        name: src.name.clone(),
        locator: Some(src.locator.clone()),
        end_locator: None,
        action: "add",
    };
    if src.course_id != course {
        link.action = "cross";
    } else {
        let existing = links::list_material_links(c, &src.id)?;
        if let Some(row) = existing
            .iter()
            .find(|l| Some(l.knowledge_point_id.as_str()) == point)
        {
            link.action = "keep";
            link.locator = row.locator.clone();
            link.end_locator = row.end_locator.clone();
        } else if existing.len() as i64 >= links::MAX_LINKS_PER_MATERIAL {
            link.action = if only { "only" } else { "limit" };
        }
    }
    Ok(link)
}

pub(super) fn compose(
    c: &Connection,
    s: &Snapshot,
    d: &Draft,
    point: Option<&str>,
    old: &str,
    heading: &str,
) -> Res<(String, Vec<Link>)> {
    if d.parts.is_empty() || d.parts.len() > s.answer.len() {
        return Err("请选择要保存的段落".into());
    }
    let mut open = None;
    for line in old.lines() {
        fence(line, &mut open);
    }
    if open.is_some() {
        return Err("原笔记有未闭合的代码围栏，请先修复或改存独立笔记".into());
    }
    let mut blocks = vec![];
    if !heading.is_empty() {
        blocks.push(format!("## {}", safe_line(heading)))
    }
    if !s.scope_label.is_empty() {
        blocks.push(format!("> 阅读范围 · {}", s.scope_label))
    }
    let mut links: Vec<Link> = vec![];
    let mut last = None;
    for part in &d.parts {
        let original = s.answer.get(part.index).ok_or("段落已失效")?;
        if last.is_some_and(|n| n >= part.index) || part.text.trim().is_empty() {
            return Err("请按原顺序选择非空段落".into());
        }
        last = Some(part.index);
        blocks.push(clean(part.text.trim())?);
        let mut citations = vec![];
        let mut ids = HashSet::new();
        let mut seen = HashSet::new();
        for n in &part.sources {
            if !ids.insert(n) || !original.sources.contains(n) {
                return Err("引用与原回答不符".into());
            }
            let src = s.sources.get(n.wrapping_sub(1)).ok_or(CHANGED)?;
            if !seen.insert((&src.id, &src.locator, src.ocr)) {
                continue;
            }
            citations.push(source_link(c, src)?);
            if let Some(link) = links.iter_mut().find(|l| l.id == src.id) {
                if link.action == "add" && link.locator.as_ref() != Some(&src.locator) {
                    link.locator = None;
                }
            } else {
                links.push(link_plan(
                    c,
                    &d.course_id,
                    point,
                    src,
                    d.reference_only.contains(&src.id),
                )?);
            }
        }
        if !citations.is_empty() {
            blocks.push(citations.join(" · "));
        }
    }
    let sep = if old.is_empty() || old.ends_with("\n\n") || old.ends_with("\r\n\r\n") {
        ""
    } else if old.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let content = format!("{old}{sep}{}", blocks.join("\n\n"));
    crate::review::sync::check_unchanged_cards(old, &content)?;
    Ok((content, links))
}
