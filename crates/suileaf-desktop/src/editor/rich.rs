//! 即时排版 Markdown 编辑区。持久化仍由上层保管原文。
//! 与宿主交换 UTF-8 字节偏移和窗口逻辑像素，在此层完成 Rope 字符偏移的转换。

mod appearance;
mod input;
mod layout;
mod painting;
mod tables;
#[cfg(test)]
mod tests;

use std::{cell::Cell, path::PathBuf, sync::Arc};

use plinth_render::{FontKind, Frame, Rect};
use plinth_richtext::{Laid, Point, ScrollFollow, TableHit, follow_caret_scroll};
use plinth_typeset::Item;
use zeroize::Zeroize;

use appearance::Palette;
use layout::{BASE, Document, LINE_HEIGHT};

const TOP: f32 = 8.0;
const BOTTOM: f32 = 34.0;

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Drop for Image {
    fn drop(&mut self) {
        self.rgba.zeroize();
    }
}

enum Target {
    Address(Arc<str>),
    Task(usize),
}

/// 点击区域和滚动位置以用户看到的最后一帧为准。
#[derive(Default)]
pub(super) struct Rich {
    doc: Document,
    valid: bool,
    area: Rect,
    scroll: f32,
    hits: Vec<(Rect, Target)>,
    tables: Vec<TableHit>,
    hovered: Option<(usize, usize)>,
    indices: Vec<u32>,
    upstream: Cell<Option<usize>>,
}

impl Rich {
    /// 仅在解析结果与宿主正文完全相同时共享快照，供输入规则和命令复用。
    pub(super) fn snapshot(
        &self,
        source: &str,
    ) -> Option<(ropey::Rope, Arc<plinth_markdown::Markdown>)> {
        let parsed = self.doc.session.parsed.as_ref()?;
        self.doc
            .matches(source)
            .then(|| (self.doc.rope.clone(), Arc::clone(parsed)))
    }

    /// 编辑后丢弃过时的命中区域，保留能跨帧复用的排版结果。
    pub(super) fn invalidate(&mut self) {
        self.valid = false;
        self.upstream.set(None);
        self.hits.clear();
        self.tables.clear();
        self.hovered = None;
    }

    pub(super) fn set_table_titles(&mut self, titles: Option<&crate::tree::TableTitles>) -> bool {
        let old = &mut self.doc.assets.table_titles;
        if matches!((&old, titles), (Some(a), Some(b)) if std::rc::Rc::ptr_eq(a,b))
            || (old.is_none() && titles.is_none())
        {
            return false;
        }
        // 侧栏也随正文保存更新。只有标题变化且正文引用了数据表才需要重排。
        let reflow = self.doc.has_table_embed && old.as_ref() != titles;
        *old = titles.cloned();
        if reflow {
            self.doc.assets.revision = self.doc.assets.revision.wrapping_add(1);
            self.invalidate();
        }
        reflow
    }

    /// 仅缓存有效附件 ID 和完整 RGBA 像素。替换或离开笔记时清理旧像素。
    pub(super) fn set_image(&mut self, id: &str, width: u32, height: u32, rgba: Vec<u8>) {
        let image = Image {
            width,
            height,
            rgba,
        };
        if !layout::valid_id(id) || !painting::valid_image(&image) {
            return;
        }
        self.doc.assets.images.insert(PathBuf::from(id), image);
        self.doc.assets.revision = self.doc.assets.revision.wrapping_add(1);
        self.invalidate();
    }

    /// 文档可以向下滚动的最大逻辑像素数。
    pub(super) fn max_scroll(&self) -> f32 {
        self.doc
            .session
            .layout
            .as_ref()
            .map_or(0.0, |l| (l.height() - self.area.h).max(0.0))
    }

