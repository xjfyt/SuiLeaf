//! 原生材质不可用的窗口和离屏图共用这一组高光、圆角及阴影。
//! 只进行矢量合成，不复制包含笔记正文的底图。
use super::*;
use crate::theme;
use plinth_render::{ColorStop, GradientShape};

/// 主按钮始终用白色文字。白色反光集中在外圈，字下的着色保证对比度。
fn button_ink(accent: Color, contrast: bool) -> Color {
    accent.readable(WHITE, if contrast { 7. } else { 4.5 })
}

impl Ui<'_, '_> {
    /// 只在轮廓上加亮，避免半透明白色遮盖内容。上沿迎光，底沿保留轻微冷色反光。
    fn glint(&mut self, r: Rect, radius: f32, strength: f32) {
        if r.w < 6. || r.h < 6. || strength <= 0. {
            return;
        }
        let inner = r.inset(1.25, 1.25);
        let curve = (radius - 1.25).max(0.);
        let depth = (radius * 0.68).clamp(1., r.h * 0.42);
        let top = Rect::new(r.x, r.y, r.w, depth);
        let bottom = Rect::new(r.x, r.bottom() - depth, r.w, depth);
        self.f.stroke_rounded(
            inner,
            curve,
            StrokeStyle::new(1.1),
            WHITE.alpha(strength),
            top,
        );
        self.f.stroke_rounded(
            inner,
            curve,
            StrokeStyle::new(0.9),
            Color::hex(0xd8f0ff).alpha(0.54 * strength),
            bottom,
        );
    }

