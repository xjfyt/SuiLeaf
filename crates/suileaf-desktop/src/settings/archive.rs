//! 本机备份与明文导出。选择文件夹后显示新目标并等待单独确认。
//! 空库允许转入恢复向导，后端会再次校验空库和备份完整性。

use std::path::{Path, PathBuf};

use chrono::Local;
use rfd::FileDialog;
use winit::keyboard::{Key, NamedKey};

use super::migration::path_label;
use crate::theme;
use crate::ui::*;

const PASSWORD: &str = "restore.password";
const CODE: &str = "restore.code";
const AGAIN: &str = "restore.again";

#[derive(Default)]
pub(super) struct Archive {
    restore: bool,
    use_code: bool,
    export: bool,
    path: Option<String>,
    report: Option<Value>,
}

fn displayable(path: &Path) -> Result<String> {
    let path = path
        .to_str()
        .filter(|s| !s.chars().any(char::is_control))
        .context("请选择可显示的本机路径")?;
    if !Path::new(path).is_absolute() {
        bail!("请选择完整路径");
    }
    Ok(path.to_owned())
}

fn output(folder: &Path, export: bool) -> Result<String> {
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let name = if export {
        format!("SuiLeaf-Export-{stamp}")
    } else {
        format!("SuiLeaf-{stamp}.suileaf")
    };
    displayable(&folder.join(name))
}

fn restore_request(path: &str, password: &str, recovery: Option<(&str, &str)>) -> Result<Value> {
    if password.is_empty() {
        bail!("请输入主密码");
    }
    if let Some((code, confirm)) = recovery {
        if code.trim().is_empty() {
            bail!("请输入与此备份对应的恢复码");
        }
        if password.chars().count() < 8 || password != confirm {
            bail!("新密码至少需 8 个字符，两次输入须一致");
        }
        return Ok(
            json!({"op":"restoreBackup","path":path,"newPassword":password,"code":code.trim()}),
        );
    }
    Ok(json!({"op":"restoreBackup","path":path,"password":password}))
}

/// 只在空库且未选定导出位置时提供恢复入口。实际切换前由设置页重新确认库状态。
pub(super) fn restore_link(ui: &mut Ui<'_, '_>, row: Rect) {
    ui.label(
        Rect::new(row.x + 6., row.y, row.w - 174., row.h),
        "本机笔记库为空，可从加密备份或 S3 恢复。",
        13.,
        theme::muted(),
    );
    ui.button(
        Rect::new(row.right() - 152., row.y, 152., row.h),
        "prefs.restore",
        "恢复已有笔记库",
    );
}

fn check_backup_access(ctx: &Ctx) -> Result<()> {
    if ctx.status["hasPassword"] == false {
        bail!("请先在「隐私与解锁」设置主密码，再创建加密备份");
    }
    Ok(())
}

impl Archive {
    pub(super) fn has_destination(&self) -> bool {
        self.path.is_some()
    }

    fn select(&mut self, export: bool) -> Result<()> {
        let title = if export {
            "选择明文导出文件夹"
        } else {
            "选择加密备份文件夹"
        };
        let Some(folder) = FileDialog::new().set_title(title).pick_folder() else {
            return Ok(());
        };
        let path = output(&folder, export)?;
        self.export = export;
        self.path = Some(path);
        self.report = None;
        Ok(())
    }

