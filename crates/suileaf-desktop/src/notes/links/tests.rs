use super::*;
use crate::notes::tests::fixture;

pub(in crate::notes) fn settle(note: &mut Notes, ctx: &mut Ctx) -> Result<()> {
    let start = Instant::now();
    while note.wake_at().is_some() {
        note.links.due = note.links.due.map(|_| Instant::now());
        note.pump(ctx)?;
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "未收到笔记链接回执"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

fn key(n: &mut Notes, ctx: &mut Ctx, named: NamedKey) -> Result<()> {
    n.event(ctx, Input::Key(Key::Named(named), ModifiersState::empty()))
}

#[test]
fn only_unfinished_inline_links_offer_candidates() {
    for input in [
        "[[",
        "【【昨天",
        "🌁 [[旧城/地图",
        "📎【【下周一",
        "[[2025-05-12",
    ] {
        assert!(Trigger::detect(input, input.len()).is_some());
    }
    for input in [
        "[",
        "【",
        "【[标题",
        "\\[[甲",
        "[[旧城]]",
        "[[目标|别名",
        "![[table:",
        "[[跨\n行",
        "【【已结束】】",
    ] {
        assert!(Trigger::detect(input, input.len()).is_none());
    }
    for input in [
        "    [[标题",
        "`[[标题",
        "`[[标题`",
        "~~~rust\n[[标题\n~~~",
        "```\n[[",
    ] {
        assert!(popup::in_code(input, input.find("[[").unwrap()));
    }
    let pair = Trigger::detect("【【旧】】", 9).unwrap();
    assert_eq!((pair.start, pair.query, pair.end), (0, 6, 15));
}

#[test]
fn inline_picker_keeps_ime_focus_and_inserts_one_undoable_reference() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    for title in ["旧城游记", "旧城照片"] {
        ctx.call(json!({"op":"save","kind":"note","data":{"title":title,"body":"示例"}}))?;
    }
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("见【【".into()))?;
    n.event(&mut ctx, Input::Preedit("jiu".into()))?;
    ensure!(!n.links.completing() && n.editor.composing());
    key(&mut n, &mut ctx, NamedKey::Enter)?;
    ensure!(n.editor.text() == "见【【");
    n.event(&mut ctx, Input::Insert("旧城".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.len() == 2);
    let chosen = n.links.rows[1].clone();
    key(&mut n, &mut ctx, NamedKey::ArrowDown)?;
    n.changed = Some(Instant::now() - Duration::from_secs(2));
    n.event(&mut ctx, Input::Tick)?;
    ensure!(n.current_links(&ctx) && n.links.selected == 1 && !n.id().is_empty());
    key(&mut n, &mut ctx, NamedKey::Enter)?;
    ensure!(n.editor.text() == format!("见{}", s(&chosen, "markdown")));
    ensure!(n.dirty() && !n.links.completing());
    ensure!(n.editor.command("undo") && n.editor.text() == "见【【旧城");
    Ok(())
}

#[test]
fn date_preview_does_not_create_until_user_chooses_and_never_targets_the_draft() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let today = Local::now().date_naive();
    let tomorrow = today.succ_opt().context("日期越界")?.to_string();
    n.enter(&mut ctx, Route::New(Some(today.to_string())))?;
    n.event(&mut ctx, Input::Insert("[[今天".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.is_empty());
    key(&mut n, &mut ctx, NamedKey::Escape)?;
    n.event(&mut ctx, Input::Insert("]]\n[[明天".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.len() == 1 && n.links.rows[0]["create"] == true);
    ensure!(ctx.call(json!({"op":"list","kind":"note"}))? == json!([]));
    let choose = format!("wiki:{}:0", n.links.serial);
    n.event(&mut ctx, Input::Action(choose.clone()))?;
    n.event(&mut ctx, Input::Action(choose))?;
    let day = ctx.call(json!({"op":"today","date":tomorrow}))?;
    let row = &day["entries"][0];
    ensure!(s(row, "date") == tomorrow && day["entries"].as_array().unwrap().len() == 1);
    ensure!(n.editor.text() == format!("[[今天]]\n[[{}|{tomorrow}]]", s(row, "id")));
    n.event(&mut ctx, Input::Insert(" 和 [[明天".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.len() == 1 && n.links.rows[0]["create"] == false);
    key(&mut n, &mut ctx, NamedKey::Tab)?;
    ensure!(
        n.editor
            .text()
            .matches(&format!("[[{}|", s(row, "id")))
            .count()
            == 2
    );
    Ok(())
}

#[test]
fn stale_or_protected_targets_never_replace_text() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let target =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"桦树","body":"示例"}}))?;
    n.enter(&mut ctx, Route::New(None))?;
    n.event(&mut ctx, Input::Insert("[[".into()))?;
    n.links.due = Some(Instant::now());
    n.pump(&mut ctx)?;
    let old = format!("wiki:{}:0", n.links.serial);
    n.event(&mut ctx, Input::Insert("桦树".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.len() == 1 && n.links.rows[0]["id"] == target["id"]);
    n.event(&mut ctx, Input::Action(old))?;
    ensure!(n.editor.text() == "[[桦树");
    ctx.call(json!({"op":"protect","id":target["id"],"rev":target["rev"],
        "newPassword":uuid::Uuid::new_v4().to_string()}))?;
    ensure!(key(&mut n, &mut ctx, NamedKey::Enter).is_err());
    ensure!(n.editor.text() == "[[桦树" && n.links.rows.is_empty());
    n.event(&mut ctx, Input::Insert("]] [[桦树".into()))?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.rows.is_empty());
    n.event(&mut ctx, Input::Preedit("qing".into()))?;
    ensure!(!n.links.completing());
    Ok(())
}

