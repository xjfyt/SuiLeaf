//! 目录行独立捕获指针，取消或刷新后不再把迟到的移动和释放事件发给编辑器。
use super::*;
use crate::tree::Release;
use winit::keyboard::{Key, NamedKey};

impl Shell {
    fn tree_interactive(&self) -> bool {
        self.route.has_tree()
            && !self.obscured()
            && self.guarded.is_none()
            && !self.menu.is_open()
            && !self.picker.is_open()
            && !self.trash.modal()
            && !self.destination.is_open()
            && !self.ctx.form.composing()
    }

    /// 返回值仅表示正文或表格是否接管拖动，目录捕获由 tree_captured 单独跟踪。
    pub(crate) fn pointer_press(&mut self, x: f32, y: f32) -> Result<bool> {
        if self.tree_interactive()
            && let Some(hit) = self.surface.hits.at(x, y)
            && self.tree.arm_drag(&self.ctx, hit, x, y)
        {
            self.surface.press_feedback(x, y);
            self.ctx.redraw();
            return Ok(false);
        }
        self.press(x, y)
    }

    pub(crate) fn tree_captured(&self) -> bool {
        self.tree.captured()
    }

    pub(crate) fn allowed_drop(&self) -> Option<bool> {
        self.tree.allowed_drop()
    }

    pub(crate) fn cancel_tree_drag(&mut self) {
        if self.tree_captured() {
            self.tree.cancel_drag();
            self.surface.release_feedback();
            self.ctx.redraw();
        }
    }

    pub(super) fn tree_drag_input(&mut self, event: &Input) -> Result<bool> {
        if !self.tree_captured() {
            return Ok(false);
        }
        if !self.tree_interactive() {
            self.cancel_tree_drag();
            return Ok(matches!(event, Input::Drag(..) | Input::Up));
        }
        match event {
            Input::Drag(x, y) => self.tree.drag_to(*x, *y),
            Input::Scroll(x, y, _, dy) => self.tree.wheel_drag(*x, *y, *dy),
            Input::Up => match self.tree.release_drag(&self.ctx) {
                Some(Release::Open(action)) => self.dispatch(Input::Action(action))?,
                Some(Release::Move(source, target, position)) => {
                    self.relocate(source, target, position)?
                }
                None => {}
            },
            Input::Key(Key::Named(NamedKey::Escape), _) => self.cancel_tree_drag(),
            _ => {
                self.cancel_tree_drag();
                return Ok(false);
            }
        }
        Ok(true)
    }
}
