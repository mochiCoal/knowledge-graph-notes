use std::time::{Duration, Instant};

use crate::models::review::CardKind;

use super::markdown::*;

fn diagnostic_codes(result: &MarkdownParseResult) -> Vec<&str> {
    result
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

#[test]
fn images_and_tex_are_opaque_in_card_syntax() {
    let basic = parse_note_cards(r"![图::示](attachments/a.png) $x::y$ :: $$\frac{1}{x^{2}}$$ #card");
    assert!(basic.diagnostics.is_empty());
    assert_eq!(basic.cards[0].front_md, r"![图::示](attachments/a.png) $x::y$");
    assert_eq!(basic.cards[0].back_md, r"$$\frac{1}{x^{2}}$$");

    let cloze = parse_note_cards(r"看图 ![示意](attachments/b.jpg) {{c1::$\frac{a}{b^{2}} + \text{x::y}$::分式}} #card/cloze");
    assert!(cloze.diagnostics.is_empty(), "{:?}", cloze.diagnostics);
    assert_eq!(cloze.cards[0].front_md, "看图 ![示意](attachments/b.jpg) [提示：分式]");
    assert_eq!(cloze.cards[0].back_md, r"看图 ![示意](attachments/b.jpg) **$\frac{a}{b^{2}} + \text{x::y}$**");
}

#[test]
fn basic_single_line_card_and_golden_hashes() {
    let result = parse_note_cards("单链表在表头插入节点的时间复杂度是？ :: O(1) #card");
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);

    let card = &result.cards[0];
    assert_eq!(card.kind, CardKind::Basic);
    assert_eq!(card.cloze_index, 0);
    assert_eq!(card.block_index, 0);
    assert_eq!(card.heading_path, "");
    assert_eq!(card.front_md, "单链表在表头插入节点的时间复杂度是？");
    assert_eq!(card.back_md, "O(1)");
    assert_eq!(
        card.source_text,
        "单链表在表头插入节点的时间复杂度是？ :: O(1)"
    );
    assert_eq!(
        card.content_hash,
        "918af6c04105aba85cd067f144ff5864cec32903ef4f250da0b9c882f379a2d0"
    );
    assert_eq!(
        card.prefix_hash,
        "346b66ab0f7da94ca9a73cf0bed6f2d96e812c8f2ac311cb6d608de3807f8680"
    );
}

#[test]
fn basic_multiline_card_preserves_markdown_and_heading_path() {
    let content = "# 第三章\n## B+ 树\n\nB+ 树为什么适合做磁盘索引？\n非叶节点只存索引键与子指针，所有数据在叶子节点并用链表相连。\n:: 因为扇出高、树矮，范围查询可以顺序扫描叶子节点。\n#card\n";
    let result = parse_note_cards(content);
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);

    let card = &result.cards[0];
    assert_eq!(card.heading_path, "第三章 / B+ 树");
    assert_eq!(
        card.front_md,
        "B+ 树为什么适合做磁盘索引？\n非叶节点只存索引键与子指针，所有数据在叶子节点并用链表相连。"
    );
    assert_eq!(
        card.back_md,
        "因为扇出高、树矮，范围查询可以顺序扫描叶子节点。"
    );
    assert!(!card.source_text.contains("#card"));
    assert!(!card.source_text.contains('\r'));
}

