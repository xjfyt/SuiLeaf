//! 面板约定、共享绘制和输入事件。坐标一律使用逻辑像素。
mod chrome;
pub use chrome::CloseStyle;
mod material;
mod motion;
mod reflection;

pub use crate::context::Ctx;
pub use anyhow::{Context, Result, anyhow, bail};
use plinth_cpui::{FrameInput, HitMap, TextBasis, hstack, render_with_input, text};
pub use plinth_render::{Color, FontKind, Frame, Rect};
use plinth_render::{Faux, FillRule, Path, StrokeStyle};
pub use serde_json::{Value, json};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, ModifiersState};

pub const WHITE: Color = Color::hex(0xffffff);

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Lock,
    Bootstrap,
    Today,
    Calendar,
    Library,
    Search,
    Dismiss,
    Note(String),
    New(Option<String>),
    NewIn(String),
    NewChild {
        parent_id: String,
        path: String,
    },
    Rename(String, String),
    RenameNotebook {
        path: String,
        new_path: String,
        rev: String,
    },
    Sheets,
    Table(String),
    Ledger {
        date: String,
        note_id: Option<String>,
    },
    Settings,
    Trash,
    Conflicts,
}

impl Route {
    pub fn full(&self) -> bool {
        matches!(self, Self::Lock | Self::Bootstrap)
    }

    pub fn modal(&self) -> bool {
        matches!(
            self,
            Self::Search | Self::Settings | Self::Trash | Self::Conflicts
        )
    }

    pub fn has_tree(&self) -> bool {
        !self.full() && !self.modal() && *self != Self::Dismiss
    }
}

// 输入含密码或明文，禁止派生 Debug 或写入诊断日志。
pub enum Input {
    Action(String),
    Rename(String),
    Icon(String),
    Change(String),
    Submit(String),
    Key(Key, ModifiersState),
    Insert(String),
    Preedit(String),
    Paste(String),
    Down(f32, f32, bool),
    Drag(f32, f32),
    Up,
    Scroll(f32, f32, f32, f32),
    Drop(std::path::PathBuf),
    Done(String, Result<Value>),
    Tick,
}

/// 只在当前解锁会话内使用。名称用于确认提示，写入只核对身份、路径和修订。
pub struct DocumentTarget {
    pub kind: &'static str,
    pub id: String,
    pub rev: String,
    pub path: String,
    pub label: String,
}

pub trait Panel {
    fn document_target(&self) -> Option<DocumentTarget> {
        None
    }

    fn prepare_trash(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.suspend(ctx)
    }

    fn blur(&mut self) {}

