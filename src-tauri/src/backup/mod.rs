use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use uuid::Uuid;

use crate::db::{db_error, initialize_database_at, open_connection, table_counts};
use crate::models::backup::{DatabaseInfo, RestoreResult};
use crate::rag::indexer::{IndexService, reconcile_after_restore};

/// 恢复前必须存在的业务表；缺少任何一张都说明备份不属于本应用
pub(crate) const REQUIRED_TABLES: &[&str] = &[
    "courses",
    "knowledge_points",
    "notes",
    "tags",
    "note_tags",
    "knowledge_relations",
];

/// SQLite 文件头（前 16 字节）
pub(crate) const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// Windows 下数据库文件可能被杀毒软件 / 索引服务短暂占用，复制与替换都做少量重试
const IO_ATTEMPTS: usize = 6;
const IO_RETRY_DELAY: Duration = Duration::from_millis(120);

pub(crate) fn path_display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn file_size(path: &Path) -> Result<u64, String> {
    fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|e| format!("读取文件信息失败：{e}"))
}

pub(crate) fn modified_at(path: &Path) -> Option<String> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let datetime: chrono::DateTime<chrono::Local> = modified.into();
    Some(datetime.to_rfc3339())
}

/// 判断两个路径是否指向同一个文件（用于阻止把备份写回正在使用的数据库）
pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub(crate) fn ensure_parent_directory(path: &Path) -> Result<(), String> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };

    if !parent.is_dir() {
        return Err("目标文件夹不存在，请重新选择保存位置".into());
    }

    Ok(())
}

/// 没有扩展名时补上 `.db`；用户显式填写的其它扩展名保持原样
pub(crate) fn ensure_database_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("db")
    } else {
        path
    }
}

/// 校验一个文件是否为本应用可用的 SQLite 数据库
pub(crate) fn validate_database_file(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|e| format!("读取备份文件失败：{e}"))?;
    if !metadata.is_file() {
        return Err("请选择一个数据库文件".into());
    }
    if metadata.len() < SQLITE_HEADER.len() as u64 {
        return Err("备份文件为空或过小，无法恢复".into());
    }

    let mut header = [0_u8; 16];
    let mut file = fs::File::open(path).map_err(|e| format!("读取备份文件失败：{e}"))?;
    file.read_exact(&mut header)
        .map_err(|_| "读取备份文件失败：文件不完整".to_string())?;
    if &header != SQLITE_HEADER {
        return Err("所选文件不是有效的 SQLite 数据库".into());
    }

    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("打开备份文件失败：{e}"))?;

    let check: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|e| format!("校验备份文件失败：{e}"))?;
    if check != "ok" {
        return Err("备份文件已损坏，无法恢复".into());
    }

    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .map_err(|e| db_error("读取备份文件结构", e))?;
    let table_names: HashSet<String> = stmt
        .query_map([], |row| row.get(0))
        .map_err(|e| db_error("读取备份文件结构", e))?
        .collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(|e| db_error("读取备份文件结构", e))?;

    let missing: Vec<&str> = REQUIRED_TABLES
        .iter()
        .copied()
        .filter(|table| !table_names.contains(*table))
        .collect();

    if !missing.is_empty() {
        return Err(format!(
            "所选数据库缺少必要的表（{}），可能不是本应用的备份",
            missing.join("、")
        ));
    }

    Ok(())
}

/// 读取数据库信息（路径、大小、修改时间、各表数据量）
pub(crate) fn collect_database_info(path: &Path) -> Result<DatabaseInfo, String> {
    let conn = open_connection(path)?;
    let counts = table_counts(&conn)?;

    Ok(DatabaseInfo {
        path: path_display(path),
        directory: path
            .parent()
            .map(path_display)
            .unwrap_or_else(|| path_display(path)),
        size_bytes: file_size(path)?,
        modified_at: modified_at(path),
        sqlite_version: rusqlite::version().to_string(),
        counts,
    })
}

pub(crate) fn copy_with_retry(from: &Path, to: &Path) -> std::io::Result<u64> {
    let mut last_error = None;

    for attempt in 0..IO_ATTEMPTS {
        match fs::copy(from, to) {
            Ok(bytes) => return Ok(bytes),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < IO_ATTEMPTS {
                    sleep(IO_RETRY_DELAY);
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| std::io::Error::other("复制文件失败")))
}

/// 暂存文件与目标在同一目录。替换失败时保留原有备份或数据库。
fn replace_with_retry(source: &Path, path: &Path) -> std::io::Result<()> {
    let mut last_error = None;

    for attempt in 0..IO_ATTEMPTS {
        match fs::rename(source, path) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < IO_ATTEMPTS {
                    sleep(IO_RETRY_DELAY);
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| std::io::Error::other("替换文件失败")))
}

/// SQLite 的 WAL / SHM 文件路径：在数据库文件名后直接追加后缀
pub(crate) fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut value = db_path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

pub(crate) fn remove_sidecars(db_path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let _ = fs::remove_file(sidecar_path(db_path, suffix));
    }
}

