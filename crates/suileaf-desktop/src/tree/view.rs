//! 侧栏复用宿主材质。在同一棵树内浏览、展开和编辑，只登记当前可见行的命中区域。

use super::*;
use crate::library::fit;
use crate::theme;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const STEP: f32 = 34.;
const BUTTON: f32 = 26.;

impl SidebarTree {
    /// 保持手动滚动位置。仅在切换文档时定位当前笔记，内联输入时始终保留编辑行。
    pub fn draw(&mut self, ui: &mut Ui<'_, '_>, r: Rect, route: &Route) {
        self.area = r;
        self.capacity = (r.h / STEP).floor() as usize;
        self.drawn = false;
        if self.capacity == 0 || r.w < 110. {
            return;
        }
        self.drawn = true;

        let changed = self.route.as_ref() != Some(route);
        if changed {
            self.route = Some(route.clone());
        }
        let open_note_id = ui.ctx.open_note_id.as_deref();
        let current = |row: &Row| match (&row.kind, route) {
            (Kind::Table, Route::Table(id)) => &row.id == id,
            (Kind::Note, Route::Table(_)) => false,
            (Kind::Note, _) => {
                if let Some(id) = open_note_id {
                    row.id == id
                } else {
                    matches!(route, Route::Note(id) if id == &row.id)
                }
            }
            _ => false,
        };
        let len = self.rows.len();
        let mut start = self.offset.min(len.saturating_sub(self.capacity));
        let mut target = self.edit.as_ref().map(|edit| edit.at);
        if target.is_none()
            && changed
            && !self.rows[start..].iter().take(self.capacity).any(current)
        {
            target = self.rows.iter().position(current);
        }
        if let Some(index) = target.filter(|&i| i < len) {
            start = reveal(start, self.capacity, index);
        }
        self.offset = start;
        let visible = &self.rows[start..(start + self.capacity).min(len)];
        // 同一笔记可能同时在最近、收藏和笔记本中出现，只标出一个可见实例。
        let active = visible.iter().position(current);
        let row_at = |line: usize| {
            Rect::new(
                r.x + 9.,
                r.y + line as f32 * STEP + 1.,
                r.w - 18.,
                STEP - 2.,
            )
        };
        if let Some(line) = active
            && self
                .edit
                .as_ref()
                .is_none_or(|edit| edit.at != start + line)
        {
            selection(ui, r, row_at(line), changed);
        } else {
            ui.surface.selection = None;
        }
        for (line, row) in visible.iter().enumerate() {
            let index = start + line;
            let hit = row_at(line);
            if let Some(edit) = self.edit.as_ref().filter(|edit| edit.at == index) {
                inline(ui, hit, edit.create);
                continue;
            }
            if row.kind != Kind::Header || row.count > 0 {
                ui.hit(hit, &format!("tree.open:{index}"));
            }
            if matches!(row.kind, Kind::Header) {
                header(ui, hit, row);
            } else {
                // 当前表格可能在多个分组出现。正在编辑的表格统一从表格页重命名。
                let current_table =
                    row.kind == Kind::Table && matches!(route, Route::Table(id) if id == &row.id);
                item(ui, hit, row, index, active == Some(line), current_table);
            }
        }

        if len > self.capacity && ui.hover(r) {
            let height = (r.h * self.capacity as f32 / len as f32).max(20.);
            let t = start as f32 / (len - self.capacity) as f32;
            let thumb = Rect::new(r.right() - 5., r.y + (r.h - height) * t, 2.5, height);
            ui.fill(thumb, theme::muted().alpha(0.36), 1.25);
        }
    }
}

fn reveal(start: usize, capacity: usize, index: usize) -> usize {
    start.clamp(index.saturating_sub(capacity.saturating_sub(1)), index)
}

fn inline(ui: &mut Ui<'_, '_>, r: Rect, create: bool) {
    let hint = if create {
        "笔记本名称"
    } else {
        "新名称"
    };
    let field = Rect::new(r.x + 2., r.y + 1., r.w - 2. * BUTTON - 6., r.h - 2.);
    ui.field(field, FIELD, hint, false);
    ui.icon_button(button(r, 1), "tree.accept", "check", "确认");
    ui.icon_button(button(r, 0), "tree.cancel", "x", "取消");
}

/// 行末按钮从右向左排布，不受标题长度和目录层级影响。
fn button(r: Rect, slot: usize) -> Rect {
    Rect::new(
        r.right() - (slot + 1) as f32 * BUTTON,
        r.y + (r.h - BUTTON) * 0.5,
        BUTTON,
        BUTTON,
    )
}

fn disclosure(ui: &mut Ui<'_, '_>, r: Rect, folded: bool) {
    ui.icon(
        r,
        if folded {
            "chevron-right"
        } else {
            "chevron-down"
        },
        theme::muted(),
    );
}

