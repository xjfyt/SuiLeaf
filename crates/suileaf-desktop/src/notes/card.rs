//! 仅移除当前光标命中的表格引用，不删除数据表或其他位置的引用。
use super::*;
use anyhow::ensure;
use plinth_markdown::note_links::{LinkSyntax, ReferenceKind, extract_references};
use std::ops::Range;

impl Notes {
    fn table_reference(&self) -> Option<(String, Range<usize>)> {
        let caret = self.editor.caret();
        let mut hits = extract_references(self.editor.text()).filter_map(|r| {
            if r.kind != ReferenceKind::Image
                || r.syntax != LinkSyntax::Wiki
                || !(r.source.start..=r.source.end).contains(&caret)
            {
                return None;
            }
            let id = r
                .target
                .strip_prefix("table:")
                .filter(|id| actions::internal_id(id))?;
            Some((id.to_owned(), r.source))
        });
        let hit = hits.next()?;
        hits.next().is_none().then_some(hit)
    }

    pub(super) fn card_menu(&self, x: f32, y: f32) -> Option<Target> {
        let clicked = self.editor.table_at(x, y)?;
        let (id, range) = self.table_reference()?;
        (id == clicked && self.editor.selection().is_empty()).then(|| Target::TableCard {
            stamp: format!("{}-{}-{}", self.editor.revision(), range.start, range.end),
        })
    }

    pub(super) fn card_action(&mut self, ctx: &mut Ctx, command: &str) -> Result<()> {
        let (action, stamp) = command.split_once(':').context("表格操作不完整")?;
        let (id, range) = self.table_reference().context("请重新选择表格引用")?;
        ensure!(
            stamp == format!("{}-{}-{}", self.editor.revision(), range.start, range.end)
                && self.editor.selection().is_empty(),
            "正文已变化，请重新选择表格引用"
        );
        match action {
            "openCard" => ctx.go(Route::Table(id)),
            "unlinkCard" => {
                ensure!(self.editor.replace_range(range, ""), "请重新选择表格引用");
                ctx.toast("已移除引用，数据表仍保留在库中");
            }
            _ => bail!("未知的表格操作"),
        }
        Ok(())
    }
}
