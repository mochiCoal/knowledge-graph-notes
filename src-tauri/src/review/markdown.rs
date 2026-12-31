//! 就地制卡 Markdown 解析器。
//!
//! 规则见设计方案 §3.1/§3.2 与任务书 §4.1：
//! - 只扫描顶层段落（排除引用、列表、表格等容器内的段落）；
//! - `#card` / `#card/cloze` 必须是段落末尾独立标记；
//! - 行内代码范围内的 `::`、`#card`、`{{...}}` 不参与解析；
//! - 畸形卡片只产生诊断并跳过，不阻断整篇笔记。

use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use sha2::{Digest, Sha256};

use crate::models::review::{CardDiagnostic, CardKind, ExtractedCard};

pub const CARD_UNKNOWN_SUBTAG: &str = "CARD_UNKNOWN_SUBTAG";
pub const CARD_MISSING_SEPARATOR: &str = "CARD_MISSING_SEPARATOR";
pub const CARD_EMPTY_FRONT: &str = "CARD_EMPTY_FRONT";
pub const CARD_EMPTY_BACK: &str = "CARD_EMPTY_BACK";
pub const CARD_TAG_NOT_AT_END: &str = "CARD_TAG_NOT_AT_END";
pub const CLOZE_NO_MARKER: &str = "CLOZE_NO_MARKER";
pub const CLOZE_INVALID_INDEX: &str = "CLOZE_INVALID_INDEX";
pub const CLOZE_EMPTY: &str = "CLOZE_EMPTY";
pub const CLOZE_UNCLOSED: &str = "CLOZE_UNCLOSED";

const SEVERITY_ERROR: &str = "error";
const SEVERITY_WARNING: &str = "warning";

/// 解析结果：卡片按文档顺序输出，诊断按发现顺序输出
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownParseResult {
    pub cards: Vec<ExtractedCard>,
    pub diagnostics: Vec<CardDiagnostic>,
}

