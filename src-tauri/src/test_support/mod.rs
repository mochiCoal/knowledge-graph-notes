#![allow(dead_code)]

//! 三项重点建设（task_3）与助手 @ 提及（task_4）共享隔离测试夹具。
//!
//! 所有函数只操作临时目录或调用方传入的连接，不读取个人数据库、不访问网络、
//! 不使用系统凭据库，也不写入真实 API Key；AI 提供方夹具仅写入占位假密钥。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{Connection, params};
use serde_json::json;

use crate::assistant::gate::resolve_chat_provider;
use crate::assistant::prompt::PromptMessage;
use crate::assistant::transport::{
    ChatTransport, ChatTransportRequest, ScriptedChatTransport, ScriptedResponse, ScriptedStep,
};
use crate::models::review::ExtractedCard;
use crate::rag::credentials::{MemoryCredentialStore, default_api_key_ref};
use crate::review::markdown::parse_note_cards;
use crate::review::scheduler::{TimeZoneSpec, review_day_key};

pub const FIXTURE_NOW: &str = "2026-12-21T02:00:00Z";
pub const FIXTURE_TZ_OFFSET_HOURS: i32 = 8;
pub const FIXTURE_DAY_CUTOFF_HOUR: i64 = 4;
pub const FIXTURE_WINDOW_DAYS: [&str; 7] = [
    "2026-12-15",
    "2026-12-16",
    "2026-12-17",
    "2026-12-18",
    "2026-12-19",
    "2026-12-20",
    "2026-12-21",
];

pub const FIXTURE_DAILY_NEW_LIMIT: i64 = 10;
pub const FIXTURE_DAILY_REVIEW_LIMIT: i64 = 50;

pub const FIXTURE_COURSE_DS: &str = "fx-course-ds";
pub const FIXTURE_COURSE_OS: &str = "fx-course-os";
pub const FIXTURE_KP_LINEAR: &str = "fx-kp-linear";
pub const FIXTURE_KP_LINKED: &str = "fx-kp-linked";
pub const FIXTURE_KP_ARRAY: &str = "fx-kp-array";
pub const FIXTURE_KP_PROCESS: &str = "fx-kp-process";
pub const FIXTURE_NOTE_A: &str = "fx-note-a";
pub const FIXTURE_NOTE_B: &str = "fx-note-b";
pub const FIXTURE_NOTE_A_TITLE: &str = "链表笔记（旧版）";
pub const FIXTURE_NOTE_B_TITLE: &str = "链表笔记（新版）";
/// 已彻底删除的笔记 ID：标准夹具中刻意不存在对应行，用于历史提及 `note_status = "missing"`。
pub const FIXTURE_NOTE_DELETED: &str = "fx-note-deleted";
pub const FIXTURE_NOTE_TRASH: &str = "fx-note-trash";
pub const FIXTURE_NOTE_OS: &str = "fx-note-os";
pub const FIXTURE_CARD_A_DUE: &str = "fx-card-a-due";
pub const FIXTURE_CARD_A_FUTURE: &str = "fx-card-a-future";
pub const FIXTURE_CARD_A_ORPHAN: &str = "fx-card-a-orphan";
pub const FIXTURE_CARD_B_NEW: &str = "fx-card-b-new";
pub const FIXTURE_CARD_TRASH: &str = "fx-card-trash";
pub const FIXTURE_CARD_OS_NEW: &str = "fx-card-os-new";
pub const FIXTURE_TAG_FOCUS: &str = "fx-tag-focus";
pub const FIXTURE_RELATION_LINKED_ARRAY: &str = "fx-rel-linked-array";

pub const FIXTURE_TRASH_DELETED_AT: &str = "2026-12-19T02:00:00Z";
pub const FIXTURE_TRASH_EXPIRE_AT: &str = "2027-01-18T02:00:00Z";

pub const FIXTURE_OLLAMA_PROVIDER: &str = "fx-provider-ollama";
pub const FIXTURE_CLOUD_PROVIDER: &str = "fx-provider-openai";
/// 仅用于离线测试的占位假密钥；不是任何真实服务凭据。
pub const FIXTURE_FAKE_API_KEY: &str = "sk-fixture-dummy-0000000000000000";

pub const FIXTURE_NOTE_A_CONTENT: &str = "# 链表笔记（旧版）

## 单链表

链表节点包含数据域与指针域。 :: 每个节点保存数据与指向后继的地址 #card

## 双向链表

双向链表节点同时保存前驱与后继指针。 :: 便于双向遍历 #card

## 循环链表

循环链表的尾节点会 {{c1::指向头节点}}。 #card/cloze
";

pub const FIXTURE_NOTE_B_CONTENT: &str = "# 链表笔记（新版）

## 单链表

单链表插入节点前需要先找到它的前驱。 :: 修改前驱节点的 next 指针 #card
";

pub const FIXTURE_NOTE_TRASH_CONTENT: &str = "# 数组笔记

## 动态数组

动态数组扩容时通常按两倍容量重新分配。 :: 均摊插入复杂度为 O(1) #card
";

pub const FIXTURE_NOTE_OS_CONTENT: &str = "# 进程管理笔记

## 进程调度

进程调度的主要目标是提高系统吞吐量。 :: 同时保证响应时间与公平性 #card
";

pub const FIXTURE_MENTION_EMOJI_NOTE: &str = "fx-note-mention-emoji";
/// 中文 + emoji + 空格的标题样例（Unicode 标量 7 个，UTF-16 8 个）。
pub const FIXTURE_MENTION_EMOJI_TITLE: &str = "🚀 链表 笔记";
pub const FIXTURE_MENTION_EMOJI_CONTENT: &str =
    "# 提及边界笔记\n\nMENTION_EMOJI_UNIQUE 用于验证 emoji 与空格标题的提及偏移。\n";