    // 浮层不销毁原页面。切入前落盘已提交的文本，切回前复核受保护的对象。
    fn suspend(&mut self, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    fn resume(&mut self, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    fn context(
        &mut self,
        _ctx: &mut Ctx,
        _x: f32,
        _y: f32,
    ) -> Result<Option<crate::context_menu::Target>> {
        Ok(None)
    }

    fn pump(&mut self, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    fn wake_at(&self) -> Option<Instant> {
        None
    }

    fn sidebar_changed(&mut self, _ctx: &mut Ctx) {}

    fn table_titles(&mut self, _titles: Option<&crate::tree::TableTitles>) {}

    // 本机免密不应延长单篇密码的有效期。
    fn sensitive(&self) -> bool {
        false
    }

    fn enter(&mut self, _ctx: &mut Ctx, _route: Route) -> Result<()> {
        Ok(())
    }

    fn leave(&mut self, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    // 历史只接收已经提交的笔记位置。普通面板沿用各自的离开校验。
    fn leave_for_history(
        &mut self,
        ctx: &mut Ctx,
    ) -> Result<Option<crate::notes::ReadingPosition>> {
        self.leave(ctx)?;
        Ok(None)
    }

    fn restore_position(&mut self, _position: crate::notes::ReadingPosition) {}

    fn history_blocked(&self) -> bool {
        false
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect);

    fn event(&mut self, _ctx: &mut Ctx, _input: Input) -> Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub struct Surface {
    pub hits: HitMap<String>,
    pub tabs: Vec<String>,
    pub pointer: Option<(f32, f32)>,
    pub ime: Option<(f32, f32)>,
    pub text_area: Option<Rect>,
    pub column_zones: Vec<Rect>,
    pub tooltip: Option<(Rect, String)>,
    pub reduced_transparency: bool,
    pub increased_contrast: bool,
    pub reduced_motion: bool,
    pub native_sidebar: bool,
    pub mac_fullscreen: bool,
    pub interactive: bool,
    pub next_frame: Option<Instant>,
    pub hover_since: Option<Instant>,
    pub(crate) motion: motion::Motion,
}

impl Surface {
    pub fn reset(&mut self) {
        self.reset_hits();
        self.next_frame = None;
        self.motion.next_frame();
    }

    /// 弹出层接管输入，保留下层已安排的重绘截止时间。
    pub fn reset_hits(&mut self) {
        self.hits.clear();
        self.tabs.clear();
        self.ime = None;
        self.text_area = None;
        self.column_zones.clear();
        self.tooltip = None;
    }

    pub fn schedule(&mut self, at: Instant) {
        self.next_frame = Some(self.next_frame.map_or(at, |next| at.min(next)));
    }

    pub fn hover_level(&mut self) -> f32 {
        let Some(start) = self.hover_since else {
            return 1.;
        };
        self.progress(start, 110.)
    }

    // 只在可见变化期间重绘。离屏渲染与减少动态效果使用最终位置。
    fn progress(&mut self, start: Instant, ms: f32) -> f32 {
        if !self.interactive || self.reduced_motion {
            return 1.;
        }
        let t = (start.elapsed().as_secs_f32() * 1000. / ms).min(1.);
        if t < 1. {
            self.schedule(Instant::now() + Duration::from_millis(16));
        }
        1. - (1. - t).powi(3)
    }

    pub fn over_divider(&self, position: Option<(f32, f32)>) -> bool {
        self.over_text(position)
            && position.is_some_and(|(x, y)| self.column_zones.iter().any(|r| r.contains(x, y)))
    }

    pub fn over_text(&self, position: Option<(f32, f32)>) -> bool {
        self.text_area
            .zip(position)
            .is_some_and(|(r, (x, y))| r.contains(x, y))
    }

    pub fn tab(&self, ctx: &mut Ctx, back: bool) -> bool {
        if self.tabs.is_empty() {
            return false;
        }
        let n = self.tabs.len();
        let current = self.tabs.iter().position(|id| ctx.focused(id));
        let index = match (current, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
        };
        ctx.focus(&self.tabs[index]);
        true
    }
}

pub struct Ui<'a, 'frame> {
    pub f: &'a mut Frame<'frame>,
    pub ctx: &'a mut Ctx,
    pub surface: &'a mut Surface,
}

impl Ui<'_, '_> {
    pub fn width(&mut self, value: &str, size: f32) -> f32 {
        self.f.measure(FontKind::Ui, size, value)
    }

    fn line(&mut self, r: Rect, value: &str, size: f32, color: Color, align: f32, bold: bool) {
        if r.w <= 0.0 || r.h <= 0.0 || value.is_empty() {
            return;
        }
        let m = self.f.metrics(FontKind::Ui, size);
        let baseline = r.y + (r.h + m.ascent - m.descent) / 2.0;
        let start = if align == 0.0 {
            r.x
        } else {
            r.x + align * (r.w - self.width(value, size)).max(0.0)
        };
        let color = if self.surface.increased_contrast && color == crate::theme::muted() {
            crate::theme::ink()
        } else {
            color
        };
        let style = Faux {
            bold,
            ..Default::default()
        };
        self.f
            .text_faux(FontKind::Ui, style, size, start, baseline, value, color, r);
    }

    pub fn label(&mut self, r: Rect, value: &str, size: f32, color: Color) {
        self.line(r, value, size, color, 0.0, false);
    }

    pub fn bold(&mut self, r: Rect, value: &str, size: f32, color: Color) {
        self.line(r, value, size, color, 0.0, true);
    }

    pub fn center(&mut self, r: Rect, value: &str, size: f32, color: Color) {
        self.line(r, value, size, color, 0.5, false);
    }

    pub fn right(&mut self, r: Rect, value: &str, size: f32, color: Color) {
        self.line(r, value, size, color, 1.0, false);
    }

    pub fn fill(&mut self, r: Rect, color: Color, radius: f32) {
        if r.w > 0.0 && r.h > 0.0 {
            self.f.rounded(r, color, radius);
        }
    }

    pub fn border(&mut self, r: Rect, color: Color, radius: f32) {
        if r.w > 1.0 && r.h > 1.0 {
            self.f
                .stroke_rounded(r.inset(0.5, 0.5), radius, StrokeStyle::new(1.0), color, r);
        }
    }

    pub fn hit(&mut self, r: Rect, id: &str) {
        self.surface
            .hits
            .push(r.intersect(self.f.bounds()), id.to_owned());
    }

    pub fn hover(&self, r: Rect) -> bool {
        self.surface.pointer.is_some_and(|(x, y)| r.contains(x, y))
    }

    pub fn ime(&mut self, x: f32, y: f32) {
        self.surface.ime = Some((x, y));
    }

    pub fn field(&mut self, r: Rect, id: &str, hint: &str, secret: bool) {
        if r.intersect(self.f.bounds()).h > 0.0 {
            self.surface.tabs.push(id.to_owned());
        }
        crate::form::paint(self, r, id, hint, secret);
    }

    fn control(&mut self, r: Rect, id: &str, label: &str, primary: bool) {
        if r.h <= 0. || r.w <= 0. {
            return;
        }
        let m = self.f.metrics(FontKind::Ui, 13.0);
        let basis = TextBasis {
            ui_size: 13.0,
            x_height: m.x_height,
            cap_height: m.cap_height,
        };
        let hit = r;
        let r = self.press_transform(r);
        self.control_face(r, primary);
        let fg = if primary { WHITE } else { crate::theme::ink() };
        let root = hstack()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .rounded(r.h * 0.5)
            .hit(id.to_owned())
            .child(text(label).text_size(13.0).color(fg));
        let hits = render_with_input(
            self.f,
            basis,
            r,
            root,
            FrameInput::pointer(self.surface.pointer),
        );
        for (_, name) in hits.into_entries() {
            self.surface.hits.push(hit.intersect(self.f.bounds()), name);
        }
    }

    pub fn primary(&mut self, r: Rect, id: &str, label: &str) {
        self.control(r, id, label, true);
    }

    pub fn button(&mut self, r: Rect, id: &str, label: &str) {
        self.control(r, id, label, false);
    }

    pub fn link(&mut self, r: Rect, id: &str, label: &str) {
        self.hit(r, id);
        if self.hover(r) {
            let level = self.surface.hover_level();
            self.fill(r, crate::theme::tint().alpha(level), r.h / 2.);
        }
        self.center(r, label, 13., crate::theme::accent());
    }

    pub fn logo(&mut self, r: Rect, color: Color) {
        let x = |v: f32| r.x + v * r.w / 32.;
        let y = |v: f32| r.y + v * r.h / 32.;
        let mut pen = Path::new();
        pen.move_to(x(23.), y(2.))
            .cubic_to(x(27.), y(-1.), x(33.), y(5.), x(30.), y(9.))
            .line_to(x(13.), y(25.))
            .line_to(x(7.), y(19.))
            .close();
        pen.move_to(x(5.7), y(20.4))
            .line_to(x(11.6), y(26.3))
            .line_to(x(2.), y(29.8))
            .close();
        self.f.fill_path(&pen, FillRule::NonZero, color, r);
        for (left, top, alpha) in [(1., 1.8, 0.82), (16., 24.2, 0.72)] {
            self.fill(
                Rect::new(x(left), y(top), r.w * 15. / 32., r.h * 6. / 32.),
                color.alpha(alpha),
                r.h * 3. / 32.,
            );
        }
    }
}
