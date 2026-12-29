//! 跨平台桌面会话。离开页面要先确认草稿安全，且仅由发起请求的页面消费回执。
mod destination;
mod drag;
mod history;
mod modal;
mod relocate;
#[cfg(test)]
mod tests;
mod trash;

use std::time::{Duration, Instant};

use crate::navigation::{self, SIDEBAR};
use crate::tree::SidebarTree;
use crate::ui::*;
use crate::{form, library::Library, lock::Lock, notes::Notes, settings::Settings, sheets::Sheets};
pub(crate) use history::Direction;

const IDLE: Duration = Duration::from_secs(10 * 60);
const REAUTH: &str = "$resume";
const UNLOCK: &str = "screen-password";

fn panel_for(route: &Route) -> Box<dyn Panel> {
    match route {
        Route::Lock => Box::<Lock>::default(),
        Route::Today
        | Route::Note(_)
        | Route::New(_)
        | Route::NewIn(_)
        | Route::NewChild { .. } => Box::<Notes>::default(),
        Route::Calendar | Route::Library => Box::<Library>::default(),
        Route::Search => Box::<crate::palette::Palette>::default(),
        Route::Dismiss => unreachable!("关闭浮层不创建页面"),
        Route::Ledger { .. } | Route::Sheets | Route::Table(_) => Box::<Sheets>::default(),
        Route::Rename(..) | Route::RenameNotebook { .. } => unreachable!("改名不创建独立页面"),
        Route::Settings | Route::Trash | Route::Conflicts | Route::Bootstrap => {
            Box::<Settings>::default()
        }
    }
}

pub struct Shell {
    pub ctx: Ctx,
    pub surface: Surface,
    panel: Box<dyn Panel>,
    history: history::History,
    underlay: Option<modal::Underlay>,
    menu: crate::context_menu::Menu,
    trash: trash::Trash,
    destination: destination::Picker,
    tree: SidebarTree,
    relocation: Option<relocate::Pending>,
    picker: crate::emoji::Picker,
    route: Route,
    last_action: Instant,
    next_tick: Instant,
    next_sync: Instant,
    progress: bool,
    privacy: bool,
    // 页面草稿无法离开时单独覆盖表单。重新验证库口令之前，不提供任何导航入口。
    guarded: Option<form::Form>,
    lock_after_job: bool,
}

impl Shell {
    pub fn new(ctx: Ctx) -> Result<Self> {
        let start = ctx.status["unlocked"] != true
            && (ctx.status["exists"] == false || ctx.status["autoOpen"] == true);
        let mut app = Self::locked(ctx)?;
        if start {
            app.dispatch(Input::Action("vault-open-local".into()))?;
        }
        Ok(app)
    }

    fn locked(mut ctx: Ctx) -> Result<Self> {
        let route = Route::Lock;
        let mut panel = panel_for(&route);
        panel.enter(&mut ctx, route.clone())?;
        let now = Instant::now();
        Ok(Self {
            ctx,
            panel,
            history: Default::default(),
            underlay: None,
            menu: Default::default(),
            trash: Default::default(),
            destination: Default::default(),
            tree: SidebarTree::default(),
            relocation: None,
            picker: Default::default(),
            route,
            surface: Surface::default(),
            last_action: now,
            next_tick: now + Duration::from_secs(1),
            next_sync: now,
            progress: false,
            privacy: false,
            guarded: None,
            lock_after_job: false,
        })
    }

    fn navigate(&mut self, route: Route) -> Result<()> {
        self.navigate_to(route, None)
    }

