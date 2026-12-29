//! 仅用合成状态、临时库和离屏表单验证策略，不调用系统凭据服务。
use super::super::{Settings, Tab};
use super::*;

fn status(protected: bool) -> Value {
    json!({"vaultId":"synthetic-local","unlocked":true,"exists":true,"hasPassword":protected,
           "autoOpen":!protected,"canRestore":!protected,"deviceSupported":true,"deviceEnabled":false})
}

fn action(id: &str) -> Input {
    Input::Action(id.into())
}

fn pending(initial: bool) -> Pending {
    Pending {
        token: "synthetic-reply".into(),
        initial,
    }
}

fn controls(p: &mut Privacy, ctx: &mut Ctx) -> Result<Surface> {
    let mut surface = Surface::default();
    let mut renderer = plinth_render::Renderer::offscreen(588., 540., 1., theme::bg(), None, None)
        .map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|f| {
        let area = f.bounds();
        p.draw(
            &mut Ui {
                f,
                ctx,
                surface: &mut surface,
            },
            area,
        );
    }));
    Ok(surface)
}

fn visible(surface: &Surface, id: &str) -> bool {
    let key = id.to_owned();
    let Some(r) = surface.hits.rect_of(&key) else {
        return false;
    };
    assert!(r.h >= 28. && r.w >= 54.);
    assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&key));
    true
}

#[test]
fn password_confirmation_distinguishes_first_setup_and_changes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.status = status(false);
    let mut panel = Privacy::default();
    panel.enter(&mut ctx, Route::Settings)?;
    let view = controls(&mut panel, &mut ctx)?;
    assert!(visible(&view, "privacy.password") && visible(&view, "prefs.restore"));
    assert!(!visible(&view, "privacy.enroll") && !visible(&view, "privacy.local"));
    panel.event(&mut ctx, action("privacy.password"))?;
    assert_eq!(controls(&mut panel, &mut ctx)?.tabs, [NEW, AGAIN]);
    let new = " 合成测试口令9 ";
    ctx.set(NEW, new);
    panel.event(&mut ctx, Input::Submit(NEW.into()))?;
    assert!(ctx.focused(AGAIN));
    assert!(panel.event(&mut ctx, action("privacy.submit")).is_err());
    assert!(!ctx.busy());
    ctx.set(AGAIN, new);
    let req = Mode::Password.request(&ctx)?;
    assert!(
        req.get("password").is_none() && req["op"] == "setPassword" && req["newPassword"] == new
    );
    panel.event(&mut ctx, action("privacy.cancel"))?;
    assert!(ctx.field(AGAIN).is_empty() && ctx.field(NEW).is_empty());
    ctx.status = status(true);
    panel.event(&mut ctx, action("privacy.password"))?;
    assert_eq!(controls(&mut panel, &mut ctx)?.tabs, [CURRENT, NEW, AGAIN]);
    ctx.set(NEW, new);
    ctx.set(AGAIN, new);
    assert!(Mode::Password.request(&ctx).is_err());
    ctx.set(CURRENT, "old-synthetic");
    let req = Mode::Password.request(&ctx)?;
    assert!(req["password"] == "old-synthetic" && req["newPassword"] == new);
    Ok(())
}

#[test]
fn authorization_uses_current_password_and_rechecks_device_and_local_mode() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.status = status(true);
    let mut panel = Privacy::default();
    panel.enter(&mut ctx, Route::Settings)?;
    for (name, op, device, local) in [
        ("enroll", "deviceEnroll", false, false),
        ("remove", "deviceRemove", true, false),
        ("local", "allowLocal", false, false),
        ("require", "requirePassword", false, true),
    ] {
        ctx.status["deviceEnabled"] = json!(device);
        ctx.status["autoOpen"] = json!(local);
        let id = format!("privacy.{name}");
        let view = controls(&mut panel, &mut ctx)?;
        assert!(visible(&view, &id));
        panel.event(&mut ctx, action(&id))?;
        assert_eq!(controls(&mut panel, &mut ctx)?.tabs, [CURRENT]);
        assert!(panel.mode.request(&ctx).is_err());
        ctx.set(CURRENT, "synthetic-only");
        let req = panel.mode.request(&ctx)?;
        assert!(req["op"] == op && req["password"] == "synthetic-only");
        assert_eq!(req["vaultId"], ctx.status["vaultId"]);
        ctx.status["hasPassword"] = json!(false);
        assert!(panel.mode.request(&ctx).is_err());
        panel.event(&mut ctx, action("privacy.cancel"))?;
        assert!(ctx.field(CURRENT).is_empty());
        ctx.status["hasPassword"] = json!(true);
    }
    assert!(!can_enroll(&ctx.status));
    ctx.status["autoOpen"] = json!(false);
    ctx.status["deviceSupported"] = json!(false);
    assert!(!visible(&controls(&mut panel, &mut ctx)?, "privacy.enroll"));
    assert!(panel.event(&mut ctx, action("privacy.enroll")).is_err());
    Ok(())
}