/// 解析整篇 Markdown 笔记，生成卡片与诊断（不访问数据库、不生成 UUID）
pub fn parse_note_cards(content: &str) -> MarkdownParseResult {
    let normalized = content.replace("\r\n", "\n");
    let line_index = LineIndex::new(&normalized);

    let mut cards = Vec::new();
    let mut diagnostics = Vec::new();
    let mut block_index = 0_i64;

    let mut container_depth = 0_usize;
    let mut heading_stack: Vec<(u8, String)> = Vec::new();
    let mut current_heading: Option<(u8, String)> = None;
    let mut current_paragraph: Option<ParagraphBuilder> = None;

    let parser = Parser::new_ext(&normalized, Options::ENABLE_TABLES | Options::ENABLE_MATH)
        .into_offset_iter();

    for (event, range) in parser {
        match event {
            Event::Start(tag) => {
                if is_container_start(&tag) {
                    container_depth += 1;
                }

                match tag {
                    Tag::Image { .. } => {
                        if let Some(paragraph) = &mut current_paragraph {
                            paragraph.code_ranges.push(range);
                        }
                    }
                    Tag::Heading { level, .. } if container_depth == 0 => {
                        current_heading = Some((heading_level(level), String::new()));
                    }
                    Tag::Paragraph if container_depth == 0 => {
                        current_paragraph = Some(ParagraphBuilder {
                            range,
                            code_ranges: Vec::new(),
                            heading_path: current_heading_path(&heading_stack),
                        });
                    }
                    _ => {}
                }
            }
            Event::End(end) => {
                if is_container_end(&end) {
                    container_depth = container_depth.saturating_sub(1);
                }

                match end {
                    TagEnd::Heading(_) => {
                        if let Some((level, text)) = current_heading.take() {
                            let text = text.trim();
                            heading_stack.retain(|(stack_level, _)| *stack_level < level);
                            if !text.is_empty() {
                                heading_stack.push((level, text.to_string()));
                            }
                        }
                    }
                    TagEnd::Paragraph => {
                        if let Some(paragraph) = current_paragraph.take() {
                            let block_cards = parse_paragraph(
                                &normalized,
                                paragraph.range,
                                &paragraph.code_ranges,
                                &paragraph.heading_path,
                                block_index,
                                &line_index,
                                &mut diagnostics,
                            );
                            if !block_cards.is_empty() {
                                block_index += 1;
                                cards.extend(block_cards);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(text) => {
                if let Some((_, heading_text)) = &mut current_heading {
                    heading_text.push_str(&text);
                }
            }
            // 不把公式和图片内部的双花括号、:: 或 #card 误判为制卡语法。
            Event::Code(code) | Event::InlineMath(code) | Event::DisplayMath(code) => {
                if let Some(paragraph) = &mut current_paragraph {
                    paragraph.code_ranges.push(range.clone());
                }
                if let Some((_, heading_text)) = &mut current_heading {
                    heading_text.push_str(&code);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, heading_text)) = &mut current_heading {
                    heading_text.push(' ');
                }
            }
            _ => {}
        }
    }

    MarkdownParseResult { cards, diagnostics }
}

struct ParagraphBuilder {
    range: Range<usize>,
    code_ranges: Vec<Range<usize>>,
    heading_path: String,
}

fn is_container_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::BlockQuote(_)
            | Tag::List(_)
            | Tag::Item
            | Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableRow
            | Tag::TableCell
    )
}

fn is_container_end(end: &TagEnd) -> bool {
    matches!(
        end,
        TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
            | TagEnd::FootnoteDefinition
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Table
            | TagEnd::TableHead
            | TagEnd::TableRow
            | TagEnd::TableCell
    )
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn current_heading_path(heading_stack: &[(u8, String)]) -> String {
    heading_stack
        .iter()
        .map(|(_, text)| text.as_str())
        .collect::<Vec<_>>()
        .join(" / ")
}

struct LineIndex {
    line_starts: Vec<usize>,
    line_start_char_indices: Vec<usize>,
    char_starts: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        let mut line_start_char_indices = vec![0];
        let mut char_starts = Vec::new();
        let mut char_index = 0_usize;

        for (byte_index, ch) in text.char_indices() {
            char_starts.push(byte_index);
            if ch == '\n' {
                line_starts.push(byte_index + 1);
                line_start_char_indices.push(char_index + 1);
            }
            char_index += 1;
        }

        Self {
            line_starts,
            line_start_char_indices,
            char_starts,
        }
    }

    fn line_col(&self, text: &str, byte_offset: usize) -> (u32, u32) {
        let offset = byte_offset.min(text.len());
        let line_index = match self.line_starts.binary_search(&offset) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let char_index = self.char_starts.partition_point(|&start| start < offset);
        let column = char_index - self.line_start_char_indices[line_index] + 1;
        ((line_index + 1) as u32, column as u32)
    }
}

/// 段落内行内代码区间（相对段落裁剪后文本的字节偏移，按起点有序且互不重叠）
#[derive(Debug, Clone, Default)]
struct CodeRanges {
    ranges: Vec<Range<usize>>,
}

impl CodeRanges {
    fn from_document_ranges(ranges: &[Range<usize>], window: Range<usize>) -> Self {
        let mut relative = Vec::new();
        for range in ranges {
            let start = range.start.max(window.start);
            let end = range.end.min(window.end);
            if start < end {
                relative.push((start - window.start)..(end - window.start));
            }
        }
        relative.sort_unstable_by_key(|range| range.start);
        // 图片说明中还可能包含行内代码或公式，合并重叠范围后才能二分查找。
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for range in relative {
            if let Some(last) = ranges.last_mut().filter(|last| last.end >= range.start) {
                last.end = last.end.max(range.end);
            } else {
                ranges.push(range);
            }
        }
        Self { ranges }
    }

    fn clamped(&self, max_len: usize) -> Self {
        let mut ranges = Vec::new();
        for range in &self.ranges {
            if range.start >= max_len {
                break;
            }
            ranges.push(range.start..range.end.min(max_len));
        }
        Self { ranges }
    }

    fn containing_end(&self, position: usize) -> Option<usize> {
        if self.ranges.is_empty() {
            return None;
        }
        let index = self.ranges.partition_point(|range| range.start <= position);
        if index == 0 {
            return None;
        }
        let range = &self.ranges[index - 1];
        (position < range.end).then_some(range.end)
    }

    fn contains(&self, position: usize) -> bool {
        self.containing_end(position).is_some()
    }
}

fn parse_paragraph(
    full_text: &str,
    range: Range<usize>,
    paragraph_code_ranges: &[Range<usize>],
    heading_path: &str,
    block_index: i64,
    line_index: &LineIndex,
    diagnostics: &mut Vec<CardDiagnostic>,
) -> Vec<ExtractedCard> {
    let raw = &full_text[range.clone()];
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let trimmed_start = raw.len() - raw.trim_start().len();
    let document_base = range.start + trimmed_start;
    let trimmed_window = document_base..(document_base + trimmed.len());
    let code_ranges = CodeRanges::from_document_ranges(paragraph_code_ranges, trimmed_window);

    let tag_occurrences = find_tag_occurrences(trimmed, &code_ranges);
    if tag_occurrences.is_empty() {
        return Vec::new();
    }

    if let Some(non_tail_tag) = tag_occurrences
        .iter()
        .find(|tag| !trimmed[tag.end..].trim().is_empty())
    {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            non_tail_tag.start,
            CARD_TAG_NOT_AT_END,
            "制卡标签必须位于段落末尾，本段不会生成卡片",
            SEVERITY_WARNING,
        );
        return Vec::new();
    }

    let tail_tag = *tag_occurrences.last().expect("tag_occurrences 非空");
    if tail_tag.kind == TagKind::Unknown {
        let token = &trimmed[tail_tag.start..tail_tag.end];
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            tail_tag.start,
            CARD_UNKNOWN_SUBTAG,
            format!("不支持的制卡标签：{token}，仅支持 #card 与 #card/cloze"),
            SEVERITY_ERROR,
        );
        return Vec::new();
    }

    let card_text = trimmed[..tail_tag.start].trim_end();
    let card_code_ranges = code_ranges.clamped(card_text.len());

    match tail_tag.kind {
        TagKind::Basic => parse_basic_card(
            card_text,
            &card_code_ranges,
            heading_path,
            block_index,
            document_base,
            full_text,
            line_index,
            diagnostics,
        ),
        TagKind::Cloze => parse_cloze_cards(
            card_text,
            &card_code_ranges,
            heading_path,
            block_index,
            document_base,
            full_text,
            line_index,
            diagnostics,
        ),
        TagKind::Unknown => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagKind {
    Basic,
    Cloze,
    Unknown,
}

#[derive(Debug, Clone, Copy)]
struct TagOccurrence {
    start: usize,
    end: usize,
    kind: TagKind,
}

fn find_tag_occurrences(text: &str, code_ranges: &CodeRanges) -> Vec<TagOccurrence> {
    let bytes = text.as_bytes();
    let mut occurrences = Vec::new();
    let mut index = 0;

    while index < bytes.len() {
        if let Some(code_end) = code_ranges.containing_end(index) {
            index = code_end;
            continue;
        }

        if bytes[index] == b'#' && text[index..].starts_with("#card") {
            let previous_is_boundary = index == 0
                || text[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);

            if previous_is_boundary {
                let after_card = index + "#card".len();
                let token_end = match text[after_card..].chars().next() {
                    None => Some(after_card),
                    Some(ch) if ch.is_whitespace() => Some(after_card),
                    Some('/') => {
                        let base = after_card + 1;
                        let mut end = base;
                        for (offset, ch) in text[base..].char_indices() {
                            if ch.is_whitespace() {
                                break;
                            }
                            end = base + offset + ch.len_utf8();
                        }
                        Some(end)
                    }
                    _ => None,
                };

                if let Some(end) = token_end {
                    let token = &text[index..end];
                    let kind = match token {
                        "#card" => TagKind::Basic,
                        "#card/cloze" => TagKind::Cloze,
                        _ => TagKind::Unknown,
                    };
                    occurrences.push(TagOccurrence {
                        start: index,
                        end,
                        kind,
                    });
                    index = end;
                    continue;
                }
            }
        }

        index += 1;
    }

    occurrences
}

fn parse_basic_card(
    card_text: &str,
    code_ranges: &CodeRanges,
    heading_path: &str,
    block_index: i64,
    document_base: usize,
    full_text: &str,
    line_index: &LineIndex,
    diagnostics: &mut Vec<CardDiagnostic>,
) -> Vec<ExtractedCard> {
    let Some(separator) = find_top_level_separator(card_text, code_ranges) else {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            0,
            CARD_MISSING_SEPARATOR,
            "基本卡缺少行内代码外的 `::` 分隔符",
            SEVERITY_ERROR,
        );
        return Vec::new();
    };

    let front_raw = &card_text[..separator];
    let back_raw = &card_text[separator + 2..];
    let front = front_raw.trim();
    let back = back_raw.trim();

    let front_empty = front.is_empty();
    let back_empty = back.is_empty();
    if front_empty {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            separator,
            CARD_EMPTY_FRONT,
            "基本卡正面内容为空",
            SEVERITY_ERROR,
        );
    }
    if back_empty {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            separator + 2,
            CARD_EMPTY_BACK,
            "基本卡背面内容为空",
            SEVERITY_ERROR,
        );
    }
    if front_empty || back_empty {
        return Vec::new();
    }

    let source_text = normalize_source_text(card_text);
    let prefix_text = normalize_source_text(front);
    let prefix_hash = compute_front_hash(CardKind::Basic, 0, &prefix_text);
    let content_hash = compute_content_hash(CardKind::Basic, 0, &source_text);

    vec![ExtractedCard {
        kind: CardKind::Basic,
        cloze_index: 0,
        block_index,
        heading_path: heading_path.to_string(),
        front_md: front.to_string(),
        back_md: back.to_string(),
        source_text,
        prefix_hash,
        content_hash,
        line: line_index.line_col(full_text, document_base).0,
    }]
}