    fn navigate_to(&mut self, route: Route, direction: Option<Direction>) -> Result<()> {
        if self.ctx.busy() {
            bail!("操作仍在进行，请稍后再试");
        }
        if !route.full() && self.ctx.status["unlocked"] != true {
            bail!("请先解锁笔记库");
        }
        self.menu.close();
        self.trash.cancel();
        if route == Route::Dismiss {
            return self.dismiss_modal();
        }
        if route.modal() {
            return self.open_modal(route);
        }
        if self.underlay.is_some() {
            if route == Route::Bootstrap && self.ctx.status["unlocked"] == false {
                // 已通过空库核验。旧库已整体移出，不能再尝试恢复原会话或写回。
                self.underlay = None;
            } else {
                self.restore_page()?;
            }
        }
        if let Route::Rename(id, title) = route {
            if self.ctx.open_note_id.as_deref() != Some(&id) {
                bail!("文档已经切换，请重新选择");
            }
            self.panel.event(&mut self.ctx, Input::Rename(title))?;
            return self.refresh_tree();
        }
        self.dismiss_picker();
        let position = self.panel.leave_for_history(&mut self.ctx)?;
        let origin = history::Visit::leaving(&self.route, position);
        let previous = self.ctx.open_note_id.take();
        self.tree.cancel(&mut self.ctx);
        let mut rename_result = Ok(());
        let route = if let Route::RenameNotebook {
            path,
            new_path,
            rev,
        } = route
        {
            // 先落盘当前页，再按原修订改名。无论成功或失败都从库重读，避免沿用旧路径或修订。
            let result = self
                .ctx
                .call(json!({"op":"renameNotebook","path":path,"newPath":new_path,"rev":rev}));
            let mut reopen = previous
                .clone()
                .map(Route::Note)
                .unwrap_or_else(|| self.route.clone());
            match result {
                Ok(info) => {
                    if let Route::NewIn(ref mut p)
                    | Route::NewChild {
                        path: ref mut p, ..
                    } = reopen
                        && (*p == path
                            || p.strip_prefix(&path)
                                .is_some_and(|tail| tail.starts_with('/')))
                    {
                        *p = format!("{}{}", new_path, &p[path.len()..]);
                    }
                    let skipped = ["skippedLocked", "skippedConflicts", "skippedDeleted"]
                        .iter()
                        .any(|k| info[*k].as_u64().is_some_and(|n| n > 0));
                    self.ctx.toast(if skipped {
                        "笔记本已改名，库内加锁、冲突或已删除的内容未改动"
                    } else {
                        "已重命名笔记本"
                    });
                }
                Err(error) => rename_result = Err(error),
            }
            reopen
        } else {
            route
        };
        match &route {
            Route::Lock => {
                self.ctx.status = self.ctx.call(json!({"op":"lock"}))?;
                self.tree = SidebarTree::default();
                self.ctx.sidebar_dirty = true;
                self.ctx.return_note = None;
            }
            Route::Table(_)
            | Route::Ledger { .. }
            | Route::Settings
            | Route::Trash
            | Route::Conflicts => {
                if previous.is_some() {
                    self.ctx.return_note = previous;
                }
            }
            _ => self.ctx.return_note = None,
        }
        self.ctx.open_note_id = None;
        self.surface.reset();
        self.surface.hover_since = None;
        let notice = self.ctx.notice.take();
        self.ctx.reset();
        if route != Route::Lock {
            self.ctx.notice = notice.filter(|n| !n.error);
        }
        self.panel = panel_for(&route);
        self.route = route.clone();
        self.panel.enter(&mut self.ctx, route)?;
        if let Some(position) = self
            .history
            .arrive(&self.ctx, &self.route, origin, direction)
        {
            self.panel.restore_position(position);
        }
        if self.route == Route::Lock && self.ctx.status["exists"] == false {
            // 从空库恢复流程返回时继续使用本地模式。
            self.panel
                .event(&mut self.ctx, Input::Action("vault-open-local".into()))?;
        }
        if self.route.full() {
            self.surface.clear_feedback();
        } else {
            self.surface.page_feedback();
        }
        self.refresh_tree()?;
        rename_result
    }

