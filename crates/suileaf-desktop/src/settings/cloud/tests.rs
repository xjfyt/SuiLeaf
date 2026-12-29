use super::*;

#[test]
fn no_password_rejects_old_sync_controls_and_late_receipts() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let mut cloud = Cloud::default();
    ctx.status = json!({"hasPassword": false, "configured": true});
    cloud.enter(&mut ctx, Route::Settings)?;
    assert!(cloud.saved.is_none());
    for id in ["s3.verify", "s3.save", "s3.now", "s3.confirm"] {
        ctx.set(SECRET, "test-only");
        assert!(cloud.event(&mut ctx, Input::Action(id.into())).is_err());
        assert!(!ctx.busy() && ctx.field(SECRET).is_empty());
    }
    let stale = Input::Done("configure".into(), Ok(json!({"hasPassword": true})));
    assert!(cloud.event(&mut ctx, stale).is_err());
    assert_eq!(ctx.status["hasPassword"], false);
    assert!(cloud.saved.is_none());
    Ok(())
}

#[test]
fn credential_reuse_requires_same_address_and_access_mode() {
    let base = json!({"endpoint":"https://s3.example.com","region":"r1","bucket":"data","prefix":"new","pathStyle":true});
    for key in KEYS {
        let mut changed = base.clone();
        changed[key] = "elsewhere".into();
        assert!(!same_destination(&base, &changed));
    }
    let mut config = base.clone();
    config["autoSync"] = true.into();
    assert!(same_destination(&base, &config));
    config["pathStyle"] = false.into();
    assert!(!same_destination(&base, &config));
}

#[test]
fn failure_takes_precedence_over_previous_success() {
    let status = json!({"configured": true,"lastSync":"2026-01-01T00:00:00Z","pending":4,"syncError":"读取超时"});
    let (title, detail, _) = overview(&status);
    assert!(title.contains("4"));
    assert_eq!(detail, "读取超时");
}

fn configured(root: &std::path::Path) -> Result<Ctx> {
    let mut ctx = Ctx::new(root.join("synthetic"))?;
    let fake = || uuid::Uuid::new_v4().to_string();
    ctx.call(json!({"op":"create","password":fake()}))?;
    ctx.status = ctx.call(json!({"op":"configure","config":{
        "endpoint":"https://storage.example.invalid", "region":"us-east-1",
        "bucket":"sample", "prefix":"notebooks", "pathStyle":true, "autoSync":false,
        "accessKey":fake(),"secretKey":fake(),
    }}))?;
    Ok(ctx)
}

// 只模拟设置面板和当前回执，不触发任何网络调度。
fn switch(cloud: &mut Cloud, ctx: &mut Ctx) -> Result<()> {
    let before = cloud.auto;
    cloud.event(ctx, Input::Action("s3.auto".into()))?;
    assert!(ctx.busy() && cloud.auto == before);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(reply) = ctx.poll() {
            ctx.refresh(false)?;
            cloud.event(ctx, reply)?;
            assert!(cloud.auto != before && ctx.status["autoSync"] == cloud.auto);
            return Ok(());
        }
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
}

#[test]
fn automatic_switch_is_immediate_and_replacing_the_target_requires_new_consent() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = configured(root.path())?;
    let mut cloud = Cloud::default();
    cloud.enter(&mut ctx, Route::Settings)?;
    switch(&mut cloud, &mut ctx)?;
    assert!(!cloud.editing && cloud.auto);
    assert!(ctx.field(SECRET).is_empty() && ctx.field(ACCESS).is_empty());
    cloud.event(&mut ctx, Input::Action("s3.edit".into()))?;
    assert!(cloud.editing && cloud.auto && cloud.reuse(&ctx));
    ctx.set(ACCESS, "temporary");
    ctx.set(SECRET, "temporary");
    ctx.set("bucket", "replacement");
    cloud.event(&mut ctx, Input::Change("bucket".into()))?;
    assert!(!cloud.auto && !cloud.verified && !cloud.reuse(&ctx));
    assert!(ctx.field(SECRET).is_empty() && ctx.field(ACCESS).is_empty());
    assert!(
        cloud
            .event(&mut ctx, Input::Action("s3.save".into()))
            .is_err()
    );
    assert!(!ctx.busy() && ctx.status["autoSync"] == true);
    cloud.event(&mut ctx, Input::Action("s3.reset".into()))?;
    assert!(cloud.auto && !cloud.editing && ctx.field("bucket").is_empty());
    switch(&mut cloud, &mut ctx)?;
    assert!(!cloud.auto);
    Ok(())
}

#[test]
fn switching_vault_or_stale_receipt_cannot_reuse_fields_or_overwrite_current_status() -> Result<()>
{
    let root = tempfile::tempdir()?;
    let mut ctx = configured(root.path())?;
    let mut cloud = Cloud::default();
    cloud.enter(&mut ctx, Route::Settings)?;
    let stale = ctx.status.clone();
    switch(&mut cloud, &mut ctx)?;
    let late = Input::Done("setAutoSync".into(), Ok(stale));
    assert!(cloud.event(&mut ctx, late).is_err());
    assert!(ctx.status["autoSync"] == true && !ctx.busy());
    cloud.enter(&mut ctx, Route::Settings)?;
    cloud.event(&mut ctx, Input::Action("s3.edit".into()))?;
    ctx.set(SECRET, "temporary");
    ctx.status["vaultId"] = json!("other-vault");
    assert!(
        cloud
            .event(&mut ctx, Input::Action("s3.verify".into()))
            .is_err()
    );
    assert!(cloud.saved.is_none() && ctx.field(SECRET).is_empty() && !ctx.busy());
    Ok(())
}

#[test]
fn automatic_switch_is_visible_without_credential_fields_in_the_settings_sheet() -> Result<()> {
    use image::ImageEncoder;
    use plinth_render::Renderer;
    let root = tempfile::tempdir()?;
    let mut ctx = configured(root.path())?;
    let mut settings = super::super::Settings::default();
    settings.enter(&mut ctx, Route::Settings)?;
    settings.event(&mut ctx, Input::Action("prefs.cloud".into()))?;
    switch(&mut settings.cloud, &mut ctx)?;
    for (width, height) in [(767., 646.), (1190., 790.)] {
        let mut surface = Surface::default();
        let mut renderer = Renderer::offscreen(width, height, 1., theme::bg(), None, None)
            .map_err(|e| anyhow!(e))?;
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            settings.draw(
                &mut Ui {
                    f,
                    ctx: &mut ctx,
                    surface: &mut surface,
                },
                area,
            )
        }));
        assert!(surface.tabs.is_empty());
        for id in ["s3.auto", "s3.edit", "s3.now", "s3.forget"] {
            let id = id.to_owned();
            let r = surface.hits.rect_of(&id).context("缺少同步设置")?;
            assert!(r.right() <= width && r.bottom() <= height);
            assert_eq!(surface.hits.at(r.x + r.w * 0.5, r.y + r.h * 0.5), Some(&id));
        }
        if let Some(dir) = std::env::var_os("SUILEAF_TEST_PICTURES") {
            let file = std::fs::File::create_new(
                std::path::PathBuf::from(dir).join(format!("auto-sync-{width}.png")),
            )?;
            let picture = renderer.image().context("缺少离屏图像")?;
            let mut pixels = Vec::new();
            picture.write_rgba(&mut pixels);
            image::codecs::png::PngEncoder::new(file).write_image(
                &pixels,
                picture.width,
                picture.height,
                image::ExtendedColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}