#[test]
fn inline_code_exempts_separator_and_tags() {
    let no_tag = parse_note_cards("`#card`");
    assert!(no_tag.cards.is_empty());
    assert!(no_tag.diagnostics.is_empty());

    let no_real_tag = parse_note_cards("问题 :: 答案 `#card`");
    assert!(no_real_tag.cards.is_empty());
    assert!(no_real_tag.diagnostics.is_empty());

    let code_tag_before_real = parse_note_cards("问题 :: 答案 `#card` #card");
    assert!(code_tag_before_real.diagnostics.is_empty());
    assert_eq!(code_tag_before_real.cards.len(), 1);
    assert_eq!(code_tag_before_real.cards[0].front_md, "问题");
    assert_eq!(code_tag_before_real.cards[0].back_md, "答案 `#card`");

    let code_unknown_subtag = parse_note_cards("问题 :: 答案 `#card/both` #card");
    assert!(code_unknown_subtag.diagnostics.is_empty());
    assert_eq!(code_unknown_subtag.cards.len(), 1);
    assert_eq!(code_unknown_subtag.cards[0].back_md, "答案 `#card/both`");

    let separator_in_code = parse_note_cards("在 Rust 中 `a::b` 表示什么？ :: 表示路径分隔 #card");
    assert!(separator_in_code.diagnostics.is_empty());
    assert_eq!(separator_in_code.cards.len(), 1);
    assert_eq!(
        separator_in_code.cards[0].front_md,
        "在 Rust 中 `a::b` 表示什么？"
    );
    assert_eq!(separator_in_code.cards[0].back_md, "表示路径分隔");
}

#[test]
fn basic_preserves_bold_code_links_and_chinese_punctuation() {
    let result = parse_note_cards(
        "**加粗**、`inline_code`、[链接](https://example.com)，中文标点！ :: 答案保留 **粗体**、`代码` 与 [链接](https://example.com)。 #card",
    );
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);
    assert_eq!(
        result.cards[0].front_md,
        "**加粗**、`inline_code`、[链接](https://example.com)，中文标点！"
    );
    assert_eq!(
        result.cards[0].back_md,
        "答案保留 **粗体**、`代码` 与 [链接](https://example.com)。"
    );
}

#[test]
fn non_paragraph_containers_never_produce_cards() {
    let content = r#"# 标题里的问题 :: 答案 #card

> 引用问题 :: 答案 #card

- 列表问题 :: 答案 #card

- 列表项一

  列表段落问题 :: 答案 #card

```md
代码问题 :: 答案 #card
```

    缩进代码问题 :: 答案 #card

| 问题 | 答案 |
| --- | --- |
| 表格问题 :: 答案 #card | x |
"#;
    let result = parse_note_cards(content);
    assert!(result.cards.is_empty(), "cards: {:?}", result.cards);
    assert!(
        result.diagnostics.is_empty(),
        "diagnostics: {:?}",
        result.diagnostics
    );
}

#[test]
fn non_tail_card_tag_warns_and_skips_block() {
    let result = parse_note_cards("第一行普通文字\n\n问题 #card 后面还有文字 :: 答案");
    assert!(result.cards.is_empty());
    assert_eq!(result.diagnostics.len(), 1);
    let diagnostic = &result.diagnostics[0];
    assert_eq!(diagnostic.code, CARD_TAG_NOT_AT_END);
    assert_eq!(diagnostic.severity, "warning");
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.column, 4);
    assert!(diagnostic.message.contains("段落末尾"));

    let multiple_tags = parse_note_cards("问题 #card :: 答案 #card");
    assert!(multiple_tags.cards.is_empty());
    assert_eq!(diagnostic_codes(&multiple_tags), vec![CARD_TAG_NOT_AT_END]);
}

#[test]
fn unknown_subtag_errors_with_position() {
    let result = parse_note_cards("普通段落\n\n问题 :: 答案 #card/both");
    assert!(result.cards.is_empty());
    assert_eq!(result.diagnostics.len(), 1);
    let diagnostic = &result.diagnostics[0];
    assert_eq!(diagnostic.code, CARD_UNKNOWN_SUBTAG);
    assert_eq!(diagnostic.severity, "error");
    assert_eq!(diagnostic.line, 3);
    assert_eq!(diagnostic.column, 10);
    assert!(diagnostic.message.contains("#card/both"));
}