fn find_top_level_separator(text: &str, code_ranges: &CodeRanges) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if let Some(code_end) = code_ranges.containing_end(index) {
            index = code_end;
            continue;
        }
        if bytes[index] == b':' && bytes[index + 1] == b':' && !code_ranges.contains(index + 1) {
            return Some(index);
        }
        index += 1;
    }
    None
}

#[derive(Debug, Clone)]
struct ClozeOccurrence {
    cloze_index: i64,
    answer: String,
    hint: Option<String>,
    marker_start: usize,
    marker_end: usize,
}

struct ClozeMarkerError {
    code: &'static str,
    message: &'static str,
    marker_start: usize,
    next_pos: usize,
}

fn parse_cloze_cards(
    card_text: &str,
    code_ranges: &CodeRanges,
    heading_path: &str,
    block_index: i64,
    document_base: usize,
    full_text: &str,
    line_index: &LineIndex,
    diagnostics: &mut Vec<CardDiagnostic>,
) -> Vec<ExtractedCard> {
    let (occurrences, errors) = scan_cloze_markers(card_text, code_ranges);

    if occurrences.is_empty() {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            0,
            CLOZE_NO_MARKER,
            "挖空卡未找到合法的 `{{cN::答案}}` 标记",
            SEVERITY_ERROR,
        );
    }
    for error in errors {
        push_diagnostic(
            diagnostics,
            line_index,
            full_text,
            document_base,
            error.marker_start,
            error.code,
            error.message,
            SEVERITY_WARNING,
        );
    }
    if occurrences.is_empty() {
        return Vec::new();
    }

    let source_text = normalize_source_text(card_text);
    let mut indices: Vec<i64> = occurrences
        .iter()
        .map(|occurrence| occurrence.cloze_index)
        .collect();
    indices.sort_unstable();
    indices.dedup();

    let mut cards = Vec::with_capacity(indices.len());
    for cloze_index in indices {
        let front_md = render_cloze_display(card_text, &occurrences, cloze_index, false);
        let back_md = render_cloze_display(card_text, &occurrences, cloze_index, true);
        let masked_front = build_masked_cloze_front(card_text, &occurrences, cloze_index);
        let prefix_hash = compute_front_hash(CardKind::Cloze, cloze_index, &masked_front);
        let content_hash = compute_content_hash(CardKind::Cloze, cloze_index, &source_text);

        cards.push(ExtractedCard {
            kind: CardKind::Cloze,
            cloze_index,
            block_index,
            heading_path: heading_path.to_string(),
            front_md,
            back_md,
            source_text: source_text.clone(),
            prefix_hash,
            content_hash,
            line: line_index.line_col(full_text, document_base).0,
        });
    }

    cards
}

