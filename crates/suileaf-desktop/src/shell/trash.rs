//! 笔记树和编辑页共用的回收确认。只在绑定的解锁会话中保留本次撤销凭据。
mod paint;

use super::*;
use anyhow::ensure;
use winit::keyboard::{Key, NamedKey};

const PLAN: &str = "trash.plan";
const APPLY: &str = "trash.apply";
const UNDO: &str = "trash.undo";

pub(super) fn owns(token: &str) -> bool {
    matches!(token, PLAN | APPLY | UNDO)
}

#[derive(Default)]
pub(super) struct Trash {
    dialog: Option<Dialog>,
    undo: Option<Undo>,
}

struct Dialog {
    label: String,
    request: Value,
    plan: Option<Value>,
    sync: Value,
    note: Option<String>,
    generation: u64,
}

struct Undo {
    vault: Value,
    items: Value,
    expires: Instant,
}

impl Trash {
    pub(super) fn modal(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.dialog = None;
    }

    pub(super) fn invalidate(&mut self, ctx: &mut Ctx) {
        if self.dialog.as_ref().is_some_and(|d| !d.current(ctx)) {
            self.dialog = None;
            ctx.error("笔记库已更新，请重新选择");
        }
        if self.undo.as_ref().is_some_and(|u| !u.current(ctx)) {
            self.undo = None;
            ctx.redraw();
        }
    }
}

impl Undo {
    fn current(&self, ctx: &Ctx) -> bool {
        self.expires > Instant::now()
            && self.vault == ctx.status["vaultId"]
            && ctx.status["unlocked"] == true
    }
}

impl Dialog {
    fn bound(&self, ctx: &Ctx) -> bool {
        self.generation == ctx.generation()
            && self.note == ctx.open_note_id
            && self.request["vaultId"] == ctx.status["vaultId"]
            && ctx.status["unlocked"] == true
    }

    fn current(&self, ctx: &Ctx) -> bool {
        self.bound(ctx) && self.sync == ctx.status["lastSync"]
    }

    fn check_plan(&self, plan: &Value) -> Result<()> {
        let ids = plan["ids"].as_array().context("未能核对回收范围")?;
        let count = ["notes", "notebooks", "tables"]
            .into_iter()
            .try_fold(0_u64, |n, key| n.checked_add(plan[key].as_u64()?));
        ensure!(
            !ids.is_empty()
                && ids.iter().all(Value::is_string)
                && count == Some(ids.len() as u64)
                && (self.request["id"] == "" || ids.contains(&self.request["id"]))
                && plan["token"].as_str().is_some_and(|v| !v.is_empty()),
            "回收范围不完整，请重新选择"
        );
        Ok(())
    }

    fn removes_page(&self, shell: &Shell, ids: &[Value]) -> bool {
        let deleted = |id: &str| ids.iter().any(|v| v == id);
        if let Some(open) = &shell.ctx.open_note_id {
            // 新文档第一次保存后，路由仍可能是 NewChild 或 Today。
            return deleted(open);
        }
        let inside = |path: &str| {
            self.request["kind"] == "notebook"
                && self.request["path"].as_str().is_some_and(|book| {
                    path == book
                        || path
                            .strip_prefix(book)
                            .is_some_and(|rest| rest.starts_with('/'))
                })
        };
        match &shell.route {
            Route::Table(id) | Route::Note(id) => deleted(id),
            Route::Ledger {
                note_id: Some(id), ..
            } => deleted(id),
            Route::NewIn(path) => inside(path),
            Route::NewChild { parent_id, path } => deleted(parent_id) || inside(path),
            _ => false,
        }
    }
}

impl Shell {
    pub(super) fn trash_action(&mut self, cmd: &str) -> Result<bool> {
        match cmd {
            "trash.banner" => {}
            "trash.dismiss" => self.trash.undo = None,
            UNDO => {
                let undo = self
                    .trash
                    .undo
                    .as_ref()
                    .filter(|u| u.current(&self.ctx))
                    .context("请到回收站恢复")?;
                self.ctx.start(
                    UNDO,
                    json!({"op":"undoTrash","vaultId":undo.vault,"items":undo.items}),
                )?;
            }
            "delete" => {
                // 单独加锁的笔记继续走编辑器内要求本篇密码的授权流程。
                let Some(target) = self.panel.document_target() else {
                    return Ok(false);
                };
                self.begin_trash(target)?;
            }
            _ => {
                let Some(at) = cmd.strip_prefix("tree.trash:") else {
                    return Ok(false);
                };
                let target = self.tree.document_target(&self.ctx, at.parse()?)?;
                self.begin_trash(target)?;
            }
        }
        Ok(true)
    }