#[test]
fn basic_card_diagnostics_cover_separator_and_empty_sides() {
    let missing = parse_note_cards("没有分隔符 #card");
    assert!(missing.cards.is_empty());
    assert_eq!(diagnostic_codes(&missing), vec![CARD_MISSING_SEPARATOR]);
    assert_eq!(missing.diagnostics[0].severity, "error");
    assert_eq!(missing.diagnostics[0].line, 1);
    assert_eq!(missing.diagnostics[0].column, 1);

    let empty_front = parse_note_cards(":: 只有背面 #card");
    assert!(empty_front.cards.is_empty());
    assert_eq!(diagnostic_codes(&empty_front), vec![CARD_EMPTY_FRONT]);
    assert_eq!(empty_front.diagnostics[0].severity, "error");

    let empty_back = parse_note_cards("只有正面 :: #card");
    assert!(empty_back.cards.is_empty());
    assert_eq!(diagnostic_codes(&empty_back), vec![CARD_EMPTY_BACK]);
    assert_eq!(empty_back.diagnostics[0].severity, "error");

    let both_empty = parse_note_cards(":: #card");
    assert!(both_empty.cards.is_empty());
    assert_eq!(
        diagnostic_codes(&both_empty),
        vec![CARD_EMPTY_FRONT, CARD_EMPTY_BACK]
    );
}

#[test]
fn cloze_single_marker_golden_fields() {
    let result = parse_note_cards("值 {{c1::索引键和子指针}} 结束 #card/cloze");
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);

    let card = &result.cards[0];
    assert_eq!(card.kind, CardKind::Cloze);
    assert_eq!(card.cloze_index, 1);
    assert_eq!(card.block_index, 0);
    assert_eq!(card.front_md, "值 […] 结束");
    assert_eq!(card.back_md, "值 **索引键和子指针** 结束");
    assert_eq!(card.source_text, "值 {{c1::索引键和子指针}} 结束");
    assert_eq!(card.prefix_hash.len(), 64);
    assert_eq!(card.content_hash.len(), 64);
}

#[test]
fn cloze_siblings_render_and_sort_with_golden_hashes() {
    let result =
        parse_note_cards("TCP 是 {{c1::面向连接}}的、{{c2::可靠的}}传输层协议。 #card/cloze");
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 2);

    let c1 = &result.cards[0];
    assert_eq!(c1.cloze_index, 1);
    assert_eq!(c1.front_md, "TCP 是 […]的、可靠的传输层协议。");
    assert_eq!(c1.back_md, "TCP 是 **面向连接**的、可靠的传输层协议。");
    assert_eq!(
        c1.content_hash,
        "6acd8cd9f7daed77ef7129769ba9b8a02f3c4bc0b4b0b9e10da7aa1e05a19986"
    );
    assert_eq!(
        c1.prefix_hash,
        "38dbc022f69010cf2134817ba871f0d1db6abead5277e53778b8702a8eff5f98"
    );

    let c2 = &result.cards[1];
    assert_eq!(c2.cloze_index, 2);
    assert_eq!(c2.block_index, 0);
    assert_eq!(c2.front_md, "TCP 是 面向连接的、[…]传输层协议。");
    assert_eq!(c2.back_md, "TCP 是 面向连接的、**可靠的**传输层协议。");
    assert_eq!(c1.source_text, c2.source_text);
    assert_eq!(c1.block_index, c2.block_index);
    assert_ne!(c1.content_hash, c2.content_hash);
    assert_ne!(c1.prefix_hash, c2.prefix_hash);
}

#[test]
fn cloze_same_index_multiple_occurrences_merge_into_one_card() {
    let result = parse_note_cards("{{c1::甲}} 与 {{c1::乙}} #card/cloze");
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);
    let card = &result.cards[0];
    assert_eq!(card.cloze_index, 1);
    assert_eq!(card.front_md, "[…] 与 […]");
    assert_eq!(card.back_md, "**甲** 与 **乙**");
}

#[test]
fn cloze_hint_display() {
    let result = parse_note_cards("查找复杂度是 {{c1::O(log n)::查找复杂度}}。 #card/cloze");
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.cards.len(), 1);
    assert_eq!(
        result.cards[0].front_md,
        "查找复杂度是 [提示：查找复杂度]。"
    );
    assert_eq!(result.cards[0].back_md, "查找复杂度是 **O(log n)**。");

    let no_hint = parse_note_cards("答案 {{c1::值::   }} 结束 #card/cloze");
    assert!(no_hint.diagnostics.is_empty());
    assert_eq!(no_hint.cards[0].front_md, "答案 […] 结束");
}

