//! 光标移动和控件命中共用绘制时的行布局、裁剪区与滚动位置。

use super::{Rich, Target, at, layout::valid_id};
use plinth_core::movement::snap_rope_to_grapheme;
use plinth_markdown::note_links::{
    LinkSyntax, NoteReference, ReferenceKind, WIKI_TARGET, extract_references,
};
use plinth_richtext::{
    Laid, SourceBridge, line_edge_target, resolve_vertical_position, row_affinity,
    vertical_move_target, visible_position,
};
use plinth_typeset::{DETAILS, NOTE_EMBED_OPEN};
use zeroize::Zeroizing;

fn address(raw: &str) -> Option<String> {
    let link = raw
        .strip_prefix(WIKI_TARGET)
        .or_else(|| raw.strip_prefix(NOTE_EMBED_OPEN))
        .unwrap_or(raw)
        .trim();
    (!link.is_empty() && !link.chars().any(char::is_control)).then(|| link.to_owned())
}

impl Rich {
    fn view(&self) -> Option<&Laid> {
        self.doc.session.layout.as_ref().filter(|_| self.valid)
    }

    pub(in crate::editor) fn selected_at(
        &self,
        selection: std::ops::Range<usize>,
        x: f32,
        y: f32,
    ) -> bool {
        self.view().is_some_and(|laid| {
            let origin = laid.origin_y(self.area.y, self.scroll);
            laid.mark_rects(selection)
                .into_iter()
                .any(|r| at(r, laid.left(), origin).contains(x, y))
        })
    }

