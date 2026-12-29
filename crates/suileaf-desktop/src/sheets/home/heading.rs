//! 与普通笔记共用标题输入方式。表格引用由笔记 ID 定位，重命名不修改链接。

use super::*;
use unicode_segmentation::UnicodeSegmentation;

fn note_title(ui: &mut Ui, title: &str, width: f32) -> String {
    let title = title.lines().next().unwrap_or_default().trim();
    if title.is_empty() {
        return "未命名表格笔记".into();
    }
    let spans = title
        .grapheme_indices(true)
        .take(129)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if spans.len() <= 128 && ui.width(title, 28.) <= width {
        return title.to_owned();
    }
    let available = width - ui.width("…", 28.);
    let fit = spans.partition_point(|&i| ui.width(&title[..i], 28.) <= available);
    let end = spans[fit.saturating_sub(1)];
    format!("{}…", &title[..end])
}

fn breadcrumb(ui: &mut Ui, area: Rect, editing: bool) {
    let mut x = area.x;
    if !editing && ui.ctx.return_note.is_some() {
        let back = Rect::new(x - 9., area.y, 97., 34.);
        let hovered = ui.hover(back);
        if hovered {
            ui.fill(back, theme::tint(), 17.);
        }
        let color = if hovered {
            theme::accent()
        } else {
            theme::muted()
        };
        ui.icon(Rect::new(x, area.y + 9., 16., 16.), "chevron-left", color);
        ui.label(Rect::new(x + 20., area.y, 64., 34.), "返回笔记", 13., color);
        ui.hit(back, "return-note");
        x += 105.;
    }
    let r = Rect::new(x - 8., area.y, 115., 34.);
    let active = !editing && ui.hover(r);
    if active {
        ui.fill(r, theme::tint(), 17.);
        ui.surface.tooltip = Some((r, "切换表格笔记".into()));
    }
    let color = if active {
        theme::accent()
    } else {
        theme::muted()
    };
    ui.icon(Rect::new(x, area.y + 8., 18., 18.), "table", color);
    ui.label(Rect::new(x + 25., area.y, 57., 34.), "表格笔记", 13., color);
    if !editing {
        ui.icon(
            Rect::new(x + 84., area.y + 10., 14., 14.),
            "chevron-down",
            color,
        );
        ui.hit(r, "switch");
    }
}

impl Sheets {
    pub(super) fn draw_title_input(&self, ui: &mut Ui, area: Rect) {
        breadcrumb(ui, area, true);
        let creating = self.table.is_null();
        ui.pill(
            Rect::new(area.right() - 150., area.y, 62., 34.),
            "back",
            "取消",
            false,
        );
        ui.primary(
            Rect::new(area.right() - 79., area.y, 79., 34.),
            "apply",
            if creating { "创建" } else { "完成" },
        );
        ui.field(
            Rect::new(area.x - 12., area.y + 50., area.w + 24., 52.),
            "noteTitle",
            "表格笔记标题",
            false,
        );
        if creating {
            ui.label(
                Rect::new(area.x, area.y + 119., area.w, 26.),
                "按回车创建。首列默认为「项目」，可在表头修改。",
                13.,
                theme::muted(),
            );
        }
    }

    pub(super) fn draw_header(&self, ui: &mut Ui, area: Rect, ledger: bool) -> Rect {
        breadcrumb(ui, area, false);
        let heading = Rect::new(area.x, area.y + 50., area.w, 52.);
        let title = note_title(ui, text(&self.table["title"]), area.w - 22.);
        ui.bold(
            heading,
            &title,
            28.,
            if ui.hover(heading) {
                theme::accent()
            } else {
                theme::ink()
            },
        );
        ui.hit(heading, "title");
        if ui.hover(heading) {
            ui.surface.tooltip = Some((heading, "编辑标题".into()));
        }

        let add = Rect::new(area.right() - 96., area.y, 96., 34.);
        let anchor = Rect::new(add.x - 78., area.y, 76., 34.);
        let filter = Rect::new(anchor.x - 78., area.y, 76., 34.);
        let views = Rect::new(filter.x - 78., area.y, 76., 34.);
        let selected = !list(&self.view["filters"]).is_empty() || self.view["groupBy"].is_string();
        for (r, action, icon, label, active) in [
            (views, "views", "table", "视图", self.view["id"].is_string()),
            (filter, "filter", "filter", "筛选", selected),
            (anchor, "more", "more", "更多", self.menu),
            (
                add,
                "new-row",
                "plus",
                if ledger { "记一笔" } else { "新增行" },
                false,
            ),
        ] {
            if active || ui.hover(r) {
                ui.fill(r, theme::tint(), 9.);
            }
            ui.icon(
                Rect::new(r.x + 10., r.y + 8., 18., 18.),
                icon,
                theme::accent(),
            );
            ui.label(
                Rect::new(r.x + 34., r.y, r.w - 39., r.h),
                label,
                14.,
                theme::accent(),
            );
            ui.hit(r, action);
        }
        if ui.hover(views) {
            ui.surface.tooltip = Some((views, "切换或保存视图".into()));
        } else if ui.hover(filter) {
            ui.surface.tooltip = Some((filter, "筛选与分组".into()));
        }
        anchor
    }
}
