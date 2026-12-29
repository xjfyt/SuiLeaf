use super::*;
use crate::shell::Shell;
use plinth_render::Renderer;

fn key(key: NamedKey) -> Input {
    Input::Key(Key::Named(key), ModifiersState::empty())
}

fn editor(selected: bool, table: bool) -> Vec<Item> {
    Target::Editor {
        selected,
        nonempty: true,
        source: false,
        table: table.then(|| {
            let mut editor = crate::editor::Editor::default();
            editor.load("| 甲 | 乙 |\n|---|---|\n| 1 | 2 |");
            editor.jump(2);
            editor.table_context().unwrap()
        }),
        undo: false,
        redo: false,
    }
    .items()
}

fn popup(items: Vec<Item>) -> Popup {
    Popup {
        binding: Binding::Body,
        vault: "v".into(),
        sync: Value::Null,
        note: None,
        origin: (100., 80.),
        root: List::new(items),
        child: None,
        child_focus: false,
        pointer: None,
        reveal_at: None,
    }
}

#[test]
fn selection_and_target_control_what_can_be_executed() {
    let mut menu = popup(editor(false, false));
    menu.event(key(NamedKey::ArrowDown));
    assert_eq!(menu.root.selected().unwrap().action, "editor:paste");
    menu.event(key(NamedKey::ArrowUp));
    assert_eq!(menu.root.selected().unwrap().action, "editor:source");
    assert!(!menu.root.items.iter().any(|i| i.label == "当前表格"));
    let table = editor(true, true);
    assert!(table[0].enabled() && table[1].enabled());
    assert!(
        table
            .iter()
            .flat_map(|i| &i.children)
            .any(|c| c.action == "editor:filterTable")
    );
    let enabled = |name: &str| {
        table
            .iter()
            .flat_map(|item| &item.children)
            .find(|item| item.action == name)
            .unwrap()
            .enabled()
    };
    assert!(!enabled("editor:deleteRow"));
    assert!(!enabled("editor:moveColumnLeft"));
    assert!(enabled("editor:moveColumnRight"));
    assert!(!enabled("editor:resetWidths"));
    assert!(enabled("editor:deleteTable"));
    let password = items::clipboard(true, true, false);
    assert!(
        password
            .iter()
            .all(|i| !matches!(i.action.as_str(), "editor:cut" | "editor:copy"))
    );
    for saved in [true, false] {
        let rows = Target::Note {
            saved,
            protected: true,
            favorite: false,
        }
        .items();
        assert_eq!(rows.iter().any(|i| i.action == "delete"), saved);
        assert!(!rows.iter().any(|i| i.action == "document.move"));
        let plain = Target::Note {
            saved,
            protected: false,
            favorite: false,
        }
        .items();
        assert_eq!(plain.iter().any(|i| i.action == "document.move"), saved);
        assert!(
            !rows
                .iter()
                .any(|i| matches!(i.action.as_str(), "confirmDelete" | "protect"))
        );
    }
}

#[test]
fn keyboard_opens_submenu_skips_separators_and_goes_back() {
    let mut popup = popup(editor(true, false));
    popup.root.active = popup.root.items.iter().position(|i| i.label == "格式");
    popup.event(key(NamedKey::ArrowRight));
    assert!(popup.child_focus);
    popup.event(key(NamedKey::ArrowDown));
    assert!(matches!(popup.event(key(NamedKey::Enter)),Outcome::Send(s) if s=="editor:italic"));
    popup.event(key(NamedKey::ArrowLeft));
    assert!(popup.child.is_none());
    popup.event(key(NamedKey::Enter));
    popup.event(key(NamedKey::End));
    assert!(matches!(popup.event(key(NamedKey::Enter)),Outcome::Send(s) if s=="editor:format"));
    assert!(matches!(popup.event(key(NamedKey::Escape)), Outcome::Close));
}

