//! 导航历史只记字节选区、视图和逻辑像素位置，不持有正文或输入法内容。
use super::{Cursor, Editor};

#[derive(Clone)]
pub(crate) struct ReadingPosition {
    cursor: Cursor,
    raw: bool,
    offset: f32,
}

impl Editor {
    /// 记录正文视图的位置，保留选区方向和光标离开视口后的手动滚动。
    pub fn reading_position(&self) -> ReadingPosition {
        ReadingPosition {
            cursor: self.cursor,
            raw: self.raw,
            offset: self.offset,
        }
    }

    /// 宿主加载并核对同一记录的修订后调用。恢复不会改变正文或撤销记录。
    pub fn restore_position(&mut self, position: ReadingPosition) {
        self.filter = Default::default();
        self.find = None;
        self.raw = position.raw;
        self.select(position.cursor);
        self.suppress_drag = true;
        self.layout_valid = false;
        // 新文档排版前滚动上限为零。让对应视图在实际绘制时按新窗口高度裁剪。
        self.offset = position.offset;
        self.follow = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plinth_render::{Rect, Renderer};

    #[test]
    fn restore_preserves_reverse_selection_and_snaps_to_valid_graphemes() {
        let mut editor = Editor::default();
        let body = "甲👩‍🚀e\u{301}乙";
        editor.load(body);
        editor.jump(body.len() - "乙".len());
        editor.move_to("甲".len(), true);
        let saved = editor.reading_position();

        editor.load(body);
        editor.restore_position(saved.clone());
        assert_eq!(editor.caret(), "甲".len());
        assert_eq!(editor.selection(), "👩‍🚀e\u{301}");
        assert_eq!(editor.revision(), 0);
        assert!(!editor.command("undo"));

        // 旧光标落在新字素内部，旧锚点超出文末。
        editor.load("👩‍🚀");
        editor.restore_position(saved);
        assert_eq!(editor.caret(), 0);
        assert_eq!(editor.selection(), "👩‍🚀");
    }

    #[test]
    fn both_views_keep_manual_scroll_through_deferred_layout() {
        let mut renderer = Renderer::offscreen(640.0, 480.0, 1.0, crate::theme::bg(), None, None)
            .expect("offscreen renderer");
        let area = Rect::new(12.0, 24.0, 560.0, 260.0);
        let body = "日记\n\n一个段落\n\n".repeat(60);
        let mut editor = Editor::default();
        for raw in [false, true] {
            editor.load(&body);
            if raw {
                assert!(editor.command("source"));
            }
            renderer.draw(|frame| {
                editor.paint(frame, area, true);
            });
            editor.scroll(712.5);
            let saved = editor.reading_position();
            assert!(saved.offset > area.h);

            editor.load(&body);
            editor.restore_position(saved.clone());
            renderer.draw(|frame| {
                editor.paint(frame, Rect::default(), true);
                editor.paint(frame, area, true);
            });
            assert_eq!(editor.is_source(), raw);
            assert_eq!(editor.caret(), 0);
            assert_eq!(editor.offset, saved.offset);

            editor.load("短文");
            editor.restore_position(saved);
            renderer.draw(|frame| {
                editor.paint(frame, area, true);
            });
            assert_eq!(editor.offset, 0.0);
        }
    }
}
