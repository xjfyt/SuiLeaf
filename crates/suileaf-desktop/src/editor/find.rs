//! 精确查找 Markdown 原文，不改变内容、历史与修订号。按需统计和定位，
//! 不为每个匹配项建表。关闭后保留正文选区，清除临时查询文本。

use plinth_render::{FontKind, Frame, Rect};
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, NamedKey};
use zeroize::{Zeroize, Zeroizing};

use super::{Cursor, Editor};
use crate::theme;

const LIMIT: usize = 512;

#[derive(Default)]
pub(super) struct Find {
    text: Zeroizing<String>,
    caret: usize,
    all: bool,
    index: usize,
    count: usize,
    area: Rect,
}

impl Find {
    fn write(&mut self, text: &str) {
        if self.all {
            self.text.zeroize();
            self.caret = 0;
            self.all = false;
        }
        let end = text.floor_char_boundary(text.len().min(LIMIT - self.text.len()));
        let part = Zeroizing::new(
            text[..end]
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>(),
        );
        self.text.insert_str(self.caret, &part);
        self.caret += part.len();
    }

    fn edit(&mut self, key: NamedKey) -> bool {
        use NamedKey::*;
        let prev = self.text[..self.caret]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.text[self.caret..]
            .graphemes(true)
            .next()
            .map_or(self.caret, |g| self.caret + g.len());
        match key {
            Backspace | Delete if self.all => self.write(""),
            Backspace => {
                self.text.replace_range(prev..self.caret, "");
                self.caret = prev;
            }
            Delete => self.text.replace_range(self.caret..next, ""),
            _ => {
                self.caret = match key {
                    Home => 0,
                    End => self.text.len(),
                    ArrowLeft if self.all => 0,
                    ArrowRight if self.all => self.text.len(),
                    ArrowLeft => prev,
                    ArrowRight => next,
                    _ => return false,
                };
                self.all = false;
                return false;
            }
        }
        true
    }

    // 非重叠匹配。允许同一行出现多次相同短语，向前与向后遵循一致顺序。
    fn locate(&mut self, body: &str, from: usize, step: i8) -> Option<Cursor> {
        if self.text.is_empty() {
            self.index = 0;
            self.count = 0;
            return None;
        }
        let (mut choice, mut first, mut last) = (None, None, None);
        self.count = 0;
        for (i, (at, _)) in body.match_indices(self.text.as_str()).enumerate() {
            self.count += 1;
            first.get_or_insert((i, at));
            last = Some((i, at));
            let accept = if step < 0 {
                at < from
            } else {
                choice.is_none() && (at > from || (step == 0 && at == from))
            };
            if accept {
                choice = Some((i, at));
            }
        }
        let (index, at) = choice.or(if step < 0 { last } else { first })?;
        self.index = index + 1;
        Some(Cursor {
            anchor: at,
            caret: at + self.text.len(),
        })
    }

    fn button(&self, i: usize) -> Rect {
        Rect::new(
            self.area.right() - 104.0 + 34.0 * i as f32,
            self.area.y + 3.0,
            32.0,
            30.0,
        )
    }

