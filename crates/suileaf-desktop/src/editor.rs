//! 桌面编辑会话。两种视图共享 Markdown 原文、字节选区和撤销历史。
//! 渲染或输入法预编辑均不写入正文。只有一次完整替换会推进 revision。

mod columns;
mod commands;
mod filter;
mod find;
mod grid;
mod history;
mod input;
mod menu;
mod reading;
mod rich;
mod source;

use std::{cell::OnceCell, ops::Range};

pub(crate) use grid::TableContext;
use plinth_render::{Frame, Rect};
pub(crate) use reading::ReadingPosition;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Cursor {
    caret: usize,
    anchor: usize,
}

impl Cursor {
    fn point(caret: usize) -> Self {
        Self {
            caret,
            anchor: caret,
        }
    }

    fn range(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn clamped(self, text: &str) -> Self {
        let snap = |at: usize| {
            let at = text.floor_char_boundary(at.min(text.len()));
            let mut cursor = GraphemeCursor::new(at, text.len(), true);
            if cursor.is_boundary(text, 0) == Ok(false) {
                cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
            } else {
                at
            }
        };
        let caret = snap(self.caret);
        if self.caret == self.anchor {
            return Self::point(caret);
        }
        Self {
            caret,
            anchor: snap(self.anchor),
        }
    }
}

/// 此对象只属于一次打开操作。用 load 或直接丢弃对象来结束会话。
#[derive(Default)]
pub struct Editor {
    body: Zeroizing<String>,
    cursor: Cursor,
    history: history::History,
    revision: u64,
    marked: Zeroizing<String>,
    raw: bool,
    source: source::Source,
    rich: rich::Rich,
    area: Rect,
    layout_valid: bool,
    offset: f32,
    follow: bool,
    goal_x: Option<f32>,
    menu: menu::Menu,
    filter: filter::Filter,
    find: Option<find::Find>,
    selection_stats: OnceCell<Option<Zeroizing<String>>>,
    suppress_drag: bool,
    thumb_grab: Option<f32>,
    column_drag: Option<columns::Drag>,
}

impl Editor {
    /// 替换整份文档，保留输入原有的行尾并清空所有选区、撤销和图像缓存。
    pub fn load(&mut self, body: &str) {
        *self = Self::default();
        self.body.push_str(body);
    }

    pub fn text(&self) -> &str {
        self.body.as_str()
    }

    /// 当前打开会话中的内容修订数，撤销和重做同样会推进此值。
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_source(&self) -> bool {
        self.raw
    }

    pub fn caret(&self) -> usize {
        self.cursor.caret
    }

    pub fn selection(&self) -> &str {
        if self.filter.active() || self.find.is_some() {
            return "";
        }
        &self.body[self.cursor.range()]
    }

    /// 仅统计当前选择所在的普通 Markdown 表格。
    pub fn table_summary(&self) -> Option<String> {
        if self.filter.active() || self.cursor.caret == self.cursor.anchor {
            return None;
        }
        self.selection_stats
            .get_or_init(|| {
                grid::summary(self.text(), self.caret(), self.cursor.anchor).map(Zeroizing::new)
            })
            .as_ref()
            .map(|summary| summary.as_str().to_owned())
    }

    /// 标题来自解析后的实际块，代码中的井号不会变成导航项。
    pub fn headings(&self) -> Vec<(usize, String)> {
        let doc = plinth_markdown::parse(self.text());
        doc.blocks
            .into_iter()
            .zip(doc.ranges)
            .filter_map(|(block, range)| {
                if let plinth_markdown::Block::Heading(_, text) = block {
                    Some((range.start, text.text))
                } else {
                    None
                }
            })
            .collect()
    }

    /// 移动到原文偏移，越界位置夹到文末，落在字素内部时向前取整。
    pub fn jump(&mut self, byte: usize) {
        self.filter = filter::Filter::default();
        self.find = None;
        self.select(Cursor::point(byte));
    }

