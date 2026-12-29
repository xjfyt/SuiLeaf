//! 笔记与搜索共用筛选条和列表。目录只在有命名笔记本时占用一列。

use super::*;
use chrono::Datelike;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const ROW: f32 = 106.;
pub(super) const BRANCH: f32 = 36.;
const GAP: f32 = 12.;

impl Library {
    pub(super) fn browser(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let margin = (area.w * 0.044).clamp(24., 46.);
        let width = (area.w - margin * 2.).clamp(1., 1140.);
        let x = area.x + (area.w - width) / 2.;
        let y = area.y + 24.;
        self.toolbar(ui, Rect::new(x, y, width, 52.));
        self.filters(ui, Rect::new(x, y + 76., width, 44.));
        let mut top = y + 142.;
        if self.conflicts > 0 || !self.query.is_empty() || matches!(self.scope, Scope::Folder(_)) {
            self.context_line(ui, Rect::new(x, top - 12., width, 34.));
            top += 33.;
        }
        let mut list = Rect::new(x, top, width, (area.bottom() - top - 20.).max(1.));
        if self.tree.folders.last().is_some_and(|f| !f.path.is_empty())
            || matches!(self.scope, Scope::Folder(_))
        {
            let w = (width * 0.26).clamp(185., 254.);
            self.draw_tree(ui, Rect::new(x, top, w, list.h));
            list.x += w + 20.;
            list.w -= w + 20.;
        } else {
            self.folders = Window::default();
        }
        self.draw_results(ui, list);
    }

    fn toolbar(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let title = if self.searching { "搜索" } else { "笔记" };
        ui.bold(Rect::new(r.x, r.y, 70., r.h), title, 29., theme::ink());
        let create = Rect::new(r.right() - 108., r.y + 7., 108., 38.);
        ui.primary(create, "notes.create", "＋ 新建笔记");
        let tools = Rect::new(create.x - 94., r.y + 4., 82., 44.);
        ui.glass(tools, 22.);
        ui.icon_button(
            Rect::new(tools.x + 4., tools.y + 4., 36., 36.),
            "notes.journal",
            "calendar",
            "按日期查找",
        );
        ui.icon_button(
            Rect::new(tools.right() - 40., tools.y + 4., 36., 36.),
            "notes.refresh",
            "refresh",
            "刷新列表",
        );

        // 工具栏内仍使用宿主的单行输入、选区、候选字和光标定位逻辑。
        let limit = if self.searching { 640. } else { 408. };
        let width = (r.w - 322.).min(limit);
        let search = Rect::new(tools.x - 12. - width, tools.y, width, 44.);
        ui.glass(search, 22.);
        if ui.ctx.focused(QUERY) {
            ui.border(search, theme::accent().alpha(0.65), 22.);
        }
        ui.icon_button(
            Rect::new(search.x + 4., search.y + 4., 36., 36.),
            "notes.search",
            "search",
            "搜索笔记",
        );
        let clear = !ui.ctx.field(QUERY).is_empty() || !self.query.is_empty();
        let field = Rect::new(
            search.x + 40.,
            search.y + 4.,
            search.w - if clear { 80. } else { 48. },
            36.,
        );
        ui.field(
            field,
            QUERY,
            "搜索标题、正文、日期或标签，按回车查找",
            false,
        );
        if clear {
            ui.icon_button(
                Rect::new(search.right() - 40., search.y + 4., 36., 36.),
                "notes.reset",
                "x",
                "清除搜索",
            );
        }
    }

