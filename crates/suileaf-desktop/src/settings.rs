//! 设置面板。新设备只允许进入空库恢复，两种恢复途径均由用户主动触发。
//! 切换分类时清空口令与预检状态，不把上一页的结果复用到另一批数据。

mod appearance;
mod archive;
mod cloud;
#[cfg(test)]
mod layout_tests;
mod migration;
mod privacy;
mod recovery;

use crate::ui::*;
use crate::{navigation, theme};
use appearance::Appearance;
use archive::Archive;
use cloud::Cloud;
use migration::Migration;
use privacy::Privacy;
use recovery::Recovery;
use winit::keyboard::{Key, NamedKey};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Appearance,
    Privacy,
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
    (Tab::Privacy, "prefs.privacy", "隐私与解锁"),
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

    fn index(self) -> usize {
        self.tabs()
            .iter()
            .position(|(tab, _, _)| *tab == self)
            .expect("设置页须有对应的导航项")
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Privacy => "shield",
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

/// 复用笔记树的窗口材质和边距，左上角为系统窗口按钮留出空间。
fn sidebar(ui: &mut Ui<'_, '_>, r: Rect, current: Tab) {
    navigation::backdrop(ui, r);
    let section = if current.bootstrap() {
        "恢复笔记库"
    } else {
        "设置"
    };
    ui.bold(
        Rect::new(r.x + 21., r.y + 48., r.w - 36., 34.),
        section,
        19.,
        theme::ink(),
    );
    let list = current.tabs();
    let step = ((r.h - 110.) / list.len() as f32).clamp(32., 41.);
    let row = |i: usize| Rect::new(r.x + 9., r.y + 94. + step * i as f32, r.w - 18., step - 4.);
    let selected = ui.surface.glide(0, row(current.index()));
    ui.glass_selection(selected, theme::accent());
    for (i, &(tab, id, label)) in list.iter().enumerate() {
        let cell = row(i);
        let selected = tab == current;
        if selected {
            ui.hit(cell, id);
        } else {
            ui.pill(cell, id, "", false);
        }
        let icon = Rect::new(cell.x + 12., cell.y + (cell.h - 19.) / 2., 19., 19.);
        let color = if selected || ui.hover(cell) {
            theme::accent()
        } else {
            theme::ink()
        };
        ui.icon(icon, tab.icon(), color);
        let text = Rect::new(cell.x + 41., cell.y, cell.w - 46., cell.h);
        if selected {
            ui.bold(text, label, 14., color);
        } else {
            ui.label(text, label, 14., color);
        }
    }
}

fn back(ctx: &mut Ctx, bootstrap: bool) {
    let route = if bootstrap {
        Route::Lock
    } else {
        ctx.return_note.clone().map_or(Route::Today, Route::Note)
    };
    ctx.go(route);
}

#[derive(Default)]
pub struct Settings {
    tab: Tab,
    appearance: Appearance,
    privacy: Privacy,
    cloud: Cloud,
    archive: Archive,
    migration: Migration,
    recovery: Recovery,
}

impl Settings {
    fn active(&mut self) -> &mut dyn Panel {
        match self.tab {
            Tab::Appearance => &mut self.appearance,
            Tab::Privacy => &mut self.privacy,
            Tab::Cloud | Tab::RestoreCloud => &mut self.cloud,
            Tab::Archive | Tab::RestoreLocal => &mut self.archive,
            Tab::Migration => &mut self.migration,
            Tab::Trash | Tab::Conflicts => &mut self.recovery,
        }
    }

    fn select(&mut self, ctx: &mut Ctx, next: Tab) -> Result<()> {
        if self.tab != next {
            self.active().leave(ctx)?;
            self.open(ctx, next)?;
        } else {
            ctx.focus("");
        }
        Ok(())
    }

    fn detail_open(&self) -> bool {
        match self.tab {
            Tab::Appearance | Tab::RestoreCloud | Tab::RestoreLocal => false,
            Tab::Privacy => self.privacy.editing(),
            Tab::Archive => self.archive.has_destination(),
            Tab::Cloud => self.cloud.disconnecting(),
            Tab::Migration => self.migration.confirming(),
            Tab::Conflicts | Tab::Trash => self.recovery.previewing(),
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
    fn blur(&mut self) {
        self.active().blur();
    }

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
        // 预览可能连续读取多个分支，最后一个回执到达前不切换分类。
        if ctx.busy() {
            return Ok(());
        }
        if let Input::Action(id) = &input {
            if self.privacy.receiving() && id.starts_with("prefs.") {
                self.privacy.blur();
                bail!("请先离线保存恢复码，再确认已妥善保存");
            }
            if id == "prefs.restore" && matches!(self.tab, Tab::Privacy | Tab::Cloud | Tab::Archive)
            {
                if self.detail_open() || !privacy::can_restore(&ctx.status) {
                    bail!("仅能从空白笔记库开始恢复");
                }
                self.select(ctx, Tab::Privacy)?;
                return self.privacy.prepare_restore(ctx);
            }
            if id == "prefs.lock" && !self.tab.bootstrap() {
                ctx.go(Route::Lock);
                return Ok(());
            }
            let bootstrap = self.tab.bootstrap();
            if (bootstrap && id == "prefs.back") || (!bootstrap && id == "prefs.close") {
                back(ctx, bootstrap);
                return Ok(());
            }
            if let Some(&(next, _, _)) = self.tab.tabs().iter().find(|(_, key, _)| id == *key) {
                return self.select(ctx, next);
            }
        }
        // 输入框、导入确认和冲突详情先处理自己的按键，防止方向键意外丢弃草稿。
        if let Input::Key(Key::Named(key), mods) = &input
            && mods.is_empty()
            && !self.detail_open()
        {
            if *key == NamedKey::Escape {
                if ctx.form.active() {
                    ctx.focus("");
                } else {
                    back(ctx, self.tab.bootstrap());
                }
                return Ok(());
            }
            if !ctx.form.active() && matches!(key, NamedKey::ArrowUp | NamedKey::ArrowDown) {
                let tabs = self.tab.tabs();
                let at = self.tab.index();
                let next = if *key == NamedKey::ArrowUp {
                    at.saturating_sub(1)
                } else {
                    (at + 1).min(tabs.len() - 1)
                };
                return self.select(ctx, tabs[next].0);
            }
        }
        self.active().event(ctx, input)
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let bootstrap = self.tab.bootstrap();
        let mut rail = navigation::sidebar_rect(area);
        // 极窄的离屏窗口仍为两列凭据表单保留至少 588 点。
        rail.w = rail.w.min((area.right() - rail.x - 612.).max(146.));
        sidebar(ui, rail, self.tab);
        let available = area.right() - rail.right();
        let padding = ((available - 588.) / 2.).clamp(12., 40.);
        let width = (available - 2. * padding).clamp(1., if bootstrap { 720. } else { 888. });
        let left = rail.right() + (available - width) / 2.;
        let title = self.tab.tabs()[self.tab.index()].2;
        ui.bold(
            Rect::new(left + 2., area.y + 20., width - 214., 36.),
            title,
            23.,
            theme::ink(),
        );
        let right = Rect::new(left + width - 112., area.y + 20., 112., 36.);
        if bootstrap {
            ui.button(right, "prefs.back", "返回欢迎页");
        } else {
            let lock = Rect::new(right.x - 96., right.y, 84., right.h);
            ui.glass(lock, lock.h / 2.);
            ui.pill(lock, "prefs.lock", "", false);
            let ink = if ui.hover(lock) {
                theme::accent()
            } else {
                theme::ink()
            };
            let (icon, caption) = if ui.ctx.status["autoOpen"] == true {
                ("eye-off", "遮挡")
            } else {
                ("lock", "锁定")
            };
            ui.icon(Rect::new(lock.x + 15., lock.y + 9., 18., 18.), icon, ink);
            ui.label(
                Rect::new(lock.x + 39., lock.y, 36., lock.h),
                caption,
                14.,
                ink,
            );
            ui.button(right, "prefs.close", "返回笔记");
        }
        self.active().draw(
            ui,
            Rect::new(left, area.y + 76., width, (area.h - 106.).max(0.)),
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
    fn vertical_settings_and_new_device_forms_fit_the_smallest_window() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut settings = Settings::default();
        ctx.status["hasPassword"] = json!(true);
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
    fn settings_keep_authorization_checks_without_the_document_tree() {
        for route in [Route::Settings, Route::Conflicts, Route::Trash] {
            assert!(!route.full());
            assert!(!route.has_tree());
        }
        assert!(Route::Today.has_tree());
        assert!(!Route::Lock.has_tree());
        assert!(!Route::Bootstrap.has_tree());
    }

    fn key(key: NamedKey) -> Input {
        Input::Key(Key::Named(key), Default::default())
    }

    #[test]
    fn menu_keys_leave_field_contents_alone_and_return_to_the_open_note() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        ctx.return_note = Some("source".into());
        ctx.status["hasPassword"] = json!(true);
        let mut settings = Settings::default();
        settings.enter(&mut ctx, Route::Settings)?;
        settings.event(&mut ctx, key(NamedKey::ArrowUp))?;
        assert!(settings.tab == Tab::Appearance);
        settings.event(&mut ctx, key(NamedKey::ArrowDown))?;
        assert!(settings.tab == Tab::Privacy);
        settings.event(&mut ctx, key(NamedKey::ArrowDown))?;
        assert!(settings.tab == Tab::Cloud);
        ctx.set("s3.secret", "test-only");
        ctx.focus("s3.secret");
        settings.event(&mut ctx, key(NamedKey::ArrowDown))?;
        assert!(settings.tab == Tab::Cloud);
        settings.event(&mut ctx, key(NamedKey::Escape))?;
        assert!(!ctx.form.active() && ctx.next.is_none());
        assert_eq!(ctx.field("s3.secret"), "test-only");
        settings.event(&mut ctx, key(NamedKey::ArrowUp))?;
        assert!(settings.tab == Tab::Privacy && ctx.field("s3.secret").is_empty());
        settings.event(&mut ctx, key(NamedKey::Escape))?;
        assert_eq!(ctx.next.take(), Some(Route::Note("source".into())));
        settings.event(&mut ctx, Input::Action("prefs.close".into()))?;
        assert_eq!(ctx.next.take(), Some(Route::Note("source".into())));
        Ok(())
    }

    #[test]
    fn new_device_keys_stay_within_recovery_routes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut settings = Settings::default();
        settings.enter(&mut ctx, Route::Bootstrap)?;
        settings.event(&mut ctx, key(NamedKey::ArrowDown))?;
        settings.event(&mut ctx, key(NamedKey::ArrowDown))?;
        assert!(settings.tab == Tab::RestoreCloud);
        settings.event(&mut ctx, Input::Action("prefs.appearance".into()))?;
        settings.event(&mut ctx, Input::Action("prefs.close".into()))?;
        assert!(settings.tab == Tab::RestoreCloud && ctx.next.is_none());
        settings.event(&mut ctx, key(NamedKey::ArrowUp))?;
        assert!(settings.tab == Tab::RestoreLocal);
        settings.event(&mut ctx, key(NamedKey::Escape))?;
        assert_eq!(ctx.next.take(), Some(Route::Lock));
        Ok(())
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
