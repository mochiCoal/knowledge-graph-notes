use super::*;
#[derive(Serialize, Debug, Default)]
pub struct State {
    revision: i64,
    current: Option<Version>,
    can_restore: bool,
    warning: Option<String>,
    #[serde(skip)]
    previous: Option<Version>,
    #[serde(skip)]
    operation: String,
    #[serde(skip)]
    hash: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Write {
    doc: Document,
    expected: i64,
    operation: String,
    version: Option<Version>,
    task: Option<String>,
    partial: bool,
}
fn read(c: &Connection, doc: &Document) -> Res<State> {
    doc.check(c, false)?;
    let row=c.query_row("SELECT digest,total,format_version,revision,current_json,previous_json,operation,request_hash FROM material_pdf_outlines WHERE material_id=?1",[&doc.id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,u32>(1)?,r.get::<_,i64>(2)?,r.get(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?,r.get(6)?,r.get(7)?))).optional().map_err(err)?;
    let Some((key, total, format, revision, raw, prev, operation, hash)) = row else {
        return Ok(State::default());
    };
    let mut state = State {
        revision,
        operation,
        hash,
        ..State::default()
    };
    if key != doc.digest || total as usize != doc.total {
        state.warning = Some("原件摘要或页数已变化，旧目录已隔离，请重新生成".into());
        return Ok(state);
    }
    if format != 1 || revision < 1 {
        return Err("目录版本不受支持，已保留原数据".into());
    }
    let total = total as usize;
    let parse = |json: &str| -> Res<Version> {
        let v: Version =
            serde_json::from_str(json).map_err(|_| "已保存的目录损坏，已保留原数据")?;
        v.validate(total, true)?;
        Ok(v)
    };
    state.current = Some(parse(&raw)?);
    state.previous = prev.as_deref().map(parse).transpose()?;
    state.can_restore = state.previous.is_some();
    Ok(state)
}

fn write(
    c: &Connection,
    input: &Write,
    resolve: impl FnOnce(&Connection, &str, &Document) -> Res<Version>,
) -> Res<State> {
    let doc = &input.doc;
    if Uuid::parse_str(&input.operation).is_err() {
        return Err("保存凭据无效".into());
    }
    doc.check(c, true)?;
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(input).map_err(err)?)
    );
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate).map_err(err)?;
    let old = read(&tx, doc)?;
    if old.operation == input.operation {
        if old.hash == hash && old.current.is_some() {
            return Ok(old);
        }
        return Err("操作编号已被使用".into());
    }
    if input.expected != old.revision {
        return Err("目录已在其他窗口修改，请保留草稿并核对新版本".into());
    }
    let next = if let Some(v) = &input.version {
        v.validate(doc.total, true)?;
        if v.coverage.partial(doc.total) && !input.partial {
            return Err("请确认仅保存已有文字的部分目录".into());
        }
        if let Some(id) = &input.task {
            v.check_edits(&resolve(&tx, id, doc)?)?;
        } else {
            v.check_edits(old.current.as_ref().ok_or("首次生成必须核对有效任务")?)?;
        }
        v
    } else {
        old.previous.as_ref().ok_or("没有可恢复的上一版")?
    };
    tx.execute("INSERT INTO material_pdf_outlines(material_id,digest,total,format_version,revision,current_json,previous_json,operation,request_hash,updated_at)
 VALUES(?1,?2,?3,1,?4,?5,?6,?7,?8,?9)
 ON CONFLICT(material_id) DO UPDATE SET digest=excluded.digest,total=excluded.total,format_version=1,revision=excluded.revision,current_json=excluded.current_json,previous_json=excluded.previous_json,operation=excluded.operation,request_hash=excluded.request_hash,updated_at=excluded.updated_at",
 params![doc.id,doc.digest,doc.total as i64,old.revision.checked_add(1).ok_or("版本已超限")?,serde_json::to_string(next).map_err(err)?,old.current.as_ref().map(serde_json::to_string).transpose().map_err(err)?,input.operation,hash,now()]).map_err(err)?;
    let state = read(&tx, doc)?;
    tx.commit().map_err(err)?;
    Ok(state)
}