    fn refresh_tree(&mut self) -> Result<()> {
        if !self.ctx.busy()
            && self.route.has_tree()
            && self.guarded.is_none()
            && !self.menu.is_open()
            && self.ctx.sidebar_dirty
        {
            self.ctx.sidebar_dirty = false;
            self.tree.refresh(&mut self.ctx)?;
            self.panel.sidebar_changed(&mut self.ctx);
        }
        Ok(())
    }

    fn dismiss_picker(&mut self) {
        self.destination.cancel(&mut self.ctx);
        self.ctx.icon_request = None;
        if self.picker.is_open() {
            self.picker.cancel(&mut self.ctx);
            self.surface.reset();
        }
    }

    fn open_requested(&mut self) -> Result<()> {
        if let Some(route) = self.ctx.next.take() {
            self.navigate(route)?;
        } else if let Some(req) = self.ctx.icon_request.take()
            && self.route.has_tree()
            && self.ctx.status["unlocked"] == true
            && self.guarded.is_none()
            && !self.obscured()
        {
            self.picker.open_request(&mut self.ctx, req)?;
            self.surface.reset();
        }
        Ok(())
    }

    pub fn activity(&mut self) {
        self.last_action = Instant::now();
    }

    pub fn obscured(&self) -> bool {
        self.privacy || self.lock_after_job
    }

    #[cfg(target_os = "macos")]
    pub fn show_sidebar(&self) -> bool {
        !self.obscured() && self.guarded.is_none() && !self.route.full()
    }

    pub fn focus(&mut self, focused: bool) {
        self.privacy = !focused;
        self.ctx.mods = Default::default();
        if !focused {
            self.cancel_tree_drag();
            self.menu.close();
            self.surface.clear_feedback();
            self.dismiss_picker();
            self.surface.hover_since = None;
            self.panel.blur();
            self.surface.reset();
        } else {
            if self.needs_lock() {
                self.lock();
            }
            self.next_sync = Instant::now();
        }
        self.ctx.redraw();
    }

    fn needs_lock(&self) -> bool {
        (self.ctx.status["autoOpen"] != true
            || self.panel.sensitive()
            || self
                .underlay
                .as_ref()
                .is_some_and(modal::Underlay::sensitive))
            && self.last_action.elapsed() >= IDLE
    }

    pub fn lock(&mut self) {
        self.cancel_tree_drag();
        self.history = Default::default();
        self.menu.close();
        self.surface.clear_feedback();
        self.dismiss_picker();
        if self.ctx.busy() {
            self.lock_after_job = true;
            self.ctx.redraw();
            return;
        }
        self.trash = trash::Trash::default();
        self.lock_after_job = false;
        self.activity();
        if self.guarded.is_some() {
            self.ctx.clear_fields();
            if self.ctx.status["autoOpen"] != true {
                self.ctx.focus(UNLOCK);
            }
            return;
        }
        if self.ctx.status["unlocked"] == true {
            if self.navigate(Route::Lock).is_err() {
                self.panel.blur();
                self.guarded = Some(std::mem::take(&mut self.ctx.form));
                self.ctx.next = None;
                self.ctx.notice = None;
                if self.ctx.status["autoOpen"] != true {
                    self.ctx.focus(UNLOCK);
                }
                self.surface.reset();
            }
        } else if self.route.full() {
            let _ = self.navigate(Route::Lock);
        }
    }

    pub fn close(&mut self) -> Result<()> {
        self.surface.clear_feedback();
        if self.ctx.busy() {
            bail!("请等待当前任务完成后再退出");
        }
        if self.guarded.is_some() {
            bail!("仍有未保存的改动，请先解锁");
        }
        self.menu.close();
        self.dismiss_picker();
        self.restore_page()?;
        self.panel.leave(&mut self.ctx)?;
        self.ctx.call(json!({"op":"lock"}))?;
        self.history = Default::default();
        Ok(())
    }