/// 使用 `VACUUM INTO` 生成一致的数据库副本
///
/// 先写入同目录的临时文件并完整校验，再替换目标文件，避免备份过程中
/// 失败留下半截文件；目标已存在时按用户选择的「覆盖」处理。
pub(crate) fn backup_to(conn: &Connection, destination: &Path) -> Result<u64, String> {
    ensure_parent_directory(destination)?;

    let parent = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let temp_path = parent.join(format!(".kgn-backup-{}.tmp", Uuid::new_v4()));
    let temp = temp_path
        .to_str()
        .ok_or_else(|| "目标路径包含无法识别的字符，请重新选择".to_string())?;

    let _guard = crate::materials::FILES.lock().map_err(|e| e.to_string())?;
    if let Err(error) = conn.execute("VACUUM INTO ?1", [temp]) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("生成数据库备份失败：{error}"));
    }

    if let Err(error) = validate_database_file(&temp_path).and_then(|_| {
        let copy = open_connection(&temp_path)?;
        let db_path = Path::new(conn.path().unwrap_or(""));
        crate::note_images::pack(&copy, db_path)?;
        crate::materials::pack(&copy, db_path, false)
    }) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    if let Err(error) = replace_with_retry(&temp_path, destination) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("保存备份文件失败：{error}"));
    }

    file_size(destination)
}

/// 在数据库同目录创建恢复前的安全副本
pub(crate) fn create_safety_backup(db_path: &Path) -> Result<PathBuf, String> {
    let parent = db_path
        .parent()
        .ok_or_else(|| "无法确定数据库所在目录".to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut candidate = parent.join(format!("knowledge_graph-before-restore-{stamp}.db"));
    let mut index = 1;

    while candidate.exists() {
        candidate = parent.join(format!("knowledge_graph-before-restore-{stamp}-{index}.db"));
        index += 1;
    }

    backup_to(&open_connection(db_path)?, &candidate)?;

    Ok(candidate)
}

/// 用备份文件替换当前数据库
pub(crate) fn replace_database(source: &Path, db_path: &Path) -> Result<(), String> {
    let parent = db_path
        .parent()
        .ok_or_else(|| "无法确定数据库所在目录".to_string())?;
    let temp_path = parent.join(format!(".kgn-restore-{}.tmp", Uuid::new_v4()));

    if let Err(error) = copy_with_retry(source, &temp_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("复制备份文件失败：{error}"));
    }

    let _guard = crate::materials::FILES.lock().map_err(|e| e.to_string())?;
    if let Err(error) = validate_database_file(&temp_path)
        .and_then(|_| crate::materials::unpack(&temp_path, db_path))
        .and_then(|_| crate::note_images::unpack(&temp_path, db_path))
    {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }

    crate::materials::study::execute::invalidate(None);
    crate::materials::study::checkpoint::cleanup(db_path,true)?;
    // 先清理日志文件，再替换主数据库，避免旧 WAL 与新数据库不匹配
    remove_sidecars(db_path);

    if let Err(error) = replace_with_retry(&temp_path, db_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("替换数据库失败：{error}"));
    }
    Ok(())
}

/// 恢复数据库：校验备份、创建安全副本、替换数据库
///
/// 返回恢复前自动创建的安全副本路径；失败时尽量回滚到恢复前的数据。
pub(crate) fn restore_from(source: &Path, db_path: &Path) -> Result<PathBuf, String> {
    if same_path(source, db_path) {
        return Err("请选择备份文件，而不是当前正在使用的数据库".into());
    }

    validate_database_file(source)?;
    let safety_backup = create_safety_backup(db_path)?;

    if let Err(error) = replace_database(source, db_path) {
        return Err(format!(
            "恢复数据库失败：{error}（已保留原数据库）"
        ));
    }

    Ok(safety_backup)
}

fn reconcile_index_at(
    db_path: &Path,
    index_service: Option<&IndexService>,
) -> Result<(), String> {
    let conn = open_connection(db_path)?;
    reconcile_after_restore(&conn, index_service.map(|service| service.registry()))
}

