//! 只为当前可见行登记点击区域，搜索或滚动后必须重新绘制才能接受鼠标选择。
use super::*;
use crate::{library::fit, theme};

impl Picker {
    pub(in crate::shell) fn draw(&mut self, ui: &mut Ui, area: Rect) {
        let Some(list) = self.0.as_mut() else { return };
        ui.surface.reset_hits();
        ui.fill(
            area,
            Color::hex(0x071228).alpha(if theme::dark() { 0.55 } else { 0.21 }),
            0.,
        );
        ui.hit(area, "destination.cancel");
        let rows = list.places.len().min(CAPACITY);
        let h = 131. + rows as f32 * ROW;
        let sheet = Rect::new((area.w - 542.) * 0.5, (area.h - h) * 0.5, 542., h);
        ui.hit(sheet, "destination.panel");
        ui.fill(sheet, theme::card().alpha(0.85), 24.);
        ui.glass(sheet, 24.);
        let head = Rect::new(sheet.x + 19., sheet.y + 16., sheet.w - 38., 33.);
        let close = CloseStyle::native();
        close.draw(ui, head, "destination.cancel", "取消移动   Esc");
        let x = head.x + if close.leading() { 45. } else { 2. };
        let label = fit(ui, &format!("移动「{}」到…", list.title), head.w - 63., 17.);
        ui.bold(
            Rect::new(x, head.y, head.w - 51., head.h),
            &label,
            17.,
            theme::ink(),
        );
        let placeholder = if list.source["kind"] == "notebook" {
            "搜索笔记本"
        } else {
            "搜索笔记本、笔记或路径"
        };
        ui.field(
            Rect::new(head.x, head.bottom() + 13., head.w, 38.),
            QUERY,
            placeholder,
            false,
        );
        let body = Rect::new(sheet.x + 12., sheet.y + 112., sheet.w - 24., h - 131.);
        if list.found.is_empty() {
            ui.center(body, "没有匹配的位置", 14., theme::muted());
        }
        for (n, i) in list.visible().enumerate() {
            let index = list.found[i];
            let r = Rect::new(body.x, body.y + n as f32 * ROW, body.w, ROW - 1.);
            ui.hit(r, &format!("destination.pick:{index}"));
            let selected = list.selected == Some(i);
            if selected {
                ui.glass_selection(r, theme::accent());
            } else if ui.hover(r) {
                ui.fill(r, theme::tint(), 13.);
            }
            let entry = &list.places[index];
            let mark = Rect::new(r.x + 13., r.y + 11., 22., 22.);
            if entry.icon.is_empty() {
                let icon = if entry.item["kind"] == "note" {
                    "notes"
                } else {
                    "folder"
                };
                ui.icon(mark.inset(1., 1.), icon, theme::accent());
            } else {
                crate::emoji::paint(ui, mark, &entry.icon);
            }
            let w = r.w - 88.;
            let x = r.x + 46.;
            let label = fit(ui, &entry.label, w, 14.);
            let y = r.y + if entry.trail.is_empty() { 11. } else { 2. };
            ui.label(Rect::new(x, y, w, 22.), &label, 14., theme::ink());
            let trail = fit(ui, &entry.trail, w, 12.);
            ui.label(Rect::new(x, r.y + 23., w, 18.), &trail, 12., theme::muted());
            if selected || ui.hover(r) {
                ui.icon(
                    Rect::new(r.right() - 32., r.y + 13., 18., 18.),
                    "arrow-right",
                    theme::accent(),
                );
            }
        }
        if list.found.len() > CAPACITY {
            let height = (body.h * CAPACITY as f32 / list.found.len() as f32).max(21.);
            let y = body.y
                + (body.h - height) * list.offset as f32 / (list.found.len() - CAPACITY) as f32;
            ui.fill(
                Rect::new(body.right() + 3., y, 3., height),
                theme::muted().alpha(0.42),
                1.5,
            );
        }
        ui.sheet_feedback(sheet, 24.);
        list.drawn = true;
    }
}
