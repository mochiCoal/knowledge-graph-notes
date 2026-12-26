use super::*;
use crate::{backup, commands::course_transfer, review::subtree_trash};
use chrono::Utc;
use tempfile::{TempDir, tempdir};

struct Library {
    c: Connection,
    base: PathBuf,
    db: PathBuf,
    _dir: TempDir,
}
impl Library {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let db = dir.path().join("library.db");
        db::initialize_database_at(&db).unwrap();
        let c = db::open_connection(&db).unwrap();
        Self {
            c,
            base: root(&db),
            db,
            _dir: dir,
        }
    }
    fn stage(&self, content: &str) -> Item {
        let src = self.db.with_file_name("第一课.md");
        fs::write(&src, content).unwrap();
        let i = prepare(&self.base, &src).unwrap();
        fs::remove_file(src).unwrap();
        i
    }
    fn add(&self, i: &Item, to: Option<&str>) -> Res<String> {
        commit(
            &self.c,
            &self.base,
            Commit {
                id: i.id.clone(),
                name: i.name.clone(),
                course: "数学".into(),
                description: String::new(),
                target: to.map(String::from),
                keep: false,
                original_only: false,
            },
        )
    }
}
#[test]
fn commit_is_idempotent_and_failed_items_can_retry() {
    let f = Library::new();
    let a = f.stage("# 导数\n#card");
    assert!(f.add(&a, Some("deleted")).is_err());
    assert!(course::list_all_courses(&f.c).unwrap().is_empty());
    let id = f.add(&a, None).unwrap();
    assert_eq!(f.add(&a, None).unwrap(), id);
    let b = f.stage("# 导数\n#card");
    assert!(f.add(&b, Some(&id)).is_err());
    assert!(f.add(&b, None).is_err());
    assert_eq!(list(&f.c, false).unwrap().len(), 1);
    let course = course::find_course(&f.c, &id).unwrap().unwrap();
    assert_eq!((course.note_count, course.knowledge_point_count), (0, 0));
    assert_eq!(
        digest(&file(&f.base, &a.digest).unwrap()).unwrap(),
        a.digest
    );
}
#[test]
fn invalid_files_and_untrusted_paths_are_rejected() {
    for (kind, bytes) in [
        ("pdf", &b"not pdf"[..]),
        ("docx", b"PK"),
        ("pptx", b"bad"),
        ("txt", b"\xff"),
        ("md", b""),
        ("doc", b"fake"),
    ] {
        assert!(copy_checked(kind, bytes, std::io::sink()).is_err())
    }
    assert!(stage(Path::new("."), "../file").is_err());
    assert!(file(Path::new("."), "../file").is_err());
    assert!(!name_ok("../x.pdf"));
}
#[test]
fn interrupted_import_cleans_only_unreferenced_content() {
    let f = Library::new();
    let a = f.stage("a");
    f.add(&a, None).unwrap();
    let b = f.stage("b");
    install(&f.c, &f.base, &stage(&f.base, &b.id).unwrap(), &b.digest).unwrap();
    startup(&f.db).unwrap();
    assert!(!stage(&f.base, &b.id).unwrap().exists());
    assert!(!file(&f.base, &b.digest).unwrap().exists());
    assert!(file(&f.base, &a.digest).unwrap().exists());
}
#[test]
fn course_and_independent_trash_roundtrip_across_directories() {
    let f = Library::new();
    let a = f.stage("a");
    let id = f.add(&a, None).unwrap();
    let mut b = f.stage("b");
    b.name = "第二章".into();
    f.add(&b, Some(&id)).unwrap();
    change(&f.c, &a.id, "trash", "").unwrap();
    let batch = subtree_trash::capture_and_delete_course(&f.c, &id, Utc::now()).unwrap();
    assert!(list(&f.c, false).unwrap().is_empty());
    let copy = f.db.with_file_name("test.db");
    backup::backup_to(&f.c, &copy).unwrap();
    let g = Library::new();
    backup::replace_database(&copy, &g.db.with_file_name("new.db")).unwrap();
    let c = db::open_connection(&g.db.with_file_name("new.db")).unwrap();
    assert_eq!(list(&c, true).unwrap().len(), 1);
    subtree_trash::restore_trash_subtree_at(&c, &batch.batch_id, &Default::default(), Utc::now())
        .unwrap();
    assert_eq!(list(&c, false).unwrap().len(), 1);
    change(&c, &a.id, "restore", &id).unwrap();
    assert_eq!(list(&c, false).unwrap().len(), 2);
    for item in [a, b] {
        assert_eq!(
            digest(&file(&g.base, &item.digest).unwrap()).unwrap(),
            item.digest
        )
    }
}
#[test]
fn full_course_package_and_shared_original_survive_purge() {
    let f = Library::new();
    let a = f.stage("content");
    let id = f.add(&a, None).unwrap();
    let pkg = course_transfer::load_package(&f.c, &id).unwrap();
    let path = f.db.with_file_name("完整课程.kgn");
    write_course(&f.c, &id, &pkg, &path).unwrap();
    let mut g = Library::new();
    for _ in 0..2 {
        let (pkg, items, source) = read_course(&path).unwrap();
        course_transfer::import_full(&mut g.c, pkg, Some((items, source))).unwrap();
    }
    let all = list(&g.c, false).unwrap();
    assert_eq!(all.len(), 2);
    assert_ne!(all[0].id, a.id);
    assert_ne!(all[0].course_id, all[1].course_id);
    for (index, i) in all.iter().enumerate() {
        change(&g.c, &i.id, "trash", "").unwrap();
        change(&g.c, &i.id, "purge", "").unwrap();
        collect(&g.c, &g.base).unwrap();
        assert_eq!(file(&g.base, &i.digest).unwrap().exists(), index == 0);
    }
}
#[test]
fn corrupted_backup_cannot_replace_active_library() {
    let f = Library::new();
    let a = f.stage("new");
    f.add(&a, None).unwrap();
    let copy = f.db.with_file_name("broken.db");
    backup::backup_to(&f.c, &copy).unwrap();
    db::open_connection(&copy)
        .unwrap()
        .execute("UPDATE material_chunks_v1 SET data=x'000000'", [])
        .unwrap();
    let g = Library::new();
    let old = g.stage("old");
    g.add(&old, None).unwrap();
    drop(g.c);
    assert!(backup::restore_from(&copy, &g.db).is_err());
    let c = db::open_connection(&g.db).unwrap();
    assert_eq!(list(&c, false).unwrap()[0].digest, old.digest);
    assert!(file(&g.base, &old.digest).unwrap().exists());
}
#[test]
fn cloud_excludes_materials_until_explicit_opt_in() {
    let f = Library::new();
    let a = f.stage("cloud");
    f.add(&a, None).unwrap();
    for allow in [false, true] {
        if allow {
            fs::write(f.base.join("cloud-opt-in"), b"yes").unwrap();
        }
        let path = f.db.with_file_name(format!("{allow}.db"));
        f.c.execute("VACUUM INTO ?1", [path.to_str().unwrap()])
            .unwrap();
        let c = db::open_connection(&path).unwrap();
        pack(&c, &f.db, true).unwrap();
        assert_eq!(list(&c, false).unwrap().len(), usize::from(allow));
        assert_eq!(c.table_exists(None, "material_chunks_v1").unwrap(), allow);
        drop(c);
        let g = Library::new();
        unpack(&path, &g.db).unwrap();
        assert_eq!(file(&g.base, &a.digest).unwrap().exists(), allow);
    }
}

