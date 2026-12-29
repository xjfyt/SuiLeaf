//! Markdown 源码视图。只缓存字素边界与测量结果，排版和命中共用同一组停靠点。
//! 预编辑串占显示宽度，两个端点对应同一个原文字节，取消组词无需回滚文档。

use std::{collections::hash_map::RandomState, hash::BuildHasher};

use crate::theme;
use plinth_render::{Color, Faux, FontKind, Frame, Rect};
use unicode_segmentation::UnicodeSegmentation;

const FONT: FontKind = FontKind::Mono;
const SIZE: f32 = 16.0;
const HEIGHT: f32 = 27.0;
const PAD: f32 = 9.0;

/// 缓存行的语法角色。每次绘制才解析颜色，切换主题不必重排或丢失选区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Body,
    Heading,
    Quote,
    Code,
}

struct Palette {
    text: Color,
    muted: Color,
    code: Color,
    accent: Color,
    rule: Color,
    active: Color,
    selection: Color,
}

impl Palette {
    fn current() -> Self {
        let accent = theme::accent();
        let dark = theme::dark();
        Self {
            text: theme::ink(),
            muted: theme::muted(),
            code: theme::gold(),
            accent,
            rule: theme::line(),
            active: if dark {
                theme::panel()
            } else {
                accent.mix(theme::bg(), 0.05)
            },
            selection: accent.mix(theme::bg(), if dark { 0.30 } else { 0.18 }),
        }
    }

    fn color(&self, tone: Tone) -> Color {
        match tone {
            Tone::Body => self.text,
            Tone::Heading => self.accent,
            Tone::Quote => self.muted,
            Tone::Code => self.code,
        }
    }
}

#[derive(Default)]
pub(super) struct Source {
    lines: Vec<Line>,
    // 单个文档会话内使用；正文修订、宽度、缩放和输入法变化时才重排。
    last_layout: Option<(u64, u32, u32, u64)>,
    hashes: RandomState,
    viewport: Rect,
    offset: f32,
    row_count: usize,
    gutter: f32,
}

struct Line {
    start: usize,
    first: usize,
    key: u64,
    rows: Vec<Row>,
    tone: Tone,
}

impl Line {
    fn selection_bounds(
        &self,
        part: usize,
        selection: &std::ops::Range<usize>,
    ) -> Option<(f32, f32)> {
        let row = self.rows.get(part)?;
        let start = self.start + row.start();
        let end = self.start + row.end();
        if selection.is_empty() || selection.start > end || selection.end <= start {
            return None;
        }
        let a = row.x(selection.start.saturating_sub(self.start));
        let mut b = row.x(selection.end.saturating_sub(self.start));
        if selection.end > end && part + 1 == self.rows.len() {
            b += 5.0;
        }
        Some((a, b))
    }
}

struct Row {
    // 每一项是物理行内的 UTF-8 字节偏移和相对本显示行左边界的横坐标。
    stops: Vec<(usize, f32)>,
}

impl Row {
    fn at(byte: usize) -> Self {
        Self {
            stops: vec![(byte, 0.0)],
        }
    }

    fn start(&self) -> usize {
        self.stops[0].0
    }

    fn end(&self) -> usize {
        self.stops[self.stops.len() - 1].0
    }

    fn x(&self, byte: usize) -> f32 {
        let next = self.stops.partition_point(|p| p.0 <= byte);
        self.stops[next.saturating_sub(1)].1
    }

    fn ime_ends_at(&self, byte: usize) -> bool {
        let n = self.stops.len();
        n >= 2 && self.stops[n - 1].0 == byte && self.stops[n - 2].0 == byte
    }

    fn nearest(&self, x: f32, continued: bool) -> usize {
        let next = self.stops.partition_point(|p| p.1 < x);
        let mut i = next.min(self.stops.len() - 1);
        if i > 0 && x < (self.stops[i - 1].1 + self.stops[i].1) * 0.5 {
            i -= 1;
        }
        // 折行点属于下一显示行，纵向移动时不可落回出发行。
        if continued && i > 0 && i + 1 == self.stops.len() {
            i -= 1;
        }
        self.stops[i].0
    }
}