    pub fn dispatch(&mut self, event: Input) -> Result<()> {
        // 背景窗口仍可接收服务回执，迟到的组合输入、粘贴和文件拖入不能修改草稿。
        if self.ctx.busy() || (self.obscured() && !matches!(event, Input::Done(..))) {
            return Ok(());
        }
        self.ctx.redraw();
        if self.tree_drag_input(&event)? {
            return Ok(());
        }
        if self.menu.is_open() && !matches!(event, Input::Done(..) | Input::Tick) {
            let Some(action) = self.menu.event(&mut self.ctx, &self.tree, event)? else {
                return Ok(());
            };
            return match action {
                Input::Action(id) if id.starts_with('$') => self.action(&id),
                input => self.dispatch(input),
            };
        }
        if matches!(&event, Input::Done(token, _) if token == relocate::MOVE)
            && let Input::Done(_, result) = event
        {
            return self.relocation_receipt(result);
        }
        if matches!(&event, Input::Done(token, _) if trash::owns(token))
            && let Input::Done(token, result) = event
        {
            self.trash_receipt(&token, result)?;
            return self.refresh_tree();
        }
        if self.trash.modal() {
            return self.trash_input(event);
        }
        if self.destination.is_open() {
            return self.destination_input(event);
        }
        if let Input::Action(cmd) = &event
            && self.guarded.is_none()
            && !self.picker.is_open()
            && self.route.has_tree()
            && (self.trash_action(cmd)? || self.destination_action(cmd)?)
        {
            return Ok(());
        }
        if let Some(input) = form::handle(&mut self.ctx, event)? {
            if let Input::Submit(id) = &input {
                self.surface.submit_feedback(id);
            }
            if self.guarded.is_some() {
                match input {
                    Input::Action(cmd) if cmd == "$resume" => self.verify()?,
                    Input::Submit(id) if id == UNLOCK => self.verify()?,
                    Input::Done(token, result) if token == REAUTH => {
                        self.ctx.focus(UNLOCK);
                        result?;
                        self.ctx.form = self.guarded.take().unwrap_or_default();
                        self.ctx.notice = None;
                        self.ctx.error("已恢复未提交的内容，请先保存或取消改动");
                        self.activity();
                    }
                    _ => {}
                }
            } else if self.picker.is_open() && !matches!(input, Input::Done(..)) {
                let chosen = self.picker.event(&mut self.ctx, input);
                if !self.picker.is_open() {
                    self.surface.reset();
                }
                if let Some(icon) = chosen? {
                    self.panel.event(&mut self.ctx, Input::Icon(icon))?;
                }
            } else if self.route == Route::Search
                && matches!(
                    input,
                    Input::Key(
                        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
                        _
                    )
                )
            {
                return self.dismiss_modal();
            } else if self.route.has_tree() && self.tree.owns(&self.ctx, &input) {
                self.tree.event(&mut self.ctx, input)?;
            } else {
                self.panel.event(&mut self.ctx, input)?;
            }
        }
        self.open_requested()?;
        self.refresh_tree()
    }

    fn verify(&mut self) -> Result<()> {
        let req = if self.ctx.status["autoOpen"] == true {
            json!({"op":"verifyLocal"})
        } else {
            json!({"op":"verifyPassword","password":self.ctx.field(UNLOCK)})
        };
        self.ctx.clear_fields();
        self.ctx.start(REAUTH, req)
    }

    pub fn tab(&mut self, reverse: bool) -> bool {
        !self.tree_overlay()
            && !self.menu.is_open()
            && self.ctx.form.active()
            && self.surface.tab(&mut self.ctx, reverse)
    }

