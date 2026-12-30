//! 表格笔记的导入与导出。导入确认复用预览时的同一份文本。
//! 导出先在核心生成快照，用户选择路径后再次核实范围，最后只创建新文件。

use crate::{theme, ui::*};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    thread::{self, JoinHandle},
};
use uuid::Uuid;

const LIMIT: u64 = 16 * 1024 * 1024;
const TITLE: &str = "csv-new-title";

#[derive(Default)]
pub(super) struct Transfer {
    preview: Option<Preview>,
    pending: Option<(String, Scope, Request)>,
    io: Option<(Scope, JoinHandle<Result<Receipt>>)>,
}

struct Preview {
    scope: Scope,
    source: String,
    cells: Vec<Vec<String>>,
    columns: usize,
    rows: usize,
}

struct Scope {
    vault: String,
    id: String,
    rev: Value,
    view: Value,
}

impl Scope {
    fn new(vault: &str, table: &Value, view: &Value) -> Result<Self> {
        let id = table["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("请先打开表格笔记")?;
        if table["locked"] == true || table["deleted"] == true || table["conflict"] == true {
            bail!("无法访问这篇表格笔记");
        }
        Ok(Self {
            vault: vault.into(),
            id: id.to_owned(),
            rev: table["rev"].clone(),
            view: view.clone(),
        })
    }

    fn verify(&self, vault: &str, table: &Value, view: &Value) -> Result<()> {
        if self.vault != vault
            || table["id"].as_str() != Some(self.id.as_str())
            || table["rev"] != self.rev
            || table["locked"] == true
            || table["deleted"] == true
            || table["conflict"] == true
            || view != &self.view
        {
            bail!("笔记、权限或视图有变动，请重新打开表格笔记核对");
        }
        Ok(())
    }
}

enum Request {
    Preview {
        source: String,
        title: String,
    },
    Import,
    Export {
        all: bool,
    },
    Verify {
        path: PathBuf,
        text: String,
        count: u64,
    },
}

enum Receipt {
    Read { source: String, title: String },
    Written(u64),
}

impl Preview {
    fn parse(scope: Scope, source: String, result: &Value) -> Result<Self> {
        let cols = result["columns"]
            .as_array()
            .filter(|c| !c.is_empty())
            .context("未找到表头")?;
        let rows = result["rows"].as_array().context("无法预览表格")?;
        let mut cells = vec![Vec::new(); rows.len().min(4) + 1];
        for col in cols.iter().take(4) {
            let id = col["id"].as_str().context("缺少列标识")?;
            cells[0].push(compact(&col["name"]));
            for (idx, row) in rows.iter().take(4).enumerate() {
                cells[idx + 1].push(compact(&row[id]));
            }
        }
        Ok(Self {
            scope,
            source,
            cells,
            columns: cols.len(),
            rows: rows.len(),
        })
    }