#[test]
fn cloze_invalid_index_skips_only_bad_occurrence() {
    let result = parse_note_cards(
        "第一行\n值 {{c0::x}}、{{c100::y}}、{{cx::z}} 与 {{c1::合法}}。 #card/cloze",
    );
    assert_eq!(result.cards.len(), 1);
    assert_eq!(result.cards[0].cloze_index, 1);
    assert!(result.cards[0].front_md.contains("[…]"));
    assert!(result.cards[0].front_md.contains("{{c0::x}}"));
    assert!(result.cards[0].back_md.contains("**合法**"));

    assert_eq!(result.diagnostics.len(), 3);
    for diagnostic in &result.diagnostics {
        assert_eq!(diagnostic.code, CLOZE_INVALID_INDEX);
        assert_eq!(diagnostic.severity, "warning");
        assert_eq!(diagnostic.line, 2);
    }
    assert_eq!(result.diagnostics[0].column, 3);
}

#[test]
fn cloze_empty_answer_warns_and_keeps_other_valid_cards() {
    let result = parse_note_cards("{{c1::   }} 与 {{c2::有效}} #card/cloze");
    assert_eq!(result.cards.len(), 1);
    assert_eq!(result.cards[0].cloze_index, 2);
    assert_eq!(result.cards[0].front_md, "{{c1::   }} 与 […]");
    assert_eq!(result.cards[0].back_md, "{{c1::   }} 与 **有效**");

    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, CLOZE_EMPTY);
    assert_eq!(result.diagnostics[0].severity, "warning");
}

#[test]
fn cloze_unclosed_and_nested_markers_warn_without_panicking() {
    let unclosed = parse_note_cards("前文 {{c1::未闭合 #card/cloze");
    assert!(unclosed.cards.is_empty());
    assert!(diagnostic_codes(&unclosed).contains(&CLOZE_UNCLOSED));
    assert!(diagnostic_codes(&unclosed).contains(&CLOZE_NO_MARKER));
    let unclosed_diag = unclosed
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == CLOZE_UNCLOSED)
        .unwrap();
    assert_eq!(unclosed_diag.severity, "warning");
    assert_eq!(unclosed_diag.line, 1);
    assert_eq!(unclosed_diag.column, 4);

    let nested = parse_note_cards("{{c1::外层 {{c2::内层}}}} #card/cloze");
    assert!(nested.cards.is_empty());
    assert!(diagnostic_codes(&nested).contains(&CLOZE_UNCLOSED));
    assert!(diagnostic_codes(&nested).contains(&CLOZE_NO_MARKER));

    let no_marker = parse_note_cards("没有任何挖空标记 #card/cloze");
    assert!(no_marker.cards.is_empty());
    assert_eq!(diagnostic_codes(&no_marker), vec![CLOZE_NO_MARKER]);
    assert_eq!(no_marker.diagnostics[0].severity, "error");
}

#[test]
fn cloze_inline_code_markers_are_ignored() {
    let code_only = parse_note_cards("`{{c1::代码内}}` #card/cloze");
    assert!(code_only.cards.is_empty());
    assert_eq!(diagnostic_codes(&code_only), vec![CLOZE_NO_MARKER]);

    let mixed = parse_note_cards("`{{c1::代码内}}` 与 {{c2::正文}} #card/cloze");
    assert!(mixed.diagnostics.is_empty());
    assert_eq!(mixed.cards.len(), 1);
    assert_eq!(mixed.cards[0].cloze_index, 2);
    assert_eq!(mixed.cards[0].front_md, "`{{c1::代码内}}` 与 […]");
    assert_eq!(mixed.cards[0].back_md, "`{{c1::代码内}}` 与 **正文**");
}