fn scan_cloze_markers(
    text: &str,
    code_ranges: &CodeRanges,
) -> (Vec<ClozeOccurrence>, Vec<ClozeMarkerError>) {
    let bytes = text.as_bytes();
    let mut occurrences = Vec::new();
    let mut errors = Vec::new();
    let mut position = 0;

    while position < bytes.len() {
        if let Some(code_end) = code_ranges.containing_end(position) {
            position = code_end;
            continue;
        }

        if bytes[position] == b'{' && position + 1 < bytes.len() && bytes[position + 1] == b'{' {
            match scan_one_cloze_marker(text, position, code_ranges) {
                Ok(occurrence) => {
                    position = occurrence.marker_end;
                    occurrences.push(occurrence);
                }
                Err(error) => {
                    position = error.next_pos;
                    errors.push(error);
                }
            }
        } else {
            position += 1;
        }
    }

    (occurrences, errors)
}

fn scan_one_cloze_marker(
    text: &str,
    marker_start: usize,
    code_ranges: &CodeRanges,
) -> Result<ClozeOccurrence, ClozeMarkerError> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut cursor = marker_start + 2;
    let close_start;

    loop {
        if cursor >= len {
            return Err(ClozeMarkerError {
                code: CLOZE_UNCLOSED,
                message: "挖空花括号未闭合或存在非法嵌套",
                marker_start,
                next_pos: len,
            });
        }

        if let Some(code_end) = code_ranges.containing_end(cursor) {
            cursor = code_end;
            continue;
        }

        if bytes[cursor] == b'{' && cursor + 1 < len && bytes[cursor + 1] == b'{' {
            return Err(ClozeMarkerError {
                code: CLOZE_UNCLOSED,
                message: "挖空花括号未闭合或存在非法嵌套",
                marker_start,
                next_pos: (cursor + 2).min(len),
            });
        }

        if bytes[cursor] == b'}' && cursor + 1 < len && bytes[cursor + 1] == b'}' {
            close_start = cursor;
            break;
        }

        cursor += 1;
    }

    let marker_end = close_start + 2;
    let inner = &text[marker_start + 2..close_start];
    let Some((cloze_index, remainder)) = parse_cloze_prefix(inner) else {
        return Err(ClozeMarkerError {
            code: CLOZE_INVALID_INDEX,
            message: "挖空编号无效：仅支持 c1–c99",
            marker_start,
            next_pos: marker_end,
        });
    };

    let answer_start = close_start - remainder.len();
    let separator = remainder.match_indices("::")
        .find(|(i, _)| !code_ranges.contains(answer_start + i));
    let (answer_raw, hint_raw) = match separator {
        Some((i, _)) => (&remainder[..i], Some(&remainder[i + 2..])),
        None => (remainder, None),
    };
    let answer = answer_raw.trim();
    if answer.is_empty() {
        return Err(ClozeMarkerError {
            code: CLOZE_EMPTY,
            message: "挖空答案不能为空",
            marker_start,
            next_pos: marker_end,
        });
    }

    let hint = hint_raw
        .map(str::trim)
        .filter(|hint| !hint.is_empty())
        .map(str::to_string);

    Ok(ClozeOccurrence {
        cloze_index,
        answer: answer.to_string(),
        hint,
        marker_start,
        marker_end,
    })
}