    pub(super) fn paint(&mut self, f: &mut Frame<'_>, area: Rect, ime: &str, focus: bool) -> Rect {
        self.area = Rect::new(area.x, area.y, area.w, 36.0);
        let bar = self.area;
        let input = Rect::new(bar.x + 12.0, bar.y + 4.0, (bar.w - 230.0).max(1.0), 28.0);
        let baseline = bar.y + 23.0;
        f.rounded(bar, theme::line(), 8.0);
        f.rounded(bar.inset(1.0, 1.0), theme::card(), 7.0);
        let prefix = &self.text[..self.caret];
        let suffix = &self.text[self.caret..];
        let width = f.measure(FontKind::Ui, 14.0, prefix);
        let pre = f.measure(FontKind::Ui, 14.0, ime);
        let x = input.x - (width + pre + 2.0 - input.w).max(0.0);
        if self.all && ime.is_empty() && !self.text.is_empty() {
            f.rect_clipped(
                Rect::new(x, bar.y + 7.0, width, 22.0),
                theme::tint(),
                3.0,
                input,
            );
        }
        if self.text.is_empty() && ime.is_empty() {
            f.text(
                FontKind::Ui,
                14.0,
                x + 2.0,
                baseline,
                "查找原文",
                theme::muted(),
                input,
            );
        } else {
            f.text(FontKind::Ui, 14.0, x, baseline, prefix, theme::ink(), input);
            f.text(
                FontKind::Ui,
                14.0,
                x + width,
                baseline,
                ime,
                theme::accent(),
                input,
            );
            f.text(
                FontKind::Ui,
                14.0,
                x + width + pre,
                baseline,
                suffix,
                theme::ink(),
                input,
            );
        }
        let cursor = Rect::new(x + width + pre, bar.y + 8.0, 1.5, 20.0);
        if focus && (!self.all || !ime.is_empty()) {
            f.rect_clipped(cursor, theme::accent(), 0.75, input);
        }
        let label = if self.text.is_empty() {
            String::new()
        } else if self.count == 0 {
            "无匹配".to_owned()
        } else {
            format!("{} / {}", self.index, self.count)
        };
        let size = f.measure(FontKind::Ui, 12.0, &label);
        f.text(
            FontKind::Ui,
            12.0,
            bar.right() - 114.0 - size,
            baseline,
            &label,
            theme::muted(),
            bar,
        );
        for (i, label) in ["↑", "↓", "×"].into_iter().enumerate() {
            let r = self.button(i);
            f.rounded(r, theme::panel(), 6.0);
            f.text(
                FontKind::Ui,
                16.0,
                r.x + 9.0,
                baseline,
                label,
                theme::accent(),
                r,
            );
        }
        cursor
    }
}

impl Editor {
    pub fn is_searching(&self) -> bool {
        self.find.is_some()
    }

    pub(super) fn open_find(&mut self) {
        self.menu.close();
        let mut find = Find::default();
        let sample = self.selection();
        if sample.len() <= LIMIT && !sample.contains(['\n', '\r']) {
            find.write(sample);
            find.all = true;
        }
        self.find = Some(find);
        self.locate(0);
    }

    fn locate(&mut self, step: i8) {
        if let Some(find) = self.find.as_mut()
            && let Some(hit) = find.locate(&self.body, self.cursor.range().start, step)
        {
            self.select(hit);
        }
    }

    pub(super) fn write_find(&mut self, text: &str) {
        if let Some(find) = self.find.as_mut() {
            self.marked.zeroize();
            if !text.is_empty() {
                find.write(text);
                self.locate(0);
            }
        }
    }

    pub(super) fn find_key(&mut self, key: &Key, command: bool, shift: bool) -> bool {
        match key {
            Key::Named(NamedKey::Escape) => self.find = None,
            Key::Named(NamedKey::Enter | NamedKey::F3) => self.locate(if shift { -1 } else { 1 }),
            Key::Named(k) => {
                if let Some(find) = self.find.as_mut()
                    && find.edit(*k)
                {
                    self.locate(0);
                }
            }
            Key::Character(c)
                if command && matches!(c.to_ascii_lowercase().as_str(), "a" | "f") =>
            {
                if let Some(find) = self.find.as_mut() {
                    find.all = true;
                    find.caret = find.text.len();
                }
            }
            _ => return command,
        }
        true
    }

    pub(super) fn find_click(&mut self, x: f32, y: f32) -> bool {
        let Some(find) = self.find.as_mut() else {
            return false;
        };
        if !find.area.contains(x, y) {
            self.find = None;
            return false;
        }
        self.marked.zeroize();
        if find.button(0).contains(x, y) {
            self.locate(-1);
        } else if find.button(1).contains(x, y) {
            self.locate(1);
        } else if find.button(2).contains(x, y) {
            self.find = None;
        } else {
            find.caret = find.text.len();
            find.all = true;
        }
        true
    }
}
