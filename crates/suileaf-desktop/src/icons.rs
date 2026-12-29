//! 全部图标以 24 点方格绘制，不依赖操作系统字体。每个图标分别合并同色的
//! 填充与轮廓，重复绘制复用当前线程的矢量缓冲，细线交叉处不叠加透明度。
mod protection;
mod writing;

use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_4, TAU};

use plinth_render::{Color, FillRule, Frame, LineCap, LineJoin, Path, Rect, StrokeStyle};

thread_local! {
    static PATHS: RefCell<(Path, Path)> = const { RefCell::new((Path::new(), Path::new())) };
}

#[derive(Clone, Copy)]
enum Op {
    M(f32, f32),
    L(f32, f32),
    Q(f32, f32, f32, f32),
    C(f32, f32, f32, f32, f32, f32),
    Z,
}

use Op::*;

struct Glyph<'a, 'b> {
    stroke: &'a mut Path,
    solid: &'b mut Path,
    rect: Rect,
}

impl Glyph<'_, '_> {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.rect.w / 24.;
        (self.rect.x + x * s, self.rect.y + y * s)
    }

    fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32) {
        self.path(&[M(x, y), L(x2, y2)]);
    }

    fn poly(&mut self, points: &[(f32, f32)]) {
        for (i, &(x, y)) in points.iter().enumerate() {
            let (x, y) = self.point(x, y);
            if i == 0 {
                self.stroke.move_to(x, y);
            } else {
                self.stroke.line_to(x, y);
            }
        }
    }

    fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let (x, y) = self.point(x, y);
        let s = self.rect.w / 24.;
        self.stroke
            .rounded_rect(Rect::new(x, y, w * s, h * s), r * s);
    }

    fn circle(&mut self, x: f32, y: f32, r: f32) {
        self.rounded(x - r, y - r, 2. * r, 2. * r, r);
    }

    fn dot(&mut self, x: f32, y: f32, r: f32) {
        let (x, y) = self.point(x - r, y - r);
        let r = r * self.rect.w / 24.;
        self.solid.rounded_rect(Rect::new(x, y, 2. * r, 2. * r), r);
    }

    fn append(rect: Rect, path: &mut Path, ops: &[Op]) {
        let s = rect.w / 24.;
        let x = |i: f32| rect.x + i * s;
        let y = |i: f32| rect.y + i * s;
        for &op in ops {
            match op {
                M(a, b) => path.move_to(x(a), y(b)),
                L(a, b) => path.line_to(x(a), y(b)),
                Q(a, b, c, d) => path.quad_to(x(a), y(b), x(c), y(d)),
                C(a, b, c, d, e, f) => path.cubic_to(x(a), y(b), x(c), y(d), x(e), y(f)),
                Z => path.close(),
            };
        }
    }

    fn path(&mut self, ops: &[Op]) {
        Self::append(self.rect, self.stroke, ops);
    }

    fn fill(&mut self, ops: &[Op]) {
        Self::append(self.rect, self.solid, ops);
    }
}

/// 在目标范围中央等比绘制，未知名称显示问号，零尺寸不产生画面。
pub fn draw(f: &mut Frame<'_>, r: Rect, name: &str, color: Color) {
    let side = r.w.min(r.h);
    if side <= 0. || !side.is_finite() {
        return;
    }
    let rect = Rect::new(
        r.x + (r.w - side) * 0.5,
        r.y + (r.h - side) * 0.5,
        side,
        side,
    );
    let style = StrokeStyle::new((1.78 * side / 24.).max(1. / f.scale()))
        .cap(LineCap::Round)
        .join(LineJoin::Round);
    PATHS.with_borrow_mut(|(stroke, solid)| {
        stroke.clear();
        solid.clear();
        let mut g = Glyph {
            stroke,
            solid,
            rect,
        };
        if !symbol(&mut g, name) {
            g.circle(12., 12., 9.4);
            g.path(&[
                M(9., 9.),
                C(9.2, 5.7, 15.4, 5.6, 15., 9.3),
                C(14.8, 11.3, 12., 11.2, 12., 13.6),
            ]);
            g.dot(12., 17., 1.1);
        }
        if !g.stroke.is_empty() {
            f.stroke_path(g.stroke, style, color, rect);
        }
        if !g.solid.is_empty() {
            f.fill_path(g.solid, FillRule::NonZero, color, rect);
        }
    });
}