/// 共享恢复管线：校验 → 安全副本 → 替换 → 重放迁移 → 索引对账 → 恢复索引
///
/// 本地 `restore_database` 与云端 `restore_from_cloud_backup` 共用同一入口；
/// 恢复失败或索引对账失败时回滚到安全副本，并始终恢复索引服务。
pub(crate) fn restore_database_file(
    source: &Path,
    db_path: &Path,
    index_service: Option<&IndexService>,
) -> Result<RestoreResult, String> {
    if let Some(service) = index_service
        && let Err(error) = service.quiesce_for_restore()
    {
        service.resume_after_restore();
        return Err(error);
    }

    let outcome: Result<RestoreResult, String> = (|| {
        let safety_backup = match restore_from(source, db_path) {
            Ok(path) => path,
            Err(error) => {
                let _ = initialize_database_at(db_path);
                let _ = reconcile_index_at(db_path, index_service);
                return Err(error);
            }
        };

        if let Err(error) = initialize_database_at(db_path) {
            let _ = replace_database(&safety_backup, db_path);
            let _ = initialize_database_at(db_path);
            let _ = reconcile_index_at(db_path, index_service);
            return Err(format!(
                "恢复后升级数据库结构失败：{error}（已回滚到恢复前的数据）"
            ));
        }

        if let Err(error) = reconcile_index_at(db_path, index_service) {
            let _ = replace_database(&safety_backup, db_path);
            let _ = initialize_database_at(db_path);
            let _ = reconcile_index_at(db_path, index_service);
            return Err(format!(
                "恢复后索引对账失败：{error}（已回滚到恢复前的数据）"
            ));
        }

        Ok(RestoreResult {
            source_path: path_display(source),
            safety_backup_path: path_display(&safety_backup),
            restored_at: chrono::Utc::now().to_rfc3339(),
            database: collect_database_info(db_path)?,
        })
    })();

    if let Some(service) = index_service {
        service.resume_after_restore();
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("kgn-backup-{}", Uuid::new_v4()));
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

    fn create_database(path: &Path, note_count: i64) {
        let conn = Connection::open(path).expect("打开测试数据库失败");
        conn.execute_batch(include_str!("../../migrations/001_initial.sql"))
            .expect("初始化数据库失败");
        conn.execute_batch(include_str!("../../migrations/002_relations.sql"))
            .expect("执行关联迁移失败");
        conn.execute_batch(
            "
            INSERT INTO courses (id, name, description, created_at, updated_at)
            VALUES ('c1', '数据结构', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');

            INSERT INTO knowledge_points
                (id, course_id, parent_id, title, description, created_at, updated_at)
            VALUES ('kp1', 'c1', NULL, '链表', '', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
            ",
        )
        .expect("写入测试课程失败");

        for index in 0..note_count {
            conn.execute(
                "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                 VALUES (?1, 'kp1', ?2, '正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                rusqlite::params![format!("n{index}"), format!("笔记 {index}")],
            )
            .expect("写入测试笔记失败");
        }
    }

    fn create_migrated_database(path: &Path, note_count: i64) {
        create_database(path, note_count);
        let conn = open_connection(path).expect("打开数据库失败");
        crate::db::run_migrations(&conn).expect("执行完整迁移失败");
        crate::rag::settings::ensure_defaults(&conn).expect("补齐默认设置失败");
    }

    fn count_rows(path: &Path, table: &str) -> i64 {
        let conn = Connection::open(path).expect("打开数据库失败");
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("统计数据失败")
    }

    fn has_table(path: &Path, table: &str) -> bool {
        let conn = Connection::open(path).expect("打开数据库失败");
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get::<_, i64>(0),
        )
        .expect("查询表失败")
            > 0
    }

    fn safety_backup_count(dir: &Path) -> usize {
        fs::read_dir(dir)
            .expect("读取目录失败")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("knowledge_graph-before-restore-")
            })
            .count()
    }

    #[test]
    fn backup_creates_valid_database_copy() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_database(&db_path, 2);

        let conn = Connection::open(&db_path).expect("打开数据库失败");
        let backup_path = dir.join("backup.db");
        let size = backup_to(&conn, &backup_path).expect("备份数据库失败");

        assert!(size > 0);
        assert!(backup_path.exists());
        validate_database_file(&backup_path).expect("备份文件应通过校验");
        assert_eq!(count_rows(&backup_path, "notes"), 2);
        assert_eq!(count_rows(&backup_path, "knowledge_points"), 1);
    }

    #[test]
    fn backup_and_restore_keep_provider_secret_out_of_database_files() {
        use crate::models::rag::UpsertInferenceProviderInput;
        use crate::rag::credentials::MemoryCredentialStore;
        use crate::rag::providers;

        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_database(&db_path, 1);
        let conn = open_connection(&db_path).expect("打开数据库失败");
        crate::db::run_migrations(&conn).expect("执行完整迁移失败");
        let store = MemoryCredentialStore::new();
        let key_ref = "kgn:provider:backup-redaction-test";
        let secret = "sk-backup-redaction-secret-7731";
        let provider = providers::upsert_inference_provider(
            &conn,
            &UpsertInferenceProviderInput {
                id: None,
                kind: "openai_compatible".to_string(),
                label: "备份脱敏云端配置".to_string(),
                base_url: "https://cloud.example.test/v1".to_string(),
                model: "cloud-model".to_string(),
                api_key_ref: Some(key_ref.to_string()),
                timeout_ms: Some(5000),
                capabilities: None,
            },
        )
        .expect("创建测试推理配置失败");
        providers::set_provider_api_key(&conn, &store, &provider.id, secret)
            .expect("写入测试 API Key 失败");

        let backup_path = dir.join("backup.db");
        backup_to(&conn, &backup_path).expect("备份数据库失败");
        validate_database_file(&backup_path).expect("备份文件应通过校验");
        let bytes = fs::read(&backup_path).expect("读取备份文件失败");
        assert!(
            !bytes
                .windows(secret.len())
                .any(|window| window == secret.as_bytes()),
            "备份文件不得包含明文 API Key"
        );
        let backup_conn = Connection::open(&backup_path).expect("打开备份数据库失败");
        let backup_ref: Option<String> = backup_conn
            .query_row(
                "SELECT api_key_ref FROM inference_providers WHERE id = ?1",
                [&provider.id],
                |row| row.get(0),
            )
            .expect("读取备份中的 api_key_ref 失败");
        assert_eq!(backup_ref.as_deref(), Some(key_ref));
        assert_eq!(store.secret_for(key_ref).as_deref(), Some(secret));
    }

    #[test]
    fn backup_overwrites_existing_target() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_database(&db_path, 1);

        let conn = Connection::open(&db_path).expect("打开数据库失败");
        let backup_path = dir.join("backup.db");
        fs::write(&backup_path, b"old backup").expect("写入旧文件失败");

        backup_to(&conn, &backup_path).expect("备份数据库失败");
        validate_database_file(&backup_path).expect("覆盖后的备份应有效");
        assert_eq!(count_rows(&backup_path, "notes"), 1);
    }

    #[test]
    fn restore_replaces_database_and_keeps_safety_copy() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_database(&db_path, 1);

        let conn = Connection::open(&db_path).expect("打开数据库失败");
        let backup_path = dir.join("backup.db");
        backup_to(&conn, &backup_path).expect("备份数据库失败");
        drop(conn);

        // 备份之后再写入一条笔记，恢复后应回到备份时的状态
        let conn = Connection::open(&db_path).expect("打开数据库失败");
        conn.execute(
            "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
             VALUES ('n-extra', 'kp1', '新增笔记', '', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z')",
            [],
        )
        .expect("写入额外笔记失败");
        drop(conn);
        assert_eq!(count_rows(&db_path, "notes"), 2);

        let safety = restore_from(&backup_path, &db_path).expect("恢复数据库失败");

        assert!(safety.exists());
        assert_eq!(count_rows(&db_path, "notes"), 1);
        assert_eq!(count_rows(&safety, "notes"), 2);
        validate_database_file(&db_path).expect("恢复后的数据库应有效");
    }

    #[test]
    fn restore_rejects_current_database_and_invalid_files() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_database(&db_path, 1);

        let current = restore_from(&db_path, &db_path);
        assert!(current.is_err());

        let text_path = dir.join("notes.txt");
        fs::write(&text_path, b"not a database").expect("写入文本文件失败");
        let invalid = restore_from(&text_path, &db_path);
        assert!(invalid.is_err());

        let missing_table = dir.join("partial.db");
        let conn = Connection::open(&missing_table).expect("创建数据库失败");
        conn.execute_batch("CREATE TABLE courses (id TEXT PRIMARY KEY);")
            .expect("创建表失败");
        drop(conn);
        let partial = restore_from(&missing_table, &db_path);
        assert!(partial.is_err());

        // 失败的恢复不会改动当前数据库
        assert_eq!(count_rows(&db_path, "notes"), 1);
    }

    #[test]
    fn database_info_reports_path_size_and_counts() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 3);

        let info = collect_database_info(&db_path).expect("读取数据库信息失败");
        assert_eq!(info.counts.course_count, 1);
        assert_eq!(info.counts.knowledge_point_count, 1);
        assert_eq!(info.counts.note_count, 3);
        assert!(info.size_bytes > 0);
        assert_eq!(
            Path::new(&info.path),
            db_path.as_path(),
            "应返回数据库绝对路径"
        );
    }

    #[test]
    fn shared_restore_pipeline_rejects_invalid_file_without_touching_database() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 2);

        let invalid_path = dir.join("not-a-database.txt");
        fs::write(&invalid_path, b"not a database file at all").expect("写入文本文件失败");

        let error = restore_database_file(&invalid_path, &db_path, None)
            .expect_err("无效文件应被共享恢复管线拒绝");
        assert!(
            error.contains("所选文件不是有效的 SQLite 数据库"),
            "应保留原有校验错误文案：{error}"
        );
        assert_eq!(count_rows(&db_path, "notes"), 2, "当前数据库不应被修改");
        assert_eq!(
            safety_backup_count(&dir.path),
            0,
            "校验失败时不应创建安全副本"
        );
        validate_database_file(&db_path).expect("当前数据库应保持有效");
    }

    #[test]
    fn shared_restore_pipeline_rolls_back_when_migration_replay_fails() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);
        {
            let conn = Connection::open(&db_path).expect("打开数据库失败");
            conn.execute(
                "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                 VALUES ('n-current', 'kp1', '恢复前数据', '', '2026-01-02T00:00:00Z', '2026-01-02T00:00:00Z')",
                [],
            )
            .expect("写入恢复前笔记失败");
        }
        assert_eq!(count_rows(&db_path, "notes"), 2);

        // 六张业务表齐全但结构不兼容，通过文件校验后在重放迁移阶段失败
        let broken_path = dir.join("broken-schema.db");
        {
            let conn = Connection::open(&broken_path).expect("创建测试数据库失败");
            conn.execute_batch(
                "
                CREATE TABLE courses (id TEXT PRIMARY KEY);
                CREATE TABLE knowledge_points (id TEXT PRIMARY KEY);
                CREATE TABLE notes (id TEXT PRIMARY KEY);
                CREATE TABLE tags (id TEXT PRIMARY KEY);
                CREATE TABLE note_tags (note_id TEXT, tag_id TEXT);
                CREATE TABLE knowledge_relations (id TEXT PRIMARY KEY);
                CREATE TABLE relation_types (bogus TEXT);
                ",
            )
            .expect("创建不兼容表结构失败");
        }
        validate_database_file(&broken_path).expect("测试库应通过文件校验");

        let error = restore_database_file(&broken_path, &db_path, None)
            .expect_err("迁移重放失败时应返回错误");
        assert!(
            error.contains("恢复后升级数据库结构失败")
                && error.contains("已回滚到恢复前的数据"),
            "应返回回滚文案：{error}"
        );
        assert_eq!(count_rows(&db_path, "notes"), 2, "应回滚到恢复前数据");
        let title: String = Connection::open(&db_path)
            .expect("打开回滚后的数据库失败")
            .query_row("SELECT title FROM notes WHERE id = 'n-current'", [], |row| {
                row.get(0)
            })
            .expect("读取恢复前笔记失败");
        assert_eq!(title, "恢复前数据");
        validate_database_file(&db_path).expect("回滚后的数据库应有效");
        assert_eq!(safety_backup_count(&dir.path), 1, "应保留恢复前安全副本");
    }

    #[test]
    fn shared_restore_pipeline_replays_migrations_for_old_backup() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 2);

        // 旧版备份仅含 001 / 002，没有 RAG 与云端备份表
        let old_backup_path = dir.join("old-backup.db");
        create_database(&old_backup_path, 1);
        assert!(!has_table(&old_backup_path, "rag_chunks"));
        assert!(!has_table(&old_backup_path, "cloud_backup_configs"));

        let result = restore_database_file(&old_backup_path, &db_path, None)
            .expect("旧版备份应恢复成功");
        assert_eq!(
            Path::new(&result.source_path),
            old_backup_path.as_path(),
            "应返回源备份路径"
        );
        assert!(Path::new(&result.safety_backup_path).exists());
        assert_eq!(count_rows(Path::new(&result.safety_backup_path), "notes"), 2);
        assert_eq!(result.database.counts.note_count, 1);
        assert!(!result.restored_at.is_empty());

        assert_eq!(count_rows(&db_path, "notes"), 1);
        for table in [
            "rag_chunks",
            "rag_index_builds",
            "rag_dirty_sources",
            "rag_index_status",
            "cloud_backup_configs",
            "cloud_backup_status",
            "cloud_backup_runs",
            "cloud_backup_snapshots",
        ] {
            assert!(has_table(&db_path, table), "恢复后应补齐表：{table}");
        }
        assert_eq!(
            count_rows(&db_path, "inference_providers"),
            1,
            "应补齐内置推理提供方"
        );
        assert_eq!(count_rows(&db_path, "embedding_profiles"), 0);
        let settings_count = count_rows(&db_path, "app_settings");
        assert!(settings_count > 0, "应补齐默认设置");
        validate_database_file(&db_path).expect("恢复后的数据库应有效");
    }

    #[test]
    fn shared_restore_pipeline_backfills_review_cards_for_old_backup() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);

        let old_backup_path = dir.join("old-backup-with-cards.db");
        create_database(&old_backup_path, 2);
        {
            let conn = Connection::open(&old_backup_path).expect("打开旧备份失败");
            conn.execute(
                "UPDATE notes SET content = '单链表插入复杂度？ :: O(1) #card' WHERE id = 'n0'",
                [],
            )
            .expect("写入 basic 卡片笔记失败");
            conn.execute(
                "UPDATE notes SET content = 'TCP 是 {{c1::面向连接}}的协议 #card/cloze' WHERE id = 'n1'",
                [],
            )
            .expect("写入 cloze 卡片笔记失败");
        }
        assert!(!has_table(&old_backup_path, "review_cards"));

        restore_database_file(&old_backup_path, &db_path, None).expect("旧备份应恢复成功");

        assert_eq!(crate::db::current_schema_version(), 15);
        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        for table in ["review_settings", "review_cards", "review_states", "review_logs", "chat_message_mentions"] {
            assert!(has_table(&db_path, table), "恢复后应补齐复习表：{table}");
        }
        assert_eq!(count_rows(&db_path, "review_settings"), 1);
        let mut stmt = conn
            .prepare("SELECT kind FROM review_cards ORDER BY kind ASC")
            .expect("准备查询卡片失败");
        let kinds: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .expect("查询卡片失败")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("收集卡片失败");
        assert_eq!(kinds, vec!["basic".to_string(), "cloze".to_string()]);
        assert_eq!(count_rows(&db_path, "review_states"), 2);
        let non_new_states: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM review_states
                 WHERE phase <> 'new' OR reps <> 0 OR lapses <> 0
                    OR due_at IS NOT NULL OR last_reviewed_at IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("统计复习状态失败");
        assert_eq!(non_new_states, 0, "回填卡片应全部为 new 状态");
        assert_eq!(count_rows(&db_path, "review_logs"), 0);
        let backfilled: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM app_settings WHERE key = ?1",
                [crate::review::sync::BACKFILL_SETTING_KEY],
                |row| row.get(0),
            )
            .expect("查询回填标记失败");
        assert_eq!(backfilled, 1);
    }

    #[test]
    fn shared_restore_pipeline_upgrades_v6_backup_with_history_and_trash_tables() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);

        let old_backup_path = dir.join("old-v6-backup.db");
        let report = crate::test_support::create_v6_database_at(&old_backup_path)
            .expect("创建 v6 备份失败");
        assert_eq!(report.schema_version, 6);
        assert!(!report.note_versions_table_exists);
        assert!(!has_table(&old_backup_path, "note_trash"));
        assert!(!has_table(&old_backup_path, "trash_subtrees"));
        assert!(!has_table(&old_backup_path, "ai_card_proposals"));

        let result = restore_database_file(&old_backup_path, &db_path, None)
            .expect("v6 旧备份应恢复成功");
        assert_eq!(result.database.counts.note_count, 4);
        assert_eq!(crate::db::current_schema_version(), 15);
        for table in [
            "note_versions",
            "note_trash",
            "trash_subtrees",
            "ai_card_proposals",
            "chat_message_mentions",
        ] {
            assert!(has_table(&db_path, table), "恢复后应补齐表：{table}");
        }
        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        let retention: String = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'trash.retention_days'",
                [],
                |row| row.get(0),
            )
            .expect("恢复后应存在默认保留期限");
        assert_eq!(retention, "30");
        let version = crate::review::history::create_manual_version(
            &conn,
            crate::test_support::FIXTURE_NOTE_A,
            Some("v6 备份恢复后可写"),
            chrono::Utc::now(),
        )
        .expect("恢复后历史表应可写");
        assert_eq!(version.source, "manual");
        drop(conn);
        validate_database_file(&db_path).expect("恢复后的数据库应有效");
    }

    #[test]
    fn shared_restore_pipeline_preserves_history_trash_and_subtree_snapshot() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);
        let backup_path = dir.join("current-p1-backup.db");
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            crate::review::history::create_manual_version(
                &conn,
                "n0",
                Some("A 笔记"),
                chrono::Utc::now(),
            )
            .expect("写入 A 笔记版本失败");
            conn.execute(
                "INSERT INTO notes (id, knowledge_point_id, title, content, created_at, updated_at)
                 VALUES ('n1', 'kp1', 'B 笔记', 'B 正文', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入 B 笔记失败");
            crate::review::history::create_manual_version(
                &conn,
                "n1",
                Some("B 笔记"),
                chrono::Utc::now(),
            )
            .expect("写入 B 笔记版本失败");
            conn.execute(
                "INSERT INTO note_trash (note_id, deleted_at, expire_at)
                 VALUES ('n1', '2099-01-02T00:00:00Z', '2099-02-01T00:00:00Z')",
                [],
            )
            .expect("写入回收站标记失败");
            conn.execute(
                "INSERT INTO trash_subtrees
                    (id, entity_type, root_id, course_id, parent_id, root_title,
                     deleted_at, expire_at, format_version, snapshot_json, created_at)
                 VALUES ('batch-1', 'knowledge_point', 'kp1', 'c1', NULL, '链表',
                         '2099-01-02T00:00:00Z', '2099-02-01T00:00:00Z', 1, '{}',
                         '2099-01-02T00:00:00Z')",
                [],
            )
            .expect("写入子树快照失败");
            backup_to(&conn, &backup_path).expect("备份当前数据库失败");
        }
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            conn.execute("DELETE FROM note_versions", []).expect("清理版本失败");
            conn.execute("DELETE FROM note_trash", []).expect("清理回收站失败");
            conn.execute("DELETE FROM trash_subtrees", []).expect("清理子树失败");
        }

        restore_database_file(&backup_path, &db_path, None).expect("新版备份应恢复成功");
        assert_eq!(count_rows(&db_path, "note_versions"), 2, "A 与 B 历史版本都应保留");
        assert_eq!(count_rows(&db_path, "note_trash"), 1);
        assert_eq!(count_rows(&db_path, "trash_subtrees"), 1);
        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        let a_versions: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM note_versions WHERE note_id = 'n0'",
                [],
                |row| row.get(0),
            )
            .expect("统计 A 版本失败");
        let b_versions: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM note_versions WHERE note_id = 'n1'",
                [],
                |row| row.get(0),
            )
            .expect("统计 B 版本失败");
        assert_eq!((a_versions, b_versions), (1, 1));
    }

    #[test]
    fn shared_restore_pipeline_preserves_assistant_mentions_for_current_backup() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);
        let backup_path = dir.join("current-mention-backup.db");
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            conn.execute_batch(
                "
                INSERT INTO chat_conversations
                    (id, title, provider_id, created_at, updated_at)
                VALUES ('conv-mention', '整理：链表笔记快照', 'p-ollama',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status,
                     provider_id, model, retrieval_status, sources_json,
                     error_code, error_message, created_at, updated_at)
                VALUES ('msg-mention', 'conv-mention', 'user', 'agent',
                        '@链表笔记 整理当前笔记', 'complete', NULL, NULL,
                        'skipped', NULL, NULL, NULL,
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                ",
            )
            .expect("写入会话与消息失败");
            conn.execute(
                "INSERT INTO chat_message_mentions
                    (id, message_id, conversation_id, note_id, note_title, role,
                     start_offset, end_offset, created_at)
                 VALUES ('mention-1', 'msg-mention', 'conv-mention', 'n0',
                         '链表笔记快照', 'target', 0, 5, '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("写入提及快照失败");
            backup_to(&conn, &backup_path).expect("备份当前数据库失败");
        }
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            conn.execute_batch(
                "
                DELETE FROM chat_message_mentions;
                DELETE FROM chat_messages;
                DELETE FROM chat_conversations;
                ",
            )
            .expect("清理提及数据失败");
        }

        restore_database_file(&backup_path, &db_path, None).expect("新版备份应恢复成功");
        assert_eq!(count_rows(&db_path, "chat_message_mentions"), 1);
        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        let detail = crate::commands::assistant::get_chat_conversation_in_conn(
            &conn,
            "conv-mention",
        )
        .expect("恢复后应能读取会话详情");
        assert_eq!(detail.conversation.title, "整理：链表笔记快照");
        assert_eq!(detail.messages.len(), 1);
        let mentions = &detail.messages[0].mentions;
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].message_id, "msg-mention");
        assert_eq!(mentions[0].note_id, "n0");
        assert_eq!(mentions[0].note_title, "链表笔记快照");
        assert_eq!(mentions[0].role, "target");
        assert_eq!((mentions[0].start_offset, mentions[0].end_offset), (0, 5));
        assert_eq!(mentions[0].note_status, "available");
    }

    #[test]
    fn shared_restore_pipeline_upgrades_backup_without_mentions_and_reads_legacy_conversation() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);
        let old_backup_path = dir.join("pre-mentions-v8-backup.db");
        create_migrated_database(&old_backup_path, 1);
        {
            let conn = open_connection(&old_backup_path).expect("打开旧备份失败");
            conn.execute_batch(
                "
                DROP TABLE chat_message_mentions;
                INSERT INTO chat_conversations
                    (id, title, provider_id, created_at, updated_at)
                VALUES ('conv-legacy', '旧会话', 'p-ollama',
                        '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                INSERT INTO chat_messages
                    (id, conversation_id, role, mode, content, status,
                     provider_id, model, retrieval_status, sources_json,
                     error_code, error_message, created_at, updated_at)
                VALUES ('msg-legacy', 'conv-legacy', 'user', 'qa',
                        '旧会话消息', 'complete', NULL, NULL, 'skipped', NULL,
                        NULL, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                ",
            )
            .expect("构造无提及表旧备份失败");
        }
        assert!(!has_table(&old_backup_path, "chat_message_mentions"));

        restore_database_file(&old_backup_path, &db_path, None).expect("旧备份应恢复成功");
        assert_eq!(crate::db::current_schema_version(), 15);
        assert!(has_table(&db_path, "chat_message_mentions"));
        assert_eq!(count_rows(&db_path, "chat_message_mentions"), 0);

        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        let legacy = crate::commands::assistant::get_chat_conversation_in_conn(
            &conn,
            "conv-legacy",
        )
        .expect("旧会话应可读回");
        assert_eq!(legacy.conversation.title, "旧会话");
        assert_eq!(legacy.messages.len(), 1);
        assert_eq!(legacy.messages[0].content, "旧会话消息");
        assert!(legacy.messages[0].mentions.is_empty());

        conn.execute(
            "INSERT INTO chat_message_mentions
                (id, message_id, conversation_id, note_id, note_title, role,
                 start_offset, end_offset, created_at)
             VALUES ('mention-legacy', 'msg-legacy', 'conv-legacy', 'n0',
                     '旧会话补充提及', 'reference', 0, 2, '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("恢复后提及表应可写");
        let updated = crate::commands::assistant::get_chat_conversation_in_conn(
            &conn,
            "conv-legacy",
        )
        .expect("写入提及后应可读回");
        assert_eq!(updated.messages[0].mentions.len(), 1);
        assert_eq!(updated.messages[0].mentions[0].note_status, "available");
        assert_eq!(updated.messages[0].mentions[0].note_title, "旧会话补充提及");
    }

    #[test]
    fn shared_restore_pipeline_preserves_review_progress_for_current_backup() {
        let dir = TempDir::new();
        let db_path = dir.join("knowledge_graph.db");
        create_migrated_database(&db_path, 1);
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            conn.execute(
                "UPDATE notes SET content = '单链表插入复杂度？ :: O(1) #card' WHERE id = 'n0'",
                [],
            )
            .expect("写入卡片笔记失败");
            crate::review::sync::sync_note_cards_with_transaction(
                &conn,
                "n0",
                "单链表插入复杂度？ :: O(1) #card",
                chrono::Utc::now(),
            )
            .expect("生成卡片失败");
            conn.execute_batch(
                "
                UPDATE review_settings
                   SET desired_retention = 0.85, updated_at = '2026-02-01T00:00:00Z'
                 WHERE id = 1;
                UPDATE review_states
                   SET phase = 'review', due_at = '2026-02-10T00:00:00Z',
                       last_reviewed_at = '2026-02-01T00:00:00Z',
                       stability = 4.5, stability_fast = 4.2, difficulty = 5.5,
                       interval_days = 9, reps = 3, lapses = 1,
                       updated_at = '2026-02-01T00:00:00Z';
                INSERT INTO review_logs
                    (id, card_id, request_id, rating, phase_before, phase_after,
                     reviewed_at, day_key, elapsed_days, scheduled_days, duration_ms,
                     state_before, state_after, model_version, parameters_hash)
                SELECT 'rl-current', id, 'req-current', 3, 'learning', 'review',
                       '2026-02-01T00:00:00Z', '2026-02-01', 1, 9, 120,
                       NULL, '{}', 'fsrs-7', 'hash'
                  FROM review_cards LIMIT 1;
                ",
            )
            .expect("写入复习进度失败");
        }

        let backup_path = dir.join("current-backup.db");
        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            backup_to(&conn, &backup_path).expect("备份当前数据库失败");
        }

        {
            let conn = open_connection(&db_path).expect("打开数据库失败");
            conn.execute_batch(
                "
                UPDATE review_settings SET desired_retention = 0.9 WHERE id = 1;
                UPDATE review_states SET phase = 'new', due_at = NULL,
                       last_reviewed_at = NULL, stability = NULL,
                       stability_fast = NULL, difficulty = NULL,
                       interval_days = 0, reps = 0, lapses = 0;
                DELETE FROM review_logs;
                ",
            )
            .expect("模拟恢复前本地进度变化失败");
        }

        restore_database_file(&backup_path, &db_path, None).expect("新版备份应恢复成功");

        let conn = open_connection(&db_path).expect("打开恢复后的数据库失败");
        let retention: f64 = conn
            .query_row(
                "SELECT desired_retention FROM review_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .expect("读取复习设置失败");
        assert!((retention - 0.85).abs() < 1e-9, "应保留备份中的复习设置");
        let (phase, reps, lapses): (String, i64, i64) = conn
            .query_row(
                "SELECT phase, reps, lapses FROM review_states LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("读取复习状态失败");
        assert_eq!((phase.as_str(), reps, lapses), ("review", 3, 1));
        let log_count = count_rows(&db_path, "review_logs");
        assert_eq!(log_count, 1);
        let request_id: String = conn
            .query_row("SELECT request_id FROM review_logs LIMIT 1", [], |row| {
                row.get(0)
            })
            .expect("读取复习日志失败");
        assert_eq!(request_id, "req-current");
    }
}
