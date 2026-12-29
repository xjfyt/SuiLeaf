//! 普通表格的只读筛选层。表头、原始行号与小计固定，只绘制视口内的单元格。

use std::ops::Range;

use plinth_render::{Color, Faux, FontKind, Frame, Rect, StrokeStyle};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

use super::{Action, Filter};
use crate::theme;

const ROW: f32 = 36.;
const MIN_COLUMN: f32 = 148.;
const FONT: f32 = 14.;

fn visible(offset: f32, size: f32, step: f32, count: usize) -> Range<usize> {
    let start = ((offset / step).floor() as usize).min(count);
    let end = (((offset + size) / step).ceil() as usize).min(count);
    start..end
}

// 切列和首次打开时只移动到足以读完整列的位置。手动横向滚动不吸附。
fn reveal(offset: f32, column: usize, step: f32, size: f32) -> f32 {
    let left = column as f32 * step;
    offset.clamp((left + step - size).max(0.).min(left), left)
}

fn thumb(offset: f32, size: f32, max: f32) -> (f32, f32) {
    let length = (size * size / (max + size)).max(22.).min(size);
    (offset / max * (size - length), length)
}

fn outline(frame: &mut Frame<'_>, r: Rect, color: Color) {
    frame.stroke_rounded(r.inset(0.5, 0.5), 7., StrokeStyle::new(1.), color, r);
}

fn label(
    frame: &mut Frame<'_>,
    r: Rect,
    text: &str,
    size: f32,
    color: Color,
    align: f32,
    bold: bool,
) {
    if text.is_empty() || r.w <= 0. || r.h <= 0. {
        return;
    }
    // 限制异常长单元格的度量代价。数字列超宽先缩字，仍无法放下时明确显示省略号。
    let style = Faux {
        bold,
        ..Default::default()
    };
    let part = &text[..text.floor_char_boundary(1024.min(text.len()))];
    let mut width = frame.measure_faux(FontKind::Ui, style, size, part);
    let mut size = size;
    if align == 1. && width > r.w {
        size = (size * r.w / width).max(10.);
        width = frame.measure_faux(FontKind::Ui, style, size, part);
    }
    let m = frame.metrics(FontKind::Ui, size);
    let baseline = r.y + (r.h + m.ascent - m.descent) * 0.5;
    let x = r.x + (r.w - width).max(0.) * align;
    let mut clip = r;
    if width > r.w || part.len() < text.len() {
        clip.w = (r.w - frame.measure(FontKind::Ui, size, "…")).max(0.);
        frame.text(FontKind::Ui, size, clip.right(), baseline, "…", color, r);
    }
    frame.text_faux(FontKind::Ui, style, size, x, baseline, part, color, clip);
}

impl Filter {
    /// 在编辑区内返回输入法候选位置，刷新可点击范围、可滚动距离和可见行列。
    pub(in crate::editor) fn paint(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        focused: bool,
    ) -> Rect {
        self.hits.clear();
        if !self.active() || area.w < 1. || area.h < 1. {
            return area;
        }
        frame.within(area, |frame| {
            frame.rect(area, theme::bg());
            let r = area.inset(4., 4.);
            let bottom = if r.h >= 250. { 32. } else { 0. };
            let table = Rect::new(r.x, r.y + 92., r.w, (r.h - 92. - bottom).max(0.));
            if table.h > ROW && table.w > 1. {
                self.draw_table(frame, table);
            }
            self.title(frame, Rect::new(r.x, r.y, r.w, 32.));
            if bottom > 0. {
                let footer = Rect::new(r.x, table.bottom() + 2., r.w, 30.);
                let hint = if r.w >= 450. {
                    "点击表头或按 Tab 切换筛选列"
                } else {
                    "点击表头切换列"
                };
                label(frame, footer, hint, 12., theme::muted(), 0., false);
                if r.w >= 275. {
                    label(
                        frame,
                        footer,
                        "仅预览，不修改原文",
                        12.,
                        theme::muted(),
                        1.,
                        false,
                    );
                }
            }
            self.controls(frame, Rect::new(r.x, r.y + 44., r.w, 36.), focused)
        })
    }

