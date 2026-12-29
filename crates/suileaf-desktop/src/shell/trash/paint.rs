//! 回收确认只展示当前目标和数量，不展开子文档标题或加锁内容。
use super::*;
use crate::theme;

impl Trash {
    pub(in crate::shell) fn draw(&self, ui: &mut Ui, area: Rect) {
        if let Some(dialog) = &self.dialog {
            ui.surface.reset_hits();
            if let Some(plan) = &dialog.plan
                && dialog.current(ui.ctx)
            {
                dialog.draw(ui, area, plan);
            }
        } else if let Some(undo) = &self.undo
            && undo.current(ui.ctx)
            && !ui.ctx.busy()
            && ui.ctx.notice.is_none()
        {
            let count = undo.items.as_array().map_or(0, Vec::len);
            let label = format!("已移入回收站 · {count} 项");
            let width = ui.width(&label, 14.) + 157.;
            let r = Rect::new((area.w - width) / 2., area.bottom() - 85., width, 48.);
            ui.fill(r, theme::card(), 24.);
            ui.glass(r, 24.);
            ui.hit(r, "trash.banner");
            ui.icon(
                Rect::new(r.x + 17., r.y + 15., 18., 18.),
                "trash",
                theme::muted(),
            );
            ui.label(
                Rect::new(r.x + 43., r.y, r.w - 151., r.h),
                &label,
                14.,
                theme::ink(),
            );
            ui.pill(
                Rect::new(r.right() - 102., r.y + 7., 58., 34.),
                UNDO,
                "撤销",
                true,
            );
            ui.icon_button(
                Rect::new(r.right() - 41., r.y + 7., 34., 34.),
                "trash.dismiss",
                "close",
                "关闭",
            );
        }
    }
}

impl Dialog {
    fn draw(&self, ui: &mut Ui, area: Rect, plan: &Value) {
        let book = self.request["kind"] == "notebook";
        let notes = plan["notes"].as_u64().unwrap_or_default();
        let summary = if book {
            format!(
                "共 {} 个笔记本、{notes} 篇笔记、{} 张数据表",
                plan["notebooks"], plan["tables"]
            )
        } else if notes > 1 {
            format!("包含 {} 篇子文档，共 {notes} 篇笔记", notes - 1)
        } else {
            "仅移入这 1 篇笔记".to_owned()
        };
        let skipped = plan["skippedLocked"] != 0 || plan["skippedConflicts"] != 0;
        let h = if skipped { 264. } else { 239. };
        let r = Rect::new((area.w - 422.) / 2., (area.h - h) / 2., 422., h);
        ui.fill(
            area,
            Color::hex(0x071228).alpha(if theme::dark() { 0.55 } else { 0.21 }),
            0.,
        );
        ui.hit(area, "trash.close");
        ui.hit(r, "noop");
        ui.fill(r, theme::panel().alpha(0.82), 25.);
        ui.glass(r, 25.);
        let line = |y, height| Rect::new(r.x + 24., r.y + y, r.w - 48., height);
        let head = line(22., 34.);
        let mark = Rect::new(head.x, head.y, 34., 34.);
        ui.fill(mark, theme::red().alpha(0.10), 17.);
        ui.icon(mark.inset(7., 7.), "trash", theme::red());
        ui.bold(
            Rect::new(mark.right() + 11., head.y, head.w - 45., head.h),
            if book {
                "将笔记本移入回收站？"
            } else {
                "将笔记移入回收站？"
            },
            18.,
            theme::ink(),
        );
        let name = match self.label.trim() {
            "" => "未命名笔记",
            title => title,
        };
        let name =
            crate::library::fit(ui, &name.replace(['\r', '\n', '\t'], " "), head.w - 8., 15.);
        ui.bold(line(71., 26.), &name, 15., theme::ink());
        ui.label(line(100., 24.), &summary, 14., theme::ink());
        if skipped {
            let report = format!(
                "全库 {} 项加锁、{} 项冲突，均保留原状。",
                plan["skippedLocked"], plan["skippedConflicts"]
            );
            ui.label(line(125., 24.), &report, 13., theme::muted());
        }
        ui.label(
            line(h - 111., 24.),
            "可立即撤销，也可在「设置 › 回收站」逐项恢复。",
            13.,
            theme::muted(),
        );
        let cancel = Rect::new(head.x, r.bottom() - 63., (head.w - 12.) / 2., 40.);
        let apply = Rect::new(cancel.right() + 12., cancel.y, cancel.w, cancel.h);
        ui.button(cancel, "trash.cancel", "取消");
        ui.hit(apply, "trash.confirm");
        let face = ui.press_transform(apply);
        let ink = theme::red();
        ui.fill(
            face,
            ink.alpha(if ui.hover(apply) { 0.18 } else { 0.10 }),
            20.,
        );
        ui.border(face, ink.alpha(0.22), 20.);
        ui.center(face, "移入回收站", 14., ink.readable(theme::card(), 4.5));
        ui.sheet_feedback(r, 25.);
    }
}
