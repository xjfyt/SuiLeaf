//! 只有真实目录行可以参与拖放。手势沿用绘制时的行序，滚动只改变视口，重建列表使手势失效。
use super::*;
use crate::theme;
use std::time::{Duration, Instant};

const THRESHOLD: f32 = 5.;

pub(super) struct Drag {
    at: usize,
    subtree_end: usize,
    source: Value,
    session: u64,
    origin: (f32, f32),
    pointer: (f32, f32),
    active: bool,
    scroll: Option<(isize, Instant)>,
}

pub(crate) enum Release {
    Open(String),
    Move(Value, Value, &'static str),
}

struct Landing {
    at: usize,
    rect: Rect,
    position: &'static str,
}

impl Row {
    fn destination(&self) -> Option<&'static str> {
        if self.locked {
            return None;
        }
        match self.kind {
            Kind::Header if self.key == "notebooks" => Some("root"),
            Kind::Note
                if self.key.strip_prefix("note:") == Some(self.id.as_str()) && editable(self) =>
            {
                Some("note")
            }
            Kind::Folder
                if !self.path.is_empty()
                    && self.key.strip_prefix("path:") == Some(self.path.as_str())
                    && self.id.is_empty() == self.rev.is_empty() =>
            {
                Some("notebook")
            }
            _ => None,
        }
    }

    /// 右键与拖放共用身份。隐式目录只有路径，可以接收或作为锚点，不能发起拖动。
    pub(super) fn move_ref(&self) -> Option<Value> {
        match self.destination()? {
            "root" => Some(json!({"kind":"root"})),
            kind => Some(json!({"kind":kind,"id":self.id,"rev":self.rev,"path":self.path})),
        }
    }
}

impl SidebarTree {
    fn drag_ready(&self, ctx: &Ctx) -> bool {
        self.drawn && self.edit.is_none() && !ctx.busy() && self.tree_token(ctx).is_ok()
    }

    pub(crate) fn arm_drag(&mut self, ctx: &Ctx, hit: &str, x: f32, y: f32) -> bool {
        let Some(at) = hit
            .strip_prefix("tree.open:")
            .and_then(|v| v.parse::<usize>().ok())
        else {
            return false;
        };
        let Some(row) = self.rows.get(at).filter(|r| editable(r)) else {
            return false;
        };
        if !self.drag_ready(ctx) || !self.visible_rect(at).is_some_and(|r| r.contains(x, y)) {
            return false;
        }
        let Some(source) = row.move_ref() else {
            return false;
        };
        let subtree_end = at
            + 1
            + self.rows[at + 1..]
                .iter()
                .take_while(|r| r.depth > row.depth)
                .count();
        self.drag = Some(Drag {
            at,
            subtree_end,
            source,
            session: ctx.generation(),
            origin: (x, y),
            pointer: (x, y),
            active: false,
            scroll: None,
        });
        true
    }

    fn visible_rect(&self, at: usize) -> Option<Rect> {
        let line = at.checked_sub(self.offset)?;
        (line < self.capacity).then(|| view::row_at(self.area, line))
    }

    pub(crate) fn captured(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.active)
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
    }

    pub(crate) fn drag_to(&mut self, x: f32, y: f32) {
        if let Some(d) = &mut self.drag {
            d.pointer = (x, y);
            d.active |= (x - d.origin.0).hypot(y - d.origin.1) >= THRESHOLD;
        }
    }

    pub(crate) fn wheel_drag(&mut self, x: f32, y: f32, dy: f32) {
        if !self.dragging() {
            self.cancel_drag();
        }
        if self.area.contains(x, y) {
            self.scroll(dy);
        }
    }

    /// 指针停留在上下边缘时逐行翻动。离开边缘或到达尽头后不再安排重绘。
    pub(super) fn scroll_drag(&mut self, surface: &mut Surface) {
        let Some(d) = self.drag.as_mut().filter(|d| d.active) else {
            return;
        };
        let (x, y) = d.pointer;
        let edge = if !self.area.contains(x, y) {
            0
        } else if y < self.area.y + 13. && self.offset > 0 {
            -1
        } else if y > self.area.y + self.capacity as f32 * view::STEP - 13.
            && self.offset + self.capacity < self.rows.len()
        {
            1
        } else {
            0
        };
        if edge == 0 {
            d.scroll = None;
            return;
        }
        let now = Instant::now();
        let mut next = d
            .scroll
            .filter(|(dir, _)| *dir == edge)
            .map_or(now + Duration::from_millis(300), |(_, at)| at);
        if now >= next {
            self.offset = self.offset.saturating_add_signed(edge);
            next = now + Duration::from_millis(90);
        }
        d.scroll = Some((edge, next));
        surface.schedule(next);
    }

    // 画线和释放鼠标用同一套落点判定，避免边界处预览为入组、提交为同级。
    fn landing(&self, d: &Drag) -> Option<Landing> {
        let (x, y) = d.pointer;
        if !self.drawn || !self.area.contains(x, y) {
            return None;
        }
        let at = self.offset + ((y - self.area.y) / view::STEP) as usize;
        if (d.at..d.subtree_end).contains(&at) {
            return None;
        }
        let rect = self.visible_rect(at)?;
        let target = self.rows.get(at)?;
        target.destination()?;
        let source = self.rows.get(d.at)?;
        let position = if source.kind == target.kind {
            if y < rect.y + rect.h * 0.25 {
                "before"
            } else if y > rect.bottom() - rect.h * 0.25 {
                "after"
            } else {
                "inside"
            }
        } else if matches!(target.kind, Kind::Folder | Kind::Header) {
            "inside"
        } else {
            return None;
        };
        Some(Landing { at, rect, position })
    }

    pub(crate) fn allowed_drop(&self) -> Option<bool> {
        let drag = self.drag.as_ref().filter(|d| d.active)?;
        Some(self.landing(drag).is_some())
    }

    pub(crate) fn release_drag(&mut self, ctx: &Ctx) -> Option<Release> {
        let d = self.drag.take()?;
        if !self.drag_ready(ctx)
            || ctx.generation() != d.session
            || self.rows.get(d.at)?.move_ref()? != d.source
        {
            return None;
        }
        if !d.active {
            return self
                .visible_rect(d.at)?
                .contains(d.pointer.0, d.pointer.1)
                .then(|| Release::Open(format!("tree.open:{}", d.at)));
        }
        let dest = self.landing(&d)?;
        Some(Release::Move(
            d.source,
            self.rows.get(dest.at)?.move_ref()?,
            dest.position,
        ))
    }

    pub(super) fn paint_drop(&self, ui: &mut Ui) {
        let Some(d) = self.drag.as_ref().filter(|d| d.active) else {
            return;
        };
        let tint = theme::accent();
        if let Some(r) = self.visible_rect(d.at) {
            ui.border(r, tint.alpha(0.5), 16.);
        }
        let Some(dest) = self.landing(d) else { return };
        let r = dest.rect;
        if dest.position == "inside" {
            ui.fill(r, tint.alpha(0.14), 16.);
            ui.border(r, tint, 16.);
        } else {
            let x = view::icon_rect(r, self.rows[dest.at].depth).x - 13.;
            let y = if dest.position == "before" {
                r.y - 1.
            } else {
                r.bottom() + 1.
            };
            ui.fill(Rect::new(x, y - 1., r.right() - x - 3., 2.), tint, 1.);
            ui.fill(Rect::new(x - 3., y - 3., 6., 6.), tint, 3.);
        }
    }
}

#[cfg(test)]
mod tests;