    /// 大面板保留稳定的阅读底色，工具条与按钮透出更多环境色。
    pub fn glass(&mut self, r: Rect, radius: f32) {
        if r.w < 2. || r.h < 2. {
            return;
        }
        let radius = radius.max(0.).min(r.h * 0.5).min(r.w * 0.5);
        let card = theme::card();
        if self.surface.reduced_transparency || self.surface.increased_contrast {
            self.fill(r, card, radius);
            self.border(r, theme::muted(), radius);
            return;
        }
        let panel = r.h > 64.;
        let dark = theme::dark();
        let shadow = theme::pair(0x173d69, 0x00040c);
        self.f.shadow(
            r,
            radius,
            if panel { 19. } else { 9. },
            if panel { 5. } else { 2. },
            shadow.alpha(if dark { 0.19 } else { 0.066 }),
            None,
        );
        self.f.shadow(
            r,
            radius,
            3.,
            0.9,
            shadow.alpha(if dark { 0.18 } else { 0.048 }),
            None,
        );
        let clear = if panel { 0.94 } else { 0.60 };
        let edge = theme::pair(0xedf5ff, 0x1b3552);
        self.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(if panel { 166. } else { 177. }),
            &[
                ColorStop::new(theme::pair(0xffffff, 0x254261).alpha(0.89), 0.),
                ColorStop::new(card.alpha(0.92), 0.21),
                ColorStop::new(card.alpha(clear), 0.62),
                ColorStop::new(
                    edge.mix(card, if panel { 0.27 } else { 0.75 }).alpha(0.82),
                    1.,
                ),
            ],
            r,
        );
        self.glint(r, radius, if dark { 0.16 } else { 0.98 });
        self.border(
            r,
            theme::ink().alpha(if dark { 0.18 } else { 0.11 }),
            radius,
        );
    }

    /// 指针经过时由环境色过渡到当前强调色。减少透明度时使用不透明底色。
    fn hover_glass(&mut self, r: Rect) {
        if r.w <= 2. || r.h <= 2. {
            return;
        }
        let radius = r.h.min(r.w) * 0.5;
        if self.surface.reduced_transparency || self.surface.increased_contrast {
            self.fill(r, theme::tint(), radius);
            self.border(r, theme::accent(), radius);
            return;
        }
        let t = self.surface.hover_level();
        let accent = theme::accent();
        self.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(159.),
            &[
                ColorStop::new(accent.alpha(t * 0.055), 0.),
                ColorStop::new(accent.alpha(t * 0.115), 0.65),
                ColorStop::new(accent.alpha(t * 0.18), 1.),
            ],
            r,
        );
        self.border(r, accent.alpha(0.16 * t), radius);
        self.glint(r, radius, t * if theme::dark() { 0.14 } else { 0.8 });
    }

    pub(super) fn control_face(&mut self, r: Rect, primary: bool) {
        let radius = r.h.min(r.w) / 2.;
        let hover = self.hover(r);
        if !primary {
            self.glass(r, radius);
            if hover {
                self.hover_glass(r.inset(1., 1.));
            }
            return;
        }
        let accent = theme::accent();
        let ink = button_ink(accent, self.surface.increased_contrast);
        let shadow = Color::hex(0x00132b);
        if self.surface.reduced_transparency || self.surface.increased_contrast {
            self.fill(r, if hover { ink.mix(shadow, 0.81) } else { ink }, radius);
            self.border(r, theme::ink(), radius);
            return;
        }
        let t = if hover {
            self.surface.hover_level()
        } else {
            0.
        };
        self.f
            .shadow(r, radius, 9., 2., accent.alpha(0.19 + t * 0.09), None);
        self.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(178.),
            &[
                ColorStop::new(ink.mix(WHITE, 0.76), 0.),
                ColorStop::new(ink, 0.15),
                ColorStop::new(ink.mix(shadow, 0.86 + t * 0.12), 0.77),
                ColorStop::new(ink, 1.),
            ],
            r,
        );
        self.glint(r, radius, 0.42 + t * 0.18);
        self.border(r, shadow.alpha(0.12), radius);
    }

    pub fn pill(&mut self, r: Rect, id: &str, label: &str, active: bool) {
        self.hit(r, id);
        let hover = self.hover(r);
        let r = self.press_transform(r);
        let color = if active {
            self.glass_selection(r, theme::accent());
            theme::accent().readable(theme::tint(), 4.5)
        } else {
            if hover {
                self.hover_glass(r);
            }
            theme::ink()
        };
        self.center(r, label, 13., color);
    }

    pub fn icon(&mut self, r: Rect, name: &str, color: Color) {
        crate::icons::draw(self.f, r, name, color);
    }

    pub fn icon_button(&mut self, r: Rect, id: &str, name: &str, tooltip: &str) {
        self.hit(r, id);
        let active = self.hover(r);
        if active && !tooltip.is_empty() {
            self.surface.tooltip = Some((r, tooltip.into()));
        }
        let r = self.press_transform(r);
        if active {
            self.hover_glass(r);
        }
        let size = (r.w.min(r.h) * 0.57).clamp(12., 20.);
        let icon = Rect::new(
            r.x + (r.w - size) * 0.5,
            r.y + (r.h - size) * 0.5,
            size,
            size,
        );
        self.icon(
            icon,
            name,
            if active {
                theme::accent().readable(theme::tint(), 3.)
            } else {
                theme::ink()
            },
        );
    }

    /// 指针停留后才显示说明，并保证辅助文字不遮住当前命中目标。
    pub fn explain_hover(&mut self, area: Rect) {
        let Some((button, text)) = self.surface.tooltip.take() else {
            return;
        };
        let Some(start) = self.surface.hover_since else {
            return;
        };
        let deadline = start + Duration::from_millis(460);
        if Instant::now() < deadline {
            self.surface.schedule(deadline);
            return;
        }
        let width = (self.width(&text, 12.) + 22.).min((area.w - 16.).max(1.));
        let x = (button.x + button.w * 0.5 - width * 0.5).clamp(8., (area.w - width - 8.).max(8.));
        let y = if button.bottom() + 46. > area.h {
            button.y - 36.
        } else {
            button.bottom() + 8.
        };
        let tip = Rect::new(x, y, width, 28.);
        self.f
            .shadow(tip, 9., 9., 2., crate::theme::ink().alpha(0.16), None);
        self.fill(tip, Color::hex(0x18304a), 9.);
        self.center(tip, &text, 12., WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_primary_tint_keeps_white_button_titles_readable() {
        for dark in [true, false] {
            for name in ["blue", "teal", "rose", "violet"] {
                let color = theme::accent_sample(name, dark);
                assert!(button_ink(color, false).contrast(WHITE) >= 4.5);
                assert!(button_ink(color, true).contrast(WHITE) >= 7.);
            }
        }
    }
}