fn parse_cloze_prefix(inner: &str) -> Option<(i64, &str)> {
    let bytes = inner.as_bytes();
    if bytes.first() != Some(&b'c') {
        return None;
    }

    let digits_start = 1;
    let mut cursor = digits_start;
    while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
        cursor += 1;
    }
    if cursor == digits_start {
        return None;
    }

    let rest = inner.get(cursor..)?;
    if !rest.starts_with("::") {
        return None;
    }

    let cloze_index: i64 = inner[digits_start..cursor].parse().ok()?;
    if !(1..=99).contains(&cloze_index) {
        return None;
    }

    Some((cloze_index, &rest[2..]))
}

fn render_cloze_display(
    card_text: &str,
    occurrences: &[ClozeOccurrence],
    target_index: i64,
    is_back: bool,
) -> String {
    let mut output = String::with_capacity(card_text.len() + 16);
    let mut cursor = 0;

    for occurrence in occurrences {
        output.push_str(&card_text[cursor..occurrence.marker_start]);
        if occurrence.cloze_index == target_index {
            if is_back {
                output.push_str("**");
                output.push_str(&occurrence.answer);
                output.push_str("**");
            } else if let Some(hint) = &occurrence.hint {
                output.push_str("[提示：");
                output.push_str(hint);
                output.push(']');
            } else {
                output.push_str("[…]");
            }
        } else {
            output.push_str(&occurrence.answer);
        }
        cursor = occurrence.marker_end;
    }

    output.push_str(&card_text[cursor..]);
    output.trim().to_string()
}