    fn draw(&self, ui: &mut Ui<'_, '_>, a: Rect) {
        let sheet = Rect::new(a.x, a.y + 65., a.w, 405.);
        ui.glass(sheet, 24.);
        let row = |y: f32, h| Rect::new(sheet.x + 24., sheet.y + y, sheet.w - 48., h);
        let title = row(23., 36.);
        ui.bold(title, "笔记标题", 14., theme::ink());
        ui.field(
            Rect::new(title.x + 88., title.y, title.w - 88., title.h),
            TITLE,
            "输入表格笔记标题",
            false,
        );

        let summary = row(83., 24.);
        ui.icon(
            Rect::new(summary.x, summary.y + 3., 18., 18.),
            "table",
            theme::accent(),
        );
        ui.bold(
            Rect::new(summary.x + 26., summary.y, summary.w - 260., summary.h),
            &format!("{} 列   ·   {} 行", self.columns, self.rows),
            14.,
            theme::ink(),
        );
        let sample = if self.columns > 4 || self.rows > 4 {
            format!("显示前 {} 列、{} 行", self.columns.min(4), self.rows.min(4))
        } else {
            "已显示全部行列".to_owned()
        };
        ui.right(summary, &sample, 12., theme::muted());

        let grid = row(120., 200.);
        let cell_width = grid.w / self.columns.min(4) as f32;
        ui.fill(grid, card(ui, 0.54), 16.);
        for (index, cells) in self.cells.iter().enumerate() {
            let strip = Rect::new(grid.x, grid.y + index as f32 * 40., grid.w, 40.);
            if index == 0 {
                ui.fill(strip, theme::accent().alpha(0.075), 12.);
            } else if index > 1 {
                ui.fill(
                    Rect::new(strip.x + 12., strip.y, strip.w - 24., 1.),
                    theme::ink().alpha(0.065),
                    0.,
                );
            }
            for (col, text) in cells.iter().enumerate() {
                let cell = Rect::new(
                    strip.x + col as f32 * cell_width,
                    strip.y,
                    cell_width,
                    strip.h,
                )
                .inset(14., 0.);
                if index == 0 {
                    ui.bold(cell, text, 13., theme::accent());
                } else {
                    ui.label(cell, text, 13., theme::ink());
                }
            }
        }
        if self.rows == 0 {
            ui.center(
                row(160., 160.),
                "仅有表头，导入后可添加记录",
                14.,
                theme::muted(),
            );
        }
        ui.border(grid, rim(ui), 16.);
        ui.label(
            row(344., 27.),
            "单元格按文本导入，不执行公式。导入后可调整列类型。",
            13.,
            theme::muted(),
        );
        let y = sheet.bottom() + 24.;
        ui.pill(
            Rect::new(sheet.right() - 244., y, 104., 37.),
            "csv:cancel",
            "放弃预览",
            false,
        );
        ui.primary(
            Rect::new(sheet.right() - 130., y, 130., 37.),
            "csv:confirm",
            "新建表格笔记",
        );
    }
}

fn card(ui: &Ui<'_, '_>, opacity: f32) -> Color {
    if theme::dark() {
        theme::panel()
    } else if ui.surface.reduced_transparency {
        theme::bg()
    } else {
        theme::bg().alpha(opacity)
    }
}

fn rim(ui: &Ui<'_, '_>) -> Color {
    if ui.surface.increased_contrast {
        theme::muted()
    } else {
        theme::line().alpha(0.75)
    }
}

// 单一的半透明色带强调拖放区域，文字和文件操作保留在前景。
fn drop_target(ui: &mut Ui<'_, '_>, r: Rect) {
    use plinth_render::{ColorStop, GradientShape};
    ui.glass(r, 26.);
    if !ui.surface.reduced_transparency && !ui.surface.increased_contrast {
        ui.f.fill_gradient(
            r.inset(1., 1.),
            25.,
            GradientShape::Linear(118.),
            &[
                ColorStop::new(theme::accent().alpha(0.08), 0.),
                ColorStop::new(theme::bg().alpha(0.10), 0.48),
                ColorStop::new(theme::tint().alpha(0.42), 1.),
            ],
            r,
        );
    }
    let mid = r.x + r.w / 2.;
    let icon = Rect::new(mid - 23., r.y + 22., 46., 46.);
    ui.glass(icon, 23.);
    ui.icon(icon.inset(11., 11.), "upload", theme::accent());
    let title = "拖入 CSV 或 TSV 文件";
    let width = ui.width(title, 18.) + 6.;
    ui.bold(
        Rect::new(mid - width / 2., r.y + 76., width, 27.),
        title,
        18.,
        theme::ink(),
    );
    ui.center(
        Rect::new(r.x, r.y + 107., r.w, 22.),
        "导入时新建表格笔记，首行用作列名。UTF-8 编码，最大 16 MiB。",
        13.,
        theme::muted(),
    );
    ui.primary(
        Rect::new(mid - 138., r.y + 150., 124., 36.),
        "csv:pick",
        "选择文件",
    );
    ui.pill(
        Rect::new(mid - 2., r.y + 150., 144., 36.),
        "csv:paste",
        "粘贴表格选区",
        false,
    );
}

// 两个导出范围都有独立的按钮及行数，不需要记住上一次选项。
fn export_option(ui: &mut Ui<'_, '_>, r: Rect, id: &str, title: &str, count: u64, icon: &str) {
    let hover = ui.hover(r);
    ui.hit(r, id);
    ui.fill(r, if hover { theme::tint() } else { card(ui, 0.68) }, 16.);
    ui.border(
        r,
        if hover && !ui.surface.increased_contrast {
            theme::accent().alpha(0.36)
        } else {
            rim(ui)
        },
        16.,
    );
    let center_y = r.y + r.h / 2.;
    ui.icon(
        Rect::new(r.x + 16., center_y - 10., 20., 20.),
        icon,
        theme::accent(),
    );
    ui.bold(
        Rect::new(r.x + 48., r.y, 72., r.h),
        title,
        14.,
        theme::ink(),
    );
    ui.right(
        Rect::new(r.x + 120., r.y, r.w - 170., r.h),
        &format!("{count} 行"),
        13.,
        theme::muted(),
    );
    ui.icon(
        Rect::new(r.right() - 34., center_y - 9., 18., 18.),
        "download",
        if hover {
            theme::accent()
        } else {
            theme::muted()
        },
    );
}

// 限制单元格绘制成本。预览裁切不改变实际导入内容。
fn compact(value: &Value) -> String {
    let mut chars = value.as_str().unwrap_or_default().chars();
    let mut text: String = chars
        .by_ref()
        .take(100)
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}

impl Transfer {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || self.io.is_some()
    }

