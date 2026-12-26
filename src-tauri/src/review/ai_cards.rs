//! AI 选文制卡：模型 JSON 解析、候选清洗校验、证据核对、重复检测、
//! 规范段落构建、选区块后插入规则与提案存储读写。

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

use crate::db::db_error;
use crate::models::ai_cards::{
    AiCardCandidateRecord, AiCardCandidateView, AiCardCandidatesDocument, AiCardProposalView,
};
use crate::models::review::{CardDiagnostic, CardKind, ReviewSyncSummary};
use crate::review::markdown::parse_note_cards;
use crate::review::trash::{format_utc, parse_utc};

pub const PROPOSAL_PENDING_TTL_HOURS: i64 = 24;

pub const AI_CARD_FORMAT_INVALID_MESSAGE: &str =
    "AI_CARD_FORMAT_INVALID: 模型返回的卡片格式无效";
pub const AI_CARD_SELECTION_INVALID_MESSAGE: &str =
    "AI_CARD_SELECTION_INVALID: 笔记已更新，请重新选择文字";
pub const AI_CARD_PROPOSAL_NOT_FOUND: &str =
    "AI_CARD_PROPOSAL_NOT_FOUND: 制卡提案不存在或已被清理";
pub const AI_CARD_PROPOSAL_CONFLICT: &str =
    "AI_CARD_PROPOSAL_CONFLICT: 原文已发生变化，请重新生成卡片";
pub const AI_CARD_PROPOSAL_STATE: &str = "AI_CARD_PROPOSAL_STATE: 制卡提案状态不允许该操作";
pub const AI_CARD_UNDO_CONFLICT: &str =
    "AI_CARD_UNDO_CONFLICT: 笔记内容已变化，无法自动撤销本次制卡";

const SEVERITY_ERROR: &str = "error";
const SEVERITY_WARNING: &str = "warning";

fn candidate_diagnostic(code: &str, message: impl Into<String>, severity: &str) -> CardDiagnostic {
    CardDiagnostic {
        code: code.to_string(),
        message: message.into(),
        line: 1,
        column: 1,
        severity: severity.to_string(),
    }
}

fn has_error_diagnostic(diagnostics: &[CardDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == SEVERITY_ERROR)
}

/// 校验结果：已清洗且通过 Markdown 解析器验证的候选
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedCandidate {
    pub index: usize,
    pub kind: String,
    pub front: Option<String>,
    pub back: Option<String>,
    pub text: Option<String>,
    pub evidence: String,
    pub evidence_verified: bool,
    pub duplicate_of_card_id: Option<String>,
    pub duplicate_of_front_md: Option<String>,
    pub duplicate_of_index: Option<usize>,
    pub front_md: String,
    pub back_md: String,
    pub diagnostics: Vec<CardDiagnostic>,
    pub selectable_default: bool,
    pub paragraph: String,
    pub front_hash: String,
    pub cloze_index: i64,
}

impl ValidatedCandidate {
    pub fn to_record(&self) -> AiCardCandidateRecord {
        AiCardCandidateRecord {
            view: AiCardCandidateView {
                index: self.index,
                kind: self.kind.clone(),
                front: self.front.clone(),
                back: self.back.clone(),
                text: self.text.clone(),
                evidence: self.evidence.clone(),
                evidence_verified: self.evidence_verified,
                duplicate_of_card_id: self.duplicate_of_card_id.clone(),
                duplicate_of_front_md: self.duplicate_of_front_md.clone(),
                duplicate_of_index: self.duplicate_of_index,
                front_md: self.front_md.clone(),
                back_md: self.back_md.clone(),
                diagnostics: self.diagnostics.clone(),
                selectable_default: self.selectable_default,
            },
            paragraph: self.paragraph.clone(),
            front_hash: self.front_hash.clone(),
            cloze_index: self.cloze_index,
        }
    }
}

impl AiCardCandidateRecord {
    pub fn to_view(&self) -> AiCardCandidateView {
        self.view.clone()
    }
}

/// 当前笔记活跃卡片引用（用于重复检测）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveCardRef {
    pub id: String,
    pub front_md: String,
    pub front_hash: String,
}

// ---------------------------------------------------------------------------
// 文本清洗（与前端 src/utils/review.ts 2.3 规则一致）
// ---------------------------------------------------------------------------

fn normalize_line_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// 顶层 `#card` 标记转义：仅当前一字符是行首或空白时添加反斜杠。
fn escape_card_tag_tokens(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut previous_was_boundary = true;
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        if previous_was_boundary && rest.starts_with("#card") {
            output.push_str("\\#card");
            index += "#card".len();
            previous_was_boundary = false;
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        output.push(ch);
        previous_was_boundary = ch.is_whitespace();
        index += ch.len_utf8();
    }
    output
}

fn escape_cloze_braces(text: &str) -> String {
    text.replace("{{", "\\{\\{").replace("}}", "\\}\\}")
}

fn collapse_selection_lines(raw: &str) -> String {
    let normalized = normalize_line_breaks(raw);
    let trimmed = normalized.trim();
    let mut output = String::with_capacity(trimmed.len());
    let chars: Vec<char> = trimmed.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' {
            while output.ends_with([' ', '\t']) {
                output.pop();
            }
            // 跳过后续的空行、行首空白，统一折叠为一个空格
            let mut cursor = index;
            while cursor < chars.len() && (chars[cursor] == '\n' || chars[cursor] == ' ' || chars[cursor] == '\t') {
                cursor += 1;
            }
            if !output.is_empty() && cursor < chars.len() {
                output.push(' ');
            }
            index = cursor;
            continue;
        }
        output.push(ch);
        index += 1;
    }
    output
}

pub fn sanitize_basic_front(raw: &str) -> String {
    let single_line = normalize_line_breaks(raw).replace('\n', " ");
    escape_card_tag_tokens(single_line.trim().replace("::", "：：").as_str())
}

pub fn sanitize_basic_answer(raw: &str) -> String {
    escape_card_tag_tokens(&collapse_selection_lines(raw))
}

pub fn sanitize_cloze_snippet(raw: &str) -> String {
    escape_cloze_braces(&escape_card_tag_tokens(&collapse_selection_lines(raw)))
}

