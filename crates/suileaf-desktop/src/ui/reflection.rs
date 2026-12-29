//! 玻璃层的明暗由同一次交互的进度驱动。抽样局限于当前帧的小型固定按钮。
//! 页面过渡只改变本页的底色与亮度，不保留旧文档、口令、图标搜索词或截图。
use super::motion::Light;
use super::*;
use crate::theme;
use plinth_render::{ColorStop, GradientShape};

impl Ui<'_, '_> {
    pub(crate) fn glass_selection(&mut self, rect: Rect, accent: Color) {
        if rect.w < 4. || rect.h < 4. {
            return;
        }
        let r = self.press_transform(rect);
        let radius = r.w.min(r.h) * 0.5;
        if self.surface.reduced_transparency || self.surface.increased_contrast {
            self.fill(r, theme::tint(), radius);
            self.border(r, accent, radius);
            return;
        }
        let dark = theme::dark();
        self.f.shadow(
            r,
            radius,
            5.,
            1.25,
            accent.alpha(if dark { 0.12 } else { 0.085 }),
            None,
        );
        let edge = if dark { 0.39 } else { 0.21 };
        self.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(169.),
            &[
                ColorStop::new(accent.alpha(edge), 0.),
                ColorStop::new(accent.alpha(if dark { 0.20 } else { 0.075 }), 0.4),
                ColorStop::new(accent.alpha(if dark { 0.25 } else { 0.10 }), 0.82),
                ColorStop::new(accent.alpha(edge), 1.),
            ],
            r,
        );
        self.border(r, accent.alpha(if dark { 0.42 } else { 0.19 }), radius);
        self.border(
            r.inset(1., 1.),
            WHITE.alpha(if dark { 0.12 } else { 0.56 }),
            radius - 1.,
        );
        self.f.stroke_rounded(
            r.inset(1.25, 1.25),
            radius - 1.25,
            StrokeStyle::new(1.15),
            WHITE.alpha(if dark { 0.29 } else { 0.94 }),
            Rect::new(r.x, r.y, r.w, radius * 0.65),
        );
    }

    fn illuminate(&mut self, light: Light) {
        let r = light.rect;
        let t = light.strength;
        let radius = (r.h.min(r.w) * 0.5).min(24.);
        let accent = theme::accent();
        let accessible = self.surface.reduced_transparency || self.surface.increased_contrast;
        if accessible || light.field || r.h > 74. {
            self.border(
                r,
                if accessible {
                    accent
                } else {
                    accent.alpha(0.78 * t)
                },
                radius,
            );
            return;
        }
        // 定位在实际按下的位置。只采样命中范围内本次完整绘制的帧，离开此作用域即释放。
        // 原生侧栏含透明通道，交由系统合成，重复采样会把侧栏压成不透明。
        let damage = self.f.damage_rect();
        if light.lens
            && r.w <= 230.
            && (26.0..=54.).contains(&r.h)
            && !(self.surface.native_sidebar && r.x < crate::navigation::SIDEBAR)
            && damage.x <= r.x
            && damage.y <= r.y
            && damage.right() >= r.right()
            && damage.bottom() >= r.bottom()
        {
            // 凸起的外缘折射更强，中心保留至少 22 个逻辑像素，避免汉字随按压出现重影。
            let source = self.f.snapshot(r);
            let rim = ((r.h - 22.) * 0.5).clamp(0., 6.);
            for top in [r.y, r.bottom() - rim] {
                self.f.blend_snapshot_transformed(
                    &source,
                    light.point,
                    (0., 0.),
                    1. + 0.045 * t,
                    radius,
                    0.82 * t,
                    Rect::new(r.x, top, r.w, rim),
                );
            }
        }
        let hotspot = ((light.point.0 - r.x) / r.w).clamp(0., 1.);
        let at = (0.26 + 0.48 * hotspot + (light.travel - 0.42) * 0.45).clamp(0.15, 0.85);
        let white = if theme::dark() { 0.17 } else { 0.24 };
        self.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(116.),
            &[
                ColorStop::new(accent.alpha(0.19 * t), 0.),
                ColorStop::new(accent.alpha(0.11 * t), at - 0.14),
                ColorStop::new(WHITE.alpha(white * t), at),
                ColorStop::new(accent.alpha(0.11 * t), at + 0.14),
                ColorStop::new(accent.alpha(0.22 * t), 1.),
            ],
            r,
        );
        self.border(r, accent.alpha(0.48 * t), radius);
        self.border(r.inset(1., 1.), WHITE.alpha(0.4 * t), radius - 1.);
        let shine = r.w * 0.48;
        for (x, y) in [(at, r.y), (1. - at, r.y + r.h * 0.65)] {
            self.f.stroke_rounded(
                r.inset(1., 1.),
                radius - 1.,
                StrokeStyle::new(1.2),
                WHITE.alpha(0.95 * t),
                Rect::new(r.x + x * r.w - shine * 0.5, y, shine, r.h * 0.35),
            );
        }
    }

    pub fn finish_feedback(&mut self, area: Rect, tree: bool) {
        let fade = self.surface.page_alpha(tree);
        if fade > 0. && !self.surface.reduced_transparency && !self.surface.increased_contrast {
            let left = crate::navigation::SIDEBAR;
            let body = Rect::new(area.x + left, area.y, (area.w - left).max(0.), area.h);
            self.fill(body, theme::bg().alpha(0.26 * fade), 0.);
        }
        if let Some(light) = self.surface.light(false) {
            self.illuminate(light);
        }
    }

    /// 只为当前弹层描绘短暂的高光，避免缓存包含笔记内容的底页截图。
    pub fn sheet_feedback(&mut self, bounds: Rect, radius: f32) {
        if self.surface.reduced_transparency || self.surface.increased_contrast {
            return;
        }
        let fade = self.surface.popover_alpha();
        if fade > 0. {
            let outline = bounds.inset(-3. * fade, -3. * fade);
            self.border(
                outline,
                theme::accent().alpha(0.22 * fade),
                radius + 3. * fade,
            );
            self.fill(bounds, theme::card().alpha(fade * 0.32), radius);
        }
    }

    pub fn popover_feedback(&mut self) {
        let fade = self.surface.popover_alpha();
        if fade > 0.
            && !self.surface.reduced_transparency
            && !self.surface.increased_contrast
            && let Some(r) = self.surface.hits.rect_of(&"emoji.panel".to_owned())
        {
            self.fill(r, theme::card().alpha(fade * 0.36), 20.);
            let rim = r.inset(-2. * fade, -2. * fade);
            self.border(rim, theme::accent().alpha(0.26 * fade), 20. + 2. * fade);
        }
        if let Some(light) = self.surface.light(true) {
            self.illuminate(light);
        }
    }
}