    fn title(&mut self, frame: &mut Frame<'_>, r: Rect) {
        label(frame, r, "临时筛选", 17., theme::ink(), 0., true);
        let close = Rect::new(r.right() - 58., r.y, 58., r.h);
        frame.rounded(close, theme::tint(), 7.);
        label(frame, close, "关闭", 13., theme::accent(), 0.5, true);
        self.hits.push((close, Action::Close));

        let mut end = close.x - 10.;
        if self.max_x > 0. {
            for (action, enabled, dir) in [
                (Action::Right, self.dx < self.max_x, 1.),
                (Action::Left, self.dx > 0., -1.),
            ] {
                let button = Rect::new(end - 30., r.y + 1., 30., 30.);
                frame.rounded(
                    button,
                    if enabled { theme::bg() } else { theme::panel() },
                    7.,
                );
                outline(frame, button, theme::line());
                let x = button.x + 15.;
                let y = button.y + 15.;
                for d in [-1., 1.] {
                    frame.line(
                        (x - dir * 2., y + d * 4.5),
                        (x + dir * 2.5, y),
                        1.5,
                        if enabled {
                            theme::ink()
                        } else {
                            theme::muted()
                        },
                        button,
                    );
                }
                if enabled {
                    self.hits.push((button, action));
                }
                end = button.x - 4.;
            }
        }
        let count = format!("{} / {} 行", self.visible.len(), self.table.rows.len());
        label(
            frame,
            Rect::new(r.x + 82., r.y, end - r.x - 88., r.h),
            &count,
            13.,
            theme::muted(),
            0.,
            false,
        );
    }

    fn controls(&mut self, frame: &mut Frame<'_>, r: Rect, focused: bool) -> Rect {
        let w = (r.w * 0.12).clamp(40., 64.);
        let reset = Rect::new(r.right() - w, r.y, w, r.h);
        frame.rounded(reset, theme::card(), 7.);
        outline(frame, reset, theme::line());
        label(frame, reset, "重置", 13., theme::ink(), 0.5, false);
        self.hits.push((reset, Action::Reset));
        let sort = Rect::new(reset.x - 2. * w - 8., r.y, 2. * w, r.h);
        frame.rounded(sort, theme::panel(), 7.);
        for (ascending, action, text) in [
            (true, Action::Ascending, "升序"),
            (false, Action::Descending, "降序"),
        ] {
            let x = if ascending { sort.x } else { sort.x + w };
            let button = Rect::new(x, r.y, w, r.h);
            let active = self.sort == Some(ascending);
            if active {
                frame.rounded(button.inset(2., 2.), theme::accent(), 6.);
            }
            label(
                frame,
                button,
                text,
                13.,
                if active {
                    if theme::dark() {
                        theme::bg()
                    } else {
                        crate::ui::WHITE
                    }
                } else {
                    theme::ink()
                },
                0.5,
                active,
            );
            self.hits.push((button, action));
        }

        let field = Rect::new(r.x, r.y, (sort.x - r.x - 10.).max(1.), r.h);
        frame.rounded(field, theme::card(), 7.);
        outline(
            frame,
            field,
            if focused {
                theme::accent()
            } else {
                theme::line()
            },
        );
        let mut clip = field.inset(11., 0.);
        if field.w > 150. {
            let col = Rect::new(clip.x, clip.y, (clip.w * 0.32).min(118.), clip.h);
            label(
                frame,
                col,
                &self.table.headers[self.column],
                13.,
                theme::accent(),
                0.,
                true,
            );
            frame.rect(
                Rect::new(col.right() + 6., col.y + 9., 1., 18.),
                theme::line(),
            );
            clip.x = col.right() + 17.;
            clip.w = field.right() - 11. - clip.x;
        }
        self.input(frame, clip, focused)
    }

