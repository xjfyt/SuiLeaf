//! 用临时加密库和离屏窗口贯通建库、中文输入、导航、关锁与数据恢复。
mod destination;
mod links;
mod navigation;
mod tables;
mod trash;
mod writing;

use super::*;
use image::ImageEncoder;
use plinth_render::Renderer;
use std::time::Duration;

const SAMPLE: &str = "## 窗台上的新叶

室内盆栽今天长出了**第三片叶**。午后把花盆挪近窗边，记下这周的计划。

- [x] 更换花盆
- [ ] 周末记录叶片长度

| 物品 | 数量 |
| --- | ---: |
| 陶盆 | 1 |
| 营养土 | 2 |";
const PASS: &str = "mock-only-sample-1937";

fn settle(shell: &mut Shell) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(45);
    while shell.ctx.busy() {
        anyhow::ensure!(Instant::now() < deadline, "本机异步操作超时");
        std::thread::sleep(Duration::from_millis(10));
        shell.pump()?;
    }
    Ok(())
}

fn snapshot(shell: &mut Shell, name: &str) -> Result<()> {
    if std::env::var_os("SUILEAF_TEST_PICTURES").is_some() {
        // 最小窗口和双倍缩放额外用于人工核对，不改变实际点击用例使用的视口。
        if matches!(name, "today" | "calendar" | "ledger" | "settings") {
            snapshot_at(shell, &format!("{name}-compact"), 980., 680., 1.)?;
        }
        if matches!(
            name,
            "setup"
                | "saved"
                | "insert"
                | "ledger"
                | "settings"
                | "record"
                | "library"
                | "calendar"
        ) {
            let preference = shell.ctx.call(json!({"op":"appearance"}))?;
            shell
                .ctx
                .apply_appearance(&json!({"mode":"abyss","accent":"blue"}));
            snapshot_at(shell, &format!("{name}-abyss"), 1072., 724., 1.)?;
            shell.ctx.apply_appearance(&preference);
        }
        if name == "today" {
            snapshot_at(shell, "today-retina", 1190., 790., 2.)?;
        }
    }
    snapshot_at(shell, name, 1072., 724., 1.)
}

fn snapshot_at(shell: &mut Shell, name: &str, width: f32, height: f32, scale: f32) -> Result<()> {
    let mut renderer = Renderer::offscreen(width, height, scale, crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|frame| shell.draw(frame)));
    if let Some(dir) = std::env::var_os("SUILEAF_TEST_PICTURES") {
        // 仅允许明确请求的合成界面截图，恢复码页使用单独的断言检查。
        let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
        let Some(picture) = renderer.image() else {
            bail!("没有离屏图像")
        };
        let mut pixels = Vec::new();
        picture.write_rgba(&mut pixels);
        let file = std::fs::File::create_new(path)?;
        image::codecs::png::PngEncoder::new(file).write_image(
            &pixels,
            picture.width,
            picture.height,
            image::ExtendedColorType::Rgba8,
        )?;
    }
    Ok(())
}

fn click(shell: &mut Shell, id: &str) -> Result<()> {
    let r = shell
        .surface
        .hits
        .rect_of(&id.to_owned())
        .context("目标按钮未出现")?;
    let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
    assert_eq!(shell.surface.hits.at(x, y).map(String::as_str), Some(id));
    assert!(!shell.press(x, y)?);
    Ok(())
}

