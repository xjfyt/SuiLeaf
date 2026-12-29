//! 普通 Markdown 表格的列宽与交互几何。预览只改排版输入，松手时再由编辑器登记正文替换。

use std::collections::{HashMap, HashSet};

use plinth_markdown::{Block, Markdown, cells};
use plinth_render::{Frame, Rect};
use plinth_richtext::{TableHit, table::cell_coords};
use zeroize::Zeroizing;

use super::{Palette, Rich};
use crate::editor::grid;

#[derive(Default)]
pub(super) struct Widths {
    pub(super) values: HashMap<usize, Vec<f32>>,
    pub(super) revision: u64,
    pub(super) editable: HashSet<usize>,
    saved: Option<(usize, Option<Vec<f32>>)>,
}

impl Widths {
    /// 块编号只在同一解析快照内有效。仅识别顶层管道表，跳过 HTML、属性表和嵌套表格。
    pub(super) fn settle(&mut self, source: &str, parsed: &Markdown) {
        self.values.clear();
        self.editable.clear();
        self.saved = None;
        self.revision = self.revision.wrapping_add(1);
        for (index, (block, range)) in parsed.blocks.iter().zip(&parsed.ranges).enumerate() {
            if matches!(block, Block::Table(..))
                && let Some(raw) = source.get(range.clone())
                && raw.lines().nth(1).is_some_and(cells::is_delimiter)
            {
                self.editable.insert(index);
                if let Some(widths) = grid::widths(raw) {
                    self.values.insert(index, widths);
                }
            }
        }
    }

    fn preview(&mut self, block: usize, widths: Option<Vec<f32>>) {
        if let Some((index, original)) = self.saved.take() {
            if let Some(widths) = original {
                self.values.insert(index, widths);
            } else {
                self.values.remove(&index);
            }
        }
        if let Some(widths) = widths.filter(|_| self.editable.contains(&block)) {
            self.saved = Some((block, self.values.insert(block, widths)));
        }
        self.revision = self.revision.wrapping_add(1);
    }
}

// 鼠标指针、点击和高亮都用同一组分隔线，按实际列宽累计，避免缩放或横向滚动后错位。
// 与 Plinth 的 col_resize_at 对齐，左右各五像素，表头顶部六像素留给选区。
fn dividers(hit: &TableHit, area: Rect) -> impl Iterator<Item = (usize, f32, Rect)> + '_ {
    let mut x = hit.rect.x;
    let top = (hit.rect.y + 6.0).max(hit.visible.y);
    let height = hit.visible.bottom() - top;
    hit.cols
        .iter()
        .enumerate()
        .filter_map(move |(col, &width)| {
            x += width;
            if x < hit.visible.x || x > hit.visible.right() || height <= 0.0 {
                return None;
            }
            let zone = Rect::new(x - 5.0, top, 10.0, height).intersect(area);
            Some((col, x, zone))
        })
}

impl Rich {
    /// 查找当前帧中包含指定原文字节偏移的表格，供菜单读取实际排版列宽。
    pub(in crate::editor) fn table_span(&self, at: usize) -> Option<&TableHit> {
        self.tables.iter().find(|t| {
            t.range.contains(&at) || (t.range.end == at && at == self.doc.rope.len_bytes())
        })
    }

    /// 将窗口坐标定位到表格和分隔线左侧的列号，从零开始。
    pub(in crate::editor) fn table_divider(&self, x: f32, y: f32) -> Option<(&TableHit, usize)> {
        self.tables.iter().find_map(|hit| {
            dividers(hit, self.area)
                .find(|(_, _, zone)| zone.contains(x, y))
                .map(|(col, _, _)| (hit, col))
        })
    }

    /// 追加当前可见的分隔线命中区，用于窗口系统切换水平拖拽指针。
    pub(in crate::editor) fn column_zones(&self, target: &mut Vec<Rect>) {
        for hit in &self.tables {
            target.extend(dividers(hit, self.area).map(|(_, _, zone)| zone));
        }
    }

    /// 指针离开正文时传 None。仅分隔线目标变更才重绘。
    pub(in crate::editor) fn hover_divider(&mut self, pointer: Option<(f32, f32)>) -> bool {
        let hovered = pointer
            .and_then(|(x, y)| self.table_divider(x, y))
            .map(|(hit, col)| (hit.block, col));
        let changed = self.hovered != hovered;
        self.hovered = hovered;
        changed
    }

    /// 拖拽不写入 Markdown。结束或取消传 None，还原解析快照指定的列宽。
    pub(in crate::editor) fn preview_widths(&mut self, block: usize, widths: Option<Vec<f32>>) {
        self.doc.widths.preview(block, widths);
    }

    pub(super) fn draw_divider(&self, frame: &mut Frame<'_>, palette: &Palette) {
        let Some((block, col)) = self.hovered else {
            return;
        };
        let Some(hit) = self.tables.iter().find(|t| t.block == block) else {
            return;
        };
        let Some((_, x, _)) = dividers(hit, self.area).find(|(c, ..)| *c == col) else {
            return;
        };
        let top = hit.visible.y;
        let height = hit.visible.h;
        let accent = palette.accent;
        frame.rect_clipped(
            Rect::new(x - 3.5, top, 8.0, height),
            accent.alpha(0.14),
            4.0,
            self.area,
        );
        frame.rect_clipped(
            Rect::new(x - 0.75, top, 2.5, height),
            accent,
            1.25,
            self.area,
        );
    }

    /// 空白单元格可能没有文本绘制项。若命中到邻列，只读取当前行并定位到对应单元格。
    pub(super) fn cell_byte(&self, x: f32, y: f32, byte: Option<usize>) -> Option<usize> {
        let hit = self.tables.iter().find(|t| t.visible.contains(x, y))?;
        let (row, col) = cell_coords(hit, x, y)?;
        let rope = &self.doc.rope;
        // Markdown 表头与数据行之间还有一行分隔符。
        let line = rope.byte_to_line(hit.range.start) + row + usize::from(row > 0);
        let source = rope.get_line(line)?;
        let start = rope.line_to_byte(line);
        if start >= hit.range.end {
            return None;
        }
        let raw = Zeroizing::new(source.to_string());
        let cells = cells::cells(
            self.doc.session.parse_options,
            raw.trim_end_matches(['\r', '\n']),
        );
        let cell = cells.get(col)?;
        let bounds = start + cell.segment.start..=start + cell.segment.end;
        Some(
            byte.filter(|b| bounds.contains(b))
                .unwrap_or(start + cell.content.start),
        )
    }
}
