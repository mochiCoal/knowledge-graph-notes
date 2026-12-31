use super::*;
pub(super) fn fixture() -> (tempfile::TempDir, Connection, Document) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    db::initialize_database_at(&path).unwrap();
    let c = db::open_connection(&path).unwrap();
    let bytes = b"%PDF-1.4\nfixture";
    let key = format!("{:x}", Sha256::digest(bytes));
    let dest = file(&root(&path), &key).unwrap();
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    fs::write(dest, bytes).unwrap();
    c.execute_batch("INSERT INTO courses(id,name,created_at,updated_at) VALUES('a','A','t','t'),('b','B','t','t')").unwrap();
    for id in ["pdf", "other"] {
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at) VALUES(?1,'a',?1,'a.pdf','pdf',?2,?3,'t','t')",params![id,bytes.len() as i64,key]).unwrap();
    }
    (
        dir,
        c,
        Document {
            id: "pdf".into(),
            digest: key,
            total: 3,
        },
    )
}
pub(super) fn sample() -> Version {
    Version {
        levels: 3,
        coverage: Coverage {
            visited: 3,
            ..Default::default()
        },
        entries: vec![Entry {
            id: "30432008-23b9-428c-a040-d2d54857c79a".into(),
            title: "第一章".into(),
            page: 1,
            depth: 0,
            origin: Origin::Text,
            edited: false,
            reviewed: true,
        }],
    }
}
#[test]
fn upgrade_replays_keep_reading_state() {
    let (_dir, c, doc) = fixture();
    reading::save_progress(&c, &doc.id, "page:2", 1.0).unwrap();
    reading::add_bookmark(&c, &doc.id, "mark", "page:1").unwrap();
    reading::save_draft(&c, &doc.id, "draft").unwrap();
    reading::index_sections(
        &c,
        &doc.id,
        vec![reading::SectionInput {
            locator: "page:1".into(),
            title: "t".into(),
            content: "original".into(),
        }],
    )
    .unwrap();
    c.execute_batch("DROP TABLE material_pdf_outlines").unwrap();
    for _ in 0..2 {
        db::run_migrations(&c).unwrap()
    }
    for table in [
        "material_reading_progress",
        "material_bookmarks",
        "material_note_drafts",
        "material_sections",
        "material_index_state",
    ] {
        assert_eq!(
            c.query_row(
                &format!("SELECT count(*) FROM {table} WHERE material_id='pdf'"),
                [],
                |r| r.get::<_, i32>(0)
            )
            .unwrap(),
            1
        );
    }
    assert!(c.table_exists(None, "material_pdf_outlines").unwrap());
}