    fn target(&self, x: f32, y: f32) -> Option<&Target> {
        if !self.valid || !self.area.contains(x, y) {
            return None;
        }
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, t)| t)
    }

    /// 返回任务标记左方括号的原文字节偏移，由宿主登记为一次可撤销编辑。
    pub(in crate::editor) fn task_at(&self, x: f32, y: f32) -> Option<usize> {
        match self.target(x, y)? {
            Target::Task(start) => Some(*start),
            _ => None,
        }
    }

    /// 若命中折叠块则切换显示状态，不改写正文。
    pub(in crate::editor) fn toggle_at(&mut self, x: f32, y: f32) -> bool {
        let Some(Target::Address(raw)) = self.target(x, y) else {
            return false;
        };
        let Some(id) = raw
            .strip_prefix(DETAILS)
            .and_then(|s| u64::from_str_radix(s, 16).ok())
        else {
            return false;
        };
        self.doc.toggle(id);
        self.invalidate();
        true
    }

    /// 返回笔记 ID、表格目标或原地址。此处不执行跳转。
    pub(in crate::editor) fn link(&self, x: f32, y: f32) -> Option<String> {
        if !self.area.contains(x, y) {
            return None;
        }
        if let Some(target) = self.target(x, y) {
            return match target {
                Target::Address(url) => address(url),
                Target::Task(_) => None,
            };
        }

        address(&self.raw_link(x, y)?.target)
    }

    /// 仅把 ![[table:ID]] 的嵌入卡片视为单击可打开的表格，普通链接仍需快捷键。
    pub(in crate::editor) fn table_at(&self, x: f32, y: f32) -> Option<String> {
        fn table_id(raw: &str) -> Option<String> {
            let id = raw.strip_prefix("table:")?;
            valid_id(id).then(|| id.to_owned())
        }
        if let Some(Target::Address(url)) = self.target(x, y)
            && let Some(target) = url.strip_prefix(NOTE_EMBED_OPEN)
        {
            return table_id(target);
        }
        if !self.doc.has_table_embed {
            return None;
        }
        let reference = self.raw_link(x, y)?;
        if reference.kind != ReferenceKind::Image || reference.syntax != LinkSyntax::Wiki {
            return None;
        }
        table_id(&reference.target)
    }

    fn raw_link(&self, x: f32, y: f32) -> Option<NoteReference> {
        if !self.area.contains(x, y) {
            return None;
        }
        let laid = self.view()?;
        // 光标旁的语法可能展开为纯文本。仅在用户主动打开链接时重查该块，
        // 并要求点击区域与文字重合，防止空白处误开最近的链接。
        let byte = laid.source_at(self.area.y, self.scroll, x, y)?;
        let range = laid.block_range(laid.block_at_source(byte)?)?;
        let raw = Zeroizing::new(self.doc.rope.byte_slice(range.clone()).to_string());
        for reference in extract_references(&raw) {
            let span = range.start + reference.source.start..range.start + reference.source.end;
            if span.start > byte {
                break;
            }
            if span.end < byte {
                continue;
            }
            let origin = laid.origin_y(self.area.y, self.scroll);
            if laid
                .mark_rects(span)
                .into_iter()
                .any(|r| at(r, laid.left(), origin).contains(x, y))
            {
                return Some(reference);
            }
        }
        None
    }

    /// 向右滚动指针下的宽表格 dx 个逻辑像素。未命中可滚区域时返回 false。
    pub(in crate::editor) fn scroll_table(&mut self, x: f32, y: f32, dx: f32) -> bool {
        if !self.valid || !self.area.contains(x, y) || !dx.is_finite() || dx == 0.0 {
            return false;
        }
        let Some(laid) = self.doc.session.layout.as_mut() else {
            return false;
        };
        if laid
            .scroll_table(self.area.y, self.scroll, x, y, -dx)
            .is_none()
        {
            return false;
        }
        self.hits.clear();
        self.tables.clear();
        self.hovered = None;
        true
    }

    /// 将窗口坐标投影到原文字素边界，并记录折行交界处的上下行归属。
    pub(in crate::editor) fn hit(&self, x: f32, y: f32) -> usize {
        let Some(laid) = self.view() else { return 0 };
        let content_y = y - self.area.y + self.scroll;
        let rope = &self.doc.rope;
        let byte = if content_y >= laid.body_bottom() {
            rope.len_bytes()
        } else if content_y < 0.0 {
            0
        } else {
            let direct = laid.source_at(self.area.y, self.scroll, x, y);
            let source = self.cell_byte(x, y, direct).or(direct).unwrap_or(0);
            let pos = rope.byte_to_char(source.min(rope.len_bytes()));
            rope.char_to_byte(snap_rope_to_grapheme(rope, pos))
        };
        self.upstream
            .set(row_affinity(laid, byte, content_y).then_some(byte));
        byte
    }

    /// 上下移动或翻页，返回原文字节位置与连续移动时需记住的目标横坐标。
    pub(in crate::editor) fn vertical(
        &self,
        caret: usize,
        down: bool,
        goal_x: Option<f32>,
        page: bool,
    ) -> Option<(usize, f32)> {
        let laid = self.view()?;
        let (x, y, h) =
            laid.caret_point_with_affinity(caret, self.upstream.get() == Some(caret))?;
        let goal = goal_x.unwrap_or(x);
        let moved = vertical_move_target(
            laid,
            self.area.y,
            self.scroll,
            y,
            h,
            goal,
            down,
            page.then_some((self.area.h - h).max(h)),
        );
        let rope = &self.doc.rope;
        let (pos, wrapped) = resolve_vertical_position(
            rope,
            self.doc.session.parsed.as_deref(),
            Some(laid),
            true,
            moved,
            down,
            0,
        );
        let byte = rope.char_to_byte(pos);
        self.upstream.set(wrapped.then_some(byte));
        Some((byte, goal))
    }

    /// 定位当前视觉行的开头或结尾，保留折行处的光标归属。
    pub(in crate::editor) fn edge(&self, caret: usize, end: bool) -> Option<usize> {
        let laid = self.view()?;
        let rope = &self.doc.rope;
        let (pos, wrapped) = line_edge_target(
            rope,
            laid,
            self.area.y,
            self.area.w,
            self.scroll,
            caret,
            self.upstream.get() == Some(caret),
            end,
            self.doc.session.parse_options,
        )?;
        let byte = rope.char_to_byte(pos);
        self.upstream.set(wrapped.then_some(byte));
        Some(byte)
    }

    /// 在宿主计算的相邻字素基础上跳过不可见语法标记。
    pub(in crate::editor) fn horizontal(&self, before: usize, target: usize, right: bool) -> usize {
        self.upstream.set(None);
        let Some(laid) = self.view() else {
            return target;
        };
        let Some(parsed) = self.doc.session.parsed.as_deref() else {
            return target;
        };
        let rope = &self.doc.rope;
        let bridge = SourceBridge::current(rope, parsed);
        let next = visible_position(
            &bridge,
            Some(laid),
            rope.byte_to_char(target.min(rope.len_bytes())),
            right,
            0,
        );
        let byte = rope.char_to_byte(next);
        if (right && byte > before) || (!right && byte < before) {
            byte
        } else {
            target
        }
    }
}