#[test]
fn utf8_split_across_chunks_is_preserved_and_partial_tail_is_rejected() {
    let text = format!("{}中文", "a".repeat(CHUNK + 31));
    let mut output = Vec::new();
    copy_checked("txt", text.as_bytes(), &mut output).unwrap();
    assert_eq!(text.as_bytes(), output);
    assert!(copy_checked("md", &output[..output.len() - 1], std::io::sink()).is_err());
}

#[test]
fn expiry_and_course_purge_release_last_reference() {
    let f = Library::new();
    let a = f.stage("a");
    let id = f.add(&a, None).unwrap();
    let mut b = f.stage("b");
    b.name = "b".into();
    f.add(&b, Some(&id)).unwrap();
    change(&f.c, &b.id, "trash", "").unwrap();
    let course = subtree_trash::capture_and_delete_course(&f.c, &id, Utc::now()).unwrap();
    subtree_trash::purge_trash_subtree_at(&f.c, &course.batch_id).unwrap();
    collect(&f.c, &f.base).unwrap();
    assert!(!file(&f.base, &a.digest).unwrap().exists());
    assert!(file(&f.base, &b.digest).unwrap().exists());
    trash::purge_expired_trash(&f.c, Utc::now() + chrono::Duration::days(365)).unwrap();
    collect(&f.c, &f.base).unwrap();
    assert!(!file(&f.base, &b.digest).unwrap().exists());
}