#[test]
fn cloze_multiline_diagnostic_line_and_column_are_one_based() {
    let content = "普通段落\n\n第一行\n第二行 {{c0::坏}} 第三行\n{{c1::合法}}\n#card/cloze";
    let result = parse_note_cards(content);
    assert_eq!(result.cards.len(), 1);
    assert_eq!(result.cards[0].cloze_index, 1);
    assert_eq!(
        result.cards[0].front_md,
        "第一行\n第二行 {{c0::坏}} 第三行\n[…]"
    );
    assert_eq!(
        result.cards[0].back_md,
        "第一行\n第二行 {{c0::坏}} 第三行\n**合法**"
    );

    assert_eq!(result.diagnostics.len(), 1);
    let diagnostic = &result.diagnostics[0];
    assert_eq!(diagnostic.code, CLOZE_INVALID_INDEX);
    assert_eq!(diagnostic.line, 4);
    assert_eq!(diagnostic.column, 5);
}

#[test]
fn crlf_is_normalized_and_offsets_match_lf() {
    let lf = "# 标题\n\n问题 :: 答案 #card\n\n说明 {{c1::挖空}} #card/cloze\n";
    let crlf = lf.replace('\n', "\r\n");
    let lf_result = parse_note_cards(lf);
    let crlf_result = parse_note_cards(&crlf);
    assert_eq!(lf_result, crlf_result);
    assert!(crlf_result.diagnostics.is_empty());
    assert_eq!(crlf_result.cards.len(), 2);

    let crlf_diag = parse_note_cards("# 标题\r\n\r\n问题 #card 后面\r\n");
    assert!(crlf_diag.cards.is_empty());
    assert_eq!(crlf_diag.diagnostics.len(), 1);
    assert_eq!(crlf_diag.diagnostics[0].code, CARD_TAG_NOT_AT_END);
    assert_eq!(crlf_diag.diagnostics[0].line, 3);
    assert_eq!(crlf_diag.diagnostics[0].column, 4);
}

#[test]
fn block_index_counts_only_card_blocks_and_heading_stack_updates() {
    let content = "# 第一章\n普通段落\n问题1 :: 答案1 #card\n\n# 第二章\n## 小节\n{{c1::甲}} {{c2::乙}} #card/cloze\n\n问题2 :: 答案2 #card\n\n无效 :: #card\n\n问题3 :: 答案3 #card\n";
    let result = parse_note_cards(content);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, CARD_EMPTY_BACK);

    let blocks: Vec<i64> = result.cards.iter().map(|card| card.block_index).collect();
    assert_eq!(blocks, vec![0, 1, 1, 2, 3]);

    assert_eq!(result.cards[0].heading_path, "第一章");
    assert_eq!(result.cards[1].heading_path, "第二章 / 小节");
    assert_eq!(result.cards[1].cloze_index, 1);
    assert_eq!(result.cards[2].cloze_index, 2);
    assert_eq!(result.cards[3].heading_path, "第二章 / 小节");
    assert_eq!(result.cards[4].heading_path, "第二章 / 小节");
}

#[test]
fn heading_stack_pops_deeper_levels_and_headings_ignore_containers() {
    let content = "# 一\n## 二\n内容1 :: 答案1 #card\n\n# 三\n内容2 :: 答案2 #card\n";
    let result = parse_note_cards(content);
    assert_eq!(result.cards.len(), 2);
    assert_eq!(result.cards[0].heading_path, "一 / 二");
    assert_eq!(result.cards[1].heading_path, "三");

    let heading_with_formatting = parse_note_cards("## **粗体** 与 `code`\n内容 :: 答案 #card\n");
    assert_eq!(
        heading_with_formatting.cards[0].heading_path,
        "粗体 与 code"
    );
}