    pub fn shortcut(&mut self, key: &str) -> Result<bool> {
        if self.guarded.is_some() || self.obscured() {
            return Ok(false);
        }
        if key == "l" && self.ctx.status["unlocked"] == true {
            self.lock();
            return Ok(true);
        }
        if self.route.full() || self.ctx.busy() || self.menu.is_open() || self.tree_overlay() {
            return Ok(false);
        }
        if matches!(key, "[" | "]") {
            self.surface.key_feedback(key);
            self.travel(if key == "[" {
                Direction::Back
            } else {
                Direction::Forward
            })?;
            return Ok(true);
        }
        let route = match key {
            "n" => Route::New(None),
            "p" => Route::Search,
            "," => Route::Settings,
            _ => return Ok(false),
        };
        if self.underlay.is_some() {
            if route == self.route {
                self.dismiss_modal()?;
            } else if self.route == Route::Search && key == "n" {
                self.navigate(route)?;
            }
            return Ok(true);
        }
        self.surface.key_feedback(key);
        self.navigate(route)?;
        Ok(true)
    }

    pub fn press(&mut self, x: f32, y: f32) -> Result<bool> {
        if self.obscured() || self.ctx.busy() {
            return Ok(false);
        }
        self.ctx.redraw();
        if self.menu.is_open() {
            self.dispatch(Input::Down(x, y, false))?;
            return Ok(false);
        }
        self.surface.press_feedback(x, y);
        let shift = self.ctx.mods.shift_key();
        let hit = self.surface.hits.at(x, y).cloned();
        if self.destination.is_open() {
            match hit.as_deref() {
                Some("$field:destination.query") => {
                    self.ctx.form.click("destination.query", x, shift)
                }
                Some(id) if id.starts_with("destination.") => {
                    self.dispatch(Input::Action(id.into()))?
                }
                _ => {}
            }
            return Ok(false);
        }
        if self.trash.modal() || hit.as_deref().is_some_and(|id| id.starts_with("trash.")) {
            if let Some(id) = hit {
                self.dispatch(Input::Action(id))?;
            }
            return Ok(false);
        }
        if self.picker.is_open() {
            match hit.as_deref() {
                Some("$field:emoji.query") => self.ctx.form.click("emoji.query", x, shift),
                Some(id) if id.starts_with("emoji.") => self.dispatch(Input::Action(id.into()))?,
                Some("$dismiss") => self.ctx.notice = None,
                _ => self.dispatch(Input::Down(x, y, shift))?,
            }
            return Ok(false);
        }
        if self.guarded.is_none()
            && self.route.has_tree()
            && !hit
                .as_deref()
                .is_some_and(|id| id.starts_with("tree.") || id.starts_with("$field:tree."))
        {
            self.tree.cancel(&mut self.ctx);
        }
        if let Some(id) = hit.as_deref().and_then(|id| id.strip_prefix("$field:")) {
            self.ctx.form.click(id, x, shift);
            return Ok(false);
        }
        if hit.as_deref() == Some("$dismiss") {
            self.ctx.notice = None;
            return Ok(false);
        }
        if self.guarded.is_some() {
            if hit.as_deref() == Some("$resume") {
                self.verify()?;
            }
            return Ok(false);
        }
        if let Some(id) = hit {
            if !self.route.full() && id.starts_with('$') {
                return self.action(&id).map(|_| false);
            }
            self.dispatch(Input::Action(id))?;
            Ok(false)
        } else {
            self.ctx.focus("");
            self.dispatch(Input::Down(x, y, shift))?;
            Ok(true)
        }
    }