    fn input(&mut self, frame: &mut Frame<'_>, r: Rect, focused: bool) -> Rect {
        let mut chars = Zeroizing::new(Vec::with_capacity(self.query.len()));
        chars.extend(self.query.chars());
        let advances = frame.advances_faux(FontKind::Ui, Faux::default(), FONT, &chars);
        let mut advances = advances.into_iter();
        let marked = frame.measure(FontKind::Ui, FONT, &self.marked);
        let mut stops = vec![(0, 0.)];
        let mut prefix = 0.;
        let mut width = 0.;
        for (start, part) in self.query.grapheme_indices(true) {
            width += advances.by_ref().take(part.chars().count()).sum::<f32>();
            let pos = start + part.len();
            if pos <= self.cursor {
                prefix = width;
            }
            stops.push((pos, width + if pos >= self.cursor { marked } else { 0. }));
        }
        let caret = prefix + marked;
        let x = r.x - (caret + 2. - r.w).max(0.);
        let mid = r.y + r.h * 0.5;
        let m = frame.metrics(FontKind::Ui, FONT);
        let base = mid + (m.ascent - m.descent) * 0.5;
        if self.query.is_empty() && self.marked.is_empty() {
            label(frame, r, "输入关键词", FONT, theme::muted(), 0., false);
        } else {
            frame.text(
                FontKind::Ui,
                FONT,
                x,
                base,
                &self.query[..self.cursor],
                theme::ink(),
                r,
            );
            if !self.marked.is_empty() {
                frame.text(
                    FontKind::Ui,
                    FONT,
                    x + prefix,
                    base,
                    &self.marked,
                    theme::accent(),
                    r,
                );
                frame.line(
                    (x + prefix, base + 3.),
                    (x + caret, base + 3.),
                    1.,
                    theme::accent(),
                    r,
                );
            }
            frame.text(
                FontKind::Ui,
                FONT,
                x + caret,
                base,
                &self.query[self.cursor..],
                theme::ink(),
                r,
            );
        }
        // 点击相邻停靠点之间的左半边落在前一字素，右半边落在后一字素。
        let mut left = r.x;
        for (i, &(byte, at)) in stops.iter().enumerate() {
            let right = stops
                .get(i + 1)
                .map_or(r.right(), |(_, next)| x + (at + next) * 0.5);
            let hit = Rect::new(left, r.y, right - left, r.h).intersect(r);
            if hit.w > 0. {
                self.hits.push((hit, Action::Position(byte)));
            }
            left = right;
        }
        let bar = Rect::new(x + caret, mid - 9., 1.4, 18.).intersect(r);
        if focused {
            frame.rect(bar, theme::accent());
        }
        bar
    }