#[test]
fn simulated_journal_session_preserves_entries_and_stops_dispatch_when_locked() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut shell = Shell::locked(Ctx::new(temp.path().join("vault"))?)?;
    snapshot(&mut shell, "setup")?;
    assert_eq!(shell.surface.tabs, ["vault-password"]);
    click(&mut shell, "vault-check-password")?;
    assert!(
        shell
            .surface
            .hits
            .rect_of(&"vault-submit".to_owned())
            .is_some()
    );
    assert!(shell.navigate(Route::Library).is_err());
    shell.focus(false);
    shell.dispatch(Input::Insert("delayed text".into()))?;
    assert_eq!(shell.ctx.field("vault-password"), "");
    shell.focus(true);
    shell.dispatch(Input::Insert(PASS.into()))?;
    shell.dispatch(Input::Key(
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
        winit::keyboard::ModifiersState::empty(),
    ))?;
    assert_eq!(shell.ctx.field("vault-password"), "");
    assert!(shell.ctx.busy());
    assert!(shell.navigate(Route::Settings).is_err());
    settle(&mut shell)?;
    assert_eq!(shell.route, Route::Lock);
    shell.dispatch(Input::Action("vault-continue".into()))?;
    assert_eq!(shell.route, Route::Today);
    let list = json!({"op":"list","kind":"note"});
    assert_eq!(shell.ctx.call(list.clone())?, json!([]));
    shell.dispatch(Input::Preedit("shi".into()))?;
    shell.dispatch(Input::Preedit(String::new()))?;
    shell.dispatch(Input::Insert(SAMPLE.to_owned()))?;
    snapshot(&mut shell, "today")?;
    click(&mut shell, "date")?;
    settle(&mut shell)?;
    snapshot(&mut shell, "calendar")?;
    click(&mut shell, "$search")?;
    settle(&mut shell)?;
    snapshot(&mut shell, "library")?;
    click(&mut shell, "palette.today")?;
    settle(&mut shell)?;
    snapshot(&mut shell, "saved")?;
    click(&mut shell, "insert")?;
    snapshot(&mut shell, "insert")?;
    click(&mut shell, "ledger")?;
    settle(&mut shell)?;
    assert_eq!(shell.ctx.field("direction"), "支出");
    shell.dispatch(Input::Insert("12.80".to_owned()))?;
    shell.ctx.set("category", "园艺");
    shell.ctx.set("memo", "营养土");
    snapshot(&mut shell, "record")?;
    click(&mut shell, "apply")?;
    settle(&mut shell)?;
    shell.ctx.notice = None;
    shell.navigate(Route::Table("ledger".into()))?;
    settle(&mut shell)?;
    snapshot(&mut shell, "ledger")?;
    let rows = shell.ctx.call(json!({"op":"list","kind":"row"}))?;
    assert_eq!(rows[0]["amount"], "12.80");
    assert_eq!(rows[0]["memo"], "营养土");
    click(&mut shell, "$settings")?;
    settle(&mut shell)?;
    snapshot(&mut shell, "settings")?;
    shell.focus(false);
    snapshot(&mut shell, "privacy")?;
    assert!(shell.surface.hits.is_empty());
    shell.focus(true);
    shell.lock();
    assert_eq!(shell.route, Route::Lock);
    assert!(shell.ctx.call(list.clone()).is_err());
    shell.dispatch(Input::Insert(PASS.into()))?;
    shell.dispatch(Input::Action("vault-submit".into()))?;
    settle(&mut shell)?;
    let saved = shell.ctx.call(list)?;
    let entries = saved.as_array().context("文档列表缺失")?;
    let day = entries
        .iter()
        .find(|n| n["date"].is_string())
        .context("未重读到日记")?;
    assert_eq!(day["body"], SAMPLE);
    assert_eq!(day["path"], "日记");
    let month = entries
        .iter()
        .find(|n| n["id"] == day["parentId"])
        .context("缺少月份")?;
    let year = entries
        .iter()
        .find(|n| n["id"] == month["parentId"])
        .context("缺少年份")?;
    assert!(year["title"].as_str().unwrap_or_default().ends_with('年'));
    assert!(month["title"].as_str().unwrap_or_default().ends_with('月'));
    shell.navigate(Route::Library)?;
    assert!(shell.ctx.busy());
    assert!(shell.shortcut("l")?);
    assert!(shell.obscured());
    settle(&mut shell)?;
    assert!(!shell.obscured());
    assert_eq!(shell.route, Route::Lock);
    assert_eq!(shell.ctx.status["unlocked"], false);
    shell.close()
}