#[test]
fn bounds_disabled_clicks_and_wheel_never_leak_to_the_document() {
    let mut popup = popup(editor(false, true));
    let area = Rect::new(20., 60., 275., 164.);
    let anchor = Rect::new(290., 220., 0., 0.);
    popup.root.place(area, anchor, false);
    let r = popup.root.rect;
    assert!(
        r.x >= area.x && r.y >= area.y && r.right() <= area.right() && r.bottom() <= area.bottom()
    );
    assert!(matches!(popup.press(r.x + 40., r.y + 14.), Outcome::Keep));
    popup.event(Input::Scroll(r.x + 10., r.y + 10., 0., 48.));
    assert_eq!(popup.root.offset, 48.);
    popup.event(key(NamedKey::End));
    popup.root.place(area, anchor, false);
    let row = popup.root.row(popup.root.active.unwrap());
    assert!(row.bottom() <= popup.root.rect.bottom());
    assert!(matches!(popup.press(row.x+30.,row.y+10.),Outcome::Send(s) if s=="editor:source"));
    assert!(matches!(popup.press(0., 0.), Outcome::Close));
}

#[test]
fn expired_workspace_or_field_never_receives_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut ctx = Ctx::new(dir.path().join("vault"))?;
    ctx.status = json!({"unlocked":true,"vaultId":"v"});
    let tree = SidebarTree::default();
    for cause in ["focus", "vault", "note", "sync", "lock"] {
        ctx.focus("t");
        let mut p = popup(items::clipboard(true, true, true));
        p.binding = Binding::Field("t".to_owned());
        p.root.active = Some(0);
        let mut menu = Menu(Some(p));
        match cause {
            "focus" => ctx.focus("other"),
            "sync" => ctx.status["lastSync"] = "updated".into(),
            "vault" => ctx.status["vaultId"] = "new".into(),
            "note" => ctx.open_note_id = Some("new".into()),
            _ => ctx.status["unlocked"] = false.into(),
        }
        assert!(menu.event(&mut ctx, &tree, key(NamedKey::Enter))?.is_none());
        assert!(!menu.is_open());
        ctx.status = json!({"unlocked":true,"vaultId":"v"});
        ctx.open_note_id = None;
    }
    Ok(())
}

fn render(shell: &mut Shell, name: &str) -> Result<()> {
    let mut renderer = Renderer::offscreen(1000., 700., 1., crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|frame| shell.draw(frame)));
    if !name.is_empty()
        && let Some(dir) = std::env::var_os("SUILEAF_MENU_PICTURES")
    {
        use image::ImageEncoder;
        let picture = renderer.image().context("无法获取菜单预览")?;
        let mut pixels = Vec::new();
        picture.write_rgba(&mut pixels);
        let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
        let target = std::fs::File::create_new(path)?;
        image::codecs::png::PngEncoder::new(target).write_image(
            &pixels,
            picture.width,
            picture.height,
            image::ExtendedColorType::Rgba8,
        )?;
    }
    Ok(())
}

