//! 键盘导航与删除按扩展字素簇处理。组合字符、旗帜和家庭表情按一个单位移动。

use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, NamedKey};

use super::{Cursor, Editor};

impl Editor {
    /// 仅消费快捷键和编辑导航。返回 false 时由宿主继续投递文本事件。
    pub fn key(&mut self, key: &Key, command: bool, shift: bool, alt: bool) -> bool {
        use NamedKey::*;
        if self.column_drag.is_some() {
            self.cancel_column_drag();
            if matches!(key, Key::Named(Escape)) {
                return true;
            }
        }
        if self.filter.active() {
            return self.filter.key(key);
        }
        if !self.marked.is_empty() {
            return true;
        }
        if self.find.is_some() {
            return self.find_key(key, command, shift);
        }
        if let Key::Character(ch) = key {
            if !command || alt {
                return false;
            }
            let name = match (ch.to_ascii_lowercase().as_str(), shift) {
                ("z", true) | ("y", false) => "redo",
                ("z", false) => "undo",
                ("a", false) => "selectAll",
                ("b", false) => "bold",
                ("i", false) => "italic",
                ("k", false) => "link",
                ("e", false) => "source",
                ("f", true) => "filterTable",
                ("f", false) => "find",
                ("1", false) => "h1",
                ("2", false) => "h2",
                ("3", false) => "h3",
                ("7" | "&", true) => "ordered",
                ("8" | "*", true) => "bullet",
                ("9" | "(", true) => "task",
                _ => return false,
            };
            self.command(name);
            return true;
        }
        let Key::Named(k) = key else { return false };
        if !command && !alt && self.menu_key(k) {
            return true;
        }
        let word = alt || (command && !cfg!(target_os = "macos"));
        match k {
            Enter => self.enter(shift, command),
            Tab if !command => self.indent(shift),
            Backspace if command && shift => {
                self.command("deleteRow");
            }
            Delete | Backspace => self.erase(*k == Backspace, word, command && !word),
            Home | End => self.edge(*k == End, shift, command),
            ArrowLeft | ArrowRight if command && !word => self.edge(*k == ArrowRight, shift, false),
            ArrowLeft | ArrowRight => self.horizontal(*k == ArrowRight, shift, word),
            ArrowUp | ArrowDown if command => self.edge(*k == ArrowDown, shift, true),
            ArrowUp | ArrowDown | PageUp | PageDown => self.vertical(
                matches!(k, ArrowDown | PageDown),
                shift,
                matches!(k, PageUp | PageDown),
            ),
            Escape if !self.selection().is_empty() => self.jump(self.caret()),
            _ => return false,
        }
        true
    }

    fn adjacent(&self, right: bool, word: bool) -> usize {
        let pos = self.caret();
        let text = self.text();
        match (right, word) {
            (true, true) => text[pos..]
                .split_word_bound_indices()
                .find(|(_, part)| !part.trim().is_empty())
                .map_or(text.len(), |(at, part)| pos + at + part.len()),
            (false, true) => text[..pos]
                .split_word_bound_indices()
                .rev()
                .find(|(_, part)| !part.trim().is_empty())
                .map_or(0, |(at, _)| at),
            (true, false) => text[pos..]
                .graphemes(true)
                .next()
                .map_or(pos, |g| pos + g.len()),
            (false, false) => text[..pos]
                .graphemes(true)
                .next_back()
                .map_or(0, |g| pos - g.len()),
        }
    }

    fn horizontal(&mut self, right: bool, extend: bool, word: bool) {
        let range = self.cursor.range();
        let at = if !extend && !range.is_empty() {
            if right { range.end } else { range.start }
        } else {
            let adjacent = self.adjacent(right, word);
            if !self.raw && self.layout_valid && !word {
                self.rich.horizontal(self.caret(), adjacent, right)
            } else {
                adjacent
            }
        };
        self.move_to(at, extend);
    }

    fn edge(&mut self, end: bool, extend: bool, document: bool) {
        let target = if document {
            if end { self.body.len() } else { 0 }
        } else if self.layout_valid
            && !self.raw
            && let Some(at) = self.rich.edge(self.caret(), end)
        {
            at
        } else {
            let line = self.line_at(self.caret());
            if end { line.end } else { line.start }
        };
        self.move_to(target, extend);
    }

    fn vertical(&mut self, down: bool, extend: bool, page: bool) {
        let target = if !self.layout_valid {
            None
        } else if self.raw {
            self.source.vertical(self.caret(), down, self.goal_x, page)
        } else {
            self.rich.vertical(self.caret(), down, self.goal_x, page)
        };
        if let Some((at, x)) = target {
            self.move_to(at, extend);
            self.goal_x = Some(x);
        } else {
            // 首次绘制前或输入后尚未排版时，仍然可以按原文行移动。
            let line = self.line_at(self.caret());
            let col = self.body[line.start..self.caret()].graphemes(true).count();
            let adjacent = if down {
                let rest = &self.body[line.end..];
                if rest.is_empty() {
                    return self.edge(true, extend, true);
                }
                line.end + if rest.starts_with("\r\n") { 2 } else { 1 }
            } else {
                if line.start == 0 {
                    return self.edge(false, extend, true);
                }
                line.start
                    - if self.body[..line.start].ends_with("\r\n") {
                        2
                    } else {
                        1
                    }
            };
            let next = self.line_at(adjacent);
            let dest = self.body[next.clone()]
                .grapheme_indices(true)
                .nth(col)
                .map_or(next.end, |(at, _)| next.start + at);
            self.move_to(dest, extend);
        }
    }

    fn erase(&mut self, back: bool, word: bool, line_edge: bool) {
        let mut range = self.cursor.range();
        let update_menu = self.menu.active();
        if range.is_empty() {
            if !word && !line_edge && self.structural_delete(back) {
                return;
            }
            let caret = self.caret();
            let other = if line_edge {
                let line = self.line_at(caret);
                if back { line.start } else { line.end }
            } else {
                self.adjacent(!back, word)
            };
            range = caret.min(other)..caret.max(other);
        }
        self.replace(range.clone(), "", Cursor::point(range.start));
        if update_menu {
            self.menu.update(&self.body, self.cursor.caret);
        }
    }
}
