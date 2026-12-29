//! 在离屏窗口内核对导航和内容的实际命中范围，防止窄屏下侧栏挡住表单。
use super::Settings;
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
    let hit = |id: &str| -> Result<Rect> {
        let key = id.to_owned();
        let r = surface
            .hits
            .rect_of(&key)
            .with_context(|| format!("缺少控件 {id}"))?;
        assert!(
            r.x >= 0. && r.y >= 0. && r.right() <= width && r.bottom() <= height,
            "{id} {r:?}"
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
        for (w, h) in [(767., 646.), (1190., 790.)] {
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
        for (w, h) in [(767., 646.), (1190., 790.)] {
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