    fn filters(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let sort = Rect::new(r.right() - 130., r.y, 130., r.h);
        ui.glass(sort, 22.);
        let order = match self.order {
            Order::Recent => "最近更新",
            Order::Date => "笔记日期",
            Order::Title => "笔记标题",
        };
        let hit = sort.inset(4., 4.);
        let color = selection(ui, hit, false);
        if ui.hover(hit) {
            let hint = match self.order {
                Order::Recent => "切换为按笔记日期排序",
                Order::Date => "切换为按标题排序",
                Order::Title => "切换为按最近更新排序",
            };
            ui.surface.tooltip = Some((hit, hint.to_owned()));
        }
        ui.icon(Rect::new(hit.x + 17., hit.y + 9., 18., 18.), "sort", color);
        ui.label(
            Rect::new(hit.x + 43., hit.y, hit.w - 48., hit.h),
            order,
            14.,
            color,
        );
        ui.hit(hit, "notes.order");

        // 查询不会返回上锁内容，因此不呈现永远为空的上锁筛选。
        let count = if self.query.is_empty() { 4 } else { 3 };
        let segment = ((sort.x - r.x - 26.) / count as f32).min(123.);
        let group = Rect::new(r.x, r.y, segment * count as f32 + 8., r.h);
        ui.glass(group, 22.);
        let icons = ["notes", "star", "calendar", "lock"];
        let names = ["全部", "收藏", "有日期", "已上锁"];
        for (index, scope) in FILTERS.iter().take(count).enumerate() {
            let hit = Rect::new(
                r.x + 4. + index as f32 * segment,
                r.y + 4.,
                segment,
                r.h - 8.,
            );
            let active = self.scope == *scope;
            let color = selection(ui, hit, active);
            let number = self.counts[index].to_string();
            let name = names[index];
            let text_w = ui.width(name, 13.5);
            let number_w = ui.width(&number, 12.);
            let show_number = text_w + number_w + 44. <= segment;
            let content_w = 24. + text_w + if show_number { number_w + 7. } else { 0. };
            let start = hit.x + (hit.w - content_w) * 0.5;
            ui.icon(Rect::new(start, hit.y + 9.5, 17., 17.), icons[index], color);
            let label = Rect::new(start + 24., hit.y, text_w + 3., hit.h);
            if active {
                ui.bold(label, name, 13.5, color);
            } else {
                ui.label(label, name, 13.5, color);
            }
            if show_number {
                ui.label(
                    Rect::new(label.right() + 4., hit.y + 1., number_w + 2., hit.h),
                    &number,
                    12.,
                    if active {
                        theme::accent()
                    } else {
                        theme::muted()
                    },
                );
            }
            ui.hit(hit, &format!("scope:{index}"));
        }
    }

    fn context_line(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let mut context = Vec::new();
        if let Scope::Folder(path) = &self.scope {
            context.push(if path.is_empty() {
                self.scope.name().to_owned()
            } else {
                path.replace('/', "  /  ")
            });
        }
        if !self.query.is_empty() {
            context.push(format!("“{}”", self.query));
        }
        if !context.is_empty() {
            let tail = if self.query.is_empty() {
                format!("{} 篇", self.results.len())
            } else {
                format!("{} 篇匹配    ·    不含已上锁的笔记", self.results.len())
            };
            let room = if self.conflicts > 0 {
                r.w - 152.
            } else {
                r.w - 10.
            };
            let tail_w = ui.width(&tail, 13.);
            let name = fit(ui, &context.join("    ·    "), room - tail_w - 20., 13.);
            ui.label(
                r.inset(5., 0.),
                &format!("{name}    {tail}"),
                13.,
                theme::muted(),
            );
        }
        if self.conflicts > 0 {
            ui.pill(
                Rect::new(r.right() - 138., r.y, 138., r.h),
                "notes.conflicts",
                &format!("{} 篇待解决", self.conflicts),
                true,
            );
        }
    }