/// 依据核对：去首尾空白并折叠连续空白
pub fn normalize_evidence_whitespace(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn verify_evidence(evidence: &str, selected_text: &str) -> bool {
    let normalized = normalize_evidence_whitespace(evidence);
    if normalized.is_empty() {
        return false;
    }
    let haystack = normalize_evidence_whitespace(selected_text);
    haystack.contains(&normalized)
}

fn starts_with_top_level_card_marker(text: &str) -> bool {
    let mut at_start = true;
    for (index, ch) in text.char_indices() {
        if at_start && text[index..].starts_with("#card") {
            return true;
        }
        at_start = ch.is_whitespace();
    }
    false
}

fn has_blank_line(text: &str) -> bool {
    let lines: Vec<&str> = text.split('\n').collect();
    if lines.len() <= 1 {
        return false;
    }
    lines.iter().skip(1).take(lines.len().saturating_sub(2)).any(|line| line.trim().is_empty())
}

fn has_code_fence_line(text: &str) -> bool {
    text.split('\n').any(|line| {
        let trimmed = line.trim_start();
        let run = trimmed.chars().take_while(|ch| *ch == '`' || *ch == '~').count();
        (trimmed.starts_with("```") || trimmed.starts_with("~~~")) && run >= 3
    })
}

fn strip_trailing_card_marker(raw: &str) -> String {
    let trimmed_end = raw.trim_end();
    let marker_start = if trimmed_end.ends_with("#card") {
        Some(trimmed_end.len() - "#card".len())
    } else if let Some(position) = trimmed_end.rfind("#card/") {
        let tail = &trimmed_end[position + "#card/".len()..];
        if !tail.is_empty() && !tail.chars().any(char::is_whitespace) {
            Some(position)
        } else {
            None
        }
    } else {
        None
    };
    let Some(mut start) = marker_start else {
        return raw.to_string();
    };
    // 同时移除标记前连续空白
    let prefix = &trimmed_end[..start];
    let trimmed_prefix = prefix.trim_end();
    start = trimmed_prefix.len();
    trimmed_end[..start].to_string()
}

fn build_candidate_from_parsed(
    kind: &str,
    front: Option<String>,
    back: Option<String>,
    text: Option<String>,
    evidence_raw: &str,
    selected_text: &str,
    paragraph: String,
) -> Result<ValidatedCandidate, String> {
    let parsed = parse_note_cards(&paragraph);
    let expected = match kind {
        "basic" => CardKind::Basic,
        "cloze" => CardKind::Cloze,
        _ => return Err("不支持的卡片类型".into()),
    };
    if has_error_diagnostic(&parsed.diagnostics) || parsed.cards.len() != 1 {
        return Err("候选卡片无法解析为一张有效卡片".into());
    }
    let card = &parsed.cards[0];
    if card.kind != expected {
        return Err("候选卡片解析类型与声明类型不一致".into());
    }
    if kind == "cloze" && card.cloze_index != 1 {
        return Err("挖空卡必须且只能包含一个 {{c1::...}} 标记".into());
    }

    let evidence = normalize_evidence_whitespace(evidence_raw);
    let evidence_verified = verify_evidence(&evidence, selected_text);
    let mut diagnostics = parsed.diagnostics.clone();
    if !evidence_verified {
        diagnostics.push(candidate_diagnostic(
            "AI_CARD_EVIDENCE_UNVERIFIED",
            "原文依据未在选中文字中找到",
            SEVERITY_WARNING,
        ));
    }

    Ok(ValidatedCandidate {
        index: 0,
        kind: kind.to_string(),
        front,
        back,
        text,
        evidence,
        evidence_verified,
        duplicate_of_card_id: None,
        duplicate_of_front_md: None,
        duplicate_of_index: None,
        front_md: card.front_md.clone(),
        back_md: card.back_md.clone(),
        diagnostics,
        selectable_default: evidence_verified,
        paragraph,
        front_hash: card.prefix_hash.clone(),
        cloze_index: card.cloze_index,
    })
}

/// 构造问答候选：清洗正面 / 背面并验证规范段落
pub fn build_basic_candidate(
    front_raw: &str,
    back_raw: &str,
    evidence_raw: &str,
    selected_text: &str,
) -> Result<ValidatedCandidate, String> {
    let front = sanitize_basic_front(front_raw);
    if front.is_empty() {
        return Err("问答卡正面不能为空".into());
    }
    let back = sanitize_basic_answer(back_raw);
    if back.is_empty() {
        return Err("问答卡背面不能为空".into());
    }
    let paragraph = format!("{front} :: {back} #card");
    build_candidate_from_parsed(
        "basic",
        Some(front),
        Some(back),
        None,
        evidence_raw,
        selected_text,
        paragraph,
    )
}

/// 构造挖空候选：规范化文本并校验唯一 `{{c1::...}}` 标记
pub fn build_cloze_candidate(
    text_raw: &str,
    evidence_raw: &str,
    selected_text: &str,
) -> Result<ValidatedCandidate, String> {
    let text = normalize_line_breaks(text_raw).trim().to_string();
    if text.is_empty() {
        return Err("挖空卡文本不能为空".into());
    }
    if has_blank_line(&text) {
        return Err("挖空卡文本不能包含空行".into());
    }
    if has_code_fence_line(&text) {
        return Err("挖空卡文本不能包含代码围栏".into());
    }
    if starts_with_top_level_card_marker(&text) {
        return Err("挖空卡文本不能包含顶层 #card 标记".into());
    }
    let open_count = text.matches("{{").count();
    let close_count = text.matches("}}").count();
    if open_count != 1 || close_count != 1 {
        return Err("挖空卡必须且只能包含一个 {{c1::...}} 标记".into());
    }
    let paragraph = format!("{text} #card/cloze");
    build_candidate_from_parsed(
        "cloze",
        None,
        None,
        Some(text),
        evidence_raw,
        selected_text,
        paragraph,
    )
}

/// 根据类型与编辑后的字段重新校验候选（应用前二次校验使用）
pub fn validate_candidate_input(
    kind: &str,
    front: Option<&str>,
    back: Option<&str>,
    text: Option<&str>,
    evidence: &str,
    selected_text: &str,
) -> Result<ValidatedCandidate, String> {
    match kind {
        "basic" => build_basic_candidate(
            front.unwrap_or(""),
            back.unwrap_or(""),
            evidence,
            selected_text,
        ),
        "cloze" => build_cloze_candidate(text.unwrap_or(""), evidence, selected_text),
        _ => Err("不支持的卡片类型".into()),
    }
}

/// 解析模型返回的严格 JSON `{"cards":[...]}` 并构建候选。
/// 返回有效候选与整批诊断；有效候选为 0 或顶层格式错误返回 `AI_CARD_FORMAT_INVALID`。
pub fn parse_model_response_candidates(
    raw_response: &str,
    selected_text: &str,
    requested_count: usize,
) -> Result<(Vec<ValidatedCandidate>, Vec<CardDiagnostic>), String> {
    let trimmed = raw_response.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() || trimmed.starts_with("```") || trimmed.contains("```") {
        return Err(AI_CARD_FORMAT_INVALID_MESSAGE.to_string());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|_| AI_CARD_FORMAT_INVALID_MESSAGE.to_string())?;
    let Some(object) = value.as_object() else {
        return Err(AI_CARD_FORMAT_INVALID_MESSAGE.to_string());
    };
    let Some(cards) = object.get("cards").and_then(Value::as_array) else {
        return Err(AI_CARD_FORMAT_INVALID_MESSAGE.to_string());
    };
    if cards.is_empty() {
        return Err(AI_CARD_FORMAT_INVALID_MESSAGE.to_string());
    }

    let mut batch_diagnostics = Vec::new();
    if cards.len() > requested_count {
        batch_diagnostics.push(candidate_diagnostic(
            "AI_CARD_TRUNCATED",
            format!(
                "模型返回了 {} 张候选，已截断为前 {} 张",
                cards.len(),
                requested_count
            ),
            SEVERITY_WARNING,
        ));
    }

    let mut candidates = Vec::new();
    for (raw_index, entry) in cards.iter().take(requested_count).enumerate() {
        let Some(card_object) = entry.as_object() else {
            batch_diagnostics.push(candidate_diagnostic(
                "AI_CARD_CANDIDATE_DROPPED",
                format!("第 {} 张候选已丢弃：候选不是有效的 JSON 对象", raw_index + 1),
                SEVERITY_WARNING,
            ));
            continue;
        };
        let kind = match card_object.get("type").and_then(Value::as_str) {
            Some(kind @ ("basic" | "cloze")) => kind,
            _ => {
                batch_diagnostics.push(candidate_diagnostic(
                    "AI_CARD_CANDIDATE_DROPPED",
                    format!("第 {} 张候选已丢弃：缺少或不支持卡片类型", raw_index + 1),
                    SEVERITY_WARNING,
                ));
                continue;
            }
        };
        let read_optional_string = |key: &str| -> Result<Option<String>, ()> {
            match card_object.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(value)) => Ok(Some(value.clone())),
                Some(_) => Err(()),
            }
        };
        let (front, back, text, evidence) = match (
            read_optional_string("front"),
            read_optional_string("back"),
            read_optional_string("text"),
            read_optional_string("evidence"),
        ) {
            (Ok(front), Ok(back), Ok(text), Ok(evidence)) => (front, back, text, evidence),
            _ => {
                batch_diagnostics.push(candidate_diagnostic(
                    "AI_CARD_CANDIDATE_DROPPED",
                    format!("第 {} 张候选已丢弃：候选字段类型无效", raw_index + 1),
                    SEVERITY_WARNING,
                ));
                continue;
            }
        };
        let evidence = evidence.unwrap_or_default();
        let result = validate_candidate_input(
            kind,
            front.as_deref(),
            back.as_deref(),
            text.as_deref(),
            &evidence,
            selected_text,
        );
        match result {
            Ok(mut candidate) => {
                candidate.index = candidates.len();
                candidates.push(candidate);
            }
            Err(reason) => {
                batch_diagnostics.push(candidate_diagnostic(
                    "AI_CARD_CANDIDATE_DROPPED",
                    format!("第 {} 张候选已丢弃：{reason}", raw_index + 1),
                    SEVERITY_WARNING,
                ));
            }
        }
    }

    if candidates.is_empty() {
        return Err(AI_CARD_FORMAT_INVALID_MESSAGE.to_string());
    }
    Ok((candidates, batch_diagnostics))
}