    pub(super) fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect, table: &Value, result: &Value) {
        let w = area.w.min(900.);
        let a = Rect::new(area.x + (area.w - w) / 2., area.y, w, area.h);
        if self.busy() {
            let badge = Rect::new(a.x + (w - 212.) / 2., a.y + (a.h - 52.) / 2., 212., 52.);
            ui.glass(badge, 26.);
            ui.icon(
                Rect::new(badge.x + 23., badge.y + 16., 20., 20.),
                "refresh",
                theme::accent(),
            );
            ui.center(
                Rect::new(badge.x + 42., badge.y, badge.w - 50., badge.h),
                "正在处理表格…",
                14.,
                theme::ink(),
            );
            return;
        }
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::new(a.x + x, a.y + y, w, h);
        ui.icon_button(
            at(0., 2., 38., 38.),
            "csv:back",
            "chevron-left",
            "返回表格笔记",
        );
        let title = if self.preview.is_some() {
            "导入预览"
        } else {
            "导入与导出"
        };
        ui.bold(at(50., 0., w - 50., 42.), title, 24., theme::ink());
        if let Some(preview) = &self.preview {
            return preview.draw(ui, a);
        }

        drop_target(ui, at(0., 65., w, 211.));

        let panel = at(0., 297., w, 231.);
        ui.glass(panel, 26.);
        let title = compact(&table["title"]);
        ui.bold(at(26., 321., 128., 26.), "导出 CSV", 18., theme::ink());
        ui.right(at(180., 321., w - 206., 26.), &title, 14., theme::accent());
        let errors = result["errors"].as_array().map_or(0, Vec::len);
        let hint = if errors > 0 {
            format!("{errors} 个出错的单元格将留空。导出全部记录会包含隐藏列。")
        } else {
            "当前视图保留筛选、排序和可见列。导出全部记录会包含隐藏列。".to_owned()
        };
        ui.label(
            at(26., 352., w - 52., 23.),
            &hint,
            13.,
            if errors > 0 {
                theme::red()
            } else {
                theme::muted()
            },
        );

        let half = (w - 64.) / 2.;
        export_option(
            ui,
            at(26., 392., half, 56.),
            "csv:view",
            "当前视图",
            result["visible"].as_u64().unwrap_or_default(),
            "filter",
        );
        export_option(
            ui,
            at(38. + half, 392., half, 56.),
            "csv:all",
            "全部记录",
            result["total"].as_u64().unwrap_or_default(),
            "table",
        );

        ui.fill(at(26., 466., w - 52., 1.), theme::ink().alpha(0.06), 0.);
        ui.bold(at(26., 479., 81., 24.), "明文文件", 13., theme::gold());
        ui.label(
            at(103., 479., w - 129., 24.),
            "跳过已锁定或有冲突的记录，不覆盖已有文件。",
            13.,
            theme::muted(),
        );
    }

    fn request(&mut self, ctx: &mut Ctx, scope: Scope, job: Request, req: Value) -> Result<()> {
        let token = format!("csv-{}", Uuid::new_v4());
        ctx.start(&token, req)?;
        self.pending = Some((token, scope, job));
        Ok(())
    }

    fn preview(
        &mut self,
        ctx: &mut Ctx,
        scope: Scope,
        source: String,
        title: String,
    ) -> Result<()> {
        if source.is_empty() || source.len() > LIMIT as usize {
            bail!("请提供非空表格，最大 16 MiB");
        }
        let request = json!({"op":"csvPreview","text":source});
        self.request(ctx, scope, Request::Preview { source, title }, request)
    }

    fn worker(
        &mut self,
        scope: Scope,
        run: impl FnOnce() -> Result<Receipt> + Send + 'static,
    ) -> Result<()> {
        let task = thread::Builder::new()
            .name("csv-file".into())
            .spawn(run)
            .context("无法启动表格文件任务")?;
        self.io = Some((scope, task));
        Ok(())
    }

    fn reply(
        &mut self,
        ctx: &mut Ctx,
        scope: Scope,
        job: Request,
        mut response: Value,
    ) -> Result<Option<String>> {
        match job {
            Request::Preview { source, title } => {
                self.preview = Some(Preview::parse(scope, source, &response)?);
                ctx.set(TITLE, title);
                ctx.focus(TITLE);
            }
            Request::Import => {
                self.preview = None;
                ctx.set(TITLE, "");
                ctx.focus("");
                let count = response["imported"].as_u64().context("请检查导入结果")?;
                let id = response["table"]["id"]
                    .as_str()
                    .context("请核对导入的表格笔记")?;
                let skipped = response["skipped"].as_u64().unwrap_or_default();
                ctx.toast(if skipped == 0 {
                    format!("已导入 {count} 行")
                } else {
                    format!("已导入 {count} 行，保留 {skipped} 行已有记录")
                });
                return Ok(Some(id.to_owned()));
            }
            Request::Export { all } => {
                let count = response["count"].as_u64().context("请重新生成 CSV")?;
                let Value::String(text) = response["text"].take() else {
                    bail!("未生成 CSV")
                };
                let errors = response["errors"].as_array().map_or(0, Vec::len);
                let title = if errors > 0 {
                    format!("导出 {count} 行明文 CSV，{errors} 处错误将留空")
                } else {
                    format!("导出 {count} 行明文 CSV，需使用新文件名")
                };
                let Some(mut path) = rfd::FileDialog::new()
                    .set_title(title)
                    .add_filter("CSV", &["csv"])
                    .set_file_name("SuiLeaf.csv")
                    .save_file()
                else {
                    return Ok(None);
                };
                if path.extension().is_none() {
                    path.set_extension("csv");
                }
                let req = export_request(&scope, all);
                self.request(ctx, scope, Request::Verify { path, text, count }, req)?;
            }
            Request::Verify { path, text, count } => {
                if response["count"] != count || response["text"].as_str() != Some(text.as_str()) {
                    bail!("记录有变动，请刷新表格笔记后重新导出");
                }
                self.worker(scope, move || {
                    save_new(&path, &text)?;
                    Ok(Receipt::Written(count))
                })?;
            }
        }
        Ok(None)
    }

    pub(super) fn event(
        &mut self,
        ctx: &mut Ctx,
        input: Input,
        table: &Value,
        view: &Value,
    ) -> Result<Option<String>> {
        let Some(vault) = ctx.status["vaultId"]
            .as_str()
            .filter(|id| !id.is_empty() && ctx.status["unlocked"] == true)
        else {
            *self = Self::default();
            ctx.set(TITLE, "");
            return Ok(Some(String::new()));
        };
        if let Some((expected, ..)) = self.pending.as_ref() {
            if let Input::Done(token, result) = input
                && token == *expected
                && let Some((_, scope, job)) = self.pending.take()
            {
                scope.verify(vault, table, view)?;
                return self.reply(ctx, scope, job, result?);
            }
            return Ok(None);
        }
        if let Some((_, handle)) = self.io.as_ref() {
            if handle.is_finished()
                && let Some((scope, handle)) = self.io.take()
            {
                scope.verify(vault, table, view)?;
                ctx.redraw();
                match handle
                    .join()
                    .map_err(|_| anyhow!("表格文件任务意外中止"))??
                {
                    Receipt::Read { source, title } => self.preview(ctx, scope, source, title)?,
                    Receipt::Written(count) => {
                        ctx.toast(format!("已导出 {count} 行明文 CSV"));
                        return Ok(Some(String::new()));
                    }
                }
            }
            return Ok(None);
        }

        if let Input::Paste(source) = input {
            if self.preview.is_none() {
                let scope = Scope::new(vault, table, view)?;
                self.preview(ctx, scope, source, "粘贴的表格".into())?;
            }
            return Ok(None);
        }
        let action = match &input {
            Input::Action(id) => id.as_str(),
            Input::Submit(id) if id == TITLE => "csv:confirm",
            Input::Drop(_) => "csv:drop",
            _ => return Ok(None),
        };
        let scope = Scope::new(vault, table, view)?;
        if action == "csv:back" || action == "csv:cancel" {
            self.preview = None;
            ctx.set(TITLE, "");
            ctx.focus("");
            return Ok((action == "csv:back").then(String::new));
        }
        if let Some(preview) = &self.preview {
            if action == "csv:confirm" {
                preview.scope.verify(vault, table, view)?;
                let title = ctx.field(TITLE).trim();
                if title.is_empty() {
                    bail!("请填写笔记标题");
                }
                let req = json!({"op":"csvImport","title":title,"text":preview.source});
                self.request(ctx, scope, Request::Import, req)?;
            }
            return Ok(None);
        }
        match action {
            "csv:pick" | "csv:drop" => {
                let selected = if let Input::Drop(path) = &input {
                    Some(path.clone())
                } else {
                    rfd::FileDialog::new()
                        .add_filter("CSV / TSV", &["csv", "tsv"])
                        .pick_file()
                };
                if let Some(path) = selected {
                    self.worker(scope, move || {
                        let title = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("新表格笔记")
                            .to_owned();
                        Ok(Receipt::Read {
                            source: read_file(&path)?,
                            title,
                        })
                    })?;
                }
            }
            "csv:paste" => {
                let source = ctx.paste()?;
                self.preview(ctx, scope, source, "粘贴的表格".into())?;
            }
            "csv:view" | "csv:all" => {
                let all = action == "csv:all";
                let req = export_request(&scope, all);
                self.request(ctx, scope, Request::Export { all }, req)?;
            }
            _ => {}
        }
        Ok(None)
    }
}

