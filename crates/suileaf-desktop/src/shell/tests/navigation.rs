//! 历史测试经由实际保存、页面切换与离屏命中路径，所有数据仅写入临时库。
use super::*;
use winit::keyboard::{Key, ModifiersState, NamedKey};

fn note(app: &mut Shell, name: &str) -> Result<String> {
    let doc = app.ctx.call(json!({
        "op":"save","kind":"note","data":{"title":name,"body":name}
    }))?;
    Ok(doc["id"].as_str().context("合成笔记创建失败")?.to_owned())
}

fn arrow(app: &mut Shell, key: NamedKey, mods: ModifiersState) -> Result<()> {
    app.dispatch(Input::Key(Key::Named(key), mods))
}

#[test]
fn focus_loss_covers_the_whole_page_without_a_splash_and_restores_the_draft() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let id = note(&mut app, "正文")?;
    app.navigate(Route::Note(id.clone()))?;
    app.dispatch(Input::Insert("草稿".into()))?;
    let mut renderer = Renderer::offscreen(980., 680., 1., crate::theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    for focused in [true, false, true] {
        app.focus(focused);
        assert!(renderer.draw(|frame| app.draw(frame)));
        let pixels = &renderer.image().context("无法读取窗口画面")?.pixels;
        assert_eq!(pixels.iter().all(|&p| p == pixels[0]), !focused);
        assert_eq!(app.surface.hits.is_empty(), !focused);
    }
    app.dispatch(Input::Insert("续写".into()))?;
    app.navigate(Route::Settings)?;
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":id}))?["body"],
        "草稿续写正文"
    );
    Ok(())
}

#[test]
fn automatic_diary_reopens_without_expanding_the_tree_and_clicks_survive_another_launch()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let launch = || -> Result<Shell> {
        let mut app = Shell::new(Ctx::new(dir.path().join("vault"))?)?;
        settle(&mut app)?;
        assert_eq!(app.route, Route::Today);
        Ok(app)
    };
    let mut app = launch()?;
    app.dispatch(Input::Insert("散步".into()))?;
    app.navigate(Route::Settings)?;
    let id = app.ctx.return_note.clone().context("日记未保存")?;
    let daily = app.ctx.call(json!({"op":"get","id":id}))?;
    let month = app.ctx.call(json!({"op":"get","id":daily["parentId"]}))?;
    let year_key = format!("note:{}", month["parentId"].as_str().context("缺少年文档")?);
    let month_key = format!("note:{}", daily["parentId"].as_str().context("缺少月文档")?);
    let day_key = format!("note:{id}");
    app.close()?;
    drop(app);

    let mut app = launch()?;
    snapshot(&mut app, "diary-folded")?;
    assert_eq!(app.ctx.open_note_id.as_deref(), Some(id.as_str()));
    assert!(app.tree.visible_row(&month_key).is_err());
    let year_at = app.tree.visible_row(&year_key)?;
    click(&mut app, &format!("tree.fold:{year_at}"))?;
    snapshot(&mut app, "diary-year")?;
    assert!(app.tree.visible_row(&day_key).is_err());
    let month_at = app.tree.visible_row(&month_key)?;
    click(&mut app, &format!("tree.fold:{month_at}"))?;
    snapshot(&mut app, "diary-expanded")?;
    app.tree.visible_row(&day_key)?;
    app.close()?;
    drop(app);

    let mut app = launch()?;
    snapshot(&mut app, "diary-restored")?;
    app.tree.visible_row(&day_key)?;
    click(&mut app, &format!("tree.fold:{year_at}"))?;
    app.lock();
    snapshot(&mut app, "diary-lock")?;
    click(&mut app, "vault-open-local")?;
    settle(&mut app)?;
    snapshot(&mut app, "diary-unlock")?;
    assert_eq!(app.ctx.open_note_id.as_deref(), Some(id.as_str()));
    assert!(app.tree.visible_row(&month_key).is_err());
    Ok(())
}

