//! 在离屏窗口内核对导航和内容的实际命中范围，防止窄屏下侧栏挡住表单。
use super::{Settings, modal_rect};
use crate::theme;
use crate::ui::*;
use plinth_render::Renderer;

const MANAGE: &[&str] = &[
    "prefs.appearance",
    "prefs.privacy",
    "prefs.cloud",
    "prefs.import",
    "prefs.backup",
    "prefs.conflicts",
    "prefs.trash",
];
const RESTORE: &[&str] = &["prefs.local", "prefs.remote"];

fn check_layout(
    settings: &mut Settings,
    ctx: &mut Ctx,
    width: f32,
    height: f32,
    controls: &[&str],
) -> Result<()> {
    let mut surface = Surface::default();
    let mut renderer =
        Renderer::offscreen(width, height, 1., theme::bg(), None, None).map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|f| {
        let area = f.bounds();
        settings.draw(
            &mut Ui {
                f,
                ctx,
                surface: &mut surface,
            },
            area,
        );
    }));
    let frame = modal_rect(Rect::new(0., 0., width, height));
    assert!(frame.x >= 10. && frame.y >= 12.);
    assert!((width - frame.w - 2. * frame.x).abs() < 2.);
    assert!((height - frame.h - 2. * frame.y).abs() < 2.);
    assert_eq!(surface.hits.rect_of(&"prefs.surface".into()), Some(frame));
    let hit = |id: &str| -> Result<Rect> {
        let key = id.to_owned();
        let r = surface
            .hits
            .rect_of(&key)
            .with_context(|| format!("缺少控件 {id}"))?;
        assert!(
            r.x >= frame.x
                && r.y >= frame.y
                && r.right() <= frame.right()
                && r.bottom() <= frame.bottom(),
            "{id} {r:?} 超出浮层 {frame:?}"
        );
        assert!(r.w >= 54. && r.h >= 28., "{id} {r:?}");
        assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&key));
        Ok(r)
    };
    let (menu, hidden) = if settings.tab.bootstrap() {
        (RESTORE, MANAGE)
    } else {
        (MANAGE, RESTORE)
    };
    for &id in hidden {
        assert!(
            surface.hits.rect_of(&id.to_owned()).is_none(),
            "意外入口 {id}"
        );
    }
    let first = hit(menu[0])?;
    let bootstrap = settings.tab.bootstrap();
    let close_key = if bootstrap {
        "prefs.back"
    } else {
        "prefs.close"
    };
    let close = surface
        .hits
        .rect_of(&close_key.to_owned())
        .context("缺少关闭或返回控件")?;
    let leading = bootstrap || cfg!(target_os = "macos");
    assert!(close.w >= 32. && close.bottom() < first.y);
    if leading {
        assert!(close.x >= first.x && close.right() < first.right());
    } else {
        assert!(close.x > first.right() && frame.right() - close.right() <= 20.);
    }
    let action = |x, y| surface.hits.at(x, y).map(String::as_str);
    assert_eq!(
        action(close.x + close.w / 2., close.y + close.h / 2.),
        Some(close_key)
    );
    assert_eq!(
        action(frame.right() - 40., frame.y + 25.),
        Some(if leading {
            "prefs.surface"
        } else {
            "prefs.close"
        })
    );
    for (x, y) in [
        (1., height / 2.),
        (width - 1., height / 2.),
        (width / 2., 1.),
        (width / 2., height - 1.),
    ] {
        assert_eq!(action(x, y), (!bootstrap).then_some("prefs.close"));
    }
    if bootstrap {
        assert!(surface.hits.rect_of(&"prefs.lock".into()).is_none());
        assert!(surface.hits.rect_of(&"prefs.close".into()).is_none());
    } else {
        assert_eq!(hit("prefs.lock")?.x, first.x);
        assert!(surface.hits.rect_of(&"prefs.back".into()).is_none());
    }
    let mut bottom = first.bottom();
    let mut right = first.right();
    for &id in &menu[1..] {
        let row = hit(id)?;
        assert_eq!(row.x, first.x, "{id} 没有与首行对齐");
        assert!(row.y >= bottom, "{id} 与上一行重叠");
        bottom = row.bottom();
        right = right.max(row.right());
    }
    for &id in controls {
        assert!(hit(id)?.x >= right, "{id} 侵入导航区域");
    }
    Ok(())
}

#[test]
fn vertical_navigation_keeps_appearance_and_restore_controls_reachable() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let mut settings = Settings::default();
    for mode in ["light", "abyss"] {
        settings.enter(&mut ctx, Route::Settings)?;
        settings.event(&mut ctx, Input::Action(format!("appearance.mode.{mode}")))?;
        assert_eq!(theme::dark(), mode == "abyss");
        for (w, h) in [(706., 600.), (767., 646.), (980., 680.), (1190., 790.)] {
            check_layout(
                &mut settings,
                &mut ctx,
                w,
                h,
                &[
                    "appearance.mode.system",
                    "appearance.mode.abyss",
                    "appearance.accent.blue",
                    "appearance.accent.rose",
                ],
            )?;
        }
        settings.leave(&mut ctx)?;
        settings.enter(&mut ctx, Route::Bootstrap)?;
        for (w, h) in [(706., 600.), (767., 646.), (980., 680.), (1190., 790.)] {
            check_layout(
                &mut settings,
                &mut ctx,
                w,
                h,
                &["backup.pick", "$field:restore.password", "backup.restore"],
            )?;
        }
        settings.leave(&mut ctx)?;
    }
    Ok(())
}

#[test]
fn modal_consumes_blank_clicks_and_dismisses_only_from_the_outside() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    let mut settings = Settings::default();
    settings.enter(&mut ctx, Route::Settings)?;
    let mut surface = Surface::default();
    let mut renderer =
        Renderer::offscreen(1190., 790., 1., theme::bg(), None, None).map_err(|e| anyhow!(e))?;
    assert!(renderer.draw(|f| {
        let area = f.bounds();
        // 合成一个底层编辑器，验证指针无法穿透弹层。
        surface.hits.push(area, "$new".into());
        settings.draw(
            &mut Ui {
                f,
                ctx: &mut ctx,
                surface: &mut surface,
            },
            area,
        );
    }));
    let dispatch = |x, y| -> Result<Input> {
        Ok(Input::Action(
            surface.hits.at(x, y).context("点击落空")?.clone(),
        ))
    };
    let frame = modal_rect(Rect::new(0., 0., 1190., 790.));
    ctx.focus("synthetic-field");
    // 避开 Windows / Linux 右上角的关闭按钮。先核对点到的确实是浮层留白。
    let blank = (frame.right() - 96., frame.y + 35.);
    assert_eq!(
        surface.hits.at(blank.0, blank.1).map(String::as_str),
        Some("prefs.surface")
    );
    settings.event(&mut ctx, dispatch(blank.0, blank.1)?)?;
    assert!(!ctx.form.active() && ctx.next.is_none());
    settings.event(&mut ctx, dispatch(frame.x / 2., frame.y + frame.h / 2.)?)?;
    assert_eq!(ctx.next.take(), Some(Route::Dismiss));
    Ok(())
}