/// 标记与现有活跃卡片及同批前序候选重复；重复或依据未核对默认不勾选。
pub fn annotate_duplicates(candidates: &mut [ValidatedCandidate], existing: &[ActiveCardRef]) {
    let mut earlier: HashMap<String, usize> = HashMap::new();
    for candidate in candidates.iter_mut() {
        candidate.duplicate_of_card_id = None;
        candidate.duplicate_of_front_md = None;
        candidate.duplicate_of_index = None;
        candidate
            .diagnostics
            .retain(|diagnostic| diagnostic.code != "AI_CARD_DUPLICATE");

        if let Some(matched) = existing
            .iter()
            .find(|card| card.front_hash == candidate.front_hash)
        {
            candidate.duplicate_of_card_id = Some(matched.id.clone());
            candidate.duplicate_of_front_md = Some(matched.front_md.clone());
        }
        if let Some(previous_index) = earlier.get(&candidate.front_hash).copied() {
            candidate.duplicate_of_index = Some(previous_index);
        }
        candidate.selectable_default = candidate.evidence_verified
            && candidate.duplicate_of_card_id.is_none()
            && candidate.duplicate_of_index.is_none();
        if candidate.duplicate_of_card_id.is_some() || candidate.duplicate_of_index.is_some() {
            // 同时避免重复警告累加
            candidate.diagnostics.push(candidate_diagnostic(
                "AI_CARD_DUPLICATE",
                "候选卡片与现有卡片或同批候选重复",
                SEVERITY_WARNING,
            ));
        }
        earlier.entry(candidate.front_hash.clone()).or_insert(candidate.index);
    }
}

pub fn load_active_card_refs(
    conn: &Connection,
    note_id: &str,
) -> Result<Vec<ActiveCardRef>, String> {
    let mut statement = conn
        .prepare(
            "SELECT id, front_md, front_hash
             FROM review_cards
             WHERE note_id = ?1 AND status = 'active'
             ORDER BY created_at ASC, id ASC",
        )
        .map_err(|e| db_error("读取笔记活跃卡片", e))?;
    let rows = statement
        .query_map([note_id], |row| {
            Ok(ActiveCardRef {
                id: row.get(0)?,
                front_md: row.get(1)?,
                front_hash: row.get(2)?,
            })
        })
        .map_err(|e| db_error("读取笔记活跃卡片", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| db_error("读取笔记活跃卡片", e))
}

// ---------------------------------------------------------------------------
// 选区文本与插入算法（UTF-16 偏移，与 2.3 TS 规则一致）
// ---------------------------------------------------------------------------

pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn utf16_offset_to_byte(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        if units >= offset {
            return index;
        }
        let next = units + ch.len_utf16();
        if next > offset {
            return index;
        }
        units = next;
    }
    text.len()
}

pub fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    let start = start.min(text.encode_utf16().count());
    let end = end.max(start).min(text.encode_utf16().count());
    let start_byte = utf16_offset_to_byte(text, start);
    let end_byte = utf16_offset_to_byte(text, end);
    text[start_byte..end_byte].to_string()
}

#[derive(Debug, Clone)]
struct ContentLine {
    start: usize,
    end: usize,
    text: String,
}

fn split_content_lines(content: &str) -> Vec<ContentLine> {
    let units: Vec<u16> = content.encode_utf16().collect();
    let length = units.len();
    let mut lines = Vec::new();
    let mut cursor = 0;
    loop {
        let newline_index = units[cursor..]
            .iter()
            .position(|unit| *unit == b'\n' as u16)
            .map(|relative| cursor + relative);
        let raw_end = newline_index.unwrap_or(length);
        let end = if raw_end > cursor && units[raw_end - 1] == b'\r' as u16 {
            raw_end - 1
        } else {
            raw_end
        };
        let text = String::from_utf16_lossy(&units[cursor..end]);
        lines.push(ContentLine {
            start: cursor,
            end,
            text,
        });
        match newline_index {
            Some(index) => cursor = index + 1,
            None => break,
        }
        if cursor > length {
            break;
        }
    }
    if lines.is_empty() {
        lines.push(ContentLine {
            start: 0,
            end: 0,
            text: String::new(),
        });
    }
    lines
}