    fn input_file(&mut self, ctx: &mut Ctx, path: PathBuf) -> Result<()> {
        ctx.clear_fields();
        self.path = None;
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("suileaf"))
        {
            bail!("请选择 .suileaf 加密备份");
        }
        self.path = Some(displayable(&path)?);
        ctx.focus(if self.use_code { CODE } else { PASSWORD });
        Ok(())
    }

    fn restore(&self, ctx: &mut Ctx) -> Result<()> {
        if ctx.status["exists"] == true {
            bail!("当前设备已有笔记库，请返回登录");
        }
        let path = self.path.as_deref().context("请先选择备份文件")?;
        let secret = self.use_code.then(|| (ctx.field(CODE), ctx.field(AGAIN)));
        let request = restore_request(path, ctx.field(PASSWORD), secret)?;
        ctx.start("restoreBackup", request)?;
        ctx.clear_fields();
        Ok(())
    }

    fn write(&self, ctx: &mut Ctx) -> Result<()> {
        if self.report.is_some() || self.restore {
            bail!("请重新选择导出位置");
        }
        if !self.export {
            check_backup_access(ctx)?;
        }
        let path = self.path.as_deref().context("请先选择目标文件夹")?;
        let op = if self.export { "export" } else { "backup" };
        ctx.start(op, json!({"op":op,"path":path}))
    }

    fn draw_restore(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let w = area.w;
        let row = |x, y, width, h| Rect::new(area.x + x, area.y + y, width, h);
        ui.glass(row(0., 0., w, 132.), 20.);
        super::badge(ui, row(18., 16., 44., 44.), "backup", theme::accent());
        ui.bold(
            row(76., 13., w - 96., 25.),
            "从 .suileaf 文件恢复",
            16.,
            theme::ink(),
        );
        ui.label(
            row(76., 39., w - 96., 24.),
            "保留历史、附件与单篇锁。恢复后请在这台设备重新设置 S3 凭据。",
            13.,
            theme::muted(),
        );
        ui.fill(row(20., 74., w - 40., 1.), theme::line(), 0.);
        ui.icon(row(22., 94., 18., 18.), "folder", theme::muted());
        let path = self
            .path
            .as_deref()
            .unwrap_or("选择备份文件，或将文件拖到此处");
        path_label(ui, row(52., 86., w - 200., 34.), path, 13., theme::muted());
        ui.button(row(w - 130., 86., 110., 34.), "backup.pick", "选择文件…");

        let (method, alternative) = if self.use_code {
            ("恢复码与新密码", "改用主密码")
        } else {
            ("备份时的主密码", "使用离线恢复码")
        };
        let height = if self.use_code { 230. } else { 122. };
        ui.glass(row(0., 148., w, height), 20.);
        ui.icon(row(22., 170., 18., 18.), "lock", theme::accent());
        ui.bold(row(52., 162., w - 200., 34.), method, 15., theme::ink());
        ui.pill(
            row(w - 152., 162., 136., 34.),
            "backup.mode",
            alternative,
            false,
        );
        let field = |y| row(20., y, w - 40., 39.);
        if self.use_code {
            ui.field(field(208.), CODE, "与此备份匹配的离线恢复码", true);
            ui.field(field(262.), PASSWORD, "新主密码，至少 8 个字符", true);
            ui.field(field(316.), AGAIN, "再次输入新主密码", true);
        } else {
            ui.field(field(208.), PASSWORD, "请输入备份时的主密码", true);
        }
        let y = 168. + height;
        ui.label(
            row(4., y, w - 175., 38.),
            "只写入新建的本地库，保留原始备份文件。",
            13.,
            theme::muted(),
        );
        ui.primary(row(w - 140., y, 140., 38.), "backup.restore", "恢复并打开");
    }

    fn draw_normal(&self, ui: &mut Ui<'_, '_>, area: Rect) {
        let row_h = 120. + ((area.h - 494.) / 4.).clamp(0., 12.);
        let needs_password = ui.ctx.status["hasPassword"] == false;
        let backup = if needs_password {
            (
                "加密备份",
                "请先设置主密码，再创建加密备份。",
                "在新设备上用主密码或离线恢复码还原。",
                "prefs.privacy",
                "隐私与解锁",
            )
        } else {
            (
                "加密备份",
                "包含所有历史版本、附件和单篇加密记录。",
                "可在新设备上用原主密码或离线恢复码还原。",
                "backup.folder",
                "创建备份…",
            )
        };
        for (i, (title, detail, extra, id, label)) in [
            backup,
            (
                "明文导出",
                "导出 Markdown 笔记、引用附件，以及 CSV 和 JSON 数据表。",
                "排除单独加锁、存在冲突或已删除的项目。",
                "backup.plain",
                "导出数据…",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = area.y + (row_h + 16.) * i as f32;
            let card = Rect::new(area.x, y, area.w, row_h);
            ui.glass(card, 20.);
            let center = y + row_h / 2.;
            let icon = Rect::new(card.x + 18., center - 23., 46., 46.);
            if i == 0 {
                super::badge(ui, icon, "backup", theme::accent());
            } else {
                super::badge(ui, icon, "export", theme::gold());
            }
            let row = |dy| Rect::new(card.x + 80., center + dy, card.w - 225., 25.);
            ui.bold(row(-41.), title, 16., theme::ink());
            ui.label(row(-11.), detail, 13., theme::ink());
            ui.label(row(14.), extra, 13., theme::muted());
            let action = Rect::new(card.right() - 130., center - 18., 110., 36.);
            if i == 0 {
                ui.primary(action, id, label);
            } else {
                ui.button(action, id, label);
            }
        }

        let y = area.y + 2. * (row_h + 16.);
        let row = |top| Rect::new(area.x + 20., y + top, area.w - 40., 25.);
        let Some(path) = self
            .path
            .as_ref()
            .filter(|_| self.export || !needs_password)
        else {
            if super::privacy::can_restore(&ui.ctx.status) {
                restore_link(ui, Rect::new(area.x, y, area.w, 36.));
                return;
            }
            ui.icon(
                Rect::new(area.x + 7., y + 4., 17., 17.),
                "lock",
                theme::muted(),
            );
            ui.label(
                Rect::new(area.x + 33., y, area.w - 40., 25.),
                "建议在另一台设备保留一份加密备份，定期验证能否恢复。",
                13.,
                theme::muted(),
            );
            return;
        };
        let icon = Rect::new(area.x + 20., y + 19., 20., 20.);
        let heading = Rect::new(area.x + 48., y + 15., area.w - 68., 28.);
        if let Some(report) = self.report.as_ref() {
            let partial = self.export && report["incomplete"] != false;
            let (title, color) = if partial {
                ("明文已导出，部分项目待核对", theme::gold())
            } else if self.export {
                ("明文已导出", theme::accent())
            } else {
                ("加密备份已生成", theme::accent())
            };
            let height = if self.export { 179. } else { 126. };
            ui.glass(Rect::new(area.x, y, area.w, height), 20.);
            ui.icon(icon, if partial { "alert" } else { "check" }, color);
            ui.bold(heading, title, 15., color);
            path_label(ui, row(46.), path, 13., theme::muted());
            ui.fill(
                Rect::new(area.x + 20., y + 78., area.w - 40., 1.),
                theme::line(),
                0.,
            );
            for (index, line) in summary(report, self.export).iter().enumerate() {
                ui.label(row(87. + 25. * index as f32), line, 13., theme::ink());
            }
        } else {
            let (action, text, color) = if self.export {
                (
                    "确认明文导出",
                    "导出的内容未经加密，能访问此位置的人可以直接阅读。",
                    theme::red(),
                )
            } else {
                (
                    "写入加密备份",
                    "请将恢复码和备份分开保存。恢复后仍需对应的单篇密码。",
                    theme::ink(),
                )
            };
            ui.glass(Rect::new(area.x, y, area.w, 148.), 20.);
            ui.icon(icon, if self.export { "alert" } else { "lock" }, color);
            ui.bold(heading, text, 14., color);
            path_label(ui, row(47.), path, 13., theme::muted());
            ui.button(
                Rect::new(area.right() - 253., y + 91., 88., 36.),
                "backup.cancel",
                "取消",
            );
            ui.primary(
                Rect::new(area.right() - 152., y + 91., 132., 36.),
                "backup.run",
                action,
            );
        }
    }
}

