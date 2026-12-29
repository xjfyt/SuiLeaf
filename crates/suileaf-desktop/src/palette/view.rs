//! 固定搜索框和范围栏，中间只绘制当前窗口容纳的完整结果行。
use super::*;
use crate::{emoji, library::fit, theme};

const HEAD: f32 = 57.;
const FOOT: f32 = 46.;
const GROUP: f32 = 32.;
const QUICK: f32 = 38.;

fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn heading(ui: &mut Ui<'_, '_>, r: Rect, caption: &str) {
    ui.bold(r.inset(13., 0.), caption, 12.5, theme::muted());
}

fn highlight(ui: &mut Ui<'_, '_>, r: Rect) {
    ui.fill(r, theme::pair(0xeaf2fc, 0x193855), 11.);
    if ui.surface.increased_contrast {
        ui.border(r, theme::accent(), 11.);
    }
}

fn note(ui: &mut Ui<'_, '_>, r: Rect, row: &Value, full: bool) {
    let icon = Rect::new(r.x + 12., r.y + (r.h - 21.) / 2., 21., 21.);
    let glyph = field(row, "icon");
    let date = field(row, "date");
    if !glyph.is_empty() {
        emoji::paint(ui, icon, glyph);
    } else {
        ui.icon(
            icon.inset(1.5, 1.5),
            if date.is_empty() { "notes" } else { "calendar" },
            theme::muted(),
        );
    }
    let path = field(row, "path").trim_matches('/');
    let right = if !date.is_empty() {
        date
    } else {
        path.rsplit('/').next().unwrap_or_default()
    };
    let right = fit(ui, right, r.w * 0.28, 12.5);
    let right_space = if right.is_empty() {
        0.
    } else {
        ui.width(&right, 12.5) + 26.
    };
    let x = r.x + 42.;
    let w = (r.w - 56. - right_space).max(1.);
    let title = fit(ui, field(row, "title"), w, 14.5);
    let first = if full {
        Rect::new(x, r.y + 5., w, 22.)
    } else {
        Rect::new(x, r.y, w, r.h)
    };
    ui.label(first, &title, 14.5, theme::ink());
    ui.right(
        Rect::new(r.right() - right_space - 13., first.y, right_space, first.h),
        &right,
        12.5,
        theme::muted(),
    );
    if full {
        let snippet = field(row, "snippet");
        let subtitle = if !snippet.is_empty() {
            snippet
        } else if !path.is_empty() && path != right {
            path
        } else {
            field(row, "updatedAt").get(..10).unwrap_or_default()
        };
        let subtitle = fit(ui, subtitle, r.w - 58., 12.5);
        ui.label(
            Rect::new(x, r.y + 26., r.w - 58., 19.),
            &subtitle,
            12.5,
            theme::muted(),
        );
    }
}

