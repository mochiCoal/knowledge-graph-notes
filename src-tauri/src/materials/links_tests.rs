use super::links::{
    self, ExcerptInput, add_excerpt, add_material_tag_link, delete_excerpt, list_excerpts,
    list_material_links, list_material_tags, list_point_links, remove_material_tag_link,
    resolve_reference,
};
use super::*;
use crate::commands::{course_transfer, knowledge_point};
use crate::review::subtree_trash;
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

fn insert_course(c: &Connection, id: &str, name: &str) {
    c.execute(
        "INSERT INTO courses(id,name,description,created_at,updated_at) VALUES(?1,?2,'','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
        params![id, name],
    )
    .unwrap();
}

fn insert_point(c: &Connection, id: &str, course: &str, title: &str) {
    c.execute(
        "INSERT INTO knowledge_points(id,course_id,parent_id,title,description,created_at,updated_at)
         VALUES(?1,?2,NULL,?3,'','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
        params![id, course, title],
    )
    .unwrap();
}

#[test]
fn links_tags_and_excerpts_lifecycle() {
    let f = Library::new();
    let item = f.stage("# 导数\n定义与性质\n");
    let course = f.add(&item, None).unwrap();
    insert_point(&f.c, "p1", &course, "导数");
    insert_point(&f.c, "p2", &course, "极限");
    insert_course(&f.c, "other", "物理");
    insert_point(&f.c, "p3", "other", "力学");

    let link =
        links::link_material_point(&f.c, &item.id, "p1", Some("offset:0"), Some("offset:5"))
            .unwrap();
    assert_eq!(link.knowledge_point_title, "导数");
    assert_eq!(link.locator.as_deref(), Some("offset:0"));
    assert_eq!(link.end_locator.as_deref(), Some("offset:5"));
    links::link_material_point(&f.c, &item.id, "p2", None, None).unwrap();
    // 重复关联更新范围而不是新增记录
    let updated =
        links::link_material_point(&f.c, &item.id, "p1", Some("offset:1"), Some("offset:3"))
            .unwrap();
    assert_eq!(updated.locator.as_deref(), Some("offset:1"));
    let all = list_material_links(&f.c, &item.id).unwrap();
    assert_eq!(all.len(), 2);
    let point_links = list_point_links(&f.c, "p1").unwrap();
    assert_eq!(point_links.len(), 1);
    assert_eq!(point_links[0].material_name, "第一课.md");
    assert_eq!(point_links[0].end_locator.as_deref(), Some("offset:3"));

    assert!(
        links::link_material_point(&f.c, &item.id, "p3", None, None)
            .unwrap_err()
            .contains("同一课程")
    );
    assert!(
        links::link_material_point(&f.c, &item.id, "p1", Some("offset:5"), Some("offset:1"))
            .unwrap_err()
            .contains("结束位置")
    );
    assert!(
        links::link_material_point(&f.c, &item.id, "p1", Some("offset:1"), None)
            .unwrap_err()
            .contains("同时填写")
    );
    assert!(
        links::link_material_point(&f.c, &item.id, "p1", Some("page:1"), Some("page:2")).is_err()
    );
    links::unlink_material_point(&f.c, &item.id, "p2").unwrap();
    assert_eq!(list_material_links(&f.c, &item.id).unwrap().len(), 1);
    assert!(links::unlink_material_point(&f.c, &item.id, "p2").is_err());

    f.c.execute("INSERT INTO tags(id,name) VALUES('t1','重点')", [])
        .unwrap();
    add_material_tag_link(&f.c, &item.id, "t1").unwrap();
    add_material_tag_link(&f.c, &item.id, "t1").unwrap();
    assert_eq!(
        list_material_tags(&f.c, &item.id).unwrap()[0].name,
        "重点"
    );
    assert!(add_material_tag_link(&f.c, &item.id, "missing").is_err());
    remove_material_tag_link(&f.c, &item.id, "t1").unwrap();
    assert!(list_material_tags(&f.c, &item.id).unwrap().is_empty());
    assert!(remove_material_tag_link(&f.c, &item.id, "t1").is_err());

    let excerpt = add_excerpt(
        &f.c,
        ExcerptInput {
            material_id: item.id.clone(),
            knowledge_point_id: Some("p1".into()),
            locator: "offset:0".into(),
            end_locator: Some("offset:5".into()),
            chapter: "导数".into(),
            quote: "# 导数".into(),
            note: "标题".into(),
        },
    )
    .unwrap();
    assert_eq!(excerpt.knowledge_point_id.as_deref(), Some("p1"));
    assert_eq!(excerpt.material_name, "第一课.md");
    assert_eq!(list_excerpts(&f.c, &item.id).unwrap().len(), 1);
    assert!(
        add_excerpt(
            &f.c,
            ExcerptInput {
                material_id: item.id.clone(),
                knowledge_point_id: Some("p3".into()),
                locator: "offset:0".into(),
                end_locator: None,
                chapter: String::new(),
                quote: "x".into(),
                note: String::new(),
            },
        )
        .unwrap_err()
        .contains("同一课程")
    );
    assert!(
        add_excerpt(
            &f.c,
            ExcerptInput {
                material_id: item.id.clone(),
                knowledge_point_id: None,
                locator: "page:1".into(),
                end_locator: None,
                chapter: String::new(),
                quote: "x".into(),
                note: String::new(),
            },
        )
        .is_err()
    );
    assert!(
        add_excerpt(
            &f.c,
            ExcerptInput {
                material_id: item.id.clone(),
                knowledge_point_id: None,
                locator: "offset:0".into(),
                end_locator: None,
                chapter: String::new(),
                quote: "   ".into(),
                note: String::new(),
            },
        )
        .is_err()
    );
    delete_excerpt(&f.c, &excerpt.id).unwrap();
    assert!(list_excerpts(&f.c, &item.id).unwrap().is_empty());
    assert!(delete_excerpt(&f.c, &excerpt.id).is_err());

    // 删除知识点只解除对应关联；删除资料级联清理摘录与关联
    let excerpt2 = add_excerpt(
        &f.c,
        ExcerptInput {
            material_id: item.id.clone(),
            knowledge_point_id: Some("p1".into()),
            locator: "offset:0".into(),
            end_locator: None,
            chapter: String::new(),
            quote: "# 导数".into(),
            note: String::new(),
        },
    )
    .unwrap();
    f.c.execute("DELETE FROM knowledge_points WHERE id='p1'", [])
        .unwrap();
    assert!(list_material_links(&f.c, &item.id).unwrap().is_empty());
    assert!(
        list_excerpts(&f.c, &item.id).unwrap()[0]
            .knowledge_point_id
            .is_none()
    );
    assert_eq!(excerpt2.material_id, item.id);
    f.c.execute("DELETE FROM materials WHERE id=?1", [&item.id])
        .unwrap();
    let remaining: i64 = f
        .c
        .query_row(
            "SELECT (SELECT COUNT(*) FROM material_excerpts) + (SELECT COUNT(*) FROM material_tags) + (SELECT COUNT(*) FROM material_knowledge_points)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0);
}

#[test]
fn moving_material_and_point_clears_cross_course_links() {
    let f = Library::new();
    let item = f.stage("# 导数\n定义与性质\n");
    let course = f.add(&item, None).unwrap();
    insert_course(&f.c, "other", "物理");
    insert_point(&f.c, "p1", &course, "导数");
    insert_point(&f.c, "p2", "other", "力学");
    links::link_material_point(&f.c, &item.id, "p1", Some("offset:0"), Some("offset:5")).unwrap();
    let excerpt = add_excerpt(
        &f.c,
        ExcerptInput {
            material_id: item.id.clone(),
            knowledge_point_id: Some("p1".into()),
            locator: "offset:0".into(),
            end_locator: None,
            chapter: String::new(),
            quote: "# 导数".into(),
            note: String::new(),
        },
    )
    .unwrap();

    let impact = links::material_move_impact(&f.c, &item.id, "other").unwrap();
    assert_eq!(impact.links.len(), 1);
    assert_eq!(impact.target_course_name, "物理");
    assert!(links::material_move_impact(&f.c, &item.id, "nope").is_err());

    change(&f.c, &item.id, "move", "other").unwrap();
    assert!(list_material_links(&f.c, &item.id).unwrap().is_empty());
    assert!(list_point_links(&f.c, "p1").unwrap().is_empty());
    assert!(
        list_excerpts(&f.c, &item.id).unwrap()[0]
            .knowledge_point_id
            .is_none()
    );
    assert!(
        links::material_move_impact(&f.c, &item.id, "other")
            .unwrap()
            .links
            .is_empty()
    );

    // 资料恢复到同课程目标保留有效关联，恢复到跨课程目标解除关联
    links::link_material_point(&f.c, &item.id, "p2", None, None).unwrap();
    change(&f.c, &item.id, "trash", "").unwrap();
    change(&f.c, &item.id, "restore", "other").unwrap();
    let restored = list_material_links(&f.c, &item.id).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].knowledge_point_id, "p2");
    change(&f.c, &item.id, "trash", "").unwrap();
    change(&f.c, &item.id, "restore", &course).unwrap();
    assert!(list_material_links(&f.c, &item.id).unwrap().is_empty());

    // 知识点迁移到另一课程：清理指向旧课程资料的关联并给出影响
    change(&f.c, &item.id, "move", &course).unwrap();
    links::link_material_point(&f.c, &item.id, "p1", None, None).unwrap();
    let pimpact = links::point_move_impact(&f.c, "p1", "other").unwrap();
    assert_eq!(pimpact.links.len(), 1);
    assert_eq!(pimpact.links[0].material_id, item.id);
    knowledge_point::move_point_to_course(&f.c, "p1", "other").unwrap();
    assert!(list_material_links(&f.c, &item.id).unwrap().is_empty());
    assert!(
        links::link_material_point(&f.c, &item.id, "p1", None, None)
            .unwrap_err()
            .contains("同一课程")
    );
    assert_eq!(excerpt.material_id, item.id);
}

