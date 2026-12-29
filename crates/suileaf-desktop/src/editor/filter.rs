//! 普通表格的临时只读视图。仅保存当前表格文本和经过筛选的行索引，
//! 不修改编辑器正文、修订或撤销栈，关闭时销毁该副本。

mod paint;

use plinth_render::Rect;
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, NamedKey};
use zeroize::{Zeroize, Zeroizing};

use super::grid::Preview;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Column(usize),
    Ascending,
    Descending,
    Reset,
    Close,
    Left,
    Right,
    Position(usize), // UTF-8 byte in query
}

#[derive(Default)]
pub(super) struct Filter {
    table: Preview,
    visible: Vec<usize>, // 原始行号，0 为第一条数据
    totals: Vec<String>, // 按表头列序，仅统计匹配行
    column: usize,
    sort: Option<bool>, // Some(true) 升序，Some(false) 降序
    query: Zeroizing<String>,
    cursor: usize,             // 查询字符串中 UTF-8 字节偏移
    marked: Zeroizing<String>, // 预编辑，视觉上插入 cursor 处
    dx: f32,                   // 横向内容已滚动距离，向右为正
    dy: f32,
    max_x: f32,                // paint 时更新且令 dx = dx.clamp(0., max_x)
    max_y: f32,                // 同上
    cell_width: f32,           // paint 时更新用于水平按列翻页
    hits: Vec<(Rect, Action)>, // paint 时清空并注册可点控件，点击由后往前命中
}

const QUERY_LIMIT: usize = 512;

impl Drop for Filter {
    fn drop(&mut self) {
        self.totals.zeroize();
    }
}

impl Filter {
    /// 切换视图前重新从光标所在表格提取数据，未命中时清除旧状态。
    pub(super) fn open(&mut self, source: &str, caret: usize) -> bool {
        *self = Self::default();
        let Some(table) = Preview::open(source, caret) else {
            return false;
        };
        self.column = table.selected;
        self.table = table;
        self.refresh();
        true
    }

    /// 打开期间键盘、剪贴板和滚动事件均应交给预览层。
    pub(super) fn active(&self) -> bool {
        !self.table.headers.is_empty()
    }

    fn refresh(&mut self) {
        self.visible = self.table.filter(self.column, &self.query, self.sort);
        self.totals.zeroize();
        self.totals = self.table.totals(&self.visible);
        self.dy = 0.;
    }

