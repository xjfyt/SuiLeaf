//! 桌面迁移向导。选择源、只读预检、确认写入和结果核对分别处理。
//! 只保留核心提供的统计与匿名诊断，不将原文、附件或凭据放入视图状态。

use crate::theme;
use crate::ui::*;
use std::path::Path;
use winit::keyboard::{Key, NamedKey};

/// 长路径保留可识别的目录尾部，截断点落在字符边界。
pub(super) fn path_label(ui: &mut Ui<'_, '_>, area: Rect, path: &str, size: f32, color: Color) {
    if ui.width(path, size) <= area.w {
        ui.label(area, path, size, color);
        return;
    }
    ui.label(Rect::new(area.x, area.y, 20., area.h), "…", size, color);
    let tail_area = Rect::new(area.x + 20., area.y, area.w - 20., area.h);
    let mut left = 0;
    let mut right = path.len();
    while left < right {
        let middle = path.floor_char_boundary(left + (right - left) / 2);
        if ui.width(&path[middle..], size) > tail_area.w {
            left = path.ceil_char_boundary(middle + 1);
        } else {
            right = middle;
        }
    }
    ui.label(tail_area, &path[left..], size, color);
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Format {
    #[default]
    Siyuan,
    Markdown,
}

impl Format {
    fn key(self) -> &'static str {
        match self {
            Self::Siyuan => "siyuan",
            Self::Markdown => "markdown",
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    #[default]
    Selected,
    Preview,
    Confirm,
    Complete {
        imported: u64,
        skipped: u64,
    },
}

#[derive(Default)]
pub(super) struct Migration {
    source: String,
    format: Format,
    stage: Stage,
    pending: Option<String>,
    report: Value,
    page: usize,
    page_size: usize,
}

impl Migration {
    pub(super) fn confirming(&self) -> bool {
        self.stage == Stage::Confirm
    }

    fn reset_report(&mut self) {
        self.stage = Stage::Selected;
        self.pending = None;
        self.report = Value::Null;
        self.page = 0;
    }

    fn select(&mut self, path: &Path) -> Result<()> {
        self.reset_report();
        self.source.clear();
        let source = path.to_str().context("请选择名称可以显示的文件夹")?;
        if !path.is_absolute() || source.chars().any(char::is_control) {
            bail!("请选择本地文件夹");
        }
        // 具体目录类型、链接和内容由后台预检，避免在界面线程读取大目录。
        self.source = source.to_owned();
        Ok(())
    }

    fn request(&self, apply: bool) -> Result<Value> {
        if self.source.is_empty() {
            bail!("请先选择文件夹");
        }
        let mut req = json!({
            "op": if apply { "import" } else { "importPreview" },
            "format": self.format.key(),
            "path": self.source
        });
        if apply {
            if self.stage != Stage::Confirm || self.objects() == 0 {
                bail!("请先核对预检结果并确认导入");
            }
            let hash = self.report["fingerprint"]
                .as_str()
                .filter(|x| !x.is_empty())
                .context("缺少来源校验，请重新预检")?;
            req["fingerprint"] = json!(hash);
        }
        Ok(req)
    }

    fn start(&mut self, ctx: &mut Ctx, apply: bool) -> Result<()> {
        let req = self.request(apply)?;
        let token = format!("migration-{}", uuid::Uuid::new_v4());
        ctx.start(&token, req)?;
        if !apply {
            self.reset_report();
        }
        self.pending = Some(token);
        Ok(())
    }

    fn finish(&mut self, token: &str, result: Result<Value>) -> Result<()> {
        if self.pending.as_deref() != Some(token) {
            return Ok(());
        }
        let applied = self.stage == Stage::Confirm;
        // 任何失败或回执丢失都要求重新预检。
        self.reset_report();
        let mut response = result?;
        let (report, next) = if applied {
            let imported = response["imported"]
                .as_u64()
                .context("缺少导入计数，请核对笔记库")?;
            let skipped = response["skipped"]
                .as_u64()
                .context("缺少跳过计数，请核对笔记库")?;
            (
                response["report"].take(),
                Stage::Complete { imported, skipped },
            )
        } else {
            if !response["fingerprint"]
                .as_str()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                bail!("预检未返回来源校验，无法导入");
            }
            (response, Stage::Preview)
        };
        if report["format"] != self.format.key()
            || !report["counts"]["objects"].is_u64()
            || !report["incomplete"].is_boolean()
            || !report["issues"].is_array()
        {
            bail!("迁移报告不完整，请重新预检并核对笔记库");
        }
        self.report = report;
        // 不在界面驻留已存在记录的完整 ID 列表。
        if let Some(map) = self.report.as_object_mut() {
            map.remove("alreadyPresent");
        }
        self.stage = next;
        Ok(())
    }

    fn objects(&self) -> u64 {
        self.report["counts"]["objects"].as_u64().unwrap_or(0)
    }

    fn issues(&self) -> &[Value] {
        self.report["issues"].as_array().map_or(&[], Vec::as_slice)
    }

    fn pages(&self) -> usize {
        self.issues().len().div_ceil(self.page_size.max(1)).max(1)
    }

    fn flip(&mut self, delta: isize) {
        self.page = self.page.saturating_add_signed(delta).min(self.pages() - 1);
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        match id {
            "migration.siyuan" | "migration.markdown" => {
                let format = if id == "migration.siyuan" {
                    Format::Siyuan
                } else {
                    Format::Markdown
                };
                if format != self.format {
                    self.reset_report();
                    self.format = format;
                    self.source.clear();
                }
            }
            "migration.choose" => {
                let title = match self.format {
                    Format::Siyuan => "选择思源工作空间的离线副本",
                    Format::Markdown => "选择 Markdown 文件夹",
                };
                if let Some(path) = rfd::FileDialog::new().set_title(title).pick_folder() {
                    self.select(&path)?;
                }
            }
            "migration.preview" => self.start(ctx, false)?,
            "migration.review" if self.stage == Stage::Preview && self.objects() > 0 => {
                self.stage = Stage::Confirm;
            }
            "migration.cancel" if self.stage == Stage::Confirm => self.stage = Stage::Preview,
            "migration.apply" => self.start(ctx, true)?,
            "migration.previous" => self.flip(-1),
            "migration.next" => self.flip(1),
            "migration.library" => ctx.go(Route::Library),
            _ => {}
        }
        Ok(())
    }

    fn draw_source(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let (x, y, w) = (area.x, area.y, area.w);
        ui.bold(
            Rect::new(x + 3., y, w - 236., 38.),
            "导入来源",
            16.,
            theme::ink(),
        );
        let picker = Rect::new(area.right() - 216., y, 216., 38.);
        ui.glass(picker, 19.);
        for (i, (format, id, label)) in [
            (Format::Siyuan, "migration.siyuan", "思源笔记"),
            (Format::Markdown, "migration.markdown", "Markdown"),
        ]
        .into_iter()
        .enumerate()
        {
            let rect = Rect::new(picker.x + 4. + i as f32 * 105., y + 4., 103., 30.);
            ui.pill(rect, id, label, self.format == format);
        }
    }

    /// 空状态保留单个主要操作。选中目录后在原位置展示路径，写入前仍须独立预检。
    fn draw_picker(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let empty = self.source.is_empty();
        let middle = area.x + area.w / 2.;
        let y = area.y + area.h / 2. - 106.;
        let card = Rect::new(area.x, y - 36., area.w, 284.);
        ui.glass(card, 26.);
        let medallion = Rect::new(middle - 32., y, 64., 64.);
        ui.fill(medallion, theme::tint().alpha(0.82), 32.);
        ui.border(medallion, theme::accent().alpha(0.15), 32.);
        ui.icon(medallion.inset(14., 14.), "folder", theme::accent());
        let badge = Rect::new(middle + 10., y + 41., 27., 27.);
        ui.fill(badge, theme::accent(), 13.5);
        ui.border(badge, theme::panel(), 13.5);
        ui.icon(
            badge.inset(6., 6.),
            if empty { "import" } else { "check" },
            if theme::dark() { theme::bg() } else { WHITE },
        );
        let title = match (self.format, empty) {
            (Format::Siyuan, true) => "拖入思源工作空间副本",
            (Format::Markdown, true) => "拖入 Markdown 文件夹",
            (_, false) => "已选择文件夹",
        };
        let title_width = (ui.width(title, 20.) + 4.).min(area.w);
        ui.bold(
            Rect::new(middle - title_width / 2., y + 80., title_width, 31.),
            title,
            20.,
            theme::ink(),
        );
        let caption = Rect::new(area.x + 32., y + 117., area.w - 64., 26.);
        if empty {
            let hint = match self.format {
                Format::Siyuan => "关闭思源后复制工作空间，选择包含 data 目录的副本。",
                Format::Markdown => "保留原有目录层级，并检查笔记引用的本地附件。",
            };
            ui.center(caption, hint, 14., theme::muted());
            ui.primary(
                Rect::new(middle - 67., y + 172., 134., 38.),
                "migration.choose",
                "选择文件夹…",
            );
        } else {
            let path_width = (ui.width(&self.source, 14.) + 1.).min(caption.w);
            path_label(
                ui,
                Rect::new(middle - path_width / 2., caption.y, path_width, caption.h),
                &self.source,
                14.,
                theme::muted(),
            );
            ui.pill(
                Rect::new(middle - 134., y + 172., 128., 38.),
                "migration.choose",
                "更换文件夹…",
                false,
            );
            ui.primary(
                Rect::new(middle + 6., y + 172., 128., 38.),
                "migration.preview",
                "开始预检",
            );
        }
        ui.center(
            Rect::new(area.x, card.bottom() + 15., area.w, 24.),
            "预检仅在本机读取。确认后才会写入笔记库，原件保持不变。",
            13.,
            theme::muted(),
        );
    }

    fn draw_folder(&self, ui: &mut Ui<'_, '_>, bar: Rect) {
        ui.glass(bar, 19.);
        let badge = Rect::new(bar.x + 14., bar.y + (bar.h - 36.) / 2., 36., 36.);
        ui.fill(badge, theme::tint().alpha(0.85), 18.);
        ui.icon(badge.inset(8., 8.), "folder", theme::accent());
        path_label(
            ui,
            Rect::new(badge.right() + 12., bar.y, bar.w - 202., bar.h),
            &self.source,
            14.,
            theme::ink(),
        );
        ui.pill(
            Rect::new(bar.right() - 130., bar.y + (bar.h - 33.) / 2., 116., 33.),
            "migration.choose",
            "更换文件夹…",
            false,
        );
    }

    fn draw_report(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let (x, y, w) = (area.x, area.y, area.w);
        let counts = &self.report["counts"];
        let keys = [
            ("文档", "notes"),
            ("日记", "diaries"),
            ("日期", "dates"),
            ("普通表", "ordinaryTables"),
            ("数据表", "tables"),
            ("明细行", "rows"),
            ("附件", "assets"),
        ];
        let col = (w - 16.) / keys.len() as f32;
        let counts_area = Rect::new(x, y, w, 77.);
        ui.glass(counts_area, 20.);
        for (i, (label, key)) in keys.into_iter().enumerate() {
            let left = x + 8. + i as f32 * col;
            if matches!(i, 3 | 6) {
                ui.fill(Rect::new(left, y + 19., 1., 39.), theme::line(), 0.);
            }
            ui.center(
                Rect::new(left, y + 41., col, 22.),
                label,
                12.,
                theme::muted(),
            );
            let value = counts[key]
                .as_u64()
                .map_or_else(|| "—".into(), |n| n.to_string());
            let size = if ui.width(&value, 20.) > col - 10. {
                16.
            } else {
                20.
            };
            let width = (ui.width(&value, size) + 2.).min(col);
            ui.bold(
                Rect::new(left + (col - width) / 2., y + 10., width, 32.),
                &value,
                size,
                theme::ink(),
            );
        }
        let incomplete = self.report["incomplete"] == true;
        let issue_count = self.issues().len();
        let skipped = counts["skipped"].as_u64().unwrap_or(0);
        let heading = if incomplete {
            "部分内容需核对"
        } else if issue_count > 0 {
            "预检提醒"
        } else if self.objects() == 0 {
            "没有可导入内容"
        } else {
            "预检通过"
        };
        let needs_review = incomplete || self.objects() == 0;
        let tone = if needs_review {
            theme::gold()
        } else {
            theme::accent()
        };
        let title_y = counts_area.bottom() + 14.;
        ui.icon(
            Rect::new(x + 1., title_y + 7., 19., 19.),
            if needs_review { "alert" } else { "check" },
            tone,
        );
        let heading_w = ui.width(heading, 15.) + 6.;
        ui.bold(
            Rect::new(x + 29., title_y, heading_w, 33.),
            heading,
            15.,
            theme::ink(),
        );
        let note_left = x + heading_w + 39.;
        ui.label(
            Rect::new(note_left, title_y, area.right() - note_left - 168., 33.),
            &format!("{} 项记录，跳过 {skipped} 项", self.objects()),
            13.,
            theme::muted(),
        );
        let line = 32.;
        let top = title_y + 46.;
        self.page_size = (((area.bottom() - top - 8.) / line).floor() as usize).max(1);
        self.flip(0);
        if issue_count == 0 {
            let message = if self.objects() == 0 {
                "请检查来源类型和所选目录，再次预检。"
            } else if matches!(self.stage, Stage::Complete { .. }) {
                "请保留原件，核对笔记与附件后再切换日常使用。"
            } else {
                "未发现异常。请保留原件，导入前建议为当前笔记库创建加密备份。"
            };
            ui.label(
                Rect::new(x + 29., top - 11., w - 30., line),
                message,
                13.,
                theme::muted(),
            );
            return;
        }
        let pages = self.pages();
        if pages > 1 {
            let pos = Rect::new(area.right() - 119., title_y, 80., 32.);
            ui.center(
                pos,
                &format!("{} / {pages}", self.page + 1),
                13.,
                theme::muted(),
            );
            if self.page > 0 {
                ui.icon_button(
                    Rect::new(pos.x - 33., pos.y, 32., 32.),
                    "migration.previous",
                    "chevron-left",
                    "上一页",
                );
            }
            if self.page + 1 < pages {
                ui.icon_button(
                    Rect::new(pos.right() + 1., pos.y, 32., 32.),
                    "migration.next",
                    "chevron-right",
                    "下一页",
                );
            }
        }
        let remaining = issue_count - self.page * self.page_size;
        let visible = remaining.min(self.page_size);
        ui.glass(Rect::new(x, top - 8., w, visible as f32 * line + 16.), 18.);
        for (i, item) in self
            .issues()
            .iter()
            .skip(self.page * self.page_size)
            .take(self.page_size)
            .enumerate()
        {
            let row_y = top + line * i as f32;
            let code = item["code"].as_str().unwrap_or_default();
            let count = item["count"].as_u64().unwrap_or(1);
            let source = item["source"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches("source-");
            let short: String = source.chars().take(12).collect();
            ui.label(
                Rect::new(x + 18., row_y, w - 278., line),
                issue_name(code),
                13.,
                theme::ink(),
            );
            ui.right(
                Rect::new(area.right() - 251., row_y, 74., line),
                &format!("{count} 项"),
                13.,
                theme::accent(),
            );
            ui.right(
                Rect::new(area.right() - 175., row_y, 157., line),
                &format!("来源  {short}"),
                12.,
                theme::muted(),
            );
        }
    }

    fn draw_controls(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let bar = Rect::new(area.x, area.bottom() - 59., area.w, 59.);
        ui.glass(bar, 23.);
        let y = bar.y + 11.;
        let last = Rect::new(area.right() - 137., y, 125., 37.);
        let back = Rect::new(last.x - 110., y, 100., 37.);
        let hint = Rect::new(area.x + 18., y, area.w - 278., 37.);
        let partial = self.report["incomplete"] == true;
        match self.stage {
            Stage::Selected => {}
            Stage::Preview => {
                ui.label(
                    hint,
                    if partial {
                        "部分内容无法完整转换，请先查看上方报告。"
                    } else {
                        "导入到当前笔记库，保留原始文件。"
                    },
                    13.,
                    if partial {
                        theme::gold()
                    } else {
                        theme::muted()
                    },
                );
                ui.pill(
                    if self.objects() > 0 { back } else { last },
                    "migration.preview",
                    "重新预检",
                    false,
                );
                if self.objects() > 0 {
                    ui.primary(last, "migration.review", "核对并导入");
                }
            }
            Stage::Confirm => {
                ui.label(
                    hint,
                    if ui.ctx.status["autoSync"] == true {
                        "导入的记录将随本库同步至已配置的云端。"
                    } else {
                        "将写入当前笔记库。保留原件，便于复核。"
                    },
                    13.,
                    theme::gold(),
                );
                // 改变确认按钮位置，避免在「核对并导入」上双击直接触发写入。
                ui.pill(last, "migration.cancel", "取消", false);
                ui.primary(
                    back,
                    "migration.apply",
                    if partial {
                        "确认部分导入"
                    } else {
                        "确认导入"
                    },
                );
            }
            Stage::Complete { imported, skipped } => {
                let existing = self.report["counts"]["alreadyPresent"]
                    .as_u64()
                    .unwrap_or(0);
                let failed = skipped.saturating_sub(existing);
                let text = if partial || failed > 0 {
                    "请核对"
                } else {
                    "导入完成"
                };
                ui.bold(
                    hint,
                    &format!(
                        "{text}  ·  新增 {imported}  ·  已有 {existing}  ·  其余跳过 {failed}"
                    ),
                    13.,
                    if partial || failed > 0 {
                        theme::gold()
                    } else {
                        theme::accent()
                    },
                );
                ui.pill(back, "migration.preview", "重新预检", false);
                ui.primary(last, "migration.library", "查看笔记");
            }
        }
    }
}

impl Panel for Migration {
    fn enter(&mut self, _ctx: &mut Ctx, _route: Route) -> Result<()> {
        *self = Self::default();
        Ok(())
    }

    fn leave(&mut self, _ctx: &mut Ctx) -> Result<()> {
        *self = Self::default();
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        self.draw_source(ui, area);
        if self.stage == Stage::Selected {
            self.draw_picker(ui, Rect::new(area.x, area.y + 38., area.w, area.h - 77.));
            return;
        }
        self.draw_folder(ui, Rect::new(area.x, area.y + 53., area.w, 60.));
        self.draw_report(ui, Rect::new(area.x, area.y + 127., area.w, area.h - 202.));
        self.draw_controls(ui, area);
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        match input {
            Input::Done(token, result) => self.finish(&token, result)?,
            _ if self.pending.is_some() => {}
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Drop(path) => self.select(&path)?,
            Input::Scroll(_, _, _, dy) if dy.abs() >= 1. => self.flip(if dy > 0. { 1 } else { -1 }),
            Input::Key(Key::Named(NamedKey::PageDown), _) => self.flip(1),
            Input::Key(Key::Named(NamedKey::PageUp), _) => self.flip(-1),
            Input::Key(Key::Named(NamedKey::Escape), _) if self.stage == Stage::Confirm => {
                self.stage = Stage::Preview
            }
            _ => {}
        }
        Ok(())
    }
}

fn issue_name(code: &str) -> &str {
    match code {
        "unreadableFolder" => "无法打开文件夹",
        "unreadableFile" | "notRegularFile" => "无法读取普通文件",
        "fileTooLarge" => "文件超过读取上限",
        "changedFile" => "读取时文件有变化",
        "unsafePath" => "已拦截不安全路径或链接",
        "pathTooDeep" => "目录层次超出限制",
        "missingNotebookInfo" => "缺少笔记本信息",
        "invalidWorkspace" => "无法识别思源工作空间，请检查所选目录",
        "invalidJson" | "invalidDocument" => "无法解析文档",
        "invalidUtf8" => "无法识别字符编码",
        "unsupportedLinkSyntax" => "链接格式暂不支持",
        "encryptedNotebook" => "加密笔记本需从思源授权导出",
        "missingAsset" | "missingMediaSource" => "附件缺失或未下载",
        "blockedAsset" => "附件路径受限",
        "remoteAsset" => "外部资源保留链接，不自动下载",
        "missingParent" => "上级目录缺失",
        "duplicateId" => "标识重复",
        "ambiguousDate" => "日期需核对",
        "sameDay" => "同日多篇，分别保留",
        "missingTable" | "missingAttributeViewId" => "无法找到对应数据表",
        "unreferencedTable" => "没有直接引用的数据表",
        "missingReference" | "missingBlockId" | "missingAnnotationTarget" => "引用目标缺失",
        "unsupportedNode" | "unsupportedRule" | "unsupportedTextMark" | "unsupportedTableNode" => {
            "部分内容无法按原格式转换"
        }
        "staticHtml" | "staticQuery" | "avStaticColumn" | "avStaticDisplay" => {
            "动态内容仅保留静态结果"
        }
        "avAlternateLayout" => "数据视图改用表格布局",
        "avUnsupportedFilter"
        | "avUnsupportedSort"
        | "avUnsupportedGroup"
        | "avUnsupportedSummary" => "需核对表格中的筛选、排序、分组或统计",
        "avInvalidNumber" | "avInvalidDate" => "单元格中的数值或日期无效",
        "avDateRangeStartOnly" => "日期范围仅展示起始日期",
        "avInactiveAutomation" => "表格自动化已停用",
        "avMultipleSingleSelection" => "单选字段包含多个值",
        "avUnknownViewColumn" | "avUnmatchedCell" | "avDuplicateCell" | "avCellSchemaMismatch" => {
            "单元格或列存在冲突"
        }
        "archivedInlineStyle" => "原行内样式保留在归档",
        "emptyTable" => "空表格",
        "inactiveLink" => "链接已停用",
        _ => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Migration {
        let mut state = Migration {
            source: "fixture".into(),
            pending: Some("session".into()),
            ..Default::default()
        };
        let report = json!({"format":"siyuan","incomplete":true,"counts":{"objects":1},
            "issues":[{"code":"missingAsset"}],"fingerprint":"f".repeat(64)});
        state.finish("session", Ok(report)).unwrap();
        state
    }

    #[test]
    fn import_requires_confirmation_and_binds_source_snapshot() {
        let mut state = ready();
        assert!(state.request(true).is_err());
        state.stage = Stage::Confirm;
        let req = state.request(true).unwrap();
        assert_eq!(req["fingerprint"], "f".repeat(64));
        assert_eq!(req["format"], "siyuan");
        assert_eq!(req["path"], "fixture");
        state.select(&std::env::temp_dir()).unwrap();
        assert!(state.request(true).is_err());
    }

    #[test]
    fn ignores_late_results_and_invalidates_failed_import() {
        let mut state = ready();
        state.finish("stale", Err(anyhow!("stale"))).unwrap();
        assert!(state.stage == Stage::Preview);
        state.stage = Stage::Confirm;
        state.pending = Some("apply".into());
        assert!(state.finish("apply", Err(anyhow!("interrupted"))).is_err());
        assert!(state.request(true).is_err());
        assert!(state.report.is_null());
    }

    #[test]
    fn pages_stay_within_report() {
        let mut state = ready();
        state.page_size = 2;
        state.report["issues"] = json!([{}, {}, {}, {}, {}]);
        state.flip(3);
        assert_eq!(state.page, 2);
        state.flip(-4);
        assert_eq!(state.page, 0);
    }

    #[test]
    fn completed_import_has_no_replay_and_no_retained_record_ids() {
        let mut state = ready();
        state.stage = Stage::Confirm;
        state.pending = Some("apply".into());
        let mut report = state.report.clone();
        report["alreadyPresent"] = json!(["retained-id"]);
        state
            .finish(
                "apply",
                Ok(json!({"imported":0,"skipped":1,"report":report})),
            )
            .unwrap();
        assert!(matches!(
            state.stage,
            Stage::Complete {
                imported: 0,
                skipped: 1
            }
        ));
        assert!(state.report.get("alreadyPresent").is_none());
        assert!(state.request(true).is_err());
    }
}
