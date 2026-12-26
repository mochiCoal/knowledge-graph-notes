use super::*;
use crate::commands::knowledge_point;
use crate::rag::{hooks, indexer::IndexService};
use std::collections::HashSet;

#[derive(Deserialize)]
pub(crate) struct Node {
    title: String,
    parent: Option<usize>,
    merge: Option<String>,
    locator: String,
}

#[derive(Deserialize)]
pub(crate) struct Draft {
    id: String,
    course_id: String,
    original_description: String,
    description: Option<String>,
    nodes: Vec<Node>,
}

#[derive(Serialize, Debug)]
pub(crate) struct Applied {
    created: usize,
    reused: usize,
}

fn apply(c: &Connection, draft: Draft) -> Res<Applied> {
    if draft.nodes.len() > 100 || (draft.nodes.is_empty() && draft.description.is_none()) {
        return Err("请选择简介或最多 100 个知识点".into());
    }
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    let cid = &draft.course_id;
    let id = &draft.id;
    let current:String=tx.query_row("SELECT c.description FROM courses c JOIN materials m ON m.course_id=c.id WHERE m.id=?1 AND c.id=?2",
        params![id,cid],|r|r.get(0)).map_err(|_|"资料已移动或删除，请重新打开")?;
    if let Some(description) = draft.description {
        if current != draft.original_description {
            return Err("课程简介已变化，请重新打开草案".into());
        }
        let description = description.trim();
        if description.chars().count() > 500 {
            return Err("课程简介最多 500 字".into());
        }
        tx.execute(
            "UPDATE courses SET description=?1,updated_at=?2 WHERE id=?3",
            params![description, now(), cid],
        )
        .map_err(err)?;
    }
    let existing = knowledge_point::list_by_course(&tx, cid)?;
    let mut names: Vec<_> = existing
        .into_iter()
        .map(|p| (p.title.trim().to_lowercase(), p.id))
        .collect();
    let mut linked: HashSet<_> = links::list_material_links(&tx, id)?
        .into_iter()
        .map(|l| l.knowledge_point_id)
        .collect();
    let mut ids: Vec<String> = Vec::new();
    let mut created = Vec::new();
    for node in draft.nodes {
        let (title, _) = knowledge_point::validate_point_input(&node.title, "")?;
        let key = title.to_lowercase();
        let parent = node
            .parent
            .map(|i| ids.get(i).ok_or("父节点无效，请检查层级"))
            .transpose()?;
        let point = if let Some(merge) = node.merge {
            if !names.iter().any(|(_, p)| p == &merge) {
                return Err("合并目标已失效或属于其他课程".into());
            }
            merge
        } else if let Some((_, p)) = names.iter().find(|(name, _)| name == &key) {
            p.clone()
        } else {
            let point = uuid();
            tx.execute("INSERT INTO knowledge_points(id,course_id,parent_id,title,description,created_at,updated_at)
                VALUES(?1,?2,?3,?4,'',?5,?5)",params![point,cid,parent,title,now()]).map_err(err)?;
            names.push((key, point.clone()));
            created.push(point.clone());
            point
        };
        if linked.insert(point.clone()) {
            links::link_material_point(&tx, id, &point, Some(&node.locator), Some(&node.locator))?;
        }
        ids.push(point);
    }
    hooks::on_course_changed(&tx, cid, &created, &[], None)?;
    tx.commit().map_err(err)?;
    Ok(Applied {
        created: created.len(),
        reused: ids.len() - created.len(),
    })
}

#[tauri::command]
pub fn apply_material_structure(app: AppHandle, draft: Draft) -> Res<Applied> {
    let c = db::get_connection(&app)?;
    let result = apply(&c, draft)?;
    let service = app.try_state::<IndexService>();
    let _ = hooks::wake_auto_update_after_commit(&c, service.as_deref(), false);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirm_merges_without_overwriting_ranges_and_rolls_back_invalid_trees() {
        let f = crate::test_support::open_fixture_db();
        let c = f.open_connection().unwrap();
        use crate::test_support::{
            FIXTURE_COURSE_DS as CID, FIXTURE_KP_LINEAR as POINT, FIXTURE_KP_PROCESS,
        };
        c.execute("INSERT INTO materials(id,course_id,name,original,kind,size,digest,created_at,updated_at)
            VALUES('m',?1,'a','a','pdf',1,'hash','t','t')",[CID]).unwrap();
        links::link_material_point(&c, "m", POINT, Some("page:2"), Some("page:4")).unwrap();
        let before = knowledge_point::list_by_course(&c, CID).unwrap().len();
        let old = course::find_course(&c, CID).unwrap().unwrap().description;
        let draft = || Draft {
            id: "m".into(),
            course_id: CID.into(),
            original_description: old.clone(),
            description: Some("新简介".into()),
            nodes: vec![
                Node {
                    title: "合并".into(),
                    parent: None,
                    merge: Some(POINT.into()),
                    locator: "page:5".into(),
                },
                Node {
                    title: "New".into(),
                    parent: Some(0),
                    merge: None,
                    locator: "page:6".into(),
                },
                Node {
                    title: " new ".into(),
                    parent: None,
                    merge: None,
                    locator: "page:7".into(),
                },
            ],
        };
        let mut bad = draft();
        bad.nodes[2].merge = Some(FIXTURE_KP_PROCESS.into());
        assert!(apply(&c, bad).is_err());
        assert_eq!(
            knowledge_point::list_by_course(&c, CID).unwrap().len(),
            before
        );
        assert_eq!(
            course::find_course(&c, CID).unwrap().unwrap().description,
            old
        );
        assert_eq!(apply(&c, draft()).unwrap().created, 1);
        assert!(apply(&c, draft()).is_err());
        let mut repeat = draft();
        repeat.description = None;
        assert_eq!(apply(&c, repeat).unwrap().created, 0);
        let all = knowledge_point::list_by_course(&c, CID).unwrap();
        assert_eq!(
            all.iter()
                .find(|p| p.title == "New")
                .unwrap()
                .parent_id
                .as_deref(),
            Some(POINT)
        );
        let links = links::list_material_links(&c, "m").unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(
            links
                .iter()
                .find(|l| l.knowledge_point_id == POINT)
                .unwrap()
                .end_locator
                .as_deref(),
            Some("page:4")
        );
    }
}