fn fence_prefix(text: &str) -> Option<(char, usize)> {
    let trimmed = text.trim_start();
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|ch| *ch == first).count();
    (count >= 3).then_some((first, count))
}

fn compute_fence_ends(lines: &[ContentLine]) -> Vec<isize> {
    let mut ends = vec![-1_isize; lines.len()];
    let mut open: Option<(char, usize, usize)> = None;
    for (index, line) in lines.iter().enumerate() {
        let marker = fence_prefix(&line.text);
        if let Some((open_char, open_length, start)) = open {
            if let Some((close_char, close_length)) = marker
                && close_char == open_char
                && close_length >= open_length
            {
                for cursor in start..=index {
                    ends[cursor] = index as isize;
                }
                open = None;
            }
            continue;
        }
        if let Some((marker_char, marker_length)) = marker {
            open = Some((marker_char, marker_length, index));
        }
    }
    if let Some((_, _, start)) = open {
        for cursor in start..lines.len() {
            ends[cursor] = lines.len() as isize - 1;
        }
    }
    ends
}

fn find_line_index_for_offset(lines: &[ContentLine], offset: usize) -> usize {
    let mut target = 0;
    for (index, line) in lines.iter().enumerate() {
        if line.start <= offset {
            target = index;
        } else {
            break;
        }
    }
    target
}

fn is_heading_line(trimmed: &str) -> bool {
    let count = trimmed.chars().take_while(|ch| *ch == '#').count();
    if !(1..=6).contains(&count) {
        return false;
    }
    match trimmed[count..].chars().next() {
        None => true,
        Some(ch) => ch.is_whitespace(),
    }
}

fn is_ordered_list_line(trimmed: &str) -> bool {
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let rest = &trimmed[digits..];
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some('.' | ')'), Some(ch)) if ch.is_whitespace() => true,
        _ => false,
    }
}

fn is_unordered_list_line(trimmed: &str) -> bool {
    let mut chars = trimmed.chars();
    match (chars.next(), chars.next()) {
        (Some('-' | '*' | '+'), Some(ch)) if ch.is_whitespace() => true,
        _ => false,
    }
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if !matches!(ch, '-' | '*' | '_') {
            return false;
        }
        match marker {
            None => marker = Some(ch),
            Some(existing) if existing != ch => return false,
            _ => {}
        }
        count += 1;
    }
    count >= 3
}

fn is_plain_paragraph_line(line: &ContentLine, in_fence: bool) -> bool {
    if in_fence {
        return false;
    }
    let trimmed = line.text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if line.text.starts_with("    ") || line.text.starts_with('\t') {
        return false;
    }
    if is_heading_line(trimmed) {
        return false;
    }
    if trimmed.starts_with('>')
        || trimmed.starts_with('|')
        || trimmed.starts_with("```")
        || trimmed.starts_with("~~~")
        || is_unordered_list_line(trimmed)
        || is_ordered_list_line(trimmed)
    {
        return false;
    }
    if is_horizontal_rule(trimmed) {
        return false;
    }
    true
}

fn find_plain_paragraph(
    lines: &[ContentLine],
    fence_ends: &[isize],
    start_line: usize,
    end_line: usize,
) -> Option<(usize, usize)> {
    for index in start_line..=end_line {
        if !is_plain_paragraph_line(&lines[index], fence_ends[index] >= 0) {
            return None;
        }
    }
    let mut first = start_line;
    while first > 0 && is_plain_paragraph_line(&lines[first - 1], fence_ends[first - 1] >= 0) {
        first -= 1;
    }
    let mut last = end_line;
    while last + 1 < lines.len()
        && is_plain_paragraph_line(&lines[last + 1], fence_ends[last + 1] >= 0)
    {
        last += 1;
    }
    Some((first, last))
}

/// 计算选区所在块结束后的 UTF-16 插入偏移（等价于 2.3 `findBlockInsertionOffset`）
pub fn find_block_insertion_offset(content: &str, selection_end: usize) -> usize {
    let lines = split_content_lines(content);
    let fence_ends = compute_fence_ends(&lines);
    find_block_insertion_offset_with_lines(&lines, &fence_ends, selection_end)
}

fn find_block_insertion_offset_with_lines(
    lines: &[ContentLine],
    fence_ends: &[isize],
    selection_end: usize,
) -> usize {
    let probe = selection_end.saturating_sub(1);
    let line_index = find_line_index_for_offset(lines, probe);
    let mut end_line = line_index;
    if fence_ends[line_index] >= 0 {
        end_line = fence_ends[line_index] as usize;
    } else if !lines[line_index].text.trim().is_empty() {
        while end_line + 1 < lines.len() {
            let next = end_line + 1;
            if fence_ends[next] >= 0 {
                end_line = fence_ends[next] as usize;
                continue;
            }
            if lines[next].text.trim().is_empty() {
                break;
            }
            end_line = next;
        }
    }
    lines[end_line].end
}

fn ends_with_blank_line(text: &str) -> bool {
    text.ends_with("\n\n")
        || text.ends_with("\r\n\n")
        || text.ends_with("\n\r\n")
        || text.ends_with("\r\n\r\n")
}

fn starts_with_blank_line(text: &str) -> bool {
    text.starts_with("\n\n")
        || text.starts_with("\r\n\n")
        || text.starts_with("\n\r\n")
        || text.starts_with("\r\n\r\n")
}

fn starts_with_line_break(text: &str) -> bool {
    text.starts_with('\n') || text.starts_with("\r\n")
}

fn insert_paragraph_at(content: &str, offset: usize, paragraph: &str, newline: &str) -> String {
    let before = utf16_slice(content, 0, offset);
    let after = utf16_slice(content, offset, utf16_len(content));

    let prefix = if before.is_empty() || ends_with_blank_line(&before) {
        String::new()
    } else if before.ends_with('\n') {
        newline.to_string()
    } else {
        format!("{newline}{newline}")
    };

    let suffix = if after.is_empty() || starts_with_blank_line(&after) {
        String::new()
    } else if starts_with_line_break(&after) {
        newline.to_string()
    } else {
        format!("{newline}{newline}")
    };

    format!("{before}{prefix}{paragraph}{suffix}{after}")
}

fn normalize_paragraph_newlines(paragraph: &str, newline: &str) -> String {
    normalize_line_breaks(paragraph).replace('\n', newline)
}

fn detect_line_break(content: &str) -> &'static str {
    if content.contains("\r\n") { "\r\n" } else { "\n" }
}

/// 在选区所在块之后插入多个规范段落（按传入顺序，空行分隔），保留原文与换行风格。
pub fn build_insertion_content(content: &str, selection_end: usize, paragraphs: &[String]) -> String {
    if paragraphs.is_empty() {
        return content.to_string();
    }
    let newline = detect_line_break(content);
    let offset = find_block_insertion_offset(content, selection_end);
    let normalized: Vec<String> = paragraphs
        .iter()
        .map(|paragraph| normalize_paragraph_newlines(paragraph, newline))
        .collect();
    let combined = normalized.join(&format!("{newline}{newline}"));
    insert_paragraph_at(content, offset, &combined, newline)
}