// 圆角齿廓的间距和描边宽度在小尺寸下仍需可见。
fn gear(g: &mut Glyph<'_, '_>) {
    let point = |a: f32, radius: f32| {
        let (dy, dx) = a.sin_cos();
        (12. + dx * radius, 12. + dy * radius)
    };
    let (x, y) = point(-FRAC_PI_4 / 2., 7.9);
    g.path(&[M(x, y)]);
    for i in 0..8 {
        let angle = i as f32 * FRAC_PI_4;
        let (x1, y1) = point(angle - 0.21, 7.9);
        let (x2, y2) = point(angle - 0.18, 9.35);
        let (x3, y3) = point(angle - 0.16, 10.);
        let (x4, y4) = point(angle - 0.09, 10.);
        let (x5, y5) = point(angle + 0.09, 10.);
        let (x6, y6) = point(angle + 0.16, 10.);
        let (x7, y7) = point(angle + 0.18, 9.35);
        let (x8, y8) = point(angle + 0.21, 7.9);
        let (x9, y9) = point(angle + FRAC_PI_4 / 2., 7.9);
        g.path(&[
            Q(x1, y1, x2, y2),
            Q(x3, y3, x4, y4),
            L(x5, y5),
            Q(x6, y6, x7, y7),
            Q(x8, y8, x9, y9),
        ]);
    }
    g.path(&[Z]);
    g.circle(12., 12., 3.25);
}

