//! 设置在独立的浮层内绘制。底层正文可能含私密文字，使用稳定的阅读底色，
//! 只在边缘和导航区叠加玻璃高光，避免在密码表单后透出正文。
use super::{Tab, modal_rect};
use crate::theme;
use crate::ui::*;
use plinth_render::{ColorStop, GradientShape};

const TOP: f32 = 60.;
const EDGE: f32 = 7.;
const BODY_WIDTH: f32 = 588.;

struct Layout {
    frame: Rect,
    rail: Rect,
    body: Rect,
}

impl Layout {
    fn new(area: Rect) -> Self {
        let frame = modal_rect(area);
        let limit = frame.w - BODY_WIDTH - EDGE - 20.;
        let width = (frame.w * 0.21).floor().min(limit).max(60.);
        let rail = Rect::new(
            frame.x + EDGE,
            frame.y + EDGE,
            width,
            (frame.h - 2. * EDGE).max(1.),
        );
        let remaining = frame.right() - rail.right();
        let pad = ((remaining - BODY_WIDTH) / 2.).floor().clamp(10., 25.);
        let body = Rect::new(
            rail.right() + pad,
            frame.y + TOP,
            (remaining - 2. * pad).max(1.),
            (frame.h - TOP - 20.).max(1.),
        );
        Self { frame, rail, body }
    }
}

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, current: Tab) -> Rect {
    let Layout { frame, rail, body } = Layout::new(area);
    // 命中表从上层倒序查找。设置外侧的单击只负责关闭，不向下传给笔记。
    // 恢复流程没有可返回的文档，只有明确点击返回或按 Escape 才离开。
    if !current.bootstrap() {
        ui.hit(area, "prefs.close");
    }
    ui.hit(frame, "prefs.surface");
    backdrop(ui, frame, rail);
    heading(ui, rail, current.bootstrap());
    navigation(ui, rail, current);
    ui.bold(
        Rect::new(body.x + 4., frame.y + 14., body.w - 8., 36.),
        current.tabs()[current.index()].2,
        21.,
        theme::ink(),
    );
    body
}

fn backdrop(ui: &mut Ui<'_, '_>, frame: Rect, rail: Rect) {
    let radius = 27.;
    let inner = radius - EDGE;
    let solid = ui.surface.reduced_transparency || ui.surface.increased_contrast;
    if !solid {
        let shadow = theme::pair(0x132e52, 0x00040c);
        ui.f.shadow(
            frame,
            radius,
            34.,
            11.,
            shadow.alpha(if theme::dark() { 0.50 } else { 0.18 }),
            None,
        );
        ui.f.shadow(frame, radius, 6., 1., shadow.alpha(0.10), None);
    }
    ui.fill(frame, theme::pair(0xf8fafd, 0x03101e), radius);
    if solid {
        ui.fill(rail, theme::panel(), inner);
        ui.border(frame, theme::muted(), radius);
        ui.border(rail, theme::line(), inner);
    } else {
        let shine = if theme::dark() { 0.10 } else { 0.88 };
        ui.border(frame, theme::ink().alpha(0.15), radius);
        ui.border(frame.inset(1., 1.), WHITE.alpha(shine), radius - 1.);
        let base = theme::pair(0xeff3fa, 0x10233a);
        ui.f.fill_gradient(
            rail,
            inner,
            GradientShape::Linear(158.),
            &[
                ColorStop::new(theme::card().mix(base, 0.42), 0.),
                ColorStop::new(theme::accent().mix(base, 0.045), 0.52),
                ColorStop::new(base, 1.),
            ],
            rail,
        );
        ui.border(rail, theme::ink().alpha(0.08), inner);
        ui.border(rail.inset(1., 1.), WHITE.alpha(shine * 0.72), inner - 1.);
    }
}

fn heading(ui: &mut Ui<'_, '_>, rail: Rect, bootstrap: bool) {
    let (id, icon, hint, title) = if bootstrap {
        ("prefs.back", "back", "返回欢迎页", "恢复笔记库")
    } else {
        ("prefs.close", "close", "关闭设置   Esc", "设置")
    };
    let compact = rail.w < 126.;
    let x = if compact { (rail.w - 34.) / 2. } else { 10. };
    let close = Rect::new(rail.x + x, rail.y + 8., 34., 34.);
    let face = ui.press_transform(close);
    ui.glass(face, face.h * 0.5);
    ui.icon_button(close, id, icon, hint);
    if !compact {
        let label = Rect::new(rail.x + 51., close.y, rail.w - 56., close.h);
        let size = if bootstrap && rail.w < 148. { 14. } else { 17. };
        ui.bold(label, title, size, theme::ink());
    }
}

fn navigation(ui: &mut Ui<'_, '_>, rail: Rect, current: Tab) {
    let list = current.tabs();
    let step = ((rail.h - 116.) / list.len() as f32).clamp(32., 42.);
    let row = |i: usize| {
        Rect::new(
            rail.x + 8.,
            rail.y + 54. + step * i as f32,
            rail.w - 16.,
            step - 4.,
        )
    };
    let selected = ui.surface.glide(0, row(current.index()));
    ui.glass_selection(selected, theme::accent());
    for (i, &(tab, id, label)) in list.iter().enumerate() {
        item(ui, row(i), id, tab.icon(), label, tab == current);
    }
    if !current.bootstrap() {
        let (icon, caption) = if ui.ctx.status["autoOpen"] == true {
            ("eye-off", "遮挡")
        } else {
            ("lock", "锁定")
        };
        let button = Rect::new(rail.x + 8., rail.bottom() - 50., rail.w - 16., 38.);
        item(ui, button, "prefs.lock", icon, caption, false);
    }
}

fn item(ui: &mut Ui<'_, '_>, cell: Rect, id: &str, icon: &str, label: &str, selected: bool) {
    if cell.w < 110. {
        ui.icon_button(cell, id, icon, label);
        return;
    }
    if selected {
        ui.hit(cell, id);
    } else {
        ui.pill(cell, id, "", false);
    }
    let active = selected || ui.hover(cell);
    let color = if active {
        theme::accent().readable(theme::tint(), 4.5)
    } else {
        theme::ink()
    };
    let face = ui.press_transform(cell);
    let x = face.x + if cell.w < 130. { 8. } else { 12. };
    ui.icon(
        Rect::new(x, face.y + (face.h - 19.) / 2., 19., 19.),
        icon,
        color,
    );
    let text = Rect::new(x + 28., face.y, face.right() - x - 30., face.h);
    let size = if cell.w < 122. { 13. } else { 14. };
    if selected {
        ui.bold(text, label, size, color);
    } else {
        ui.label(text, label, size, color);
    }
}
