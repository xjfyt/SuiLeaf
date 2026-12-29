//! 版心随窗口自适应，宽屏限制行宽。正文与抽屉均不在绘制过程中请求本地服务。
use super::*;
use crate::{emoji, library::fit, theme};
use chrono::Datelike;
use plinth_render::Faux;
use unicode_segmentation::UnicodeSegmentation;

type Action = (&'static str, &'static str, &'static str);
const TOP: f32 = 16.;
const TITLE: f32 = 66.;
const CONTENT: f32 = 132.;
const FOOTER: f32 = 42.;
const HEIGHT: f32 = 34.;
const TOOL_WIDTH: f32 = 78.;

fn page(area: Rect) -> Rect {
    let margin = ((area.w - 856.) * 0.5).max(46.);
    area.inset(margin, 0.)
}

fn date_label(date: &str) -> Option<(String, String)> {
    let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
    let days = ["一", "二", "三", "四", "五", "六", "日"];
    Some((
        format!("{} 年 {} 月 {} 日", d.year(), d.month(), d.day()),
        format!("星期{}", days[d.weekday().num_days_from_monday() as usize]),
    ))
}

// 将超长导入标题在完整字素处收起。完整标题仍可在信息面板编辑。
fn fitted_title(ui: &mut Ui, text: &str, width: f32, size: f32) -> String {
    let style = Faux {
        bold: true,
        ..Default::default()
    };
    let text = text.lines().next().unwrap_or_default().trim();
    let mut starts = text
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .take(129)
        .collect::<Vec<_>>();
    if starts.len() <= 128 && ui.f.measure_faux(FontKind::Ui, style, size, text) <= width {
        return text.to_owned();
    }
    if starts.is_empty() {
        return String::new();
    }
    let allowed = width - ui.f.measure_faux(FontKind::Ui, style, size, "…");
    let count = starts
        .partition_point(|&i| ui.f.measure_faux(FontKind::Ui, style, size, &text[..i]) <= allowed);
    starts.truncate(count);
    format!("{}…", &text[..starts.last().copied().unwrap_or(0)])
}

// 工具栏仅保留三个常用入口。格式操作可从“更多”、快捷键和斜杠菜单进入。
fn tool(ui: &mut Ui, r: Rect, id: &str, icon: &str, label: &str, selected: bool) {
    let active = selected || ui.hover(r);
    if active {
        ui.fill(r, theme::tint(), 9.);
    }
    let color = theme::accent();
    ui.icon(Rect::new(r.x + 10., r.y + 8., 18., 18.), icon, color);
    ui.label(Rect::new(r.x + 34., r.y, r.w - 39., r.h), label, 14., color);
    ui.hit(r, id);
}

// 从当前文档向上量宽，只为屏幕能容纳的层级创建点击区。
// 显示顺序仍从根到父项，动作使用原始层级，不以重名标题定位。
fn breadcrumbs(ui: &mut Ui, area: Rect, path: &str, parents: &[(String, String)], date: &str) {
    const FONT: f32 = 13.;
    const GAP: f32 = 23.;
    if area.w < 40. {
        return;
    }
    let mut used = 0.;
    let mut visible = Vec::new();
    let mut folded = false;
    let levels = parents
        .iter()
        .enumerate()
        .rev()
        .map(|(index, (_, title))| (Some(index), title.trim()))
        .chain((!path.is_empty()).then_some((None, path)));
    for (index, label) in levels {
        let label = if label.is_empty() {
            "未命名笔记"
        } else {
            label
        };
        let label = fit(ui, label, area.w.min(176.), FONT);
        let width = ui.width(&label, FONT).ceil() + 2.;
        let needed = width + if visible.is_empty() { 0. } else { GAP };
        if used + needed > area.w {
            folded = true;
            break;
        }
        visible.push((index, label, width));
        used += needed;
    }
    let mut x = area.x;
    if folded && area.w - used >= GAP + 14. {
        ui.label(Rect::new(x, area.y, 14., area.h), "…", FONT, theme::muted());
        x += 14.;
    }
    for (index, label, width) in visible.into_iter().rev() {
        if x > area.x {
            ui.icon(
                Rect::new(x + 6., area.y + (area.h - 11.) / 2., 11., 11.),
                "chevron-right",
                theme::muted(),
            );
            x += GAP;
        }
        let item = Rect::new(x, area.y, width, area.h);
        let target = item.inset(-6., 3.);
        let hovered = ui.hover(target);
        if hovered {
            ui.fill(target, theme::tint(), 8.);
        }
        let action = index.map_or_else(|| "details".to_owned(), |i| format!("parent:{i}"));
        ui.hit(target, &action);
        ui.label(
            item,
            &label,
            FONT,
            if hovered {
                theme::accent()
            } else {
                theme::muted()
            },
        );
        x += width;
    }
    if !date.is_empty() {
        let label = if x > area.x {
            format!("    ·    {date}")
        } else {
            date.to_owned()
        };
        let width = ui.width(&label, FONT).ceil() + 2.;
        if x + width <= area.right() {
            let item = Rect::new(x, area.y, width, area.h);
            ui.label(item, &label, FONT, theme::muted());
            if x == area.x {
                ui.hit(item, "details");
            }
        }
    }
}

impl Notes {
    pub(super) fn draw_locked(&self, ui: &mut Ui, area: Rect) {
        let box_ = Rect::new(
            area.x + (area.w - 404.) / 2.,
            area.y + (area.h - 382.) / 2.,
            404.,
            382.,
        );
        ui.glass(box_, 30.);
        let row = |y, h| Rect::new(box_.x + 40., box_.y + y, box_.w - 80., h);
        let badge = Rect::new(box_.x + 172., box_.y + 34., 60., 60.);
        ui.fill(badge, theme::tint(), 30.);
        ui.icon(badge.inset(15., 15.), "lock", theme::accent());
        ui.center(row(111., 32.), "这篇笔记已加锁", 22., theme::ink());
        ui.center(row(149., 22.), "输入单篇密码继续阅读", 13., theme::muted());
        ui.field(row(195., 42.), "notePassword", "单篇密码", true);
        ui.primary(row(250., 42.), "unlockNote", "解锁笔记");
        ui.link(row(311., 32.), "library", "返回笔记列表");
    }

    fn heading(&mut self, ui: &mut Ui, r: Rect) {
        self.icon_rect = Rect::new(r.x - 6., r.y + TITLE + 6., 40., 40.);
        let date = date_label(self.date());
        let name = s(&self.note, "title").trim();
        let use_date = name.is_empty()
            || name == self.date()
            || date.as_ref().is_some_and(|(label, _)| label == name);
        let fallback = date
            .as_ref()
            .map(|(day, _)| day.as_str())
            .unwrap_or("未命名笔记");
        let title = if use_date { fallback } else { name };
        let y = r.y + TOP;
        let right = r.right() - 3. * TOOL_WIDTH;
        let mut x = r.x;
        if self.locked() {
            ui.icon(Rect::new(x, y + 8., 17., 17.), "lock", theme::accent());
            x += 25.;
        }
        if self.note["favorite"] == true {
            ui.icon(
                Rect::new(x, y + 8., 17., 17.),
                "bookmark-fill",
                theme::gold(),
            );
            x += 25.;
        }
        let mut path = self
            .display_path()
            .trim_matches('/')
            .chars()
            .take(96)
            .collect::<String>()
            .replace('/', "  /  ");
        // 空白日记在首次保存时才真正建树，此处仅预览拟归档的位置。
        if self.id().is_empty()
            && self.parents.is_empty()
            && path.is_empty()
            && let Ok(d) = NaiveDate::parse_from_str(self.date(), "%Y-%m-%d")
        {
            path = format!("日记  /  {:04}年  /  {}月", d.year(), d.month());
        }
        let when = match &date {
            Some((day, weekday)) if !use_date => format!("{day}  {weekday}"),
            Some((_, weekday)) => weekday.clone(),
            None => String::new(),
        };
        breadcrumbs(
            ui,
            Rect::new(x, y, (right - x - 18.).max(0.), HEIGHT),
            &path,
            &self.parents,
            &when,
        );
        let button = |index: f32| Rect::new(right + index * TOOL_WIDTH, y, TOOL_WIDTH - 2., HEIGHT);
        if self.querying() {
            tool(ui, button(0.), "exitQuery", "close", "退出", false);
        } else {
            tool(
                ui,
                button(0.),
                "insert",
                "plus",
                "插入",
                self.drawer == Drawer::Insert,
            );
        }
        tool(ui, button(1.), "date", "calendar", "日期", false);
        tool(
            ui,
            button(2.),
            "more",
            "more",
            "更多",
            self.drawer == Drawer::More,
        );

        let target = self.icon_rect;
        let icon = self.display_icon();
        let icon = icon.trim();
        let hovered = ui.hover(target);
        if hovered {
            ui.fill(target, theme::tint(), 11.);
            ui.surface.tooltip = Some((target, "选择笔记图标".into()));
        }
        if !icon.is_empty() && icon.len() <= 256 {
            emoji::paint(ui, target.inset(3., 3.), icon);
        } else {
            ui.icon(
                target.inset(7., 7.),
                "notes",
                if hovered {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
        }
        ui.hit(target, "pickIcon");

        let title_rect = Rect::new(target.right() + 12., r.y + TITLE, r.w - 46., 52.);
        if self.editing_title {
            ui.field(title_rect.inset(-12., 0.), "noteTitle", "未命名笔记", false);
            return;
        }
        let text = fitted_title(ui, title, title_rect.w, 28.);
        let color = if ui.hover(title_rect) {
            theme::accent()
        } else if name.is_empty() && date.is_none() {
            theme::muted()
        } else {
            theme::ink()
        };
        ui.bold(title_rect, &text, 28., color);
        ui.hit(title_rect, "editTitle");
        if ui.hover(title_rect) {
            ui.surface.tooltip = Some((title_rect, "单击编辑标题".into()));
        }
    }

    pub(super) fn more_rows(&self) -> Vec<Action> {
        let mut rows = vec![("details", "info", "笔记信息")];
        let exists = !self.id().is_empty() || self.dirty();
        if exists {
            rows.push(("history", "history", "历史版本"));
        }
        if !self.date().is_empty() {
            rows.push(("review", "calendar", "日记回顾"));
        }
        if !self.querying() {
            rows.extend([
                ("format", "heading", "排版与表格"),
                (
                    "fmt:source",
                    "code",
                    if self.editor.is_source() {
                        "即时排版"
                    } else {
                        "Markdown 源码"
                    },
                ),
                ("fmt:find", "search", "篇内查找"),
            ]);
            if self.editor.text().is_empty() {
                rows.extend([
                    ("template:day", "calendar", "每日记录模板"),
                    ("template:tasks", "check-circle", "待办清单模板"),
                    ("template:reading", "notes", "读书摘记模板"),
                ]);
            } else {
                rows.extend([
                    ("outline", "outline", "文章大纲"),
                    (
                        "attachments",
                        "clip",
                        if self.skipped_previews > 0 {
                            "本篇附件（预览受限）"
                        } else {
                            "本篇附件"
                        },
                    ),
                ]);
            }
        }
        if exists && !self.locked() {
            rows.push(("backlinks", "link", "双向链接"));
        }
        if let Some(label) = self.template_label() {
            rows.push(("toggleDailyTemplate", "calendar", label));
        }
        rows.push(if self.note["favorite"] == true {
            ("favorite", "bookmark-fill", "取消收藏")
        } else {
            ("favorite", "bookmark", "收藏笔记")
        });
        if self.locked() {
            rows.push(("protectPage", "lock", "管理单篇密码"));
            rows.push(("relock", "lock", "立即锁定本篇"));
        } else {
            rows.push(("protectPage", "lock", "为本篇加锁"));
        }
        if exists {
            rows.push(("delete", "trash", "移至回收站"));
        }
        rows
    }

    pub(super) fn draw_more(&self, ui: &mut Ui, area: Rect) {
        let rows = self.more_rows();
        let r = page(area);
        let gap = if rows.last().is_some_and(|row| row.0 == "delete") {
            11.
        } else {
            0.
        };
        let available = r.h - TOP - HEIGHT - 7. - 46. - gap - 10.;
        let row_height = (available / rows.len() as f32).clamp(26., 36.);
        let sheet = Rect::new(
            r.right() - 219.,
            r.y + TOP + HEIGHT + 7.,
            219.,
            46. + rows.len() as f32 * row_height + gap,
        );
        ui.hit(area, "close");
        ui.hit(sheet, "noop");
        ui.fill(sheet, theme::panel().alpha(0.84), 16.);
        ui.glass(sheet, 16.);
        ui.label(
            Rect::new(sheet.x + 20., sheet.y + 8., sheet.w - 40., 22.),
            "更多操作",
            12.,
            theme::muted(),
        );
        let mut y = sheet.y + 36.;
        for (i, (id, icon, title)) in rows.into_iter().enumerate() {
            let destructive = id == "delete";
            if destructive {
                ui.fill(
                    Rect::new(sheet.x + 15., y + 5., sheet.w - 30., 1.),
                    theme::line(),
                    0.5,
                );
                y += gap;
            }
            let cell = Rect::new(sheet.x + 8., y, sheet.w - 16., row_height);
            let selected = ui.hover(cell) || self.selected == Some(i);
            let color = if destructive {
                theme::red()
            } else if selected {
                theme::accent()
            } else {
                theme::ink()
            };
            if selected {
                ui.fill(
                    cell,
                    if destructive {
                        theme::red().alpha(0.1)
                    } else {
                        theme::tint()
                    },
                    12.,
                );
            }
            ui.icon(
                Rect::new(cell.x + 11., y + (row_height - 18.) * 0.5, 18., 18.),
                icon,
                color,
            );
            ui.label(
                Rect::new(cell.x + 42., y, cell.w - 48., cell.h),
                title,
                14.,
                color,
            );
            ui.hit(cell, id);
            y += row_height;
        }
    }

    fn footer(&mut self, ui: &mut Ui, r: Rect) {
        if self.last_counted != self.editor.revision()
            || (self.character_count == 0 && !self.editor.text().is_empty())
        {
            self.last_counted = self.editor.revision();
            self.character_count = self.editor.text().chars().count();
        }
        let label = if self.failed {
            "未保存，点击处理"
        } else if self.dirty() {
            "立即保存"
        } else if self.editing_title {
            "回车保存标题"
        } else if self.template_preview() {
            "日记模板 · 待填写"
        } else if self.id().is_empty() {
            ""
        } else {
            "已保存"
        };
        let status = Rect::new(r.right() - 132., r.y, 132., r.h);
        let actionable = !label.is_empty() && (!self.template_preview() || self.dirty());
        ui.right(
            status,
            label,
            12.,
            if self.failed {
                theme::red()
            } else if actionable && ui.hover(status) {
                theme::accent()
            } else {
                theme::muted()
            },
        );
        if actionable {
            ui.hit(status, if self.failed { "saveFailed" } else { "save" });
        }
        if self.editor.text().is_empty() {
            return;
        }
        let detail = if let Some(summary) = self.editor.table_summary() {
            summary
        } else {
            let mut detail = format!("{} 字", self.character_count);
            if self.editor.is_source() {
                detail.push_str("     Markdown 源码");
            }
            if let Some(tags) = self.note["tags"].as_array() {
                for tag in tags.iter().filter_map(Value::as_str).take(3) {
                    detail.push_str("     #");
                    detail.extend(tag.chars().take(42));
                }
            }
            detail
        };
        ui.label(
            Rect::new(r.x, r.y, r.w - 148., r.h),
            &detail,
            12.,
            theme::muted(),
        );
    }

    pub(super) fn draw_note(&mut self, ui: &mut Ui, area: Rect) {
        let page = page(area);
        self.heading(ui, page);
        let end = page.bottom() - FOOTER;
        let body = Rect::new(
            page.x - 3.,
            page.y + CONTENT,
            page.w + 6.,
            (end - page.y - CONTENT - 5.).max(1.),
        );
        self.body = body;
        let focused = self.drawer == Drawer::None && !self.editing_title;
        self.editor
            .hover_divider(ui.surface.pointer.filter(|_| focused));
        let caret = self.editor.paint(ui.f, body, focused);
        if focused {
            self.editor.column_zones(&mut ui.surface.column_zones);
            ui.surface.text_area = Some(body);
            ui.ime(caret.x, caret.bottom());
        }
        if self.editor.text().is_empty()
            && !self.editor.composing()
            && !self.editor.has_menu()
            && !self.querying()
        {
            let x = caret.x.clamp(body.x, body.x + 80.) + 7.;
            let y = caret.y.clamp(body.y, body.y + 20.);
            ui.label(
                Rect::new(x, y, body.w - 110., caret.h.max(23.)),
                if self.locked() || body.w < 495. {
                    "开始书写，输入 / 插入内容"
                } else {
                    "开始书写，输入 / 插入内容，输入 [[ 链接笔记或日期"
                },
                16.,
                theme::muted(),
            );
        }
        self.footer(ui, Rect::new(page.x, end, page.w, FOOTER));
        if focused {
            self.draw_completion(ui, caret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_label_uses_owning_date() {
        assert_eq!(
            date_label("2024-02-29"),
            Some(("2024 年 2 月 29 日".into(), "星期四".into()))
        );
        assert!(date_label("2023-02-29").is_none());
    }

    #[test]
    fn toolbar_and_title_leave_room_for_writing() {
        let content = page(Rect::new(213., 0., 767., 646.));
        assert!(3. * TOOL_WIDTH + 300. < content.w);
        assert!(content.h - CONTENT - FOOTER > 460.);
    }

    #[test]
    fn deep_breadcrumbs_and_icon_keep_distinct_hit_targets_during_title_entry() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("headings"))?;
        let mut renderer =
            plinth_render::Renderer::offscreen(980., 680., 1., theme::bg(), None, None)
                .map_err(|err| anyhow!(err))?;
        let mut note = Notes {
            note: json!({"path":"日记", "date":"2026-03-08", "favorite":true}),
            parents: (0..100)
                .map(|i| (i.to_string(), "同名文档".to_owned()))
                .collect(),
            ..Notes::default()
        };
        let area = page(Rect::new(213., 0., 767., 680.));
        for editing in [false, true] {
            note.editing_title = editing;
            let mut surface = Surface::default();
            renderer.invalidate();
            assert!(renderer.draw(|f| {
                note.heading(
                    &mut Ui {
                        f,
                        ctx: &mut ctx,
                        surface: &mut surface,
                    },
                    area,
                );
            }));
            let target = |id: &str| {
                let hit = surface
                    .hits
                    .rect_of(&id.to_owned())
                    .expect("缺少标题栏命中区");
                let actual = surface.hits.at(hit.x + hit.w / 2., hit.y + hit.h / 2.);
                assert_eq!(actual.map(String::as_str), Some(id));
                hit
            };
            assert!(surface.hits.rect_of(&"parent:0".to_owned()).is_none());
            assert!(target("parent:98").right() < target("parent:99").x);
            assert!(target("parent:99").right() < target("insert").x);
            let title = target(if editing {
                "$field:noteTitle"
            } else {
                "editTitle"
            });
            assert!(target("pickIcon").right() <= title.x);
            assert!(title.bottom() < area.y + CONTENT);
        }
        Ok(())
    }

    #[test]
    fn menu_visibility_matches_document_state() {
        let mut note = Notes {
            note: json!({}),
            ..Notes::default()
        };
        assert!(
            !note
                .more_rows()
                .iter()
                .any(|entry| matches!(entry.0, "delete" | "review" | "relock"))
        );
        note.note = json!({"id":"X","date":"2029-01-02"});
        assert!(note.more_rows().iter().any(|entry| entry.0 == "review"));
        assert!(note.more_rows().iter().any(|entry| entry.0 == "delete"));
    }
}