fn symbol(g: &mut Glyph<'_, '_>, name: &str) -> bool {
    match name {
        "today" | "sun" => {
            g.circle(12., 12., 4.9);
            for i in 0..8 {
                let (dy, dx) = (i as f32 * TAU / 8.).sin_cos();
                g.line(
                    12. + dx * 8.1,
                    12. + dy * 8.1,
                    12. + dx * 10.15,
                    12. + dy * 10.15,
                );
            }
        }
        "moon" => {
            g.path(&[
                M(10.8, 2.65),
                C(6.6, 3.1, 2.9, 6.95, 2.9, 11.9),
                C(2.9, 17.1, 7.1, 21.2, 12.25, 21.2),
                C(16.6, 21.2, 20.2, 18.55, 21.35, 14.65),
                C(14.35, 17.8, 7.15, 9.9, 10.8, 2.65),
                Z,
            ]);
        }
        "appearance" | "palette" => {
            g.path(&[
                M(12., 2.6),
                C(6.35, 2.6, 2.4, 6.8, 2.4, 12.1),
                C(2.4, 17.5, 6.8, 21.35, 12.05, 21.35),
                C(14.9, 21.35, 15., 19.45, 13.8, 18.05),
                C(12.5, 16.4, 13.35, 15.05, 15.6, 15.05),
                L(17.2, 15.05),
                Q(21.6, 15.05, 21.6, 11.05),
                C(21.6, 6.5, 17.3, 2.6, 12., 2.6),
                Z,
            ]);
            for (x, y) in [(7., 14.4), (7.65, 9.3), (12., 6.8), (16.6, 9.1)] {
                g.dot(x, y, 1.35);
            }
        }
        "sidebar" => {
            g.rounded(2.3, 3.75, 19.4, 16.5, 3.4);
            g.line(9.6, 4., 9.6, 20.);
            g.line(5.15, 8., 6.95, 8.);
            g.line(5.15, 11.5, 6.95, 11.5);
        }
        "clock" => {
            g.circle(12., 12., 9.45);
            g.poly(&[(12., 6.45), (12., 12.), (15.9, 14.65)]);
        }
        "chevron-double" => {
            g.poly(&[(6.3, 9.), (12., 3.3), (17.7, 9.)]);
            g.poly(&[(6.3, 15.), (12., 20.7), (17.7, 15.)]);
        }
        "calendar" => {
            g.rounded(2.8, 4.9, 18.4, 16.3, 3.5);
            g.line(7.3, 2.4, 7.3, 7.);
            g.line(16.7, 2.4, 16.7, 7.);
            g.line(3.1, 9.5, 20.9, 9.5);
            for x in [7.7, 12., 16.3] {
                g.dot(x, 13.4, 1.05);
            }
            g.dot(7.7, 17.1, 1.05);
            g.dot(12., 17.1, 1.05);
        }
        "info" => {
            g.circle(12., 12., 9.35);
            g.dot(11.8, 7.6, 1.16);
            g.poly(&[(10.6, 11.1), (12., 11.1), (12., 16.4)]);
            g.line(10.3, 16.4, 13.7, 16.4);
        }
        "history" => {
            g.poly(&[(2.9, 3.8), (2.9, 8.7), (7.7, 8.7)]);
            g.path(&[
                M(3.1, 8.4),
                C(4.5, 5., 7.8, 2.75, 11.9, 2.75),
                C(17.3, 2.75, 21.4, 6.85, 21.4, 12.),
                C(21.4, 17.2, 17.4, 21.25, 12., 21.25),
                C(7.7, 21.25, 4.1, 18.6, 3., 14.6),
            ]);
            g.poly(&[(12., 7.1), (12., 12.), (15.4, 14.5)]);
        }
        "more" => {
            for x in [4.8, 12., 19.2] {
                g.dot(x, 12., 1.65);
            }
        }
        "trash" => {
            g.line(3., 5.8, 21., 5.8);
            g.path(&[
                M(8.3, 5.7),
                Q(8.3, 2.5, 10.35, 2.5),
                L(13.65, 2.5),
                Q(15.7, 2.5, 15.7, 5.7),
            ]);
            g.path(&[
                M(5.25, 6.),
                L(6.2, 18.8),
                Q(6.4, 21.45, 8.9, 21.45),
                L(15.1, 21.45),
                Q(17.6, 21.45, 17.8, 18.8),
                L(18.75, 6.),
            ]);
            g.line(9.6, 9.5, 9.95, 17.75);
            g.line(14.4, 9.5, 14.05, 17.75);
        }
        "table" => {
            g.rounded(2.35, 3.6, 19.3, 16.8, 3.05);
            g.line(2.5, 9., 21.5, 9.);
            g.line(2.5, 14.6, 21.5, 14.6);
            g.line(9., 9., 9., 20.);
        }
        "search" => {
            g.circle(10.35, 10.35, 7.35);
            g.line(15.75, 15.75, 21.25, 21.25);
        }
        "close" | "x" => {
            g.line(5.25, 5.25, 18.75, 18.75);
            g.line(5.25, 18.75, 18.75, 5.25);
        }
        "plus" => {
            g.line(3.85, 12., 20.15, 12.);
            g.line(12., 3.85, 12., 20.15);
        }
        "sliders" => {
            for (y, x) in [(7., 8.), (17., 16.)] {
                g.line(2.5, y, x - 2.6, y);
                g.line(x + 2.6, y, 21.5, y);
                g.circle(x, y, 2.6);
            }
        }
        "filter" => {
            g.line(2.8, 5.7, 21.2, 5.7);
            g.line(6.2, 12., 17.8, 12.);
            g.line(9.5, 18.3, 14.5, 18.3);
        }
        "columns" => {
            g.rounded(2.4, 3.9, 19.2, 16.2, 3.);
            for x in [8.8, 15.2] {
                g.line(x, 4.1, x, 20.);
            }
        }
        "refresh" => {
            g.poly(&[(21., 3.2), (21., 8.8), (15.4, 8.8)]);
            g.path(&[
                M(20.65, 8.5),
                C(19.2, 5.15, 15.95, 2.8, 12.1, 2.8),
                C(6.9, 2.8, 2.9, 6.85, 2.9, 12.),
                C(2.9, 17.15, 6.9, 21.2, 12.1, 21.2),
                C(16.2, 21.2, 19.75, 18.55, 20.95, 14.6),
            ]);
        }
        "chevron-left" => g.poly(&[(15.5, 5.), (8.5, 12.), (15.5, 19.)]),
        "chevron-right" => g.poly(&[(8.5, 5.), (15.5, 12.), (8.5, 19.)]),
        "chevron-up" => g.poly(&[(5., 15.5), (12., 8.5), (19., 15.5)]),
        "chevron-down" => g.poly(&[(5., 8.5), (12., 15.5), (19., 8.5)]),
        "arrow-left" | "back" => {
            g.line(3.5, 12., 20.5, 12.);
            g.poly(&[(10.8, 4.7), (3.5, 12.), (10.8, 19.3)]);
        }
        "arrow-right" => {
            g.line(3.5, 12., 20.5, 12.);
            g.poly(&[(13.2, 4.7), (20.5, 12.), (13.2, 19.3)]);
        }
        "arrow-up-right" => {
            g.line(5., 19., 19., 5.);
            g.poly(&[(7.6, 5.), (19., 5.), (19., 16.4)]);
        }
        "arrow-down-left" => {
            g.line(19., 5., 5., 19.);
            g.poly(&[(5., 7.6), (5., 19.), (16.4, 19.)]);
        }
        "scale" => {
            g.line(12., 3., 12., 20.9);
            g.line(7.4, 20.9, 16.6, 20.9);
            g.line(3.25, 6.55, 20.75, 6.55);
            for x in [5.6, 18.4] {
                g.path(&[
                    M(x, 6.6),
                    L(x - 3.7, 14.4),
                    C(x - 2.3, 17.9, x + 2.3, 17.9, x + 3.7, 14.4),
                    Z,
                ]);
                g.line(x - 3.6, 14.4, x + 3.6, 14.4);
            }
        }
        "settings" => gear(g),
        "upload" | "export" | "download" | "import" => {
            g.path(&[
                M(3.4, 14.),
                L(3.4, 18.2),
                Q(3.4, 21., 6.1, 21.),
                L(17.9, 21.),
                Q(20.6, 21., 20.6, 18.2),
                L(20.6, 14.),
            ]);
            g.line(12., 2.9, 12., 15.9);
            if matches!(name, "upload" | "export") {
                g.poly(&[(6.8, 8.1), (12., 2.9), (17.2, 8.1)]);
            } else {
                g.poly(&[(6.8, 10.7), (12., 15.9), (17.2, 10.7)]);
            }
        }
        "wallet" => {
            g.path(&[
                M(18.5, 7.6),
                L(18.5, 4.8),
                Q(18.5, 2., 15.9, 2.8),
                L(5.45, 5.25),
                C(2.25, 5.95, 2.4, 8.3, 2.4, 9.95),
                L(2.4, 17.25),
                Q(2.4, 20.9, 6., 20.9),
                L(18.2, 20.9),
                Q(21.6, 20.9, 21.6, 17.55),
                L(21.6, 11.1),
                Q(21.6, 7.6, 18.2, 7.6),
                L(3.35, 7.6),
            ]);
            g.dot(17.55, 14.25, 1.35);
        }
        "sort" => {
            g.line(7., 3.5, 7., 20.5);
            g.poly(&[(2.65, 7.85), (7., 3.5), (11.35, 7.85)]);
            g.line(17., 3.5, 17., 20.5);
            g.poly(&[(12.65, 16.15), (17., 20.5), (21.35, 16.15)]);
        }
        _ => return writing::draw(g, name) || protection::draw(g, name),
    }
    true
}

#[cfg(test)]
mod tests;
