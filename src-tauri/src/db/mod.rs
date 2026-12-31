use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// 数据库文件名（位于 Tauri `app_data_dir()` 下）
const DATABASE_FILE_NAME: &str = "knowledge_graph.db";

/// 获取 SQLite 数据库文件的绝对路径，并确保所在目录存在。
pub fn database_path(app: &AppHandle) -> Result<PathBuf, String> {
    let app_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取应用数据目录失败：{}", e))?;

    fs::create_dir_all(&app_dir).map_err(|e| format!("创建数据库目录失败：{}", e))?;

    Ok(app_dir.join(DATABASE_FILE_NAME))
}

/// 打开指定位置的数据库连接（启用外键约束）。
///
/// `busy_timeout` 让备份 / 恢复等文件操作与正常读写短暂竞争时等待锁释放，
/// 而不是直接把「database is locked」抛给用户；外键约束保证异常数据无法绕过
/// 校验写入孤儿记录。
pub fn open_connection(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(db_path).map_err(|e| format!("打开数据库失败：{}", e))?;

    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .map_err(|e| format!("配置数据库连接失败：{}", e))?;

    Ok(conn)
}

/// 获取 SQLite 数据库连接
pub fn get_connection(app: &AppHandle) -> Result<Connection, String> {
    let db_path = database_path(app)?;
    open_connection(&db_path)
}

/// 数据库中各业务表的记录数
///
/// 首页统计与设置页的数据库信息共用同一份查询，避免两处统计口径不一致。
/// 使用 `serde(flatten)` 展开到前端对象中，字段名与 TypeScript 类型保持一致。
#[derive(Debug, Clone, Serialize)]
pub struct TableCounts {
    pub course_count: i64,
    pub knowledge_point_count: i64,
    pub note_count: i64,
    pub tag_count: i64,
    pub relation_count: i64,
}

/// 统计各业务表的数据量
pub fn table_counts(conn: &Connection) -> Result<TableCounts, String> {
    let count = |table: &str| -> Result<i64, String> {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .map_err(|e| db_error(&format!("统计数据表 {table}"), e))
    };

    let note_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM notes n
             WHERE NOT EXISTS (SELECT 1 FROM note_trash nt WHERE nt.note_id = n.id)",
            [],
            |row| row.get(0),
        )
        .map_err(|e| db_error("统计数据表 notes", e))?;

    Ok(TableCounts {
        course_count: count("courses")?,
        knowledge_point_count: count("knowledge_points")?,
        note_count,
        tag_count: count("tags")?,
        relation_count: count("knowledge_relations")?,
    })
}

/// 按顺序执行的数据库迁移。
///
/// 迁移脚本全部使用 `CREATE TABLE IF NOT EXISTS` / `INSERT OR IGNORE` 等
/// 幂等语句，因此每次启动都可以安全重放；新增结构变化时在这里追加文件，
/// 不修改已经投入使用的迁移。
const MIGRATIONS: &[(&str, &str)] = &[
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
    (
        "007_note_history_trash",
        include_str!("../../migrations/007_note_history_trash.sql"),
    ),
    (
        "008_ai_cards",
        include_str!("../../migrations/008_ai_cards.sql"),
    ),
    (
        "009_assistant_mentions",
        include_str!("../../migrations/009_assistant_mentions.sql"),
    ),
    ("010_materials", include_str!("../../migrations/010_materials.sql")),
    (
        "011_material_reading",
        include_str!("../../migrations/011_material_reading.sql"),
    ),
    (
        "012_material_links",
        include_str!("../../migrations/012_material_links.sql"),
    ),
    (
        "013_material_ocr",
        include_str!("../../migrations/013_material_ocr.sql"),
    ),
    (
        "014_material_extraction_state",
        include_str!("../../migrations/014_material_extraction_state.sql"),
    ),
    (
        "015_material_pdf_outlines",
        include_str!("../../migrations/015_material_pdf_outlines.sql"),
    ),
];

/// 按顺序重放全部幂等迁移；供应用初始化与测试共用。
pub fn run_migrations(conn: &Connection) -> Result<(), String> {
    for (name, sql) in MIGRATIONS {
        conn.execute_batch(sql)
            .map_err(|e| format!("执行数据库迁移 {name} 失败：{e}"))?;
    }
    Ok(())
}

/// 当前应用的数据库结构版本，等于已注册的迁移数量。
///
/// 云端快照元数据与 manifest 的 `schema_version` 以此为准；
/// 恢复时若快照版本高于当前值则拒绝，避免旧应用读取新结构。
#[allow(dead_code)]
pub fn current_schema_version() -> i64 {
    MIGRATIONS.len() as i64
}

/// 对指定数据库文件重放迁移并补齐默认设置；供命令与无 `AppHandle` 的恢复管线共用
pub fn initialize_database_at(db_path: &Path) -> Result<(), String> {
    let conn = open_connection(db_path)?;

    run_migrations(&conn)?;
    crate::rag::settings::ensure_defaults(&conn)?;
    let now_at = chrono::Utc::now();
    crate::review::trash::purge_expired_trash(&conn, now_at)?;
    crate::review::ai_cards::expire_stale_pending_proposals(&conn, now_at)?;
    crate::review::sync::backfill_if_needed(&conn)?;
    let now = now_at.to_rfc3339();
    crate::assistant::recovery::recover_interrupted_messages(&conn, &now)?;

    Ok(())
}

/// 初始化数据库并按顺序执行迁移
pub fn initialize_database(app: &AppHandle) -> Result<(), String> {
    let db_path = database_path(app)?;

    initialize_database_at(&db_path)?;

    println!("SQLite 数据库初始化成功！");

    Ok(())
}

/// 把底层数据库错误转换成可直接展示给用户的中文提示
pub fn db_error(context: &str, error: impl std::fmt::Display) -> String {
    format!("{context}失败：{error}")
}

