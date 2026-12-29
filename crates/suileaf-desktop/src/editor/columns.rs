//! 表格拖拽时只更新排版。松手提交一次分隔线替换，取消或切换文档时放弃预览。

use super::{Cursor, Editor, Rect, grid};

pub(super) struct Drag {
    block: usize,
    start: usize,
    index: usize,
    x: f32,
    initial: f32,
    widths: Vec<f32>,
}

impl Drag {
    fn changed(&self) -> bool {
        self.widths[self.index] != self.initial
    }
}

impl Editor {
    pub fn column_zones(&self, target: &mut Vec<Rect>) {
        if self.layout_valid && !self.raw && !self.has_menu() && !self.composing() {
            self.rich.column_zones(target);
        }
    }

    pub fn hover_divider(&mut self, pointer: Option<(f32, f32)>) {
        if self.column_drag.is_none() {
            let pointer = pointer.filter(|&(x, y)| self.can_activate(x, y));
            self.rich.hover_divider(pointer);
        }
    }

    pub(super) fn start_column_drag(&mut self, x: f32, y: f32) -> bool {
        if !self.can_activate(x, y) {
            return false;
        }
        let Some((hit, index)) = self.rich.table_divider(x, y) else {
            return false;
        };
        let widths: Vec<_> = hit.cols.iter().copied().map(grid::snap).collect();
        self.column_drag = Some(Drag {
            block: hit.block,
            start: hit.range.start,
            index,
            x,
            initial: widths[index],
            widths,
        });
        self.follow = false;
        self.rich.hover_divider(Some((x, y)));
        true
    }

    pub(super) fn resize_column(&mut self, x: f32) -> bool {
        let Some(drag) = &mut self.column_drag else {
            return false;
        };
        if x.is_finite() {
            let next = grid::snap(drag.initial + (x - drag.x));
            if drag.widths[drag.index] != next {
                drag.widths[drag.index] = next;
                self.rich
                    .preview_widths(drag.block, drag.changed().then(|| drag.widths.clone()));
            }
        }
        true
    }

    fn end_preview(&mut self) -> Option<Drag> {
        let drag = self.column_drag.take()?;
        self.rich.hover_divider(None);
        if !drag.changed() {
            return None;
        }
        self.rich.preview_widths(drag.block, None);
        self.layout_valid = false;
        Some(drag)
    }

    pub fn cancel_column_drag(&mut self) {
        self.end_preview();
    }

    pub fn finish_column_drag(&mut self) {
        let Some(drag) = self.end_preview() else {
            return;
        };
        if let Some((range, line, caret, anchor)) = grid::width_edit(
            self.text(),
            drag.start,
            Some(&drag.widths),
            self.caret(),
            self.cursor.anchor,
        ) {
            self.replace(range, &line, Cursor { caret, anchor });
            self.follow = false;
        }
    }

    pub(super) fn change_width(&mut self, command: &str) -> bool {
        let measured = if self.raw || !self.layout_valid {
            None
        } else {
            self.rich
                .table_span(self.caret())
                .map(|table| table.cols.as_ref())
        };
        let Some((range, line, caret, anchor)) = grid::menu_width(
            self.text(),
            self.caret(),
            self.cursor.anchor,
            command,
            measured,
        ) else {
            return false;
        };
        self.replace(range, &line, Cursor { caret, anchor });
        true
    }
}
