//! 合成数据覆盖右键移动、筛选和取消时的表单隔离。
use super::*;

#[test]
fn move_selector_searches_collapsed_destinations_and_preserves_editor_text() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(dir.path().join("vault"))?)?;
    settle(&mut app)?;
    app.ctx.call(json!({"op":"createNotebook","path":"旅行"}))?;
    let book = app.ctx.call(json!({"op":"createNotebook","path":"归档"}))?;
    let page = app.ctx.call(json!({"op":"save","kind":"note",
        "data":{"title":"清单","path":"旅行","body":"地图"}}))?;
    let parent = app.ctx.call(json!({"op":"save","kind":"note",
        "data":{"title":"春游","path":"归档"}}))?;
    for i in 0..12 {
        app.ctx
            .call(json!({"op":"save","kind":"note","parentRev":parent["rev"],
            "data":{"title":format!("第{i}站"),"parentId":parent["id"]}}))?;
    }
    let id = page["id"].as_str().context("缺少合成笔记")?.to_owned();
    app.navigate(Route::Note(id.clone()))?;
    app.dispatch(Input::Insert("备份".into()))?;
    snapshot(&mut app, "destination-before")?;
    let row = app.tree.visible_row(&format!("note:{id}"))?;
    let anchor = app
        .surface
        .hits
        .rect_of(&format!("tree.open:{row}"))
        .context("没有可用的目录行")?;
    app.secondary(anchor.x + anchor.w / 2., anchor.y + anchor.h / 2.)?;
    snapshot(&mut app, "destination-menu")?;
    click(&mut app, "context.row:5")?;
    assert!(app.destination.is_open());
    snapshot(&mut app, "destination-all")?;
    app.dispatch(Input::Scroll(510., 350., 0., 72.))?;
    snapshot(&mut app, "destination-scroll")?;
    assert!(
        app.surface
            .hits
            .rect_of(&"destination.pick:0".to_owned())
            .is_none()
    );
    app.dispatch(Input::Insert("春游 第11站".into()))?;
    snapshot(&mut app, "destination-filter")?;
    escape(&mut app)?;
    assert!(!app.destination.is_open());
    assert!(app.ctx.field("destination.query").is_empty());
    assert_eq!(app.ctx.call(json!({"op":"get","id":id}))?["path"], "旅行");
    snapshot(&mut app, "destination-cancelled")?;
    app.dispatch(Input::Action("document.move".into()))?;
    app.dispatch(Input::Insert("春游".into()))?;
    enter(&mut app)?;
    settle(&mut app)?;
    let saved = app.ctx.call(json!({"op":"get","id":id}))?;
    assert_eq!(saved["path"], book["path"]);
    assert_eq!(saved["parentId"], parent["id"]);
    assert_eq!(saved["body"], "备份地图");
    app.close()
}

#[test]
fn destination_list_hides_descendants_and_disallows_stale_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(dir.path().join("vault"))?)?;
    settle(&mut app)?;
    let source = app.ctx.call(json!({"op":"createNotebook","path":"甲"}))?;
    app.ctx
        .call(json!({"op":"createNotebook","path":"甲/子类"}))?;
    app.ctx.call(json!({"op":"createNotebook","path":"甲集"}))?;
    let page = app
        .ctx
        .call(json!({"op":"save","kind":"note","data":{"path":"甲","title":"甲篇"}}))?;
    let child = app
        .ctx
        .call(json!({"op":"save","kind":"note","parentRev":page["rev"],
        "data":{"parentId":page["id"],"title":"子篇"}}))?;
    app.refresh_tree()?;
    snapshot(&mut app, "destination-books")?;
    let targets = app.tree.destinations(&source);
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].item["kind"], "root");
    assert_eq!(targets[1].item["path"], "甲集");
    let targets = app.tree.destinations(&page);
    assert!(
        targets
            .iter()
            .all(|row| row.item["id"] != page["id"] && row.item["id"] != child["id"])
    );
    let at = app.tree.visible_row("path:甲")?;
    app.dispatch(Input::Action(format!("tree.move:{at}")))?;
    app.dispatch(Input::Insert("甲集".into()))?;
    app.ctx.call(json!({"op":"createNotebook","path":"乙"}))?;
    enter(&mut app)?;
    assert!(!app.destination.is_open());
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":source["id"]}))?["path"],
        "甲"
    );
    app.close()
}
