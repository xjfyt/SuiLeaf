//! 用临时加密库和离屏窗口贯通建库、中文输入、导航、关锁与数据恢复。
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
    let mut shell = Shell::new(Ctx::new(temp.path().join("vault"))?)?;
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
    click(&mut shell, "$today")?;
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
    assert_eq!(saved[0]["body"], SAMPLE);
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