/// 处于行末的换行符不进入排版，下一行的 start 仍按实际字节数推进。
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    let mut finished = false;
    std::iter::from_fn(move || {
        if finished {
            return None;
        }
        let start = offset;
        let rest = &text[start..];
        let Some(end) = rest.find(['\r', '\n']) else {
            finished = true;
            return Some((start, rest));
        };
        offset += end
            + if rest[end..].starts_with("\r\n") {
                2
            } else {
                1
            };
        Some((start, &rest[..end]))
    })
}

fn wrap(
    text: &str,
    advances: &[f32],
    width: f32,
    tab: f32,
    composition: Option<(usize, f32)>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut row = Row::at(0);
    let mut x = 0.0_f32;
    let mut widths = advances.iter();
    let mut push = |start, end, width_px: f32, is_tab| {
        let mut advance = if is_tab {
            tab - x.rem_euclid(tab)
        } else {
            width_px
        };
        if x > 0.0 && x + advance > width {
            rows.push(std::mem::replace(&mut row, Row::at(start)));
            x = 0.0;
            if is_tab {
                advance = tab;
            }
        }
        x += advance;
        row.stops.push((end, x));
    };
    for (byte, grapheme) in text.grapheme_indices(true).chain([(text.len(), "")]) {
        if let Some((at, size)) = composition
            && at == byte
        {
            push(at, at, size.min(width), false);
        }
        if !grapheme.is_empty() {
            let advance = widths.by_ref().take(grapheme.chars().count()).sum();
            push(byte, byte + grapheme.len(), advance, grapheme == "\t");
        }
    }
    rows.push(row);
    rows
}

fn line_tone(text: &str, fence: &mut Option<char>) -> Tone {
    let trimmed = text.trim_start();
    let marker = if trimmed.starts_with("```") {
        Some('`')
    } else if trimmed.starts_with("~~~") {
        Some('~')
    } else {
        None
    };
    if marker.is_some() && (fence.is_none() || *fence == marker) {
        *fence = if fence.is_some() { None } else { marker };
        return Tone::Code;
    }
    if fence.is_some() {
        Tone::Code
    } else if trimmed.starts_with('#') {
        Tone::Heading
    } else if trimmed.starts_with('>') {
        Tone::Quote
    } else {
        Tone::Body
    }
}

impl Source {
    fn layout(&mut self, frame: &mut Frame<'_>, source: &str, caret: usize, preedit: &str) {
        let count = source
            .bytes()
            .filter(|b| *b == b'\n' || *b == b'\r')
            .count()
            + 1;
        self.gutter = 24.0 + 8.0 * count.to_string().len().max(2) as f32;
        let width = (self.viewport.w - self.gutter - 12.0).max(1.0);
        let tab = (frame.metrics(FONT, SIZE).cell * 4.0).max(1.0);
        let mut fence = None;
        let mut first = 0;
        let mut n = 0;
        for (start, text) in lines(source) {
            let composition = (!preedit.is_empty()
                && (start..=start + text.len()).contains(&caret))
            .then(|| (caret - start, preedit));
            let key = self.hashes.hash_one((
                text,
                composition,
                width.to_bits(),
                tab.to_bits(),
                frame.scale().to_bits(),
            ));
            let tone = line_tone(text, &mut fence);
            if let Some(line) = self.lines.get_mut(n).filter(|line| line.key == key) {
                line.first = first;
                line.start = start;
                line.tone = tone;
            } else {
                let advances = if text.chars().any(plinth_render::needs_shaping) {
                    frame.shaped_advances(FONT, Faux::default(), SIZE, text, false)
                } else {
                    frame.advances_in(FONT, Faux::default(), SIZE, text, 0..text.len())
                };
                let ime = composition.map(|(at, s)| (at, frame.measure(FONT, SIZE, s)));
                let rows = wrap(text, &advances, width, tab, ime);
                let line = Line {
                    start,
                    first,
                    key,
                    rows,
                    tone,
                };
                if n == self.lines.len() {
                    self.lines.push(line);
                } else {
                    self.lines[n] = line;
                }
            }
            first += self.lines[n].rows.len();
            n += 1;
        }
        self.lines.truncate(n);
        self.row_count = first;
    }

