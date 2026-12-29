//! 斜杠命令采用局部触发和真实文本替换。忽略链接内的斜杠，Esc 会保留原始输入。

use plinth_render::{FontKind, Frame, Rect};
use winit::keyboard::NamedKey;

use super::{Cursor, Editor};
use crate::theme;

const OPTIONS: &[(&str, &str, &str)] = &[
    ("h1", "一级标题", "H1"),
    ("h2", "二级标题", "H2"),
    ("h3", "三级标题", "H3"),
    ("task", "待办清单", "[ ]"),
    ("table-note", "表格笔记", "▦"),
    ("table", "普通表格", "| |"),
    ("quote", "引用", "❝"),
    ("bullet", "无序列表", "•"),
    ("ordered", "有序列表", "1."),
    ("link", "超链接", "↗"),
    ("wiki", "笔记链接", "[[ ]]"),
    ("fence", "代码块", "< >"),
    ("math", "数学公式", "∑"),
    ("callout", "提示块", "!"),
    ("divider", "分隔线", "—"),
    ("footnote", "脚注", "[^]"),
    ("toc", "目录", "≡"),
];

#[derive(Default)]
pub(super) struct Menu {
    start: usize,
    items: Vec<usize>,
    selected: usize,
    cells: Vec<(Rect, usize)>,
    table_requested: bool,
}

impl Menu {
    pub(super) fn close(&mut self) {
        self.items.clear();
        self.cells.clear();
        self.selected = 0;
        self.table_requested = false;
    }

    pub(super) fn active(&self) -> bool {
        !self.items.is_empty()
    }

    pub(super) fn update(&mut self, source: &str, caret: usize) {
        self.close();
        let before = &source[..caret];
        // 斜杠后的最长查询为 24 字符。没有触发符时无需逐键逆向扫描长行。
        if !before
            .chars()
            .rev()
            .take(25)
            .any(|c| matches!(c, '/' | '／'))
        {
            return;
        }
        // 只看当前行，避免路径或代码中的分隔符干扰普通输入。
        let line = before.rsplit(['\n', '\r']).next().unwrap_or("");
        let Some(at) = plinth_markdown::paragraph::slash(line) else {
            return;
        };
        let Some(trigger) = line[at..]
            .chars()
            .next()
            .filter(|c| matches!(c, '/' | '／'))
        else {
            return;
        };
        if plinth_richtext::in_fence(ropey::Rope::from_str(before).lines()) {
            return;
        }
        self.start = caret - line.len() + at;
        let query = line[at + trigger.len_utf8()..].to_ascii_lowercase();
        for (i, &(name, label, _)) in OPTIONS.iter().enumerate() {
            if query == name || query == label {
                self.items.insert(0, i);
            } else if name.contains(&query) || label.contains(&query) {
                self.items.push(i);
            }
        }
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.cells
            .iter()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, index)| *index)
    }

    pub(super) fn paint(&mut self, f: &mut Frame<'_>, area: Rect, caret: Rect) {
        self.cells.clear();
        if !self.active() || area.h < 50.0 || area.w < 150.0 {
            return;
        }
        let count = self
            .items
            .len()
            .min(6)
            .min(((area.h - 16.0) / 32.0) as usize);
        let w = 220.0_f32.min(area.w);
        let h = count as f32 * 32.0 + 12.0;
        let x = caret.x.clamp(area.x, (area.right() - w).max(area.x));
        let y = if caret.bottom() + h + 6.0 < area.bottom() {
            caret.bottom() + 6.0
        } else {
            caret.y - h - 6.0
        }
        .clamp(area.y, (area.bottom() - h).max(area.y));
        let menu = Rect::new(x, y, w, h);
        f.within(area, |f| {
            f.rounded(Rect::new(x, y + 3.0, w, h), theme::ink().alpha(0.07), 10.0);
            f.rounded(menu, theme::line(), 10.0);
            f.rounded(menu.inset(1.0, 1.0), theme::card(), 9.0);
            let from = (self.selected + 1).saturating_sub(count);
            for (i, &item) in self.items.iter().enumerate().skip(from).take(count) {
                let row = Rect::new(x + 6.0, y + 6.0 + (i - from) as f32 * 32.0, w - 12.0, 32.0);
                let (_, label, icon) = OPTIONS[item];
                let accent = theme::accent();
                let ink = if self.selected == i {
                    f.rounded(row, theme::tint(), 6.0);
                    f.text(
                        FontKind::Ui,
                        13.0,
                        row.right() - 22.0,
                        row.y + 21.0,
                        "↵",
                        accent,
                        row,
                    );
                    accent
                } else {
                    theme::ink()
                };
                f.text(
                    FontKind::Ui,
                    12.0,
                    row.x + 10.0,
                    row.y + 21.0,
                    icon,
                    accent,
                    row,
                );
                f.text(
                    FontKind::Ui,
                    14.0,
                    row.x + 44.0,
                    row.y + 21.0,
                    label,
                    ink,
                    row,
                );
                self.cells.push((row, i));
            }
        });
    }
}

impl Editor {
    /// 斜杠菜单请求宿主选择表格笔记。需在当前输入事件后取走，最多一次。
    pub fn take_table_request(&mut self) -> bool {
        std::mem::take(&mut self.menu.table_requested)
    }

    pub(super) fn choose_command(&mut self, index: usize) {
        if let Some(&item) = self.menu.items.get(index) {
            let start = self.menu.start;
            self.menu.close();
            let name = OPTIONS[item].0;
            if name == "table-note" {
                // 取消选表时保留原文。确认后由宿主插入链接，一次替换整个命令。
                self.select(Cursor {
                    anchor: start,
                    caret: self.caret(),
                });
                self.menu.table_requested = true;
            } else {
                self.format(name, Some(start));
            }
        }
    }

    pub(super) fn menu_key(&mut self, key: &NamedKey) -> bool {
        let n = self.menu.items.len();
        if n == 0 {
            return false;
        }
        match key {
            NamedKey::Escape => self.menu.close(),
            NamedKey::ArrowDown => self.menu.selected = (self.menu.selected + 1) % n,
            NamedKey::ArrowUp => self.menu.selected = (self.menu.selected + n - 1) % n,
            NamedKey::Enter | NamedKey::Tab => self.choose_command(self.menu.selected),
            _ => return false,
        }
        true
    }
}
