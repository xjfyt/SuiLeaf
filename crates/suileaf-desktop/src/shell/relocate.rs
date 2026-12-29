//! 拖放与右键共用一次移动。仅在确认本页已保存后发起，异步完成时重新加载当前修订。
use super::*;
use anyhow::ensure;

pub(super) const MOVE: &str = "tree.move-commit";

pub(super) struct Pending {
    vault: Value,
    source: Value,
    note: Option<String>,
    reset: bool,
}

impl Shell {
    pub(super) fn reset_order(&mut self, source: Value) -> Result<()> {
        self.relocate(source, Value::Null, "reset")
    }

    pub(super) fn relocate(
        &mut self,
        mut source: Value,
        mut target: Value,
        position: &str,
    ) -> Result<()> {
        ensure!(
            self.route.has_tree()
                && !self.ctx.busy()
                && !self.ctx.form.composing()
                && !self.ctx.focused("tree.title")
                && self.guarded.is_none(),
            "请先完成当前操作"
        );
        self.tree.tree_token(&self.ctx)?;
        let before = self.panel.document_target();
        self.panel.suspend(&mut self.ctx)?;
        if self.ctx.sidebar_dirty {
            // 只接受当前编辑器刚刚保存的版本变化。其他行仍由服务逐一核对原身份。
            if let (Some(old), Some(saved)) = (before, self.panel.document_target()) {
                for row in [&mut source, &mut target] {
                    if row["id"] == old.id
                        && row["rev"] == old.rev
                        && old.id == saved.id
                        && old.path == saved.path
                        && row["path"] == saved.path
                    {
                        row["rev"] = json!(saved.rev);
                    }
                }
            }
            self.refresh_tree()?;
        }
        let vault = self.ctx.status["vaultId"].clone();
        let request = json!({"op":"moveTree","vaultId":vault,"treeToken":self.tree.tree_token(&self.ctx)?,
            "source":source,"target":target,"position":position});
        self.ctx.start(MOVE, request)?;
        self.relocation = Some(Pending {
            vault,
            source,
            note: self.ctx.open_note_id.clone(),
            reset: position == "reset",
        });
        self.surface.reset();
        Ok(())
    }

    pub(super) fn relocation_receipt(&mut self, result: Result<Value>) -> Result<()> {
        let pending = self.relocation.take().context("移动请求已过期")?;
        ensure!(
            self.ctx.status["unlocked"] == true
                && pending.vault == self.ctx.status["vaultId"]
                && self.ctx.open_note_id == pending.note,
            "当前笔记库或页面已切换，请刷新"
        );
        self.refresh_tree()?;
        let result = result?;
        let updated = result["updated"].as_u64().context("无法确认移动结果")?;
        let source = &pending.source;
        let id = source["id"].as_str().context("缺少来源标识")?;
        let moved_path = self.tree.show_moved(id);
        if updated > 0 {
            // 空白草稿还没有稳定 ID，需按父文档的新位置重新绑定。已保存的页面按 ID 复核。
            let empty = self.ctx.open_note_id.is_none();
            match self.route.clone() {
                Route::NewChild { parent_id, .. } if empty => {
                    let parent = self.ctx.call(json!({"op":"get","id":parent_id}))?;
                    let path = parent["path"].as_str().unwrap_or_default().to_owned();
                    self.navigate(Route::NewChild { parent_id, path })?;
                }
                Route::NewIn(path) if empty && source["kind"] == "notebook" => {
                    if let Some(rest) =
                        path.strip_prefix(source["path"].as_str().unwrap_or_default())
                        && (rest.is_empty() || rest.starts_with('/'))
                        && let Some(new) = moved_path
                    {
                        self.navigate(Route::NewIn(format!("{new}{rest}")))?;
                    }
                }
                route @ (Route::Table(_) | Route::Sheets) if source["kind"] == "notebook" => {
                    self.navigate(route)?
                }
                Route::Library | Route::Calendar => self
                    .panel
                    .event(&mut self.ctx, Input::Action("notes.refresh".into()))?,
                _ => {
                    self.panel.resume(&mut self.ctx)?;
                    self.open_requested()?;
                }
            }
        }
        let skipped = ["skippedLocked", "skippedConflicts"]
            .iter()
            .any(|k| result[*k].as_u64().is_some_and(|n| n > 0));
        self.ctx.toast(if skipped {
            "已移动，库内加锁和冲突条目保留原位"
        } else if pending.reset {
            "已恢复同级默认排序"
        } else if updated > 0 {
            "已移动"
        } else {
            "顺序已保存到本机"
        });
        Ok(())
    }
}