#[test]
fn hashes_stay_stable_when_only_basic_back_changes_and_normalize_whitespace() {
    let first = parse_note_cards("问题 :: 答案A #card");
    let second = parse_note_cards("问题 :: 答案B #card");
    assert_eq!(first.cards[0].prefix_hash, second.cards[0].prefix_hash);
    assert_ne!(first.cards[0].content_hash, second.cards[0].content_hash);

    let plain = parse_note_cards("问题 :: 答案 #card");
    let trailing_ws = parse_note_cards("问题 :: 答案   \r\n#card");
    assert_eq!(plain.cards[0].front_md, trailing_ws.cards[0].front_md);
    assert_eq!(plain.cards[0].back_md, trailing_ws.cards[0].back_md);
    assert_eq!(plain.cards[0].source_text, trailing_ws.cards[0].source_text);
    assert_eq!(plain.cards[0].prefix_hash, trailing_ws.cards[0].prefix_hash);
    assert_eq!(
        plain.cards[0].content_hash,
        trailing_ws.cards[0].content_hash
    );

    let multiline_plain = parse_note_cards("第一行\n第二行\n:: 答案\n#card");
    let multiline_trailing = parse_note_cards("第一行   \n第二行\t\n:: 答案\n#card");
    assert_eq!(
        multiline_plain.cards[0].prefix_hash,
        multiline_trailing.cards[0].prefix_hash
    );
    assert_eq!(
        multiline_plain.cards[0].content_hash,
        multiline_trailing.cards[0].content_hash
    );
}

#[test]
fn hashes_stay_stable_when_only_cloze_answer_changes() {
    let first = parse_note_cards("题干 {{c1::答案A}} 尾 #card/cloze");
    let second = parse_note_cards("题干 {{c1::答案B}} 尾 #card/cloze");
    assert_eq!(first.cards[0].prefix_hash, second.cards[0].prefix_hash);
    assert_ne!(first.cards[0].content_hash, second.cards[0].content_hash);
}

#[test]
fn serialized_extracted_card_and_diagnostic_fields_are_complete() {
    let result = parse_note_cards("问题 :: 答案 #card");
    let card_value = serde_json::to_value(&result.cards[0]).unwrap();
    let card_obj = card_value.as_object().unwrap();
    let mut keys: Vec<&str> = card_obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "back_md",
            "block_index",
            "cloze_index",
            "content_hash",
            "front_md",
            "heading_path",
            "kind",
            "prefix_hash",
            "source_text",
        ]
    );
    assert_eq!(card_obj["kind"], "basic");
    assert_eq!(card_obj["front_md"], "问题");
    assert_eq!(card_obj["back_md"], "答案");

    let diag_result = parse_note_cards("问题 #card 后面");
    let diag_value = serde_json::to_value(&diag_result.diagnostics[0]).unwrap();
    let diag_obj = diag_value.as_object().unwrap();
    let mut diag_keys: Vec<&str> = diag_obj.keys().map(String::as_str).collect();
    diag_keys.sort_unstable();
    assert_eq!(
        diag_keys,
        vec!["code", "column", "line", "message", "severity"]
    );
    assert_eq!(diag_obj["code"], "CARD_TAG_NOT_AT_END");
    assert_eq!(diag_obj["severity"], "warning");
}

#[test]
fn long_paragraph_and_many_unclosed_braces_parse_linearly() {
    let started = Instant::now();

    let long_plain = format!("{} #card/cloze", "很长的普通段落文字".repeat(20_000));
    let long_result = parse_note_cards(&long_plain);
    assert!(long_result.cards.is_empty());
    assert_eq!(diagnostic_codes(&long_result), vec![CLOZE_NO_MARKER]);

    let unclosed = format!("{} #card/cloze", "{{c1::未闭合 ".repeat(20_000));
    let unclosed_result = parse_note_cards(&unclosed);
    assert!(unclosed_result.cards.is_empty());
    assert!(!unclosed_result.diagnostics.is_empty());
    assert!(
        unclosed_result
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code == CLOZE_UNCLOSED
                || diagnostic.code == CLOZE_NO_MARKER)
    );

    assert!(
        started.elapsed() < Duration::from_secs(3),
        "解析耗时过长：{:?}",
        started.elapsed()
    );
}