    fn position(&self, byte: usize) -> Option<(usize, f32)> {
        let index = self
            .lines
            .partition_point(|line| line.start <= byte)
            .checked_sub(1)?;
        let line = &self.lines[index];
        let rel = byte - line.start;
        let row = line
            .rows
            .partition_point(|r| r.start() <= rel)
            .saturating_sub(1);
        // 组词占满了一行时，行尾和下一行首字有同一个源偏移。
        // 输入法候选框必须依附到带下划线的预编辑串末尾。
        let hit = if row > 0 && line.rows[row - 1].ime_ends_at(rel) {
            row - 1
        } else {
            row
        };
        Some((line.first + hit, line.rows[hit].x(rel)))
    }

    fn row_at(&self, index: usize) -> Option<(usize, usize)> {
        let i = self
            .lines
            .partition_point(|line| line.first <= index)
            .checked_sub(1)?;
        Some((i, index - self.lines[i].first))
    }

    fn nearest(&self, index: usize, x: f32) -> Option<usize> {
        let (i, row) = self.row_at(index)?;
        let line = &self.lines[i];
        Some(line.start + line.rows.get(row)?.nearest(x, row + 1 < line.rows.len()))
    }

    pub(super) fn selected_at(&self, selection: std::ops::Range<usize>, x: f32, y: f32) -> bool {
        let top = y - self.viewport.y - PAD + self.offset;
        if top < 0. {
            return false;
        }
        let Some((i, part)) = self.row_at((top / HEIGHT).floor() as usize) else {
            return false;
        };
        let x = x - self.viewport.x - self.gutter;
        self.lines[i]
            .selection_bounds(part, &selection)
            .is_some_and(|(a, b)| x >= a && x <= b)
    }

    /// 将窗口坐标转换为原文的 UTF-8 字素边界。越界拖动停在首行或末行。
    pub(super) fn hit(&self, x: f32, y: f32) -> usize {
        let row = ((y - self.viewport.y - PAD + self.offset) / HEIGHT).floor() as usize;
        let row = row.min(self.row_count.saturating_sub(1));
        self.nearest(row, x - self.viewport.x - self.gutter)
            .unwrap_or(0)
    }

    /// 移动一行或一页，经过短行时保留期望列。
    pub(super) fn vertical(
        &self,
        caret: usize,
        down: bool,
        goal_x: Option<f32>,
        page: bool,
    ) -> Option<(usize, f32)> {
        let (from, x) = self.position(caret)?;
        let goal = goal_x.unwrap_or(x);
        let step = if page {
            ((self.viewport.h / HEIGHT) as usize)
                .saturating_sub(1)
                .max(1)
        } else {
            1
        };
        let to = if down {
            (from + step).min(self.row_count.saturating_sub(1))
        } else {
            from.saturating_sub(step)
        };
        Some((self.nearest(to, goal)?, goal))
    }

    pub(super) fn max_scroll(&self) -> f32 {
        (self.row_count as f32 * HEIGHT + 2.0 * PAD - self.viewport.h).max(0.0)
    }