/// 转义 LIKE 通配符，让用户输入的关键字按字面量匹配
pub fn escape_like(keyword: &str) -> String {
    let mut escaped = String::with_capacity(keyword.len());

    for ch in keyword.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-db-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("创建临时目录失败");
            Self { path }
        }

        fn join(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn run_migrations(conn: &Connection) {
        super::run_migrations(conn).expect("执行迁移失败");
    }

    fn seed_course_with_note(conn: &Connection) {
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
            VALUES ('n1', 'kp1', '链表笔记', '插入 O(1)', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试数据失败");
    }

    #[test]
    fn file_database_persists_across_connections() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");

        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            run_migrations(&conn);
            seed_course_with_note(&conn);
            // 连接随作用域关闭，模拟应用退出
        }

        let conn = open_connection(&db_path).expect("重新打开数据库失败");
        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.knowledge_point_count, 1);
        assert_eq!(counts.note_count, 1);

        let title: String = conn
            .query_row("SELECT title FROM notes WHERE id = 'n1'", [], |row| {
                row.get(0)
            })
            .expect("读取笔记失败");
        assert_eq!(title, "链表笔记");
    }

    #[test]
    fn migrations_are_idempotent_and_keep_data() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);

        // 模拟每次启动都重放迁移：结构不报错、数据与内置字典都不重复
        run_migrations(&conn);

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.note_count, 1);

        let types: i64 = conn
            .query_row("SELECT COUNT(*) FROM relation_types", [], |row| row.get(0))
            .expect("统计关联类型失败");
        assert_eq!(types, 5, "内置关联类型不应因重放迁移而重复");
    }

    #[test]
    fn foreign_keys_reject_orphan_rows() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);

        // 指向不存在课程的知识点必须被外键拒绝，而不是写入孤儿数据
        let orphan = conn.execute(
            "INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
             VALUES ('kp-x', 'missing', NULL, '孤儿', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        );
        assert!(orphan.is_err(), "缺少外键约束时会写入孤儿知识点");
    }

    #[test]
    fn open_connection_enables_foreign_keys_and_busy_timeout() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        let conn = open_connection(&db_path).expect("打开数据库失败");

        let foreign_keys: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("读取外键设置失败");
        assert_eq!(foreign_keys, 1);

        let busy_timeout: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("读取忙等待设置失败");
        assert_eq!(busy_timeout, 5000);
    }

    #[test]
    fn table_counts_on_empty_database_are_zero() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 0);
        assert_eq!(counts.knowledge_point_count, 0);
        assert_eq!(counts.note_count, 0);
        assert_eq!(counts.tag_count, 0);
        assert_eq!(counts.relation_count, 0);
    }

    #[test]
    fn escape_like_escapes_only_wildcards() {
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b\\c"), "a\\_b\\\\c");
        assert_eq!(escape_like("普通 关键字"), "普通 关键字");
        assert_eq!(escape_like(""), "");
    }

    const RAG_TABLES: [&str; 6] = [
        "inference_providers",
        "embedding_profiles",
        "rag_index_status",
        "rag_chunks",
        "rag_index_builds",
        "rag_dirty_sources",
    ];

    fn table_exists(conn: &Connection, table: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get::<_, i64>(0),
        )
        .expect("查询表是否存在失败")
            > 0
    }

    fn seed_rag_profile(conn: &Connection) {
        conn.execute(
            "INSERT INTO embedding_profiles
                (id, provider_id, label, model, dim, created_at, updated_at)
             VALUES ('p1', 'builtin-local-onnx', '本地索引', 'bge-small-zh-v1.5', 512,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入索引配置失败");
    }

    fn insert_chunk(
        conn: &Connection,
        id: &str,
        source_kind: &str,
        source_id: &str,
        note_id: Option<&str>,
        point_id: Option<&str>,
        course_id: Option<&str>,
        chunk_index: i64,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id,
                 note_id, knowledge_point_id, course_id, chunk_index,
                 heading, content, content_hash, embedding, token_count, updated_at)
             VALUES (?1, 'p1', 1, ?2, ?3, ?4, ?5, ?6, ?7,
                     '', '正文', 'hash', X'00000000', 1, '2026-01-01T00:00:00Z')",
            rusqlite::params![
                id,
                source_kind,
                source_id,
                note_id,
                point_id,
                course_id,
                chunk_index
            ],
        )
    }

    fn chunk_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM rag_chunks", [], |row| row.get(0))
            .expect("统计索引块失败")
    }

    #[test]
    fn migration_003_creates_rag_tables_and_builtin_seed_idempotently() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        run_migrations(&conn);

        for table in RAG_TABLES {
            assert!(table_exists(&conn, table), "缺少迁移表：{table}");
        }
        assert!(table_exists(&conn, "app_settings"));
        assert!(
            !table_exists(&conn, "inference_usage_log"),
            "用量日志表属于 P5，不在 003 中创建"
        );

        let (kind, model, capabilities, timeout_ms, enabled, is_builtin): (
            String,
            String,
            String,
            i64,
            i64,
            i64,
        ) = conn
            .query_row(
                "SELECT kind, model, capabilities, timeout_ms, enabled, is_builtin
                 FROM inference_providers WHERE id = 'builtin-local-onnx'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .expect("读取内置嵌入提供方失败");
        assert_eq!(kind, "local_onnx");
        assert_eq!(model, "bge-small-zh-v1.5");
        assert_eq!(capabilities, r#"{"embedding_dim":512}"#);
        assert_eq!(timeout_ms, 60000);
        assert_eq!(enabled, 1);
        assert_eq!(is_builtin, 1);

        let provider_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM inference_providers", [], |row| {
                row.get(0)
            })
            .expect("统计推理配置失败");
        assert_eq!(provider_count, 1, "重放迁移不应重复内置提供方");
    }

    #[test]
    fn upgrade_from_001_002_adds_rag_tables_without_losing_data() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("启用外键失败");
        for (name, sql) in &MIGRATIONS[..2] {
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("执行旧迁移 {name} 失败：{e}"));
        }
        seed_course_with_note(&conn);

        assert!(!table_exists(&conn, "embedding_profiles"));
        assert!(!table_exists(&conn, "app_settings"));

        run_migrations(&conn);
        run_migrations(&conn);

        for table in RAG_TABLES {
            assert!(table_exists(&conn, table), "旧库升级后缺少表：{table}");
        }
        assert!(table_exists(&conn, "app_settings"));

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.knowledge_point_count, 1);
        assert_eq!(counts.note_count, 1);
        let note_title: String = conn
            .query_row("SELECT title FROM notes WHERE id = 'n1'", [], |row| {
                row.get(0)
            })
            .expect("读取旧笔记失败");
        assert_eq!(note_title, "链表笔记");

        let provider_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM inference_providers", [], |row| {
                row.get(0)
            })
            .expect("统计推理配置失败");
        assert_eq!(provider_count, 1);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM embedding_profiles", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("统计索引配置失败"),
            0
        );
    }

    #[test]
    fn deleting_note_point_and_course_cascades_rag_chunks() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);
        seed_rag_profile(&conn);

        insert_chunk(
            &conn,
            "chunk-note",
            "note",
            "n1",
            Some("n1"),
            Some("kp1"),
            Some("c1"),
            0,
        )
        .expect("写入笔记块失败");
        insert_chunk(
            &conn,
            "chunk-point",
            "point",
            "kp1",
            None,
            Some("kp1"),
            Some("c1"),
            0,
        )
        .expect("写入知识点块失败");
        insert_chunk(
            &conn,
            "chunk-course",
            "course",
            "c1",
            None,
            None,
            Some("c1"),
            0,
        )
        .expect("写入课程块失败");
        assert_eq!(chunk_count(&conn), 3);

        conn.execute("DELETE FROM notes WHERE id = 'n1'", [])
            .expect("删除笔记失败");
        assert_eq!(chunk_count(&conn), 2, "删除笔记应级联清理笔记块");
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM rag_chunks WHERE id = 'chunk-note'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .expect("查询笔记块失败"),
            0
        );

        conn.execute("DELETE FROM knowledge_points WHERE id = 'kp1'", [])
            .expect("删除知识点失败");
        assert_eq!(chunk_count(&conn), 1, "删除知识点应级联清理知识点块");

        conn.execute("DELETE FROM courses WHERE id = 'c1'", [])
            .expect("删除课程失败");
        assert_eq!(chunk_count(&conn), 0, "删除课程应级联清理课程块");
    }

    #[test]
    fn rag_chunks_enforce_source_kind_id_and_uniqueness_constraints() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);
        seed_rag_profile(&conn);

        assert!(
            insert_chunk(
                &conn,
                "bad-kind",
                "tag",
                "t1",
                Some("n1"),
                Some("kp1"),
                Some("c1"),
                0
            )
            .is_err(),
            "非法 source_kind 应被 CHECK 拒绝"
        );
        assert!(
            insert_chunk(
                &conn,
                "note-missing-point",
                "note",
                "n1",
                Some("n1"),
                None,
                Some("c1"),
                0
            )
            .is_err(),
            "note 块缺少 knowledge_point_id 应被拒绝"
        );
        assert!(
            insert_chunk(
                &conn,
                "point-with-note",
                "point",
                "kp1",
                Some("n1"),
                Some("kp1"),
                Some("c1"),
                0
            )
            .is_err(),
            "point 块携带 note_id 应被拒绝"
        );
        assert!(
            insert_chunk(
                &conn,
                "course-with-point",
                "course",
                "c1",
                None,
                Some("kp1"),
                Some("c1"),
                0
            )
            .is_err(),
            "course 块携带 knowledge_point_id 应被拒绝"
        );
        assert!(
            insert_chunk(
                &conn,
                "orphan-note",
                "note",
                "missing",
                Some("missing"),
                Some("kp1"),
                Some("c1"),
                0
            )
            .is_err(),
            "引用不存在笔记的块应被外键拒绝"
        );
        assert!(
            insert_chunk(
                &conn,
                "negative-index",
                "note",
                "n1",
                Some("n1"),
                Some("kp1"),
                Some("c1"),
                -1
            )
            .is_err(),
            "负数 chunk_index 应被拒绝"
        );

        insert_chunk(
            &conn,
            "valid-note",
            "note",
            "n1",
            Some("n1"),
            Some("kp1"),
            Some("c1"),
            0,
        )
        .expect("写入合法笔记块失败");
        assert!(
            insert_chunk(
                &conn,
                "duplicate",
                "note",
                "n1",
                Some("n1"),
                Some("kp1"),
                Some("c1"),
                0
            )
            .is_err(),
            "同一配置 / 代次 / 源 / 块索引应唯一"
        );
        insert_chunk(
            &conn,
            "second-index",
            "note",
            "n1",
            Some("n1"),
            Some("kp1"),
            Some("c1"),
            1,
        )
        .expect("不同 chunk_index 应允许写入");

        // 同一块索引在另一代次中允许存在，用于切换期间隔离新旧索引
        conn.execute(
            "INSERT INTO rag_chunks
                (id, profile_id, generation, source_kind, source_id,
                 note_id, knowledge_point_id, course_id, chunk_index,
                 heading, content, content_hash, embedding, token_count, updated_at)
             VALUES ('next-gen', 'p1', 2, 'note', 'n1', 'n1', 'kp1', 'c1', 0,
                     '', '正文', 'hash', X'00000000', 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("新代次应允许写入相同块索引");
        assert_eq!(chunk_count(&conn), 3);
    }

    #[test]
    fn rag_schema_enforces_profile_status_build_and_dirty_source_rules() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);

        assert!(
            conn.execute(
                "INSERT INTO embedding_profiles
                    (id, provider_id, label, model, dim, chunk_size, chunk_overlap, created_at, updated_at)
                 VALUES ('bad-dim', 'builtin-local-onnx', '坏配置', 'm', 0, 400, 50, 't', 't')",
                [],
            )
            .is_err(),
            "dim <= 0 应被拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO embedding_profiles
                    (id, provider_id, label, model, dim, chunk_size, chunk_overlap, created_at, updated_at)
                 VALUES ('bad-overlap', 'builtin-local-onnx', '坏配置', 'm', 512, 400, 400, 't', 't')",
                [],
            )
            .is_err(),
            "chunk_overlap >= chunk_size 应被拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO embedding_profiles
                    (id, provider_id, label, model, dim, created_at, updated_at)
                 VALUES ('bad-provider', 'missing-provider', '坏配置', 'm', 512, 't', 't')",
                [],
            )
            .is_err(),
            "不存在的 provider_id 应被外键拒绝"
        );

        seed_rag_profile(&conn);
        assert!(
            conn.execute(
                "INSERT INTO rag_index_status (profile_id, status, updated_at)
                 VALUES ('p1', 'unknown', 't')",
                [],
            )
            .is_err(),
            "非法索引状态应被 CHECK 拒绝"
        );
        conn.execute(
            "INSERT INTO rag_index_status (profile_id, status, updated_at)
             VALUES ('p1', 'absent', 't')",
            [],
        )
        .expect("写入默认索引状态失败");

        assert!(
            conn.execute(
                "INSERT INTO rag_index_builds
                    (id, profile_id, generation, mode, status, started_at, updated_at)
                 VALUES ('b1', 'p1', 1, 'invalid-mode', 'running', 't', 't')",
                [],
            )
            .is_err(),
            "非法构建模式应被拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO rag_index_builds
                    (id, profile_id, generation, mode, status, started_at, updated_at)
                 VALUES ('b2', 'p1', 1, 'full', 'invalid-status', 't', 't')",
                [],
            )
            .is_err(),
            "非法构建状态应被拒绝"
        );

        assert!(
            conn.execute(
                "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
                 VALUES ('p1', 'tag', 't1', 't1')",
                [],
            )
            .is_err(),
            "非法脏源类型应被拒绝"
        );
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES ('p1', 'note', 'n1', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入脏源失败");
        assert!(
            conn.execute(
                "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
                 VALUES ('p1', 'note', 'n1', '2026-01-02T00:00:00Z')",
                [],
            )
            .is_err(),
            "重复脏源应被联合主键拒绝"
        );
        conn.execute(
            "INSERT INTO rag_dirty_sources (profile_id, source_kind, source_id, created_at)
             VALUES ('p1', 'note', 'n1', '2026-01-02T00:00:00Z')
             ON CONFLICT(profile_id, source_kind, source_id)
             DO UPDATE SET created_at = excluded.created_at",
            [],
        )
        .expect("脏源 upsert 失败");
        let (dirty_count, created_at): (i64, String) = conn
            .query_row(
                "SELECT COUNT(*), MAX(created_at) FROM rag_dirty_sources
                 WHERE profile_id = 'p1' AND source_kind = 'note' AND source_id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取脏源失败");
        assert_eq!(dirty_count, 1);
        assert_eq!(created_at, "2026-01-02T00:00:00Z");

        assert!(
            conn.execute(
                "DELETE FROM inference_providers WHERE id = 'builtin-local-onnx'",
                []
            )
            .is_err(),
            "仍被索引配置引用的推理配置不可删除"
        );
        conn.execute("DELETE FROM embedding_profiles WHERE id = 'p1'", [])
            .expect("删除索引配置失败");
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM rag_index_status", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("统计索引状态失败"),
            0,
            "删除索引配置应级联清理状态"
        );
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM rag_dirty_sources", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("统计脏源失败"),
            0,
            "删除索引配置应级联清理脏源"
        );
    }

    const CLOUD_BACKUP_TABLES: [&str; 4] = [
        "cloud_backup_configs",
        "cloud_backup_status",
        "cloud_backup_runs",
        "cloud_backup_snapshots",
    ];

    const CLOUD_BACKUP_INDEXES: [&str; 2] = [
        "idx_cloud_backup_runs_config",
        "idx_cloud_backup_snapshots_config",
    ];

    fn index_exists(conn: &Connection, index: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [index],
            |row| row.get::<_, i64>(0),
        )
        .expect("查询索引是否存在失败")
            > 0
    }

    fn table_row_count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("统计表记录失败")
    }

    #[test]
    fn current_schema_version_tracks_migrations() {
        assert_eq!(MIGRATIONS.len(), 15);
        assert_eq!(current_schema_version(), 15);
        assert_eq!(current_schema_version(), MIGRATIONS.len() as i64);
        assert_eq!(MIGRATIONS[3].0, "004_cloud_backup");
        assert_eq!(MIGRATIONS[4].0, "005_spaced_repetition");
        assert_eq!(MIGRATIONS[5].0, "006_assistant");
        assert_eq!(MIGRATIONS[6].0, "007_note_history_trash");
        assert_eq!(MIGRATIONS[7].0, "008_ai_cards");
        assert_eq!(MIGRATIONS[8].0, "009_assistant_mentions");
        assert_eq!(MIGRATIONS[9].0, "010_materials");
        assert_eq!(MIGRATIONS[10].0, "011_material_reading");
        assert_eq!(MIGRATIONS[11].0, "012_material_links");
        assert_eq!(MIGRATIONS[12].0, "013_material_ocr");
        assert_eq!(MIGRATIONS[13].0, "014_material_extraction_state");
        assert_eq!(MIGRATIONS[14].0, "015_material_pdf_outlines");
    }

    #[test]
    fn v9_upgrade_adds_materials_without_changing_existing_courses() {
        let conn = Connection::open_in_memory().unwrap();
        for (_, sql) in &MIGRATIONS[..9] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute("INSERT INTO courses VALUES ('old','旧课程','','t','t')", []).unwrap();
        assert!(!table_exists(&conn, "materials"));
        super::run_migrations(&conn).unwrap();
        super::run_migrations(&conn).unwrap();
        assert!(table_exists(&conn, "materials"));
        assert!(table_exists(&conn, "material_gc"));
        assert_eq!(conn.query_row("SELECT name FROM courses WHERE id='old'", [], |r|r.get::<_,String>(0)).unwrap(), "旧课程");
    }

    #[test]
    fn v10_upgrade_adds_material_reading_tables_and_preserves_materials() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for (_, sql) in &MIGRATIONS[..10] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO courses VALUES ('c1','课程','','t','t');
             INSERT INTO materials
                 (id, course_id, name, original, kind, size, digest, created_at, updated_at)
             VALUES ('m1','c1','讲义.pdf','讲义.pdf','pdf',10,
                     'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','t','t');",
        )
        .unwrap();
        assert!(!table_exists(&conn, "material_sections"));
        assert!(!table_exists(&conn, "material_reading_progress"));
        super::run_migrations(&conn).unwrap();
        super::run_migrations(&conn).unwrap();
        for table in [
            "material_sections",
            "material_index_state",
            "material_reading_progress",
            "material_bookmarks",
            "material_note_drafts",
        ] {
            assert!(table_exists(&conn, table), "缺少资料阅读表：{table}");
        }
        assert_eq!(table_row_count(&conn, "materials"), 1);
        // 迁移后的附属表随资料删除级联清理
        conn.execute(
            "INSERT INTO material_note_drafts (material_id, content, updated_at) VALUES ('m1','草稿','t')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM materials WHERE id='m1'", []).unwrap();
        assert_eq!(table_row_count(&conn, "material_note_drafts"), 0);
    }

    #[test]
    fn v12_upgrade_preserves_native_and_recognized_sections_on_replay() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for (_,sql) in &MIGRATIONS[..12] { conn.execute_batch(sql).unwrap(); }
        conn.execute_batch("INSERT INTO courses VALUES('c','课程','','t','t');
            INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
            VALUES('m','c','讲义','a','pdf',1,'hash','t','t');
            INSERT INTO material_sections VALUES('m',0,'page:1','标题','原文',1,'t');").unwrap();
        assert!(!table_exists(&conn, "material_ocr_pages"));
        super::run_migrations(&conn).unwrap();
        conn.execute("INSERT INTO material_ocr_pages VALUES('m',2,'识别','t')", []).unwrap();
        super::run_migrations(&conn).unwrap();
        assert_eq!(table_row_count(&conn, "material_search_sections"), 2);
        conn.execute("DELETE FROM materials WHERE id='m'", []).unwrap();
        assert_eq!(table_row_count(&conn, "material_ocr_pages"), 0);
    }

    #[test]
    fn v11_upgrade_adds_material_link_tables_and_preserves_reading_state() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for (_, sql) in &MIGRATIONS[..11] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO courses VALUES ('c1','课程','','t','t');
             INSERT INTO knowledge_points VALUES ('k1','c1',NULL,'导数','','t','t');
             INSERT INTO materials
                 (id, course_id, name, original, kind, size, digest, created_at, updated_at)
             VALUES ('m1','c1','讲义.md','讲义.md','md',10,
                     'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','t','t');
             INSERT INTO material_reading_progress (material_id, locator, zoom, updated_at)
             VALUES ('m1','offset:3',1.25,'t');
             INSERT INTO material_bookmarks (id, material_id, title, locator, created_at)
             VALUES ('b1','m1','重点','offset:3','t');",
        )
        .unwrap();
        assert!(!table_exists(&conn, "material_knowledge_points"));
        assert!(!table_exists(&conn, "material_tags"));
        assert!(!table_exists(&conn, "material_excerpts"));
        super::run_migrations(&conn).unwrap();
        super::run_migrations(&conn).unwrap();
        for table in ["material_knowledge_points", "material_tags", "material_excerpts"] {
            assert!(table_exists(&conn, table), "缺少资料关联表：{table}");
        }
        assert_eq!(table_row_count(&conn, "material_reading_progress"), 1);
        assert_eq!(table_row_count(&conn, "material_bookmarks"), 1);
        conn.execute(
            "INSERT INTO material_knowledge_points
                 (material_id, knowledge_point_id, locator, end_locator, created_at)
             VALUES ('m1','k1','offset:0','offset:3','t')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO material_excerpts
                 (id, material_id, knowledge_point_id, locator, quote, created_at, updated_at)
             VALUES ('e1','m1','k1','offset:0','摘录','t','t')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM knowledge_points WHERE id='k1'", []).unwrap();
        assert_eq!(table_row_count(&conn, "material_knowledge_points"), 0);
        assert_eq!(table_row_count(&conn, "material_excerpts"), 1);
        let kp: Option<String> = conn
            .query_row("SELECT knowledge_point_id FROM material_excerpts WHERE id='e1'", [], |r| r.get(0))
            .unwrap();
        assert!(kp.is_none());
        conn.execute("DELETE FROM materials WHERE id='m1'", []).unwrap();
        assert_eq!(table_row_count(&conn, "material_excerpts"), 0);
    }

    #[test]
    fn migration_009_creates_mentions_table_idempotently_and_upgrades_v8() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("启用外键失败");
        for (name, sql) in &MIGRATIONS[..8] {
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("执行旧迁移 {name} 失败：{e}"));
        }
        assert!(!table_exists(&conn, "chat_message_mentions"));

        run_migrations(&conn);
        run_migrations(&conn);

        assert!(table_exists(&conn, "chat_message_mentions"));
        assert!(index_exists(&conn, "idx_chat_message_mentions_message"));
        assert!(index_exists(&conn, "idx_chat_message_mentions_conversation"));
        assert_eq!(table_row_count(&conn, "chat_message_mentions"), 0);
    }

    #[test]
    fn migration_004_creates_cloud_backup_tables_and_indexes_idempotently() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        run_migrations(&conn);

        for table in CLOUD_BACKUP_TABLES {
            assert!(table_exists(&conn, table), "缺少云端备份表：{table}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .expect("统计表数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建表：{table}");
        }

        for index in CLOUD_BACKUP_INDEXES {
            assert!(index_exists(&conn, index), "缺少云端备份索引：{index}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [index],
                    |row| row.get(0),
                )
                .expect("统计索引数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建索引：{index}");
        }

        for table in CLOUD_BACKUP_TABLES {
            assert_eq!(
                table_row_count(&conn, table),
                0,
                "迁移不应写入云端备份种子数据：{table}"
            );
        }
    }

    #[test]
    fn upgrade_from_001_003_adds_cloud_backup_tables_without_losing_data() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("启用外键失败");
        for (name, sql) in &MIGRATIONS[..3] {
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("执行旧迁移 {name} 失败：{e}"));
        }
        seed_course_with_note(&conn);
        seed_rag_profile(&conn);
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES ('embedding.active_profile_id', '\"p1\"', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入旧设置失败");

        for table in CLOUD_BACKUP_TABLES {
            assert!(!table_exists(&conn, table), "旧库不应提前存在表：{table}");
        }

        run_migrations(&conn);
        run_migrations(&conn);

        for table in CLOUD_BACKUP_TABLES {
            assert!(table_exists(&conn, table), "旧库升级后缺少表：{table}");
        }
        for index in CLOUD_BACKUP_INDEXES {
            assert!(index_exists(&conn, index), "旧库升级后缺少索引：{index}");
        }

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.knowledge_point_count, 1);
        assert_eq!(counts.note_count, 1);

        let note_title: String = conn
            .query_row("SELECT title FROM notes WHERE id = 'n1'", [], |row| {
                row.get(0)
            })
            .expect("读取旧笔记失败");
        assert_eq!(note_title, "链表笔记");

        let active_profile: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'embedding.active_profile_id'",
                [],
                |row| row.get(0),
            )
            .expect("读取旧设置失败");
        assert_eq!(active_profile, "\"p1\"");
        assert_eq!(table_row_count(&conn, "embedding_profiles"), 1);
        assert_eq!(table_row_count(&conn, "inference_providers"), 1);
        assert_eq!(table_row_count(&conn, "cloud_backup_configs"), 0);
    }

    #[test]
    fn cloud_backup_constraints_foreign_keys_and_cascade_delete() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);

        conn.execute(
            "INSERT INTO cloud_backup_configs
                (id, provider, label, endpoint, created_at, updated_at)
             VALUES ('cfg-1', 'folder', '默认备份', 'D:\\Backup',
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("写入默认配置失败");

        let (provider, remote_path, encryption_mode, enabled, interval_minutes, retention_count, retention_days, include_rag_index, timeout_ms, allow_insecure_http): (String, String, String, i64, i64, i64, i64, i64, i64, i64) = conn
            .query_row(
                "SELECT provider, remote_path, encryption_mode, enabled, interval_minutes,
                        retention_count, retention_days, include_rag_index, timeout_ms,
                        allow_insecure_http
                 FROM cloud_backup_configs WHERE id = 'cfg-1'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                    ))
                },
            )
            .expect("读取默认配置失败");
        assert_eq!(provider, "folder");
        assert_eq!(remote_path, "knowledge-graph-notes");
        assert_eq!(encryption_mode, "age_passphrase");
        assert_eq!(enabled, 0);
        assert_eq!(interval_minutes, 60);
        assert_eq!(retention_count, 10);
        assert_eq!(retention_days, 7);
        assert_eq!(include_rag_index, 0);
        assert_eq!(timeout_ms, 60000);
        assert_eq!(allow_insecure_http, 0);

        let invalid_configs = [
            ("bad-provider", "dropbox", "age_passphrase", 0, 60, 10, 7, 0, 60000, 0),
            ("bad-encryption", "folder", "plain", 0, 60, 10, 7, 0, 60000, 0),
            ("bad-enabled", "folder", "age_passphrase", 2, 60, 10, 7, 0, 60000, 0),
            ("bad-interval", "folder", "age_passphrase", 0, 4, 10, 7, 0, 60000, 0),
            ("bad-count", "folder", "age_passphrase", 0, 60, 0, 7, 0, 60000, 0),
            ("bad-days", "folder", "age_passphrase", 0, 60, 10, -1, 0, 60000, 0),
            ("bad-rag", "folder", "age_passphrase", 0, 60, 10, 7, 2, 60000, 0),
            ("bad-timeout", "folder", "age_passphrase", 0, 60, 10, 7, 0, 999, 0),
            ("bad-insecure", "folder", "age_passphrase", 0, 60, 10, 7, 0, 60000, 2),
        ];
        for (id, provider, mode, enabled, interval, count, days, rag, timeout, insecure) in
            invalid_configs
        {
            let result = conn.execute(
                "INSERT INTO cloud_backup_configs
                    (id, provider, label, endpoint, encryption_mode, enabled, interval_minutes,
                     retention_count, retention_days, include_rag_index, timeout_ms,
                     allow_insecure_http, created_at, updated_at)
                 VALUES (?1, ?2, '坏配置', 'D:\\Backup', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 't', 't')",
                rusqlite::params![id, provider, mode, enabled, interval, count, days, rag, timeout, insecure],
            );
            assert!(result.is_err(), "非法配置应被 CHECK 拒绝：{id}");
        }

        // schema 仍保留 s3 与 aes_gcm 占位（由命令层返回 UNSUPPORTED_PROVIDER / 校验错误）
        conn.execute(
            "INSERT INTO cloud_backup_configs
                (id, provider, label, endpoint, encryption_mode, created_at, updated_at)
             VALUES ('cfg-s3', 's3', 'S3 占位', 'https://s3.example.com', 'aes_gcm', 't', 't')",
            [],
        )
        .expect("schema 应保留 s3 / aes_gcm 占位");
        conn.execute("DELETE FROM cloud_backup_configs WHERE id = 'cfg-s3'", [])
            .expect("删除占位配置失败");

        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_status (config_id, updated_at) VALUES ('missing', 't')",
                [],
            )
            .is_err(),
            "孤儿状态应被外键拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_status (config_id, retry_count, updated_at)
                 VALUES ('cfg-1', -1, 't')",
                [],
            )
            .is_err(),
            "负数 retry_count 应被 CHECK 拒绝"
        );
        conn.execute(
            "INSERT INTO cloud_backup_status (config_id, updated_at) VALUES ('cfg-1', 't')",
            [],
        )
        .expect("写入状态失败");
        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_status (config_id, updated_at) VALUES ('cfg-1', 't')",
                [],
            )
            .is_err(),
            "同一配置状态主键应唯一"
        );

        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES ('run-bad-trigger', 'cfg-1', 'auto', 'running', 't')",
                [],
            )
            .is_err(),
            "非法 trigger 应被 CHECK 拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES ('run-bad-status', 'cfg-1', 'manual', 'done', 't')",
                [],
            )
            .is_err(),
            "非法运行状态应被 CHECK 拒绝"
        );
        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES ('run-orphan', 'missing', 'manual', 'running', 't')",
                [],
            )
            .is_err(),
            "孤儿运行记录应被外键拒绝"
        );
        for (id, trigger) in [
            ("run-manual", "manual"),
            ("run-startup", "startup"),
            ("run-schedule", "schedule"),
            ("run-retry", "retry"),
        ] {
            conn.execute(
                "INSERT INTO cloud_backup_runs (id, config_id, trigger, status, started_at)
                 VALUES (?1, 'cfg-1', ?2, 'running', 't')",
                rusqlite::params![id, trigger],
            )
            .unwrap_or_else(|e| panic!("合法触发方式应允许：{trigger}: {e}"));
        }

        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_snapshots
                    (config_id, snapshot_id, remote_key, file_hash, content_fingerprint,
                     size_bytes, created_at, uploaded_at)
                 VALUES ('missing', 'snap-1', 'devices/d/snapshots/a.db.age', 'hash', 'fp', 1, 't', 't')",
                [],
            )
            .is_err(),
            "孤儿快照缓存应被外键拒绝"
        );
        conn.execute(
            "INSERT INTO cloud_backup_snapshots
                (config_id, snapshot_id, remote_key, file_hash, content_fingerprint,
                 size_bytes, created_at, uploaded_at)
             VALUES ('cfg-1', 'snap-1', 'devices/d/snapshots/a.db.age', 'hash', 'fp', 1, 't', 't')",
            [],
        )
        .expect("写入快照缓存失败");
        assert!(
            conn.execute(
                "INSERT INTO cloud_backup_snapshots
                    (config_id, snapshot_id, remote_key, file_hash, content_fingerprint,
                     size_bytes, created_at, uploaded_at)
                 VALUES ('cfg-1', 'snap-1', 'devices/d/snapshots/b.db.age', 'hash', 'fp', 1, 't', 't')",
                [],
            )
            .is_err(),
            "同一配置下快照 ID 应唯一"
        );

        // 重放迁移不改变已有云端备份数据
        super::run_migrations(&conn).expect("重放迁移失败");
        assert_eq!(table_row_count(&conn, "cloud_backup_configs"), 1);
        assert_eq!(table_row_count(&conn, "cloud_backup_status"), 1);
        assert_eq!(table_row_count(&conn, "cloud_backup_runs"), 4);
        assert_eq!(table_row_count(&conn, "cloud_backup_snapshots"), 1);

        conn.execute("DELETE FROM cloud_backup_configs WHERE id = 'cfg-1'", [])
            .expect("删除配置失败");
        for table in CLOUD_BACKUP_TABLES {
            assert_eq!(
                table_row_count(&conn, table),
                0,
                "删除配置应级联清理 {table}"
            );
        }
    }

    const REVIEW_TABLES: [&str; 4] = [
        "review_settings",
        "review_cards",
        "review_states",
        "review_logs",
    ];

    const REVIEW_INDEXES: [&str; 7] = [
        "idx_review_cards_active_slot",
        "idx_review_cards_note_status",
        "idx_review_cards_front_hash",
        "idx_review_states_phase_due",
        "idx_review_logs_card_time",
        "idx_review_logs_day_phase",
        "idx_review_logs_reviewed_at",
    ];

    fn insert_review_card(
        conn: &Connection,
        id: &str,
        note_id: &str,
        kind: &str,
        cloze_index: i64,
        block_index: i64,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO review_cards
                (id, note_id, kind, cloze_index, block_index, front_md, back_md,
                 content_hash, front_hash, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '正面', '背面',
                     'content-hash', 'front-hash', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, note_id, kind, cloze_index, block_index],
        )
    }

    fn insert_review_state_new(conn: &Connection, card_id: &str) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO review_states (card_id, updated_at)
             VALUES (?1, '2026-01-01T00:00:00Z')",
            [card_id],
        )
    }

    fn insert_review_log(
        conn: &Connection,
        id: &str,
        card_id: &str,
        request_id: &str,
        rating: i64,
        phase_before: &str,
        phase_after: &str,
        duration_ms: Option<i64>,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO review_logs
                (id, card_id, request_id, session_id, rating, phase_before, phase_after,
                 reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                 state_before, state_after, model_version, parameters_hash)
             VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6,
                     '2026-12-19T10:00:00Z', '2026-12-19', 0.0, 1.0, ?7,
                     NULL, '{\"phase\":\"review\"}', 'fsrs-7', 'parameters-hash')",
            rusqlite::params![
                id,
                card_id,
                request_id,
                rating,
                phase_before,
                phase_after,
                duration_ms
            ],
        )
    }

    #[test]
    fn migration_005_creates_review_tables_and_indexes_idempotently() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        run_migrations(&conn);

        for table in REVIEW_TABLES {
            assert!(table_exists(&conn, table), "缺少复习表：{table}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .expect("统计表数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建表：{table}");
        }

        for index in REVIEW_INDEXES {
            assert!(index_exists(&conn, index), "缺少复习索引：{index}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [index],
                    |row| row.get(0),
                )
                .expect("统计索引数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建索引：{index}");
        }

        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        assert_eq!(table_row_count(&conn, "review_cards"), 0);
        assert_eq!(table_row_count(&conn, "review_states"), 0);
        assert_eq!(table_row_count(&conn, "review_logs"), 0);
    }

    #[test]
    fn upgrade_from_001_004_adds_review_tables_without_losing_data() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("启用外键失败");
        for (name, sql) in &MIGRATIONS[..4] {
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("执行旧迁移 {name} 失败：{e}"));
        }
        seed_course_with_note(&conn);

        for table in REVIEW_TABLES {
            assert!(!table_exists(&conn, table), "旧库不应提前存在表：{table}");
        }

        run_migrations(&conn);
        run_migrations(&conn);

        for table in REVIEW_TABLES {
            assert!(table_exists(&conn, table), "旧库升级后缺少表：{table}");
        }
        for index in REVIEW_INDEXES {
            assert!(index_exists(&conn, index), "旧库升级后缺少索引：{index}");
        }

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.knowledge_point_count, 1);
        assert_eq!(counts.note_count, 1);

        let (title, content): (String, String) = conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取旧笔记失败");
        assert_eq!(title, "链表笔记");
        assert_eq!(content, "插入 O(1)");

        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        assert_eq!(table_row_count(&conn, "review_cards"), 0);
        assert_eq!(table_row_count(&conn, "review_states"), 0);
        assert_eq!(table_row_count(&conn, "review_logs"), 0);
    }

    #[test]
    fn review_settings_default_row_and_constraints() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);

        assert_eq!(table_row_count(&conn, "review_settings"), 1);

        let (
            desired_retention,
            daily_new_limit,
            daily_review_limit,
            day_cutoff_hour,
            again_delay_minutes,
            max_interval_days,
            model_version,
            fsrs_parameters,
            updated_at,
        ): (
            f64,
            i64,
            i64,
            i64,
            i64,
            i64,
            String,
            Option<String>,
            String,
        ) = conn
            .query_row(
                "SELECT desired_retention, daily_new_limit, daily_review_limit,
                        day_cutoff_hour, again_delay_minutes, max_interval_days,
                        model_version, fsrs_parameters, updated_at
                 FROM review_settings WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                    ))
                },
            )
            .expect("读取默认复习设置失败");
        assert!((desired_retention - 0.9).abs() < 1e-9);
        assert_eq!(daily_new_limit, 20);
        assert_eq!(daily_review_limit, 200);
        assert_eq!(day_cutoff_hour, 4);
        assert_eq!(again_delay_minutes, 10);
        assert_eq!(max_interval_days, 36500);
        assert_eq!(model_version, "fsrs-7");
        assert_eq!(fsrs_parameters, None);
        assert_eq!(updated_at, "2026-01-01T00:00:00Z");

        assert!(
            conn.execute(
                "INSERT INTO review_settings (id, updated_at) VALUES (2, 't')",
                [],
            )
            .is_err(),
            "review_settings 仅允许 id = 1 单行"
        );

        let invalid_updates = [
            "UPDATE review_settings SET desired_retention = 0.69 WHERE id = 1",
            "UPDATE review_settings SET desired_retention = 0.98 WHERE id = 1",
            "UPDATE review_settings SET daily_new_limit = -1 WHERE id = 1",
            "UPDATE review_settings SET daily_review_limit = -1 WHERE id = 1",
            "UPDATE review_settings SET day_cutoff_hour = 24 WHERE id = 1",
            "UPDATE review_settings SET day_cutoff_hour = -1 WHERE id = 1",
            "UPDATE review_settings SET again_delay_minutes = 0 WHERE id = 1",
            "UPDATE review_settings SET again_delay_minutes = 181 WHERE id = 1",
            "UPDATE review_settings SET max_interval_days = 0 WHERE id = 1",
            "UPDATE review_settings SET model_version = 'fsrs-8' WHERE id = 1",
        ];
        for sql in invalid_updates {
            assert!(
                conn.execute(sql, []).is_err(),
                "非法设置应被 CHECK 拒绝：{sql}"
            );
        }

        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        let retained: f64 = conn
            .query_row(
                "SELECT desired_retention FROM review_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .expect("读取设置失败");
        assert!((retained - 0.9).abs() < 1e-9);
    }

    #[test]
    fn review_cards_constraints_and_active_slot_uniqueness() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);

        let insert_card = |id: &str,
                           note_id: &str,
                           kind: &str,
                           cloze_index: i64,
                           block_index: i64,
                           status: &str,
                           orphaned_at: Option<&str>,
                           front_md: &str,
                           back_md: &str|
         -> rusqlite::Result<usize> {
            conn.execute(
                "INSERT INTO review_cards
                    (id, note_id, kind, cloze_index, block_index, front_md, back_md,
                     content_hash, front_hash, status, orphaned_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'ch', 'fh', ?8, ?9, 't', 't')",
                rusqlite::params![
                    id,
                    note_id,
                    kind,
                    cloze_index,
                    block_index,
                    front_md,
                    back_md,
                    status,
                    orphaned_at
                ],
            )
        };

        let invalid_cards: [(&str, &str, &str, i64, i64, &str, Option<&str>, &str, &str); 11] = [
            ("bad-kind", "n1", "image", 0, 0, "active", None, "正面", "背面"),
            ("basic-cloze", "n1", "basic", 1, 0, "active", None, "正面", "背面"),
            ("cloze-zero", "n1", "cloze", 0, 0, "active", None, "正面", "背面"),
            ("cloze-100", "n1", "cloze", 100, 0, "active", None, "正面", "背面"),
            ("neg-block", "n1", "basic", 0, -1, "active", None, "正面", "背面"),
            ("empty-front", "n1", "basic", 0, 0, "active", None, "   ", "背面"),
            ("empty-back", "n1", "basic", 0, 0, "active", None, "正面", " "),
            ("bad-status", "n1", "basic", 0, 0, "archived", None, "正面", "背面"),
            (
                "orphan-no-time",
                "n1",
                "basic",
                0,
                0,
                "orphaned",
                None,
                "正面",
                "背面",
            ),
            (
                "active-with-time",
                "n1",
                "basic",
                0,
                0,
                "active",
                Some("2026-01-01T00:00:00Z"),
                "正面",
                "背面",
            ),
            ("missing-note", "missing", "basic", 0, 0, "active", None, "正面", "背面"),
        ];
        for (id, note_id, kind, cloze_index, block_index, status, orphaned_at, front, back) in
            invalid_cards
        {
            assert!(
                insert_card(
                    id,
                    note_id,
                    kind,
                    cloze_index,
                    block_index,
                    status,
                    orphaned_at,
                    front,
                    back
                )
                .is_err(),
                "非法卡片应被拒绝：{id}"
            );
        }

        insert_card(
            "c1",
            "n1",
            "basic",
            0,
            0,
            "active",
            None,
            "正面",
            "背面",
        )
        .expect("写入合法卡片失败");
        assert!(
            insert_card(
                "c2",
                "n1",
                "basic",
                0,
                0,
                "active",
                None,
                "正面",
                "背面"
            )
            .is_err(),
            "活动槽部分唯一索引应拒绝重复 active 同槽"
        );

        conn.execute(
            "UPDATE review_cards
             SET status = 'orphaned', orphaned_at = '2026-01-01T00:00:00Z'
             WHERE id = 'c1'",
            [],
        )
        .expect("将卡片置为孤儿失败");
        insert_card(
            "c2",
            "n1",
            "basic",
            0,
            0,
            "active",
            None,
            "新正面",
            "新背面",
        )
        .expect("孤儿不占活动槽，应允许插入同槽 active 卡");
        insert_card(
            "c3",
            "n1",
            "basic",
            0,
            1,
            "active",
            None,
            "另一块",
            "背面",
        )
        .expect("不同 block_index 应允许同时 active");
        insert_card("c4", "n1", "cloze", 1, 0, "active", None, "挖空", "背面")
            .expect("合法 cloze 卡应允许写入");
        insert_card(
            "c5",
            "n1",
            "cloze",
            1,
            0,
            "orphaned",
            Some("2026-01-01T00:00:00Z"),
            "孤儿挖空",
            "背面",
        )
        .expect("孤儿卡不参与唯一索引，应允许占同槽");
        assert!(
            insert_card("c6", "n1", "cloze", 1, 0, "active", None, "重复挖空", "背面")
                .is_err(),
            "重复 active cloze 同槽应被拒绝"
        );
    }

    #[test]
    fn review_states_constraints_and_foreign_keys() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);
        insert_review_card(&conn, "c1", "n1", "basic", 0, 0).expect("写入卡片失败");
        insert_review_card(&conn, "c2", "n1", "basic", 0, 1).expect("写入卡片失败");
        insert_review_card(&conn, "c3", "n1", "cloze", 1, 0).expect("写入卡片失败");

        insert_review_state_new(&conn, "c1").expect("写入默认 new 状态失败");

        let insert_state = |card_id: &str,
                            phase: &str,
                            due_at: Option<&str>,
                            last_reviewed_at: Option<&str>,
                            stability: Option<f64>,
                            stability_fast: Option<f64>,
                            difficulty: Option<f64>,
                            interval_days: f64,
                            reps: i64,
                            lapses: i64,
                            model_version: &str|
         -> rusqlite::Result<usize> {
            conn.execute(
                "INSERT INTO review_states
                    (card_id, phase, due_at, last_reviewed_at, stability, stability_fast,
                     difficulty, interval_days, reps, lapses, model_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 't')",
                rusqlite::params![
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
                    model_version
                ],
            )
        };

        assert!(
            insert_state(
                "c2",
                "paused",
                None,
                None,
                None,
                None,
                None,
                0.0,
                0,
                0,
                "fsrs-7"
            )
            .is_err(),
            "非法 phase 应被 CHECK 拒绝"
        );
        assert!(
            insert_state(
                "c2",
                "new",
                Some("2026-12-20T04:00:00Z"),
                None,
                None,
                None,
                None,
                0.0,
                0,
                0,
                "fsrs-7"
            )
            .is_err(),
            "new 状态携带 due_at 应被拒绝"
        );
        assert!(
            insert_state(
                "c2",
                "new",
                None,
                None,
                None,
                None,
                None,
                0.0,
                1,
                0,
                "fsrs-7"
            )
            .is_err(),
            "new 状态 reps 非 0 应被拒绝"
        );
        assert!(
            insert_state(
                "c2",
                "review",
                Some("2026-12-20T04:00:00Z"),
                None,
                Some(3.0),
                Some(3.0),
                Some(3.5),
                1.0,
                1,
                0,
                "fsrs-7"
            )
            .is_err(),
            "非 new 状态缺少 last_reviewed_at 应被拒绝"
        );

        insert_state(
            "c2",
            "review",
            Some("2026-12-20T04:00:00Z"),
            Some("2026-12-19T10:00:00Z"),
            Some(3.9),
            Some(3.1),
            Some(3.5),
            4.0,
            1,
            0,
            "fsrs-7",
        )
        .expect("写入合法 review 状态失败");

        let invalid_non_new_states: [(&str, &str, Option<f64>, Option<f64>, Option<f64>, i64, i64, f64, &str); 8] = [
            (
                "bad-difficulty",
                "review",
                Some(3.9),
                Some(3.1),
                Some(10.5),
                1,
                0,
                4.0,
                "fsrs-7",
            ),
            (
                "zero-stability",
                "review",
                Some(0.0),
                Some(3.1),
                Some(3.5),
                1,
                0,
                4.0,
                "fsrs-7",
            ),
            (
                "zero-stability-fast",
                "review",
                Some(3.9),
                Some(0.0),
                Some(3.5),
                1,
                0,
                4.0,
                "fsrs-7",
            ),
            (
                "bad-model",
                "review",
                Some(3.9),
                Some(3.1),
                Some(3.5),
                1,
                0,
                4.0,
                "fsrs-8",
            ),
            (
                "neg-interval",
                "review",
                Some(3.9),
                Some(3.1),
                Some(3.5),
                1,
                0,
                -1.0,
                "fsrs-7",
            ),
            (
                "neg-reps",
                "review",
                Some(3.9),
                Some(3.1),
                Some(3.5),
                -1,
                0,
                4.0,
                "fsrs-7",
            ),
            (
                "neg-lapses",
                "review",
                Some(3.9),
                Some(3.1),
                Some(3.5),
                1,
                -1,
                4.0,
                "fsrs-7",
            ),
            (
                "learning-missing-memory",
                "learning",
                Some(3.9),
                None,
                Some(3.5),
                1,
                0,
                4.0,
                "fsrs-7",
            ),
        ];
        for (
            label,
            phase,
            stability,
            stability_fast,
            difficulty,
            reps,
            lapses,
            interval,
            model,
        ) in invalid_non_new_states
        {
            assert!(
                insert_state(
                    "c3",
                    phase,
                    Some("2026-12-20T04:00:00Z"),
                    Some("2026-12-19T10:00:00Z"),
                    stability,
                    stability_fast,
                    difficulty,
                    interval,
                    reps,
                    lapses,
                    model,
                )
                .is_err(),
                "非法状态应被拒绝：{label}"
            );
        }

        assert!(
            insert_state(
                "missing",
                "new",
                None,
                None,
                None,
                None,
                None,
                0.0,
                0,
                0,
                "fsrs-7"
            )
            .is_err(),
            "引用不存在卡片的复习状态应被外键拒绝"
        );
    }

    #[test]
    fn review_logs_constraints_and_request_uniqueness() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);
        insert_review_card(&conn, "c1", "n1", "basic", 0, 0).expect("写入卡片失败");

        insert_review_log(&conn, "l1", "c1", "req-1", 3, "new", "review", Some(1200))
            .expect("写入合法复习日志失败");

        assert!(
            insert_review_log(&conn, "l2", "c1", "req-1", 3, "new", "review", None).is_err(),
            "重复 request_id 应被唯一约束拒绝"
        );

        let invalid_logs: [(&str, &str, i64, &str, &str, Option<i64>, f64, f64); 8] = [
            ("bad-rating-0", "req-2", 0, "new", "review", None, 0.0, 1.0),
            ("bad-rating-5", "req-3", 5, "new", "review", None, 0.0, 1.0),
            ("bad-before", "req-4", 3, "paused", "review", None, 0.0, 1.0),
            ("bad-after", "req-5", 3, "new", "new", None, 0.0, 1.0),
            ("bad-model", "req-6", 3, "new", "review", None, 0.0, 1.0),
            (
                "neg-duration",
                "req-7",
                3,
                "new",
                "review",
                Some(-1),
                0.0,
                1.0,
            ),
            ("neg-elapsed", "req-8", 3, "new", "review", None, -0.1, 1.0),
            ("neg-scheduled", "req-9", 3, "new", "review", None, 0.0, -1.0),
        ];
        for (label, request_id, rating, phase_before, phase_after, duration, elapsed, scheduled) in
            invalid_logs
        {
            let result = if label == "bad-model" {
                conn.execute(
                    "INSERT INTO review_logs
                        (id, card_id, request_id, rating, phase_before, phase_after,
                         reviewed_at, day_key, state_before, state_after, model_version, parameters_hash)
                     VALUES (?1, 'c1', ?2, ?3, ?4, ?5, 't', '2026-12-19', NULL, '{}', 'fsrs-8', 'ph')",
                    rusqlite::params![label, request_id, rating, phase_before, phase_after],
                )
            } else if label == "neg-duration" || label == "neg-elapsed" || label == "neg-scheduled" {
                conn.execute(
                    "INSERT INTO review_logs
                        (id, card_id, request_id, rating, phase_before, phase_after,
                         reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                         state_before, state_after, model_version, parameters_hash)
                     VALUES (?1, 'c1', ?2, ?3, ?4, ?5, 't', '2026-12-19', ?6, ?7, ?8,
                             NULL, '{}', 'fsrs-7', 'ph')",
                    rusqlite::params![
                        label,
                        request_id,
                        rating,
                        phase_before,
                        phase_after,
                        elapsed,
                        scheduled,
                        duration
                    ],
                )
            } else {
                insert_review_log(
                    &conn,
                    label,
                    "c1",
                    request_id,
                    rating,
                    phase_before,
                    phase_after,
                    duration,
                )
            };
            assert!(result.is_err(), "非法日志应被拒绝：{label}");
        }

        assert!(
            insert_review_log(&conn, "l-orphan", "missing", "req-10", 3, "new", "review", None)
                .is_err(),
            "引用不存在卡片的日志应被外键拒绝"
        );
        assert_eq!(table_row_count(&conn, "review_logs"), 1);
    }

    #[test]
    fn deleting_note_cascades_review_cards_states_and_logs() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        seed_course_with_note(&conn);

        insert_review_card(&conn, "c1", "n1", "basic", 0, 0).expect("写入卡片失败");
        insert_review_card(&conn, "c2", "n1", "cloze", 1, 0).expect("写入卡片失败");
        insert_review_state_new(&conn, "c1").expect("写入状态失败");
        insert_review_state_new(&conn, "c2").expect("写入状态失败");
        insert_review_log(&conn, "l1", "c1", "req-1", 3, "new", "review", None)
            .expect("写入日志失败");
        insert_review_log(&conn, "l2", "c2", "req-2", 1, "new", "learning", None)
            .expect("写入日志失败");

        assert_eq!(table_row_count(&conn, "review_cards"), 2);
        assert_eq!(table_row_count(&conn, "review_states"), 2);
        assert_eq!(table_row_count(&conn, "review_logs"), 2);

        conn.execute("DELETE FROM notes WHERE id = 'n1'", [])
            .expect("删除笔记失败");

        assert_eq!(table_row_count(&conn, "review_cards"), 0);
        assert_eq!(table_row_count(&conn, "review_states"), 0);
        assert_eq!(table_row_count(&conn, "review_logs"), 0);
        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        assert_eq!(table_row_count(&conn, "courses"), 1);
        assert_eq!(table_row_count(&conn, "knowledge_points"), 1);
    }

    #[test]
    fn repeated_initialize_database_does_not_duplicate_review_settings() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");

        initialize_database_at(&db_path).expect("首次初始化数据库失败");
        initialize_database_at(&db_path).expect("重复初始化数据库失败");

        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            assert_eq!(table_row_count(&conn, "review_settings"), 1);
            let retention: f64 = conn
                .query_row(
                    "SELECT desired_retention FROM review_settings WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .expect("读取默认设置失败");
            assert!((retention - 0.9).abs() < 1e-9);

            conn.execute(
                "UPDATE review_settings
                 SET desired_retention = 0.85, updated_at = '2026-02-01T00:00:00Z'
                 WHERE id = 1",
                [],
            )
            .expect("更新复习设置失败");
        }

        initialize_database_at(&db_path).expect("再次初始化数据库失败");

        let conn = open_connection(&db_path).expect("重新打开数据库失败");
        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        let (retention, updated_at): (f64, String) = conn
            .query_row(
                "SELECT desired_retention, updated_at FROM review_settings WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取复习设置失败");
        assert!((retention - 0.85).abs() < 1e-9);
        assert_eq!(updated_at, "2026-02-01T00:00:00Z");
    }

    const CHAT_TABLES: [&str; 3] = ["chat_conversations", "chat_messages", "chat_actions"];

    const CHAT_INDEXES: [&str; 3] = [
        "idx_chat_messages_conversation",
        "idx_chat_actions_message",
        "idx_chat_actions_conversation",
    ];

    fn insert_chat_conversation(conn: &Connection, id: &str) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO chat_conversations (id, title, created_at, updated_at)
             VALUES (?1, ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, format!("会话 {id}")],
        )
    }

    fn insert_chat_message(
        conn: &Connection,
        id: &str,
        conversation_id: &str,
        role: &str,
        mode: &str,
        status: &str,
        retrieval_status: Option<&str>,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO chat_messages
                (id, conversation_id, role, mode, content, status, retrieval_status,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, '内容', ?5, ?6, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![
                id,
                conversation_id,
                role,
                mode,
                status,
                retrieval_status
            ],
        )
    }

    fn insert_chat_action(
        conn: &Connection,
        id: &str,
        conversation_id: &str,
        message_id: &str,
        action_type: &str,
        status: &str,
    ) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO chat_actions
                (id, conversation_id, message_id, action_type, title, input_json, status,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, '动作', '{}', ?5,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, conversation_id, message_id, action_type, status],
        )
    }

    #[test]
    fn migration_006_creates_chat_tables_and_indexes_idempotently() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        run_migrations(&conn);

        for table in CHAT_TABLES {
            assert!(table_exists(&conn, table), "缺少对话表：{table}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .expect("统计表数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建表：{table}");
        }

        for index in CHAT_INDEXES {
            assert!(index_exists(&conn, index), "缺少对话索引：{index}");
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [index],
                    |row| row.get(0),
                )
                .expect("统计索引数量失败");
            assert_eq!(count, 1, "重复迁移不应重复创建索引：{index}");
        }

        for table in CHAT_TABLES {
            assert_eq!(table_row_count(&conn, table), 0, "迁移不应写入种子数据：{table}");
        }
    }

    #[test]
    fn upgrade_from_001_005_adds_chat_tables_without_losing_data() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");

        {
            let conn = open_connection(&db_path).expect("打开旧库失败");
            conn.execute_batch("PRAGMA foreign_keys = ON;")
                .expect("启用外键失败");
            for (name, sql) in &MIGRATIONS[..5] {
                conn.execute_batch(sql)
                    .unwrap_or_else(|e| panic!("执行旧迁移 {name} 失败：{e}"));
            }
            seed_course_with_note(&conn);
            insert_review_card(&conn, "rc-old", "n1", "basic", 0, 0)
                .expect("写入旧复习卡片失败");
            conn.execute(
                "INSERT INTO app_settings (key, value, updated_at)
                 VALUES ('review.backfill_v1', '1', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入旧回填标记失败");
            conn.execute(
                "INSERT INTO app_settings (key, value, updated_at)
                 VALUES ('embedding.chunk_size', '450', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入旧设置失败");

            for table in CHAT_TABLES {
                assert!(!table_exists(&conn, table), "旧库不应提前存在表：{table}");
            }
            for index in CHAT_INDEXES {
                assert!(!index_exists(&conn, index), "旧库不应提前存在索引：{index}");
            }
        }

        initialize_database_at(&db_path).expect("旧库升级初始化失败");
        initialize_database_at(&db_path).expect("旧库重复初始化失败");

        let conn = open_connection(&db_path).expect("打开升级后的数据库失败");
        for table in CHAT_TABLES {
            assert!(table_exists(&conn, table), "旧库升级后缺少表：{table}");
            assert_eq!(table_row_count(&conn, table), 0, "升级不应写入对话数据：{table}");
        }
        for index in CHAT_INDEXES {
            assert!(index_exists(&conn, index), "旧库升级后缺少索引：{index}");
        }

        let counts = table_counts(&conn).expect("统计数据失败");
        assert_eq!(counts.course_count, 1);
        assert_eq!(counts.knowledge_point_count, 1);
        assert_eq!(counts.note_count, 1);

        let (title, content): (String, String) = conn
            .query_row(
                "SELECT title, content FROM notes WHERE id = 'n1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取旧笔记失败");
        assert_eq!(title, "链表笔记");
        assert_eq!(content, "插入 O(1)");

        assert_eq!(table_row_count(&conn, "review_cards"), 1);
        assert_eq!(table_row_count(&conn, "review_settings"), 1);
        assert_eq!(table_row_count(&conn, "inference_providers"), 1);
        let chunk_size: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'embedding.chunk_size'",
                [],
                |row| row.get(0),
            )
            .expect("读取旧设置失败");
        assert_eq!(chunk_size, "450");
    }

    #[test]
    fn chat_tables_enforce_check_constraints_and_foreign_keys() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        insert_chat_conversation(&conn, "conv-1").expect("写入会话失败");

        assert!(
            insert_chat_message(&conn, "bad-role", "conv-1", "system", "qa", "complete", None)
                .is_err(),
            "非法角色应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_message(&conn, "bad-mode", "conv-1", "user", "summary", "complete", None)
                .is_err(),
            "非法模式应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_message(&conn, "bad-status", "conv-1", "assistant", "qa", "pending", None)
                .is_err(),
            "非法消息状态应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_message(
                &conn,
                "bad-retrieval",
                "conv-1",
                "assistant",
                "qa",
                "complete",
                Some("partial"),
            )
            .is_err(),
            "非法检索状态应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_message(
                &conn,
                "orphan-message",
                "missing-conv",
                "user",
                "qa",
                "complete",
                None,
            )
            .is_err(),
            "归属不存在会话的消息应被外键拒绝"
        );

        for (index, status) in [
            "streaming",
            "complete",
            "cancelled",
            "error",
            "interrupted",
        ]
        .iter()
        .enumerate()
        {
            insert_chat_message(
                &conn,
                &format!("msg-status-{index}"),
                "conv-1",
                "assistant",
                "qa",
                status,
                None,
            )
            .unwrap_or_else(|e| panic!("合法消息状态应允许写入：{status}: {e}"));
        }
        for (index, retrieval_status) in [
            Some("ok"),
            Some("empty"),
            Some("unavailable"),
            Some("skipped"),
            None,
        ]
        .iter()
        .enumerate()
        {
            insert_chat_message(
                &conn,
                &format!("msg-retrieval-{index}"),
                "conv-1",
                "assistant",
                if index == 0 { "qa" } else { "agent" },
                "complete",
                *retrieval_status,
            )
            .unwrap_or_else(|e| panic!("合法检索状态应允许写入：{retrieval_status:?}: {e}"));
        }

        conn.execute(
            "INSERT INTO chat_messages (id, conversation_id, role, created_at, updated_at)
             VALUES ('msg-default', 'conv-1', 'assistant', 't', 't')",
            [],
        )
        .expect("写入默认消息失败");
        let (mode, content, status, retrieval_status, provider_id, model, sources_json): (
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT mode, content, status, retrieval_status, provider_id, model, sources_json
                 FROM chat_messages WHERE id = 'msg-default'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .expect("读取默认消息失败");
        assert_eq!(mode, "qa");
        assert_eq!(content, "");
        assert_eq!(status, "complete");
        assert_eq!(retrieval_status, None);
        assert_eq!(provider_id, None);
        assert_eq!(model, None);
        assert_eq!(sources_json, None);

        for action_type in [
            "create_knowledge_point",
            "update_note",
            "create_relation",
            "attach_tag",
        ] {
            insert_chat_action(
                &conn,
                &format!("act-type-{action_type}"),
                "conv-1",
                "msg-default",
                action_type,
                "pending",
            )
            .unwrap_or_else(|e| panic!("合法动作类型应允许写入：{action_type}: {e}"));
        }
        for status in ["pending", "applied", "rejected", "failed", "undone"] {
            insert_chat_action(
                &conn,
                &format!("act-status-{status}"),
                "conv-1",
                "msg-default",
                "attach_tag",
                status,
            )
            .unwrap_or_else(|e| panic!("合法动作状态应允许写入：{status}: {e}"));
        }
        assert!(
            insert_chat_action(
                &conn,
                "bad-action-type",
                "conv-1",
                "msg-default",
                "delete_note",
                "pending",
            )
            .is_err(),
            "非法动作类型应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_action(
                &conn,
                "bad-action-status",
                "conv-1",
                "msg-default",
                "update_note",
                "done",
            )
            .is_err(),
            "非法动作状态应被 CHECK 拒绝"
        );
        assert!(
            insert_chat_action(
                &conn,
                "orphan-action-conv",
                "missing-conv",
                "msg-default",
                "update_note",
                "pending",
            )
            .is_err(),
            "归属不存在会话的动作应被外键拒绝"
        );
        assert!(
            insert_chat_action(
                &conn,
                "orphan-action-msg",
                "conv-1",
                "missing-msg",
                "update_note",
                "pending",
            )
            .is_err(),
            "归属不存在消息的动作应被外键拒绝"
        );

        conn.execute(
            "INSERT INTO chat_actions
                (id, conversation_id, message_id, action_type, title, input_json,
                 created_at, updated_at)
             VALUES ('act-default', 'conv-1', 'msg-default', 'attach_tag', '贴标签', '{}',
                     't', 't')",
            [],
        )
        .expect("写入默认动作失败");
        let (status, preview_json, result_json, undo_json, error_message, decided_at): (
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT status, preview_json, result_json, undo_json, error_message, decided_at
                 FROM chat_actions WHERE id = 'act-default'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .expect("读取默认动作失败");
        assert_eq!(status, "pending");
        assert_eq!(preview_json, None);
        assert_eq!(result_json, None);
        assert_eq!(undo_json, None);
        assert_eq!(error_message, None);
        assert_eq!(decided_at, None);
    }

    #[test]
    fn deleting_chat_conversation_cascades_messages_and_actions() {
        let conn = Connection::open_in_memory().expect("打开内存数据库失败");
        run_migrations(&conn);
        insert_chat_conversation(&conn, "conv-1").expect("写入会话失败");
        insert_chat_conversation(&conn, "conv-2").expect("写入会话失败");

        insert_chat_message(&conn, "m1", "conv-1", "assistant", "qa", "complete", None)
            .expect("写入消息失败");
        insert_chat_message(&conn, "m2", "conv-1", "assistant", "qa", "complete", None)
            .expect("写入消息失败");
        insert_chat_message(&conn, "m3", "conv-2", "assistant", "qa", "complete", None)
            .expect("写入消息失败");

        insert_chat_action(
            &conn,
            "a1",
            "conv-1",
            "m1",
            "update_note",
            "pending",
        )
        .expect("写入动作失败");
        insert_chat_action(
            &conn,
            "a2",
            "conv-1",
            "m2",
            "attach_tag",
            "applied",
        )
        .expect("写入动作失败");
        insert_chat_action(
            &conn,
            "a3",
            "conv-2",
            "m3",
            "create_relation",
            "pending",
        )
        .expect("写入动作失败");

        conn.execute("DELETE FROM chat_messages WHERE id = 'm1'", [])
            .expect("删除消息失败");
        assert_eq!(table_row_count(&conn, "chat_messages"), 2);
        assert_eq!(table_row_count(&conn, "chat_actions"), 2);
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM chat_actions WHERE id = 'a1'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .expect("统计动作失败"),
            0,
            "删除消息应级联清理其动作"
        );

        conn.execute("DELETE FROM chat_conversations WHERE id = 'conv-1'", [])
            .expect("删除会话失败");
        assert_eq!(table_row_count(&conn, "chat_conversations"), 1);
        assert_eq!(table_row_count(&conn, "chat_messages"), 1);
        assert_eq!(table_row_count(&conn, "chat_actions"), 1);
        let remaining_message: String = conn
            .query_row("SELECT id FROM chat_messages", [], |row| row.get(0))
            .expect("读取剩余消息失败");
        assert_eq!(remaining_message, "m3");
        let remaining_action: String = conn
            .query_row("SELECT id FROM chat_actions", [], |row| row.get(0))
            .expect("读取剩余动作失败");
        assert_eq!(remaining_action, "a3");

        conn.execute("DELETE FROM chat_conversations WHERE id = 'conv-2'", [])
            .expect("删除会话失败");
        for table in CHAT_TABLES {
            assert_eq!(table_row_count(&conn, table), 0, "删除会话应级联清空 {table}");
        }
    }

    #[test]
    fn repeated_initialize_does_not_duplicate_chat_data_and_recovers_streaming() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");

        initialize_database_at(&db_path).expect("首次初始化数据库失败");

        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            insert_chat_conversation(&conn, "conv-1").expect("写入会话失败");
            insert_chat_conversation(&conn, "conv-2").expect("写入会话失败");

            conn.execute(
                "INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status, created_at, updated_at)
                 VALUES ('msg-streaming', 'conv-1', 'assistant', 'qa', '已生成的部分内容',
                         'streaming', '2026-12-20T09:00:00Z', '2026-12-20T09:00:00Z')",
                [],
            )
            .expect("写入 streaming 消息失败");
            conn.execute(
                "INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status, created_at, updated_at)
                 VALUES ('msg-complete', 'conv-1', 'assistant', 'qa', '完整回答',
                         'complete', '2026-12-20T09:00:00Z', '2026-12-20T09:00:01Z')",
                [],
            )
            .expect("写入 complete 消息失败");
            conn.execute(
                "INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status, created_at, updated_at)
                 VALUES ('msg-cancelled', 'conv-1', 'assistant', 'qa', '已停止的回答',
                         'cancelled', '2026-12-20T09:00:00Z', '2026-12-20T09:00:02Z')",
                [],
            )
            .expect("写入 cancelled 消息失败");
            conn.execute(
                "INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status,
                     error_code, error_message, created_at, updated_at)
                 VALUES ('msg-error', 'conv-2', 'assistant', 'qa', '',
                         'error', 'CHAT_UNAVAILABLE', 'CHAT_UNAVAILABLE: 模型服务暂不可用',
                         '2026-12-20T09:00:00Z', '2026-12-20T09:00:03Z')",
                [],
            )
            .expect("写入 error 消息失败");

            insert_chat_action(
                &conn,
                "act-pending",
                "conv-1",
                "msg-streaming",
                "update_note",
                "pending",
            )
            .expect("写入待确认动作失败");
            insert_chat_action(
                &conn,
                "act-applied",
                "conv-1",
                "msg-complete",
                "attach_tag",
                "applied",
            )
            .expect("写入已应用动作失败");
        }

        initialize_database_at(&db_path).expect("第二次初始化数据库失败");

        let recovered_updated_at = {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            assert_eq!(table_row_count(&conn, "chat_conversations"), 2);
            assert_eq!(table_row_count(&conn, "chat_messages"), 4);
            assert_eq!(table_row_count(&conn, "chat_actions"), 2);

            let (status, error_code, error_message, content, updated_at): (
                String,
                Option<String>,
                Option<String>,
                String,
                String,
            ) = conn
                .query_row(
                    "SELECT status, error_code, error_message, content, updated_at
                     FROM chat_messages WHERE id = 'msg-streaming'",
                    [],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .expect("读取恢复后的消息失败");
            assert_eq!(status, "interrupted");
            assert_eq!(error_code.as_deref(), Some("APP_RESTARTED"));
            assert_eq!(error_message.as_deref(), Some("应用重启，生成已中断"));
            assert_eq!(content, "已生成的部分内容");
            assert_ne!(updated_at, "2026-12-20T09:00:00Z");
            assert!(
                chrono::DateTime::parse_from_rfc3339(&updated_at).is_ok(),
                "恢复后的 updated_at 应为 RFC 3339 时间"
            );

            let (complete_status, complete_error_code, complete_updated_at): (
                String,
                Option<String>,
                String,
            ) = conn
                .query_row(
                    "SELECT status, error_code, updated_at FROM chat_messages
                     WHERE id = 'msg-complete'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .expect("读取 complete 消息失败");
            assert_eq!(complete_status, "complete");
            assert_eq!(complete_error_code, None);
            assert_eq!(complete_updated_at, "2026-12-20T09:00:01Z");

            let (cancelled_status, cancelled_updated_at): (String, String) = conn
                .query_row(
                    "SELECT status, updated_at FROM chat_messages WHERE id = 'msg-cancelled'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("读取 cancelled 消息失败");
            assert_eq!(cancelled_status, "cancelled");
            assert_eq!(cancelled_updated_at, "2026-12-20T09:00:02Z");

            let (error_status, original_code, original_message, error_updated_at): (
                String,
                Option<String>,
                Option<String>,
                String,
            ) = conn
                .query_row(
                    "SELECT status, error_code, error_message, updated_at
                     FROM chat_messages WHERE id = 'msg-error'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .expect("读取 error 消息失败");
            assert_eq!(error_status, "error");
            assert_eq!(original_code.as_deref(), Some("CHAT_UNAVAILABLE"));
            assert_eq!(
                original_message.as_deref(),
                Some("CHAT_UNAVAILABLE: 模型服务暂不可用")
            );
            assert_eq!(error_updated_at, "2026-12-20T09:00:03Z");

            let pending_status: String = conn
                .query_row(
                    "SELECT status FROM chat_actions WHERE id = 'act-pending'",
                    [],
                    |row| row.get(0),
                )
                .expect("读取待确认动作失败");
            assert_eq!(pending_status, "pending");
            let applied_status: String = conn
                .query_row(
                    "SELECT status FROM chat_actions WHERE id = 'act-applied'",
                    [],
                    |row| row.get(0),
                )
                .expect("读取已应用动作失败");
            assert_eq!(applied_status, "applied");

            updated_at
        };

        initialize_database_at(&db_path).expect("第三次初始化数据库失败");

        let conn = open_connection(&db_path).expect("重新打开数据库失败");
        assert_eq!(table_row_count(&conn, "chat_conversations"), 2);
        assert_eq!(table_row_count(&conn, "chat_messages"), 4);
        assert_eq!(table_row_count(&conn, "chat_actions"), 2);
        let (status, updated_at): (String, String) = conn
            .query_row(
                "SELECT status, updated_at FROM chat_messages WHERE id = 'msg-streaming'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("读取再次初始化后的消息失败");
        assert_eq!(status, "interrupted");
        assert_eq!(
            updated_at, recovered_updated_at,
            "重复初始化不应再次修改已中断消息"
        );
        let pending_status: String = conn
            .query_row(
                "SELECT status FROM chat_actions WHERE id = 'act-pending'",
                [],
                |row| row.get(0),
            )
            .expect("读取待确认动作失败");
        assert_eq!(pending_status, "pending");
    }
}
