//! 版心随窗口自适应，宽屏限制行宽。正文与抽屉均不在绘制过程中请求本地服务。
use super::*;
use crate::theme;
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

    fn heading(&self, ui: &mut Ui, r: Rect) {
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
        let mut path = s(&self.note, "path")
            .trim_matches('/')
            .chars()
            .take(96)
            .collect::<String>()
            .replace('/', "  /  ");
        if let Some((date, weekday)) = &date {
            if !path.is_empty() {
                path.push_str("    ·    ");
            }
            if !use_date {
                path.push_str(date);
                path.push_str("  ");
            }
            path.push_str(weekday);
        }
        if !path.is_empty() {
            let crumb = Rect::new(x, y, (right - x - 30.).max(0.), HEIGHT);
            ui.label(
                crumb,
                &path,
                13.,
                if ui.hover(crumb) {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
            ui.hit(crumb, "details");
        }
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

        let title_rect = Rect::new(r.x, r.y + TITLE, r.w, 52.);
        if self.editing_title {
            ui.field(
                Rect::new(title_rect.x - 12., title_rect.y, title_rect.w + 24., 52.),
                "noteTitle",
                "笔记标题",
                false,
            );
            return;
        }
        let icon = s(&self.note, "icon").trim();
        let offset = if !icon.is_empty() && icon.chars().count() <= 4 {
            ui.label(
                Rect::new(r.x, title_rect.y, 36., 52.),
                icon,
                28.,
                theme::ink(),
            );
            44.
        } else {
            0.
        };
        let text = fitted_title(ui, title, title_rect.w - offset, 28.);
        let color = if ui.hover(title_rect) {
            theme::accent()
        } else if name.is_empty() && date.is_none() {
            theme::muted()
        } else {
            theme::ink()
        };
        ui.bold(
            Rect::new(
                r.x + offset,
                title_rect.y,
                title_rect.w - offset,
                title_rect.h,
            ),
            &text,
            28.,
            color,
        );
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
                    ("backlinks", "link", "引用本篇的笔记"),
                ]);
            }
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
        let sheet = Rect::new(
            r.right() - 219.,
            r.y + TOP + HEIGHT + 7.,
            219.,
            46. + rows.len() as f32 * 36. + gap,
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
            let cell = Rect::new(sheet.x + 8., y, sheet.w - 16., 36.);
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
            ui.icon(Rect::new(cell.x + 11., y + 9., 18., 18.), icon, color);
            ui.label(
                Rect::new(cell.x + 42., y, cell.w - 48., cell.h),
                title,
                14.,
                color,
            );
            ui.hit(cell, id);
            y += 36.;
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
        } else if self.id().is_empty() {
            ""
        } else {
            "已保存"
        };
        let status = Rect::new(r.right() - 132., r.y, 132., r.h);
        ui.right(
            status,
            label,
            12.,
            if self.failed {
                theme::red()
            } else if ui.hover(status) {
                theme::accent()
            } else {
                theme::muted()
            },
        );
        if !label.is_empty() {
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
        let caret = self.editor.paint(ui.f, body, focused);
        if focused {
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
                "开始书写，输入 / 插入内容",
                16.,
                theme::muted(),
            );
        }
        self.footer(ui, Rect::new(page.x, end, page.w, FOOTER));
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