#[test]
fn right_click_edits_selected_text_and_outside_press_only_dismisses() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut shell = Shell::new(Ctx::new(dir.path().join("vault"))?)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while shell.ctx.busy() {
        anyhow::ensure!(Instant::now() < deadline, "等待空白笔记超时");
        std::thread::sleep(Duration::from_millis(6));
        shell.pump()?;
    }
    let sample = "沿着河岸走了五公里";
    shell.dispatch(Input::Insert(sample.into()))?;
    shell.dispatch(Input::Action("save".into()))?;
    let id = shell.ctx.open_note_id.clone().context("未保存测试笔记")?;
    let cmd = if cfg!(target_os = "macos") {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    };
    shell.dispatch(Input::Key(Key::Character("a".into()), cmd))?;
    render(&mut shell, "")?;
    let rect = shell.surface.text_area.context("未显示编辑区")?;
    let (x, y) = (rect.x + 52., rect.y + 22.);
    shell.secondary(x, y)?;
    render(&mut shell, "")?;
    let hit = |app: &Shell, id: &str| {
        app.surface
            .hits
            .rect_of(&id.to_owned())
            .with_context(|| format!("找不到菜单条目 {id}"))
    };
    let group = hit(&shell, "context.row:8")?;
    shell.press(group.x + 26., group.y + 13.)?;
    render(&mut shell, "")?;
    let bold = hit(&shell, "context.child:0")?;
    shell.surface.pointer = Some((bold.x + 26., bold.y + 13.));
    render(&mut shell, "menu-editor")?;
    shell.press(bold.x + 26., bold.y + 13.)?;
    shell.dispatch(Input::Action("save".into()))?;
    assert_eq!(
        shell.ctx.call(json!({"op":"get","id":id}))?["body"],
        format!("**{sample}**")
    );
    render(&mut shell, "")?;
    shell.secondary(x, y)?;
    render(&mut shell, "")?;
    let settings = hit(&shell, "$settings")?;
    shell.press(settings.x + 10., settings.y + 10.)?;
    render(&mut shell, "")?;
    assert!(shell.surface.text_area.is_some());
    assert!(hit(&shell, "context.bg").is_err());
    let title = hit(&shell, "editTitle")?;
    shell.secondary(title.x + 8., title.y + 12.)?;
    render(&mut shell, "menu-title")?;
    hit(&shell, "context.bg")?;
    shell.focus(false);
    shell.focus(true);
    render(&mut shell, "")?;
    assert!(hit(&shell, "context.bg").is_err());
    shell.close()
}

#[test]
fn modal_only_targets_its_field_and_never_copies_passwords() -> Result<()> {
    struct Modal;
    impl Panel for Modal {
        fn draw(&mut self, _: &mut Ui, _: Rect) {}
        fn context(&mut self, _: &mut Ctx, _: f32, _: f32) -> Result<Option<Target>> {
            panic!("浮层不能访问背景页面")
        }
    }
    let dir = tempfile::tempdir()?;
    let mut ctx = Ctx::new(dir.path().join("vault"))?;
    ctx.status = json!({"unlocked":true,"vaultId":"v"});
    let tree = SidebarTree::default();
    let mut menu = Menu::default();
    let mut surface = Surface::default();
    let mut renderer = Renderer::offscreen(720., 420., 1., crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    for (route, secret) in [(Route::Settings, true), (Route::Search, false)] {
        ctx.set("sample", "离线测试");
        ctx.form.select_all("sample");
        surface.reset();
        assert!(renderer.draw(|f| {
            Ui {
                ctx: &mut ctx,
                surface: &mut surface,
                f,
            }
            .field(Rect::new(230., 52., 240., 42.), "sample", "", secret);
        }));
        for x in [25., 570.] {
            menu.open(&mut ctx, &surface, &tree, &mut Modal, &route, x, 72.)?;
            assert!(!menu.is_open());
        }
        menu.open(&mut ctx, &surface, &tree, &mut Modal, &route, 255., 72.)?;
        assert!(menu.is_open());
        let rows = &menu.0.as_ref().unwrap().root.items;
        assert_eq!(
            rows.iter()
                .any(|row| row.enabled() && row.action == "editor:copy"),
            !secret
        );
        assert_eq!(
            rows.iter()
                .any(|row| row.enabled() && row.action == "editor:cut"),
            !secret
        );
        menu.event(&mut ctx, &tree, key(NamedKey::End))?;
        assert!(
            matches!(menu.event(&mut ctx,&tree,key(NamedKey::Enter))?,Some(Input::Key(Key::Character(k),_)) if k=="a")
        );
        assert!(!menu.is_open());
        menu.open(&mut ctx, &surface, &tree, &mut Modal, &route, 255., 72.)?;
        let paste = menu.event(&mut ctx, &tree, Input::Paste("合成样本".into()))?;
        assert!(matches!(paste, Some(Input::Paste(text)) if text=="合成样本"));
        assert!(!menu.is_open());
    }
    Ok(())
}