pub const FIXTURE_MENTION_LONG_NOTE: &str = "fx-note-mention-long";
pub const FIXTURE_MENTION_LONG_TITLE_UNIT: &str = "超长标题";
pub const FIXTURE_MENTION_TITLE_MAX_CHARS: usize = 200;
pub const FIXTURE_MENTION_MAX_COUNT: usize = 5;
pub const FIXTURE_MENTION_LONG_CONTENT: &str =
    "# 长标题笔记\n\nMENTION_LONG_UNIQUE 用于验证 200 字边界标题。\n";

pub const FIXTURE_LEGACY_CONVERSATION: &str = "fx-conv-legacy";
pub const FIXTURE_LEGACY_USER_MESSAGE: &str = "fx-msg-legacy-user";
pub const FIXTURE_LEGACY_ASSISTANT_MESSAGE: &str = "fx-msg-legacy-assistant";
pub const FIXTURE_LEGACY_TITLE: &str = "什么是链表";
pub const FIXTURE_LEGACY_USER_CONTENT: &str = "什么是链表？";
pub const FIXTURE_LEGACY_ASSISTANT_CONTENT: &str = "链表是一种线性数据结构。";
pub const FIXTURE_LEGACY_TIMESTAMP: &str = "2026-12-17T00:00:00Z";

pub const FIXTURE_MENTION_INVALID_CODE: &str = "CHAT_MENTION_INVALID";
pub const FIXTURE_MENTION_INVALID_MESSAGE: &str =
    "所选笔记已失效或提及格式不正确，请移除后重新选择";
pub const FIXTURE_MENTION_REQUIRED_CODE: &str = "CHAT_MENTION_REQUIRED";
pub const FIXTURE_MENTION_REQUIRED_MESSAGE: &str = "请先输入 @ 选择要整理的笔记";

pub const V6_SCHEMA_VERSION: i64 = 6;

