//! 仅在隔离临时库中复核中文组词、异步选择、锁定与键盘导航。
use super::*;
use crate::{form, shell::Shell, theme};
use image::ImageEncoder;
use plinth_render::Renderer;
use winit::keyboard::ModifiersState;

fn context() -> Result<(tempfile::TempDir, Ctx)> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("vault"))?;
    ctx.call(json!({"op":"openLocal"}))?;
    ctx.refresh(false)?;
    Ok((root, ctx))
}

fn key(k: NamedKey) -> Input {
    Input::Key(Key::Named(k), ModifiersState::empty())
}

fn send(p: &mut Palette, ctx: &mut Ctx, input: Input) -> Result<()> {
    if let Some(event) = form::handle(ctx, input)? {
        p.event(ctx, event)?;
    }
    Ok(())
}

fn settle(p: &mut Palette, ctx: &mut Ctx) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(12);
    while p.wake_at().is_some() {
        anyhow::ensure!(Instant::now() < limit, "搜索未完成");
        std::thread::sleep(Duration::from_millis(5));
        p.pump(ctx)?;
    }
    Ok(())
}

#[test]
fn ime_and_enter_only_open_the_latest_search_result() -> Result<()> {
    let (_root, mut ctx) = context()?;
    let id = ctx
        .call(json!({"op":"save","kind":"note","data":{"title":"旅行清单","body":"打包"}}))?["id"]
        .clone();
    ctx.call(json!({"op":"save","kind":"note","data":{"title":"新的笔记","body":"摘录"}}))?;
    let mut p = Palette::default();
    p.enter(&mut ctx, Route::Search)?;
    assert!(!ctx.busy());
    send(&mut p, &mut ctx, Input::Preedit("lü".into()))?;
    send(&mut p, &mut ctx, key(NamedKey::ArrowDown))?;
    assert_eq!(p.cursor, 0);
    send(&mut p, &mut ctx, Input::Insert("旅".into()))?;
    send(&mut p, &mut ctx, Input::Insert("行".into()))?;
    send(&mut p, &mut ctx, key(NamedKey::Enter))?;
    settle(&mut p, &mut ctx)?;
    assert_eq!(
        ctx.next,
        Some(Route::Note(id.as_str().context("id")?.into()))
    );
    assert_eq!(p.count(), 1);
    p.leave(&mut ctx)?;
    assert!(ctx.field(QUERY).is_empty() && p.rows.is_empty() && p.wake_at().is_none());
    Ok(())
}

#[test]
fn stale_revision_and_changed_session_cannot_open_an_old_hit() -> Result<()> {
    let (_root, mut ctx) = context()?;
    let saved =
        ctx.call(json!({"op":"save","kind":"note","data":{"title":"行程","body":"笔记"}}))?;
    let mut p = Palette::default();
    p.enter(&mut ctx, Route::Search)?;
    settle(&mut p, &mut ctx)?;
    assert_eq!(p.count(), 3);
    ctx.call(json!({"op":"delete","id":saved["id"],"rev":saved["rev"]}))?;
    send(
        &mut p,
        &mut ctx,
        Input::Action(format!(
            "palette.open:{}",
            saved["id"].as_str().context("id")?
        )),
    )?;
    assert!(ctx.next.is_none());
    settle(&mut p, &mut ctx)?;
    assert_eq!(p.count(), 2);
    send(&mut p, &mut ctx, Input::Insert("摘要".into()))?;
    ctx.reset();
    p.pump(&mut ctx)?;
    assert_eq!(ctx.next, Some(Route::Lock));
    assert!(p.wake_at().is_none() && p.rows.is_empty());
    Ok(())
}

