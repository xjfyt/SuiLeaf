//! 只使用合成笔记和临时库，核对侧栏与正文表单之间的边界。
use super::*;

#[test]
fn inline_edits_keep_editor_form_and_target_the_original_record() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    ctx.refresh(false)?;
    ctx.set("editor.title", "正文里尚未提交的标题");
    let mut tree = SidebarTree::default();
    tree.refresh(&mut ctx)?;

    tree.event(&mut ctx, Input::Action("tree.create".into()))?;
    assert!(ctx.focused(FIELD));
    assert!(tree.owns(&ctx, &Input::Change(FIELD.into())));
    assert!(!tree.owns(&ctx, &Input::Submit("editor.title".into())));
    ctx.set(FIELD, "生活/花园");
    tree.event(&mut ctx, Input::Submit(FIELD.into()))?;
    assert!(ctx.field(FIELD).is_empty());
    assert_eq!(ctx.field("editor.title"), "正文里尚未提交的标题");
    let folder = tree
        .rows
        .iter()
        .position(|r| r.kind == Kind::Folder && r.path == "生活/花园")
        .unwrap();
    let rev = tree.rows[folder].rev.clone();
    assert!(!rev.is_empty());
    tree.drawn = true;
    tree.action(&mut ctx, &format!("tree.new:{folder}"))?;
    assert_eq!(ctx.next.take(), Some(Route::NewIn("生活/花园".into())));
    tree.begin(&mut ctx, folder, false)?;
    assert_eq!(ctx.field(FIELD), "花园");
    ctx.set(FIELD, "阳台");
    tree.accept(&mut ctx)?;
    assert_eq!(
        ctx.next.take(),
        Some(Route::RenameNotebook {
            path: "生活/花园".into(),
            new_path: "生活/阳台".into(),
            rev
        }),
    );

    let note = ctx.call(json!({"op":"save","kind":"note","data":{"title":"初稿","body":"短文","path":"生活/花园","custom":42}}))?;
    tree.refresh(&mut ctx)?;
    let at = tree.rows.iter().position(|r| r.id == note["id"]).unwrap();
    let id = tree.rows[at].id.clone();
    tree.begin(&mut ctx, at, false)?;
    ctx.set(FIELD, "完成");
    tree.accept(&mut ctx)?;
    let loaded = ctx.call(json!({"op":"get","id":id}))?;
    assert_eq!(loaded["title"], "完成");
    assert_eq!(loaded["body"], "短文");
    assert_eq!(loaded["custom"], 42);

    // 正在打开的笔记由正文编辑器接管改名。侧栏不主动覆盖本地草稿。
    ctx.open_note_id = Some(id.clone());
    let at = tree.rows.iter().position(|r| r.id == id).unwrap();
    tree.begin(&mut ctx, at, false)?;
    ctx.set(FIELD, "待审");
    tree.accept(&mut ctx)?;
    assert_eq!(
        ctx.next.take(),
        Some(Route::Rename(id.clone(), "待审".into()))
    );
    assert_eq!(ctx.call(json!({"op":"get","id":id}))?["rev"], loaded["rev"]);

    tree.begin(&mut ctx, at, false)?;
    ctx.focus("editor.title");
    tree.cancel(&mut ctx);
    assert!(ctx.focused("editor.title"));
    assert_eq!(ctx.field("editor.title"), "正文里尚未提交的标题");
    ctx.status = ctx.call(json!({"op":"lock"}))?;
    tree.refresh(&mut ctx)?;
    assert!(tree.rows.is_empty() && tree.edit.is_none());
    Ok(())
}

#[test]
fn stale_deleted_and_protected_rows_cannot_be_renamed() -> Result<()> {
    let item = json!({"id":"n1","kind":"note","rev":"a","title":"示例","body":"记录"});
    let rows = Model::build(&json!([item]), &json!([]), &json!([]))?.rows(&HashSet::new());
    let row = rows.iter().find(|r| r.id == "n1").unwrap();
    for (field, value) in [
        ("rev", json!("b")),
        ("id", json!("n2")),
        ("kind", json!("table")),
        ("deleted", json!(true)),
        ("locked", json!(true)),
        ("conflict", json!(true)),
    ] {
        let mut changed = item.clone();
        changed[field] = value;
        assert!(rename_request(row, "另一个标题", changed).is_err());
    }
    assert_eq!(renamed_path("生活/书单", "阅读")?, "生活/阅读");
    assert!(renamed_path("生活/书单", "../工作").is_err());
    Ok(())
}

#[test]
fn tree_scroll_accumulates_trackpad_deltas_and_stops_at_ends() -> Result<()> {
    let model = Model::build(&json!([]), &json!([{"id":"ledger"}]), &json!([]))?;
    let mut tree = SidebarTree {
        capacity: 1,
        model,
        ..SidebarTree::default()
    };
    tree.rebuild();
    tree.scroll(view::STEP * 0.5);
    assert_eq!(tree.offset, 0);
    tree.scroll(view::STEP * 0.6);
    assert_eq!(tree.offset, 1);
    tree.scroll(view::STEP * 100.);
    assert_eq!(tree.offset, tree.rows.len() - 1);
    tree.scroll(view::STEP * -100.);
    assert_eq!(tree.offset, 0);
    Ok(())
}