#[test]
fn dirty_form_needs_fresh_authentication_when_auto_lock_cannot_discard_it() -> Result<()> {
    struct PendingForm;
    impl Panel for PendingForm {
        fn draw(&mut self, _: &mut Ui, _: Rect) {}
        fn leave(&mut self, _: &mut Ctx) -> Result<()> {
            bail!("保留未提交值")
        }
    }
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":PASS}))?;
    ctx.refresh(false)?;
    let mut shell = Shell::new(ctx)?;
    shell.panel = Box::new(PendingForm);
    shell.route = Route::Sheets;
    shell.ctx.set("draft", SAMPLE);
    shell.lock();
    assert!(shell.guarded.is_some());
    assert_eq!(shell.ctx.field("draft"), "");
    assert!(!shell.shortcut("p")?);
    assert!(shell.close().is_err());
    shell.dispatch(Input::Insert("incorrect".into()))?;
    shell.dispatch(Input::Submit(UNLOCK.into()))?;
    assert!(settle(&mut shell).is_err());
    assert!(shell.guarded.is_some());
    shell.dispatch(Input::Insert(PASS.into()))?;
    shell.dispatch(Input::Submit(UNLOCK.into()))?;
    settle(&mut shell)?;
    assert!(shell.guarded.is_none());
    assert_eq!(shell.ctx.field("draft"), SAMPLE);
    Ok(())
}

fn enter(shell: &mut Shell) -> Result<()> {
    shell.dispatch(Input::Key(
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
        winit::keyboard::ModifiersState::empty(),
    ))
}

/// 通过真实命中区域操作，不用路由调用模拟树上的加号。
fn tree_button(shell: &mut Shell, key: &str, button: &str) -> Result<()> {
    let index = shell.tree.visible_row(key)?;
    let row = shell
        .surface
        .hits
        .rect_of(&format!("tree.open:{index}"))
        .context("树行不可点击")?;
    shell.surface.pointer = Some((row.x + row.w * 0.5, row.y + row.h * 0.5));
    snapshot_at(shell, &format!("hover-{button}-{index}"), 1072., 724., 1.)?;
    click(shell, &format!("tree.{button}:{index}"))?;
    shell.surface.pointer = None;
    Ok(())
}

#[test]
fn notebook_to_three_documents_and_icon_picker_keeps_navigation_and_focus() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut ctx = Ctx::new(temp.path().join("vault"))?;
    ctx.call(json!({"op":"create","password":PASS}))?;
    ctx.refresh(false)?;
    let mut shell = Shell::new(ctx)?;
    shell.navigate(Route::Today)?;
    snapshot(&mut shell, "fresh")?;
    click(&mut shell, "tree.create")?;
    assert!(shell.ctx.focused("tree.title"));
    shell.dispatch(Input::Insert("旅行".into()))?;
    snapshot(&mut shell, "create-book")?;
    enter(&mut shell)?;
    shell.ctx.notice = None;
    let mut target = String::from("path:旅行");
    let mut ids = Vec::<String>::new();
    for (level, title) in ["江南", "苏州", "平江路"].iter().enumerate() {
        snapshot(&mut shell, &format!("level-{level}"))?;
        tree_button(&mut shell, &target, "new")?;
        assert!(shell.ctx.focused("noteTitle"));
        if level == 2 {
            snapshot(&mut shell, "name-child")?;
        }
        shell.dispatch(Input::Insert((*title).into()))?;
        if level == 2 {
            snapshot(&mut shell, "naming")?;
            click(&mut shell, "pickIcon")?;
            assert!(shell.picker.is_open());
            assert!(shell.ctx.focused("emoji.query"));
            snapshot(&mut shell, "icons")?;
            assert!(
                shell
                    .surface
                    .hits
                    .rect_of(&"$settings".to_owned())
                    .is_none()
            );
            shell.dispatch(Input::Insert("🌿".into()))?;
            snapshot(&mut shell, "icons-filtered")?;
            enter(&mut shell)?;
            assert!(!shell.picker.is_open());
            assert!(shell.ctx.focused("noteTitle"));
            assert_eq!(shell.ctx.field("noteTitle"), *title);
        }
        enter(&mut shell)?;
        assert!(!shell.ctx.form.active());
        let id = shell.ctx.open_note_id.clone().context("命名后未创建笔记")?;
        let saved = shell.ctx.call(json!({"op":"get","id":id}))?;
        assert_eq!(saved["title"], *title);
        assert_eq!(saved["path"], "旅行");
        assert_eq!(saved["parentId"].as_str(), ids.last().map(String::as_str));
        if level == 2 {
            assert_eq!(saved["icon"], "🌿");
        }
        target = format!("note:{id}");
        ids.push(id);
    }
    shell.dispatch(Input::Insert(SAMPLE.into()))?;
    snapshot(&mut shell, "nested")?;
    let parent = format!("note:{}", ids[1]);
    tree_button(&mut shell, &parent, "icon")?;
    snapshot(&mut shell, "icons-parent")?;
    click(&mut shell, "emoji.pick:0")?;
    assert!(!shell.picker.is_open());
    let changed = shell.ctx.call(json!({"op":"get","id":ids[1]}))?;
    assert_eq!(changed["icon"], "📔");
    assert_eq!(shell.ctx.open_note_id.as_ref(), ids.last());
    snapshot(&mut shell, "after-parent")?;
    click(&mut shell, "$settings")?;
    settle(&mut shell)?;
    snapshot(&mut shell, "vertical")?;
    click(&mut shell, "prefs.close")?;
    assert_eq!(shell.ctx.open_note_id.as_ref(), ids.last());
    let leaf = shell.ctx.call(json!({"op":"get","id":ids[2]}))?;
    assert_eq!(leaf["body"], SAMPLE);
    assert_eq!(leaf["icon"], "🌿");
    snapshot(&mut shell, "returned")?;
    click(&mut shell, "pickIcon")?;
    assert!(shell.picker.is_open());
    shell.focus(false);
    assert!(!shell.picker.is_open());
    shell.focus(true);
    shell.lock();
    assert_eq!(shell.route, Route::Lock);
    Ok(())
}