    fn begin_trash(&mut self, mut target: DocumentTarget) -> Result<()> {
        ensure!(
            self.ctx.status["unlocked"] == true
                && self.ctx.status["vaultId"].is_string()
                && !self.ctx.form.composing()
                && !self.ctx.focused("tree.title"),
            "请先完成当前输入"
        );
        let active = self.ctx.open_note_id.as_deref() == Some(&target.id);
        if active {
            ensure!(
                self.panel
                    .document_target()
                    .is_some_and(|n| n.id == target.id && n.rev == target.rev),
                "笔记已变化，请重新选择"
            );
        }
        self.panel.prepare_trash(&mut self.ctx)?;
        if active {
            // 只有编辑器刚刚确认的这次落盘才可替换菜单绑定的修订。
            let saved = self
                .panel
                .document_target()
                .filter(|n| n.id == target.id && n.path == target.path)
                .context("笔记已移动，请重新选择")?;
            if saved.rev != target.rev {
                target = saved;
            }
        }
        let request = json!({"op":"trashPlan","vaultId":self.ctx.status["vaultId"],
            "kind":target.kind,"id":target.id,"rev":target.rev,"path":target.path});
        self.ctx.start(PLAN, request.clone())?;
        self.trash.dialog = Some(Dialog {
            label: target.label,
            request,
            plan: None,
            sync: self.ctx.status["lastSync"].clone(),
            note: self.ctx.open_note_id.clone(),
            generation: self.ctx.generation(),
        });
        self.ctx.notice = None;
        self.surface.reset();
        Ok(())
    }

    pub(super) fn trash_input(&mut self, event: Input) -> Result<()> {
        match event {
            Input::Key(Key::Named(NamedKey::Escape), _) => self.trash.cancel(),
            Input::Action(id) if matches!(id.as_str(), "trash.cancel" | "trash.close") => {
                self.trash.cancel()
            }
            Input::Action(id) if id == "trash.confirm" => {
                self.trash.invalidate(&mut self.ctx);
                let Some(dialog) = self.trash.dialog.as_ref() else {
                    return Ok(());
                };
                let Some(plan) = &dialog.plan else {
                    return Ok(());
                };
                let mut request = dialog.request.clone();
                request["op"] = json!("trashTree");
                request["token"] = plan["token"].clone();
                self.ctx.start(APPLY, request)?;
            }
            _ => return Ok(()),
        }
        self.surface.reset();
        Ok(())
    }

    pub(super) fn trash_receipt(&mut self, token: &str, result: Result<Value>) -> Result<()> {
        self.surface.reset();
        if token == UNDO {
            let undo = self.trash.undo.take().context("撤销请求已过期")?;
            ensure!(
                self.ctx.status["unlocked"] == true && undo.vault == self.ctx.status["vaultId"],
                "笔记库已切换，请重新打开"
            );
            result?;
            self.ctx.toast("已撤销移入回收站");
            return self.refresh_lists();
        }
        let mut dialog = self.trash.dialog.take().context("回收操作已取消")?;
        ensure!(dialog.bound(&self.ctx), "笔记库已切换，请重新打开");
        let mut data = result?;
        if token == PLAN {
            ensure!(dialog.current(&self.ctx), "笔记库已更新，请重新选择");
            dialog.check_plan(&data)?;
            dialog.plan = Some(data);
            self.trash.dialog = Some(dialog);
            return Ok(());
        }
        let plan = dialog.plan.as_ref().context("缺少已确认的范围，请刷新")?;
        ensure!(
            plan["token"] == data["token"] && plan["ids"] == data["ids"],
            "未能核对回收结果，请刷新回收站"
        );
        let ids = plan["ids"].as_array().context("回收范围缺失")?;
        if self
            .ctx
            .return_note
            .as_ref()
            .is_some_and(|id| ids.iter().any(|v| v == id))
        {
            self.ctx.return_note = None;
        }
        self.trash.undo = Some(Undo {
            vault: dialog.request["vaultId"].clone(),
            items: data["undo"].take(),
            expires: Instant::now() + Duration::from_secs(15),
        });
        if dialog.removes_page(self, ids) {
            // 已确认稿件保存且命中本次回收，不让编辑器第二次提交旧修订。
            self.ctx.open_note_id = None;
            self.panel = Box::<Library>::default();
            self.navigate(Route::Library)
        } else {
            self.refresh_lists()
        }
    }

    fn refresh_lists(&mut self) -> Result<()> {
        if matches!(self.route, Route::Library | Route::Calendar) {
            self.panel
                .event(&mut self.ctx, Input::Action("notes.refresh".into()))?;
        } else if matches!(
            self.route,
            Route::Table(_) | Route::Ledger { .. } | Route::Sheets
        ) {
            self.panel
                .event(&mut self.ctx, Input::Action("tables.refresh-list".into()))?;
        }
        Ok(())
    }
}
