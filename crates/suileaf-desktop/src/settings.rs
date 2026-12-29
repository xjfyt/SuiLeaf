//! 设置面板。新设备只允许进入空库恢复，两种恢复途径均由用户主动触发。
//! 切换标签时清空口令与预检状态，不把上一页的结果复用到另一批数据。

mod appearance;
mod archive;
mod cloud;
mod migration;
mod recovery;

use crate::theme;
use crate::ui::*;
use appearance::Appearance;
use archive::Archive;
use cloud::Cloud;
use migration::Migration;
use recovery::Recovery;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Appearance,
    Cloud,
    Migration,
    Archive,
    Conflicts,
    Trash,
    RestoreLocal,
    RestoreCloud,
}

const MANAGE: &[(Tab, &str, &str)] = &[
    (Tab::Appearance, "prefs.appearance", "外观"),
    (Tab::Cloud, "prefs.cloud", "设备同步"),
    (Tab::Migration, "prefs.import", "导入"),
    (Tab::Archive, "prefs.backup", "备份与导出"),
    (Tab::Conflicts, "prefs.conflicts", "待解决"),
    (Tab::Trash, "prefs.trash", "回收站"),
];
const RECOVER: &[(Tab, &str, &str)] = &[
    (Tab::RestoreLocal, "prefs.local", "加密备份"),
    (Tab::RestoreCloud, "prefs.remote", "S3 云端"),
];

impl Tab {
    fn bootstrap(self) -> bool {
        matches!(self, Self::RestoreCloud | Self::RestoreLocal)
    }

    fn tabs(self) -> &'static [(Self, &'static str, &'static str)] {
        if self.bootstrap() { RECOVER } else { MANAGE }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Cloud | Self::RestoreCloud => "cloud",
            Self::Migration => "import",
            Self::Archive | Self::RestoreLocal => "backup",
            Self::Trash => "trash",
            Self::Conflicts => "conflicts",
        }
    }

    fn route(self) -> Route {
        match self {
            Self::Trash => Route::Trash,
            Self::Conflicts => Route::Conflicts,
            Self::RestoreLocal | Self::RestoreCloud => Route::Bootstrap,
            _ => Route::Settings,
        }
    }
}

/// 图标和底色成对使用，警告与普通操作还需有独立的文字说明。
fn badge(ui: &mut Ui<'_, '_>, r: Rect, icon: &str, color: Color) {
    let radius = r.w * 0.36;
    ui.fill(r, color.alpha(0.11), radius);
    ui.border(r, color.alpha(0.15), radius);
    ui.icon(r.inset(r.w * 0.22, r.h * 0.22), icon, color);
}

fn segments(ui: &mut Ui<'_, '_>, r: Rect, current: Tab) {
    let tabs = current.tabs();
    ui.glass(r, r.h / 2.);
    // 让每个分段的文字两侧留白相同，短标签让出空间给“备份与导出”。
    let captions: f32 = tabs.iter().map(|(_, _, s)| ui.width(s, 14.)).sum();
    let extra = (r.w - 6. - captions) / tabs.len() as f32;
    let mut left = r.x + 4.;
    for &(tab, id, label) in tabs {
        let selected = current == tab;
        let text_width = ui.width(label, 14.);
        let cell = Rect::new(left, r.y + 4., text_width + extra - 2., r.h - 8.);
        left = cell.right() + 2.;
        icon_pill(ui, cell, id, tab.icon(), label, selected);
    }
}

fn icon_pill(ui: &mut Ui<'_, '_>, cell: Rect, id: &str, icon: &str, label: &str, selected: bool) {
    let text_width = ui.width(label, 14.);
    ui.pill(cell, id, "", selected);
    let color = if selected || ui.hover(cell) {
        theme::accent()
    } else {
        theme::muted()
    };
    let x = cell.x + (cell.w - text_width - 25.) / 2.;
    ui.icon(
        Rect::new(x, cell.y + (cell.h - 18.) / 2., 18., 18.),
        icon,
        color,
    );
    let caption = Rect::new(x + 25., cell.y, text_width + 6., cell.h);
    if selected {
        ui.bold(caption, label, 14., color);
    } else {
        ui.label(caption, label, 14., color);
    }
}

