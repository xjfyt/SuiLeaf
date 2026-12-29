//! 图标选择器只为当前可见的四行生成绘制和点击目标。

use super::*;
use crate::theme;

const MARGIN: f32 = 13.;
const HEADER: f32 = 92.;
const GRID: f32 = ROW_HEIGHT * ROWS as f32;

fn bounds(area: Rect, anchor: Rect, paging: bool) -> Rect {
    let width = (COLUMNS as f32 * ROW_HEIGHT + 2. * MARGIN).min((area.w - 20.).max(1.));
    let base = HEADER + GRID + MARGIN;
    // 始终按最高面板决定上下方位，避免切换分类时搜索框跟随分页栏移动。
    let highest = base + 31.;
    let x = (anchor.x - 8.).clamp(area.x + 10., (area.right() - width - 10.).max(area.x + 10.));
    let below = anchor.bottom() + 6.;
    let y = if below + highest <= area.bottom() - 10. {
        below
    } else {
        anchor.y - 6. - highest
    };
    let top = area.y + 42.;
    let y = y.clamp(top, (area.bottom() - highest - 10.).max(top));
    Rect::new(x, y, width, if paging { highest } else { base })
}

impl Menu {
    pub(super) fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        ui.surface.reset_hits();
        ui.hit(area, "emoji.dismiss");
        let paging = self.last_row() > 0;
        let panel = bounds(area, self.target.anchor, paging);
        ui.hit(panel, "emoji.panel");
        // 不让底下的文档文字透过图标之间的空白。
        ui.fill(panel.inset(1., 1.), theme::card(), 19.);
        ui.glass(panel, 20.);
        self.header(ui, panel);
        let grid = Rect::new(
            panel.x + MARGIN,
            panel.y + HEADER,
            panel.w - 2. * MARGIN,
            GRID,
        );
        if self.matches.is_empty() {
            ui.center(grid, "没有匹配的图标", 14., theme::muted());
        } else {
            self.grid(ui, grid);
            if paging {
                self.pager(ui, Rect::new(grid.x, grid.bottom() + 3., grid.w, 28.));
            }
        }
        self.drawn = true;
    }

    fn header(&self, ui: &mut Ui<'_, '_>, panel: Rect) {
        let x = panel.x + MARGIN;
        let y = panel.y + MARGIN;
        let w = panel.w - 2. * MARGIN;
        ui.field(Rect::new(x, y, w - 111., 34.), QUERY, "搜索图标", false);
        ui.link(
            Rect::new(x + w - 105., y + 2., 70., 30.),
            "emoji.default",
            "恢复默认",
        );
        ui.icon_button(
            Rect::new(x + w - 30., y + 2., 30., 30.),
            "emoji.close",
            "close",
            "关闭",
        );
        let browsing = ui.ctx.field(QUERY).trim().is_empty();
        let width = w / GROUPS.len() as f32;
        for (i, label) in GROUPS.iter().enumerate() {
            ui.pill(
                Rect::new(x + i as f32 * width, y + 43., width, 28.),
                &format!("emoji.group:{i}"),
                label,
                browsing && self.group == i,
            );
        }
    }

    fn grid(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let width = area.w / COLUMNS as f32;
        for (position, &index) in self.visible().iter().enumerate() {
            let cell = Rect::new(
                area.x + (position % COLUMNS) as f32 * width,
                area.y + (position / COLUMNS) as f32 * ROW_HEIGHT,
                width,
                ROW_HEIGHT,
            );
            let entry = &CATALOG[index];
            let hover = ui.hover(cell);
            let selected = self.target.icon == entry.icon;
            ui.hit(cell, &format!("emoji.pick:{index}"));
            if selected || hover {
                let face = cell.inset(1., 1.);
                ui.fill(face, theme::tint(), 10.);
                if selected || ui.surface.increased_contrast {
                    ui.border(face, theme::accent(), 10.);
                }
                if hover && let Some(caption) = entry.words.split_whitespace().next() {
                    ui.surface.tooltip = Some((cell, caption.to_owned()));
                }
            }
            paint(ui, cell.inset(4.5, 4.5), entry.icon);
        }
    }

    fn pager(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let start = self.row * COLUMNS + 1;
        let end = (start + CAPACITY - 1).min(self.matches.len());
        ui.label(
            Rect::new(area.x + 7., area.y, area.w - 78., area.h),
            &format!("{}–{} / {}", start, end, self.matches.len()),
            12.,
            theme::muted(),
        );
        for (pos, enabled, action, icon, hint) in [
            (62., self.row > 0, "emoji.prev", "chevron-up", "上一页"),
            (
                29.,
                self.row < self.last_row(),
                "emoji.next",
                "chevron-down",
                "下一页",
            ),
        ] {
            let rect = Rect::new(area.right() - pos, area.y, 28., 28.);
            if enabled {
                ui.icon_button(rect, action, icon, hint);
            } else {
                ui.icon(rect.inset(6., 6.), icon, theme::muted().alpha(0.45));
            }
        }
    }
}