#[test]
fn trash_restore_rebuilds_only_valid_links() {
    let f = Library::new();
    let item = f.stage("# 导数\n定义与性质\n");
    let course = f.add(&item, None).unwrap();
    insert_point(&f.c, "p1", &course, "导数");
    insert_point(&f.c, "p2", &course, "极限");
    links::link_material_point(&f.c, &item.id, "p1", Some("offset:0"), Some("offset:5")).unwrap();
    links::link_material_point(&f.c, &item.id, "p2", None, None).unwrap();
    let excerpt = add_excerpt(
        &f.c,
        ExcerptInput {
            material_id: item.id.clone(),
            knowledge_point_id: Some("p1".into()),
            locator: "offset:0".into(),
            end_locator: None,
            chapter: String::new(),
            quote: "# 导数".into(),
            note: String::new(),
        },
    )
    .unwrap();

    // 知识点回收站：删除时级联移除关联并清空摘录知识点，恢复后仅重建有效关联
    let capture = subtree_trash::capture_and_delete_point(&f.c, "p1", Utc::now()).unwrap();
    assert_eq!(list_material_links(&f.c, &item.id).unwrap().len(), 1);
    assert!(
        list_excerpts(&f.c, &item.id).unwrap()[0]
            .knowledge_point_id
            .is_none()
    );
    subtree_trash::restore_trash_subtree_at(
        &f.c,
        &capture.batch_id,
        &Default::default(),
        Utc::now(),
    )
    .unwrap();
    let restored = list_material_links(&f.c, &item.id).unwrap();
    assert_eq!(restored.len(), 2);
    let restored_p1 = restored
        .iter()
        .find(|l| l.knowledge_point_id == "p1")
        .unwrap();
    assert_eq!(restored_p1.end_locator.as_deref(), Some("offset:5"));
    assert_eq!(
        list_excerpts(&f.c, &item.id).unwrap()[0]
            .knowledge_point_id
            .as_deref(),
        Some("p1")
    );

    // 课程回收站：恢复课程后重建资料关联
    let course_capture =
        subtree_trash::capture_and_delete_course(&f.c, &course, Utc::now()).unwrap();
    assert!(
        list_material_links(&f.c, &item.id)
            .unwrap_err()
            .contains("资料已移除")
    );
    subtree_trash::restore_trash_subtree_at(
        &f.c,
        &course_capture.batch_id,
        &Default::default(),
        Utc::now(),
    )
    .unwrap();
    assert_eq!(list_material_links(&f.c, &item.id).unwrap().len(), 2);

    // 资料已移动到其它课程时，恢复知识点不重建跨课程失效关联
    insert_course(&f.c, "other", "物理");
    let capture2 = subtree_trash::capture_and_delete_point(&f.c, "p1", Utc::now()).unwrap();
    change(&f.c, &item.id, "move", "other").unwrap();
    subtree_trash::restore_trash_subtree_at(
        &f.c,
        &capture2.batch_id,
        &Default::default(),
        Utc::now(),
    )
    .unwrap();
    assert!(list_material_links(&f.c, &item.id).unwrap().is_empty());
    assert!(
        list_excerpts(&f.c, &item.id).unwrap()[0]
            .knowledge_point_id
            .is_none()
    );
    assert_eq!(excerpt.material_id, item.id);
}