#[test]
fn navigating_links_supports_both_directions_and_ignores_code_and_urls() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let target =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"桥","body":"测试"}}))?;
    let middle =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"地图","body":"见 [[桥]]"}}))?;
    let source =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"行程","body":"[[地图]]"}}))?;
    ctx.call(json!({"op":"save","kind":"note","data":{"title":"代码","body":"`[[地图]]`\n~~~\n[[地图]]\n~~~"}}))?;
    n.enter(&mut ctx, Route::Note(s(&middle, "id").to_owned()))?;
    n.action(&mut ctx, "backlinks")?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.counts(n.items.len()) == (1, 1) && n.items[0]["id"] == source["id"]);
    key(&mut n, &mut ctx, NamedKey::ArrowRight)?;
    ensure!(n.items[0]["id"] == target["id"]);
    n.action(&mut ctx, "pick:0")?;
    let bridge = Route::Note(s(&target, "id").to_owned());
    ensure!(ctx.next.take() == Some(bridge.clone()));
    n.action(&mut ctx, "close")?;
    n.open_link(&mut ctx, "https://example.invalid")?;
    ensure!(ctx.next.is_none());
    n.open_link(&mut ctx, "桥")?;
    ensure!(ctx.next.take() == Some(bridge));
    Ok(())
}

#[test]
fn table_cell_reference_preserves_columns_and_resolves_markdown_punctuation() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let destination =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"甲|乙 [附录]","body":"正文"}}))?;
    n.enter(&mut ctx, Route::New(None))?;
    let table = "| 名称 | 数量 |\n| --- | --- |\n|  | 5 |";
    n.event(&mut ctx, Input::Paste(table.into()))?;
    n.editor.jump(table.rfind("|  |").unwrap() + 2);
    n.event(&mut ctx, Input::Insert("[[甲".into()))?;
    settle(&mut n, &mut ctx)?;
    key(&mut n, &mut ctx, NamedKey::Enter)?;
    ensure!(n.editor.text().matches('|').count() == table.matches('|').count());
    let link = plinth_markdown::note_links::extract(n.editor.text())
        .next()
        .context("表格中的笔记链接丢失")?;
    ensure!(link.target == format!("note://{}", s(&destination, "id")));
    n.action(&mut ctx, "backlinks")?;
    settle(&mut n, &mut ctx)?;
    ensure!(n.links.outgoing() && n.items[0]["id"] == destination["id"]);
    key(&mut n, &mut ctx, NamedKey::ArrowDown)?;
    key(&mut n, &mut ctx, NamedKey::Enter)?;
    ensure!(ctx.next == Some(Route::Note(s(&destination, "id").to_owned())));
    Ok(())
}

#[test]
fn shortcut_click_uses_stable_id_after_target_rename() -> Result<()> {
    let (_root, mut ctx, mut n) = fixture()?;
    let target =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"渡口","body":"合成数据"}}))?;
    let id = s(&target, "id");
    ctx.call(json!({"op":"save","kind":"note","id":id,"rev":target["rev"],"data":{"title":"码头","body":"合成数据"}}))?;
    let source = ctx.call(json!({"op":"save","kind":"note","data":{
        "title":"游记","body":format!("路线\n\n见 [[{id}|渡口]]。")
    }}))?;
    n.enter(&mut ctx, Route::Note(s(&source, "id").to_owned()))?;
    let mut renderer =
        plinth_render::Renderer::offscreen(620., 180., 1., crate::theme::bg(), None, None)
            .map_err(|err| anyhow!(err))?;
    n.body = Rect::new(0., 0., 620., 180.);
    ensure!(renderer.draw(|f| {
        n.editor.paint(f, n.body, true);
    }));
    let (x, y) = (0..180)
        .step_by(5)
        .flat_map(|y| (0..200).step_by(5).map(move |x| (x as f32, y as f32)))
        .find(|(x, y)| n.editor.link_at(*x, *y).as_deref() == Some(id))
        .context("无法点击正文中的笔记链接")?;
    ctx.mods = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    n.event(&mut ctx, Input::Down(x, y, false))?;
    ensure!(ctx.next == Some(Route::Note(id.to_owned())));
    ensure!(n.editor.text().contains("渡口") && !n.dirty());
    Ok(())
}