    fn draw_table(&mut self, frame: &mut Frame<'_>, r: Rect) {
        let gutter = if r.w >= 400. { 48. } else { 0. };
        let columns = self.table.headers.len();
        let has_totals = r.h >= 3. * ROW && self.totals.iter().any(|s| !s.is_empty());
        let bottom = if has_totals { ROW } else { 0. };
        let view = Rect::new(r.x + gutter, r.y, r.w - gutter, r.h);
        let body = Rect::new(view.x, r.y + ROW, view.w, r.h - ROW - bottom);
        let previous = self.cell_width;
        self.cell_width = (view.w / columns as f32).max(MIN_COLUMN);
        self.max_x = (MIN_COLUMN * columns as f32 - view.w).max(0.);
        self.max_y = (ROW * self.visible.len() as f32 - body.h).max(0.);
        if previous != self.cell_width {
            self.dx = reveal(self.dx, self.column, self.cell_width, view.w);
        }
        self.dx = self.dx.clamp(0., self.max_x);
        self.dy = self.dy.clamp(0., self.max_y);
        let cols = visible(self.dx, view.w, self.cell_width, columns);
        let rows = visible(self.dy, body.h, ROW, self.visible.len());

        frame.rect(r, theme::bg());
        frame.rect(Rect::new(r.x, r.y, r.w, ROW), theme::panel());
        if has_totals {
            frame.rect(Rect::new(r.x, body.bottom(), r.w, ROW), theme::tint());
            label(
                frame,
                Rect::new(r.x, body.bottom(), gutter, ROW),
                "小计",
                12.,
                theme::accent(),
                0.5,
                true,
            );
        }
        label(
            frame,
            Rect::new(r.x, r.y, gutter, ROW),
            "原行",
            12.,
            theme::muted(),
            0.5,
            false,
        );

        frame.within(Rect::new(r.x, body.y, r.w, body.h), |frame| {
            for i in rows.clone() {
                let y = body.y + i as f32 * ROW - self.dy;
                if i % 2 == 1 {
                    frame.rect(Rect::new(r.x, y, r.w, ROW), theme::panel().alpha(0.53));
                }
                if gutter > 0. {
                    let num = (self.visible[i] + 1).to_string();
                    label(
                        frame,
                        Rect::new(r.x, y, gutter, ROW),
                        &num,
                        12.,
                        theme::muted(),
                        0.5,
                        false,
                    );
                }
            }
        });
        frame.within(view, |frame| {
            for c in cols {
                let x = view.x + c as f32 * self.cell_width - self.dx;
                let head = Rect::new(x, r.y, self.cell_width, ROW);
                let selected = c == self.column;
                let total = self.totals.get(c).map_or("", String::as_str);
                let align = if total.is_empty() { 0. } else { 1. };
                self.hits.push((head.intersect(view), Action::Column(c)));
                if selected {
                    frame.rect(head, theme::tint());
                    frame.rect(
                        Rect::new(x, head.bottom() - 2., head.w, 2.),
                        theme::accent(),
                    );
                }
                label(
                    frame,
                    head.inset(12., 0.),
                    &self.table.headers[c],
                    13.,
                    if selected {
                        theme::accent()
                    } else {
                        theme::ink()
                    },
                    align,
                    true,
                );
                if has_totals {
                    let sum = Rect::new(x, body.bottom(), head.w, ROW);
                    label(
                        frame,
                        sum.inset(12., 0.),
                        total,
                        13.,
                        theme::accent(),
                        1.,
                        true,
                    );
                }
                frame.within(body, |frame| {
                    for i in rows.clone() {
                        let y = body.y + i as f32 * ROW - self.dy;
                        let cell = Rect::new(x, y, head.w, ROW);
                        let text = self.table.rows[self.visible[i]]
                            .get(c)
                            .map_or("", |s| s.as_str());
                        label(
                            frame,
                            cell.inset(12., 0.),
                            text,
                            FONT,
                            theme::ink(),
                            align,
                            false,
                        );
                    }
                });
                frame.rect(Rect::new(x, r.y, 1., r.h), theme::line());
            }
        });
        if self.visible.is_empty() {
            let text = if self.table.rows.is_empty() {
                "表格暂无数据"
            } else {
                "没有匹配的行"
            };
            frame.rect(body, theme::bg());
            label(frame, body, text, 14., theme::muted(), 0.5, false);
        }
        frame.stroke_rounded(
            r.inset(0.5, 0.5),
            0.,
            StrokeStyle::new(1.),
            theme::line(),
            r,
        );
        if self.max_x > 0. {
            let (left, w) = thumb(self.dx, view.w, self.max_x);
            frame.rounded(
                Rect::new(view.x + left, r.bottom() - 4., w, 3.),
                theme::muted(),
                1.5,
            );
        }
        if self.max_y > 0. {
            let (top, h) = thumb(self.dy, body.h, self.max_y);
            frame.rounded(
                Rect::new(r.right() - 4., body.y + top, 3., h),
                theme::muted(),
                1.5,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plinth_render::Renderer;

    #[test]
    fn wide_preview_scrolls_without_moving_headers_and_totals() {
        let mut renderer = Renderer::offscreen(640., 420., 1., theme::bg(), None, None)
            .expect("offscreen renderer");
        let area = Rect::new(42., 32., 490., 300.);
        let mut filter = Filter::default();
        let source = "| 类别 | 项目 | 金额 | 数量 | 备注 |\n| --- | --- | --- | --- | --- |\n"
            .to_owned()
            + &"| 出行 | 地铁 | 2 | 1 | 往返 |\n".repeat(60);
        assert!(filter.open(&source, source.find("备注").unwrap()));
        renderer.draw(|frame| {
            filter.paint(frame, area, true);
        });
        assert!(filter.dx > 0. && filter.max_y > 0.);
        let heading = |f: &Filter| {
            f.hits
                .iter()
                .find(|(_, a)| *a == Action::Column(4))
                .unwrap()
                .0
        };
        let last = heading(&filter);
        assert_eq!(last.w, MIN_COLUMN);
        let before = filter.totals[2].clone();
        filter.scroll(0., 1000.);
        renderer.draw(|frame| {
            filter.paint(frame, area, true);
        });
        assert_eq!(heading(&filter), last);
        assert_eq!(filter.totals[2], before);
        assert!(filter.dy > 0.);
        for (hit, _) in &filter.hits {
            assert!(hit.x >= area.x && hit.y >= area.y);
            assert!(hit.right() <= area.right() && hit.bottom() <= area.bottom());
        }
        filter.scroll(-1000., 0.);
        renderer.draw(|frame| {
            filter.paint(frame, area, true);
        });
        assert!(!filter.hits.iter().any(|(_, a)| *a == Action::Column(4)));
        let first = filter
            .hits
            .iter()
            .find(|(_, a)| *a == Action::Column(0))
            .unwrap()
            .0;
        filter.click(first.x + 5., first.y + 5.);
        assert_eq!(filter.column, 0);
        assert_eq!(filter.dy, 0.);
    }

    #[test]
    fn input_hits_use_grapheme_stops_and_marked_text_tracks_the_caret() {
        let mut renderer = Renderer::offscreen(640., 420., 1., theme::bg(), None, None)
            .expect("offscreen renderer");
        let area = Rect::new(42., 32., 490., 300.);
        let mut filter = Filter::default();
        assert!(filter.open("| 项目 | 金额 |\n| --- | --- |\n| 读书 | 1 |", 2));
        filter.insert("出e\u{301}行");
        let mut caret = Rect::default();
        renderer.draw(|frame| {
            caret = filter.paint(frame, area, true);
        });
        let positions = filter
            .hits
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Position(i) => Some(*i),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(positions, [0, 3, 6, 9]);
        let before = caret.x;
        filter.preedit("che");
        renderer.draw(|frame| {
            caret = filter.paint(frame, area, true);
        });
        assert!(caret.x > before);
        assert_eq!(filter.query.as_str(), "出e\u{301}行");
        filter.insert(&"地铁".repeat(40));
        renderer.draw(|frame| {
            caret = filter.paint(frame, area, true);
        });
        assert!(area.contains(caret.x, caret.y));
        assert!(caret.w > 0.);
    }

    #[test]
    fn only_visible_cells_and_partial_edges_are_visited() {
        assert_eq!(visible(72., 108., ROW, 100_000), 2..5);
        assert_eq!(visible(73., 108., ROW, 100_000), 2..6);
        assert_eq!(visible(0., 108., ROW, 0), 0..0);
        assert_eq!(visible(148., 300., MIN_COLUMN, 3), 1..3);
    }

    #[test]
    fn moving_to_a_column_reveals_the_full_header_without_centering() {
        assert_eq!(reveal(0., 4, 150., 320.), 430.);
        assert_eq!(reveal(430., 3, 150., 320.), 430.);
        assert_eq!(reveal(430., 0, 150., 320.), 0.);
        assert_eq!(reveal(0., 2, 150., 110.), 300.);
    }

    #[test]
    fn scroll_thumb_hits_both_track_ends_even_for_long_tables() {
        assert_eq!(thumb(0., 120., 240.), (0., 40.));
        assert_eq!(thumb(120_000., 120., 120_000.), (98., 22.));
    }
}