#[test]
fn first_run_and_relaunch_are_direct_until_password_is_selected() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let new = || Shell::new(Ctx::new(dir.path().join("vault"))?);
    let mut app = new()?;
    settle(&mut app)?;
    assert_eq!(app.route, Route::Today);
    assert!(app.ctx.status["autoOpen"] == true && app.ctx.status["hasPassword"] == false);
    assert!(!app.ctx.form.active());
    snapshot(&mut app, "start-direct")?;
    app.dispatch(Input::Insert(SAMPLE.into()))?;
    app.navigate(Route::Settings)?;
    let id = app
        .ctx
        .return_note
        .clone()
        .context("自动保存后的文档标识缺失")?;
    app.close()?;
    drop(app);

    let mut app = new()?;
    settle(&mut app)?;
    assert_eq!(app.route, Route::Today);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&id));
    app.last_action = Instant::now() - IDLE - Duration::from_secs(1);
    app.focus(false);
    app.focus(true);
    assert_eq!(app.route, Route::Today);
    app.activity();
    app.lock();
    assert_eq!(app.route, Route::Lock);
    snapshot(&mut app, "concealed")?;
    click(&mut app, "vault-open-local")?;
    settle(&mut app)?;
    assert_eq!(app.route, Route::Today);
    snapshot(&mut app, "after-local")?;
    click(&mut app, "$settings")?;
    snapshot(&mut app, "settings-direct")?;
    click(&mut app, "prefs.privacy")?;
    snapshot(&mut app, "privacy-options")?;
    click(&mut app, "privacy.password")?;
    snapshot(&mut app, "choose-password")?;
    app.ctx.set("privacy.new", PASS);
    app.ctx.set("privacy.again", PASS);
    click(&mut app, "privacy.submit")?;
    settle(&mut app)?;
    assert_eq!(app.ctx.status["autoOpen"], false);
    assert_eq!(app.ctx.status["hasPassword"], true);
    assert!(app.ctx.status.get("recoveryCode").is_none());
    app.dispatch(Input::Action("privacy.saved".into()))?;
    app.close()?;
    drop(app);

    let mut secured = new()?;
    settle(&mut secured)?;
    assert_eq!(secured.route, Route::Lock);
    assert_eq!(secured.ctx.status["unlocked"], false);
    assert!(
        secured
            .dispatch(Input::Action("vault-open-local".into()))
            .is_err()
    );
    assert!(!secured.ctx.busy());
    assert!(secured.ctx.call(json!({"op":"get","id":id})).is_err());
    snapshot(&mut secured, "password-required")?;
    secured.dispatch(Input::Insert(PASS.into()))?;
    enter(&mut secured)?;
    settle(&mut secured)?;
    assert_eq!(secured.route, Route::Today);
    assert_eq!(secured.ctx.open_note_id.as_ref(), Some(&id));
    assert_eq!(
        secured.ctx.call(json!({"op":"get","id":id}))?["body"],
        SAMPLE
    );
    secured.close()?;
    Ok(())
}