#[test]
fn fullscreen_toolbar_reclaims_the_window_control_area_and_restores_it_on_exit() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    for title in ["一", "二", "三"] {
        let id = note(&mut app, title)?;
        app.navigate(Route::Note(id))?;
    }
    app.travel(Direction::Back)?;
    for (fullscreen, name) in [(true, "fullscreen"), (false, "window-restored")] {
        app.surface.mac_fullscreen = fullscreen;
        snapshot(&mut app, name)?;
        let mut rects = Vec::new();
        for id in ["$back", "$forward", "$search", "$new"] {
            let r = app
                .surface
                .hits
                .rect_of(&id.to_owned())
                .context("工具栏按钮缺失")?;
            assert_eq!(
                app.surface
                    .hits
                    .at(r.x + r.w / 2., r.y + r.h / 2.)
                    .map(String::as_str),
                Some(id)
            );
            rects.push(r);
        }
        assert!(
            rects
                .windows(2)
                .all(|w| w[0].right() == w[1].x && w[0].w == w[1].w)
        );
        if fullscreen {
            assert_eq!(rects[0].x - 7., SIDEBAR - rects[3].right());
            assert!(rects[0].w >= 44.);
            assert!(rects[0].y <= 12.);
        } else if cfg!(target_os = "macos") {
            assert!(rects[0].x >= 90.);
            assert_eq!(rects[0].h, 28.);
            assert_eq!(rects[0].y + rects[0].h * 0.5, 20.);
        }
    }
    Ok(())
}

#[test]
fn history_tracks_the_saved_id_and_selection_across_search_and_branches() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    snapshot(&mut app, "history-empty")?;
    for id in ["$today", "$back", "$forward"] {
        assert!(app.surface.hits.rect_of(&id.to_owned()).is_none());
    }
    let b = note(&mut app, "山路")?;
    let c = note(&mut app, "城市")?;
    app.dispatch(Input::Insert("春秋".into()))?;
    arrow(&mut app, NamedKey::ArrowLeft, ModifiersState::SHIFT)?;
    app.navigate(Route::Search)?;
    let a = app.ctx.return_note.clone().context("新日记未保存")?;
    app.navigate(Route::Note(b.clone()))?;
    assert_eq!(app.history.buttons(), [true, false]);
    app.navigate(Route::Settings)?;
    app.travel(Direction::Back)?;
    assert_eq!(app.route, Route::Settings);
    app.navigate(Route::Dismiss)?;
    app.dispatch(Input::Preedit("chi".into()))?;
    assert!(app.shortcut("[")?);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&b));
    app.dispatch(Input::Preedit(String::new()))?;

    // 返回前同一天又有了一篇日记，不能重新按日期选择文档。
    let date = app.ctx.call(json!({"op":"get","id":a}))?["date"].clone();
    let another = app.ctx.call(json!({"op":"save","kind":"note",
        "data":{"title":"另一篇日记","date":date,"body":"同日记录"}}))?;
    snapshot(&mut app, "history-back")?;
    click(&mut app, "$back")?;
    assert_eq!(app.route, Route::Note(a.clone()));
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&a));
    assert_eq!(app.history.buttons(), [false, true]);
    // 从另一入口重选同一笔记，选区和前进分支应继续可用。
    app.navigate(Route::Note(a.clone()))?;
    assert_eq!(app.history.buttons(), [false, true]);
    app.dispatch(Input::Insert("夏".into()))?;
    assert!(app.shortcut("]")?);
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&b));
    assert_eq!(app.ctx.call(json!({"op":"get","id":a}))?["body"], "春夏");
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":another["id"]}))?["body"],
        "同日记录"
    );
    assert!(app.shortcut("[")?);
    app.navigate(Route::Note(c.clone()))?;
    app.travel(Direction::Forward)?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&c));
    assert_eq!(app.history.buttons(), [true, false]);
    app.lock();
    assert_eq!(app.route, Route::Lock);
    assert_eq!(app.history.buttons(), [false, false]);
    Ok(())
}

#[test]
fn history_skips_deleted_and_protected_documents_and_discards_stale_offsets() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let a = note(&mut app, "原文")?;
    let b = note(&mut app, "草稿")?;
    let c = note(&mut app, "摘记")?;
    let d = note(&mut app, "周记")?;
    app.navigate(Route::Note(a.clone()))?;
    arrow(&mut app, NamedKey::ArrowRight, ModifiersState::empty())?;
    for id in [&b, &c, &d] {
        app.navigate(Route::Note(id.clone()))?;
    }
    for (id, op) in [(&a, "save"), (&b, "delete"), (&c, "protect")] {
        let meta = app.ctx.call(json!({"op":"metadata","id":id}))?;
        let mut change = json!({"op":op,"id":id,"rev":meta["rev"]});
        if op == "save" {
            change["kind"] = json!("note");
            change["data"] = json!({"title":"修订","body":"新版本"});
        } else if op == "protect" {
            change["newPassword"] = json!(uuid::Uuid::new_v4().to_string());
        }
        app.ctx.call(change)?;
    }
    app.travel(Direction::Back)?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&a));
    assert_eq!(app.history.buttons(), [false, true]);
    app.dispatch(Input::Insert("前".into()))?;
    snapshot(&mut app, "history-forward")?;
    click(&mut app, "$forward")?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&d));
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":a}))?["body"],
        "前新版本"
    );
    Ok(())
}