    /// 排版并绘制可见区。宿主每次更改原文都需先调用 invalidate。
    /// 按需更新滚动位置，返回输入法候选窗所需的光标矩形。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        source: &str,
        caret: usize,
        anchor: usize,
        focused: bool,
        preedit: &str,
        scroll: &mut f32,
        follow: bool,
    ) -> Rect {
        // 纯滚动、缩放和光标移动复用同一正文，不必逐帧遍历全文。
        let changed = !self.valid && self.doc.settle(source);
        self.doc.appearance.refresh();
        let palette = self.doc.appearance.palette;
        self.valid = false;
        self.hits.clear();
        self.tables.clear();
        if changed || self.area.w != area.w || self.upstream.get() != Some(caret) {
            self.upstream.set(None);
        }
        if self.area != area || self.scroll != *scroll {
            self.hovered = None;
        }
        self.area = area;
        let preedit = if focused { preedit } else { "" };
        let mut position = (0.0, TOP, BASE * LINE_HEIGHT);
        let mut fallback_preedit = false;
        // 跳转较远时同帧补排目标视口，避免等待下一次输入事件。
        for pass in 0..2 {
            let requested = *scroll;
            self.doc
                .layout(frame, area, caret, focused, preedit, requested);
            let Some(laid) = self.doc.session.layout.as_mut() else {
                return Rect::new(area.x, area.y + TOP, 1.5, BASE * LINE_HEIGHT);
            };
            laid.place_with_padding(area.x, TOP, BOTTOM, self.upstream.get());
            laid.set_viewport(0.0, area.w);
            if follow {
                laid.follow_caret(caret);
            }
            let marked = if preedit.is_empty() {
                None
            } else {
                laid.preedit_point(caret, preedit.chars().count())
            };
            fallback_preedit = !preedit.is_empty() && marked.is_none();
            position = marked.or_else(|| laid.point_of(caret)).unwrap_or_else(|| {
                (
                    0.0,
                    laid.source_top(caret).unwrap_or(TOP),
                    BASE * LINE_HEIGHT,
                )
            });
            let (_, y, h) = position;
            if follow
                && let Some(ScrollFollow::Jump(to) | ScrollFollow::Glide(to)) =
                    follow_caret_scroll(y, h, requested, area.h, false, true)
            {
                *scroll = to;
            }
            *scroll = (*scroll).clamp(0.0, (laid.height() - area.h).max(0.0));
            if pass == 1 || (*scroll - requested).abs() < area.h {
                break;
            }
        }
        self.valid = true;
        self.scroll = *scroll;
        let marked = if fallback_preedit { preedit } else { "" };
        frame.within(area, |frame| {
            frame.rect_clipped(area, palette.bg, 0.0, area);
            self.draw_blocks(frame, caret, anchor, &palette);
            self.draw_divider(frame, &palette);
            let mut cursor = self.cursor_rect(position);
            if focused && !marked.is_empty() {
                cursor = draw_composition(frame, area, cursor, marked, &palette);
            }
            if focused && (caret == anchor || !preedit.is_empty()) {
                frame.rect_clipped(cursor, palette.accent, 0.75, area);
            }
            cursor
        })
    }

    fn cursor_rect(&self, (x, y, h): Point) -> Rect {
        let left = (self.area.x + x).min(self.area.right() - 1.6);
        let height = (h * 0.79).max(1.0);
        Rect::new(
            left,
            self.area.y + y - self.scroll + (h - height) * 0.5,
            1.6,
            height,
        )
    }

    fn draw_blocks(
        &mut self,
        frame: &mut Frame<'_>,
        caret: usize,
        anchor: usize,
        palette: &Palette,
    ) {
        let area = self.area;
        let Some(laid) = self.doc.session.layout.as_ref() else {
            return;
        };
        let left = laid.left();
        let origin = laid.origin_y(area.y, self.scroll);
        for i in laid.blocks_in(area.y - origin, area.bottom() - origin) {
            let Some(block) = laid.block_at(i) else {
                continue;
            };
            let top = origin + laid.top(i);
            block.visible(area.y - top, area.bottom() - top, &mut self.indices);
            for &index in &self.indices {
                let index = index as usize;
                let item = &block.items()[index];
                let (offset, strip) = laid.shift(i, index);
                let clip = strip.map_or(area, |r| area.intersect(at(r, left, top)));
                let x = left - offset;
                painting::draw(frame, item, x, top, clip, &self.doc.assets.images, palette);
                let (rect, target) = match item {
                    Item::Table {
                        rect,
                        aligns,
                        cols,
                        rows,
                        ..
                    } if self.doc.widths.editable.contains(&i) => {
                        let rect = at(*rect, x, top);
                        let visible = rect.intersect(clip);
                        if visible.w > 0.0
                            && visible.h > 0.0
                            && let Some(range) = laid.block_range(i)
                        {
                            self.tables.push(TableHit {
                                block: i,
                                range: range.clone(),
                                rect,
                                visible,
                                cols: Arc::clone(cols),
                                rows: Arc::clone(rows),
                                aligns: Arc::clone(aligns),
                            });
                        }
                        continue;
                    }
                    Item::Link { rect, url, .. } => (*rect, Target::Address(Arc::clone(url))),
                    Item::Check { rect, source, .. } => {
                        let Some(range) = laid.block_range(i) else {
                            continue;
                        };
                        (
                            rect.inset(-3.0, -3.0),
                            Target::Task(range.start + *source as usize),
                        )
                    }
                    Item::Image { rect, path, .. } => {
                        let Some(id) = path.to_str().filter(|id| layout::valid_id(id)) else {
                            continue;
                        };
                        (*rect, Target::Address(format!("asset://{id}").into()))
                    }
                    _ => continue,
                };
                let hit = at(rect, x, top).intersect(clip);
                if hit.w > 0.0 && hit.h > 0.0 {
                    self.hits.push((hit, target));
                }
            }
            draw_tracks(frame, laid, i, left, top, area, palette);
        }
        if caret != anchor {
            for rect in laid.mark_rects(caret.min(anchor)..caret.max(anchor)) {
                frame.rect_clipped(
                    at(rect, left, origin),
                    palette.accent.alpha(if palette.dark { 0.30 } else { 0.17 }),
                    2.0,
                    area,
                );
            }
        }
    }
}