    fn draw_tree(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let count = self.tree.visible.len();
        let height = (56. + BRANCH * count as f32).min(area.h);
        let card = Rect::new(area.x, area.y, area.w, height);
        ui.glass(card, 22.);
        ui.bold(
            Rect::new(card.x + 20., card.y + 10., card.w - 40., 29.),
            "笔记本",
            14.,
            theme::muted(),
        );
        let tree = Rect::new(card.x + 9., card.y + 46., card.w - 18., height - 56.);
        for (row, position) in self.folders.layout(tree, BRANCH, count).enumerate() {
            let index = self.tree.visible[position];
            let folder = &self.tree.folders[index];
            let hit = Rect::new(tree.x, tree.y + row as f32 * BRANCH, tree.w, BRANCH - 2.);
            let active = matches!(&self.scope, Scope::Folder(current) if *current == folder.path);
            let color = selection(ui, hit, active);
            ui.hit(hit, &format!("folder:{index}"));
            let indent = 8. + folder.depth.min(4) as f32 * 10.;
            let marker = Rect::new(hit.x + indent, hit.y + 9., 16., 16.);
            if folder.branch {
                let icon = if self.tree.expanded.contains(&folder.path) {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                ui.icon(marker, icon, color);
                ui.hit(
                    Rect::new(marker.x - 6., hit.y, 27., hit.h),
                    &format!("fold:{index}"),
                );
            } else {
                ui.icon(marker, "folder", color);
            }
            let label = folder
                .path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("未归档");
            let count = folder.count.to_string();
            let end = hit.right() - 12. - ui.width(&count, 12.);
            let x = marker.right() + 7.;
            let name = fit(ui, label, end - x - 6., 13.);
            ui.label(Rect::new(x, hit.y, end - x, hit.h), &name, 13., color);
            ui.right(
                hit.inset(12., 0.),
                &count,
                12.,
                if active {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
        }
        bar(ui, &self.folders, count);
    }

    fn draw_results(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let count = self.results.len();
        let row_h = if count < 3 { 144. } else { ROW };
        let needs_pages = count as f32 * row_h > area.h + GAP;
        let h = area.h + GAP - if needs_pages { 54. } else { 0. };
        let body = Rect::new(area.x, area.y, area.w, h);
        let visible = self.list.layout(body, row_h, count);
        if count == 0 {
            self.empty(ui, area);
            return;
        }
        for (row, position) in visible.clone().enumerate() {
            let entry = &self.entries[self.results[position]];
            let record = Rect::new(body.x, body.y + row_h * row as f32, body.w, row_h - GAP);
            draw_record(
                ui,
                record,
                entry,
                self.cursor == Some(position),
                &self.query,
            );
        }
        if !needs_pages {
            return;
        }
        bar(ui, &self.list, count);
        let pager = Rect::new(
            area.x + (area.w - 210.) / 2.,
            area.bottom() - 42.,
            210.,
            42.,
        );
        ui.glass(pager, 21.);
        ui.center(
            pager,
            &format!("{}–{}  /  {count} 篇", visible.start + 1, visible.end),
            13.,
            theme::muted(),
        );
        if visible.start > 0 {
            ui.icon_button(
                Rect::new(pager.x + 3., pager.y + 3., 36., 36.),
                "notes.prev",
                "chevron-left",
                "上一页",
            );
        }
        if visible.end < count {
            ui.icon_button(
                Rect::new(pager.right() - 39., pager.y + 3., 36., 36.),
                "notes.next",
                "chevron-right",
                "下一页",
            );
        }
    }

    fn empty(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let x = r.x + r.w * 0.5;
        let y = r.y + r.h * 0.42;
        let (icon, title, hint) = if !self.query.is_empty() {
            ("search", "没有匹配的笔记", "换个关键词，或试试日期和标签")
        } else {
            match self.scope {
                Scope::Favorite => ("star", "还没有收藏", "点按笔记旁的星标，即可在这里找到它"),
                Scope::Journal => ("calendar", "还没有标注日期的笔记", "选择一天，记下当天的事"),
                Scope::Locked => (
                    "lock",
                    "还没有上锁的笔记",
                    "在笔记中设置独立密码后，可在这里找到它",
                ),
                _ => ("notes", "写下第一篇笔记", "从一句话开始，记下此刻的想法"),
            }
        };
        ui.glass(Rect::new(x - 35., y - 93., 70., 70.), 35.);
        ui.icon(Rect::new(x - 16., y - 74., 32., 32.), icon, theme::accent());
        let title_w = ui.width(title, 19.);
        ui.bold(
            Rect::new(x - title_w / 2., y - 7., title_w + 5., 29.),
            title,
            19.,
            theme::ink(),
        );
        ui.center(
            Rect::new(r.x, y + 26., r.w, 24.),
            hint,
            13.5,
            theme::muted(),
        );
        let (action, label) = if !self.query.is_empty() {
            ("notes.reset", "清除搜索")
        } else if self.scope == Scope::Journal {
            ("notes.journal", "选择日期")
        } else if !self.entries.is_empty() {
            ("scope:0", "查看全部笔记")
        } else {
            ("notes.create", "新建笔记")
        };
        ui.pill(Rect::new(x - 64., y + 69., 128., 36.), action, label, true);
    }
}

fn selection(ui: &mut Ui<'_, '_>, r: Rect, on: bool) -> Color {
    if on {
        ui.fill(r, theme::tint(), r.h / 2.);
        let rim = if ui.surface.increased_contrast {
            theme::accent()
        } else if theme::dark() {
            theme::accent().alpha(0.24)
        } else {
            theme::bg().alpha(0.6)
        };
        ui.border(r.inset(0.5, 0.5), rim, r.h / 2.);
        theme::accent()
    } else if ui.hover(r) {
        let level = ui.surface.hover_level();
        ui.fill(r, theme::tint().alpha(0.5 * level), r.h / 2.);
        theme::accent()
    } else {
        theme::ink()
    }
}

fn draw_record(ui: &mut Ui<'_, '_>, r: Rect, entry: &Entry, selected: bool, query: &str) {
    let roomy = r.h > 110.;
    ui.glass(r, 22.);
    if selected || ui.hover(r) {
        let opacity = if selected {
            0.84
        } else {
            0.45 * ui.surface.hover_level()
        };
        ui.fill(r.inset(1., 1.), theme::tint().alpha(opacity), 21.);
    }
    if selected {
        ui.border(r, theme::accent().alpha(0.60), 22.);
    }
    ui.hit(r, &format!("open:{}", entry.id));
    let star = Rect::new(
        r.right() - 48.,
        r.y + if roomy { 12. } else { 7. },
        36.,
        36.,
    );
    if !entry.locked {
        let hover = ui.hover(star);
        if hover {
            let surface = if theme::dark() {
                theme::panel()
            } else {
                theme::bg()
            };
            ui.fill(star, surface.alpha(0.85), 18.);
            let hint = if entry.favorite {
                "取消收藏"
            } else {
                "收藏笔记"
            };
            ui.surface.tooltip = Some((star, hint.to_owned()));
        }
        ui.icon(
            star.inset(8.5, 8.5),
            if entry.favorite { "star-fill" } else { "star" },
            if entry.favorite || hover {
                theme::gold()
            } else {
                theme::muted()
            },
        );
        ui.hit(star, &format!("star:{}", entry.id));
    }
    let side = if roomy { 62. } else { 54. };
    let tile = Rect::new(r.x + 18., r.y + (r.h - side) * 0.5, side, side);
    draw_tile(ui, tile, entry);
    let x = tile.right() + 18.;
    let w = r.right() - x - 22.;
    let title_r = Rect::new(x, r.y + if roomy { 16. } else { 13. }, w - 30., 24.);
    let size = if roomy { 18. } else { 16.5 };
    let title = fit(ui, &entry.title, title_r.w - 4., size);
    ui.bold(title_r, &title, size, theme::ink());
    let body = Rect::new(x, title_r.bottom() + if roomy { 7. } else { 1. }, w, 21.);
    let source = if entry.locked {
        "输入独立密码后查看"
    } else if entry.summary.is_empty() {
        "暂无正文"
    } else {
        &entry.summary
    };
    summary(ui, body, source, if roomy { 2 } else { 1 }, query);

    let footer = Rect::new(x, r.bottom() - if roomy { 37. } else { 30. }, w, 19.);
    let stamp = entry.stamp();
    let meta = if entry.locked {
        let short = entry.id.chars().take(8).collect::<String>();
        format!("笔记编号  {short}")
    } else {
        let folder = if !entry.path.is_empty() {
            entry.path.replace('/', "  /  ")
        } else if entry.date.is_some() {
            "日记".to_owned()
        } else {
            "笔记".to_owned()
        };
        if entry.tags.is_empty() {
            folder
        } else {
            format!("{folder}      {}", entry.tags)
        }
    };
    let label = fit(ui, &meta, footer.w - 102., 12.);
    ui.label(footer, &label, 12., theme::accent());
    ui.right(footer, &stamp, 12., theme::muted());
}

fn draw_tile(ui: &mut Ui<'_, '_>, tile: Rect, entry: &Entry) {
    if let Some(day) = entry.date.filter(|_| !entry.date_as_title) {
        ui.fill(tile, theme::tint(), 16.);
        let month = format!("{} 月", day.month());
        let number = day.day().to_string();
        let w = ui.width(&number, 24.);
        let top = tile.y + (tile.h - 43.) / 2.;
        ui.center(
            Rect::new(tile.x, top, tile.w, 16.),
            &month,
            11.5,
            theme::accent(),
        );
        ui.bold(
            Rect::new(tile.x + (tile.w - w) / 2., top + 15., w + 4., 28.),
            &number,
            24.,
            theme::accent(),
        );
    } else {
        let (name, color) = if entry.locked {
            ("lock", theme::muted())
        } else if entry.date_as_title {
            ("calendar", theme::accent())
        } else {
            ("notes", theme::accent())
        };
        ui.fill(tile, color.alpha(0.09), 16.);
        ui.icon(
            tile.inset((tile.w - 25.) / 2., (tile.h - 25.) / 2.),
            name,
            color,
        );
    }
}

/// 日历与列表按同一字素边界换行，最后一行才略写。搜索结果高亮命中短摘中的关键词。
pub(super) fn summary(ui: &mut Ui<'_, '_>, r: Rect, mut source: &str, lines: usize, query: &str) {
    let size = 13.5;
    for index in 0..lines {
        if source.is_empty() {
            break;
        }
        let clipped = fit(ui, source, r.w, size);
        let full = clipped == source || index + 1 == lines;
        let text = if full {
            clipped.as_str()
        } else {
            clipped.strip_suffix('…').unwrap_or(&clipped)
        };
        let row = Rect::new(r.x, r.y + 21. * index as f32, r.w, 21.);
        if !query.is_empty()
            && let Some((before, _)) = text.split_once(query)
        {
            let x = r.x + ui.width(before, size);
            let w = ui.width(query, size);
            ui.fill(
                Rect::new(x - 1., row.y + 1., w + 2., 19.),
                theme::gold().alpha(0.18),
                5.,
            );
        }
        ui.label(row, text, size, theme::muted());
        if full || text.is_empty() {
            break;
        }
        let Some(tail) = source.strip_prefix(text) else {
            break;
        };
        source = tail.trim_start();
    }
}

fn bar(ui: &mut Ui<'_, '_>, window: &Window, count: usize) {
    if count <= window.capacity {
        return;
    }
    let r = window.area;
    let height = (r.h * window.capacity as f32 / count as f32).max(16.);
    let offset = window.offset as f32 / (count - window.capacity) as f32;
    ui.fill(
        Rect::new(r.right() + 5., r.y + (r.h - height) * offset, 3., height),
        theme::muted().alpha(0.28),
        1.5,
    );
}

/// 按实际字体宽度略写，避免将中文或组合表情裁成半个字。
pub(crate) fn fit(ui: &mut Ui<'_, '_>, text: &str, width: f32, size: f32) -> String {
    let mut clipped = text.graphemes(true).take(256).collect::<String>();
    if text.len() == clipped.len() && ui.width(&clipped, size) <= width {
        return clipped;
    }
    let room = width - ui.width("…", size);
    let edges = clipped
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let index = edges.partition_point(|&i| ui.width(&clipped[..i], size) <= room);
    clipped.truncate(edges.get(index.saturating_sub(1)).copied().unwrap_or(0));
    clipped.push('…');
    clipped
}
