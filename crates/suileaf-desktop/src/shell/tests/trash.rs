//! 临时库贯通右键菜单、确认范围、草稿落盘及撤销。
use super::*;
use winit::keyboard::{Key, NamedKey};

fn sample(app: &mut Shell) -> Result<(String, String)> {
    let page = app.ctx.call(json!({"op":"save","kind":"note",
        "data":{"path":"随笔","title":"园艺","body":"清晨"}}))?;
    let child = app
        .ctx
        .call(json!({"op":"save","kind":"note","parentRev":page["rev"],
        "data":{"title":"新芽","parentId":page["id"],"body":"窗边"}}))?;
    let id = page["id"].as_str().context("缺少笔记")?.to_owned();
    let nested = child["id"].as_str().context("缺少子文档")?.to_owned();
    app.navigate(Route::Note(nested.clone()))?;
    Ok((id, nested))
}

fn open_menu(app: &mut Shell, key: &str) -> Result<()> {
    let at = app.tree.visible_row(key)?;
    let row = app
        .surface
        .hits
        .rect_of(&format!("tree.open:{at}"))
        .context("缺少文档树行")?;
    app.secondary(row.x + row.w / 2., row.y + row.h / 2.)?;
    assert!(app.menu.is_open());
    app.dispatch(Input::Key(Key::Named(NamedKey::End), Default::default()))?;
    enter(app)?;
    settle(app)?;
    assert!(app.trash.modal());
    Ok(())
}

#[test]
fn notebook_trash_confirms_the_whole_branch_and_undo_restores_the_saved_draft() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let book = app.ctx.call(json!({"op":"createNotebook","path":"随笔"}))?;
    let (page, child) = sample(&mut app)?;
    app.dispatch(Input::Insert("刚写的".into()))?;
    snapshot(&mut app, "trash-before")?;
    open_menu(&mut app, "path:随笔")?;
    snapshot_at(&mut app, "trash-notebook", 980., 680., 1.)?;
    assert!(app.surface.text_area.is_none());
    assert!(!app.shortcut("n")?);
    app.secondary(68., 150.)?;
    assert!(!app.menu.is_open());
    app.dispatch(Input::Insert("不能穿透".into()))?;
    click(&mut app, "trash.cancel")?;
    assert!(!app.trash.modal());
    let get = json!({"op":"get","id":child});
    assert_eq!(app.ctx.call(get.clone())?["body"], "刚写的窗边");
    snapshot(&mut app, "trash-again")?;
    open_menu(&mut app, "path:随笔")?;
    app.dispatch(Input::Action("trash.confirm".into()))?;
    settle(&mut app)?;
    assert!(app.ctx.open_note_id.is_none());
    assert_eq!(
        app.ctx.call(json!({"op":"metadata","id":child}))?["deleted"],
        true
    );
    let deleted = app.ctx.call(json!({"op":"list","deletedOnly":true}))?;
    assert_eq!(deleted.as_array().unwrap().len(), 3);
    snapshot(&mut app, "trash-undo")?;
    click(&mut app, "trash.undo")?;
    settle(&mut app)?;
    let restored = app.ctx.call(get)?;
    assert_eq!(restored["parentId"], page);
    assert_eq!(restored["body"], "刚写的窗边");
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":book["id"]}))?["path"],
        "随笔"
    );
    assert!(app.dispatch(Input::Action("trash.undo".into())).is_err());
    app.close()
}

#[test]
fn note_menu_rejects_a_changed_scope_and_preserves_the_active_session() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let (page, child) = sample(&mut app)?;
    snapshot(&mut app, "trash-selection")?;
    open_menu(&mut app, &format!("note:{page}"))?;
    snapshot(&mut app, "trash-note")?;
    let original = app.ctx.call(json!({"op":"get","id":page}))?;
    let late = app.ctx.call(
        json!({"op":"save","kind":"note","parentRev":original["rev"],
        "data":{"title":"新文档","parentId":page}}),
    )?;
    click(&mut app, "trash.confirm")?;
    assert!(settle(&mut app).is_err());
    assert!(!app.trash.modal());
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&child));
    assert_eq!(app.ctx.call(json!({"op":"get","id":late["id"]}))?, late);
    assert_eq!(
        app.ctx.call(json!({"op":"list","deletedOnly":true}))?,
        json!([])
    );
    app.dispatch(Input::Insert("续写".into()))?;
    app.dispatch(Input::Action("delete".into()))?;
    settle(&mut app)?;
    assert!(app.trash.modal());
    escape(&mut app)?;
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":child}))?["body"],
        "续写窗边"
    );
    app.close()
}

#[test]
fn implicit_notebook_deletion_keeps_an_unrelated_draft_and_lock_forgets_undo() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    sample(&mut app)?;
    app.navigate(Route::NewIn("随笔集".into()))?;
    app.dispatch(Input::Insert("不相关".into()))?;
    enter(&mut app)?;
    app.dispatch(Input::Insert("保留正文".into()))?;
    snapshot(&mut app, "trash-implicit")?;
    open_menu(&mut app, "path:随笔")?;
    app.dispatch(Input::Action("trash.confirm".into()))?;
    settle(&mut app)?;
    let id = app.ctx.open_note_id.as_ref().context("草稿未保存")?.clone();
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":id}))?["body"],
        "保留正文"
    );
    app.lock();
    assert_eq!(app.route, Route::Lock);
    assert!(!app.trash.modal());
    assert!(app.trash_action("trash.undo").is_err());
    Ok(())
}
