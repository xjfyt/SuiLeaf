//! 当前解锁会话内的双栈导航。只保留稳定入口和笔记位置，不重放新建、改名等操作。
use super::*;
use crate::notes::ReadingPosition;
use std::collections::VecDeque;

const LIMIT: usize = 64;

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Back,
    Forward,
}

impl Direction {
    fn opposite(self) -> Self {
        match self {
            Self::Back => Self::Forward,
            Self::Forward => Self::Back,
        }
    }
}

pub(super) enum Visit {
    Note(ReadingPosition),
    Table(String),
    Calendar,
    Library,
    Sheets,
}

impl Visit {
    pub(super) fn leaving(route: &Route, note: Option<ReadingPosition>) -> Option<Self> {
        match route {
            Route::Table(id) if !id.is_empty() => Some(Self::Table(id.clone())),
            Route::Calendar => Some(Self::Calendar),
            Route::Library => Some(Self::Library),
            Route::Sheets => Some(Self::Sheets),
            _ => note.map(Self::Note),
        }
    }

    fn route(&self) -> Route {
        match self {
            Self::Note(note) => Route::Note(note.id.clone()),
            Self::Table(id) => Route::Table(id.clone()),
            Self::Calendar => Route::Calendar,
            Self::Library => Route::Library,
            Self::Sheets => Route::Sheets,
        }
    }

    fn current(&self, ctx: &Ctx, route: &Route) -> bool {
        match self {
            Self::Note(note) => ctx.open_note_id.as_deref() == Some(&note.id),
            _ => self.route() == *route,
        }
    }

    fn available(&self, ctx: &mut Ctx) -> bool {
        let (id, kind) = match self {
            Self::Note(note) => (&note.id, "note"),
            Self::Table(id) => (id, "table"),
            _ => return true,
        };
        ctx.call(json!({"op":"metadata","id":id})).is_ok_and(|v| {
            v["id"] == *id
                && v["kind"] == kind
                && v["deleted"] == false
                && v["locked"] == false
                && v["conflict"] != true
                && v["rev"].as_str().is_some_and(|s| !s.is_empty())
        })
    }

    fn position(self) -> Option<ReadingPosition> {
        match self {
            Self::Note(note) => Some(note),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    vault: Option<String>,
    back: VecDeque<Visit>,
    forward: VecDeque<Visit>,
}

impl History {
    fn same_vault(&self, ctx: &Ctx) -> bool {
        self.vault.is_some()
            && ctx.status["unlocked"] == true
            && self.vault.as_deref() == ctx.status["vaultId"].as_str()
    }

    fn stack(&mut self, direction: Direction) -> &mut VecDeque<Visit> {
        match direction {
            Direction::Back => &mut self.back,
            Direction::Forward => &mut self.forward,
        }
    }

    pub(super) fn buttons(&self) -> [bool; 2] {
        [!self.back.is_empty(), !self.forward.is_empty()]
    }

    // 进入成功后才提交这次移动。保存原页失败时两个方向均可重试。
    pub(super) fn arrive(
        &mut self,
        ctx: &Ctx,
        route: &Route,
        origin: Option<Visit>,
        direction: Option<Direction>,
    ) -> Option<ReadingPosition> {
        let vault = ctx.status["vaultId"].as_str().filter(|s| !s.is_empty());
        if route.full() || ctx.status["unlocked"] != true || vault.is_none() {
            *self = Self::default();
            return None;
        }
        if self.vault.as_deref() != vault {
            *self = Self {
                vault: vault.map(str::to_owned),
                ..Self::default()
            };
            return None;
        }
        if origin.as_ref().is_some_and(|here| here.current(ctx, route)) {
            return origin.and_then(Visit::position);
        }
        let (stack, restore) = if let Some(direction) = direction {
            let destination = self.stack(direction).pop_back();
            (
                self.stack(direction.opposite()),
                destination.and_then(Visit::position),
            )
        } else {
            self.forward.clear();
            (&mut self.back, None)
        };
        if let Some(origin) = origin {
            if stack.len() >= LIMIT {
                stack.pop_front();
            }
            stack.push_back(origin);
        }
        restore
    }
}

impl Shell {
    pub(super) fn can_travel(&self) -> bool {
        self.route.has_tree()
            && self.guarded.is_none()
            && !self.obscured()
            && !self.ctx.busy()
            && !self.menu.is_open()
            && !self.tree_overlay()
            && !self.picker.is_open()
            && self.underlay.is_none()
            && !self.ctx.form.composing()
            && !self.ctx.focused("tree.title")
            && !self.panel.history_blocked()
    }

    /// 键盘、工具栏与鼠标侧键共用同一入口。弹层、私密遮挡和组词期间均不切页。
    pub(crate) fn travel(&mut self, direction: Direction) -> Result<()> {
        if !self.can_travel() || self.history.stack(direction).is_empty() {
            return Ok(());
        }
        self.ctx.redraw();
        if !self.history.same_vault(&self.ctx) {
            self.history = History::default();
            return Ok(());
        }
        self.ctx.refresh(false)?;
        if !self.history.same_vault(&self.ctx) {
            self.expire_session()?;
            bail!("笔记库已切换，请重新打开");
        }
        let stack = self.history.stack(direction);
        while let Some(target) = stack.back() {
            if !target.current(&self.ctx, &self.route) && target.available(&mut self.ctx) {
                let route = target.route();
                return self.navigate_to(route, Some(direction));
            }
            stack.pop_back();
        }
        self.ctx.toast("历史中的记录已不可用");
        Ok(())
    }
}