// ---------------------------------------------------------------------------
// 提案状态读写
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ProposalRow {
    pub id: String,
    pub note_id: String,
    pub knowledge_point_id: String,
    pub selection_start: i64,
    pub selection_end: i64,
    pub selected_text: String,
    pub card_kind: String,
    pub requested_count: i64,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub base_content_hash: String,
    pub base_updated_at: String,
    pub candidates_json: String,
    pub status: String,
    pub applied_content_hash: Option<String>,
    pub applied_candidates_json: Option<String>,
    pub result_json: Option<String>,
    pub undo_json: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub decided_at: Option<String>,
}

pub struct PendingProposalInsert<'a> {
    pub note_id: &'a str,
    pub knowledge_point_id: &'a str,
    pub selection_start: i64,
    pub selection_end: i64,
    pub selected_text: &'a str,
    pub card_kind: &'a str,
    pub requested_count: i64,
    pub provider_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub base_content_hash: &'a str,
    pub base_updated_at: &'a str,
    pub candidates_json: &'a str,
}

pub fn serialize_candidates_document(
    candidates: &[ValidatedCandidate],
    diagnostics: &[CardDiagnostic],
) -> Result<String, String> {
    let records: Vec<AiCardCandidateRecord> =
        candidates.iter().map(ValidatedCandidate::to_record).collect();
    let document = AiCardCandidatesDocument::new(records, diagnostics.to_vec());
    serde_json::to_string(&document)
        .map_err(|_| "AI_CARD_PROPOSAL_STATE: 制卡提案数据序列化失败".to_string())
}

pub fn parse_candidates_document(raw: &str) -> Result<AiCardCandidatesDocument, String> {
    if let Ok(document) = serde_json::from_str::<AiCardCandidatesDocument>(raw) {
        return Ok(document);
    }
    if let Ok(candidates) = serde_json::from_str::<Vec<AiCardCandidateRecord>>(raw) {
        return Ok(AiCardCandidatesDocument::new(candidates, Vec::new()));
    }
    Err("AI_CARD_PROPOSAL_STATE: 制卡提案数据损坏".into())
}

pub fn insert_pending_proposal(
    conn: &Connection,
    input: PendingProposalInsert<'_>,
    now: DateTime<Utc>,
) -> Result<String, String> {
    let id = Uuid::new_v4().to_string();
    let now_text = format_utc(now);
    conn.execute(
        "INSERT INTO ai_card_proposals (
            id, note_id, knowledge_point_id, selection_start, selection_end, selected_text,
            card_kind, requested_count, provider_id, model, base_content_hash, base_updated_at,
            candidates_json, status, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 'pending', ?14, ?14)",
        params![
            id,
            input.note_id,
            input.knowledge_point_id,
            input.selection_start,
            input.selection_end,
            input.selected_text,
            input.card_kind,
            input.requested_count,
            input.provider_id,
            input.model,
            input.base_content_hash,
            input.base_updated_at,
            input.candidates_json,
            now_text,
        ],
    )
    .map_err(|e| db_error("写入制卡提案", e))?;
    Ok(id)
}

pub fn get_proposal_row(conn: &Connection, proposal_id: &str) -> Result<Option<ProposalRow>, String> {
    conn.query_row(
        "SELECT id, note_id, knowledge_point_id, selection_start, selection_end, selected_text,
                card_kind, requested_count, provider_id, model, base_content_hash, base_updated_at,
                candidates_json, status, applied_content_hash, applied_candidates_json,
                result_json, undo_json, error_message, created_at, updated_at, decided_at
         FROM ai_card_proposals WHERE id = ?1",
        [proposal_id],
        |row| {
            Ok(ProposalRow {
                id: row.get(0)?,
                note_id: row.get(1)?,
                knowledge_point_id: row.get(2)?,
                selection_start: row.get(3)?,
                selection_end: row.get(4)?,
                selected_text: row.get(5)?,
                card_kind: row.get(6)?,
                requested_count: row.get(7)?,
                provider_id: row.get(8)?,
                model: row.get(9)?,
                base_content_hash: row.get(10)?,
                base_updated_at: row.get(11)?,
                candidates_json: row.get(12)?,
                status: row.get(13)?,
                applied_content_hash: row.get(14)?,
                applied_candidates_json: row.get(15)?,
                result_json: row.get(16)?,
                undo_json: row.get(17)?,
                error_message: row.get(18)?,
                created_at: row.get(19)?,
                updated_at: row.get(20)?,
                decided_at: row.get(21)?,
            })
        },
    )
    .optional()
    .map_err(|e| db_error("读取制卡提案", e))
}

/// 惰性过期单条 pending 提案（超过 24 小时）
pub fn expire_proposal_if_stale(
    conn: &Connection,
    row: &ProposalRow,
    now: DateTime<Utc>,
) -> Result<bool, String> {
    if row.status != "pending" {
        return Ok(false);
    }
    let expired = parse_utc(&row.created_at)
        .map(|created| now - created > Duration::hours(PROPOSAL_PENDING_TTL_HOURS))
        .unwrap_or(false);
    if !expired {
        return Ok(false);
    }
    let now_text = format_utc(now);
    let updated = conn
        .execute(
            "UPDATE ai_card_proposals
             SET status = 'expired', updated_at = ?1, decided_at = COALESCE(decided_at, ?1)
             WHERE id = ?2 AND status = 'pending'",
            params![now_text, row.id],
        )
        .map_err(|e| db_error("过期制卡提案", e))?;
    Ok(updated > 0)
}

pub fn proposal_view_from_row(row: &ProposalRow) -> Result<AiCardProposalView, String> {
    let document = parse_candidates_document(&row.candidates_json)?;
    Ok(AiCardProposalView {
        id: row.id.clone(),
        note_id: row.note_id.clone(),
        selection_start: row.selection_start,
        selection_end: row.selection_end,
        selected_text: row.selected_text.clone(),
        card_kind: row.card_kind.clone(),
        requested_count: row.requested_count,
        base_content_hash: row.base_content_hash.clone(),
        status: row.status.clone(),
        candidates: document
            .candidates
            .iter()
            .map(AiCardCandidateRecord::to_view)
            .collect(),
        diagnostics: document.diagnostics,
        error_message: row.error_message.clone(),
        created_at: row.created_at.clone(),
        decided_at: row.decided_at.clone(),
    })
}