#[test]
fn history_keeps_the_current_draft_and_destination_on_save_failure() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let first = note(&mut app, "笔记一")?;
    let second = note(&mut app, "笔记二")?;
    app.navigate(Route::Note(first))?;
    app.navigate(Route::Note(second.clone()))?;
    app.dispatch(Input::Insert("草稿".into()))?;
    let current = app.ctx.call(json!({"op":"metadata","id":second}))?;
    app.ctx.call(
        json!({"op":"save","kind":"note","id":second,"rev":current["rev"],
        "data":{"body":"外部修改"}}),
    )?;
    assert!(app.travel(Direction::Back).is_err());
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&second));
    assert_eq!(app.history.buttons(), [true, false]);
    assert_eq!(
        app.ctx.call(json!({"op":"get","id":second}))?["body"],
        "外部修改"
    );
    app.lock();
    assert!(app.guarded.is_some());
    assert_eq!(app.history.buttons(), [false, false]);
    Ok(())
}

#[test]
fn history_rechecks_the_vault_before_opening_an_old_destination() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    let a = note(&mut app, "春日")?;
    let b = note(&mut app, "周末")?;
    app.navigate(Route::Note(a.clone()))?;
    app.navigate(Route::Note(b.clone()))?;
    app.ctx.status["vaultId"] = json!("other-test-vault");
    app.travel(Direction::Back)?;
    assert_eq!(app.ctx.open_note_id.as_ref(), Some(&b));
    assert_eq!(app.history.buttons(), [false, false]);

    // 即使页面尚未收到锁定通知，服务也可能已经关闭当前会话。
    app.ctx.refresh(false)?;
    app.navigate(Route::Note(a))?;
    app.navigate(Route::Note(b))?;
    assert_eq!(app.history.buttons(), [true, false]);
    app.ctx.call(json!({"op":"lock"}))?;
    assert!(app.travel(Direction::Back).is_err());
    assert_eq!(app.route, Route::Lock);
    assert!(app.ctx.open_note_id.is_none());
    assert_eq!(app.history.buttons(), [false, false]);
    Ok(())
}

fn start_row(app: &mut Shell, key: &str) -> Result<(f32, f32)> {
    let at = app.tree.visible_row(key)?;
    let r = app
        .surface
        .hits
        .rect_of(&format!("tree.open:{at}"))
        .context("源行不可见")?;
    let (x, y) = (r.x + 95., r.y + 16.);
    assert!(!app.pointer_press(x, y)?);
    assert!(app.tree_captured());
    Ok((x, y))
}

#[test]
fn drag_is_distinct_from_click_and_only_a_valid_release_moves_the_saved_branch() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Shell::new(Ctx::new(root.path().join("vault"))?)?;
    settle(&mut app)?;
    for path in ["旅行", "收藏夹"] {
        app.ctx.call(json!({"op":"createNotebook","path":path}))?;
    }
    let source = app.ctx.call(json!({"op":"save","kind":"note",
        "data":{"path":"旅行","title":"春游","body":"山林"}}))?;
    let key = format!("note:{}", source["id"].as_str().context("缺少源文档")?);
    let get = json!({"op":"get","id":source["id"]});
    app.refresh_tree()?;
    snapshot(&mut app, "drag-rows")?;
    let (x, y) = start_row(&mut app, &key)?;
    app.dispatch(Input::Drag(x + 2., y + 1.))?;
    assert_eq!(app.allowed_drop(), None);
    app.dispatch(Input::Up)?;
    assert_eq!(app.ctx.open_note_id.as_deref(), source["id"].as_str());
    for action in ["escape", "blur", "release"] {
        snapshot(&mut app, &format!("drag-{action}"))?;
        start_row(&mut app, &key)?;
        let folder = app.tree.visible_row("path:收藏夹")?;
        let r = app
            .surface
            .hits
            .rect_of(&format!("tree.open:{folder}"))
            .context("目标本不可见")?;
        app.dispatch(Input::Drag(r.x + 80., r.y + 16.))?;
        assert_eq!(app.allowed_drop(), Some(true));
        match action {
            "escape" => arrow(&mut app, NamedKey::Escape, ModifiersState::empty())?,
            "blur" => {
                app.focus(false);
                app.focus(true);
            }
            _ => {
                snapshot(&mut app, "drag-inside")?;
                app.dispatch(Input::Up)?;
                settle(&mut app)?;
            }
        }
        assert!(!app.tree_captured());
        let current = app.ctx.call(get.clone())?;
        assert_eq!(
            current["path"],
            if action == "release" {
                "收藏夹"
            } else {
                "旅行"
            }
        );
        assert_eq!(current["body"], "山林");
    }
    app.close()
}