#[derive(Default)]
pub struct Settings {
    tab: Tab,
    appearance: Appearance,
    cloud: Cloud,
    archive: Archive,
    migration: Migration,
    recovery: Recovery,
}

impl Settings {
    fn active(&mut self) -> &mut dyn Panel {
        match self.tab {
            Tab::Appearance => &mut self.appearance,
            Tab::Cloud | Tab::RestoreCloud => &mut self.cloud,
            Tab::Archive | Tab::RestoreLocal => &mut self.archive,
            Tab::Migration => &mut self.migration,
            Tab::Trash | Tab::Conflicts => &mut self.recovery,
        }
    }

    fn open(&mut self, ctx: &mut Ctx, tab: Tab) -> Result<()> {
        ctx.clear_fields();
        *self = Self {
            tab,
            ..Default::default()
        };
        self.active().enter(ctx, tab.route())
    }
}

impl Panel for Settings {
    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        let tab = match route {
            Route::Trash => Tab::Trash,
            Route::Conflicts => Tab::Conflicts,
            Route::Bootstrap => Tab::RestoreLocal,
            _ => Tab::Appearance,
        };
        self.open(ctx, tab)
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        if ctx.busy() {
            bail!("请等待当前操作完成");
        }
        self.active().leave(ctx)?;
        ctx.clear_fields();
        *self = Self::default();
        Ok(())
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        // 预览可能连续读取多个分支，最后一个回执到达前不切换标签。
        if ctx.busy() {
            return Ok(());
        }
        if let Input::Action(id) = &input {
            if (id == "prefs.back" && self.tab.bootstrap())
                || (id == "prefs.lock" && !self.tab.bootstrap())
            {
                ctx.go(Route::Lock);
                return Ok(());
            }
            if id == "prefs.close" && !self.tab.bootstrap() {
                ctx.go(Route::Today);
                return Ok(());
            }
            if let Some(&(next, _, _)) = self.tab.tabs().iter().find(|(_, key, _)| id == *key) {
                if self.tab != next {
                    self.active().leave(ctx)?;
                    self.open(ctx, next)?;
                }
                return Ok(());
            }
        }
        self.active().event(ctx, input)
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let bootstrap = self.tab.bootstrap();
        let width = (area.w - 80.).clamp(1., if bootstrap { 720. } else { 888. });
        let left = area.x + (area.w - width) / 2.;
        let top = area.y
            + if bootstrap {
                ((area.h - 654.) / 2.).max(0.)
            } else {
                0.
            };
        let title = if bootstrap {
            "恢复岁笺笔记库"
        } else {
            "设置"
        };
        ui.bold(
            Rect::new(left + 2., top + 15., width - 142., 35.),
            title,
            24.,
            theme::ink(),
        );
        let right = Rect::new(left + width - 118., top + 15., 118., 35.);
        if bootstrap {
            ui.button(right, "prefs.back", "返回欢迎页");
        } else {
            let lock = Rect::new(right.x - 102., right.y, 90., right.h);
            ui.glass(lock, lock.h / 2.);
            icon_pill(ui, lock, "prefs.lock", "lock", "锁定", false);
            ui.button(right, "prefs.close", "返回笔记");
        }
        segments(ui, Rect::new(left, top + 60., width, 44.), self.tab);
        self.active().draw(
            ui,
            Rect::new(
                left,
                top + 122.,
                width,
                (area.bottom() - top - 152.).max(0.),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compact_controls(
        settings: &mut Settings,
        ctx: &mut Ctx,
        controls: &[&str],
        count: usize,
    ) -> Result<()> {
        let mut surface = Surface::default();
        let mut renderer =
            plinth_render::Renderer::offscreen(767., 646., 1., theme::bg(), None, None)
                .map_err(|e| anyhow!(e))?;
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
        assert_eq!(surface.tabs.len(), count);
        let mut hits: Vec<_> = settings
            .tab
            .tabs()
            .iter()
            .map(|(_, key, _)| key.to_string())
            .collect();
        hits.extend(controls.iter().map(|id| id.to_string()));
        hits.extend(surface.tabs.iter().map(|key| format!("$field:{key}")));
        for id in hits {
            let r = surface
                .hits
                .rect_of(&id)
                .with_context(|| format!("缺少控件 {id}"))?;
            assert!(r.x >= 0. && r.y >= 8. && r.right() <= 767. && r.bottom() <= 616.);
            assert!(r.h >= 28. && r.w >= 54.);
            assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&id));
        }
        Ok(())
    }