impl Palette {
    pub(super) fn paint(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        ui.surface.reset_hits();
        ui.fill(
            area,
            Color::hex(0x0b182a).alpha(if theme::dark() { 0.59 } else { 0.20 }),
            0.,
        );
        ui.hit(area, "$palette-close");
        if !self.current(ui.ctx) {
            return;
        }
        if self.sync != ui.ctx.status["lastSync"] {
            self.schedule(ui.ctx, Duration::ZERO);
        }
        let w = (area.w * 0.63).clamp(580., 736.).min(area.w - 36.);
        let h = (area.h * 0.66).clamp(388., 512.).min(area.h - 48.);
        let r = Rect::new((area.w - w) * 0.5, (area.h - h) * 0.5, w, h);
        ui.hit(r, "palette.surface");
        if !ui.surface.reduced_transparency {
            ui.f.shadow(
                r,
                21.,
                34.,
                10.,
                theme::pair(0x132643, 0x000003).alpha(0.16),
                None,
            );
        }
        // 垫实内层，防止笔记正文透入搜索结果。
        ui.fill(r, theme::card(), 21.);
        ui.glass(r, 21.);
        let header = Rect::new(r.x, r.y, w, HEAD);
        ui.icon(
            Rect::new(r.x + 19., r.y + 18., 21., 21.),
            "search",
            theme::muted(),
        );
        ui.field(
            Rect::new(r.x + 33., r.y + 3., w - 84., HEAD - 6.),
            QUERY,
            "搜索笔记",
            false,
        );
        if !ui.ctx.field(QUERY).is_empty() {
            ui.icon_button(
                Rect::new(r.right() - 45., r.y + 12., 32., 32.),
                "palette.clear",
                "x",
                "清空搜索",
            );
        }
        let foot = r.bottom() - FOOT;
        for y in [header.bottom(), foot] {
            ui.fill(Rect::new(r.x + 1., y, w - 2., 1.), theme::line(), 0.);
        }
        let width = ((w - 20.) / 4.).min(61.);
        for (i, (key, title)) in SCOPES.iter().enumerate() {
            let tab = Rect::new(r.x + 10. + width * i as f32, foot + 7., width - 3., 32.);
            ui.pill(tab, &format!("palette.{key}"), title, i == self.scope);
        }
        if w > 515. {
            ui.right(
                Rect::new(r.right() - 240., foot, 220., FOOT),
                "↑ ↓  选择     ↵  打开     esc  关闭",
                12.,
                theme::muted(),
            );
        }
        let moved = self.pointer != ui.surface.pointer;
        self.pointer = ui.surface.pointer;
        let row = |y, height| Rect::new(r.x + 7., y, w - 14., height);
        let mut y = header.bottom() + 5.;
        let quick = self.quick();
        let list_y = if quick > 0 {
            y + GROUP + QUICK * quick as f32 + 6.
        } else {
            y
        };
        let item_h = if self.searching { 51. } else { 37. };
        self.viewport = row(list_y + GROUP, foot - list_y - GROUP - 4.);
        self.capacity = ((self.viewport.h / item_h).floor() as usize).max(1);
        self.offset = self
            .offset
            .min(self.rows.len().saturating_sub(self.capacity));
        if let Some((x, py)) = self.pointer.filter(|_| moved) {
            let hot = row(y + GROUP, quick as f32 * QUICK);
            if hot.contains(x, py) && quick > 0 {
                self.cursor = ((py - hot.y) / QUICK) as usize;
            } else if self.viewport.contains(x, py) {
                let n = ((py - self.viewport.y) / item_h) as usize;
                if n < self.capacity && self.offset + n < self.rows.len() {
                    self.cursor = quick + self.offset + n;
                }
            }
        }
        if quick > 0 {
            heading(ui, row(y, GROUP), "快捷操作");
            y += GROUP;
            for (i, (id, title, icon)) in ACTIONS.iter().enumerate() {
                let rect = row(y, QUICK);
                ui.hit(rect, id);
                if i == self.cursor {
                    highlight(ui, rect);
                }
                ui.icon(
                    Rect::new(rect.x + 13., y + 10., 18., 18.),
                    icon,
                    theme::ink(),
                );
                ui.label(
                    Rect::new(rect.x + 42., y, w - 155., QUICK),
                    title,
                    14.5,
                    theme::ink(),
                );
                if i == 0 {
                    let hint = if cfg!(target_os = "macos") {
                        "⌘ N"
                    } else {
                        "Ctrl N"
                    };
                    ui.right(
                        Rect::new(rect.right() - 104., y, 90., QUICK),
                        hint,
                        12.5,
                        theme::muted(),
                    );
                }
                y += QUICK;
            }
        }
        let group = match (self.searching, self.scope) {
            (true, _) => "搜索结果",
            (false, 3) => "我的收藏",
            _ => "最近修改",
        };
        heading(ui, row(list_y, GROUP), group);
        if let Some(message) = self.failure {
            ui.center(self.viewport, message, 14., theme::muted());
            if ui.ctx.field(QUERY).len() <= 1024 {
                ui.link(
                    Rect::new(
                        r.x + w * 0.5 - 42.,
                        self.viewport.y + self.viewport.h * 0.5 + 18.,
                        84.,
                        30.,
                    ),
                    "palette.retry",
                    "重试",
                );
            }
        } else if self.rows.is_empty() && self.pending.is_none() && self.due.is_none() {
            let text = if self.searching {
                "没有找到匹配的笔记"
            } else {
                match self.scope {
                    2 => "还没有日记",
                    3 => "还没有收藏的笔记",
                    _ => "还没有笔记",
                }
            };
            ui.center(self.viewport, text, 14., theme::muted());
        }
        for (pos, item) in self
            .rows
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.capacity)
        {
            let rect = row(
                self.viewport.y + (pos - self.offset) as f32 * item_h,
                item_h,
            );
            if rect.bottom() > foot {
                break;
            }
            ui.hit(rect, &format!("palette.open:{}", field(item, "id")));
            if pos + quick == self.cursor {
                highlight(ui, rect);
            }
            note(ui, rect, item, self.searching);
        }
        if self.rows.len() > self.capacity {
            let track = self.viewport;
            let h = (track.h * self.capacity as f32 / self.rows.len() as f32).max(21.);
            let top = track.y
                + (track.h - h) * self.offset as f32 / (self.rows.len() - self.capacity) as f32;
            ui.fill(
                Rect::new(r.right() - 6., top, 3., h),
                theme::muted().alpha(0.42),
                1.5,
            );
        }
    }
}