#[test]
fn empty_automatic_vault_can_enter_restore_and_cancel_back_to_writing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(dir.path().join("vault"))?)?;
    settle(&mut app)?;
    app.navigate(Route::Settings)?;
    app.dispatch(Input::Action("prefs.backup".into()))?;
    app.dispatch(Input::Action("prefs.restore".into()))?;
    settle(&mut app)?;
    assert_eq!(app.route, Route::Bootstrap);
    assert_eq!(app.ctx.status["unlocked"], false);
    app.dispatch(Input::Action("prefs.back".into()))?;
    settle(&mut app)?;
    assert_eq!(app.route, Route::Today);
    assert!(app.ctx.status["unlocked"] == true && app.ctx.status["canRestore"] == true);
    app.close()?;
    Ok(())
}

#[test]
fn settings_do_not_reuse_an_expired_session_after_an_async_operation() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut shell = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
    settle(&mut shell)?;
    shell.navigate(Route::Settings)?;
    shell.ctx.set("privacy.current", PASS);
    shell.ctx.start("unexpected-close", json!({"op":"lock"}))?;
    assert!(settle(&mut shell).is_err());
    assert_eq!(shell.route, Route::Lock);
    assert_eq!(shell.ctx.field("privacy.current"), "");
    assert_eq!(shell.ctx.status["unlocked"], false);
    assert!(shell.ctx.return_note.is_none());
    Ok(())
}

fn escape(shell: &mut Shell) -> Result<()> {
    shell.dispatch(Input::Key(
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
        Default::default(),
    ))
}

fn wait_for_palette(shell: &mut Shell) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while shell.panel.wake_at().is_some() {
        anyhow::ensure!(Instant::now() < deadline, "搜索等待超时");
        std::thread::sleep(Duration::from_millis(10));
        shell.pump()?;
    }
    Ok(())
}