#[test]
fn failed_stream_and_invalid_package_do_not_change_the_library() {
    struct NoSpace;
    impl Write for NoSpace {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("磁盘空间不足"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert!(
        copy_checked("txt", &b"abc"[..], NoSpace)
            .unwrap_err()
            .contains("空间不足")
    );
    let f = Library::new();
    let a = f.stage("a");
    let id = f.add(&a, None).unwrap();
    let pkg = course_transfer::load_package(&f.c, &id).unwrap();
    let path = f.db.with_file_name("invalid.kgn");
    write_course(&f.c, &id, &pkg, &path).unwrap();
    let bad = db::open_connection(&path).unwrap();
    bad.execute(
        "UPDATE course_v1 SET items=replace(items, ?1, '../escape')",
        [&a.digest],
    )
    .unwrap();
    drop(bad);
    assert!(read_course(&path).is_err());
    assert_eq!(list(&f.c, false).unwrap().len(), 1);
    assert!(!f.base.join("escape").exists());
}

#[test]
fn rename_move_and_backup_after_missing_original() {
    let f = Library::new();
    let a = f.stage("a");
    let id = f.add(&a, None).unwrap();
    f.c.execute("INSERT INTO courses VALUES('other','other','','t','t')", [])
        .unwrap();
    change(&f.c, &a.id, "move", "other").unwrap();
    change(&f.c, &a.id, "rename", "renamed").unwrap();
    let row = list(&f.c, false).unwrap().pop().unwrap();
    assert_eq!(row.name, "renamed");
    assert_eq!(row.course_id.as_deref(), Some("other"));
    let path = f.db.with_file_name("backup.db");
    backup::backup_to(&f.c, &path).unwrap();
    let original_backup = digest(&path).unwrap();
    let original = file(&f.base, &a.digest).unwrap();
    fs::remove_file(&original).unwrap();
    assert!(backup::backup_to(&f.c, &path).is_err());
    assert_eq!(digest(&path).unwrap(), original_backup);
    let replacement = f.stage("a");
    install(
        &f.c,
        &f.base,
        &stage(&f.base, &replacement.id).unwrap(),
        &a.digest,
    )
    .unwrap();
    assert_eq!(digest(&original).unwrap(), a.digest);
    change(&f.c, &a.id, "trash", "").unwrap();
    f.c.execute("DELETE FROM courses WHERE id='other'", [])
        .unwrap();
    change(&f.c, &a.id, "restore", &id).unwrap();
    assert_eq!(list(&f.c, false).unwrap()[0].course_id.as_ref(), Some(&id));
}

#[test]
fn reading_progress_bookmarks_index_and_draft_lifecycle() {
    let f = Library::new();
    let a = f.stage("# 导数\n内容");
    let course = f.add(&a, None).unwrap();
    let state = reading::get_state(&f.c, &a.id).unwrap();
    assert!(state.progress.is_none());
    assert!(state.bookmarks.is_empty());
    assert!(!state.indexed);
    assert_eq!(state.section_count, 0);
    assert_eq!(state.parse_version, reading::PARSE_VERSION);

    assert!(reading::save_progress(&f.c, &a.id, "page:1", 1.0).is_err());
    assert!(reading::save_progress(&f.c, &a.id, "offset:2", 0.2).is_err());
    assert!(reading::save_progress(&f.c, &a.id, "offset:2", 3.5).is_err());
    assert!(reading::save_progress(&f.c, &a.id, "offset:2", f64::NAN).is_err());
    reading::save_progress(&f.c, &a.id, "offset:2", 1.5).unwrap();
    let state = reading::get_state(&f.c, &a.id).unwrap();
    let progress = state.progress.expect("应保存进度");
    assert_eq!(progress.locator, "offset:2");
    assert!((progress.zoom - 1.5).abs() < 1e-9);

    assert!(reading::add_bookmark(&f.c, &a.id, "x", "page:1").is_err());
    assert!(reading::add_bookmark(&f.c, &a.id, "坏\n标题", "offset:0").is_err());
    let auto = reading::add_bookmark(&f.c, &a.id, "  ", "offset:2").unwrap();
    assert_eq!(auto.title, "文本第 2 字");
    let bm = reading::add_bookmark(&f.c, &a.id, "重点", "offset:10").unwrap();
    assert_eq!(reading::get_state(&f.c, &a.id).unwrap().bookmarks.len(), 2);
    assert!(reading::delete_bookmark(&f.c, "missing").is_err());
    reading::delete_bookmark(&f.c, &bm.id).unwrap();
    let remaining = reading::get_state(&f.c, &a.id).unwrap().bookmarks;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, auto.id);

    let sections = |locator: &str, title: &str, content: &str| reading::SectionInput {
        locator: locator.into(),
        title: title.into(),
        content: content.into(),
    };
    assert!(
        reading::index_sections(
            &f.c,
            &a.id,
            vec![sections("offset:0", "标题", "正文"), sections("offset:6", "空", "   ")]
        )
        .unwrap()
            == 1
    );
    let state = reading::get_state(&f.c, &a.id).unwrap();
    assert!(state.indexed);
    assert_eq!(state.section_count, 1);
    assert!(reading::index_sections(&f.c, &a.id, vec![sections("bad", "", "x")]).is_err());
    assert_eq!(reading::get_state(&f.c, &a.id).unwrap().section_count, 1);
    assert_eq!(
        reading::index_sections(
            &f.c,
            &a.id,
            vec![
                sections("offset:0", "一", "第一段"),
                sections("offset:4", "二", "第二段")
            ]
        )
        .unwrap(),
        2
    );
    reading::clear_sections(&f.c, &a.id).unwrap();
    let state = reading::get_state(&f.c, &a.id).unwrap();
    assert!(!state.indexed);
    assert_eq!(state.section_count, 0);
    assert_eq!(
        f.c.query_row("SELECT COUNT(*) FROM material_sections WHERE material_id=?1", [&a.id], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );

    assert!(reading::get_draft(&f.c, &a.id).unwrap().is_none());
    let stamp = reading::save_draft(&f.c, &a.id, "# 草稿").unwrap();
    let draft = reading::get_draft(&f.c, &a.id).unwrap().unwrap();
    assert_eq!(draft.content, "# 草稿");
    assert_eq!(draft.updated_at, stamp);
    assert!(reading::save_draft(&f.c, &a.id, &"a".repeat(2 * 1024 * 1024 + 1)).is_err());

    // 移入回收站仍保留附属数据，彻底清除后级联删除。
    change(&f.c, &a.id, "trash", "").unwrap();
    assert!(reading::get_state(&f.c, &a.id).is_err());
    assert!(reading::get_draft(&f.c, &a.id).is_err());
    change(&f.c, &a.id, "purge", "").unwrap();
    for table in [
        "material_reading_progress",
        "material_bookmarks",
        "material_note_drafts",
        "material_sections",
        "material_index_state",
    ] {
        assert_eq!(
            f.c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0,
            "{table} 应随资料清除"
        );
    }
    let _ = course;
}

#[test]
fn bookmark_limit_is_enforced() {
    let f = Library::new();
    let a = f.stage("文本");
    f.add(&a, None).unwrap();
    for i in 0..reading::MAX_BOOKMARKS {
        reading::add_bookmark(&f.c, &a.id, &format!("书签{i}"), "offset:0").unwrap();
    }
    let err = reading::add_bookmark(&f.c, &a.id, "超限", "offset:0").unwrap_err();
    assert!(err.contains("500"), "{err}");
}

#[test]
fn legacy_office_conversion_requires_available_converter() {
    let f = Library::new();
    assert_eq!(convert::converter_target("doc"), Some("docx"));
    assert_eq!(convert::converter_target("ppt"), Some("pptx"));
    assert_eq!(convert::converter_target("docx"), None);
    assert_eq!(convert::converter_target("pdf"), None);

    let missing = convert::status_from(None);
    assert!(!missing.available);
    assert!(missing.path.is_empty());
    let absent = convert::status_from(Some(f.db.with_file_name("no-soffice.exe")));
    assert!(!absent.available);

    let src = f.db.with_file_name("旧课件.doc");
    fs::write(&src, b"legacy word").unwrap();
    let err = prepare_with(&f.base, &src, None).unwrap_err();
    assert!(err.contains("本地转换组件"), "{err}");
    // 缺失转换组件不应留下暂存文件。
    let staged: Vec<_> = fs::read_dir(f.base.join("staging"))
        .map(|it| it.flatten().collect())
        .unwrap_or_default();
    assert!(staged.is_empty());

    let src_ppt = f.db.with_file_name("旧课件.ppt");
    fs::write(&src_ppt, b"legacy ppt").unwrap();
    assert!(prepare_with(&f.base, &src_ppt, None).is_err());

    let fake = f.db.with_file_name("fake-soffice.exe");
    fs::write(&fake, b"not a real converter").unwrap();
    let err = prepare_with(&f.base, &src, Some(fake.clone())).unwrap_err();
    assert!(err.contains("旧版 Office 转换失败"), "{err}");

    let out = f.db.with_file_name("convert-out");
    let err = convert::convert_legacy("doc", &src, &out, &f.db.with_file_name("no-soffice.exe"))
        .unwrap_err();
    assert!(err.contains("未检测到本地转换组件"), "{err}");
    assert!(convert::convert_legacy("txt", &src, &out, &fake).is_err());

    // 未安装转换组件时五种基础格式仍可正常暂存。
    let md = f.stage("基础格式");
    assert_eq!(md.kind, "md");
    let src_txt = f.db.with_file_name("基础.txt");
    fs::write(&src_txt, "纯文本").unwrap();
    assert!(prepare_with(&f.base, &src_txt, None).is_ok());
}