fn export_request(scope: &Scope, all: bool) -> Value {
    let mut req = json!({"op":"csvExport","tableId":scope.id});
    if !all {
        req["view"] = scope.view.clone();
    }
    req
}

fn check_path(path: &Path, writing: bool) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if !ext.eq_ignore_ascii_case("csv") && (writing || !ext.eq_ignore_ascii_case("tsv")) {
        bail!("请选择 CSV 文件，导入时也可以选择 TSV");
    }
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        bail!("请在本机选择有效的文件路径");
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
            || path.components().any(
                |part| matches!(part, Component::Normal(s) if s.to_string_lossy().contains(':')),
            )
        {
            bail!("请使用本机磁盘上的普通 CSV 或 TSV 文件");
        }
    }
    Ok(())
}

// 逐层锚定父目录，防止中间目录被替换为符号链接。新建时的 EXCL 同时防止覆盖晚到的文件。
#[cfg(unix)]
fn open_file(path: &Path, writing: bool) -> Result<File> {
    use rustix::fs::{self, Mode, OFlags as F};
    let base = F::CLOEXEC | F::NONBLOCK | F::NOFOLLOW;
    let directory = base | F::RDONLY | F::DIRECTORY;
    let mut dir = fs::open("/", directory, Mode::empty())?;
    for part in path.parent().context("缺少目录")?.components() {
        if let Component::Normal(name) = part {
            dir = fs::openat(&dir, name, directory, Mode::empty())?;
        }
    }
    let (flags, mode) = if writing {
        (
            base | F::CREATE | F::EXCL | F::WRONLY,
            Mode::RUSR | Mode::WUSR,
        )
    } else {
        (base | F::RDONLY, Mode::empty())
    };
    let leaf = path.file_name().context("缺少文件名")?;
    Ok(fs::openat(&dir, leaf, flags, mode)?.into())
}