    /// 按需跟随光标，裁剪绘制可见行。返回窗口逻辑坐标下的输入法锚点。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        source: &str,
        revision: u64,
        caret: usize,
        anchor: usize,
        focused: bool,
        preedit: &str,
        scroll: &mut f32,
        follow: bool,
    ) -> Rect {
        let palette = Palette::current();
        self.viewport = area;
        let preedit = if focused { preedit } else { "" };
        let ime = (!preedit.is_empty()).then_some((caret, preedit));
        let key = (
            revision,
            area.w.to_bits(),
            frame.scale().to_bits(),
            self.hashes.hash_one(ime),
        );
        if self.last_layout != Some(key) {
            self.layout(frame, source, caret, preedit);
            self.last_layout = Some(key);
        }
        let (active, x) = self.position(caret).unwrap_or_default();
        let cursor_top = active as f32 * HEIGHT + PAD;
        if follow {
            let padding = ((area.h - HEIGHT) / 2.0).clamp(0.0, PAD);
            *scroll = (*scroll)
                .min(cursor_top - padding)
                .max(cursor_top + HEIGHT + padding - area.h);
        }
        *scroll = (*scroll).clamp(0.0, self.max_scroll());
        self.offset = *scroll;
        let left = area.x + self.gutter;
        let top = area.y + PAD - *scroll;
        let metrics = frame.metrics(FONT, SIZE);
        let baseline = (HEIGHT + metrics.ascent - metrics.descent) / 2.0;
        let selection = anchor.min(caret)..anchor.max(caret);
        let first = ((*scroll - PAD) / HEIGHT).floor() as usize;
        frame.rect_clipped(
            Rect::new(left - 10.0, area.y, 1.0, area.h),
            palette.rule,
            0.0,
            area,
        );
        let shown = (area.h / HEIGHT).ceil() as usize + 2;
        for index in first..self.row_count.min(first + shown) {
            let Some((i, part)) = self.row_at(index) else {
                continue;
            };
            let line = &self.lines[i];
            let row = &line.rows[part];
            let y = top + index as f32 * HEIGHT;
            let current = focused && index == active;
            if current {
                frame.rect_clipped(
                    Rect::new(left - 5.0, y, area.w - self.gutter, HEIGHT),
                    palette.active,
                    4.0,
                    area,
                );
            }
            if part == 0 {
                let label = (i + 1).to_string();
                let w = frame.measure(FONT, 12.0, &label);
                frame.text(
                    FONT,
                    12.0,
                    left - w - 18.0,
                    y + HEIGHT * 0.65,
                    &label,
                    if current {
                        palette.accent
                    } else {
                        palette.muted
                    },
                    area,
                );
            }
            let start = line.start + row.start();
            let end = line.start + row.end();
            if let Some((a, b)) = line.selection_bounds(part, &selection) {
                frame.rect_clipped(
                    Rect::new(left + a, y + 2.0, b - a, HEIGHT - 4.0),
                    palette.selection,
                    2.0,
                    area,
                );
            }
            if let Some(text) = source.get(start..end) {
                row.draw(
                    frame,
                    area,
                    left,
                    y + baseline,
                    text,
                    line.tone,
                    &palette,
                    preedit,
                );
            }
        }
        let cursor = Rect::new(
            left + x,
            top + active as f32 * HEIGHT + 3.0,
            1.5,
            HEIGHT - 6.0,
        );
        if focused && (anchor == caret || !preedit.is_empty()) {
            frame.rect_clipped(cursor, palette.accent, 0.0, area);
        }
        cursor
    }
}

