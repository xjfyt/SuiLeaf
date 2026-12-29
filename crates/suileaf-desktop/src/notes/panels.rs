//! 笔记抽屉只读取当前面板的可见数据，所有持久化操作交由笔记会话执行。

use super::*;
use crate::theme;
use unicode_segmentation::UnicodeSegmentation;

const INSET: f32 = 24.;
const ROW: f32 = 60.;
type CommandGroup<'a> = (&'a str, &'a [(&'a str, &'a str)]);

// 右侧悬浮面板与编辑区之间留出阴影空间。确认对话只占用所需高度。
fn sheet_bounds(area: Rect, drawer: Drawer, locked: bool) -> Rect {
    let space = area.inset(18., 18.);
    let width = 410_f32.min(space.w);
    let height: f32 = match drawer {
        Drawer::Delete | Drawer::Unprotect => 272.,
        Drawer::SaveFailed => 340.,
        Drawer::Details => 574.,
        Drawer::Protect if locked => 594.,
        Drawer::Protect | Drawer::ProtectCopy => 446.,
        Drawer::Format => 708.,
        _ => space.h,
    };
    Rect::new(space.right() - width, space.y, width, height.min(space.h))
}

impl Notes {
    pub(super) fn draw_drawer(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let (title, icon) = match self.drawer {
            Drawer::None => return,
            Drawer::More => return self.draw_more(ui, area),
            Drawer::Details => ("笔记信息", "info"),
            Drawer::Insert if self.new_table.is_some() => ("新建数据表", "table"),
            Drawer::Insert => ("插入", "plus"),
            Drawer::Format => ("排版与编辑", "heading"),
            Drawer::History if self.selected.is_some() => ("版本预览", "history"),
            Drawer::History => ("历史版本", "history"),
            Drawer::Attachments => ("本篇附件", "clip"),
            Drawer::Protect if self.locked() => ("管理单篇密码", "lock"),
            Drawer::Protect => ("为这篇笔记加锁", "lock"),
            Drawer::ProtectCopy => ("另存为加锁副本", "lock"),
            Drawer::Unprotect => ("解除单篇保护", "unlock"),
            Drawer::Delete => ("移至回收站", "trash"),
            Drawer::Review => ("日记回顾", "calendar"),
            Drawer::Outline => ("文章大纲", "outline"),
            Drawer::References => ("引用笔记", "link"),
            Drawer::Backlinks => ("双向链接", "link"),
            Drawer::SaveFailed => ("本机未能保存", "warning"),
        };

        // 空白点击不穿透抽屉，不丢弃密码或笔记信息的编辑状态。
        ui.hit(area, "noop");
        let scrim = if theme::dark() {
            theme::bg().alpha(0.55)
        } else {
            theme::ink().alpha(0.075)
        };
        ui.fill(area, scrim, 0.);
        let sheet = sheet_bounds(area, self.drawer, self.locked());
        // 降低下层正文笔画的对比度，玻璃仍可透出背景色。
        ui.fill(sheet, theme::panel().alpha(0.74), 24.);
        ui.glass(sheet, 24.);
        let inner = sheet.inset(INSET, 0.);
        let color = match self.drawer {
            Drawer::Unprotect | Drawer::Delete | Drawer::SaveFailed => theme::red(),
            _ => theme::accent(),
        };
        let style = CloseStyle::native();
        let offset = if style.leading() { 46. } else { 0. };
        let mark = Rect::new(inner.x + offset, inner.y + 20., 32., 32.);
        ui.fill(mark, color.alpha(0.10), 16.);
        ui.icon(mark.inset(7., 7.), icon, color);
        ui.bold(
            Rect::new(mark.x + 42., mark.y, inner.w - 98., mark.h),
            title,
            17.,
            theme::ink(),
        );
        style.draw(ui, row(inner, 20., 32.), "close", "关闭   Esc");
        ui.fill(row(inner, 68., 1.), theme::line().alpha(0.85), 0.);
        let r = Rect::new(inner.x, inner.y + 82., inner.w, (inner.h - 106.).max(0.));
        match self.drawer {
            Drawer::None => {}
            Drawer::Insert if self.new_table.is_some() => self.draw_new_table(ui, r),
            Drawer::Details => {
                self.icon_rect = details(ui, r, !s(&self.note, "parentId").is_empty());
            }
            Drawer::Protect => protect(ui, r, self.locked()),
            Drawer::ProtectCopy => protect(ui, r, false),
            Drawer::Format => formats(ui, r, self.editor.is_source()),
            Drawer::Unprotect => {
                warning(
                    ui,
                    r,
                    &[
                        "解锁笔记库后，这篇笔记将可以直接阅读。",
                        "标题和内容可出现在搜索、回顾和明文导出中。",
                        "笔记库本身的加密保护仍然有效。",
                    ],
                );
                confirm(ui, r, "confirmUnprotect", "确认解除保护");
            }
            Drawer::Delete => {
                warning(
                    ui,
                    r,
                    &[
                        "这篇笔记将从日记和笔记列表中移除。",
                        "你仍可在回收站中恢复它。",
                    ],
                );
                confirm(ui, r, "confirmDelete", "移至回收站");
            }
            Drawer::SaveFailed => {
                warning(
                    ui,
                    r,
                    &[
                        "未保存的内容仍留在当前页面。",
                        "请重试保存，或保留原文并另存为副本。",
                        if s(&self.note, "parentId").is_empty() {
                            "副本沿用当前保护方式，也可单独设置密码。"
                        } else {
                            "副本单独保存在笔记本内，不挂到父文档。"
                        },
                    ],
                );
                ui.pill(row(r, 126., 38.), "protectCopy", "另存为加锁副本", false);
                ui.pill(
                    Rect::new(r.x, r.bottom() - 40., r.w * 0.5 - 6., 40.),
                    "saveCopy",
                    "另存为副本",
                    false,
                );
                ui.primary(
                    Rect::new(r.x + r.w * 0.5 + 6., r.bottom() - 40., r.w * 0.5 - 6., 40.),
                    "save",
                    "重试保存",
                );
            }
            Drawer::History if self.selected.is_some() => {
                let version = self.selected.and_then(|i| self.items.get(i));
                preview(ui, r, version, self.rev());
            }
            _ => self.draw_items(ui, r),
        }
    }