    #[test]
    fn segmented_settings_and_new_device_forms_fit_the_smallest_window() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut settings = Settings::default();
        settings.enter(&mut ctx, Route::Settings)?;
        compact_controls(
            &mut settings,
            &mut ctx,
            &[
                "prefs.close",
                "prefs.lock",
                "appearance.mode.system",
                "appearance.mode.light",
                "appearance.mode.abyss",
                "appearance.accent.blue",
                "appearance.accent.teal",
                "appearance.accent.violet",
                "appearance.accent.rose",
            ],
            0,
        )?;
        settings.event(&mut ctx, Input::Action("prefs.lock".into()))?;
        assert_eq!(ctx.next.take(), Some(Route::Lock));
        settings.event(&mut ctx, Input::Action("prefs.close".into()))?;
        assert_eq!(ctx.next.take(), Some(Route::Today));
        settings.event(&mut ctx, Input::Action("prefs.cloud".into()))?;
        compact_controls(
            &mut settings,
            &mut ctx,
            &["s3.style", "s3.auto", "s3.reset", "s3.verify", "s3.save"],
            6,
        )?;
        settings.event(&mut ctx, Input::Action("prefs.import".into()))?;
        compact_controls(
            &mut settings,
            &mut ctx,
            &["migration.choose", "migration.siyuan", "migration.markdown"],
            0,
        )?;
        settings.event(&mut ctx, Input::Action("prefs.backup".into()))?;
        compact_controls(
            &mut settings,
            &mut ctx,
            &["backup.folder", "backup.plain"],
            0,
        )?;
        settings.leave(&mut ctx)?;
        settings.enter(&mut ctx, Route::Bootstrap)?;
        let local = ["prefs.back", "backup.pick", "backup.mode", "backup.restore"];
        compact_controls(&mut settings, &mut ctx, &local, 1)?;
        settings.event(&mut ctx, Input::Action("backup.mode".into()))?;
        compact_controls(&mut settings, &mut ctx, &local, 3)?;
        settings.event(&mut ctx, Input::Action("prefs.remote".into()))?;
        compact_controls(
            &mut settings,
            &mut ctx,
            &[
                "prefs.back",
                "s3.connect",
                "s3.style",
                "s3.auto",
                "s3.reset",
            ],
            7,
        )
    }

    #[test]
    fn bootstrap_exposes_only_recovery_routes() {
        for &(active, _, _) in RECOVER {
            assert!(
                active
                    .tabs()
                    .iter()
                    .all(|(tab, _, _)| tab.route() == Route::Bootstrap)
            );
        }
        for &(active, _, _) in MANAGE {
            assert!(active.tabs().iter().all(|(tab, _, _)| !tab.bootstrap()));
        }
    }

    #[test]
    fn conflict_navigation_waits_for_reply_then_clears_all_password_pages() -> Result<()> {
        use std::time::{Duration, Instant};
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut settings = Settings {
            tab: Tab::Conflicts,
            ..Default::default()
        };
        let keys = [
            "recovery.pass",
            "recovery.confirm-pass",
            "recovery.branch.0",
            "recovery.branch.9",
        ];
        for key in keys {
            ctx.set(key, "test-only");
        }
        ctx.focus(keys[3]);
        ctx.start("synthetic", json!({"op":"status"}))?;
        settings.event(&mut ctx, Input::Action("prefs.import".into()))?;
        assert!(settings.tab == Tab::Conflicts);
        assert!(settings.leave(&mut ctx).is_err());
        assert!(ctx.focused(keys[3]));

        let deadline = Instant::now() + Duration::from_secs(10);
        while ctx.busy() {
            if let Some(reply) = ctx.poll() {
                settings.event(&mut ctx, reply)?;
            } else {
                assert!(Instant::now() < deadline, "等待合成回执超时");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        settings.event(&mut ctx, Input::Action("prefs.import".into()))?;
        assert!(settings.tab == Tab::Migration);
        for key in keys {
            assert!(ctx.field(key).is_empty());
            assert!(!ctx.focused(key));
        }
        Ok(())
    }
}
