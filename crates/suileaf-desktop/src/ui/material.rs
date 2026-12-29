//! 原生材质不可用的窗口和离屏图共用这一组高光、圆角及阴影。
//! 只进行矢量合成，不复制包含笔记正文的底图。
use super::*;
use plinth_render::{ColorStop, Corners, GradientShape};

impl Ui<'_, '_> {
    fn gradient(&mut self, r: Rect, radius: f32, from: Color, to: Color) {
        self.f.fill_gradient(
            r,
            Corners::all(radius),
            GradientShape::Linear(170.),
            &[ColorStop::new(from, 0.), ColorStop::new(to, 1.)],
            r,
        );
    }

    /// 外侧暗边与内侧高光分开画，避免光晕盖住内部文字。
    pub fn glass(&mut self, r: Rect, radius: f32) {
        if r.w < 2. || r.h < 2. {
            return;
        }
        let radius = radius.min(r.h * 0.5).min(r.w * 0.5);
        let wide = r.h > 64.;
        let shade = crate::theme::pair(0x19313d, 0x000813);
        self.f.shadow(
            r,
            radius,
            if wide { 19. } else { 9. },
            if wide { 5. } else { 2. },
            shade.alpha(0.054),
            None,
        );
        self.f.shadow(r, radius, 3., 0.8, shade.alpha(0.048), None);
        if self.surface.reduced_transparency {
            self.fill(r, crate::theme::card(), radius);
        } else {
            self.gradient(
                r,
                radius,
                crate::theme::card().alpha(0.96),
                crate::theme::pair(0xf9fbfe, 0x162a42).alpha(0.86),
            );
            self.border(
                r.inset(1., 1.),
                WHITE.alpha(if crate::theme::dark() { 0.06 } else { 0.79 }),
                (radius - 1.).max(0.),
            );
        }
        let rim = if self.surface.increased_contrast {
            crate::theme::muted()
        } else {
            crate::theme::ink().alpha(0.09)
        };
        self.border(r, rim, radius);
    }

    pub(super) fn control_face(&mut self, r: Rect, primary: bool) {
        let radius = r.h.min(r.w) / 2.;
        let hover = self.hover(r);
        if primary {
            self.f
                .shadow(r, radius, 8., 2., crate::theme::accent().alpha(0.15), None);
            self.gradient(
                r,
                radius,
                crate::theme::accent(),
                crate::theme::accent().mix(Color::hex(0x00132b), 0.82),
            );
            if hover {
                let level = self.surface.hover_level();
                self.fill(r, crate::theme::ink().alpha(0.14 * level), radius);
            }
            self.border(r, crate::theme::accent().alpha(0.25), radius);
            self.border(r.inset(1., 1.), WHITE.alpha(0.16), (radius - 1.).max(0.));
        } else {
            self.glass(r, radius);
            if hover {
                let level = self.surface.hover_level();
                self.fill(
                    r.inset(1., 1.),
                    crate::theme::accent().alpha(0.08 * level),
                    radius - 1.,
                );
            }
        }
    }

    pub fn pill(&mut self, r: Rect, id: &str, label: &str, active: bool) {
        self.hit(r, id);
        if active {
            self.fill(r, crate::theme::tint(), r.h / 2.);
            if self.surface.increased_contrast {
                self.border(r, crate::theme::accent(), r.h / 2.);
            }
        } else if self.hover(r) {
            let level = self.surface.hover_level();
            self.fill(r, crate::theme::ink().alpha(level * 0.065), r.h / 2.);
        }
        self.center(
            r,
            label,
            13.,
            if active {
                crate::theme::accent()
            } else {
                crate::theme::ink()
            },
        );
    }

    pub fn icon(&mut self, r: Rect, name: &str, color: Color) {
        crate::icons::draw(self.f, r, name, color);
    }

    pub fn icon_button(&mut self, r: Rect, id: &str, name: &str, tooltip: &str) {
        self.hit(r, id);
        let active = self.hover(r);
        if active {
            let level = self.surface.hover_level();
            self.fill(
                r,
                crate::theme::ink().alpha(0.075 * level),
                r.h.min(r.w) * 0.5,
            );
            if !tooltip.is_empty() {
                self.surface.tooltip = Some((r, tooltip.into()));
            }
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
                crate::theme::accent()
            } else {
                crate::theme::ink()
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