fn header(ui: &mut Ui<'_, '_>, r: Rect, row: &Row) {
    let label = &row.label;
    let width = ui.width(label, 12.);
    let x = r.x + 10.;
    let top = r.y + 3.;
    let color = if row.count > 0 && ui.hover(r) {
        theme::ink()
    } else {
        theme::muted()
    };
    ui.bold(Rect::new(x, top, width + 3., 28.), label, 12., color);
    if row.count > 0 {
        disclosure(
            ui,
            Rect::new(x + width + 4., top + 7.5, 13., 13.),
            row.collapsed,
        );
    }
    if row.collapsed && row.count > 0 {
        let count = Rect::new(x + width + 22., top, 52., 28.);
        ui.label(count, &row.count.to_string(), 11.5, theme::muted());
    }
    // 空库也必须能直接发现创建入口，不能依赖悬停。
    if row.key == "notebooks" {
        ui.icon_button(button(r, 0), "tree.create", "plus", "新建笔记本");
    }
}

fn selection(ui: &mut Ui<'_, '_>, area: Rect, mut r: Rect, changed: bool) {
    // 仅切换文档时滑动。滚动、折叠或窗口缩放后，旧坐标不能再用作高亮的起点。
    let bounds = area.y..=area.bottom() - r.h;
    if ui.surface.selection.is_some_and(|(from, to, _)| {
        !bounds.contains(&from) || !bounds.contains(&to) || (!changed && to != r.y)
    }) {
        ui.surface.selection = None;
    }
    r.y = ui.surface.selection_top(r.y);
    ui.fill(r, theme::tint(), r.h * 0.5);
    let edge = if ui.surface.increased_contrast {
        theme::accent()
    } else {
        theme::accent().alpha(0.1)
    };
    ui.border(r, edge, r.h * 0.5);
}

fn item(ui: &mut Ui<'_, '_>, r: Rect, row: &Row, index: usize, active: bool, current_table: bool) {
    let hover = ui.hover(r);
    if hover && !active {
        let level = ui.surface.hover_level();
        ui.fill(r, theme::ink().alpha(0.055 * level), r.h * 0.5);
    }

    let folder = matches!(row.kind, Kind::Folder);
    // 目录和同级文档的图标对齐，给目录展开箭头单独留出位置。
    let indent = (10. * row.depth.min(4) as f32).min((r.w - 138.).max(0.));
    let glyph_x = r.x + 10. + indent + if folder || row.depth > 0 { 11. } else { 0. };
    if folder {
        disclosure(
            ui,
            Rect::new(glyph_x - 16., r.y + 9., 14., 14.),
            row.collapsed,
        );
    }
    let glyph = Rect::new(glyph_x, r.y + 7., 18., 18.);
    icon(ui, glyph, row, active);

    let mut end = r.right() - 9.;
    if hover && !row.locked {
        if folder {
            let new = button(r, 0);
            ui.icon_button(new, &format!("tree.new:{index}"), "plus", "在此新建笔记");
            end = new.x - 2.;
        }
        if editable(row) && !current_table {
            let rename = button(r, usize::from(folder));
            ui.icon_button(rename, &format!("tree.rename:{index}"), "write", "重命名");
            end = rename.x - 2.;
        }
    }
    let x = glyph.right() + 7.;
    let text = Rect::new(x, r.y, end - x, r.h);
    let label = fit(ui, &row.label, text.w - 2., 13.5);
    if active {
        let ink = theme::accent().readable(theme::tint(), 4.5);
        ui.bold(text, &label, 13.5, ink);
    } else {
        ui.label(text, &label, 13.5, theme::ink());
    }
    if !row.locked && label != row.label && ui.hover(Rect::new(r.x, r.y, end - r.x, r.h)) {
        let full = fit(ui, &row.label, 360., 12.);
        ui.surface.tooltip = Some((text, full));
    }
}

fn icon(ui: &mut Ui<'_, '_>, r: Rect, row: &Row, active: bool) {
    let color = if active {
        theme::accent()
    } else {
        theme::muted()
    };
    let name = if row.locked {
        "lock"
    } else if matches!(row.kind, Kind::Folder) {
        "folder"
    } else if matches!(row.kind, Kind::Table) {
        if row.id == "ledger" {
            "wallet"
        } else {
            "table"
        }
    } else if let Some(glyph) = row.icon.trim().graphemes(true).next() {
        ui.center(r, glyph, 14., color);
        return;
    } else if row.favorite {
        ui.icon(r.inset(1., 1.), "star-fill", theme::gold());
        return;
    } else {
        "notes"
    };
    ui.icon(r, name, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_visible_selection_and_reveal_offscreen_rows_by_minimum_distance() {
        assert_eq!(reveal(5, 12, 5), 5);
        assert_eq!(reveal(5, 12, 16), 5);
        assert_eq!(reveal(5, 12, 17), 6);
        assert_eq!(reveal(5, 12, 3), 3);
        assert_eq!(reveal(5, 1, 8), 8);
    }

    #[test]
    fn inline_controls_fit_without_covering_the_text_input() {
        let r = Rect::new(16., 130., 188., 32.);
        let accept = button(r, 1);
        let cancel = button(r, 0);
        assert!(accept.x - r.x > 120.);
        assert_eq!(accept.right(), cancel.x);
        assert_eq!(cancel.right(), r.right());
        assert!(accept.y >= r.y && cancel.bottom() <= r.bottom());
    }
}
