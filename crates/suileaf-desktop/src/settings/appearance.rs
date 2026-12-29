//! 窗口外观和强调色属于这台设备。保存成功后才把服务回执应用到当前窗口。
use crate::theme;
use crate::ui::*;
use plinth_render::{ColorStop, Corners, GradientShape, StrokeStyle};

const MODES: [(&str, &str, &str); 3] = [
    ("system", "跟随系统", "display"),
    ("light", "浅色", "sun"),
    ("abyss", "深色", "moon"),
];
const COLORS: [(&str, &str); 4] = [
    ("blue", "蓝色"),
    ("teal", "青绿"),
    ("violet", "紫罗兰"),
    ("rose", "玫瑰"),
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
struct Choice {
    mode: usize,
    accent: usize,
}

impl Choice {
    fn parse(value: &Value) -> Result<Self> {
        let mode = MODES
            .iter()
            .position(|(key, _, _)| value["mode"] == *key)
            .context("无法识别已保存的显示模式")?;
        let accent = COLORS
            .iter()
            .position(|(key, _)| value["accent"] == *key)
            .context("无法识别已保存的强调色")?;
        Ok(Self { mode, accent })
    }

    fn changed(self, id: &str) -> Option<Self> {
        if id == "appearance.reset" {
            return Some(Self::default());
        }
        if let Some(name) = id.strip_prefix("appearance.mode.") {
            return Some(Self {
                mode: MODES.iter().position(|(key, _, _)| *key == name)?,
                ..self
            });
        }
        let name = id.strip_prefix("appearance.accent.")?;
        Some(Self {
            accent: COLORS.iter().position(|(key, _)| *key == name)?,
            ..self
        })
    }

    fn request(self) -> Value {
        json!({
            "op": "setAppearance",
            "mode": MODES[self.mode].0,
            "accent": COLORS[self.accent].0
        })
    }
}

#[derive(Default)]
pub(super) struct Appearance {
    current: Option<Choice>,
}

impl Appearance {
    fn load(&mut self, ctx: &mut Ctx) -> Result<()> {
        let response = ctx.call(json!({"op":"appearance"}))?;
        let saved = Choice::parse(&response)?;
        ctx.apply_appearance(&response);
        self.current = Some(saved);
        Ok(())
    }
}

impl Panel for Appearance {
    fn enter(&mut self, ctx: &mut Ctx, _: Route) -> Result<()> {
        self.load(ctx)
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        let Input::Action(id) = input else {
            return Ok(());
        };
        if id == "appearance.retry" {
            return self.load(ctx);
        }
        let Some(next) = self.current.and_then(|choice| choice.changed(&id)) else {
            return Ok(());
        };
        if Some(next) != self.current {
            let response = ctx.call(next.request())?;
            let saved = Choice::parse(&response)?;
            ctx.apply_appearance(&response);
            self.current = Some(saved);
            ctx.redraw();
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let Some(choice) = self.current else {
            let y = area.y + area.h * 0.4;
            ui.center(
                Rect::new(area.x, y, area.w, 32.),
                "未能读取本机外观设置",
                16.,
                theme::ink(),
            );
            ui.button(
                Rect::new(area.x + (area.w - 112.) / 2., y + 52., 112., 36.),
                "appearance.retry",
                "重新读取",
            );
            return;
        };
        let modes = Rect::new(
            area.x,
            area.y,
            area.w,
            246. + ((area.h - 494.) * 0.4).clamp(0., 32.),
        );
        draw_modes(ui, modes, choice);
        let colors = Rect::new(area.x, modes.bottom() + 16., area.w, 126.);
        draw_colors(ui, colors, choice);
        let info = Rect::new(area.x + 5., colors.bottom() + 14., area.w - 160., 36.);
        ui.label(
            info,
            "更改即时生效，外观偏好只保存在这台设备上。",
            13.,
            theme::muted(),
        );
        if choice != Choice::default() {
            ui.button(
                Rect::new(area.right() - 126., info.y, 126., 36.),
                "appearance.reset",
                "恢复默认外观",
            );
        }
    }
}

fn draw_modes(ui: &mut Ui<'_, '_>, card: Rect, choice: Choice) {
    ui.glass(card, 22.);
    ui.bold(
        Rect::new(card.x + 24., card.y + 14., card.w - 48., 30.),
        "显示模式",
        16.,
        theme::ink(),
    );
    // 动画只改变绘制边界，保留原始点击区域。快速横跨多项也能指向正确的模式。
    let step = (card.w - 28.) / MODES.len() as f32;
    let item = |index: usize| {
        Rect::new(
            card.x + 17. + step * index as f32,
            card.y + 47.,
            step - 6.,
            card.h - 60.,
        )
    };
    let window = |area: Rect| {
        let height = area.h - 56.;
        let width = (area.w - 26.).min(height * 1.76);
        Rect::new(area.x + (area.w - width) * 0.5, area.y + 10., width, height)
    };

    let active = ui.surface.glide(2, item(choice.mode));
    let ring = window(ui.press_transform(active)).inset(-4., -4.);
    let accent = theme::accent();
    if !ui.surface.reduced_transparency {
        ui.f.shadow(ring, 16., 9., 2., accent.alpha(0.17), None);
        ui.fill(ring, accent.alpha(0.11), 16.);
        ui.border(
            ring.inset(1.5, 1.5),
            WHITE.alpha(if theme::dark() { 0.34 } else { 0.9 }),
            14.5,
        );
    }
    let stroke = if ui.surface.increased_contrast {
        3.
    } else {
        2.
    };
    ui.f.stroke_rounded(ring, 16., StrokeStyle::new(stroke), accent, card);
    for (index, (key, title, icon)) in MODES.iter().copied().enumerate() {
        let selected = choice.mode == index;
        let hit = item(index);
        let area = ui.press_transform(hit);
        let middle = area.x + area.w * 0.5;
        let frame = window(area);
        let color = if selected || ui.hover(hit) {
            accent
        } else {
            theme::muted()
        };
        if !selected && ui.hover(hit) {
            let level = ui.surface.hover_level();
            ui.border(frame.inset(-4., -4.), accent.alpha(0.65 * level), 16.);
        }
        preview(ui.f, frame, key, COLORS[choice.accent].0);
        let width = ui.width(title, 14.) + 2.;
        let x = middle - (width + 24.) / 2.;
        let y = frame.bottom() + 16.;
        ui.icon(Rect::new(x, y + 4., 17., 17.), icon, color);
        let text = Rect::new(x + 24., y, width + 3., 25.);
        if selected {
            ui.bold(text, title, 14., accent.readable(theme::card(), 4.5));
        } else {
            ui.label(text, title, 14., theme::ink());
        }
        ui.hit(hit, &format!("appearance.mode.{key}"));
    }
}

fn draw_colors(ui: &mut Ui<'_, '_>, card: Rect, choice: Choice) {
    ui.glass(card, 22.);
    ui.bold(
        Rect::new(card.x + 24., card.y + 14., card.w - 48., 30.),
        "强调色",
        16.,
        theme::ink(),
    );
    let step = (card.w - 32.) / COLORS.len() as f32;
    let item = |index: usize| {
        Rect::new(
            card.x + 20. + step * index as f32,
            card.y + 55.,
            step - 8.,
            50.,
        )
    };
    let active = ui.surface.glide(1, item(choice.accent));
    let capsule = ui.press_transform(active);
    ui.glass_selection(capsule, theme::accent());
    for (index, (key, label)) in COLORS.iter().copied().enumerate() {
        let hit = item(index);
        let area = ui.press_transform(hit);
        let selected = choice.accent == index;
        let color = theme::accent_sample(key, theme::dark());
        if !selected && ui.hover(hit) {
            let level = ui.surface.hover_level();
            ui.fill(area, color.alpha(0.08 * level), area.h / 2.);
            if ui.surface.increased_contrast {
                ui.border(area, color, area.h / 2.);
            }
        }
        let width = ui.width(label, 14.);
        let x = area.x + (area.w - 40. - width) * 0.5;
        let circle = Rect::new(x, area.y + (area.h - 30.) * 0.5, 30., 30.);
        ui.fill(circle, color, 15.);
        if !ui.surface.reduced_transparency {
            // 保留中央的主题原色，让边缘反光避开勾选标记。
            ui.f.fill_gradient(
                circle,
                Corners::all(15.),
                GradientShape::Linear(156.),
                &[
                    ColorStop::new(WHITE.alpha(0.32), 0.),
                    ColorStop::new(WHITE.alpha(0.), 0.36),
                    ColorStop::new(WHITE.alpha(0.), 0.68),
                    ColorStop::new(WHITE.alpha(0.16), 1.),
                ],
                circle,
            );
            ui.border(circle.inset(1., 1.), WHITE.alpha(0.21), 14.);
        }
        if selected {
            ui.icon(
                circle.inset(5., 5.),
                "check",
                if theme::dark() { theme::bg() } else { WHITE },
            );
        }
        let text = Rect::new(x + 40., area.y, width + 6., area.h);
        if selected {
            ui.bold(text, label, 14., theme::ink());
        } else {
            ui.label(text, label, 14., theme::ink());
        }
        ui.hit(hit, &format!("appearance.accent.{key}"));
    }
}

/// 三个预览始终显示目标配色，不读取或缩放用户笔记。系统模式左右各画一半。
fn preview(f: &mut Frame<'_>, r: Rect, mode: &str, accent: &str) {
    let half = Rect::new(r.x, r.y, (r.w * 0.5).round(), r.h);
    if mode == "system" {
        f.within(half, |f| miniature(f, r, false, accent));
        let right = Rect::new(half.right(), r.y, r.w - half.w, r.h);
        f.within(right, |f| miniature(f, r, true, accent));
    } else {
        miniature(f, r, mode == "abyss", accent);
    }
}

fn miniature(f: &mut Frame<'_>, r: Rect, dark: bool, name: &str) {
    let (paper, sidebar, ink) = if dark {
        (
            Color::hex(0x000c18),
            Color::hex(0x051336),
            Color::hex(0xced5df),
        )
    } else {
        (WHITE, Color::hex(0xeff4fa), Color::hex(0x223144))
    };
    let accent = theme::accent_sample(name, dark);
    let cell =
        |x: f32, y: f32, w: f32, h: f32| Rect::new(r.x + x * r.w, r.y + y * r.h, w * r.w, h * r.h);
    f.rounded(r, paper, 12.);
    f.within(cell(0., 0., 0.31, 1.), |f| f.rounded(r, sidebar, 12.));
    f.stroke_rounded(r, 12., StrokeStyle::new(1.), ink.alpha(0.13), r);
    let d = r.h * 0.041;
    for (i, color) in [0xff625b, 0xffbd45, 0x28ca42].into_iter().enumerate() {
        f.rounded(
            Rect::new(r.x + 10. + i as f32 * d * 1.55, r.y + 10., d, d),
            Color::hex(color),
            d / 2.,
        );
    }
    f.rounded(cell(0.03, 0.225, 0.25, 0.145), accent.alpha(0.19), 5.);
    for i in 0..4 {
        let y = 0.28 + i as f32 * 0.155;
        let color = if i == 0 { accent } else { ink.alpha(0.28) };
        f.rounded(cell(0.058, y, 0.153, 0.038), color, 3.);
    }
    f.rounded(cell(0.39, 0.205, 0.34, 0.067), ink.alpha(0.8), 4.);
    for (i, width) in [0.52, 0.43, 0.49].into_iter().enumerate() {
        f.rounded(
            cell(0.39, 0.38 + i as f32 * 0.102, width, 0.033),
            ink.alpha(0.29),
            3.,
        );
    }
    f.rounded(cell(0.39, 0.747, 0.22, 0.045), accent, 3.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_independent_and_reject_unknown_appearance_keys() -> Result<()> {
        let choice = Choice::parse(&json!({"mode":"abyss","accent":"rose"}))?;
        assert_eq!(MODES[choice.mode].1, "深色");
        assert_eq!(choice.request()["mode"], "abyss");
        assert_eq!(
            choice.changed("appearance.mode.light").unwrap().request(),
            json!({"op":"setAppearance","mode":"light","accent":"rose"})
        );
        assert_eq!(
            choice.changed("appearance.accent.teal").unwrap().request(),
            json!({"op":"setAppearance","mode":"abyss","accent":"teal"})
        );
        assert!(choice.changed("appearance.accent.unknown").is_none());
        assert!(Choice::parse(&json!({"mode":"other","accent":"blue"})).is_err());
        assert!(Choice::parse(&json!({"mode":"light","accent":"other"})).is_err());
        Ok(())
    }

    #[test]
    fn preferences_survive_a_new_context_without_opening_a_vault() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("synthetic");
        let mut panel = Appearance::default();
        {
            let mut ctx = Ctx::new(path.clone())?;
            panel.enter(&mut ctx, Route::Settings)?;
            for id in ["appearance.mode.abyss", "appearance.accent.violet"] {
                panel.event(&mut ctx, Input::Action(id.into()))?;
            }
            assert!(theme::dark());
            assert_eq!(theme::accent(), theme::accent_sample("violet", true));
            assert!(ctx.status["unlocked"] != true);
        }
        let mut ctx = Ctx::new(path)?;
        let mut reopened = Appearance::default();
        reopened.enter(&mut ctx, Route::Settings)?;
        assert_eq!(reopened.current, panel.current);
        assert_eq!(
            ctx.call(json!({"op":"appearance"}))?,
            json!({"mode":"abyss","accent":"violet"})
        );
        reopened.event(&mut ctx, Input::Action("appearance.reset".into()))?;
        assert_eq!(
            ctx.call(json!({"op":"appearance"}))?,
            json!({"mode":"system","accent":"blue"})
        );
        Ok(())
    }

    #[test]
    fn failed_save_preserves_the_selected_mode_and_active_palette() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut panel = Appearance::default();
        panel.enter(&mut ctx, Route::Settings)?;
        let previous = (panel.current, theme::dark(), theme::accent());
        // 同名目录必须保留，也不能把未落盘的设置显示为已选。
        let occupied = root.path().join("synthetic.appearance.json");
        std::fs::create_dir(&occupied)?;
        assert!(
            panel
                .event(&mut ctx, Input::Action("appearance.accent.rose".into()))
                .is_err()
        );
        assert_eq!((panel.current, theme::dark(), theme::accent()), previous);
        assert!(occupied.is_dir());
        Ok(())
    }
}