#[test]
fn search_and_settings_restore_selection_and_consume_background_clicks() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
    settle(&mut app)?;
    let mut target = String::new();
    for (name, path, body) in [
        ("京都散步", "旅行", "清晨沿着鸭川散步，在车站边吃了早餐。"),
        ("拍立得相纸", "生活", "去街角的相机店。"),
        ("窗台的植物", "生活", "这个月给绿萝换了一次盆。"),
        ("苏州两日", "旅行", "沿着平江路向北走，买了两张明信片。"),
        ("冬天的阅读计划", "阅读", "周末去图书馆。"),
    ] {
        let result = app.ctx.call(
            json!({"op":"save","kind":"note","data":{"title":name,"path":path,"body":body}}),
        )?;
        if name == "苏州两日" {
            target = result["id"].as_str().unwrap().to_owned();
        }
    }
    app.dispatch(Input::Insert("春秋".into()))?;
    app.dispatch(Input::Key(
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::ArrowLeft),
        Default::default(),
    ))?;
    assert!(app.shortcut(",")?);
    let original = app.ctx.return_note.clone().context("原文档标识缺失")?;
    snapshot_at(&mut app, "settings-sheet", 1190., 790., 1.)?;
    assert!(app.surface.hits.rect_of(&"$new".to_owned()).is_none());
    let close = app.surface.hits.rect_of(&"prefs.close".to_owned()).unwrap();
    if cfg!(target_os = "macos") {
        assert!(close.x < 280.);
    } else {
        assert!(close.right() > 910.);
    }
    click(&mut app, "appearance.mode.abyss")?;
    click(&mut app, "appearance.accent.teal")?;
    snapshot_at(&mut app, "settings-dark", 1190., 790., 1.)?;
    click(&mut app, "appearance.mode.light")?;
    click(&mut app, "appearance.accent.blue")?;
    assert!(!app.press(174., 28.)?); // 底页的新建按钮仍在此处，但这次点击只应关闭弹层。
    assert_eq!(app.route, Route::Today);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&original));
    app.dispatch(Input::Insert("夏".into()))?;
    assert!(app.shortcut("p")?);
    wait_for_palette(&mut app)?;
    snapshot_at(&mut app, "palette", 1190., 790., 1.)?;
    assert!(app.ctx.focused("palette.query"));
    assert!(
        app.surface
            .hits
            .rect_of(&"palette.new".to_owned())
            .is_some()
    );
    app.dispatch(Input::Insert("平江".into()))?;
    wait_for_palette(&mut app)?;
    snapshot_at(&mut app, "quickfind", 1190., 790., 1.)?;
    assert!(
        app.surface
            .hits
            .rect_of(&format!("palette.open:{target}"))
            .is_some()
    );
    assert!(
        app.surface
            .hits
            .rect_of(&"palette.new".to_owned())
            .is_none()
    );
    escape(&mut app)?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&original));
    app.dispatch(Input::Insert("长".into()))?;
    app.shortcut("p")?;
    app.dispatch(Input::Insert("平江".into()))?;
    enter(&mut app)?;
    wait_for_palette(&mut app)?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&target));
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":original}))?["body"],
        "春夏长秋"
    );
    app.shortcut("p")?;
    snapshot(&mut app, "early-search")?;
    assert!(!app.press(16., 80.)?);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&target));
    app.shortcut(",")?;
    escape(&mut app)?;
    assert!(app.underlay.is_none());
    app.close()
}

#[test]
fn contextual_actions_target_notebook_and_body_without_click_through() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
    settle(&mut app)?;
    app.ctx.call(json!({"op":"createNotebook","path":"随笔"}))?;
    app.dispatch(Input::Insert(SAMPLE.into()))?;
    app.shortcut(",")?;
    escape(&mut app)?;
    let id = app.ctx.open_note_id.clone().context("未保存正文")?;
    snapshot(&mut app, "before-menu")?;
    let index = app.tree.visible_row("path:随笔")?;
    let r = app
        .surface
        .hits
        .rect_of(&format!("tree.open:{index}"))
        .context("缺少目录行")?;
    app.secondary(r.x + r.w * 0.5, r.y + r.h * 0.5)?;
    assert!(app.menu.is_open());
    snapshot(&mut app, "book-menu")?;
    click(&mut app, "context.row:3")?; // 新建、分隔线、重命名、更换图标
    assert!(app.picker.is_open());
    snapshot(&mut app, "book-icons")?;
    click(&mut app, "emoji.pick:0")?;
    assert!(!app.picker.is_open());
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&id));
    let sidebar = app.ctx.call(json!({"op":"sidebar"}))?;
    assert!(
        sidebar["notebooks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["path"] == "随笔" && b["icon"] == "📔")
    );
    assert!(
        !sidebar["tables"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "ledger")
    );
    snapshot(&mut app, "book-changed")?;
    let body = app.surface.text_area.context("正文输入区不可用")?;
    app.secondary(body.x + 135., body.y + 58.)?;
    snapshot(&mut app, "body-menu")?;
    assert!(app.menu.is_open());
    assert!(!app.press(169., 24.)?);
    assert!(!app.menu.is_open());
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&id));
    app.secondary(body.x + 18., body.y + 64.)?;
    assert!(app.menu.is_open());
    app.focus(false);
    assert!(!app.menu.is_open());
    app.focus(true);
    app.shortcut("p")?;
    app.lock();
    assert!(app.underlay.is_none());
    assert_eq!(app.route, Route::Lock);
    assert!(app.ctx.open_note_id.is_none());
    app.close()
}