impl Row {
    /// 相邻同色片段合并绘制，保留整行标点上下文。Tab 与预编辑串直接使用排版宽度。
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        frame: &mut Frame<'_>,
        area: Rect,
        x: f32,
        y: f32,
        text: &str,
        tone: Tone,
        palette: &Palette,
        ime: &str,
    ) {
        let mut run = 0;
        let ink = palette.color(tone);
        let mut run_color = ink;
        let flush = |frame: &mut Frame<'_>, from: usize, to: usize, color: Color| {
            let range = self.stops[from].0 - self.start()..self.stops[to].0 - self.start();
            if !range.is_empty() && text.get(range.clone()).is_some() {
                frame.text_in(
                    FONT,
                    Faux::default(),
                    SIZE,
                    (x + self.stops[from].1, y),
                    text,
                    range,
                    color,
                    area,
                );
            }
        };
        for (i, pair) in self.stops.windows(2).enumerate() {
            let (a, x1) = pair[0];
            let (b, x2) = pair[1];
            let Some(g) = text.get(a - self.start()..b - self.start()) else {
                continue;
            };
            if a == b || g == "\t" {
                flush(frame, run, i, run_color);
                run = i + 1;
                if a == b {
                    let clip =
                        Rect::new(x + x1, y - HEIGHT, x2 - x1, HEIGHT + 10.0).intersect(area);
                    let start = (x + x2 - frame.measure(FONT, SIZE, ime)).min(x + x1);
                    frame.text(FONT, SIZE, start, y, ime, palette.accent, clip);
                    frame.rect_clipped(
                        Rect::new(x + x1, y + 3.0, x2 - x1, 1.0),
                        palette.accent,
                        0.0,
                        area,
                    );
                }
                continue;
            }
            let color = if tone == Tone::Body {
                match g {
                    "`" | "$" => palette.code,
                    "*" | "~" | "_" | "|" | "[" | "]" | "#" | ">" => palette.accent,
                    _ => palette.text,
                }
            } else {
                ink
            };
            if color != run_color {
                flush(frame, run, i, run_color);
                run_color = color;
                run = i;
            }
        }
        flush(frame, run, self.stops.len() - 1, run_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_source_roles_follow_the_active_theme() {
        let light = Palette {
            text: Color::hex(0x182535),
            muted: Color::hex(0x5e7084),
            code: Color::hex(0x8a562c),
            accent: Color::hex(0x1677e6),
            ..Palette::current()
        };
        let dark = Palette {
            text: Color::hex(0xced5df),
            muted: Color::hex(0x90a7c1),
            code: Color::hex(0xe5b67e),
            accent: Color::hex(0x409fff),
            ..Palette::current()
        };
        let mut fence = None;
        for text in ["普通文字", "# 标题", "> 引用", "```rust", "let x = 1;"] {
            let tone = line_tone(text, &mut fence);
            assert_ne!(light.color(tone), dark.color(tone));
        }
        assert_eq!(dark.color(Tone::Body), Color::hex(0xced5df));
        assert_eq!(dark.color(Tone::Heading), dark.accent);
        assert_eq!(light.color(Tone::Heading), light.accent);
    }

    #[test]
    fn mixed_endings_keep_empty_lines_and_byte_offsets() {
        assert_eq!(
            lines("甲\r\n\r乙\n").collect::<Vec<_>>(),
            [(0, "甲"), (5, ""), (6, "乙"), (10, "")]
        );
        assert_eq!(lines("").collect::<Vec<_>>(), [(0, "")]);
    }

    #[test]
    fn wrap_and_hit_respect_combining_marks_and_emoji() {
        let text = "e\u{301}👩‍🚀好";
        let rows = wrap(text, &[8.0, 0.0, 16.0, 0.0, 0.0, 16.0], 24.0, 32.0, None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].nearest(10.0, true), "e\u{301}".len());
        assert_eq!(rows[1].start(), text.len() - "好".len());
        assert_eq!(rows[1].nearest(15.0, false), text.len());
    }

    #[test]
    fn composition_wraps_without_consuming_source() {
        let rows = wrap("字", &[16.0], 20.0, 32.0, Some((3, 12.0)));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].stops, [(3, 0.0), (3, 12.0)]);
        assert_eq!(rows[1].nearest(8.0, false), 3);
    }

    #[test]
    fn candidate_anchor_stays_with_the_wrapped_composition() {
        let mut view = Source::default();
        let rows = wrap("ab", &[8.0, 8.0], 12.0, 32.0, Some((1, 12.0)));
        view.lines.push(Line {
            start: 0,
            first: 0,
            key: 0,
            rows,
            tone: Tone::Body,
        });
        assert_eq!(view.position(1), Some((1, 12.0)));
        assert_eq!(view.position(2), Some((2, 8.0)));
    }

    #[test]
    fn vertical_keeps_goal_through_short_rows() {
        let mut view = Source::default();
        for (i, (start, text)) in lines("abcd\nx\nabcd").enumerate() {
            let rows = wrap(text, &vec![8.0; text.len()], 50.0, 32.0, None);
            view.lines.push(Line {
                start,
                first: i,
                key: 0,
                rows,
                tone: Tone::Body,
            });
            view.row_count += 1;
        }
        let (at, goal) = view.vertical(3, true, None, false).unwrap();
        assert_eq!(at, 6);
        assert_eq!(view.vertical(at, true, Some(goal), false), Some((10, 24.0)));
    }
}
