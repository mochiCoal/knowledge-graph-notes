//! 助手消息结构化笔记提及校验与角色解析（task_4 M1）。
//!
//! 偏移基于 trim 后正文、按 Unicode 标量值计数；错误串不包含正文、标题快照或提示词。

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::models::assistant::ChatMentionInput;

pub const CHAT_MENTION_INVALID_CODE: &str = "CHAT_MENTION_INVALID";
pub const CHAT_MENTION_INVALID_MESSAGE: &str =
    "所选笔记已失效或提及格式不正确，请移除后重新选择";
pub const CHAT_MENTION_REQUIRED_CODE: &str = "CHAT_MENTION_REQUIRED";
pub const CHAT_MENTION_REQUIRED_MESSAGE: &str = "请先输入 @ 选择要整理的笔记";

pub const MENTION_MAX_COUNT: usize = 5;
pub const MENTION_TITLE_MAX_CHARS: usize = 200;
pub const AGENT_ORGANIZE_PROMPT: &str = "整理当前笔记";

pub fn mention_invalid_error() -> String {
    format!("{CHAT_MENTION_INVALID_CODE}: {CHAT_MENTION_INVALID_MESSAGE}")
}

pub fn mention_required_error() -> String {
    format!("{CHAT_MENTION_REQUIRED_CODE}: {CHAT_MENTION_REQUIRED_MESSAGE}")
}

/// 校验通过并分配角色后的提及（供持久化与后续上下文构建使用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMention {
    pub id: String,
    pub note_id: String,
    pub note_title: String,
    pub role: String,
    pub start_offset: i64,
    pub end_offset: i64,
}

pub fn normalize_mention_title(title: &str) -> Option<String> {
    let normalized = title.trim();
    let count = normalized.chars().count();
    if count == 0 || count > MENTION_TITLE_MAX_CHARS {
        return None;
    }
    if normalized
        .chars()
        .any(|ch| ch == '\r' || ch == '\n' || ch.is_control())
    {
        return None;
    }
    Some(normalized.to_string())
}

