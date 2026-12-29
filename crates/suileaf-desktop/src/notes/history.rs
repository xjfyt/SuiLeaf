//! 只为当前库中已落盘、未加锁的笔记保留阅读位置。正文和密码随页面释放。
use super::*;

pub(crate) struct ReadingPosition {
    pub(crate) id: String,
    rev: String,
    editor: crate::editor::ReadingPosition,
}

impl Notes {
    pub(super) fn reading_position(&self, ctx: &Ctx) -> Option<ReadingPosition> {
        if self.sensitive()
            || self.retained_id.is_some()
            || self.dirty()
            || self.id().is_empty()
            || self.rev().is_empty()
            || ctx.open_note_id.as_deref() != Some(self.id())
        {
            return None;
        }
        Some(ReadingPosition {
            id: self.id().to_owned(),
            rev: self.rev().to_owned(),
            editor: self.editor.reading_position(),
        })
    }

    pub(super) fn restore_reading_position(&mut self, position: ReadingPosition) {
        // 同步、回收站或另一窗口可能已经改写正文。旧偏移不可用于新修订。
        if !self.sensitive() && self.id() == position.id && self.rev() == position.rev {
            self.editor.restore_position(position.editor);
        }
    }
}