#[test]
fn resolve_reference_survives_rename_and_reports_reasons() {
    let f = Library::new();
    let item = f.stage("# 导数\n定义与性质\n");
    let course = f.add(&item, None).unwrap();
    let reference = format!("material://{}#offset:0", item.id);
    let ok = resolve_reference(&f.c, &reference);
    assert_eq!(ok.status, "ok");
    assert_eq!(ok.material_name.as_deref(), Some("第一课.md"));
    assert_eq!(ok.locator_label, "文本第 0 字");
    assert_eq!(ok.course_id.as_deref(), Some(course.as_str()));
    assert!(ok.href.unwrap().contains(&item.id));

    change(&f.c, &item.id, "rename", "重命名.md").unwrap();
    let renamed = resolve_reference(&f.c, &reference);
    assert_eq!(renamed.status, "ok");
    assert_eq!(renamed.material_name.as_deref(), Some("重命名.md"));

    let full = resolve_reference(&f.c, &format!("material://{}", item.id));
    assert_eq!(full.status, "ok");
    assert_eq!(full.locator_label, "全文");

    let wrong_locator = resolve_reference(&f.c, &format!("material://{}#page:1", item.id));
    assert_eq!(wrong_locator.status, "invalid");
    assert!(wrong_locator.reason.contains("格式"));
    assert_eq!(resolve_reference(&f.c, "not-a-link").status, "invalid");
    assert_eq!(resolve_reference(&f.c, "material://").status, "invalid");
    assert_eq!(
        resolve_reference(&f.c, "material://missing-id").status,
        "missing"
    );

    change(&f.c, &item.id, "trash", "").unwrap();
    let trashed = resolve_reference(&f.c, &reference);
    assert_eq!(trashed.status, "trashed");
    assert!(trashed.reason.contains("回收站"));
    change(&f.c, &item.id, "restore", &course).unwrap();

    subtree_trash::capture_and_delete_course(&f.c, &course, Utc::now()).unwrap();
    let course_trashed = resolve_reference(&f.c, &reference);
    assert_eq!(course_trashed.status, "trashed");
    assert!(course_trashed.reason.contains("课程"));
}