    fn draw_items(&mut self, ui: &mut Ui<'_, '_>, r: Rect) {
        let (hint, empty) = match self.drawer {
            Drawer::Insert => (
                "单击正文中的表格引用即可打开关联表格。",
                "暂无可插入的数据表",
            ),
            Drawer::Attachments => ("点选附件即可另存一份明文文件。", "正文还没有引用附件"),
            Drawer::Outline => (
                "选择标题，跳转到对应段落。",
                "为段落添加标题后即可从这里跳转",
            ),
            Drawer::Review => (
                "选择一篇日记，回到记录时的那一天。",
                "还没有可回顾的其他日记",
            ),
            Drawer::History => (
                "选择一个版本，预览并还原正文。",
                "保存笔记后可在这里查看历史版本",
            ),
            Drawer::References => ("选择笔记，在光标处插入链接。", "没有匹配的笔记"),
            Drawer::Backlinks if self.links.loading() || !self.current_links(ui.ctx) => {
                ui.center(r, "正在查找链接…", 13., theme::muted());
                return;
            }
            Drawer::Backlinks => {
                let outgoing = self.links.outgoing();
                let (sources, targets) = self.links.counts(self.items.len());
                let width = (r.w - 8.) * 0.5;
                ui.pill(
                    Rect::new(r.x, r.y, width, 35.),
                    "linksIn",
                    &format!("引用本篇   {sources}"),
                    !outgoing,
                );
                ui.pill(
                    Rect::new(r.right() - width, r.y, width, 35.),
                    "linksOut",
                    &format!("本篇引用   {targets}"),
                    outgoing,
                );
                if outgoing {
                    ("", "输入 [[ 即可链接其他笔记或日期")
                } else {
                    ("", "暂时没有笔记引用本篇")
                }
            }
            _ => return,
        };
        let hint_y = if self.drawer == Drawer::Insert {
            let convert = !self.editor.selection().is_empty() && !self.editor.in_table();
            insert_actions(ui, r, self.locked(), self.table_size, convert)
        } else {
            0.
        };
        ui.label(row(r, hint_y, 24.), hint, 13., theme::muted());
        let y = match self.drawer {
            Drawer::Attachments => {
                ui.pill(row(r, 34., 36.), "attach", "从本机添加附件", false);
                84.
            }
            Drawer::Backlinks => 48.,
            Drawer::References => {
                ui.field(row(r, 34., 36.), "refQuery", "搜索标题或路径", false);
                84.
            }
            _ => hint_y + 34.,
        };
        let list = row(r, y, (r.h - y - 48.).max(0.));
        let total = self.items.len();
        self.page_size = ((list.h / ROW) as usize).max(1);
        if total == 0 {
            let center_y = list.y + list.h * 0.5;
            let disk = Rect::new(list.x + list.w * 0.5 - 24., center_y - 44., 48., 48.);
            ui.fill(disk, theme::panel().alpha(0.7), 24.);
            ui.border(disk, theme::line().alpha(0.65), 24.);
            ui.logo(disk.inset(12., 12.), theme::accent().alpha(0.72));
            ui.center(
                Rect::new(list.x, center_y + 16., list.w, 20.),
                empty,
                13.,
                theme::muted(),
            );
            return;
        }

        self.offset = self.offset.min(total.saturating_sub(self.page_size));
        let end = (self.offset + self.page_size).min(total);
        if self.drawer == Drawer::Backlinks
            && self
                .selected
                .is_some_and(|i| !(self.offset..end).contains(&i))
        {
            self.selected = None;
        }
        for i in self.offset..end {
            let item = &self.items[i];
            let box_ = row(list, (i - self.offset) as f32 * ROW, ROW - 3.);
            if self.drawer == Drawer::Insert {
                table_entry(ui, box_, item, i);
                continue;
            }
            let action = format!("pick:{i}");
            let current = self.drawer == Drawer::History && s(item, "rev") == self.rev();
            let hovered =
                ui.hover(box_) || (self.drawer == Drawer::Backlinks && self.selected == Some(i));
            if hovered || current {
                ui.fill(
                    box_,
                    if hovered {
                        theme::tint()
                    } else {
                        theme::accent().alpha(0.06)
                    },
                    13.,
                );
            }
            ui.hit(box_, &action);
            let text = box_.inset(10., 0.);
            let icon = match self.drawer {
                Drawer::Attachments => "clip",
                Drawer::History => "history",
                Drawer::Review => "calendar",
                Drawer::Backlinks => "link",
                Drawer::Outline => "list",
                _ => "notes",
            };
            let icon_box = Rect::new(text.x, text.y + (text.h - 18.) / 2., 18., 18.);
            if matches!(self.drawer, Drawer::Backlinks | Drawer::References)
                && !s(item, "icon").is_empty()
            {
                crate::emoji::paint(ui, icon_box.inset(-2., -2.), s(item, "icon"));
            } else {
                ui.icon(
                    icon_box,
                    icon,
                    if hovered || current {
                        theme::accent()
                    } else {
                        theme::muted()
                    },
                );
            }
            let label = Rect::new(text.x + 30., text.y, text.w - 78., text.h);
            let title = match self.drawer {
                Drawer::Attachments => s(item, "name"),
                Drawer::History if item["deleted"] == true => "已删除的版本",
                _ => s(item, "title"),
            };
            let title = short_label(title);
            let detail = match self.drawer {
                Drawer::History => revision_date(item),
                _ => s(item, "hint").chars().take(128).collect(),
            };
            if detail.is_empty() {
                ui.label(label, title, 14., theme::ink());
            } else {
                ui.label(row(label, 6., 23.), title, 14., theme::ink());
                ui.label(row(label, 29., 21.), &detail, 12., theme::muted());
            }
            if current || self.drawer == Drawer::Attachments {
                let badge = Rect::new(text.right() - 40., text.y + (text.h - 22.) / 2., 40., 22.);
                ui.fill(badge, theme::accent().alpha(0.085), 11.);
                ui.center(
                    badge,
                    if current { "当前" } else { "另存" },
                    12.,
                    theme::accent(),
                );
            } else {
                ui.icon(
                    Rect::new(text.right() - 15., icon_box.y + 1.5, 15., 15.),
                    "chevron-right",
                    theme::muted(),
                );
            }
            if i + 1 < end {
                ui.fill(row(label, ROW - 2., 1.), theme::line().alpha(0.62), 0.);
            }
        }
        let footer = row(r, r.h - 32., 32.);
        if self.drawer == Drawer::Backlinks && self.offset == 0 && end == total {
            ui.center(
                footer,
                if cfg!(target_os = "macos") {
                    "按住 ⌘ 单击正文中的链接可直接跳转"
                } else {
                    "按住 Ctrl 单击正文中的链接可直接跳转"
                },
                12.,
                theme::muted(),
            );
            return;
        }
        ui.center(
            footer,
            &format!("{}–{}  /  {}", self.offset + 1, end, total),
            12.,
            theme::muted(),
        );
        if self.offset > 0 {
            ui.pill(
                Rect::new(footer.x, footer.y, 74., 32.),
                "prevPage",
                "上一页",
                false,
            );
        }
        if end < total {
            ui.pill(
                Rect::new(footer.right() - 74., footer.y, 74., 32.),
                "nextPage",
                "下一页",
                false,
            );
        }
    }
}