fn build_masked_cloze_front(
    card_text: &str,
    occurrences: &[ClozeOccurrence],
    target_index: i64,
) -> String {
    let mut masked = String::with_capacity(card_text.len());
    let mut cursor = 0;

    for occurrence in occurrences {
        masked.push_str(&card_text[cursor..occurrence.marker_start]);
        if occurrence.cloze_index == target_index {
            masked.push_str("{{c");
            masked.push_str(&target_index.to_string());
            masked.push_str("::}}");
        } else {
            masked.push_str(&card_text[occurrence.marker_start..occurrence.marker_end]);
        }
        cursor = occurrence.marker_end;
    }

    masked.push_str(&card_text[cursor..]);
    normalize_source_text(&masked)
}

/// 卡片源文本规范化：CRLF → LF、逐行去尾空白、整体去首尾空白
fn normalize_source_text(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            normalized.push('\n');
        }
        normalized.push_str(line.trim_end());
    }
    normalized.trim().to_string()
}

fn compute_content_hash(kind: CardKind, cloze_index: i64, source_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"card-v1");
    hasher.update([0]);
    hasher.update(kind.as_str().as_bytes());
    hasher.update([0]);
    hasher.update(cloze_index.to_string().as_bytes());
    hasher.update([0]);
    hasher.update(source_text.as_bytes());
    to_lower_hex(hasher.finalize())
}

fn compute_front_hash(kind: CardKind, cloze_index: i64, front_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"card-front-v1");
    hasher.update([0]);
    hasher.update(kind.as_str().as_bytes());
    hasher.update([0]);
    hasher.update(cloze_index.to_string().as_bytes());
    hasher.update([0]);
    hasher.update(front_text.as_bytes());
    to_lower_hex(hasher.finalize())
}

fn to_lower_hex(digest: impl AsRef<[u8]>) -> String {
    use std::fmt::Write;

    let digest = digest.as_ref();
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(output, "{byte:02x}");
    }
    output
}

#[allow(clippy::too_many_arguments)]
fn push_diagnostic(
    diagnostics: &mut Vec<CardDiagnostic>,
    line_index: &LineIndex,
    full_text: &str,
    document_base: usize,
    relative_offset: usize,
    code: &str,
    message: impl Into<String>,
    severity: &str,
) {
    let (line, column) = line_index.line_col(full_text, document_base + relative_offset);
    diagnostics.push(CardDiagnostic {
        code: code.to_string(),
        message: message.into(),
        line,
        column,
        severity: severity.to_string(),
    });
}
