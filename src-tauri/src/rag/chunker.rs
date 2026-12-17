use sha2::{Digest, Sha256};

use crate::point_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChunk {
    pub chunk_index: usize,
    pub heading: String,
    pub content: String,
    pub content_hash: String,
    pub token_count: usize,
}

#[derive(Debug, Clone, Copy)]
struct Fence {
    marker: char,
    len: usize,
}

enum BlockKind {
    Prose(String),
    Code(String),
}

struct BodyBlock {
    heading: String,
    kind: BlockKind,
}

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn validate_options(chunk_size: usize, chunk_overlap: usize) -> Result<(), String> {
    if chunk_size == 0 {
        return Err(validation_error("chunk_size 必须大于 0"));
    }
    if chunk_overlap >= chunk_size {
        return Err(validation_error("chunk_overlap 必须小于 chunk_size"));
    }
    Ok(())
}

fn normalize_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

fn leading_spaces(line: &str) -> usize {
    line.chars().take_while(|ch| *ch == ' ').count()
}

fn parse_fence_open(line: &str) -> Option<Fence> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let marker = rest.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let len = rest.chars().take_while(|ch| *ch == marker).count();
    if len < 3 {
        return None;
    }
    let info: String = rest.chars().skip(len).collect();
    if marker == '`' && info.contains('`') {
        return None;
    }
    Some(Fence { marker, len })
}

fn is_closing_fence(line: &str, fence: Fence) -> bool {
    let indent = leading_spaces(line);
    if indent > 3 {
        return false;
    }
    let rest = &line[indent..];
    let count = rest.chars().take_while(|ch| *ch == fence.marker).count();
    if count < fence.len {
        return false;
    }
    rest.chars().skip(count).all(|ch| ch == ' ' || ch == '\t')
}