    fn select(&mut self, cursor: Cursor) {
        self.cancel_column_drag();
        self.selection_stats.take();
        self.thumb_grab = None;
        self.cursor = cursor.clamped(self.text());
        self.follow = true;
        self.goal_x = None;
        self.menu.close();
        self.marked.zeroize();
    }

    fn move_to(&mut self, caret: usize, extend: bool) {
        let anchor = if extend { self.cursor.anchor } else { caret };
        self.select(Cursor { caret, anchor });
    }

    pub fn set_table_titles(&mut self, titles: Option<&crate::tree::TableTitles>) {
        if self.rich.set_table_titles(titles) {
            self.layout_valid = false;
        }
    }

    /// 仅使用宿主明确传入的已授权像素。编辑器无权自行读取路径或请求网络。
    pub fn set_image(&mut self, id: &str, width: u32, height: u32, rgba: Vec<u8>) {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if width > 0 && height > 0 && expected == Some(rgba.len()) {
            self.rich.set_image(id, width, height, rgba);
            self.layout_valid = false;
        }
    }

    /// 绘制正文并返回当前光标的位置，宿主用它锚定输入法候选窗。
    pub fn paint(&mut self, frame: &mut Frame<'_>, area: Rect, focused: bool) -> Rect {
        self.area = area;
        if area.w < 2.0 || area.h < 2.0 {
            self.layout_valid = false;
            return area;
        }
        if !focused {
            self.cancel_column_drag();
            self.marked.zeroize();
            self.menu.close();
        }
        if self.filter.active() {
            return frame.within(area, |f| self.filter.paint(f, area, focused));
        }
        let find_cursor = self
            .find
            .as_mut()
            .map(|find| frame.within(area, |f| find.paint(f, area, &self.marked, focused)));
        let (focused, area) = if let Some(cursor) = find_cursor {
            if area.h < 48.0 {
                return cursor;
            }
            (
                false,
                Rect::new(area.x, area.y + 44.0, area.w, area.h - 44.0),
            )
        } else {
            (focused, area)
        };
        self.area = area;
        let Cursor { caret, anchor } = self.cursor;
        let follow = std::mem::take(&mut self.follow);
        let cursor = frame.within(area, |frame| {
            if self.raw {
                self.source.paint(
                    frame,
                    area,
                    &self.body,
                    self.revision,
                    caret,
                    anchor,
                    focused,
                    &self.marked,
                    &mut self.offset,
                    follow,
                )
            } else {
                self.rich.paint(
                    frame,
                    area,
                    &self.body,
                    caret,
                    anchor,
                    focused,
                    &self.marked,
                    &mut self.offset,
                    follow,
                )
            }
        });
        self.layout_valid = true;
        if let Some(thumb) = self.thumb() {
            frame.rect_clipped(thumb, crate::theme::muted().alpha(0.46), 1.5, area);
        }
        if focused && self.marked.is_empty() {
            self.menu.paint(frame, area, cursor);
        }
        find_cursor.unwrap_or(cursor)
    }

    /// 按逻辑像素滚动；正数使下方内容进入视口。
    pub fn scroll(&mut self, dy: f32) {
        if !dy.is_finite() {
            return;
        }
        if self.filter.active() {
            self.filter.scroll(0.0, dy);
            return;
        }
        self.follow = false;
        self.menu.close();
        self.offset = (self.offset + dy).clamp(0.0, self.limit());
    }

    fn limit(&self) -> f32 {
        if self.raw {
            self.source.max_scroll()
        } else {
            self.rich.max_scroll()
        }
        .max(0.0)
    }

    fn thumb(&self) -> Option<Rect> {
        let limit = self.limit();
        let area = self.area;
        if !self.layout_valid || area.h <= 30.0 || limit <= 0.0 {
            return None;
        }
        let height = (area.h * area.h / (limit + area.h)).max(24.0);
        let y = area.y + (area.h - height) * self.offset / limit;
        Some(Rect::new(area.right() - 4.0, y, 3.0, height))
    }

    fn on_track(&self, x: f32, y: f32) -> bool {
        self.area.contains(x, y) && x >= self.area.right() - 8.0 && self.thumb().is_some()
    }