fn row(r: Rect, y: f32, h: f32) -> Rect {
    Rect::new(r.x, r.y + y, r.w, h)
}

fn insert_commands(
    locked: bool,
) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    [
        ("fmt:table", "table", "普通表格（Markdown）"),
        ("attach", "clip", "插入附件"),
        ("references", "link", "引用笔记"),
    ]
    .into_iter()
    .chain((!locked).then_some(("ledger", "wallet", "记一笔")))
}

// 上方动作固定，只有下方的数据表列表跟随滚轮和翻页按钮移动。
fn insert_actions(
    ui: &mut Ui<'_, '_>,
    r: Rect,
    locked: bool,
    size: table::Size,
    convert: bool,
) -> f32 {
    ui.bold(row(r, 0., 22.), "正文内容", 13., theme::muted());
    let mut y = 26.;
    for (action, icon, title) in insert_commands(locked) {
        let line = row(r, y, 38.);
        if action == "fmt:table" {
            y += size.draw(ui, line, convert);
            continue;
        }
        if ui.hover(line) {
            ui.fill(line, theme::tint(), 10.);
        }
        ui.hit(line, action);
        ui.icon(
            Rect::new(line.x + 10., line.y + 10., 18., 18.),
            icon,
            theme::accent(),
        );
        ui.label(
            Rect::new(line.x + 40., line.y, line.w - 48., line.h),
            title,
            14.,
            theme::ink(),
        );
        if action == "ledger" {
            ui.link(
                Rect::new(line.right() - 104., line.y + 3., 104., 32.),
                "insertLedger",
                "引用收支表",
            );
        }
        y += 40.;
    }
    ui.fill(row(r, y + 10., 1.), theme::line(), 0.);
    ui.bold(
        row(r, y + 24., 22.),
        "数据表 · 筛选与汇总",
        13.,
        theme::muted(),
    );
    ui.pill(
        Rect::new(r.right() - 112., r.y + y + 19., 110., 32.),
        "newTable",
        "新建数据表",
        true,
    );
    y + 56.
}

