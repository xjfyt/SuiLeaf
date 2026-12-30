//! 侧栏复用宿主材质。在同一棵树内浏览、展开和编辑，只登记当前可见行的命中区域。

use super::*;
use crate::library::fit;
use crate::theme;

pub(super) const STEP: f32 = 34.;
const BUTTON: f32 = 26.;

impl SidebarTree {
    /// 只定位刚移动的条目，不切换编辑器，也不展开它的所有后代。
    pub(crate) fn show_moved(&mut self, id: &str) -> Option<String> {
        if self.model.reveal(id, &mut self.collapsed) {
            self.rebuild();
        }
        let index = self.rows.iter().rposition(|r| r.id == id && !r.locked)?;
        if self.capacity > 0 {
            self.offset = reveal(self.offset, self.capacity, index);
        }
        Some(self.rows[index].path.clone())
    }

    /// 保持手动滚动位置。仅在切换文档时定位当前笔记，内联输入时始终保留编辑行。
    pub fn draw(&mut self, ui: &mut Ui<'_, '_>, r: Rect, route: &Route) {
        self.area = r;
        self.capacity = (r.h / STEP).floor() as usize;
        self.drawn = false;
        if self.capacity == 0 || r.w < 150. {
            return;
        }
        let open_note_id = ui.ctx.open_note_id.as_deref();
        let changed = self.follow(route, open_note_id);
        self.scroll_drag(ui.surface);
        self.drawn = true;
        let current = |row: &Row| match (&row.kind, route) {
            (Kind::Table, Route::Table(id)) => &row.id == id,
            (Kind::Note, Route::Table(_)) => false,
            (Kind::Note, _) if row.key == DRAFT => true,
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
        if target.is_none() && changed {
            // 同一个标识可能也在收藏和最近出现，优先定位完整文档树中的条目。
            target = self.rows.iter().rposition(current);
        }
        if let Some(index) = target.filter(|&i| i < len) {
            start = reveal(start, self.capacity, index);
        }
        self.offset = start;
        let visible = &self.rows[start..(start + self.capacity).min(len)];
        // 同一笔记可能同时在最近、收藏和笔记本中出现，只标出一个可见实例。
        let active = visible.iter().rposition(current);
        if let Some(line) = active
            && self
                .edit
                .as_ref()
                .is_none_or(|edit| edit.at != start + line)
        {
            selection(ui, r, row_at(r, line), changed);
        } else {
            ui.surface.forget_row();
        }
        // 拖放时只显示落点，不弹出行末的新建、改名和提示框。
        let pointer = ui.surface.pointer;
        if self.dragging() {
            ui.surface.pointer = None;
        }
        for (line, row) in visible.iter().enumerate() {
            let index = start + line;
            let hit = row_at(r, line);
            if let Some(edit) = self.edit.as_ref().filter(|edit| edit.at == index) {
                inline(ui, hit, edit.create);
                continue;
            }
            if row.key == DRAFT {
                draft(ui, hit, row);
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

        ui.surface.pointer = pointer;
        self.paint_drop(ui);
        if len > self.capacity && ui.hover(r) {
            let height = (r.h * self.capacity as f32 / len as f32).max(20.);
            let t = start as f32 / (len - self.capacity) as f32;
            let thumb = Rect::new(r.right() - 5., r.y + (r.h - height) * t, 2.5, height);
            ui.fill(thumb, theme::muted().alpha(0.36), 1.25);
        }
    }

    pub(super) fn icon_anchor(&self, at: usize) -> Option<Rect> {
        let line = at.checked_sub(self.offset)?;
        if line >= self.capacity || !self.drawn {
            return None;
        }
        Some(icon_rect(row_at(self.area, line), self.rows.get(at)?.depth))
    }
}

pub(super) fn row_at(r: Rect, line: usize) -> Rect {
    Rect::new(
        r.x + 9.,
        r.y + line as f32 * STEP + 1.,
        r.w - 18.,
        STEP - 2.,
    )
}

pub(super) fn icon_rect(r: Rect, depth: usize) -> Rect {
    // 同一深度固定对齐。窄侧栏为标题和两个动作留出最小空间。
    let indent = (12. * depth as f32).min((r.w - 132.).max(0.));
    Rect::new(r.x + 20. + indent, r.y + 6., 20., 20.)
}

fn draft(ui: &mut Ui<'_, '_>, r: Rect, row: &Row) {
    let glyph = icon_rect(r, row.depth);
    ui.icon(glyph.inset(1., 1.), "notes", theme::accent());
    let x = glyph.right() + 6.;
    let text = Rect::new(x, r.y, r.right() - x - 8., r.h);
    let title = ui.ctx.field("noteTitle").trim();
    let title = if title.is_empty() { &row.label } else { title };
    let title = title.chars().take(100).collect::<String>();
    let label = fit(ui, &title, text.w - 2., 13.5);
    ui.label(
        text,
        &label,
        13.5,
        theme::accent().readable(theme::tint(), 4.5),
    );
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
    let leading = if create && r.w >= 172. {
        ui.icon(
            Rect::new(r.x + 5., r.y + 7., 18., 18.),
            "folder",
            theme::accent(),
        );
        28.
    } else {
        2.
    };
    let field = Rect::new(
        r.x + leading,
        r.y + 1.,
        r.w - leading - 2. * BUTTON - 4.,
        r.h - 2.,
    );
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

fn selection(ui: &mut Ui<'_, '_>, area: Rect, r: Rect, changed: bool) {
    let selection = ui.surface.tree_selection(area, r, changed);
    ui.glass_selection(selection, theme::accent());
}

fn item(ui: &mut Ui<'_, '_>, r: Rect, row: &Row, index: usize, active: bool, current_table: bool) {
    let hover = ui.hover(r);
    if hover && !active {
        let level = ui.surface.hover_level();
        ui.fill(r, theme::ink().alpha(0.055 * level), r.h * 0.5);
    }

    let folder = row.kind == Kind::Folder;
    let note = row.kind == Kind::Note;
    let glyph = icon_rect(r, row.depth);
    if folder || (note && row.count > 0) {
        let arrow = Rect::new(glyph.x - 19., r.y + 4., 17., 24.);
        if note {
            ui.hit(arrow, &format!("tree.fold:{index}"));
            if ui.hover(arrow) {
                ui.fill(arrow, theme::ink().alpha(0.065), 7.);
                let tip = if row.collapsed {
                    "展开子文档"
                } else {
                    "折叠子文档"
                };
                ui.surface.tooltip = Some((arrow, tip.into()));
            }
        }
        disclosure(ui, arrow.inset(1.5, 5.), row.collapsed);
    }
    if can_pick_icon(row) {
        let hit = glyph.inset(-2., -3.);
        ui.hit(hit, &format!("tree.icon:{index}"));
        if ui.hover(hit) {
            ui.fill(hit, theme::ink().alpha(0.08), 7.);
            ui.surface.tooltip = Some((hit, "更换图标".into()));
        }
    }
    icon(ui, glyph, row, active);

    let mut end = r.right() - 9.;
    if hover && !row.locked {
        let can_add = folder || (note && editable(row));
        if can_add {
            let new = button(r, 0);
            let tip = if folder {
                "在此新建笔记"
            } else {
                "新建子文档"
            };
            ui.icon_button(new, &format!("tree.new:{index}"), "plus", tip);
            end = new.x - 2.;
        }
        if editable(row) && !current_table {
            let rename = button(r, usize::from(can_add));
            ui.icon_button(rename, &format!("tree.rename:{index}"), "write", "重命名");
            end = rename.x - 2.;
        }
    }
    let x = glyph.right() + 6.;
    let text = Rect::new(x, r.y, end - x, r.h);
    let label = fit(ui, &row.label, text.w - 2., 13.5);
    if active {
        let ink = theme::accent().readable(theme::tint(), 4.5);
        ui.bold(text, &label, 13.5, ink);
    } else {
        ui.label(text, &label, 13.5, theme::ink());
    }
    if !row.locked && label != row.label && ui.hover(text) {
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
    } else if !row.icon.trim().is_empty() {
        crate::emoji::paint(ui, r, &row.icon);
        return;
    } else if matches!(row.kind, Kind::Folder) {
        "folder"
    } else if matches!(row.kind, Kind::Table) {
        "table"
    } else if row.favorite {
        ui.icon(r.inset(1., 1.), "star-fill", theme::gold());
        return;
    } else {
        "notes"
    };
    ui.icon(r.inset(1., 1.), name, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disclosure_icon_title_rename_and_child_have_separate_hit_targets() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let mut ctx = Ctx::new(folder.path().join("vault"))?;
        ctx.status = ctx.call(json!({"op":"openLocal"}))?;
        let year =
            ctx.call(json!({"op":"save","kind":"note","data":{"title":"2026","icon":"🌿"}}))?;
        let month = ctx.call(json!({"op":"save","kind":"note","parentRev":year["rev"],
            "data":{"title":"12 月","parentId":year["id"]}}))?;
        let mut tree = SidebarTree::default();
        tree.refresh(&mut ctx)?;
        assert!(tree.rows[1].collapsed);
        let area = Rect::new(8., 8., 206., 160.);
        let row = row_at(area, 1);
        let icon = icon_rect(row, 0);
        let cy = row.y + row.h * 0.5;
        let mut surface = Surface {
            pointer: Some((row.x + 80., cy)),
            ..Surface::default()
        };
        let mut renderer =
            plinth_render::Renderer::offscreen(224., 182., 1., theme::panel(), None, None)
                .map_err(|e| anyhow!(e))?;
        assert!(renderer.draw(|f| {
            let mut ui = Ui {
                ctx: &mut ctx,
                f,
                surface: &mut surface,
            };
            tree.draw(&mut ui, area, &Route::Today);
        }));
        for (x, command) in [
            (icon.x - 10., "tree.fold:1"),
            (icon.x + 10., "tree.icon:1"),
            (icon.right() + 14., "tree.open:1"),
            (button(row, 1).x + 12., "tree.rename:1"),
            (button(row, 0).x + 12., "tree.new:1"),
        ] {
            assert_eq!(surface.hits.at(x, cy).map(String::as_str), Some(command));
        }
        tree.action(&mut ctx, "tree.fold:1")?;
        assert!(tree.rows.iter().any(|r| r.id == month["id"]));
        tree.drawn = true;
        tree.action(&mut ctx, "tree.fold:1")?;
        assert!(!tree.rows.iter().any(|r| r.id == month["id"]));
        assert!(ctx.next.is_none());
        Ok(())
    }

    #[test]
    fn folder_icon_click_does_not_toggle_and_rename_remains_separate() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ctx = Ctx::new(dir.path().join("vault"))?;
        let mut tree = SidebarTree {
            model: Model::build(
                &json!([]),
                &json!([]),
                &json!([{"id":"book", "rev":"v1", "path":"笔记", "icon":"📌"}]),
            )?,
            ..SidebarTree::default()
        };
        tree.rebuild();
        let area = Rect::new(8., 8., 206., 160.);
        let row = row_at(area, 1);
        let icon = icon_rect(row, 0);
        let cy = row.y + row.h * 0.5;
        let mut surface = Surface {
            pointer: Some((icon.x + 10., cy)),
            ..Surface::default()
        };
        let mut renderer =
            plinth_render::Renderer::offscreen(224., 182., 1., theme::panel(), None, None)
                .map_err(|e| anyhow!(e))?;
        assert!(renderer.draw(|f| {
            let mut ui = Ui {
                ctx: &mut ctx,
                f,
                surface: &mut surface,
            };
            tree.draw(&mut ui, area, &Route::Today);
        }));
        for (x, command) in [
            (icon.x - 10., "tree.open:1"),
            (icon.x + 10., "tree.icon:1"),
            (icon.right() + 14., "tree.open:1"),
            (button(row, 1).x + 12., "tree.rename:1"),
            (button(row, 0).x + 12., "tree.new:1"),
        ] {
            assert_eq!(surface.hits.at(x, cy).map(String::as_str), Some(command));
        }
        tree.action(&mut ctx, "tree.icon:1")?;
        let request = ctx.icon_request.take().context("笔记本图标请求缺失")?;
        assert_eq!(request.notebook.as_deref(), Some("笔记"));
        assert_eq!(request.icon, "📌");
        assert!(ctx.next.is_none() && !tree.rows[1].collapsed);
        Ok(())
    }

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
