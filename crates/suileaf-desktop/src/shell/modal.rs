//! 搜索和设置借用当前窗口。底页不响应输入，关闭时原位恢复表单、选区和滚动位置。
use super::*;
use std::mem;

pub(super) struct Underlay {
    panel: Box<dyn Panel>,
    route: Route,
    form: form::Form,
    note: Option<String>,
    previous: Option<String>,
    vault: Value,
    sync: Value,
}

impl Underlay {
    pub(super) fn sensitive(&self) -> bool {
        self.panel.sensitive()
    }

    fn valid(&self, ctx: &Ctx) -> bool {
        ctx.status["unlocked"] == true
            && self.vault.is_string()
            && ctx.status["vaultId"] == self.vault
    }

    // 浮层不能继承正文的命中区、焦点、悬停或输入法锚点。同步后旧标题也不能继续显示。
    pub(super) fn draw(&mut self, ui: &mut Ui, area: Rect, tree: &mut SidebarTree) {
        if !self.valid(ui.ctx) || self.sync != ui.ctx.status["lastSync"] {
            return;
        }
        let mut surface = Surface {
            native_sidebar: ui.surface.native_sidebar,
            mac_fullscreen: ui.surface.mac_fullscreen,
            reduced_transparency: ui.surface.reduced_transparency,
            increased_contrast: ui.surface.increased_contrast,
            reduced_motion: true,
            ..Default::default()
        };
        mem::swap(&mut ui.ctx.form, &mut self.form);
        mem::swap(&mut ui.ctx.open_note_id, &mut self.note);
        mem::swap(&mut ui.ctx.return_note, &mut self.previous);
        let mut page = Ui {
            f: ui.f,
            ctx: ui.ctx,
            surface: &mut surface,
        };
        navigation::sidebar(&mut page, area, &self.route, tree, [false; 2]);
        let body = Rect::new(SIDEBAR, 0., (area.w - SIDEBAR).max(0.), area.h);
        self.panel.table_titles(tree.table_titles(page.ctx));
        self.panel.draw(&mut page, body);
        mem::swap(&mut ui.ctx.return_note, &mut self.previous);
        mem::swap(&mut ui.ctx.open_note_id, &mut self.note);
        mem::swap(&mut ui.ctx.form, &mut self.form);
    }
}

impl Shell {
    pub(super) fn open_modal(&mut self, route: Route) -> Result<()> {
        if self.underlay.is_some() || !self.route.has_tree() || self.guarded.is_some() {
            return Ok(());
        }
        if self.ctx.form.composing() {
            bail!("请先完成当前输入");
        }
        self.dismiss_picker();
        self.panel.suspend(&mut self.ctx)?;
        if self.ctx.busy() {
            bail!("请等待当前操作完成");
        }
        self.tree.cancel(&mut self.ctx);
        self.refresh_tree()?;
        self.ctx.refresh(false)?;
        let vault = self.ctx.status["vaultId"].clone();
        if !vault.is_string() || self.ctx.status["unlocked"] != true {
            bail!("请先解锁笔记库");
        }
        self.panel.blur();
        let note = self.ctx.open_note_id.take();
        let previous = mem::replace(&mut self.ctx.return_note, note.clone());
        self.underlay = Some(Underlay {
            panel: mem::replace(&mut self.panel, panel_for(&route)),
            route: mem::replace(&mut self.route, route.clone()),
            form: mem::take(&mut self.ctx.form),
            note,
            previous,
            vault,
            sync: self.ctx.status["lastSync"].clone(),
        });
        self.ctx.reset();
        self.surface.clear_feedback();
        self.surface.reset();
        if let Err(err) = self.panel.enter(&mut self.ctx, route) {
            self.restore_page()?;
            return Err(err);
        }
        Ok(())
    }

    pub(super) fn restore_page(&mut self) -> Result<()> {
        let Some(page) = self.underlay.as_ref() else {
            return Ok(());
        };
        if !page.valid(&self.ctx) {
            self.expire_session()?;
            bail!("笔记库已切换，请重新打开");
        }
        // 不提前移出表单。若仍需确认恢复码或另有未提交内容，留在浮层中处理。
        self.panel.leave(&mut self.ctx)?;
        let page = self.underlay.take().context("原页面已关闭")?;
        self.panel = page.panel;
        self.route = page.route;
        let notice = self.ctx.notice.take();
        self.ctx.reset();
        self.ctx.notice = notice.filter(|n| !n.error);
        self.ctx.form = page.form;
        self.ctx.open_note_id = page.note;
        self.ctx.return_note = page.previous;
        self.surface.clear_feedback();
        self.surface.reset();
        Ok(())
    }

    pub(super) fn dismiss_modal(&mut self) -> Result<()> {
        if self.underlay.is_none() {
            return Ok(());
        }
        self.restore_page()?;
        self.panel.resume(&mut self.ctx)?;
        self.open_requested()?;
        self.refresh_tree()
    }

    pub(super) fn expire_session(&mut self) -> Result<()> {
        self.history = Default::default();
        self.trash = Default::default();
        self.menu.close();
        self.underlay = None;
        self.dismiss_picker();
        self.surface.clear_feedback();
        self.surface.reset();
        self.guarded = None;
        self.ctx.reset();
        self.ctx.open_note_id = None;
        self.ctx.return_note = None;
        self.ctx.sidebar_dirty = true;
        self.tree = SidebarTree::default();
        self.route = Route::Lock;
        self.panel = panel_for(&self.route);
        self.lock_after_job = false;
        if self.ctx.status["unlocked"] == true {
            self.ctx.status = self.ctx.call(json!({"op":"lock"}))?;
        }
        self.panel.enter(&mut self.ctx, Route::Lock)
    }

    #[cfg(target_os = "macos")]
    pub fn transient(&self) -> bool {
        self.menu.is_open()
            || self.picker.is_open()
            || self.underlay.is_some()
            || self.tree_overlay()
    }

    pub fn secondary(&mut self, x: f32, y: f32) -> Result<()> {
        if self.obscured()
            || self.tree_overlay()
            || self.guarded.is_some()
            || self.ctx.busy()
            || self.ctx.form.composing()
            || self.ctx.status["unlocked"] != true
            || self.route.full()
            || self.picker.is_open()
        {
            return Ok(());
        }
        if self.route.has_tree() && x >= SIDEBAR {
            self.tree.cancel(&mut self.ctx);
        }
        self.surface.release_feedback();
        self.ctx.redraw();
        self.menu.open(
            &mut self.ctx,
            &self.surface,
            &self.tree,
            &mut *self.panel,
            &self.route,
            x,
            y,
        )
    }
}