fn is_note_active(conn: &Connection, note_id: &str) -> Result<bool, String> {
    conn.query_row(
        "SELECT 1
           FROM notes n
          WHERE n.id = ?1
            AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
        params![note_id],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map(|row| row.is_some())
    .map_err(|error| format!("校验提及笔记失败：{error}"))
}

/// 校验提及结构 / 偏移 / 标题 / 笔记活跃状态，并按模式分配角色。
///
/// `content` 必须是 [`crate::assistant::service`] 经 trim 后的最终正文。
pub fn validate_and_resolve_mentions(
    conn: &Connection,
    content: &str,
    mode: &str,
    inputs: &[ChatMentionInput],
) -> Result<Vec<ResolvedMention>, String> {
    if inputs.len() > MENTION_MAX_COUNT {
        return Err(mention_invalid_error());
    }

    let chars: Vec<char> = content.chars().collect();
    let mut seen_note_ids: HashSet<String> = HashSet::new();
    let mut resolved: Vec<ResolvedMention> = Vec::with_capacity(inputs.len());
    let mut previous_start: Option<i64> = None;
    let mut previous_end: i64 = 0;

    for input in inputs {
        let note_id = input.note_id.trim();
        if note_id.is_empty() || !seen_note_ids.insert(note_id.to_string()) {
            return Err(mention_invalid_error());
        }
        let title = normalize_mention_title(&input.title).ok_or_else(mention_invalid_error)?;
        if input.start_offset < 0
            || input.end_offset <= input.start_offset
            || input.end_offset > chars.len() as i64
        {
            return Err(mention_invalid_error());
        }
        if let Some(prev_start) = previous_start
            && (input.start_offset <= prev_start || input.start_offset < previous_end)
        {
            return Err(mention_invalid_error());
        }
        let span: String = chars[input.start_offset as usize..input.end_offset as usize]
            .iter()
            .collect();
        if span != format!("@{title}") {
            return Err(mention_invalid_error());
        }
        if !is_note_active(conn, note_id)? {
            return Err(mention_invalid_error());
        }

        let role = if mode == "agent" && resolved.is_empty() {
            "target"
        } else {
            "reference"
        };
        resolved.push(ResolvedMention {
            id: Uuid::new_v4().to_string(),
            note_id: note_id.to_string(),
            note_title: title,
            role: role.to_string(),
            start_offset: input.start_offset,
            end_offset: input.end_offset,
        });
        previous_start = Some(input.start_offset);
        previous_end = input.end_offset;
    }

    if mode == "agent" && inputs.is_empty() && content.trim() == AGENT_ORGANIZE_PROMPT {
        return Err(mention_required_error());
    }

    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    use crate::models::assistant::ChatMentionInput;

    fn setup_conn() -> Connection {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        crate::db::run_migrations(&conn).expect("执行迁移失败");
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '线性表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES
                ('n1', 'kp1', '链表笔记', '正文一', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('n2', 'kp1', '🚀 链表 笔记', '正文二', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z'),
                ('n3', 'kp1', '回收站笔记', '正文三', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            INSERT INTO note_trash (note_id, deleted_at, expire_at)
            VALUES ('n3', '2026-01-02T00:00:00Z', '2026-02-01T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");
        conn
    }

    fn mention(note_id: &str, title: &str, start: i64, end: i64) -> ChatMentionInput {
        ChatMentionInput {
            note_id: note_id.to_string(),
            title: title.to_string(),
            start_offset: start,
            end_offset: end,
        }
    }

    #[test]
    fn resolves_roles_offsets_and_unicode_titles() {
        let conn = setup_conn();
        let content = "@链表笔记 @🚀 链表 笔记 参考整理";
        // 5 + 1 + 8 = 14（emoji 为 1 个 Unicode 标量）
        let inputs = vec![
            mention("n1", "链表笔记", 0, 5),
            mention("n2", "🚀 链表 笔记", 6, 14),
        ];
        let resolved =
            validate_and_resolve_mentions(&conn, content, "agent", &inputs).expect("校验应通过");
        assert_eq!(resolved.len(), 2);
        assert_eq!(resolved[0].role, "target");
        assert_eq!(resolved[0].note_id, "n1");
        assert_eq!(resolved[0].note_title, "链表笔记");
        assert_eq!((resolved[0].start_offset, resolved[0].end_offset), (0, 5));
        assert_eq!(resolved[1].role, "reference");
        assert_eq!(resolved[1].note_id, "n2");
        assert_eq!(resolved[1].note_title, "🚀 链表 笔记");
        assert_eq!((resolved[1].start_offset, resolved[1].end_offset), (6, 14));

        let qa_resolved =
            validate_and_resolve_mentions(&conn, content, "qa", &inputs).expect("问答校验应通过");
        assert!(qa_resolved.iter().all(|item| item.role == "reference"));

        // title 前后空白按规范化为准，span 须匹配规范化标题
        let trimmed_title = vec![mention("n1", "  链表笔记  ", 0, 5)];
        let resolved = validate_and_resolve_mentions(&conn, content, "qa", &trimmed_title)
            .expect("标题空白应被规范化");
        assert_eq!(resolved[0].note_title, "链表笔记");
    }

    #[test]
    fn rejects_structural_and_note_state_errors() {
        let conn = setup_conn();

        // 空 / 超量 / 重复 note_id / 空 note_id
        assert!(validate_and_resolve_mentions(&conn, "abc", "qa", &[]).is_ok());
        let too_many = vec![
            mention("n1", "链表笔记", 0, 5),
            mention("n2", "🚀 链表 笔记", 6, 14),
            mention("n1", "链表笔记", 14, 19),
            mention("n1", "链表笔记", 20, 25),
            mention("n1", "链表笔记", 26, 31),
            mention("n1", "链表笔记", 32, 37),
        ];
        assert_eq!(
            validate_and_resolve_mentions(
                &conn,
                "@链表笔记 @🚀 链表 笔记 @链表笔记 @链表笔记 @链表笔记 @链表笔记",
                "qa",
                &too_many
            )
            .unwrap_err(),
            mention_invalid_error()
        );
        let duplicate = vec![
            mention("n1", "链表笔记", 0, 5),
            mention("n1", "链表笔记", 6, 11),
        ];
        assert_eq!(
            validate_and_resolve_mentions(&conn, "@链表笔记 @链表笔记", "qa", &duplicate)
                .unwrap_err(),
            mention_invalid_error()
        );
        let empty_note = vec![mention("  ", "链表笔记", 0, 5)];
        assert_eq!(
            validate_and_resolve_mentions(&conn, "@链表笔记", "qa", &empty_note).unwrap_err(),
            mention_invalid_error()
        );

        // 标题：空 / 超长 / 换行 / 控制字符
        for bad_title in [
            "   ".to_string(),
            "长".repeat(201),
            "链\n表".to_string(),
            "链\t表".to_string(),
        ] {
            let inputs = vec![mention("n1", &bad_title, 0, 5)];
            assert_eq!(
                validate_and_resolve_mentions(&conn, "@链表笔记", "qa", &inputs).unwrap_err(),
                mention_invalid_error()
            );
        }

        // 偏移：负值 / 反向 / 越界 / 顺序错乱 / 重叠 / span 不匹配
        for (start, end) in [(-1, 3), (5, 5), (4, 2), (0, 6), (0, 99)] {
            let inputs = vec![mention("n1", "链表笔记", start, end)];
            assert_eq!(
                validate_and_resolve_mentions(&conn, "@链表笔记", "qa", &inputs).unwrap_err(),
                mention_invalid_error()
            );
        }
        let unordered = vec![
            mention("n1", "链表笔记", 6, 11),
            mention("n2", "🚀 链表 笔记", 0, 5),
        ];        assert_eq!(
            validate_and_resolve_mentions(&conn, "@链表笔记 @链表笔记", "qa", &unordered)
                .unwrap_err(),
            mention_invalid_error()
        );
        let overlap = vec![
            mention("n1", "链表笔记", 0, 5),
            mention("n2", "链", 4, 6),
        ];
        assert_eq!(
            validate_and_resolve_mentions(&conn, "@链表笔记链表", "qa", &overlap).unwrap_err(),
            mention_invalid_error()
        );
        let wrong_span = vec![mention("n1", "链表笔记", 0, 5)];
        assert_eq!(
            validate_and_resolve_mentions(&conn, "@别的笔记", "qa", &wrong_span).unwrap_err(),
            mention_invalid_error()
        );

        // 笔记不存在 / 已入回收站
        for note_id in ["missing", "n3"] {
            let inputs = vec![mention(note_id, "链表笔记", 0, 5)];
            assert_eq!(
                validate_and_resolve_mentions(&conn, "@链表笔记", "qa", &inputs).unwrap_err(),
                mention_invalid_error()
            );
        }
    }

    #[test]
    fn shortcut_requires_mention_only_for_exact_agent_organize_prompt() {
        let conn = setup_conn();
        assert_eq!(
            validate_and_resolve_mentions(&conn, "整理当前笔记", "agent", &[]).unwrap_err(),
            mention_required_error()
        );
        assert!(
            validate_and_resolve_mentions(&conn, "请帮我整理当前笔记", "agent", &[]).is_ok()
        );
        assert!(validate_and_resolve_mentions(&conn, "整理当前笔记", "qa", &[]).is_ok());

        let inputs = vec![mention("n1", "链表笔记", 0, 5)];
        let resolved = validate_and_resolve_mentions(
            &conn,
            "@链表笔记 整理当前笔记",
            "agent",
            &inputs,
        )
        .expect("带目标提及应通过");
        assert_eq!(resolved[0].role, "target");
    }
}