    fn previous(&self) -> usize {
        self.query[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        self.query[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.query.len(), |g| self.cursor + g.len())
    }

    /// 由宿主转发文字，所有导航命令在预览内消费，不继续向正文传播。
    pub(super) fn key(&mut self, key: &Key) -> bool {
        if !self.active() {
            return false;
        }
        match key {
            Key::Named(NamedKey::Escape) => self.perform(Action::Close),
            _ if !self.marked.is_empty() => {}
            Key::Named(NamedKey::Backspace) if self.cursor > 0 => {
                let previous = self.previous();
                self.query.replace_range(previous..self.cursor, "");
                self.cursor = previous;
                self.refresh();
            }
            Key::Named(NamedKey::Delete) if self.cursor < self.query.len() => {
                let next = self.next();
                self.query.replace_range(self.cursor..next, "");
                self.refresh();
            }
            Key::Named(NamedKey::Tab) => {
                self.perform(Action::Column((self.column + 1) % self.table.headers.len()));
                self.cell_width = 0.;
            }
            Key::Named(NamedKey::Home) => self.cursor = 0,
            Key::Named(NamedKey::End) => self.cursor = self.query.len(),
            Key::Named(NamedKey::ArrowLeft) => self.cursor = self.previous(),
            Key::Named(NamedKey::ArrowRight) => self.cursor = self.next(),
            Key::Named(NamedKey::ArrowDown) => self.scroll(0., 36.),
            Key::Named(NamedKey::ArrowUp) => self.scroll(0., -36.),
            Key::Named(NamedKey::PageDown) => self.scroll(0., 220.),
            Key::Named(NamedKey::PageUp) => self.scroll(0., -220.),
            Key::Character(_) | Key::Named(NamedKey::Space) => return false,
            _ => {}
        }
        true
    }

    /// 插入已提交的单行查询内容。超长输入按字符边界截断。
    pub(super) fn insert(&mut self, text: &str) {
        self.marked.zeroize();
        if !self.active() || text.is_empty() {
            return;
        }
        let end = text.floor_char_boundary((QUERY_LIMIT - self.query.len()).min(text.len()));
        let clean = Zeroizing::new(
            text[..end]
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>(),
        );
        self.query.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        self.refresh();
    }

    /// 输入法组词内容只参与绘制，提交后才更新筛选结果。
    pub(super) fn preedit(&mut self, text: &str) {
        self.marked.zeroize();
        if self.active() {
            self.marked
                .push_str(&text[..text.floor_char_boundary(QUERY_LIMIT.min(text.len()))]);
        }
    }

    /// 命中最近绘制的控件，坐标与编辑器逻辑像素一致。
    pub(super) fn click(&mut self, x: f32, y: f32) {
        if let Some((_, action)) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)) {
            self.perform(*action);
        }
    }

    fn perform(&mut self, action: Action) {
        self.marked.zeroize();
        match action {
            Action::Close => {
                *self = Self::default();
                return;
            }
            Action::Left | Action::Right => {
                let step = if action == Action::Left { -1. } else { 1. };
                self.scroll(step * self.cell_width, 0.);
                return;
            }
            Action::Position(at) => {
                self.cursor = self.query.floor_char_boundary(at.min(self.query.len()));
                return;
            }
            Action::Column(index) if index < self.table.headers.len() => self.column = index,
            Action::Column(_) => return,
            Action::Ascending => {
                self.sort = if self.sort == Some(true) {
                    None
                } else {
                    Some(true)
                }
            }
            Action::Descending => {
                self.sort = if self.sort == Some(false) {
                    None
                } else {
                    Some(false)
                }
            }
            Action::Reset => {
                self.cursor = 0;
                self.query.zeroize();
                self.sort = None;
            }
        }
        self.refresh();
    }

    /// 正值向右、向下查看，限制在最近一次绘制确定的内容范围内。
    pub(super) fn scroll(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.dx = (self.dx + dx).clamp(0., self.max_x.max(0.));
            self.dy = (self.dy + dy).clamp(0., self.max_y.max(0.));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "前文\n\n| 项目 | 数值 |\n| --- | --- |\n| 出行 | 10 |\n| 出版 | 2.1 |\n| 餐饮 | 0 |\n| 空 |  |\n\n后文";

    #[test]
    fn ime_requires_commit_and_reset_restores_all_rows() {
        let mut filter = Filter::default();
        assert!(filter.open(TABLE, TABLE.find("项目").unwrap()));
        filter.preedit("chu");
        assert_eq!(filter.visible, [0, 1, 2, 3]);
        filter.insert("出");
        assert_eq!(filter.visible, [0, 1]);
        assert_eq!(filter.totals[1], "合计 12.1");
        filter.perform(Action::Reset);
        assert_eq!(filter.visible, [0, 1, 2, 3]);
        assert!(filter.totals[0].is_empty());
        filter.key(&Key::Named(NamedKey::Escape));
        assert!(!filter.active());
        assert!(filter.table.rows.is_empty());
    }

    #[test]
    fn preview_sorts_numbers_and_keeps_blanks_last() {
        let mut filter = Filter::default();
        assert!(filter.open(TABLE, TABLE.find("10").unwrap()));
        filter.perform(Action::Ascending);
        assert_eq!(filter.visible, [2, 1, 0, 3]);
        filter.perform(Action::Descending);
        assert_eq!(filter.visible, [0, 1, 2, 3]);
        assert!(filter.key(&Key::Named(NamedKey::Tab)));
        assert_eq!(filter.column, 0);
        filter.insert("不存在");
        assert!(filter.visible.is_empty());
        filter.perform(Action::Reset);
        assert_eq!(filter.visible, [0, 1, 2, 3]);
        assert!(!filter.open(TABLE, 0));
        assert!(!filter.active());
    }

    #[test]
    fn query_edits_whole_graphemes_and_stays_local() {
        let mut filter = Filter::default();
        assert!(filter.open(TABLE, TABLE.find("餐饮").unwrap()));
        filter.insert("出👩‍🔧版");
        filter.key(&Key::Named(NamedKey::ArrowLeft));
        filter.key(&Key::Named(NamedKey::Backspace));
        assert_eq!(filter.query.as_str(), "出版");
        assert_eq!(filter.visible, [1]);
        filter.key(&Key::Named(NamedKey::Delete));
        assert_eq!(filter.visible, [0, 1]);
        filter.insert(&"语".repeat(QUERY_LIMIT));
        assert!(filter.query.len() <= QUERY_LIMIT);
        assert!(filter.query.is_char_boundary(filter.cursor));
    }

    #[test]
    fn filter_uses_case_insensitive_substrings_and_exact_decimal_totals() {
        let doc = "|  | 单价 |\n|---|---|\n| Cafe | 0.1 |\n| CAFETERIA | 0.2 |\n| 小店 | 3 元 |";
        let mut filter = Filter::default();
        assert!(filter.open(doc, 2));
        assert_eq!(filter.table.headers[0].as_str(), "第 1 列");
        assert!(filter.totals[1].is_empty());
        filter.insert("cAfE");
        assert_eq!(filter.visible, [0, 1]);
        assert_eq!(filter.totals[1], "合计 0.3");
    }

    #[test]
    fn scrolling_clamps_to_both_axes_and_stale_hits_are_discarded_on_close() {
        let mut filter = Filter::default();
        assert!(filter.open(TABLE, TABLE.find("项目").unwrap()));
        filter.max_x = 10.;
        filter.max_y = 65.;
        filter.scroll(110., 220.);
        assert_eq!((filter.dx, filter.dy), (10., 65.));
        filter.scroll(-120., -20.);
        assert_eq!((filter.dx, filter.dy), (0., 45.));
        let hit = Rect::new(0., 0., 36., 36.);
        filter.hits.push((hit, Action::Close));
        filter.click(24., 24.);
        assert!(!filter.active());
        assert!(filter.hits.is_empty());
    }
}
