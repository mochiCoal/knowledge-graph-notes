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

    Ok(TableCounts {
        course_count: count("courses")?,
        knowledge_point_count: count("knowledge_points")?,
        note_count: count("notes")?,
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
];

/// 按顺序重放全部幂等迁移；供应用初始化与测试共用。
pub fn run_migrations(conn: &Connection) -> Result<(), String> {
    for (name, sql) in MIGRATIONS {
        conn.execute_batch(sql)
            .map_err(|e| format!("执行数据库迁移 {name} 失败：{e}"))?;
    }
    Ok(())
}

/// 初始化数据库并按顺序执行迁移
pub fn initialize_database(app: &AppHandle) -> Result<(), String> {
    let conn = get_connection(app)?;

    run_migrations(&conn)?;
    crate::rag::settings::ensure_defaults(&conn)?;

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
}