/// 将创建时间超过 24 小时的 `pending` 提案置为 `expired`，返回更新条数。
pub fn expire_stale_pending_proposals(
    conn: &Connection,
    now: DateTime<Utc>,
) -> Result<i64, String> {
    let pending: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, created_at FROM ai_card_proposals WHERE status = 'pending'")
            .map_err(|e| db_error("读取待清理制卡提案", e))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| db_error("读取待清理制卡提案", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error("读取待清理制卡提案", e))?
    };

    let now_text = format_utc(now);
    let mut updated = 0_i64;
    for (id, created_at) in pending {
        let expired = parse_utc(&created_at)
            .map(|created| now - created > Duration::hours(PROPOSAL_PENDING_TTL_HOURS))
            .unwrap_or(false);
        if !expired {
            continue;
        }
        updated += conn
            .execute(
                "UPDATE ai_card_proposals
                 SET status = 'expired', updated_at = ?1, decided_at = COALESCE(decided_at, ?1)
                 WHERE id = ?2 AND status = 'pending'",
                params![now_text, id],
            )
            .map_err(|e| db_error("清理过期制卡提案", e))? as i64;
    }
    Ok(updated)
}

/// 供集成测试与后续应用流程使用的摘要类型别名
pub type InsertionSyncSummary = ReviewSyncSummary;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SELECTED: &str =
        "事务隔离级别包括读未提交、读已提交、可重复读和串行化。\nTCP 是面向连接的协议。";
    const SELECTED_FOR_CARDS: &str = "数据库索引加速查询。事务保证一致性。";

    fn basic_candidate(front: &str, back: &str, evidence: &str) -> ValidatedCandidate {
        build_basic_candidate(front, back, evidence, SELECTED).expect("构造问答候选失败")
    }

    fn cloze_candidate(text: &str, evidence: &str) -> ValidatedCandidate {
        build_cloze_candidate(text, evidence, SELECTED).expect("构造挖空候选失败")
    }

    fn unit_end(content: &str, byte_end: usize) -> usize {
        utf16_len(&content[..byte_end])
    }

    #[test]
    fn model_json_parsing_candidates_truncation_and_format_errors() {
        let raw = json!({
            "cards": [
                {"type": "basic", "front": "隔离级别有哪些？", "back": "读已提交、可重复读、串行化", "evidence": "读未提交、读已提交、可重复读和串行化"},
                {"type": "cloze", "text": "TCP 是{{c1::面向连接}}的协议。", "evidence": "TCP 是面向连接的协议"},
                {"type": "basic", "front": "", "back": "无效", "evidence": "无效"},
                {"type": "unknown", "front": "x", "back": "y", "evidence": "x"}
            ]
        })
        .to_string();
        let (candidates, diagnostics) =
            parse_model_response_candidates(&raw, SELECTED, 2).expect("解析模型响应失败");
        // 请求 2 张时截断到前 2 张；候选均有效
        assert_eq!(candidates.len(), 2);
        assert!(diagnostics.iter().any(|d| d.code == "AI_CARD_TRUNCATED"));
        assert_eq!(candidates[0].kind, "basic");
        assert_eq!(candidates[0].front.as_deref(), Some("隔离级别有哪些？"));
        assert_eq!(candidates[0].front_md, "隔离级别有哪些？");
        assert_eq!(candidates[0].back_md, "读已提交、可重复读、串行化");
        assert!(candidates[0].evidence_verified);
        assert_eq!(candidates[1].kind, "cloze");
        assert_eq!(candidates[1].cloze_index, 1);
        assert_eq!(candidates[1].front_md, "TCP 是[…]的协议。");
        assert_eq!(candidates[1].back_md, "TCP 是**面向连接**的协议。");

        // 请求 4 张时丢弃 2 张无效候选并附诊断
        let (candidates, diagnostics) =
            parse_model_response_candidates(&raw, SELECTED, 4).expect("解析模型响应失败");
        assert_eq!(candidates.len(), 2);
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.code == "AI_CARD_CANDIDATE_DROPPED")
                .count(),
            2
        );

        for invalid in [
            "not json",
            "```json\n{\"cards\":[]}\n```",
            "{\"cards\": []}",
            "{}",
            "[]",
            "{\"cards\": [{\"type\":\"basic\",\"front\":\"\",\"back\":\"x\",\"evidence\":\"x\"}]}",
        ] {
            let error = parse_model_response_candidates(invalid, SELECTED, 3)
                .unwrap_err();
            assert_eq!(error, AI_CARD_FORMAT_INVALID_MESSAGE, "输入：{invalid}");
        }
        // 错误信息不包含模型原文
        let error = parse_model_response_candidates("SECRET_RAW_RESPONSE", SELECTED, 3).unwrap_err();
        assert!(!error.contains("SECRET_RAW_RESPONSE"));
    }

    #[test]
    fn candidate_sanitization_and_canonical_paragraph_build() {
        // 问答：:: -> ：：，#card 转义，换行折叠
        let candidate = basic_candidate(
            "  C++ 中\nstd::vector 是什么？  ",
            "第一行\n  第二行 #card 结束",
            "读已提交、可重复读",
        );
        assert_eq!(candidate.front.as_deref(), Some("C++ 中 std：：vector 是什么？"));
        assert_eq!(candidate.back.as_deref(), Some("第一行 第二行 \\#card 结束"));
        assert_eq!(
            candidate.paragraph,
            "C++ 中 std：：vector 是什么？ :: 第一行 第二行 \\#card 结束 #card"
        );
        assert_eq!(candidate.front_md, "C++ 中 std：：vector 是什么？");
        assert_eq!(candidate.back_md, "第一行 第二行 \\#card 结束");
        assert!(candidate.evidence_verified);

        // 挖空：合法标记
        let cloze = cloze_candidate(
            "  TCP 是 {{c1::面向连接}} 的协议。  ",
            "TCP 是面向连接的协议",
        );
        assert_eq!(cloze.text.as_deref(), Some("TCP 是 {{c1::面向连接}} 的协议。"));
        assert_eq!(cloze.paragraph, "TCP 是 {{c1::面向连接}} 的协议。 #card/cloze");
        assert_eq!(cloze.front_md, "TCP 是 […] 的协议。");
        assert_eq!(cloze.back_md, "TCP 是 **面向连接** 的协议。");

        // 挖空拒绝条件
        assert!(build_cloze_candidate("没有标记", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("{{c1::A}} {{c1::B}}", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("{{c2::A}}", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("{{c1::A}}\n\n第二段", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("```\n{{c1::A}}\n```", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("{{c1::A}} #card", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("{{c1::}}", "x", SELECTED).is_err());
        // 非普通段落（列表 / 标题）无法解析为卡片
        assert!(build_cloze_candidate("- {{c1::A}}", "x", SELECTED).is_err());
        assert!(build_cloze_candidate("# 标题 {{c1::A}}", "x", SELECTED).is_err());
    }

    #[test]
    fn evidence_verification_normalizes_whitespace() {
        assert_eq!(normalize_evidence_whitespace("  读已提交、\n\t可重复读  "), "读已提交、 可重复读");
        assert!(verify_evidence("TCP\t是面向连接的协议", SELECTED));
        assert!(!verify_evidence("TCP 是面向连接 的协议", SELECTED));
        assert!(!verify_evidence("不存在的依据", SELECTED));
        assert!(!verify_evidence("   ", SELECTED));
        let unverified = basic_candidate("问题", "答案", "不在原文中");
        assert!(!unverified.evidence_verified);
        assert!(!unverified.selectable_default);
        assert!(unverified
            .diagnostics
            .iter()
            .any(|d| d.code == "AI_CARD_EVIDENCE_UNVERIFIED"));
    }

    #[test]
    fn duplicate_detection_marks_existing_and_same_batch_candidates() {
        let selected = SELECTED_FOR_CARDS;
        let first =
            build_basic_candidate("什么是索引？", "加速查询", "数据库索引加速查询", selected)
                .unwrap();
        let second =
            build_basic_candidate("什么是索引？", "加速查询", "数据库索引加速查询", selected)
                .unwrap();
        let mut third =
            build_basic_candidate("索引干什么？", "加速查询", "数据库索引加速查询", selected)
                .unwrap();
        third.index = 2;
        let existing = vec![ActiveCardRef {
            id: "card-existing".into(),
            front_md: "什么是索引？".into(),
            front_hash: first.front_hash.clone(),
        }];
        let mut candidates = vec![first, second, third];
        for (index, candidate) in candidates.iter_mut().enumerate() {
            candidate.index = index;
        }
        annotate_duplicates(&mut candidates, &existing);
        assert_eq!(candidates[0].duplicate_of_card_id.as_deref(), Some("card-existing"));
        assert_eq!(candidates[0].duplicate_of_front_md.as_deref(), Some("什么是索引？"));
        assert!(!candidates[0].selectable_default);
        assert_eq!(candidates[1].duplicate_of_card_id.as_deref(), Some("card-existing"));
        assert_eq!(candidates[1].duplicate_of_index, Some(0));
        assert!(!candidates[1].selectable_default);
        assert_eq!(candidates[2].duplicate_of_card_id, None);
        assert_eq!(candidates[2].duplicate_of_index, None);
        assert!(candidates[2].selectable_default);

        // 重复候选仍可由用户主动选择（selectable_default 只影响默认勾选）
        let mut records: Vec<_> = candidates.iter().map(ValidatedCandidate::to_record).collect();
        records[0].view.index = 0;
        assert_eq!(records[0].view.duplicate_of_card_id.as_deref(), Some("card-existing"));
    }

    #[test]
    fn insertion_rules_match_selection_card_parity_cases() {
        // 中文段落末尾插入
        let content = "事务隔离级别包括读未提交、读已提交、可重复读和串行化。";
        let selected = "可重复读和串行化";
        let start = content.find(selected).unwrap();
        let end = start + selected.len();
        let candidate = build_basic_candidate(
            "事务隔离级别中哪些能避免幻读？",
            selected,
            selected,
            &content[start..end],
        )
        .unwrap();
        let updated = build_insertion_content(content, unit_end(content, end), &[candidate.paragraph]);
        assert_eq!(
            updated,
            format!("{content}\n\n事务隔离级别中哪些能避免幻读？ :: 可重复读和串行化 #card")
        );
        assert!(updated.starts_with(content));

        // 段落中间挖空：原段落保持不变，副本插入在原段落之后
        let content = "第一段\n\nTCP 是面向连接的、可靠的传输层协议。\n\n最后一段";
        let selected = "面向连接";
        let start = content.find(selected).unwrap();
        let end = start + selected.len();
        let cloze = build_cloze_candidate(
            "TCP 是 {{c1::面向连接}} 的、可靠的传输层协议。",
            "TCP 是面向连接的、可靠的传输层协议",
            selected,
        )
        .unwrap();
        let updated = build_insertion_content(content, unit_end(content, end), &[cloze.paragraph]);
        assert_eq!(
            updated,
            "第一段\n\nTCP 是面向连接的、可靠的传输层协议。\n\n\
TCP 是 {{c1::面向连接}} 的、可靠的传输层协议。 #card/cloze\n\n最后一段"
        );
        assert!(updated.starts_with(&content[..content.find("最后一段").unwrap()]));

        // 混合换行：中文段落与 CRLF 保留
        let content = "第一段中文\r\n第二段中文\n第三段结尾";
        let selected = "第二段中文\n第三段结尾";
        let start = content.find(selected).unwrap();
        let end = start + selected.len();
        let basic = build_basic_candidate("后两段写了什么？", selected, selected, &content[start..end]).unwrap();
        let updated = build_insertion_content(content, unit_end(content, end), std::slice::from_ref(&basic.paragraph));
        assert_eq!(updated, format!("{content}\r\n\r\n{}", basic.paragraph));
        assert!(updated.starts_with(content));

        let cloze = build_cloze_candidate(
            "第一段中文\r\n{{c1::第二段}}中文\n第三段结尾",
            "第二段中文\n第三段结尾",
            "第二段",
        )
        .unwrap();
        // 挖空文本含段落内换行，插入后按正文换行风格统一为 CRLF
        let insertion_end = content.find("第二段").unwrap() + "第二段".len();
        let updated = build_insertion_content(content, unit_end(content, insertion_end), &[cloze.paragraph]);
        let expected_paragraph = "第一段中文\r\n{{c1::第二段}}中文\r\n第三段结尾 #card/cloze";
        assert!(updated.contains(expected_paragraph));
        assert!(!updated
            .contains("第一段中文\r\n{{c1::第二段}}中文\n第三段结尾"));
        assert!(updated.starts_with(content));

        // 代码块内选区：卡片插在围栏之后，不破坏代码块
        let content = ["# 示例", "", "```ts", "const a = 1", "const b = 2", "```", "结尾"].join("\n");
        let selected = "const a = 1\nconst b = 2";
        let start = content.find(selected).unwrap();
        let end = start + selected.len();
        let candidate = build_basic_candidate("问题", selected, selected, selected).unwrap();
        let updated = build_insertion_content(&content, unit_end(&content, end), &[candidate.paragraph]);
        assert_eq!(
            updated,
            format!(
                "{}\n\n问题 :: const a = 1 const b = 2 #card\n\n结尾",
                &content[..content.find("结尾").unwrap() - 1]
            )
        );
        assert!(updated.contains("```ts\nconst a = 1\nconst b = 2\n```\n\n问题"));
        assert!(updated.ends_with("\n结尾"));

        // 已有制卡标记：保留原卡，规避 :: / #card / {{ 冲突
        let existing_card = "事务隔离 :: 读已提交 #card";
        let answer_start = existing_card.find("读已提交").unwrap();
        let answer_end = answer_start + "读已提交".len();
        let candidate = build_basic_candidate("问题", "读已提交", "读已提交", "读已提交").unwrap();
        let updated = build_insertion_content(existing_card, unit_end(existing_card, answer_end), &[candidate.paragraph]);
        assert_eq!(
            updated,
            "事务隔离 :: 读已提交 #card\n\n问题 :: 读已提交 #card"
        );
        let full = build_basic_candidate(
            "问题",
            existing_card,
            existing_card,
            existing_card,
        )
        .unwrap();
        assert_eq!(
            full.paragraph,
            "问题 :: 事务隔离 :: 读已提交 \\#card #card"
        );
        // 清标规则：仅 front 中的 :: 替换为全角，答案中的 :: 保留（与 TS 完全一致）
        let problem_front = build_basic_candidate(
            "C++ 中 std::vector 是什么？",
            "std::vector",
            "std::vector",
            "std::vector",
        )
        .unwrap();
        assert_eq!(problem_front.front.as_deref(), Some("C++ 中 std：：vector 是什么？"));
        assert_eq!(
            problem_front.paragraph,
            "C++ 中 std：：vector 是什么？ :: std::vector #card"
        );

        // 混合换行选区折叠为单段答案
        let content = "说明\n旧标签 #card\n结束";
        let selected = "旧标签 #card\n结束";
        let start = content.find(selected).unwrap();
        let end = start + selected.len();
        let candidate = build_basic_candidate("选了什么？", selected, selected, selected).unwrap();
        assert_eq!(candidate.paragraph, "选了什么？ :: 旧标签 \\#card 结束 #card");
        let updated = build_insertion_content(content, unit_end(content, end), &[candidate.paragraph]);
        assert!(updated.starts_with(content));
    }

    #[test]
    fn insertion_at_document_start_end_and_lists() {
        // 文首选区
        let content = "第一段\n\n第二段";
        let candidate = build_basic_candidate("问题", "第一段", "第一段", "第一段").unwrap();
        let updated = build_insertion_content(content, utf16_len("第一段"), &[candidate.paragraph]);
        assert_eq!(updated, "第一段\n\n问题 :: 第一段 #card\n\n第二段");

        // 文末选区
        let candidate = build_basic_candidate("问题", "第二段", "第二段", "第二段").unwrap();
        let updated = build_insertion_content(content, utf16_len("第一段\n\n第二段"), &[candidate.paragraph]);
        assert_eq!(updated, "第一段\n\n第二段\n\n问题 :: 第二段 #card");

        // 列表块插入到整个列表之后
        let content = "- 第一项\n- 第二项\n\n后续段落";
        let candidate = build_basic_candidate("问题", "第二项", "第二项", "第二项").unwrap();
        let end = content.find("第二项").unwrap() + "第二项".len();
        let updated = build_insertion_content(content, unit_end(content, end), &[candidate.paragraph]);
        assert_eq!(
            updated,
            "- 第一项\n- 第二项\n\n问题 :: 第二项 #card\n\n后续段落"
        );

        // 多段插入按顺序空行分隔
        let p1 = basic_candidate("问题一", "第一段", "第一段").paragraph;
        let p2 = basic_candidate("问题二", "第二段", "第二段").paragraph;
        let updated = build_insertion_content("第一段\n\n第二段", utf16_len("第一段"), &[p1, p2]);
        assert_eq!(
            updated,
            "第一段\n\n问题一 :: 第一段 #card\n\n问题二 :: 第二段 #card\n\n第二段"
        );

        // 空内容 / 文末无换行
        let p = basic_candidate("问题", "第一段", "第一段").paragraph;
        assert_eq!(build_insertion_content("", 0, &[p.clone()]), p);
        assert_eq!(
            build_insertion_content("已有内容", utf16_len("已有内容"), &[p]),
            "已有内容\n\n问题 :: 第一段 #card"
        );
    }

    #[test]
    fn insertion_helpers_handle_utf16_offsets() {
        let content = "😀 第一段\n\n第二段";
        let emoji_units = 2;
        assert_eq!(utf16_len("😀"), emoji_units);
        assert_eq!(utf16_slice(content, 0, 2), "😀");
        let candidate = build_basic_candidate("问题", "第一段", "第一段", "第一段").unwrap();
        let end = utf16_len("😀 第一段");
        let updated = build_insertion_content(content, end, &[candidate.paragraph]);
        assert_eq!(updated, "😀 第一段\n\n问题 :: 第一段 #card\n\n第二段");
    }

    #[test]
    fn proposal_state_read_write_and_candidate_document_roundtrip() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        crate::rag::settings::ensure_defaults(&conn).expect("补齐默认设置失败");
        let report = crate::test_support::seed_standard_fixture(&conn).expect("写入夹具失败");
        assert!(report.ai_card_proposals_table_exists);

        let candidates = vec![basic_candidate(
            "隔离级别有哪些？",
            "读已提交",
            "读已提交",
        )];
        let json = serialize_candidates_document(&candidates, &[]).expect("序列化候选失败");
        let now = chrono::Utc::now();
        let note_id = crate::test_support::FIXTURE_NOTE_A;
        let note = crate::commands::note::find_active_note(&conn, note_id)
            .unwrap()
            .expect("夹具笔记应存在");
        let proposal_id = insert_pending_proposal(
            &conn,
            PendingProposalInsert {
                note_id,
                knowledge_point_id: &note.knowledge_point_id,
                selection_start: 0,
                selection_end: 2,
                selected_text: "链表",
                card_kind: "basic",
                requested_count: 1,
                provider_id: Some("fx-provider"),
                model: Some("model-x"),
                base_content_hash: &crate::review::history::compute_content_hash(&note.content),
                base_updated_at: &note.updated_at,
                candidates_json: &json,
            },
            now,
        )
        .expect("写入提案失败");

        let row = get_proposal_row(&conn, &proposal_id)
            .expect("读取提案失败")
            .expect("提案应存在");
        assert_eq!(row.status, "pending");
        assert_eq!(row.note_id, note_id);
        assert_eq!(row.selected_text, "链表");
        let view = proposal_view_from_row(&row).expect("构建提案视图失败");
        assert_eq!(view.candidates.len(), 1);
        assert_eq!(view.candidates[0].index, 0);
        assert_eq!(view.candidates[0].front.as_deref(), Some("隔离级别有哪些？"));
        assert_eq!(view.status, "pending");

        // 状态写回：rejected
        conn.execute(
            "UPDATE ai_card_proposals SET status = 'rejected', decided_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![format_utc(now), &proposal_id],
        )
        .unwrap();
        let row = get_proposal_row(&conn, &proposal_id).unwrap().unwrap();
        assert_eq!(row.status, "rejected");

        // 过期清理仅影响超过 24 小时的 pending
        let stale_id = insert_pending_proposal(
            &conn,
            PendingProposalInsert {
                note_id,
                knowledge_point_id: &note.knowledge_point_id,
                selection_start: 0,
                selection_end: 2,
                selected_text: "链表",
                card_kind: "basic",
                requested_count: 1,
                provider_id: None,
                model: None,
                base_content_hash: "hash",
                base_updated_at: "2026-01-01T00:00:00Z",
                candidates_json: &json,
            },
            now - Duration::hours(25),
        )
        .unwrap();
        let expired = expire_stale_pending_proposals(&conn, now).unwrap();
        assert_eq!(expired, 1);
        let stale = get_proposal_row(&conn, &stale_id).unwrap().unwrap();
        assert_eq!(stale.status, "expired");
        assert!(stale.decided_at.is_some());
        assert!(get_proposal_row(&conn, "missing").unwrap().is_none());
    }
}
