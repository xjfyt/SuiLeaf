//! 从实际窗口事件经过候选与双向链接抽屉，合成图片仅在测试指定目录内输出。
use super::*;

fn links_ready(app: &mut Shell) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.panel.wake_at().is_some() {
        anyhow::ensure!(Instant::now() < deadline, "未收到笔记链接回执");
        std::thread::sleep(Duration::from_millis(10));
        app.pump()?;
    }
    Ok(())
}

#[test]
fn inline_picker_and_link_drawer_are_navigable_with_pointer_and_keyboard() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("links"))?)?;
    settle(&mut app)?;
    let mut trips = Vec::new();
    for (title, icon) in [
        ("江南 · 老街散步路线", "🚲"),
        ("江南 · 午后的茶馆", "🍵"),
        ("江南 · 湖边日出", "🌅"),
        ("江南 · 春日影像", "📷"),
    ] {
        let saved = app.ctx.call(json!({"op":"save","kind":"note","data":{
            "path":"旅行","icon":icon,"title":title,"body":"沿河堤慢慢走。"
        }}))?;
        trips.push(saved["id"].clone());
    }
    let diary = app.ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"周末随记","path":"随笔","icon":"✍️","body":""
    }}))?;
    for title in ["周末计划", "春日漫游"] {
        app.ctx.call(json!({"op":"save","kind":"note","data":{
            "title":title,"path":"旅行","body":"再读 [[周末随记]]。"
        }}))?;
    }
    app.navigate(Route::Note(diary["id"].as_str().unwrap().to_owned()))?;
    app.dispatch(Input::Insert("## 河边的早晨\n\n清晨从码头出发，沿着河堤往北走。小街上已经有了第一批客人。\n\n明天想去 [[江南".into()))?;
    links_ready(&mut app)?;
    snapshot_at(&mut app, "writing-link-picker", 1190., 790., 1.)?;
    app.dispatch(Input::Key(
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
        winit::keyboard::ModifiersState::empty(),
    ))?;
    app.dispatch(Input::Insert("。".into()))?;
    app.dispatch(Input::Action("backlinks".into()))?;
    links_ready(&mut app)?;
    snapshot_at(&mut app, "writing-links-in", 1190., 790., 1.)?;
    assert!(app.surface.hits.rect_of(&"pick:1".to_owned()).is_some());
    click(&mut app, "linksOut")?;
    app.ctx
        .apply_appearance(&json!({"mode":"abyss","accent":"blue"}));
    snapshot_at(&mut app, "writing-links-out", 980., 680., 1.)?;
    click(&mut app, "pick:0")?;
    assert!(
        trips
            .iter()
            .any(|id| id.as_str() == app.ctx.open_note_id.as_deref())
    );
    assert!(app.shortcut("[")?);
    assert_eq!(app.ctx.open_note_id.as_deref(), diary["id"].as_str());
    app.dispatch(Input::Insert(" 另记 [[明天".into()))?;
    links_ready(&mut app)?;
    snapshot_at(&mut app, "writing-date-link", 980., 680., 1.)?;
    assert!(app.surface.hits.rect_of(&"wiki:panel".to_owned()).is_some());
    Ok(())
}

#[test]
fn template_menu_leads_to_a_draft_without_a_new_record() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("template"))?)?;
    settle(&mut app)?;
    let source = app.ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"日记格式","path":"随笔","icon":"🗓️",
        "body":"{{date}} · {{weekday}}\n\n## 今日小事\n\n## 明日计划\n\n- [ ] "
    }}))?;
    let route = Route::Note(source["id"].as_str().unwrap().to_owned());
    app.navigate(route.clone())?;
    snapshot_at(&mut app, "writing-template-source", 980., 680., 1.)?;
    click(&mut app, "more")?;
    snapshot_at(&mut app, "writing-template-menu", 980., 680., 1.)?;
    click(&mut app, "toggleDailyTemplate")?;
    app.ctx.notice = None;
    app.navigate(Route::New(Some("2027-05-16".into())))?;
    snapshot_at(&mut app, "writing-template-draft", 980., 680., 1.)?;
    app.navigate(route)?;
    let day = app.ctx.call(json!({"op":"today","date":"2027-05-16"}))?;
    assert_eq!(day["entries"], json!([]));
    Ok(())
}