#[test]
fn initial_recovery_code_is_kept_out_of_status_and_protected_until_acknowledgment() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.status = status(false);
    let mut settings = Settings::default();
    settings.enter(&mut ctx, Route::Settings)?;
    settings.event(&mut ctx, action("prefs.privacy"))?;
    settings.event(&mut ctx, action("privacy.password"))?;
    settings.privacy.pending = Some(pending(true));
    let mut reply = status(true);
    reply["recoveryCode"] = json!("A".repeat(43));
    settings.event(&mut ctx, Input::Done("old".into(), Ok(reply.clone())))?;
    assert!(settings.privacy.code.is_none() && settings.privacy.pending.is_some());
    settings.event(&mut ctx, Input::Done("synthetic-reply".into(), Ok(reply)))?;
    assert_eq!(ctx.status, status(true));
    assert!(settings.privacy.receiving() && !settings.privacy.visible());
    let view = controls(&mut settings.privacy, &mut ctx)?;
    for id in ["privacy.reveal", "privacy.copy", "privacy.saved"] {
        assert!(visible(&view, id));
    }
    settings.event(&mut ctx, action("privacy.reveal"))?;
    assert!(settings.privacy.visible());
    controls(&mut settings.privacy, &mut ctx)?;
    settings.blur();
    assert!(!settings.privacy.visible());
    settings.event(&mut ctx, action("privacy.reveal"))?;
    settings.event(&mut ctx, action("prefs.surface"))?;
    assert!(settings.privacy.receiving() && !settings.privacy.visible());
    assert!(ctx.next.is_none());
    settings.event(&mut ctx, action("privacy.reveal"))?;
    settings.privacy.reveal_until = Some(Instant::now());
    settings.event(&mut ctx, Input::Tick)?;
    assert!(!settings.privacy.visible());
    assert!(settings.leave(&mut ctx).is_err());
    for id in ["prefs.close", "prefs.appearance", "prefs.backup"] {
        assert!(settings.event(&mut ctx, action(id)).is_err());
        assert!(ctx.next.is_none() && settings.tab == Tab::Privacy);
    }
    settings.event(&mut ctx, action("privacy.saved"))?;
    assert!(settings.privacy.code.is_none());
    settings.leave(&mut ctx)
}

#[test]
fn switched_vault_and_failed_empty_vault_check_cannot_open_recovery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.status = status(true);
    let mut p = Privacy::default();
    p.enter(&mut ctx, Route::Settings)?;
    assert!(p.prepare_restore(&mut ctx).is_err());
    p.pending = Some(pending(false));
    assert!(
        p.complete(&mut ctx, "synthetic-reply", Ok(status(false)))
            .is_err()
    );
    assert!(ctx.next.is_none());
    p.event(&mut ctx, action("privacy.local"))?;
    p.pending = Some(pending(false));
    ctx.status["vaultId"] = json!("other");
    assert!(
        p.complete(&mut ctx, "synthetic-reply", Ok(status(true)))
            .is_err()
    );
    assert!(ctx.status["vaultId"] == "other" && !p.editing());
    p.enter(&mut ctx, Route::Settings)?;
    p.pending = Some(pending(true));
    ctx.status = json!({"unlocked":false,"exists":false});
    let blank = ctx.status.clone();
    p.complete(&mut ctx, "synthetic-reply", Ok(blank))?;
    assert_eq!(ctx.next, Some(Route::Bootstrap));
    Ok(())
}

fn settle(panel: &mut Settings, ctx: &mut Ctx) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(45);
    assert!(ctx.busy());
    loop {
        if let Some(reply) = ctx.poll() {
            // 与窗口一致，在消费异步回执前读一次最新的库状态。
            ctx.refresh(false)?;
            return panel.event(ctx, reply);
        }
        ensure!(Instant::now() < deadline, "未收到设置回执");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn local_password_and_recovery_flow_with_a_temporary_vault() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    let mut panel = Settings::default();
    panel.enter(&mut ctx, Route::Settings)?;
    panel.event(&mut ctx, action("prefs.backup"))?;
    panel.event(&mut ctx, action("prefs.restore"))?;
    settle(&mut panel, &mut ctx)?;
    assert_eq!(ctx.next.take(), Some(Route::Bootstrap));
    panel.leave(&mut ctx)?;
    ctx.status = ctx.call(json!({"op":"openLocal"}))?;
    assert!(can_restore(&ctx.status));

    panel.enter(&mut ctx, Route::Settings)?;
    panel.event(&mut ctx, action("prefs.privacy"))?;
    panel.event(&mut ctx, action("privacy.password"))?;
    let password = uuid::Uuid::new_v4().to_string();
    ctx.set(NEW, &password);
    ctx.set(AGAIN, &password);
    panel.event(&mut ctx, action("privacy.submit"))?;
    assert!(ctx.field(NEW).is_empty() && ctx.field(AGAIN).is_empty());
    settle(&mut panel, &mut ctx)?;
    assert!(panel.privacy.receiving() && ctx.status.get("recoveryCode").is_none());
    assert!(ctx.status["hasPassword"] == true && ctx.status["autoOpen"] == false);
    panel.event(&mut ctx, action("privacy.saved"))?;
    assert!(panel.event(&mut ctx, action("prefs.restore")).is_err());
    for (id, allowed) in [("privacy.local", true), ("privacy.require", false)] {
        panel.event(&mut ctx, action(id))?;
        ctx.set(CURRENT, &password);
        panel.event(&mut ctx, Input::Submit(CURRENT.into()))?;
        assert!(ctx.field(CURRENT).is_empty());
        settle(&mut panel, &mut ctx)?;
        assert!(ctx.status["autoOpen"] == allowed && !panel.privacy.editing());
    }
    panel.leave(&mut ctx)?;
    ctx.call(json!({"op":"lock"}))?;
    let locked = ctx.call(json!({"op":"openLocal"}))?;
    assert!(locked["unlocked"] == false);
    Ok(())
}