fn strip_closing_hashes(text: &str) -> String {
    let trimmed = text.trim_end();
    let mut end = trimmed.len();
    while end > 0 {
        let ch = trimmed[..end]
            .chars()
            .next_back()
            .expect("非空前缀应有字符");
        if ch == '#' {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    if end < trimmed.len() {
        let before = &trimmed[..end];
        if before.is_empty() || before.ends_with([' ', '\t']) {
            return before.trim_end().to_string();
        }
    }
    trimmed.to_string()
}

fn parse_heading(line: &str) -> Option<(usize, String)> {
    let indent = leading_spaces(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let level = rest.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let after: String = rest.chars().skip(level).collect();
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let text = strip_closing_hashes(after.trim());
    Some((level, text))
}

fn heading_path(base: &[String], stack: &[(usize, String)]) -> String {
    let mut titles: Vec<String> = base.to_vec();
    for (_, title) in stack {
        if !title.is_empty() {
            titles.push(title.clone());
        }
    }
    point_path::join_path(&titles, " / ")
}

fn flush_prose(prose_lines: &mut Vec<String>, heading: &str, blocks: &mut Vec<BodyBlock>) {
    if prose_lines.is_empty() {
        return;
    }
    let text = prose_lines.join("\n");
    prose_lines.clear();
    if text.trim().is_empty() {
        return;
    }
    blocks.push(BodyBlock {
        heading: heading.to_string(),
        kind: BlockKind::Prose(text),
    });
}

fn scan_blocks(base: &[String], normalized: &str, scan_headings: bool) -> Vec<BodyBlock> {
    let mut blocks = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut current_heading = heading_path(base, &stack);
    let mut prose_lines: Vec<String> = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut code_lines: Vec<String> = Vec::new();

    for line in normalized.split('\n') {
        if let Some(active_fence) = fence {
            code_lines.push(line.to_string());
            if is_closing_fence(line, active_fence) {
                let code = code_lines.join("\n");
                code_lines.clear();
                fence = None;
                blocks.push(BodyBlock {
                    heading: current_heading.clone(),
                    kind: BlockKind::Code(code),
                });
            }
            continue;
        }

        if let Some(opened) = parse_fence_open(line) {
            flush_prose(&mut prose_lines, &current_heading, &mut blocks);
            fence = Some(opened);
            code_lines.clear();
            code_lines.push(line.to_string());
            continue;
        }

        if scan_headings && let Some((level, title)) = parse_heading(line) {
            flush_prose(&mut prose_lines, &current_heading, &mut blocks);
            stack.retain(|(existing_level, _)| *existing_level < level);
            stack.push((level, title));
            current_heading = heading_path(base, &stack);
            continue;
        }

        prose_lines.push(line.to_string());
    }

    if let Some(_active_fence) = fence {
        let code = code_lines.join("\n");
        blocks.push(BodyBlock {
            heading: current_heading,
            kind: BlockKind::Code(code),
        });
    } else {
        flush_prose(&mut prose_lines, &current_heading, &mut blocks);
    }

    blocks
}

fn is_sentence_end(ch: char) -> bool {
    matches!(ch, '。' | '！' | '？' | '.' | '!' | '?' | '；' | ';' | '…')
}

fn choose_boundary(chars: &[char], start: usize, hard_end: usize, chunk_overlap: usize) -> usize {
    let min_boundary = start + chunk_overlap + 1;
    if min_boundary > hard_end {
        return hard_end;
    }
    let range = min_boundary..=hard_end;

    for boundary in range.clone().rev() {
        if boundary >= 2 && chars[boundary - 2] == '\n' && chars[boundary - 1] == '\n' {
            return boundary;
        }
    }
    for boundary in range.clone().rev() {
        if chars[boundary - 1] == '\n' {
            return boundary;
        }
    }
    for boundary in range.clone().rev() {
        if is_sentence_end(chars[boundary - 1]) {
            return boundary;
        }
    }
    for boundary in range.rev() {
        if chars[boundary - 1].is_whitespace() {
            return boundary;
        }
    }
    hard_end
}

fn split_prose(text: &str, chunk_size: usize, chunk_overlap: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let total = chars.len();
    let mut chunks = Vec::new();
    let mut start = 0usize;

    while start < total {
        while start < total && chars[start].is_whitespace() {
            start += 1;
        }
        if start >= total {
            break;
        }

        let hard_end = (start + chunk_size).min(total);
        let end = if hard_end >= total {
            total
        } else {
            choose_boundary(&chars, start, hard_end, chunk_overlap)
        };
        let mut end_trim = end;
        while end_trim > start && chars[end_trim - 1].is_whitespace() {
            end_trim -= 1;
        }
        if end_trim <= start {
            start = end.max(start + 1);
            continue;
        }

        let content: String = chars[start..end_trim].iter().collect();
        chunks.push(content);
        if end_trim >= total {
            break;
        }

        let mut next_start = if chunk_overlap > 0 && end_trim > start + chunk_overlap {
            end_trim - chunk_overlap
        } else {
            end_trim
        };
        if next_start <= start {
            next_start = end_trim;
        }
        start = next_start.min(total);
    }

    chunks
}

pub fn content_hash(heading: &str, content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(heading.as_bytes());
    hasher.update(b"\n\n");
    hasher.update(content.as_bytes());
    let digest = hasher.finalize();
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn push_chunk(chunks: &mut Vec<TextChunk>, heading: String, content: String) {
    let chunk_index = chunks.len();
    let content_hash = content_hash(&heading, &content);
    let token_count = content.chars().count();
    chunks.push(TextChunk {
        chunk_index,
        heading,
        content,
        content_hash,
        token_count,
    });
}

fn build_chunks(
    base: &[String],
    content: &str,
    scan_headings: bool,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<TextChunk>, String> {
    validate_options(chunk_size, chunk_overlap)?;
    let normalized = normalize_newlines(content);
    let blocks = scan_blocks(base, &normalized, scan_headings);
    let mut chunks = Vec::new();

    for block in blocks {
        match block.kind {
            BlockKind::Prose(text) => {
                for piece in split_prose(&text, chunk_size, chunk_overlap) {
                    push_chunk(&mut chunks, block.heading.clone(), piece);
                }
            }
            BlockKind::Code(text) => {
                push_chunk(&mut chunks, block.heading, text);
            }
        }
    }

    Ok(chunks)
}

/// 笔记分块：标题路径 = 笔记标题 + Markdown 标题栈；空正文但标题非空时生成 1 个标题块。
pub fn chunk_note(
    title: &str,
    content: &str,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<TextChunk>, String> {
    validate_options(chunk_size, chunk_overlap)?;
    let title = title.trim();
    let base: Vec<String> = if title.is_empty() {
        Vec::new()
    } else {
        vec![title.to_string()]
    };
    let mut chunks = build_chunks(&base, content, true, chunk_size, chunk_overlap)?;
    if chunks.is_empty() && !base.is_empty() {
        push_chunk(&mut chunks, base.join(" / "), String::new());
    }
    Ok(chunks)
}

/// 知识点分块：标题路径复用 `point_path` 的层级路径。
pub fn chunk_point(
    titles: &[String],
    description: &str,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<TextChunk>, String> {
    build_chunks(titles, description, false, chunk_size, chunk_overlap)
}

/// 课程分块：标题路径 = 课程名。
pub fn chunk_course(
    course_name: &str,
    description: &str,
    chunk_size: usize,
    chunk_overlap: usize,
) -> Result<Vec<TextChunk>, String> {
    let name = course_name.trim();
    let base: Vec<String> = if name.is_empty() {
        Vec::new()
    } else {
        vec![name.to_string()]
    };
    build_chunks(&base, description, false, chunk_size, chunk_overlap)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_chunk_invariants(chunks: &[TextChunk]) {
        for (index, chunk) in chunks.iter().enumerate() {
            assert_eq!(chunk.chunk_index, index);
            assert_eq!(
                chunk.content_hash,
                content_hash(&chunk.heading, &chunk.content)
            );
            assert_eq!(chunk.token_count, chunk.content.chars().count());
            assert_eq!(chunk.content_hash.len(), 64);
            assert!(
                chunk
                    .content_hash
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
            );
        }
    }

    #[test]
    fn note_heading_path_uses_title_and_markdown_stack() {
        let chunks = chunk_note(
            "数据结构",
            "# 线性表\n线性表正文\n## 链表\n链表正文\n# 树\n## 二叉树\n二叉树正文",
            400,
            50,
        )
        .expect("分块失败");
        assert_chunk_invariants(&chunks);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].heading, "数据结构 / 线性表");
        assert_eq!(chunks[0].content, "线性表正文");
        assert_eq!(chunks[1].heading, "数据结构 / 线性表 / 链表");
        assert_eq!(chunks[1].content, "链表正文");
        assert_eq!(chunks[2].heading, "数据结构 / 树 / 二叉树");
        assert_eq!(chunks[2].content, "二叉树正文");
    }

    #[test]
    fn fenced_code_ignores_hashes_and_stays_whole_even_when_long() {
        let code = "```rust\n# 这不是标题\nfn main() {\n    let text = \"中文 English 混合\";\n    println!(\"{}\", text);\n}\n```";
        let content = format!("# 代码示例\n前文说明\n{code}\n后文说明");
        let chunks = chunk_note("笔记标题", &content, 24, 6).expect("分块失败");
        assert_chunk_invariants(&chunks);

        let code_chunks: Vec<&TextChunk> = chunks
            .iter()
            .filter(|chunk| chunk.content == code)
            .collect();
        assert_eq!(code_chunks.len(), 1, "代码块应完整出现在单个块中");
        assert!(code.chars().count() > 24, "测试用代码块应超过 chunk_size");
        assert_eq!(code_chunks[0].heading, "笔记标题 / 代码示例");
        assert!(code_chunks[0].content.contains("# 这不是标题"));
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.heading == "笔记标题 / 代码示例")
        );
        assert!(
            chunks
                .iter()
                .filter(|chunk| chunk.content != code)
                .all(|chunk| !chunk.content.contains("```"))
        );

        let tilde = "~~~\n# 依然不是标题\nline\n~~~";
        let tilde_chunks =
            chunk_note("标题", &format!("# A\n{tilde}"), 10, 2).expect("波浪线围栏分块失败");
        assert!(tilde_chunks.iter().any(|chunk| chunk.content == tilde));
        assert!(tilde_chunks.iter().all(|chunk| chunk.heading == "标题 / A"));

        let unclosed = "```\n# 未闭合代码\n仍然是代码";
        let unclosed_chunks = chunk_note("标题", unclosed, 8, 2).expect("未闭合围栏分块失败");
        assert_eq!(unclosed_chunks.len(), 1);
        assert_eq!(unclosed_chunks[0].content, unclosed);
    }

    #[test]
    fn overlong_paragraph_splits_with_overlap_and_terminates() {
        let sentence = "这是一句用于测试分块的中文句子，包含English words和数字12345。";
        let paragraph = sentence.repeat(6);
        let content = format!("{paragraph}\n\n第二段也有不少内容需要被拆分并保留重叠部分。");
        let chunks = chunk_note("长文", &content, 48, 12).expect("分块失败");
        assert_chunk_invariants(&chunks);
        assert!(chunks.len() > 2);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.content.chars().count() <= 48)
        );

        let mut overlapped = 0;
        for pair in chunks.windows(2) {
            let previous: Vec<char> = pair[0].content.chars().collect();
            let next: Vec<char> = pair[1].content.chars().collect();
            let max_shared = previous.len().min(next.len()).min(12);
            let shared = (1..=max_shared)
                .rev()
                .find(|k| previous[previous.len() - k..] == next[..*k])
                .unwrap_or(0);
            if shared > 0 {
                overlapped += 1;
            }
        }
        assert_eq!(overlapped, chunks.len() - 1, "相邻块应存在重叠内容");

        let first = chunk_note("长文", &content, 48, 12).expect("重复分块失败");
        let second = chunk_note("长文", &content, 48, 12).expect("重复分块失败");
        assert_eq!(first, second, "同一输入分块结果应完全确定");

        let no_overlap = chunk_note("长文", &content, 16, 0).expect("无重叠分块失败");
        assert_chunk_invariants(&no_overlap);
        assert!(
            no_overlap
                .iter()
                .all(|chunk| chunk.content.chars().count() <= 16)
        );
        assert!(chunk_note("长文", "短内容", 1, 0).is_ok());
        assert!(chunk_note("长文", "段落一\n\n段落二", 5, 4).is_ok());

        assert!(chunk_note("长文", "内容", 0, 0).is_err());
        assert!(chunk_note("长文", "内容", 10, 10).is_err());
    }

    #[test]
    fn empty_descriptions_produce_no_chunks_but_title_only_note_produces_one() {
        let titles = vec!["数据结构".to_string(), "线性表".to_string()];
        assert!(
            chunk_point(&titles, "", 400, 50)
                .expect("分块失败")
                .is_empty()
        );
        assert!(
            chunk_point(&titles, " \n\t ", 400, 50)
                .expect("分块失败")
                .is_empty()
        );
        assert!(
            chunk_course("数据结构", "", 400, 50)
                .expect("分块失败")
                .is_empty()
        );

        for empty_content in ["", "   \n  "] {
            let chunks = chunk_note("只有标题", empty_content, 400, 50).expect("分块失败");
            assert_chunk_invariants(&chunks);
            assert_eq!(chunks.len(), 1);
            assert_eq!(chunks[0].chunk_index, 0);
            assert_eq!(chunks[0].heading, "只有标题");
            assert_eq!(chunks[0].content, "");
            assert_eq!(chunks[0].token_count, 0);
            assert_eq!(chunks[0].content_hash, content_hash("只有标题", ""));
        }
    }

    #[test]
    fn point_and_course_headings_reuse_hierarchy() {
        let point_titles = vec![
            "数据结构".to_string(),
            "线性表".to_string(),
            "链表".to_string(),
        ];
        let point_chunks = chunk_point(&point_titles, "描述正文", 400, 50).expect("知识点分块失败");
        assert_chunk_invariants(&point_chunks);
        assert_eq!(point_chunks.len(), 1);
        assert_eq!(point_chunks[0].heading, "数据结构 / 线性表 / 链表");
        assert_eq!(point_chunks[0].content, "描述正文");

        let course_chunks =
            chunk_course("数据结构", "课程描述正文", 400, 50).expect("课程分块失败");
        assert_chunk_invariants(&course_chunks);
        assert_eq!(course_chunks.len(), 1);
        assert_eq!(course_chunks[0].heading, "数据结构");
        assert_eq!(course_chunks[0].content, "课程描述正文");

        let point_markdown = chunk_point(&point_titles, "# 不是标题路径\n正文", 400, 50)
            .expect("知识点 Markdown 分块失败");
        assert_eq!(point_markdown.len(), 1);
        assert_eq!(point_markdown[0].heading, "数据结构 / 线性表 / 链表");
        assert_eq!(point_markdown[0].content, "# 不是标题路径\n正文");
    }

    #[test]
    fn crlf_is_normalized_and_matches_lf() {
        let lf = "# 标题一\n正文一\n\n## 标题二\n正文二\n```\ncode\n# 代码内井号\n```";
        let crlf = lf.replace('\n', "\r\n");
        let lf_chunks = chunk_note("笔记", lf, 400, 50).expect("LF 分块失败");
        let crlf_chunks = chunk_note("笔记", &crlf, 400, 50).expect("CRLF 分块失败");
        assert_chunk_invariants(&lf_chunks);
        assert_eq!(crlf_chunks, lf_chunks);
        assert!(
            crlf_chunks
                .iter()
                .all(|chunk| !chunk.content.contains('\r') && !chunk.heading.contains('\r'))
        );
    }

    #[test]
    fn mixed_chinese_english_counts_chars_and_handles_unicode() {
        let content = "中文段落 with English words 🚀🌟 and numbers 1234567890。\
                       Another sentence follows here! 还有更多的中文内容用于测试混合分块。\
                       Emoji😀😃😄😁 should never be split incorrectly across rust chars.";
        let chunks = chunk_note("混合语言", content, 32, 8).expect("混排分块失败");
        assert_chunk_invariants(&chunks);
        assert!(chunks.len() > 1);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.token_count == chunk.content.chars().count())
        );
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.content.chars().count() <= 32)
        );
        let joined_contents: String = chunks
            .iter()
            .map(|chunk| chunk.content.as_str())
            .collect::<Vec<_>>()
            .join("");
        assert!(joined_contents.contains("English"));
        assert!(joined_contents.contains("🚀"));
        assert!(joined_contents.contains("Emoji"));
    }

    #[test]
    fn content_hash_is_stable_and_sensitive() {
        let hash1 = content_hash("标题", "正文");
        let hash2 = content_hash("标题", "正文");
        assert_eq!(hash1, hash2);
        assert_eq!(hash1.len(), 64);

        let mut hasher = Sha256::new();
        hasher.update("标题".as_bytes());
        hasher.update(b"\n\n");
        hasher.update("正文".as_bytes());
        let expected: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(hash1, expected);

        assert_ne!(hash1, content_hash("标题2", "正文"));
        assert_ne!(hash1, content_hash("标题", "正文2"));
        assert_ne!(content_hash("a", "bc"), content_hash("ab", "c"));

        let chunks = chunk_note("标题", "正文", 400, 50).expect("分块失败");
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].content_hash, hash1);

        let changed = chunk_note("标题", "正文!", 400, 50).expect("分块失败");
        assert_ne!(chunks[0].content_hash, changed[0].content_hash);

        let renamed = chunk_note("新标题", "正文", 400, 50).expect("分块失败");
        assert_ne!(chunks[0].content_hash, renamed[0].content_hash);
    }
}
