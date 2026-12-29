//! 验证落盘后的数据表及正文引用，复用真实菜单命中区域。
use super::*;

#[test]
fn data_table_creation_stays_in_the_note_and_keeps_its_own_record() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
    settle(&mut app)?;
    app.dispatch(Input::Insert(
        "## 周末出游\n\n把这次的开销记在这里。".into(),
    ))?;
    snapshot_at(&mut app, "writing-start", 1190., 790., 1.)?;
    click(&mut app, "insert")?;
    snapshot_at(&mut app, "writing-insert", 1190., 790., 1.)?;
    click(&mut app, "newTable")?;
    let id = app.ctx.open_note_id.clone().context("来源笔记未保存")?;
    let existing = app
        .ctx
        .call(json!({"op":"tables"}))?
        .as_array()
        .unwrap()
        .len();
    snapshot_at(&mut app, "writing-empty", 767., 616., 1.)?;
    assert!(app.ctx.focused("tableName"));
    click(&mut app, "tableMoney")?;
    app.ctx.set("tableName", "旅行开支");
    snapshot_at(&mut app, "writing-expenses", 1190., 790., 1.)?;
    click(&mut app, "tableCreate")?;
    settle(&mut app)?;
    snapshot_at(&mut app, "writing-card", 1190., 790., 1.)?;
    assert_eq!(app.route, Route::Today);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&id));
    let body = app.ctx.call(json!({"op":"get","id":id}))?["body"]
        .as_str()
        .unwrap()
        .to_owned();
    let table_id = body
        .strip_prefix("## 周末出游\n\n把这次的开销记在这里。\n\n![[table:")
        .and_then(|t| t.strip_suffix("]]"))
        .context("未在正文中插入表格引用")?;
    let table = app.ctx.call(json!({"op":"get","id":table_id}))?;
    assert_eq!(table["title"], "旅行开支");
    assert_eq!(table["columns"][2]["summary"], "sum");
    app.secondary(311., 251.)?;
    snapshot_at(&mut app, "writing-card-menu", 1190., 790., 1.)?;
    click(&mut app, "context.row:1")?;
    app.dispatch(Input::Action("save".into()))?;
    let unlinked = app.ctx.call(json!({"op":"get","id":id}))?;
    assert!(!unlinked["body"].as_str().unwrap().contains("![[table:"));
    app.dispatch(Input::Action("editor:undo".into()))?;
    app.dispatch(Input::Action("save".into()))?;
    let restored = app.ctx.call(json!({"op":"get","id":id}))?;
    assert_eq!(restored["body"], body);
    app.dispatch(Input::Action("editor:undo".into()))?;
    app.dispatch(Input::Action("save".into()))?;
    let reversed = app.ctx.call(json!({"op":"get","id":id}))?;
    assert_eq!(reversed["body"], "## 周末出游\n\n把这次的开销记在这里。");
    assert_eq!(
        app.ctx
            .call(json!({"op":"tables"}))?
            .as_array()
            .unwrap()
            .len(),
        existing + 1
    );
    Ok(())
}