#[test]
fn kgn_round_trip_preserves_metadata_and_rewrites_note_references() {
    let f = Library::new();
    let item = f.stage("# 导数\n定义与性质\n");
    let course = f.add(&item, None).unwrap();
    insert_point(&f.c, "p1", &course, "导数");
    links::link_material_point(&f.c, &item.id, "p1", Some("offset:0"), Some("offset:5")).unwrap();
    f.c.execute("INSERT INTO tags(id,name) VALUES('t1','重点')", [])
        .unwrap();
    add_material_tag_link(&f.c, &item.id, "t1").unwrap();
    add_excerpt(
        &f.c,
        ExcerptInput {
            material_id: item.id.clone(),
            knowledge_point_id: Some("p1".into()),
            locator: "offset:0".into(),
            end_locator: Some("offset:5".into()),
            chapter: "导数".into(),
            quote: "# 导数".into(),
            note: "重点".into(),
        },
    )
    .unwrap();
    f.c.execute(
        "INSERT INTO notes(id,knowledge_point_id,title,content,created_at,updated_at)
         VALUES('n1','p1','导数笔记',?1,'2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
        [format!("来自 [来源](material://{}#offset:2)", item.id)],
    )
    .unwrap();

    let pkg = course_transfer::load_package(&f.c, &course).unwrap();
    assert!(pkg.material_links.is_empty());
    assert!(pkg.material_tags.is_empty());
    assert!(pkg.material_excerpts.is_empty());

    let path = f.db.with_file_name("roundtrip.kgn");
    write_course(&f.c, &course, &pkg, &path).unwrap();
    let (mut exported, items, archive) = read_course(&path).unwrap();
    assert_eq!(exported.material_links.len(), 1);
    assert_eq!(exported.material_tags.len(), 1);
    assert_eq!(exported.material_excerpts.len(), 1);
    assert_eq!(items.len(), 1);

    let mut g = Library::new();
    let result = course_transfer::import_full(&mut g.c, exported.clone(), Some((items, archive)))
        .expect("导入完整课程包失败");
    let new_course = result.course_id;
    let new_material_id: String = g
        .c
        .query_row(
            "SELECT id FROM materials WHERE course_id=?1",
            [&new_course],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(new_material_id, item.id);
    let new_point_id: String = g
        .c
        .query_row(
            "SELECT id FROM knowledge_points WHERE course_id=?1 AND title='导数'",
            [&new_course],
            |r| r.get(0),
        )
        .unwrap();
    let new_links = list_material_links(&g.c, &new_material_id).unwrap();
    assert_eq!(new_links.len(), 1);
    assert_eq!(new_links[0].knowledge_point_id, new_point_id);
    assert_eq!(new_links[0].end_locator.as_deref(), Some("offset:5"));
    assert_eq!(
        list_material_tags(&g.c, &new_material_id).unwrap()[0].name,
        "重点"
    );
    let new_excerpts = list_excerpts(&g.c, &new_material_id).unwrap();
    assert_eq!(new_excerpts.len(), 1);
    assert_eq!(
        new_excerpts[0].knowledge_point_id.as_deref(),
        Some(new_point_id.as_str())
    );
    assert_eq!(new_excerpts[0].quote, "# 导数");
    let note_content: String = g
        .c
        .query_row(
            "SELECT content FROM notes WHERE title='导数笔记'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(note_content.contains(&format!("material://{new_material_id}#offset:2")));
    assert!(!note_content.contains(&item.id));

    // 纯结构 JSON 携带资料元数据时拒绝导入，避免静默丢失关联
    exported.material_links.push(
        crate::models::course_transfer::PackageMaterialLink {
            material_id: "m".into(),
            knowledge_point_id: "p".into(),
            locator: None,
            end_locator: None,
            created_at: String::new(),
        },
    );
    assert!(
        course_transfer::import_package_with_hooks(&mut g.c, exported, None)
            .unwrap_err()
            .contains("完整课程包")
    );
}