fn summary(report: &Value, export: bool) -> Vec<String> {
    let n = |field: &str| report[field].as_u64().unwrap_or_default();
    if !export {
        return vec![format!("共 {} 个修订　{} 字节", n("revisions"), n("bytes"))];
    }
    vec![
        format!(
            "笔记 {}　数据表 {}　记录 {}　附件 {}",
            n("notes"),
            n("tables"),
            n("rows"),
            n("assets")
        ),
        format!(
            "跳过 {}　其中锁定 {}、冲突 {}　另排除已删除 {} 项",
            n("skipped"),
            n("excludedLocked"),
            n("conflicts"),
            n("deleted")
        ),
        format!(
            "缺失附件 {}　跳过 CSV {}　公式异常 {}",
            n("missingAssets"),
            n("csvSkipped"),
            n("formulaErrors")
        ),
    ]
}

impl Panel for Archive {
    fn enter(&mut self, _: &mut Ctx, route: Route) -> Result<()> {
        self.restore = route == Route::Bootstrap;
        Ok(())
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        match input {
            Input::Action(id) if self.restore => match id.as_str() {
                "backup.pick" => {
                    if let Some(file) = FileDialog::new()
                        .set_title("选择加密备份")
                        .add_filter("加密备份", &["suileaf"])
                        .pick_file()
                    {
                        self.input_file(ctx, file)?;
                    }
                }
                "backup.mode" => {
                    self.use_code = !self.use_code;
                    ctx.clear_fields();
                    ctx.focus(if self.use_code { CODE } else { PASSWORD });
                }
                "backup.restore" => self.restore(ctx)?,
                _ => {}
            },
            Input::Action(id) => match id.as_str() {
                "backup.folder" => {
                    check_backup_access(ctx)?;
                    self.select(false)?;
                }
                "backup.plain" => self.select(true)?,
                "backup.run" => self.write(ctx)?,
                "backup.cancel" => self.path = None,
                _ => {}
            },
            Input::Key(Key::Named(NamedKey::Escape), _) if !self.restore => self.path = None,
            Input::Drop(path) if self.restore => self.input_file(ctx, path)?,
            Input::Submit(id) if self.restore => match id.as_str() {
                CODE => ctx.focus(PASSWORD),
                PASSWORD if self.use_code => ctx.focus(AGAIN),
                PASSWORD | AGAIN => self.restore(ctx)?,
                _ => {}
            },
            Input::Done(token, reply) => {
                let report = reply?;
                if self.restore && token == "restoreBackup" && report["unlocked"] == true {
                    ctx.status = report;
                    ctx.go(Route::Today);
                } else if !self.restore && token == (if self.export { "export" } else { "backup" })
                {
                    self.report = Some(report);
                } else {
                    bail!("请重新核对本机备份和笔记库状态");
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if self.restore {
            self.draw_restore(ui, area);
        } else {
            self.draw_normal(ui, area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controls(panel: &mut dyn Panel, ctx: &mut Ctx) -> Result<Surface> {
        let mut surface = Surface::default();
        let mut renderer =
            plinth_render::Renderer::offscreen(588., 540., 1., theme::bg(), None, None)
                .map_err(|e| anyhow!(e))?;
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            panel.draw(
                &mut Ui {
                    f,
                    ctx,
                    surface: &mut surface,
                },
                area,
            );
        }));
        Ok(surface)
    }

    fn reachable(surface: &Surface, id: &str) -> bool {
        let key = id.to_owned();
        let Some(r) = surface.hits.rect_of(&key) else {
            return false;
        };
        assert!(r.w >= 54. && r.h >= 28.);
        assert_eq!(surface.hits.at(r.x + r.w / 2., r.y + r.h / 2.), Some(&key));
        true
    }

    #[test]
    fn local_mode_keeps_export_and_distinguishes_empty_vault_from_restore_form() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let mut archive = Archive::default();
        let mut cloud = super::super::cloud::Cloud::default();
        for can_restore in [true, false] {
            ctx.status = json!({"unlocked": true, "hasPassword": false, "canRestore": can_restore});
            archive.enter(&mut ctx, Route::Settings)?;
            let local = controls(&mut archive, &mut ctx)?;
            assert!(reachable(&local, "prefs.privacy"));
            assert_eq!(reachable(&local, "prefs.restore"), can_restore);
            assert!(reachable(&local, "backup.plain"));
            assert!(!reachable(&local, "backup.folder"));
            cloud.enter(&mut ctx, Route::Settings)?;
            let remote = controls(&mut cloud, &mut ctx)?;
            assert!(remote.tabs.is_empty());
            assert!(reachable(&remote, "prefs.privacy"));
            assert_eq!(reachable(&remote, "prefs.restore"), can_restore);
            for id in ["s3.now", "s3.verify", "s3.save", "s3.connect"] {
                assert!(!reachable(&remote, id));
            }
        }

        ctx.status = json!({"hasPassword": false, "exists": false});
        archive.enter(&mut ctx, Route::Bootstrap)?;
        let local = controls(&mut archive, &mut ctx)?;
        assert!(reachable(&local, "backup.restore"));
        assert!(!reachable(&local, "prefs.privacy"));
        cloud.enter(&mut ctx, Route::Bootstrap)?;
        let remote = controls(&mut cloud, &mut ctx)?;
        assert!(reachable(&remote, "s3.connect"));
        assert_eq!(remote.tabs.len(), 7);
        Ok(())
    }

    #[test]
    fn backup_rechecks_password_after_destination_selection() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("synthetic"))?;
        let target = root.path().join("sample.suileaf");
        let mut archive = Archive {
            path: Some(displayable(&target)?),
            ..Default::default()
        };
        ctx.status = json!({"hasPassword": true, "autoOpen": true});
        assert!(reachable(&controls(&mut archive, &mut ctx)?, "backup.run"));
        ctx.status["hasPassword"] = false.into();
        assert!(!reachable(&controls(&mut archive, &mut ctx)?, "backup.run"));
        assert!(
            archive
                .event(&mut ctx, Input::Action("backup.run".into()))
                .is_err()
        );
        assert!(!ctx.busy() && !target.exists());
        Ok(())
    }

    #[test]
    fn restore_authentication_modes_are_distinct() -> Result<()> {
        let basic = restore_request("fixture", " sample ", None)?;
        assert_eq!(basic["password"], " sample ");
        assert!(basic.get("code").is_none());
        let recovered = restore_request("fixture", "example1", Some((" sample ", "example1")))?;
        assert_eq!(recovered["code"], "sample");
        assert_eq!(recovered["newPassword"], "example1");
        assert!(recovered.get("password").is_none());
        assert!(restore_request("fixture", "example2", Some(("sample", "example1"))).is_err());
        Ok(())
    }

    #[test]
    fn partial_export_shows_hidden_and_broken_items() {
        let output = summary(
            &json!({"excludedLocked":2,"conflicts":1,"missingAssets":3}),
            true,
        );
        assert!(output[1].contains("锁定 2"));
        assert!(output[2].contains("缺失附件 3"));
    }
}
