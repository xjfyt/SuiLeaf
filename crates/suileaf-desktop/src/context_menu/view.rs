//! 保留背景命中以便连续右击。浮层命中最后写入，鼠标按下始终由本菜单消费。
use super::*;
use crate::theme;
use plinth_render::{LineCap, LineJoin, Path, StrokeStyle};

const EDGE: f32 = 7.;
const WIDTH: f32 = 226.;
const PAD: f32 = 6.;
const ROW: f32 = 30.;
const GAP: f32 = 9.;

fn height(item: &Item) -> f32 {
    if item.label.is_empty() { GAP } else { ROW }
}

fn clamp(origin: f32, size: f32, min: f32, max: f32) -> f32 {
    origin.clamp(min, (max - size).max(min))
}

impl List {
    /// 根据可见空间选择弹出方向。子菜单与父菜单共享一小段边缘，指针可直接横向滑入。
    pub(super) fn place(&mut self, area: Rect, anchor: Rect, child: bool) {
        let w = WIDTH.min((area.w - 2. * EDGE).max(0.));
        let content: f32 = self.items.iter().map(height).sum();
        let h = (content + 2. * PAD).min((area.h - 2. * EDGE).max(0.));
        let right = if child {
            anchor.right() - 2.
        } else {
            anchor.x + 1.
        };
        let x = if right + w <= area.right() - EDGE {
            right
        } else if child {
            anchor.x - w + 2.
        } else {
            anchor.x - w - 1.
        };
        let y = if child {
            anchor.y - PAD
        } else if anchor.y + 1. + h <= area.bottom() - EDGE {
            anchor.y + 1.
        } else {
            anchor.y - h - 1.
        };
        self.rect = Rect::new(
            clamp(x, w, area.x + EDGE, area.right() - EDGE),
            clamp(y, h, area.y + EDGE, area.bottom() - EDGE),
            w,
            h,
        );
        self.max_scroll = (content - h + 2. * PAD).max(0.);
        self.offset = self.offset.min(self.max_scroll);
        if self.max_scroll > 0.
            && let Some(at) = self.active
        {
            let row = self.row(at);
            self.offset += (row.y - self.rect.y - PAD).min(0.)
                + (row.bottom() - self.rect.bottom() + PAD).max(0.);
            self.offset = self.offset.clamp(0., self.max_scroll);
        }
    }

    pub(super) fn row(&self, at: usize) -> Rect {
        let y =
            self.items.iter().take(at).map(height).sum::<f32>() + self.rect.y + PAD - self.offset;
        Rect::new(
            self.rect.x + PAD,
            y,
            (self.rect.w - 2. * PAD).max(0.),
            height(&self.items[at]),
        )
    }

    fn fits(&self, row: Rect) -> bool {
        row.y >= self.rect.y + PAD - 0.01 && row.bottom() <= self.rect.bottom() - PAD + 0.01
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        if !self.rect.contains(x, y) {
            return None;
        }
        self.items.iter().enumerate().position(|(i, item)| {
            let row = self.row(i);
            item.enabled() && self.fits(row) && row.contains(x, y)
        })
    }