#[cfg(windows)]
fn open_file(path: &Path, writing: bool) -> Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const REPARSE: u32 = 0x400;
    const OPEN_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    // 逐层打开并禁止共享删除，直到选定文件的句柄已获取。
    let mut guards = vec![];
    let mut dir = PathBuf::new();
    for part in path.parent().context("缺少目录")?.components() {
        dir.push(part);
        if matches!(part, Component::Normal(_)) {
            let h = File::options()
                .read(true)
                .share_mode(1)
                .custom_flags(OPEN_POINT | BACKUP_SEMANTICS)
                .open(&dir)?;
            let meta = h.metadata()?;
            if !meta.is_dir() || meta.file_attributes() & REPARSE != 0 {
                bail!("请选择普通目录");
            }
            guards.push(h);
        }
    }
    let f = File::options()
        .read(!writing)
        .write(writing)
        .create_new(writing)
        .custom_flags(OPEN_POINT)
        .share_mode(1)
        .open(path)?;
    if f.metadata()?.file_attributes() & REPARSE != 0 {
        bail!("请选择普通文件");
    }
    Ok(f)
}

fn read_file(path: &Path) -> Result<String> {
    check_path(path, false)?;
    let mut f =
        open_file(path, false).map_err(|_| anyhow!("无法打开文件，请确认访问权限并避开链接"))?;
    let meta = f.metadata().context("无法获取文件信息")?;
    if !meta.is_file() || meta.len() > LIMIT {
        bail!("请选择不超过 16 MiB 的普通 CSV 或 TSV 文件");
    }
    let mut text = String::with_capacity(meta.len() as usize);
    Read::by_ref(&mut f)
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .context("请确认文件可读且编码为 UTF-8")?;
    let after = f.metadata().context("无法复核文件信息")?;
    if meta.len() != text.len() as u64
        || after.len() != meta.len()
        || after.modified().ok() != meta.modified().ok()
    {
        bail!("文件读取期间有变化，请重新选择");
    }
    Ok(text)
}

