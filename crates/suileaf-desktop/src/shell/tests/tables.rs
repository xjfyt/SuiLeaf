//! 以临时库中的合成采购清单贯通插入面板、列宽预览、右键菜单和撤销。
use super::*;

fn saved_body(app: &mut Shell) -> Result<String> {
    app.dispatch(Input::Action("save".into()))?;
    let id = app.ctx.open_note_id.clone().context("未保存合成笔记")?;
    let note = app.ctx.call(json!({"op":"get","id":id}))?;
    Ok(note["body"].as_str().context("正文缺失")?.to_owned())
}

#[test]
fn insert_resize_and_delete_table_through_the_note_window() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
    settle(&mut app)?;
    let intro = "## 周末采购\n\n准备把窗台的薄荷分到两个花盆里。\n\n";
    app.dispatch(Input::Insert(intro.into()))?;
    app.dispatch(Input::Action("insert".into()))?;
    snapshot(&mut app, "table-default")?;
    click(&mut app, "tableSize:moreRows")?;
    snapshot(&mut app, "table-size")?;
    click(&mut app, "fmt:table:2x3")?;
    let inserted = saved_body(&mut app)?;
    assert_eq!(inserted.lines().skip(4).count(), 4);
    app.dispatch(Input::Paste(
        "物品\t数量\t备注\n陶盆\t2\t带底托\n营养土\t1\t小包装".into(),
    ))?;
    let before = saved_body(&mut app)?;
    assert!(before.contains("营养土"));
    snapshot(&mut app, "table-notes")?;
    let divider = *app.surface.column_zones.first().context("未找到列分隔线")?;
    let x = divider.x + divider.w / 2.;
    let y = divider.y + divider.h / 2.;
    app.surface.pointer = Some((x, y));
    assert!(app.surface.over_divider(app.surface.pointer));
    assert!(app.press(x, y)?);
    for dx in [24., 48., 72.] {
        app.surface.pointer = Some((x + dx, y));
        app.dispatch(Input::Drag(x + dx, y))?;
    }
    snapshot(&mut app, "table-resize")?;
    let preview = app.surface.column_zones[0].x;
    assert!((preview - divider.x - 72.).abs() <= 4.);
    assert_eq!(saved_body(&mut app)?, before);
    app.dispatch(Input::Up)?;
    let after = saved_body(&mut app)?;
    assert_ne!(after, before);
    app.dispatch(Input::Action("editor:undo".into()))?;
    assert_eq!(saved_body(&mut app)?, before);
    app.dispatch(Input::Action("editor:redo".into()))?;
    snapshot(&mut app, "table-resized")?;
    assert_eq!(app.surface.column_zones[0].x, preview);
    app.surface.pointer = None;
    app.secondary(preview - 42., y)?;
    snapshot(&mut app, "table-context")?;
    assert!(app.menu.is_open());
    click(&mut app, "context.row:8")?;
    snapshot(&mut app, "table-menu")?;
    click(&mut app, "context.child:7")?;
    assert_eq!(saved_body(&mut app)?, intro);
    app.dispatch(Input::Action("editor:undo".into()))?;
    assert_eq!(saved_body(&mut app)?, after);
    app.close()
}