    fn drag_thumb(&mut self, y: f32) {
        if let Some(grab) = self.thumb_grab
            && let Some(thumb) = self.thumb()
        {
            self.follow = false;
            let track = (self.area.h - thumb.h).max(1.0);
            self.offset = ((y - self.area.y - grab) / track).clamp(0.0, 1.0) * self.limit();
        }
    }

    /// 横向滚动指针下的宽表。表格以外返回 false。
    pub fn scroll_table(&mut self, x: f32, y: f32, dx: f32) -> bool {
        if self.filter.active() {
            self.filter.scroll(dx, 0.0);
            return true;
        }
        !self.raw && self.layout_valid && dx.is_finite() && self.rich.scroll_table(x, y, dx)
    }

    pub fn has_menu(&self) -> bool {
        self.filter.active()
            || self.find.is_some()
            || (self.menu.active() && self.marked.is_empty())
    }

    pub fn composing(&self) -> bool {
        !self.marked.is_empty()
    }

    pub fn is_filtering(&self) -> bool {
        self.filter.active()
    }

    fn can_activate(&self, x: f32, y: f32) -> bool {
        !self.has_menu()
            && !self.composing()
            && self.layout_valid
            && !self.raw
            && !self.on_track(x, y)
    }

    /// 只报告命中的链接，是否允许导航由宿主按笔记权限决定。
    pub fn link_at(&self, x: f32, y: f32) -> Option<String> {
        self.can_activate(x, y)
            .then(|| self.rich.link(x, y))
            .flatten()
    }

    /// 单击表格笔记卡片时返回原始 ID。普通链接、源码、输入法和浮层均不导航。
    pub fn table_at(&self, x: f32, y: f32) -> Option<String> {
        self.can_activate(x, y)
            .then(|| self.rich.table_at(x, y))
            .flatten()
    }

    fn hit(&self, x: f32, y: f32) -> usize {
        let raw = if self.raw {
            self.source.hit(x, y)
        } else {
            self.rich.hit(x, y)
        };
        self.body.floor_char_boundary(raw.min(self.body.len()))
    }

    /// 右键命中实际高亮时保留原选区，在空白处则只移动插入点。
    /// 不调用 click，避免切换待办、折叠段落或执行斜杠菜单。
    pub fn prepare_context(&mut self, x: f32, y: f32) -> bool {
        if self.composing()
            || self.has_menu()
            || !self.layout_valid
            || !self.area.contains(x, y)
            || self.on_track(x, y)
        {
            return false;
        }
        self.suppress_drag = true;
        self.thumb_grab = None;
        let range = self.cursor.range();
        let selected = !range.is_empty()
            && if self.raw {
                self.source.selected_at(range, x, y)
            } else {
                self.rich.selected_at(range, x, y)
            };
        if !selected {
            self.move_to(self.hit(x, y), false);
            self.follow = false;
        }
        true
    }

    /// 单击定位、双击选词、三击选择当前段。交互控件被命中时不启动拖选。
    pub fn click(&mut self, x: f32, y: f32, shift: bool, count: u8) {
        self.cancel_column_drag();
        self.suppress_drag = true;
        self.thumb_grab = None;
        if self.filter.active() {
            self.filter.click(x, y);
            return;
        }
        if self.find_click(x, y) {
            return;
        }
        if !self.layout_valid || !self.area.contains(x, y) {
            return;
        }
        if let Some(index) = self.menu.hit(x, y) {
            self.choose_command(index);
            return;
        }
        self.menu.close();
        if self.on_track(x, y)
            && let Some(thumb) = self.thumb()
        {
            self.thumb_grab = Some(if y >= thumb.y && y < thumb.bottom() {
                y - thumb.y
            } else {
                thumb.h * 0.5
            });
            self.drag_thumb(y);
            return;
        }
        if !self.raw && !shift {
            if self.start_column_drag(x, y) {
                return;
            }
            if self.rich.toggle_at(x, y) {
                self.layout_valid = false;
                return;
            }
            if let Some(at) = self.rich.task_at(x, y) {
                let toggle = match self.body.get(at..at.saturating_add(3)) {
                    Some("[ ]") => Some("x"),
                    Some("[x]" | "[X]") => Some(" "),
                    _ => None,
                };
                if let Some(mark) = toggle {
                    self.replace(at + 1..at + 2, mark, self.cursor);
                    self.follow = false;
                    return;
                }
            }
        }
        let at = self.hit(x, y);
        if shift || count < 2 {
            self.suppress_drag = false;
            self.move_to(at, shift);
        } else {
            let line = self.line_at(at);
            let span = if count == 2 {
                self.body[line.clone()]
                    .split_word_bound_indices()
                    .map(|(i, part)| line.start + i..line.start + i + part.len())
                    .find(|part| part.contains(&at) || (at == line.end && part.end == at))
                    .unwrap_or(line)
            } else {
                line
            };
            self.select(Cursor {
                anchor: span.start,
                caret: span.end,
            });
        }
        self.follow = false;
    }

