//! 插入面板内选择普通表格的尺寸。调整行列数只改变面板，点“插入”才编辑正文。

use super::*;
use crate::theme;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Size {
    rows: u8,
    cols: u8,
}

impl Default for Size {
    fn default() -> Self {
        Self { rows: 1, cols: 3 }
    }
}

impl Size {
    pub(super) fn adjust(&mut self, action: &str) {
        match action {
            "tableSize:lessRows" if self.rows > 1 => self.rows -= 1,
            "tableSize:moreRows" if self.rows < 20 => self.rows += 1,
            "tableSize:lessColumns" if self.cols > 1 => self.cols -= 1,
            "tableSize:moreColumns" if self.cols < 12 => self.cols += 1,
            _ => {}
        }
    }

    pub(super) fn draw(self, ui: &mut Ui, row: Rect, convert: bool) -> f32 {
        let action = if convert || self == Self::default() {
            "fmt:table".to_owned()
        } else {
            format!("fmt:table:{}x{}", self.rows, self.cols)
        };
        let title = if convert {
            "将所选文本转为表格"
        } else {
            "普通表格"
        };
        ui.hit(row, &action);
        if ui.hover(row) {
            ui.fill(row, theme::tint(), 10.);
        }
        ui.icon(
            Rect::new(row.x + 10., row.y + 10., 18., 18.),
            "table",
            theme::accent(),
        );
        ui.label(
            Rect::new(row.x + 40., row.y, row.w - 112., row.h),
            title,
            14.,
            theme::ink(),
        );
        ui.pill(
            Rect::new(row.right() - 64., row.y + 3., 62., 32.),
            &action,
            if convert { "转换" } else { "插入" },
            true,
        );
        if convert {
            return 40.;
        }
        let w = (row.w - 14.) / 2.;
        let left = Rect::new(row.x + 2., row.bottom() + 4., w, 32.);
        let right = Rect::new(row.right() - w - 2., left.y, w, left.h);
        stepper(
            ui,
            left,
            &format!("{} 行 + 表头", self.rows),
            (self.rows > 1).then_some("tableSize:lessRows"),
            (self.rows < 20).then_some("tableSize:moreRows"),
        );
        stepper(
            ui,
            right,
            &format!("{} 列", self.cols),
            (self.cols > 1).then_some("tableSize:lessColumns"),
            (self.cols < 12).then_some("tableSize:moreColumns"),
        );
        82.
    }
}

fn stepper(ui: &mut Ui, rect: Rect, label: &str, less: Option<&str>, more: Option<&str>) {
    ui.fill(rect, theme::muted().alpha(0.08), 16.);
    ui.center(rect.inset(29., 0.), label, 13., theme::ink());
    for (x, glyph, action) in [(rect.x, "−", less), (rect.right() - 32., "+", more)] {
        let button = Rect::new(x, rect.y, 32., 32.);
        let color = if let Some(id) = action {
            ui.hit(button, id);
            if ui.hover(button) {
                ui.fill(button, theme::tint(), 16.);
            }
            theme::accent()
        } else {
            theme::muted().alpha(0.45)
        };
        ui.center(button, glyph, 17., color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_buttons_stop_at_the_insert_limits() {
        let mut size = Size::default();
        for _ in 0..30 {
            size.adjust("tableSize:moreRows");
            size.adjust("tableSize:moreColumns");
        }
        assert_eq!((size.rows, size.cols), (20, 12));
        for _ in 0..30 {
            size.adjust("tableSize:lessRows");
            size.adjust("tableSize:lessColumns");
        }
        assert_eq!((size.rows, size.cols), (1, 1));
    }
}