fn table_entry(ui: &mut Ui<'_, '_>, r: Rect, item: &Value, index: usize) {
    let icon = if s(item, "id") == "ledger" {
        "wallet"
    } else {
        "table"
    };
    let mid = r.y + r.h / 2.;
    ui.icon(
        Rect::new(r.x + 10., mid - 9., 18., 18.),
        icon,
        theme::accent(),
    );
    ui.label(
        Rect::new(r.x + 40., r.y, r.w - 166., r.h),
        short_label(s(item, "title")),
        14.,
        theme::ink(),
    );
    ui.pill(
        Rect::new(r.right() - 118., mid - 16., 56., 32.),
        &format!("pick:{index}"),
        "插入",
        true,
    );
    ui.link(
        Rect::new(r.right() - 56., mid - 16., 56., 32.),
        &format!("openTable:{index}"),
        "打开",
    );
}

fn details(ui: &mut Ui<'_, '_>, r: Rect, child: bool) -> Rect {
    let mut target = Rect::default();
    for (i, (id, title, hint)) in [
        ("title", "标题", "为笔记命名"),
        (
            "path",
            if child {
                "笔记本 · 修改后将脱离父文档"
            } else {
                "笔记本"
            },
            "用 / 分隔层级",
        ),
        ("tags", "标签", "用逗号分隔多个标签"),
        ("icon", "图标", "可填单个字符或表情"),
        ("date", "日记日期", "YYYY-MM-DD"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = i as f32 * 78.;
        ui.bold(row(r, y, 23.), title, 13., theme::ink());
        let field = row(r, y + 26., 38.);
        if id == "icon" {
            target = Rect::new(field.right() - 82., field.y, 82., field.h);
            ui.field(
                Rect::new(field.x, field.y, field.w - 90., field.h),
                id,
                hint,
                false,
            );
            ui.pill(target, "pickIcon", "选择图标", false);
        } else {
            ui.field(field, id, hint, false);
        }
    }
    ui.label(
        row(r, 382., 22.),
        "留空作为普通笔记，填写日期后可在日历中找到。",
        12.,
        theme::muted(),
    );
    ui.primary(row(r, r.h - 40., 40.), "apply", "保存信息");
    target
}

fn protect(ui: &mut Ui<'_, '_>, r: Rect, locked: bool) {
    let label = if locked {
        "新的单篇密码"
    } else {
        "单篇密码"
    };
    ui.label(row(r, 0., 22.), label, 13., theme::muted());
    ui.field(row(r, 28., 40.), "setPassword", "至少 8 个字符", true);
    ui.label(row(r, 85., 22.), "确认密码", 13., theme::muted());
    ui.field(row(r, 113., 40.), "repeatPassword", "再输入一次", true);
    ui.fill(row(r, 174., 88.), theme::accent().alpha(0.055), 15.);
    let help = r.inset(14., 0.);
    for (i, text) in [
        "请单独保存密码，笔记库恢复码无法解开本篇。",
        "已有明文导出、旧备份和其他设备上的副本",
        "可能保留加锁前的内容。",
    ]
    .iter()
    .enumerate()
    {
        ui.label(
            row(help, 185. + i as f32 * 22., 22.),
            text,
            13.,
            theme::ink(),
        );
    }
    ui.primary(
        row(r, 284., 40.),
        "protect",
        if locked {
            "更新密码"
        } else {
            "设置密码并加锁"
        },
    );
    if locked {
        ui.pill(row(r, r.h - 88., 38.), "relock", "立即锁定这篇笔记", false);
        ui.link(row(r, r.h - 38., 38.), "unprotect", "解除单篇保护");
    }
}

fn warning(ui: &mut Ui<'_, '_>, r: Rect, lines: &[&str]) {
    for (i, text) in lines.iter().enumerate() {
        ui.label(row(r, 8. + 30. * i as f32, 28.), text, 14., theme::ink());
    }
}

fn confirm(ui: &mut Ui<'_, '_>, r: Rect, id: &str, text: &str) {
    ui.pill(
        Rect::new(r.x, r.bottom() - 40., 100., 40.),
        "close",
        "取消",
        false,
    );
    let button = Rect::new(r.right() - 174., r.bottom() - 40., 174., 40.);
    // 深色模式的警示色也用于图标，铺满按钮时降低亮度以衬托白字。
    let opacity = match (theme::dark(), ui.hover(button)) {
        (true, true) => 0.54,
        (true, false) => 0.62,
        (false, true) => 0.94,
        (false, false) => 1.,
    };
    ui.fill(button, theme::red().alpha(opacity), 20.);
    ui.center(button, text, 14., WHITE);
    ui.hit(button, id);
}

// 列表标题可能来自导入的长段落，避免每帧排版整段原文。
fn short_label(title: &str) -> &str {
    let text = title[..title.floor_char_boundary(512)].trim();
    if text.is_empty() {
        "未命名"
    } else {
        text.lines().next().unwrap_or("未命名").trim_end()
    }
}

fn revision_date(version: &Value) -> String {
    let iso = s(version, "updatedAt");
    if let Ok(instant) = chrono::DateTime::parse_from_rfc3339(iso) {
        instant
            .with_timezone(&Local)
            .format("%Y-%m-%d   %H:%M:%S")
            .to_string()
    } else if !iso.is_empty() {
        iso.chars().take(32).collect()
    } else {
        let short_id: String = s(version, "rev").chars().take(8).collect();
        format!("修订 {short_id}")
    }
}

fn preview(ui: &mut Ui<'_, '_>, r: Rect, version: Option<&Value>, current: &str) {
    let footer = row(r, r.h - 40., 40.);
    ui.pill(
        Rect::new(footer.x, footer.y, 108., 40.),
        "clearSelection",
        "返回列表",
        false,
    );
    let Some(item) = version else {
        ui.center(r, "所选版本不可用，请重新选择", 14., theme::muted());
        return;
    };
    ui.label(row(r, 0., 22.), &revision_date(item), 13., theme::muted());
    let title = s(item, "title");
    ui.bold(row(r, 26., 28.), short_label(title), 17., theme::ink());
    if item["deleted"] == true || !item["body"].is_string() {
        ui.label(
            row(r, 70., 24.),
            "此版本没有可还原的正文",
            14.,
            theme::muted(),
        );
        return;
    }

    let paper = row(r, 64., (r.h - 168.).max(0.));
    ui.fill(paper, theme::panel().alpha(0.76), 15.);
    ui.border(paper, theme::line().alpha(0.65), 15.);
    let content = paper.inset(12., 10.);
    let line_count = (content.h / 24.) as usize;
    let body = s(item, "body");
    if body.is_empty() {
        ui.label(row(content, 0., 24.), "正文为空", 14., theme::muted());
    } else {
        let (lines, truncated) = excerpt(body, line_count, content.w, |text| ui.width(text, 14.));
        for (index, line) in lines.iter().enumerate() {
            ui.label(
                row(content, 24. * index as f32, 24.),
                line,
                14.,
                theme::ink(),
            );
        }
        if truncated {
            ui.label(
                row(r, r.h - 98., 22.),
                "… 仅预览开头，还原时将包含完整内容。",
                12.,
                theme::muted(),
            );
        }
    }
    let rev = s(item, "rev");
    if !rev.is_empty() && rev != current {
        ui.label(
            row(r, r.h - 74., 22.),
            "还原后仍可在历史中找到当前版本。",
            12.,
            theme::muted(),
        );
        ui.primary(
            Rect::new(footer.right() - 147., footer.y, 147., 40.),
            "restore",
            "还原此版本",
        );
    } else {
        ui.right(footer, "当前版本", 13., theme::muted());
    }
}

// 限制单次绘制的原文范围。按字素分行，正文只做纯文本预览，不请求远程资源。
fn excerpt(
    body: &str,
    max_lines: usize,
    width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> (Vec<&str>, bool) {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0.;
    let sample = &body[..body.floor_char_boundary(8192)];
    for (byte, grapheme) in sample.grapheme_indices(true) {
        if lines.len() >= max_lines {
            return (lines, true);
        }
        if matches!(grapheme, "\r" | "\n" | "\r\n") {
            lines.push(&sample[start..byte]);
            start = byte + grapheme.len();
            used = 0.;
            continue;
        }
        let advance = measure(grapheme);
        if byte > start && used + advance > width {
            lines.push(&sample[start..byte]);
            if lines.len() >= max_lines {
                return (lines, true);
            }
            start = byte;
            used = 0.;
        }
        used += advance;
    }
    if start < sample.len() {
        lines.push(&sample[start..]);
    }
    (lines, sample.len() < body.len())
}

fn formats(ui: &mut Ui<'_, '_>, r: Rect, source: bool) {
    let groups: &[CommandGroup<'_>] = &[
        (
            "标题与目录",
            &[
                ("h1", "一级标题"),
                ("h2", "二级标题"),
                ("h3", "三级标题"),
                ("toc", "目录"),
            ],
        ),
        (
            "行内格式",
            &[
                ("bold", "粗体"),
                ("italic", "斜体"),
                ("strike", "删除线"),
                ("highlight", "高亮"),
                ("code", "行内代码"),
                ("link", "链接"),
                ("wiki", "双链"),
                ("clear", "清除格式"),
            ],
        ),
        (
            "段落与插入",
            &[
                ("quote", "引用"),
                ("bullet", "无序列表"),
                ("ordered", "有序列表"),
                ("task", "任务清单"),
                ("fence", "代码块"),
                ("math", "公式"),
                ("divider", "分隔线"),
                ("callout", "提示块"),
            ],
        ),
        (
            "普通表格",
            &[
                ("table", "新表格"),
                ("row", "插入行"),
                ("column", "插入列"),
                ("breakCell", "格内换行"),
                ("moveRowUp", "行上移"),
                ("moveRowDown", "行下移"),
                ("moveColumnLeft", "列左移"),
                ("moveColumnRight", "列右移"),
                ("sortAsc", "升序"),
                ("sortDesc", "降序"),
                ("deleteRow", "删除行"),
                ("deleteColumn", "删除列"),
                ("alignLeft", "左对齐"),
                ("alignCenter", "居中"),
                ("alignRight", "右对齐"),
                ("filterTable", "筛选"),
                ("narrowColumn", "缩窄本列"),
                ("widenColumn", "加宽本列"),
                ("resetWidths", "自动列宽"),
                ("deleteTable", "删除整表"),
            ],
        ),
        (
            "编辑与视图",
            &[
                ("undo", "撤销"),
                ("redo", "重做"),
                ("selectAll", "全选"),
                ("source", if source { "即时排版" } else { "源码" }),
            ],
        ),
    ];
    let gap = 6.;
    let w = (r.w - gap * 3.) / 4.;
    let rows: usize = groups
        .iter()
        .map(|(_, entries)| entries.len().div_ceil(4))
        .sum();
    let pitch = ((r.h - groups.len() as f32 * 30.) / rows as f32).min(43.);
    let mut y = 0.;
    for (label, commands) in groups {
        ui.bold(row(r, y, 21.), label, 12., theme::muted());
        y += 24.;
        for (index, (name, caption)) in commands.iter().enumerate() {
            let rect = Rect::new(
                r.x + (index % 4) as f32 * (w + gap),
                r.y + y + (index / 4) as f32 * pitch,
                w,
                (pitch - gap).max(1.),
            );
            ui.pill(rect, &format!("fmt:{name}"), caption, false);
        }
        y += commands.len().div_ceil(4) as f32 * pitch + 4.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_drawers_leave_margin_and_room_for_the_editor() {
        let area = Rect::new(213., 26., 767., 646.);
        for drawer in [
            Drawer::Protect,
            Drawer::Delete,
            Drawer::Details,
            Drawer::Insert,
            Drawer::History,
            Drawer::SaveFailed,
            Drawer::Format,
        ] {
            let sheet = sheet_bounds(area, drawer, true);
            assert!(sheet.x - area.x >= 320.);
            assert!(sheet.y - area.y >= 18.);
            assert!(area.right() - sheet.right() >= 18.);
            assert!(area.bottom() - sheet.bottom() >= 18.);
        }
    }

    #[test]
    fn protected_notes_keep_insert_commands_except_new_ledger_entry() {
        let commands = |locked| {
            insert_commands(locked)
                .map(|(action, _, _)| action)
                .collect::<Vec<_>>()
        };
        assert_eq!(commands(true), ["fmt:table", "attach", "references"]);
        assert_eq!(
            commands(false),
            ["fmt:table", "attach", "references", "ledger"]
        );
    }

    #[test]
    fn imported_title_uses_only_the_first_nonempty_line() {
        assert_eq!(short_label(" \n 一页 \n第二页"), "一页");
        assert_eq!(short_label("  "), "未命名");
        assert!(short_label(&"页".repeat(300)).len() <= 512);
    }

    #[test]
    fn preview_breaks_only_between_graphemes() {
        let (lines, truncated) = excerpt("甲e\u{301}👩‍💻\r\n乙", 3, 2., |_| 1.);
        assert_eq!(lines, ["甲e\u{301}", "👩‍💻", "乙"]);
        assert!(!truncated);
    }

    #[test]
    fn preview_bounds_both_work_and_visible_lines() {
        let (lines, truncated) = excerpt("第一行\n第二行", 1, 200., |_| 1.);
        assert!(truncated);
        assert_eq!(lines, ["第一行"]);
        let huge = "页".repeat(10_000);
        let (lines, truncated) = excerpt(&huge, 5, 100., |_| 0.);
        assert!(truncated);
        assert!(lines[0].len() <= 8192);
    }
}