    pub fn drag(&mut self, x: f32, y: f32) {
        if self.resize_column(x) {
            return;
        }
        if self.thumb_grab.is_some() && !self.filter.active() {
            self.drag_thumb(y);
            return;
        }
        if self.filter.active() || self.suppress_drag || !self.layout_valid {
            return;
        }
        let edge = y.clamp(self.area.y, self.area.bottom() - 1.0);
        self.move_to(self.hit(x, edge), true);
        self.scroll((y - edge).clamp(-32.0, 32.0));
    }

    /// 预编辑文本留在视图中，直到宿主明确提交或取消。
    pub fn preedit(&mut self, text: &str) {
        if !text.is_empty() {
            self.cancel_column_drag();
        }
        if self.filter.active() {
            self.filter.preedit(text);
            return;
        }
        self.marked.zeroize();
        self.marked.push_str(text);
        self.follow = true;
    }

    /// 普通键入和一次输入法提交共用此入口，整段一次撤销。
    pub fn insert(&mut self, text: &str) {
        if self.find.is_some() {
            return self.write_find(text);
        }
        if self.filter.active() {
            self.filter.insert(text);
            return;
        }
        self.marked.zeroize();
        if text.is_empty() {
            return;
        }
        self.write(text);
        if !self.raw && text.len() <= 100 {
            self.menu.update(&self.body, self.cursor.caret);
        }
    }

    pub fn cut(&mut self) -> String {
        let content = self.selection().to_owned();
        if !content.is_empty() {
            self.write("");
        }
        content
    }

    /// 粘贴表格区域时整次操作都可撤销，普通文本按原样保留。
    pub fn paste(&mut self, text: &str) {
        if self.find.is_some() {
            return self.write_find(text);
        }
        if self.filter.active() {
            self.filter.insert(text);
            return;
        }
        if text.is_empty() {
            return;
        }
        if !self.raw && self.grid("paste", text) {
            return;
        }
        self.write(text);
    }

    /// 以 UTF-8 字节范围替换一段原文，并将光标放在末尾。无效选区、组词和
    /// 查找状态下保持原样。整次替换可一次撤销。
    pub fn replace_range(&mut self, range: Range<usize>, text: &str) -> bool {
        if self.composing()
            || self.filter.active()
            || self.find.is_some()
            || self.body.get(range.clone()).is_none()
        {
            return false;
        }
        let after = Cursor::point(range.start + text.len());
        self.replace(range, text, after);
        true
    }

    fn write(&mut self, text: &str) {
        let range = self.cursor.range();
        let cursor = Cursor::point(range.start + text.len());
        self.replace(range, text, cursor);
    }

    fn line_at(&self, byte: usize) -> Range<usize> {
        let start = self.body[..byte].rfind(['\n', '\r']).map_or(0, |p| p + 1);
        let end = self.body[byte..]
            .find(['\n', '\r'])
            .map_or(self.body.len(), |p| byte + p);
        start..end
    }
}

#[cfg(test)]
mod tests;