    pub(super) fn draw(&self, ui: &mut Ui, child: bool) {
        let rect = self.rect;
        let radius = 15.;
        if rect.w < 2. * PAD || rect.h < 2. * PAD {
            return;
        }
        let shadow = theme::pair(0x122642, 0x000000);
        ui.f.shadow(
            rect,
            radius,
            24.,
            7.,
            shadow.alpha(if theme::dark() { 0.32 } else { 0.15 }),
            None,
        );
        ui.fill(rect, theme::card().alpha(0.74), radius);
        ui.glass(rect, radius);
        ui.hit(rect, "context.bg");
        for (i, item) in self.items.iter().enumerate() {
            let row = self.row(i);
            if !self.fits(row) {
                continue;
            }
            if item.label.is_empty() {
                ui.fill(
                    Rect::new(row.x + 9., row.y + 4., row.w - 18., 1.),
                    theme::line(),
                    0.,
                );
                continue;
            }
            ui.hit(
                row,
                &format!("context.{}:{i}", if child { "child" } else { "row" }),
            );
            let active = self.active == Some(i) && item.enabled();
            if active {
                ui.glass_selection(row, theme::accent());
            }
            let ink = if !item.enabled() {
                theme::muted().alpha(0.56)
            } else if item.action.starts_with("tree.trash:")
                || matches!(
                    item.action.as_str(),
                    "delete" | "editor:deleteTable" | "editor:deleteRow" | "editor:deleteColumn"
                )
            {
                theme::red()
            } else if active {
                theme::accent().readable(theme::tint(), 4.5)
            } else {
                theme::ink()
            };
            let glyph = Rect::new(row.x + 9., row.y + 6.5, 17., 17.);
            if matches!(item.icon, "cut" | "paste" | "select-all") {
                editing_symbol(ui, glyph, item.icon, ink);
            } else {
                ui.icon(glyph, item.icon, ink);
            }
            let x = glyph.right() + 10.;
            let mut right = row.right() - 10.;
            if !item.children.is_empty() {
                right -= 14.;
                ui.icon(Rect::new(right, row.y + 8., 14., 14.), "chevron-right", ink);
            } else if !item.shortcut.is_empty() && row.w >= 178. {
                let width = ui.width(item.shortcut, 12.) + 1.;
                right -= width;
                let hint = if !item.enabled() || active {
                    ink
                } else {
                    theme::muted()
                };
                ui.right(
                    Rect::new(right, row.y, width, row.h),
                    item.shortcut,
                    12.,
                    hint,
                );
            }
            ui.label(
                Rect::new(x, row.y, right - x - 4., row.h),
                item.label,
                13.5,
                ink,
            );
        }
        if self.max_scroll > 0. {
            let h = (rect.h - 2. * PAD).max(0.);
            let thumb = h * h / (h + self.max_scroll);
            let y = (h - thumb) * self.offset / self.max_scroll;
            ui.fill(
                Rect::new(rect.right() - 5., rect.y + PAD + y, 2.5, thumb),
                theme::muted().alpha(0.44),
                1.25,
            );
        }
    }
}

/// 菜单专用的细线符号，避免使用系统字体中的剪刀等彩色表情。
fn editing_symbol(ui: &mut Ui, r: Rect, name: &str, ink: Color) {
    let mut p = Path::new();
    let x = |a: f32| r.x + a;
    let y = |b: f32| r.y + b;
    match name {
        "cut" => {
            p.rounded_rect(Rect::new(x(1.5), y(1.5), 4.7, 4.7), 2.35);
            p.rounded_rect(Rect::new(x(1.5), y(10.8), 4.7, 4.7), 2.35);
            p.move_to(x(5.5), y(5.5));
            p.line_to(x(15.), y(14.6));
            p.move_to(x(5.5), y(11.5));
            p.line_to(x(15.), y(2.4));
        }
        "paste" => {
            p.rounded_rect(Rect::new(x(6.), y(1.), 5., 3.4), 1.2);
            p.move_to(x(6.), y(2.6));
            p.line_to(x(3.9), y(2.6));
            p.quad_to(x(2.8), y(2.6), x(2.8), y(4.));
            p.line_to(x(2.8), y(14.));
            p.quad_to(x(2.8), y(15.4), x(4.2), y(15.4));
            p.line_to(x(12.8), y(15.4));
            p.quad_to(x(14.2), y(15.4), x(14.2), y(14.));
            p.line_to(x(14.2), y(4.));
            p.quad_to(x(14.2), y(2.6), x(12.8), y(2.6));
            p.line_to(x(11.), y(2.6));
            for n in [8., 11.] {
                p.move_to(x(5.8), y(n));
                p.line_to(x(11.2), y(n));
            }
        }
        _ => {
            for (a, b) in [(1.6, 1.6), (1.6, 15.4), (15.4, 1.6), (15.4, 15.4)] {
                let dx = if a < 8. { 3.2 } else { -3.2 };
                let dy = if b < 8. { 3.2 } else { -3.2 };
                p.move_to(x(a + dx), y(b));
                p.line_to(x(a), y(b));
                p.line_to(x(a), y(b + dy));
            }
            p.rounded_rect(Rect::new(x(5.), y(5.), 7., 7.), 1.2);
        }
    }
    ui.f.stroke_path(
        &p,
        StrokeStyle::new(1.3)
            .cap(LineCap::Round)
            .join(LineJoin::Round),
        ink,
        r,
    );
}