    fn action(&mut self, id: &str) -> Result<()> {
        let route = match id {
            "$palette-close" if self.route == Route::Search => Route::Dismiss,
            "$back" => return self.travel(Direction::Back),
            "$forward" => return self.travel(Direction::Forward),
            "$today" => Route::Today,
            "$new" => Route::New(None),
            "$settings" => Route::Settings,
            "$search" => Route::Search,
            "$trash" => Route::Trash,
            "$conflicts" => Route::Conflicts,
            "$lock" => {
                self.lock();
                return Ok(());
            }
            "$sync" => {
                self.ctx.status = self.ctx.call(json!({"op":"sync"}))?;
                self.ctx.redraw();
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.navigate(route)
    }

    pub fn pump(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.surface.next_frame.is_some_and(|target| target <= now) {
            self.surface.next_frame = None;
            self.ctx.redraw();
        }
        let progress = self.ctx.show_progress();
        if progress != self.progress {
            self.progress = progress;
            self.ctx.redraw();
        }
        if let Some(input) = self.ctx.poll() {
            self.ctx.redraw();
            self.progress = false;
            // 先同步当前解锁状态，再让回执决定是否进入受保护页面。
            let was_auto = self.ctx.status["autoSync"] == true;
            let refresh = self.ctx.refresh(false);
            let dispatch = self.dispatch(input);
            if !was_auto && self.ctx.status["autoSync"] == true {
                self.next_sync = now;
            }
            // 从空库进入恢复流程可能在移动目录后失去会话。原库无法重新打开时
            // 不再展示旧状态或隐私表单，也不能借自动创建掩盖磁盘错误。
            if refresh.is_ok() && self.ctx.status["unlocked"] == false && !self.route.full() {
                self.expire_session()?;
                dispatch?;
                bail!("笔记库已关闭，请检查保存位置后再试");
            }
            if self.lock_after_job || self.needs_lock() {
                self.lock();
            }
            refresh?;
            dispatch?;
        }
        if !self.ctx.busy() && self.guarded.is_none() && !self.obscured() && !self.tree_overlay() {
            self.panel.pump(&mut self.ctx)?;
            self.open_requested()?;
        }
        if self.ctx.notice.as_ref().is_some_and(|n| n.expires <= now) {
            self.ctx.notice = None;
            self.ctx.redraw();
        }
        if now >= self.next_tick {
            self.next_tick = now + Duration::from_secs(1);
            if self.needs_lock() {
                self.lock();
            }
            if !self.ctx.busy() && self.guarded.is_none() {
                if !self.picker.is_open() && !self.menu.is_open() && !self.tree_overlay() {
                    self.panel.event(&mut self.ctx, Input::Tick)?;
                }
                self.open_requested()?;
                if self.ctx.busy() {
                    return Ok(());
                }
                if !self.route.full() && !self.privacy && now >= self.next_sync {
                    self.next_sync = now + Duration::from_secs(30);
                    self.ctx.refresh(true)?;
                } else if self.ctx.check_status || self.ctx.status["syncing"] == true {
                    self.ctx.refresh(false)?;
                }
                self.trash.invalidate(&mut self.ctx);
                self.destination.invalidate(&mut self.ctx, &self.tree);
                self.refresh_tree()?;
            }
        }
        Ok(())
    }

    pub fn wake_at(&self) -> Instant {
        let paint = self
            .surface
            .next_frame
            .unwrap_or(self.next_tick)
            .min(self.next_tick);
        let paint = if self.obscured() || self.guarded.is_some() || self.tree_overlay() {
            paint
        } else {
            self.panel.wake_at().map_or(paint, |at| at.min(paint))
        };
        if self.ctx.busy() {
            paint.min(Instant::now() + Duration::from_millis(35))
        } else {
            paint
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let obscured = self.obscured();
        let history = if self.can_travel() {
            self.history.buttons()
        } else {
            [false; 2]
        };
        self.surface.reset();
        let area = f.bounds();
        let mut ui = Ui {
            ctx: &mut self.ctx,
            f,
            surface: &mut self.surface,
        };
        ui.fill(area, crate::theme::bg(), 0.);
        if obscured {
            // 失焦或等待锁定时只保留不透明底色，切回时不闪现启动标志。
            return;
        }
        if self.guarded.is_some() {
            let r = Rect::new(area.w / 2. - 180., area.h / 2. - 120., 360., 240.);
            ui.bold(
                Rect::new(r.x, r.y, r.w, 43.),
                "已遮挡未保存的改动",
                23.,
                crate::theme::ink(),
            );
            if ui.ctx.status["autoOpen"] == true {
                ui.label(
                    Rect::new(r.x, r.y + 51., r.w, 26.),
                    "继续编辑后，请先保存或取消改动。",
                    14.,
                    crate::theme::muted(),
                );
            } else {
                ui.label(
                    Rect::new(r.x, r.y + 51., r.w, 26.),
                    "输入主密码继续处理未提交的内容。",
                    14.,
                    crate::theme::muted(),
                );
                ui.field(Rect::new(r.x, r.y + 98., r.w, 43.), UNLOCK, "主密码", true);
            }
            ui.primary(Rect::new(r.x, r.y + 157., r.w, 43.), "$resume", "继续编辑");
        } else if let Some(background) = self.underlay.as_mut() {
            background.draw(&mut ui, area, &mut self.tree);
            if self.route != Route::Search {
                ui.fill(
                    area,
                    Color::hex(0x071228).alpha(if crate::theme::dark() { 0.56 } else { 0.21 }),
                    0.,
                );
            }
            ui.surface.reset_hits();
            self.panel.draw(&mut ui, area);
            if self.route == Route::Search {
                if let Some(rect) = ui.surface.hits.rect_of(&"palette.surface".to_owned()) {
                    ui.sheet_feedback(rect, 21.);
                }
            } else {
                ui.sheet_feedback(crate::settings::modal_rect(area), 27.);
            }
        } else if !self.route.has_tree() {
            self.panel.draw(&mut ui, area);
        } else {
            navigation::sidebar(&mut ui, area, &self.route, &mut self.tree, history);
            let body = Rect::new(SIDEBAR, 0., (area.w - SIDEBAR).max(0.), area.h);
            self.panel.table_titles(self.tree.table_titles(ui.ctx));
            self.panel.draw(&mut ui, body);
        }
        if self.guarded.is_none() {
            let feedback = if self.underlay.is_some() && self.route != Route::Search {
                crate::settings::modal_rect(area)
            } else {
                area
            };
            ui.finish_feedback(feedback, self.route.has_tree());
        }
        if self.picker.is_open() && self.guarded.is_none() {
            self.picker.draw(&mut ui, area);
            if self.picker.is_open() {
                ui.popover_feedback();
            }
        }
        if self.route.has_tree()
            && self.guarded.is_none()
            && !self.menu.is_open()
            && !self.picker.is_open()
        {
            if self.destination.is_open() {
                self.destination.draw(&mut ui, area);
            } else {
                self.trash.draw(&mut ui, area);
            }
        }
        if self.menu.is_open() && self.guarded.is_none() {
            self.menu.draw(&mut ui, area);
        } else if !ui.ctx.busy() && ui.ctx.notice.is_none() {
            ui.explain_hover(area);
        }
        overlays(&mut ui, area, self.progress);
    }
}

fn overlays(ui: &mut Ui, area: Rect, progress: bool) {
    if progress {
        ui.fill(area, crate::theme::bg().alpha(0.56), 0.);
        let r = Rect::new(area.w / 2. - 95., area.h / 2. - 24., 190., 48.);
        ui.fill(r, Color::hex(0x18304a), 9.);
        ui.center(r, "正在处理，请稍候…", 14., WHITE);
    } else if let Some(n) = ui.ctx.notice.as_ref() {
        let text = n.text.replace(['\r', '\n'], " ");
        let color = if n.error {
            Color::hex(0xaf3740)
        } else {
            Color::hex(0x18304a)
        };
        let width = (ui.width(&text, 13.) + 58.).clamp(190., (area.w - 30.).max(190.));
        let r = Rect::new((area.w - width) / 2., area.h - 88., width, 40.);
        ui.fill(r, color, 9.);
        ui.label(Rect::new(r.x + 15., r.y, r.w - 45., r.h), &text, 13., WHITE);
        ui.center(Rect::new(r.right() - 34., r.y, 30., r.h), "×", 17., WHITE);
        ui.hit(r, "$dismiss");
    }
}