fn save_new(path: &Path, text: &str) -> Result<()> {
    check_path(path, true)?;
    let mut file = open_file(path, true)
        .map_err(|_| anyhow!("无法新建 CSV，请更换路径或使用未占用的文件名"))?;
    file.write_all(text.as_bytes())
        .and_then(|_| file.sync_all())
        .context("写入中断，文件可能不完整。请保留原笔记并重新导出")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scopes_keep_filtered_and_all_exports_separate() -> Result<()> {
        let t = json!({"id":"ledger","rev":"a"});
        let v = json!({"filters":[{"column":"category","op":"eq","value":"示例"}]});
        let scope = Scope::new("first", &t, &v)?;
        assert_eq!(export_request(&scope, false)["view"], v);
        assert!(export_request(&scope, true).get("view").is_none());
        assert!(scope.verify("second", &t, &v).is_err());
        assert!(scope.verify("first", &t, &json!({})).is_err());
        for patch in [
            json!({"rev":"b"}),
            json!({"locked":true}),
            json!({"deleted":true}),
            json!({"conflict":true}),
            json!({"id":"another"}),
        ] {
            let mut changed = t.clone();
            for (key, value) in patch.as_object().unwrap() {
                changed[key] = value.clone();
            }
            assert!(scope.verify("first", &changed, &v).is_err());
        }
        Ok(())
    }

    #[test]
    fn preview_limits_do_not_change_source() -> Result<()> {
        let text = "甲\t乙\t丙\t丁\t戊\n".to_owned() + &"01\t02\t03\t04\t05\n".repeat(10);
        let parsed = suileaf_tables::parse_csv(&text)?;
        let scope = Scope::new("first", &json!({"id":"ledger"}), &json!({}))?;
        let preview = Preview::parse(scope, text.clone(), &parsed)?;
        assert_eq!(preview.source, text);
        assert_eq!((preview.rows, preview.columns), (10, 5));
        assert_eq!(preview.cells.len(), 5);
        assert_eq!(preview.cells[1], ["01", "02", "03", "04"]);
        Ok(())
    }

    #[test]
    fn ordinary_files_only_and_existing_bytes_survive() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let path = root.join("test.csv");
        save_new(&path, "序号\r\n001\r\n")?;
        assert!(save_new(&path, "替代内容").is_err());
        assert_eq!(read_file(&path)?, "序号\r\n001\r\n");
        let invalid = root.join("bad.tsv");
        fs::write(&invalid, [0xff, 0xff])?;
        assert!(read_file(&invalid).is_err());
        assert!(save_new(&root.join("file.txt"), "text").is_err());
        // Preserve the literal parent component even on Windows verbatim paths.
        fs::create_dir(root.join("child"))?;
        let mut raw = root.join("child").into_os_string();
        raw.push(std::path::MAIN_SEPARATOR_STR);
        raw.push("..");
        raw.push(std::path::MAIN_SEPARATOR_STR);
        raw.push("file.csv");
        let invalid = Path::new(&raw);
        assert!(invalid.components().any(|c| c == Component::ParentDir));
        assert!(save_new(invalid, "text").is_err());
        assert!(!root.join("file.csv").try_exists()?);
        assert!(read_file(Path::new("test.csv")).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_in_leaf_and_parent_are_never_followed() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let target = root.join("a.csv");
        save_new(&target, "序号\n001")?;
        symlink(&target, root.join("b.csv"))?;
        symlink(&root, root.join("linked"))?;
        assert!(read_file(&root.join("b.csv")).is_err());
        assert!(read_file(&root.join("linked/a.csv")).is_err());
        assert!(save_new(&root.join("linked/c.csv"), "test").is_err());
        assert!(!root.join("c.csv").exists());
        Ok(())
    }
}