fn at(r: Rect, x: f32, y: f32) -> Rect {
    Rect::new(x + r.x, y + r.y, r.w, r.h)
}

fn draw_tracks(
    frame: &mut Frame<'_>,
    laid: &Laid,
    i: usize,
    left: f32,
    top: f32,
    area: Rect,
    palette: &Palette,
) {
    let Some(block) = laid.block_at(i) else {
        return;
    };
    for (index, scroller) in block.scrollers().iter().enumerate() {
        let max = laid.scroller_max(scroller);
        let track = at(laid.scroller_track(scroller), left, top);
        if max <= 0.0 || track.w < 1.0 {
            continue;
        }
        let width = (track.w * track.w / (track.w + max)).max(22.0).min(track.w);
        let x = track.x + (track.w - width) * laid.hscroll_of(i, index) / max;
        let y = track.bottom() - 5.5;
        frame.rect_clipped(
            Rect::new(track.x, y, track.w, 3.5),
            palette.muted.alpha(0.10),
            1.75,
            area,
        );
        frame.rect_clipped(
            Rect::new(x, y, width, 3.5),
            palette.accent.alpha(0.40),
            1.75,
            area,
        );
    }
}

// 空行和非正文块可能无法直接排入组字串。此时另绘组字提示，保持正文不变。
fn draw_composition(
    frame: &mut Frame<'_>,
    area: Rect,
    mut caret: Rect,
    text: &str,
    palette: &Palette,
) -> Rect {
    let width = frame.measure(FontKind::Body, BASE, text);
    let x = caret.x.min(area.right() - width - 2.0);
    let y = caret.y + (caret.h - BASE) * 0.5;
    frame.rect_clipped(
        Rect::new(x - 1.0, y - 3.0, width + 4.0, BASE + 7.0),
        palette.bg,
        2.0,
        area,
    );
    frame.text(
        FontKind::Body,
        BASE,
        x,
        y + BASE * 0.86,
        text,
        palette.ink,
        area,
    );
    frame.rect_clipped(
        Rect::new(x, y + BASE + 2.0, width, 1.2),
        palette.accent,
        0.6,
        area,
    );
    caret.x = x + width;
    caret
}