#[tauri::command]
pub async fn get_pdf_outline(app: AppHandle, doc: Document) -> Res<State> {
    tauri::async_runtime::spawn_blocking(move || read(&db::get_connection(&app)?, &doc))
        .await
        .map_err(err)?
}
#[tauri::command]
pub async fn save_pdf_outline(app: AppHandle, window: WebviewWindow, input: Write) -> Res<State> {
    if input.version.is_none() {
        return Err("缺少目录草稿".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        write(&db::get_connection(&app)?, &input, |c, id, doc| {
            super::task::draft(c, window.label(), id, doc)
        })
    })
    .await
    .map_err(err)?
}
#[tauri::command]
pub async fn restore_pdf_outline(app: AppHandle, input: Write) -> Res<State> {
    if input.version.is_some() || input.task.is_some() {
        return Err("恢复参数无效".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        write(&db::get_connection(&app)?, &input, |_, _, _| {
            Err("恢复无需任务".into())
        })
    })
    .await
    .map_err(err)?
}
#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;
    #[test]
    fn atomic_versions_replay_conflicts_and_restore() {
        let (_dir, c, doc) = fixture();
        let v = sample();
        let mut w = Write {
            doc: doc.clone(),
            expected: 0,
            operation: uuid(),
            version: Some(v.clone()),
            task: Some(uuid()),
            partial: false,
        };
        let save = |w: &Write| write(&c, w, |_, _, _| Ok(v.clone()));
        assert_eq!(save(&w).unwrap().revision, 1);
        assert_eq!(write(&c, &w, |_, _, _| panic!()).unwrap().revision, 1);
        w.task = None;
        w.version.as_mut().unwrap().entries[0].title = "手改".into();
        assert!(save(&w).is_err());
        w.operation = uuid();
        assert!(save(&w).is_err());
        w.expected = 1;
        assert!(save(&w).is_err());
        w.version.as_mut().unwrap().entries[0].edited = true;
        let other = save(&w).unwrap().current;
        w.expected = 2;
        w.operation = uuid();
        w.version = None;
        c.execute_batch("CREATE TRIGGER abort_write AFTER UPDATE ON material_pdf_outlines BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
        assert!(save(&w).is_err());
        c.execute_batch("DROP TRIGGER abort_write").unwrap();
        let state = read(&c, &doc).unwrap();
        assert_eq!(state.current, other);
        assert_eq!(state.previous, Some(v.clone()));
        assert_eq!(save(&w).unwrap().revision, 3);
        let restored = save(&w).unwrap();
        assert_eq!(restored.current, Some(v.clone()));
        assert_eq!(restored.previous, other);
        w.expected = 3;
        w.operation = uuid();
        assert_eq!(save(&w).unwrap().current, other);
    }
    #[test]
    fn backup_and_offline_edits_leave_material_unchanged() {
        let (dir, c, doc) = fixture();
        let title = "用户编辑的条目";
        let mut w = Write {
            doc: doc.clone(),
            expected: 0,
            operation: uuid(),
            version: Some(sample()),
            task: Some(uuid()),
            partial: false,
        };
        reading::add_bookmark(&c, &doc.id, "bookmark", "page:2").unwrap();
        reading::save_draft(&c, &doc.id, "split draft").unwrap();
        reading::index_sections(
            &c,
            &doc.id,
            vec![reading::SectionInput {
                title: "".into(),
                content: "private body".into(),
                locator: "page:1".into(),
            }],
        )
        .unwrap();
        let mut audit = Vec::new();
        for table in [
            "materials",
            "material_bookmarks",
            "material_sections",
            "material_note_drafts",
            "notes",
            "review_cards",
        ] {
            audit.push(
                c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap(),
            );
        }
        write(&c, &w, |_, _, _| Ok(sample())).unwrap();
        w.expected = 1;
        w.operation = uuid();
        let token = w.task.take().unwrap();
        let e = &mut w.version.as_mut().unwrap().entries[0];
        e.title = title.into();
        e.edited = true;
        write(&c, &w, |_, _, _| panic!()).unwrap();
        for (table, expected) in [
            "materials",
            "material_bookmarks",
            "material_sections",
            "material_note_drafts",
            "notes",
            "review_cards",
        ]
        .iter()
        .zip(audit)
        {
            assert_eq!(
                c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                expected
            );
        }
        let metadata = c
            .query_row(
                "SELECT current_json||previous_json FROM material_pdf_outlines",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap();
        assert!(
            !metadata.contains(&token)
                && !metadata.contains("private body")
                && !metadata.contains("sourceId")
        );
        let path = dir.path().join("backup.db");
        crate::backup::backup_to(&c, &path).unwrap();
        let other = tempfile::tempdir().unwrap();
        let target = other.path().join("new.db");
        crate::backup::replace_database(&path, &target).unwrap();
        db::initialize_database_at(&target).unwrap();
        let restored = db::open_connection(&target).unwrap();
        assert_eq!(
            restored
                .query_row("SELECT content FROM material_sections", [], |r| r
                    .get::<_, String>(0))
                .unwrap(),
            "private body"
        );
        assert_eq!(
            reading::get_draft(&restored, &doc.id)
                .unwrap()
                .unwrap()
                .content,
            "split draft"
        );
        reading::clear_sections(&restored, &doc.id).unwrap();
        doc.check(&restored, true).unwrap();
        let result = read(&restored, &doc).unwrap();
        assert_eq!(result.current.unwrap().entries[0].title, title);
        assert_eq!(result.previous, Some(sample()));
    }
    #[test]
    fn lifecycle_and_corruption() {
        let (_dir, c, doc) = fixture();
        let w = Write {
            doc: doc.clone(),
            expected: 0,
            operation: uuid(),
            version: Some(sample()),
            task: Some(uuid()),
            partial: false,
        };
        write(&c, &w, |_, _, _| Ok(sample())).unwrap();
        let mut copy = doc.clone();
        copy.id = "other".into();
        assert_eq!(read(&c, &copy).unwrap().revision, 0);
        change(&c, &doc.id, "rename", "renamed").unwrap();
        change(&c, &doc.id, "move", "b").unwrap();
        change(&c, &doc.id, "trash", "").unwrap();
        assert!(write(&c, &w, |_, _, _| panic!()).is_err());
        change(&c, &doc.id, "restore", "a").unwrap();
        assert_eq!(read(&c, &doc).unwrap().revision, 1);
        let mut changed = doc.clone();
        changed.total += 1;
        assert!(read(&c, &changed).unwrap().warning.is_some());
        c.execute("UPDATE material_pdf_outlines SET digest='changed'", [])
            .unwrap();
        assert!(read(&c, &doc).unwrap().current.is_none());
        c.execute(
            "UPDATE material_pdf_outlines SET digest=?1,previous_json='{'",
            [&doc.digest],
        )
        .unwrap();
        assert!(read(&c, &doc).is_err());
        assert!(read(&c, &copy).is_ok());
        change(&c, &doc.id, "trash", "").unwrap();
        change(&c, &doc.id, "purge", "").unwrap();
        assert_eq!(
            c.query_row("SELECT count(*) FROM material_pdf_outlines", [], |r| r
                .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }
}