#[test]
fn keyboard_reveals_rows_scope_change_resets_selection_and_scroll() -> Result<()> {
    let (_root, mut ctx) = context()?;
    for i in 0..12 {
        ctx.call(
            json!({"op":"save","kind":"note","data":{"title":format!("日程 {i}"),"favorite":i==5}}),
        )?;
    }
    let mut p = Palette::default();
    p.enter(&mut ctx, Route::Search)?;
    settle(&mut p, &mut ctx)?;
    p.capacity = 3;
    p.viewport = Rect::new(10., 10., 160., 100.);
    send(&mut p, &mut ctx, Input::Scroll(17., 42., 0., 72.))?;
    assert_eq!(p.offset, 2);
    for _ in 0..15 {
        send(&mut p, &mut ctx, key(NamedKey::ArrowDown))?;
    }
    assert_eq!(p.offset, 9);
    assert_eq!(p.cursor, 13);
    assert!(ctx.focused(QUERY));
    send(&mut p, &mut ctx, Input::Action("palette.favorite".into()))?;
    settle(&mut p, &mut ctx)?;
    assert_eq!((p.count(), p.cursor, p.offset), (1, 0, 0));
    assert!(p.rows[0]["favorite"] == true);
    Ok(())
}

fn draw(shell: &mut Shell, name: &str) -> Result<()> {
    let mut renderer =
        Renderer::offscreen(1190., 790., 1., theme::bg(), None, None).map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|frame| shell.draw(frame)));
    if let Some(dir) = std::env::var_os("SUILEAF_TEST_PICTURES") {
        let file = std::fs::File::create_new(
            std::path::PathBuf::from(dir).join(format!("palette-{name}.png")),
        )?;
        let image = renderer.image().context("缺少离屏图像")?;
        let mut rgba = Vec::new();
        image.write_rgba(&mut rgba);
        image::codecs::png::PngEncoder::new(file).write_image(
            &rgba,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )?;
    }
    Ok(())
}

#[test]
fn overlay_keeps_background_inert_and_restores_the_editor() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut shell = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while shell.ctx.busy() {
        anyhow::ensure!(Instant::now() < deadline, "未能打开笔记库");
        shell.pump()?;
        std::thread::sleep(Duration::from_millis(5));
    }
    let ctx = &mut shell.ctx;
    for (path, title, body, icon) in [
        ("阅读", "十二月阅读清单", "城市与自然", "📖"),
        ("生活", "朋友的生日", "准备一张手写卡片", ""),
        ("旅行", "周末去海边", "沿着栈道步行三公里", "🌊"),
        ("旅行", "山间的小屋", "周末去山里，带上相机。", ""),
        ("随笔", "晚风和晚霞", "天色渐晚。", ""),
        ("生活", "周末采购清单", "面包、水果、酸奶", "🛒"),
    ] {
        ctx.call(json!({"op":"save","kind":"note","data":{"path":path,"title":title,"body":body,"icon":icon}}))?;
    }
    shell.dispatch(Input::Insert("# 晴朗的一天\n\n今天的风很轻。".into()))?;
    assert!(shell.shortcut("p")?);
    for (name, term, expected) in [("recent", "", 6), ("results", "周末", 3)] {
        if !term.is_empty() {
            shell.dispatch(Input::Insert(term.into()))?;
        }
        loop {
            shell.pump()?;
            let mut surface = Renderer::offscreen(980., 680., 1., theme::bg(), None, None)
                .map_err(|e| anyhow!(e))?;
            assert!(surface.draw(|f| shell.draw(f)));
            let n = shell
                .surface
                .hits
                .clone()
                .into_entries()
                .into_iter()
                .filter(|(_, s)| s.starts_with("palette.open:"))
                .count();
            if n >= expected.min(4) {
                break;
            }
            anyhow::ensure!(Instant::now() < deadline, "搜索未返回结果");
            std::thread::sleep(Duration::from_millis(12));
        }
        draw(&mut shell, name)?;
        assert_eq!(
            shell.surface.hits.at(55., 80.).map(String::as_str),
            Some("$palette-close")
        );
        assert!(shell.surface.hits.rect_of(&"$search".to_owned()).is_none());
        assert!(shell.ctx.focused(QUERY));
    }
    shell.ctx.apply_appearance(&json!({"mode":"abyss"}));
    draw(&mut shell, "dark")?;
    theme::configure(&Value::Null);
    shell.press(55., 80.)?;
    draw(&mut shell, "closed")?;
    assert!(shell.surface.hits.rect_of(&"$search".to_owned()).is_some());
    assert!(shell.ctx.field(QUERY).is_empty());
    Ok(())
}