const V6_MIGRATIONS: &[(&str, &str)] = &[
    (
        "001_initial",
        include_str!("../../migrations/001_initial.sql"),
    ),
    (
        "002_relations",
        include_str!("../../migrations/002_relations.sql"),
    ),
    (
        "003_rag_backend",
        include_str!("../../migrations/003_rag_backend.sql"),
    ),
    (
        "004_cloud_backup",
        include_str!("../../migrations/004_cloud_backup.sql"),
    ),
    (
        "005_spaced_repetition",
        include_str!("../../migrations/005_spaced_repetition.sql"),
    ),
    (
        "006_assistant",
        include_str!("../../migrations/006_assistant.sql"),
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureReport {
    pub schema_version: i64,
    pub note_versions_table_exists: bool,
    pub note_trash_table_exists: bool,
    pub trash_marker_applied: bool,
    pub trash_subtrees_table_exists: bool,
    pub ai_card_proposals_table_exists: bool,
}

pub struct FixtureDb {
    _dir: tempfile::TempDir,
    pub db_path: PathBuf,
    pub report: FixtureReport,
}

impl FixtureDb {
    pub fn open_connection(&self) -> Result<Connection, String> {
        crate::db::open_connection(&self.db_path)
    }
}

pub struct FixtureCloudProvider {
    pub provider_id: String,
    pub key_ref: String,
    pub credentials: MemoryCredentialStore,
}

pub fn fixture_now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(FIXTURE_NOW)
        .expect("夹具时间常量必须是合法 RFC3339")
        .with_timezone(&Utc)
}

pub fn fixture_timezone() -> TimeZoneSpec {
    TimeZoneSpec::Fixed(
        FixedOffset::east_opt(FIXTURE_TZ_OFFSET_HOURS * 3600)
            .expect("夹具时区偏移必须是合法范围"),
    )
}

pub fn fixture_day_key(reviewed_at: &str) -> Result<String, String> {
    let at = DateTime::parse_from_rfc3339(reviewed_at)
        .map_err(|e| format!("解析夹具时间 {reviewed_at} 失败：{e}"))?
        .with_timezone(&Utc);
    review_day_key(at, FIXTURE_DAY_CUTOFF_HOUR, fixture_timezone())
        .map_err(|e| e.to_prefixed_message())
}

pub fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

/// 在内存或已打开连接上执行迁移、默认设置与标准夹具数据。
pub fn seed_standard_fixture(conn: &Connection) -> Result<FixtureReport, String> {
    crate::db::run_migrations(conn)?;
    crate::rag::settings::ensure_defaults(conn)?;
    seed_standard_data(conn, crate::db::current_schema_version())
}

/// 新建临时文件数据库并写入标准夹具；测试结束自动清理目录。
pub fn open_fixture_db() -> FixtureDb {
    let dir = tempfile::tempdir().expect("创建夹具临时目录失败");
    let db_path = dir.path().join("knowledge_graph.db");
    let report = {
        let conn = crate::db::open_connection(&db_path).expect("打开夹具数据库失败");
        seed_standard_fixture(&conn).expect("写入标准夹具失败")
    };
    FixtureDb {
        _dir: dir,
        db_path,
        report,
    }
}

/// 按 Unicode 标量循环拼接「超长标题」单位生成指定长度标题（200 合法 / 201 越界）。
pub fn fixture_long_title(chars: usize) -> String {
    let unit: Vec<char> = FIXTURE_MENTION_LONG_TITLE_UNIT.chars().collect();
    (0..chars).map(|index| unit[index % unit.len()]).collect()
}

/// 在标准夹具之上追加 task_4 提及夹具（可重复调用）：
/// - `fx-note-mention-emoji`：中文 + emoji + 空格标题，更新时间晚于 A、早于 B；
/// - `fx-note-mention-long`：200 字边界标题，更新时间早于 B；
/// - `fx-conv-legacy`：两条消息、无任何 mention 记录的历史会话。
///
/// 不修改标准夹具的既有行与知识点 / 课程统计；`fx-note-b` 仍是 `fx-kp-linked` 下最新笔记。
pub fn seed_assistant_mention_fixtures(conn: &Connection) -> Result<(), String> {
    let long_title = fixture_long_title(FIXTURE_MENTION_TITLE_MAX_CHARS);
    conn.execute(
        "INSERT OR REPLACE INTO notes
            (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '2026-12-11T00:00:00Z', '2026-12-16T00:00:00Z')",
        params![
            FIXTURE_MENTION_EMOJI_NOTE,
            FIXTURE_KP_LINKED,
            FIXTURE_MENTION_EMOJI_TITLE,
            FIXTURE_MENTION_EMOJI_CONTENT
        ],
    )
    .map_err(|e| format!("写入 emoji 标题夹具笔记失败：{e}"))?;
    conn.execute(
        "INSERT OR REPLACE INTO notes
            (id, knowledge_point_id, title, content, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, '2026-12-11T00:00:00Z', '2026-12-14T00:00:00Z')",
        params![
            FIXTURE_MENTION_LONG_NOTE,
            FIXTURE_KP_LINKED,
            long_title,
            FIXTURE_MENTION_LONG_CONTENT
        ],
    )
    .map_err(|e| format!("写入长标题夹具笔记失败：{e}"))?;
    conn.execute(
        "INSERT OR REPLACE INTO chat_conversations
            (id, title, provider_id, created_at, updated_at)
         VALUES (?1, ?2, NULL, ?3, ?3)",
        params![
            FIXTURE_LEGACY_CONVERSATION,
            FIXTURE_LEGACY_TITLE,
            FIXTURE_LEGACY_TIMESTAMP
        ],
    )
    .map_err(|e| format!("写入历史会话夹具失败：{e}"))?;
    conn.execute(
        "INSERT OR REPLACE INTO chat_messages
            (id, conversation_id, role, mode, content, status, provider_id, model,
             retrieval_status, sources_json, error_code, error_message, created_at, updated_at)
         VALUES (?1, ?2, 'user', 'qa', ?3, 'complete', NULL, NULL, NULL, NULL, NULL, NULL, ?4, ?4)",
        params![
            FIXTURE_LEGACY_USER_MESSAGE,
            FIXTURE_LEGACY_CONVERSATION,
            FIXTURE_LEGACY_USER_CONTENT,
            FIXTURE_LEGACY_TIMESTAMP
        ],
    )
    .map_err(|e| format!("写入历史用户消息夹具失败：{e}"))?;
    conn.execute(
        "INSERT OR REPLACE INTO chat_messages
            (id, conversation_id, role, mode, content, status, provider_id, model,
             retrieval_status, sources_json, error_code, error_message, created_at, updated_at)
         VALUES (?1, ?2, 'assistant', 'qa', ?3, 'complete', NULL, NULL, 'empty', NULL, NULL, NULL, ?4, ?4)",
        params![
            FIXTURE_LEGACY_ASSISTANT_MESSAGE,
            FIXTURE_LEGACY_CONVERSATION,
            FIXTURE_LEGACY_ASSISTANT_CONTENT,
            FIXTURE_LEGACY_TIMESTAMP
        ],
    )
    .map_err(|e| format!("写入历史助手消息夹具失败：{e}"))?;
    Ok(())
}

/// 仅重放 001–006 迁移，生成与当前编译版本无关的旧 v6 数据库文件。
pub fn run_v6_migrations(conn: &Connection) -> Result<(), String> {
    for (name, sql) in V6_MIGRATIONS {
        conn.execute_batch(sql)
            .map_err(|e| format!("执行旧 v6 迁移 {name} 失败：{e}"))?;
    }
    Ok(())
}

/// 在指定路径创建旧 v6 数据库夹具（含标准业务 / 复习数据，无 007/008 表）。
pub fn create_v6_database_at(path: &Path) -> Result<FixtureReport, String> {
    let conn = crate::db::open_connection(path)?;
    run_v6_migrations(&conn)?;
    crate::rag::settings::ensure_defaults(&conn)?;
    seed_standard_data(&conn, V6_SCHEMA_VERSION)
}

pub fn open_v6_fixture_db() -> FixtureDb {
    let dir = tempfile::tempdir().expect("创建 v6 夹具临时目录失败");
    let db_path = dir.path().join("knowledge_graph_v6.db");
    let report = create_v6_database_at(&db_path).expect("写入 v6 夹具失败");
    FixtureDb {
        _dir: dir,
        db_path,
        report,
    }
}

fn seed_standard_data(conn: &Connection, schema_version: i64) -> Result<FixtureReport, String> {
    conn.execute_batch(
        r#"
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('fx-course-ds', '数据结构', '夹具课程一', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
        INSERT INTO courses (id, name, description, created_at, updated_at)
        VALUES ('fx-course-os', '操作系统', '夹具课程二', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');

        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('fx-kp-linear', 'fx-course-ds', NULL, '线性表', '线性结构', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('fx-kp-linked', 'fx-course-ds', 'fx-kp-linear', '链表', '链式存储', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('fx-kp-array', 'fx-course-ds', 'fx-kp-linear', '数组', '顺序存储', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
        INSERT INTO knowledge_points (id, course_id, parent_id, title, description, created_at, updated_at)
        VALUES ('fx-kp-process', 'fx-course-os', NULL, '进程管理', '进程与线程', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');

        INSERT INTO tags (id, name) VALUES ('fx-tag-focus', '重点');

        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('fx-note-a', 'fx-kp-linked', '链表笔记（旧版）',
                '# 链表笔记（旧版）

## 单链表

链表节点包含数据域与指针域。 :: 每个节点保存数据与指向后继的地址 #card

## 双向链表

双向链表节点同时保存前驱与后继指针。 :: 便于双向遍历 #card

## 循环链表

循环链表的尾节点会 {{c1::指向头节点}}。 #card/cloze
',
                '2026-12-01T00:00:00Z', '2026-12-10T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('fx-note-b', 'fx-kp-linked', '链表笔记（新版）',
                '# 链表笔记（新版）

## 单链表

单链表插入节点前需要先找到它的前驱。 :: 修改前驱节点的 next 指针 #card
',
                '2026-12-05T00:00:00Z', '2026-12-18T08:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('fx-note-trash', 'fx-kp-array', '数组笔记',
                '# 数组笔记

## 动态数组

动态数组扩容时通常按两倍容量重新分配。 :: 均摊插入复杂度为 O(1) #card
',
                '2026-12-02T00:00:00Z', '2026-12-08T00:00:00Z');
        INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
        VALUES ('fx-note-os', 'fx-kp-process', '进程管理笔记',
                '# 进程管理笔记

## 进程调度

进程调度的主要目标是提高系统吞吐量。 :: 同时保证响应时间与公平性 #card
',
                '2026-12-03T00:00:00Z', '2026-12-15T00:00:00Z');

        INSERT INTO note_tags (note_id, tag_id) VALUES ('fx-note-a', 'fx-tag-focus');
        INSERT INTO knowledge_relations (id, source_id, target_id, relation_type, description, created_at)
        VALUES ('fx-rel-linked-array', 'fx-kp-linked', 'fx-kp-array', 'related', '链表与数组对比', '2026-12-05T00:00:00Z');
        "#,
    )
    .map_err(|e| format!("写入夹具基础数据失败：{e}"))?;

    conn.execute(
        "UPDATE review_settings
         SET daily_new_limit = ?1, daily_review_limit = ?2,
             desired_retention = 0.9, day_cutoff_hour = ?3,
             updated_at = '2026-01-01T00:00:00Z'
         WHERE id = 1",
        params![
            FIXTURE_DAILY_NEW_LIMIT,
            FIXTURE_DAILY_REVIEW_LIMIT,
            FIXTURE_DAY_CUTOFF_HOUR
        ],
    )
    .map_err(|e| format!("写入夹具复习设置失败：{e}"))?;

    conn.execute(
        "UPDATE app_settings SET value = 'false', updated_at = '2026-01-01T00:00:00Z'
         WHERE key = 'embedding.auto_update'",
        [],
    )
    .map_err(|e| format!("关闭夹具自动索引失败：{e}"))?;

    let note_a = parse_fixture_cards(FIXTURE_NOTE_A_CONTENT, 3)?;
    let note_b = parse_fixture_cards(FIXTURE_NOTE_B_CONTENT, 1)?;
    let note_trash = parse_fixture_cards(FIXTURE_NOTE_TRASH_CONTENT, 1)?;
    let note_os = parse_fixture_cards(FIXTURE_NOTE_OS_CONTENT, 1)?;

    insert_card(
        conn,
        FIXTURE_CARD_A_DUE,
        FIXTURE_NOTE_A,
        &note_a[0],
        "active",
        None,
        "2026-12-01T00:00:00Z",
        "2026-12-20T02:00:00Z",
    )?;
    insert_card(
        conn,
        FIXTURE_CARD_A_FUTURE,
        FIXTURE_NOTE_A,
        &note_a[1],
        "active",
        None,
        "2026-12-01T00:00:00Z",
        "2026-12-19T02:00:00Z",
    )?;
    insert_card(
        conn,
        FIXTURE_CARD_A_ORPHAN,
        FIXTURE_NOTE_A,
        &note_a[2],
        "orphaned",
        Some("2026-12-10T00:00:00Z"),
        "2026-12-01T00:00:00Z",
        "2026-12-10T00:00:00Z",
    )?;
    insert_card(
        conn,
        FIXTURE_CARD_B_NEW,
        FIXTURE_NOTE_B,
        &note_b[0],
        "active",
        None,
        "2026-12-18T08:00:00Z",
        "2026-12-18T08:00:00Z",
    )?;
    insert_card(
        conn,
        FIXTURE_CARD_TRASH,
        FIXTURE_NOTE_TRASH,
        &note_trash[0],
        "active",
        None,
        "2026-12-02T00:00:00Z",
        "2026-12-18T02:00:00Z",
    )?;
    insert_card(
        conn,
        FIXTURE_CARD_OS_NEW,
        FIXTURE_NOTE_OS,
        &note_os[0],
        "active",
        None,
        "2026-12-15T00:00:00Z",
        "2026-12-15T00:00:00Z",
    )?;

    insert_state(
        conn,
        FIXTURE_CARD_A_DUE,
        "review",
        Some("2026-12-20T10:00:00Z"),
        Some("2026-12-20T02:00:00Z"),
        Some(12.5),
        Some(10.0),
        Some(5.5),
        10.0,
        5,
        2,
        "2026-12-20T02:00:00Z",
    )?;
    insert_state(
        conn,
        FIXTURE_CARD_A_FUTURE,
        "review",
        Some("2026-12-28T02:00:00Z"),
        Some("2026-12-19T02:00:00Z"),
        Some(8.0),
        Some(7.0),
        Some(4.5),
        9.0,
        3,
        0,
        "2026-12-19T02:00:00Z",
    )?;
    insert_state(
        conn,
        FIXTURE_CARD_A_ORPHAN,
        "review",
        Some("2026-12-19T02:00:00Z"),
        Some("2026-12-19T02:00:00Z"),
        Some(5.0),
        Some(4.0),
        Some(6.0),
        4.0,
        2,
        2,
        "2026-12-19T02:00:00Z",
    )?;
    insert_state(
        conn,
        FIXTURE_CARD_B_NEW,
        "new",
        None,
        None,
        None,
        None,
        None,
        0.0,
        0,
        0,
        "2026-12-18T08:00:00Z",
    )?;
    insert_state(
        conn,
        FIXTURE_CARD_TRASH,
        "review",
        Some("2026-12-18T02:00:00Z"),
        Some("2026-12-18T02:00:00Z"),
        Some(7.0),
        Some(6.0),
        Some(5.0),
        6.0,
        2,
        1,
        "2026-12-18T02:00:00Z",
    )?;
    insert_state(
        conn,
        FIXTURE_CARD_OS_NEW,
        "new",
        None,
        None,
        None,
        None,
        None,
        0.0,
        0,
        0,
        "2026-12-15T00:00:00Z",
    )?;

    let logs: [(&str, &str, i64, &str); 12] = [
        ("fx-log-a-due-1", FIXTURE_CARD_A_DUE, 3, "2026-12-09T02:00:00Z"),
        ("fx-log-a-due-2", FIXTURE_CARD_A_DUE, 4, "2026-12-16T02:00:00Z"),
        ("fx-log-a-due-3", FIXTURE_CARD_A_DUE, 1, "2026-12-18T02:00:00Z"),
        ("fx-log-a-due-4", FIXTURE_CARD_A_DUE, 1, "2026-12-19T02:00:00Z"),
        ("fx-log-a-due-5", FIXTURE_CARD_A_DUE, 3, "2026-12-20T02:00:00Z"),
        ("fx-log-a-future-1", FIXTURE_CARD_A_FUTURE, 3, "2026-12-15T02:00:00Z"),
        ("fx-log-a-future-2", FIXTURE_CARD_A_FUTURE, 4, "2026-12-17T02:00:00Z"),
        ("fx-log-a-future-3", FIXTURE_CARD_A_FUTURE, 3, "2026-12-19T02:00:00Z"),
        ("fx-log-a-orphan-1", FIXTURE_CARD_A_ORPHAN, 1, "2026-12-17T02:00:00Z"),
        ("fx-log-a-orphan-2", FIXTURE_CARD_A_ORPHAN, 1, "2026-12-19T02:00:00Z"),
        ("fx-log-trash-1", FIXTURE_CARD_TRASH, 1, "2026-12-17T02:00:00Z"),
        ("fx-log-trash-2", FIXTURE_CARD_TRASH, 3, "2026-12-18T02:00:00Z"),
    ];
    for (id, card_id, rating, reviewed_at) in logs {
        insert_log(conn, id, card_id, rating, reviewed_at)?;
    }

    let note_trash_table_exists = table_exists(conn, "note_trash");
    let trash_marker_applied = if note_trash_table_exists {
        conn.execute(
            "INSERT OR IGNORE INTO note_trash (note_id, deleted_at, expire_at)
             VALUES (?1, ?2, ?3)",
            params![
                FIXTURE_NOTE_TRASH,
                FIXTURE_TRASH_DELETED_AT,
                FIXTURE_TRASH_EXPIRE_AT
            ],
        )
        .map_err(|e| format!("写入夹具回收站标记失败：{e}"))?;
        true
    } else {
        false
    };

    Ok(FixtureReport {
        schema_version,
        note_versions_table_exists: table_exists(conn, "note_versions"),
        note_trash_table_exists,
        trash_marker_applied,
        trash_subtrees_table_exists: table_exists(conn, "trash_subtrees"),
        ai_card_proposals_table_exists: table_exists(conn, "ai_card_proposals"),
    })
}

fn parse_fixture_cards(content: &str, expected: usize) -> Result<Vec<ExtractedCard>, String> {
    let result = parse_note_cards(content);
    if !result.diagnostics.is_empty() {
        return Err(format!(
            "夹具笔记 Markdown 解析出现诊断（{} 条），请检查夹具内容",
            result.diagnostics.len()
        ));
    }
    if result.cards.len() != expected {
        return Err(format!(
            "夹具笔记应解析出 {expected} 张卡片，实际 {} 张",
            result.cards.len()
        ));
    }
    Ok(result.cards)
}

#[allow(clippy::too_many_arguments)]
fn insert_card(
    conn: &Connection,
    id: &str,
    note_id: &str,
    card: &ExtractedCard,
    status: &str,
    orphaned_at: Option<&str>,
    created_at: &str,
    updated_at: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO review_cards
            (id, note_id, kind, cloze_index, block_index, heading_path,
             front_md, back_md, content_hash, front_hash, status, orphaned_at,
             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            id,
            note_id,
            card.kind.as_str(),
            card.cloze_index,
            card.block_index,
            card.heading_path,
            card.front_md,
            card.back_md,
            card.content_hash,
            card.prefix_hash,
            status,
            orphaned_at,
            created_at,
            updated_at
        ],
    )
    .map_err(|e| format!("写入夹具卡片 {id} 失败：{e}"))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_state(
    conn: &Connection,
    card_id: &str,
    phase: &str,
    due_at: Option<&str>,
    last_reviewed_at: Option<&str>,
    stability: Option<f64>,
    stability_fast: Option<f64>,
    difficulty: Option<f64>,
    interval_days: f64,
    reps: i64,
    lapses: i64,
    updated_at: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO review_states
            (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
             difficulty, interval_days, reps, lapses, model_version, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'fsrs-7', ?11)",
        params![
            card_id,
            phase,
            due_at,
            last_reviewed_at,
            stability,
            stability_fast,
            difficulty,
            interval_days,
            reps,
            lapses,
            updated_at
        ],
    )
    .map_err(|e| format!("写入夹具复习状态 {card_id} 失败：{e}"))?;
    Ok(())
}

fn insert_log(
    conn: &Connection,
    id: &str,
    card_id: &str,
    rating: i64,
    reviewed_at: &str,
) -> Result<(), String> {
    let day_key = fixture_day_key(reviewed_at)?;
    conn.execute(
        "INSERT INTO review_logs
            (id, card_id, request_id, session_id, rating, phase_before, phase_after,
             reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
             state_before, state_after, model_version, parameters_hash)
         VALUES (?1, ?2, ?3, NULL, ?4, 'review', 'review', ?5, ?6, 2.0, 5.0, 5000,
                 NULL, '{\"phase\":\"review\"}', 'fsrs-7', 'fx-params-hash')",
        params![
            id,
            card_id,
            format!("fx-req-{id}"),
            rating,
            reviewed_at,
            day_key
        ],
    )
    .map_err(|e| format!("写入夹具复习日志 {id} 失败：{e}"))?;
    Ok(())
}

/// 写入 Ollama 对话提供方（启用、支持 chat/streaming，不需要云端授权与凭据）。
pub fn insert_fixture_ollama_provider(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO inference_providers
            (id, kind, label, base_url, model, api_key_ref, capabilities,
             timeout_ms, enabled, is_builtin, created_at, updated_at)
         VALUES (?1, 'ollama', '夹具本地 Ollama', 'http://127.0.0.1:11434',
                 'fixture-qwen', NULL, ?2, 60000, 1, 0,
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![
            FIXTURE_OLLAMA_PROVIDER,
            json!({"chat": true, "streaming": true, "context_window": 4096}).to_string()
        ],
    )
    .map_err(|e| format!("写入夹具 Ollama 提供方失败：{e}"))?;
    Ok(())
}

/// 写入 OpenAI 兼容提供方行（不授权、不启用云端）；配合独立内存凭据库用于闸门测试。
pub fn insert_fixture_cloud_provider(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO inference_providers
            (id, kind, label, base_url, model, api_key_ref, capabilities,
             timeout_ms, enabled, is_builtin, created_at, updated_at)
         VALUES (?1, 'openai_compatible', '夹具云端对话',
                 'https://api.example.invalid/v1', 'fixture-chat', ?2, ?3,
                 60000, 1, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![
            FIXTURE_CLOUD_PROVIDER,
            default_api_key_ref(FIXTURE_CLOUD_PROVIDER),
            json!({
                "chat": true,
                "streaming": true,
                "tool_calling": "native",
                "context_window": 8192
            })
            .to_string()
        ],
    )
    .map_err(|e| format!("写入夹具云端提供方失败：{e}"))?;
    Ok(())
}

/// 仅含占位假密钥的内存凭据库（不访问系统凭据库）。
pub fn fixture_cloud_credentials() -> MemoryCredentialStore {
    MemoryCredentialStore::new().with_secret(
        &default_api_key_ref(FIXTURE_CLOUD_PROVIDER),
        FIXTURE_FAKE_API_KEY,
    )
}

pub fn set_fixture_default_provider(
    conn: &mut Connection,
    provider_id: &str,
) -> Result<(), String> {
    crate::rag::settings::update_backend_settings(
        conn,
        &json!({"chat": {"default_provider_id": provider_id}}),
    )?;
    Ok(())
}

/// 写入云端提供方、授予云端授权、启用云端开关并返回带占位假密钥的内存凭据库。
pub fn enable_fixture_cloud_provider(
    conn: &mut Connection,
) -> Result<FixtureCloudProvider, String> {
    insert_fixture_cloud_provider(conn)?;
    crate::rag::settings::grant_cloud_consent(conn)?;
    crate::rag::settings::update_backend_settings(conn, &json!({"chat": {"cloud_enabled": true}}))?;
    Ok(FixtureCloudProvider {
        provider_id: FIXTURE_CLOUD_PROVIDER.to_string(),
        key_ref: default_api_key_ref(FIXTURE_CLOUD_PROVIDER),
        credentials: fixture_cloud_credentials(),
    })
}

/// 通过真实提供方闸门与凭据读取构造请求，供 `ScriptedChatTransport` 消费。
pub fn fixture_chat_request(
    conn: &Connection,
    credentials: &MemoryCredentialStore,
    provider_id: Option<&str>,
) -> Result<ChatTransportRequest, String> {
    let resolved = resolve_chat_provider(conn, credentials, provider_id, "qa")?;
    ChatTransportRequest::from_resolved_provider(
        &resolved,
        credentials,
        vec![PromptMessage::new("user", "夹具对话请求")],
        None,
        Arc::new(AtomicBool::new(false)),
    )
}

/// 单分片文本 SSE 响应：delta content + stop 结束帧 + `[DONE]`。
pub fn fixture_text_stream(content: &str) -> ScriptedResponse {
    ScriptedResponse::Stream(vec![
        ScriptedStep::frame(json!({"choices": [{"delta": {"content": content}}]}).to_string()),
        ScriptedStep::frame(
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}).to_string(),
        ),
        ScriptedStep::frame("[DONE]"),
    ])
}

pub fn collect_scripted_text(
    transport: &ScriptedChatTransport,
    request: &ChatTransportRequest,
) -> Result<String, String> {
    let mut stream = transport
        .stream_chat(request)
        .map_err(|e| format!("夹具脚本化传输失败：{e}"))?;
    let mut content = String::new();
    loop {
        match stream.next_delta() {
            Ok(Some(delta)) => content.push_str(&delta),
            Ok(None) => break,
            Err(error) => return Err(format!("夹具脚本化流读取失败：{error}")),
        }
    }
    stream
        .finish()
        .map_err(|e| format!("夹具脚本化流结束失败：{e}"))?;
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0))
            .unwrap_or_else(|e| panic!("执行夹具统计 SQL 失败：{e}"))
    }

    #[test]
    fn standard_fixture_is_self_contained_and_matches_spec() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        let report = seed_standard_fixture(&conn).expect("写入标准夹具失败");

        assert_eq!(report.schema_version, crate::db::current_schema_version());
        assert_eq!(
            report.trash_marker_applied,
            report.note_trash_table_exists
        );
        assert_eq!(
            report.note_versions_table_exists,
            table_exists(&conn, "note_versions")
        );
        assert_eq!(
            report.trash_subtrees_table_exists,
            table_exists(&conn, "trash_subtrees")
        );
        assert_eq!(
            report.ai_card_proposals_table_exists,
            table_exists(&conn, "ai_card_proposals")
        );

        assert_eq!(count(&conn, "SELECT COUNT(*) FROM courses"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM knowledge_points"), 4);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 4);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM tags"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM note_tags"), 1);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM knowledge_relations"), 1);

        let linked_notes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM notes WHERE knowledge_point_id = ?1",
                [FIXTURE_KP_LINKED],
                |row| row.get(0),
            )
            .expect("统计同知识点笔记失败");
        assert_eq!(linked_notes, 2);
        let (a_updated, b_updated): (String, String) = conn
            .query_row(
                "SELECT (SELECT updated_at FROM notes WHERE id = ?1),
                        (SELECT updated_at FROM notes WHERE id = ?2)",
                params![FIXTURE_NOTE_A, FIXTURE_NOTE_B],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取笔记更新时间失败");
        assert!(b_updated > a_updated, "笔记 B 应比 A 更新");

        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM review_cards WHERE status = 'active'"),
            5
        );
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM review_cards WHERE status = 'orphaned'"
            ),
            1
        );
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM review_states"), 6);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM review_logs"), 12);
        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM review_logs WHERE rating = 1"),
            5
        );
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM review_logs WHERE day_key >= '2026-12-15' AND day_key <= '2026-12-21'"
            ),
            11
        );

        let (new_limit, review_limit, cutoff): (i64, i64, i64) = conn
            .query_row(
                "SELECT daily_new_limit, daily_review_limit, day_cutoff_hour
                 FROM review_settings WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("读取夹具复习设置失败");
        assert_eq!(new_limit, FIXTURE_DAILY_NEW_LIMIT);
        assert_eq!(review_limit, FIXTURE_DAILY_REVIEW_LIMIT);
        assert_eq!(cutoff, FIXTURE_DAY_CUTOFF_HOUR);

        let auto_update: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'embedding.auto_update'",
                [],
                |row| row.get(0),
            )
            .expect("读取 embedding.auto_update 失败");
        assert_eq!(auto_update, "false");

        assert_eq!(fixture_day_key(FIXTURE_NOW).expect("计算夹具日 key 失败"), "2026-12-21");
        assert_eq!(
            fixture_day_key("2026-12-15T02:00:00Z").expect("计算窗口首日 key 失败"),
            FIXTURE_WINDOW_DAYS[0]
        );
        assert_eq!(fixture_now().to_rfc3339(), "2026-12-21T02:00:00+00:00");

        let note_a = parse_note_cards(FIXTURE_NOTE_A_CONTENT);
        assert!(note_a.diagnostics.is_empty());
        assert_eq!(note_a.cards.len(), 3);
        assert_eq!(note_a.cards[2].kind.as_str(), "cloze");
        assert_eq!(note_a.cards[2].cloze_index, 1);
        let note_trash = parse_note_cards(FIXTURE_NOTE_TRASH_CONTENT);
        assert!(note_trash.diagnostics.is_empty());
        assert_eq!(note_trash.cards.len(), 1);
    }

    #[test]
    fn two_file_fixtures_are_isolated_and_independent() {
        let first = open_fixture_db();
        let second = open_fixture_db();
        assert_ne!(first.db_path, second.db_path);

        {
            let conn = first.open_connection().expect("打开第一个夹具库失败");
            conn.execute("DELETE FROM notes WHERE id = ?1", [FIXTURE_NOTE_B])
                .expect("删除第一个夹具库中的笔记失败");
        }

        let conn = second.open_connection().expect("打开第二个夹具库失败");
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 4);
        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("读取外键设置失败");
        assert_eq!(foreign_keys, 1);
    }

    #[test]
    fn v6_fixture_only_contains_legacy_schema_and_data() {
        let fixture = open_v6_fixture_db();
        assert_eq!(fixture.report.schema_version, V6_SCHEMA_VERSION);
        assert!(!fixture.report.note_versions_table_exists);
        assert!(!fixture.report.note_trash_table_exists);
        assert!(!fixture.report.trash_marker_applied);
        assert!(!fixture.report.trash_subtrees_table_exists);
        assert!(!fixture.report.ai_card_proposals_table_exists);

        let conn = fixture.open_connection().expect("打开 v6 夹具库失败");
        for table in [
            "note_versions",
            "note_trash",
            "trash_subtrees",
            "ai_card_proposals",
        ] {
            assert!(
                !table_exists(&conn, table),
                "旧 v6 夹具不应包含表 {table}"
            );
        }
        assert!(table_exists(&conn, "app_settings"));
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM app_settings WHERE key = 'trash.retention_days'"
            ),
            0
        );
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM courses"), 2);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 4);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM review_cards"), 6);
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM review_logs"), 12);

        let columns = conn
            .prepare("PRAGMA table_info(app_settings)")
            .expect("读取 app_settings 表结构失败")
            .query_map([], |row| row.get::<_, String>(1))
            .expect("遍历 app_settings 列失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集 app_settings 列失败");
        assert_eq!(columns, vec!["key", "value", "updated_at"]);
    }

    #[test]
    fn ai_provider_fixtures_resolve_through_gate_and_scripted_transport() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        seed_standard_fixture(&conn).expect("写入标准夹具失败");
        insert_fixture_ollama_provider(&conn).expect("写入 Ollama 提供方失败");

        let no_credentials = MemoryCredentialStore::new();
        let ollama_request = fixture_chat_request(
            &conn,
            &no_credentials,
            Some(FIXTURE_OLLAMA_PROVIDER),
        )
        .expect("Ollama 夹具请求应通过闸门");
        assert_eq!(
            ollama_request.url,
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert!(ollama_request.bearer.is_none());

        let transport = ScriptedChatTransport::new();
        let payload = r#"{"cards":[{"type":"basic","front":"链表节点包含什么？","back":"数据域与指针域","evidence":"链表节点包含数据域与指针域。"}]}"#;
        transport.push_response(fixture_text_stream(payload));
        let collected = collect_scripted_text(&transport, &ollama_request)
            .expect("脚本化流应成功聚合");
        assert_eq!(collected, payload);
        assert_eq!(transport.requests().len(), 1);
        assert_eq!(transport.last_request().expect("缺少最近请求").model, "fixture-qwen");

        let mut conn = conn;
        insert_fixture_cloud_provider(&conn).expect("写入云端提供方失败");
        let creds = fixture_cloud_credentials();
        let denied = fixture_chat_request(&conn, &creds, Some(FIXTURE_CLOUD_PROVIDER))
            .expect_err("未授权云端时应被闸门拒绝");
        assert!(
            denied.starts_with("CONSENT_REQUIRED"),
            "意外错误：{denied}"
        );

        let cloud = enable_fixture_cloud_provider(&mut conn).expect("启用云端夹具失败");
        assert_eq!(cloud.key_ref, default_api_key_ref(FIXTURE_CLOUD_PROVIDER));
        set_fixture_default_provider(&mut conn, &cloud.provider_id).expect("设置默认提供方失败");
        let cloud_request = fixture_chat_request(&conn, &cloud.credentials, None)
            .expect("已授权云端夹具请求应通过闸门");
        assert_eq!(
            cloud_request.url,
            "https://api.example.invalid/v1/chat/completions"
        );
        assert_eq!(cloud_request.bearer.as_deref(), Some(FIXTURE_FAKE_API_KEY));

        let missing_credential = fixture_chat_request(
            &conn,
            &MemoryCredentialStore::new(),
            Some(FIXTURE_CLOUD_PROVIDER),
        )
        .expect_err("缺少假密钥凭据时应被闸门拒绝");
        assert!(
            missing_credential.starts_with("CREDENTIAL_NOT_FOUND"),
            "意外错误：{missing_credential}"
        );
    }

    #[test]
    fn assistant_mention_fixtures_cover_boundary_titles_deleted_note_and_legacy_conversation() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        seed_standard_fixture(&conn).expect("写入标准夹具失败");

        let (a_updated, b_updated): (String, String) = conn
            .query_row(
                "SELECT (SELECT updated_at FROM notes WHERE id = ?1),
                        (SELECT updated_at FROM notes WHERE id = ?2)",
                params![FIXTURE_NOTE_A, FIXTURE_NOTE_B],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取同知识点笔记时间失败");
        assert!(b_updated > a_updated, "同知识点下 B 应比 A 更新");
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM notes WHERE knowledge_point_id = 'fx-kp-linked'"
            ),
            2
        );
        assert_eq!(
            count(&conn, "SELECT COUNT(*) FROM note_trash WHERE note_id = 'fx-note-trash'"),
            1,
            "标准夹具的回收站笔记应有 note_trash 标记"
        );
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM notes WHERE id = 'fx-note-deleted'"
            ),
            0,
            "已删除笔记 ID 不应存在对应行"
        );

        seed_assistant_mention_fixtures(&conn).expect("写入提及夹具失败");
        seed_assistant_mention_fixtures(&conn).expect("重复写入提及夹具应幂等");

        assert_eq!(count(&conn, "SELECT COUNT(*) FROM notes"), 6);
        let emoji_title: String = conn
            .query_row(
                "SELECT title FROM notes WHERE id = ?1",
                [FIXTURE_MENTION_EMOJI_NOTE],
                |row| row.get(0),
            )
            .expect("读取 emoji 标题失败");
        assert_eq!(emoji_title, FIXTURE_MENTION_EMOJI_TITLE);
        assert_eq!(emoji_title.chars().count(), 7);
        assert_eq!(emoji_title.encode_utf16().count(), 8);
        assert!(emoji_title.contains(' ') && emoji_title.contains('🚀'));

        let long_title: String = conn
            .query_row(
                "SELECT title FROM notes WHERE id = ?1",
                [FIXTURE_MENTION_LONG_NOTE],
                |row| row.get(0),
            )
            .expect("读取长标题失败");
        assert_eq!(long_title, fixture_long_title(FIXTURE_MENTION_TITLE_MAX_CHARS));
        assert_eq!(long_title.chars().count(), FIXTURE_MENTION_TITLE_MAX_CHARS);
        assert_eq!(fixture_long_title(201).chars().count(), 201);

        let latest_note: String = conn
            .query_row(
                "SELECT n.id FROM notes n
                 WHERE n.knowledge_point_id = ?1
                   AND NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)
                 ORDER BY n.updated_at DESC, n.rowid DESC
                 LIMIT 1",
                [FIXTURE_KP_LINKED],
                |row| row.get(0),
            )
            .expect("读取同知识点最新笔记失败");
        assert_eq!(latest_note, FIXTURE_NOTE_B, "边界夹具不得改变 B 为最新笔记");

        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM chat_conversations WHERE id = 'fx-conv-legacy'"
            ),
            1
        );
        assert_eq!(
            count(
                &conn,
                "SELECT COUNT(*) FROM chat_messages WHERE conversation_id = 'fx-conv-legacy'"
            ),
            2
        );
        let (user_content, assistant_content): (String, String) = conn
            .query_row(
                "SELECT
                    (SELECT content FROM chat_messages WHERE id = 'fx-msg-legacy-user'),
                    (SELECT content FROM chat_messages WHERE id = 'fx-msg-legacy-assistant')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取历史会话夹具消息失败");
        assert_eq!(user_content, FIXTURE_LEGACY_USER_CONTENT);
        assert_eq!(assistant_content, FIXTURE_LEGACY_ASSISTANT_CONTENT);
        if table_exists(&conn, "chat_message_mentions") {
            assert_eq!(
                count(
                    &conn,
                    "SELECT COUNT(*) FROM chat_message_mentions WHERE conversation_id = 'fx-conv-legacy'"
                ),
                0,
                "历史会话夹具不应包含提及记录"
            );
        }
    }
}
