//! 数据表是独立记录。先保存表格，再将引用作为一步可撤销的编辑插在本段之后。
use super::*;
use crate::theme;
use anyhow::ensure;

pub(super) struct Draft {
    vault: String,
    id: String,
    rev: String,
    revision: u64,
    money: bool,
}

impl Notes {
    pub(super) fn start_table(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(
            self.new_table.is_none() && !self.querying(),
            "请先结束当前操作"
        );
        self.save(ctx, false)?;
        self.new_table = Some(Draft {
            vault: s(&ctx.status, "vaultId").to_owned(),
            id: self.id().to_owned(),
            rev: self.rev().to_owned(),
            revision: self.editor.revision(),
            money: false,
        });
        ctx.set("tableName", "");
        ctx.focus("tableName");
        Ok(())
    }

    pub(super) fn choose_table(&mut self, ctx: &mut Ctx, money: bool) {
        if let Some(draft) = &mut self.new_table {
            draft.money = money;
            ctx.focus("tableName");
        }
    }

    pub(super) fn draw_new_table(&self, ui: &mut Ui, r: Rect) {
        let Some(draft) = &self.new_table else { return };
        let row = |y, h| Rect::new(r.x, r.y + y, r.w, h);
        ui.bold(row(0., 24.), "表格名称", 13., theme::muted());
        ui.field(row(30., 38.), "tableName", "为数据表命名", false);
        ui.bold(row(90., 24.), "起始列", 13., theme::muted());
        for (i, (id, title, hint)) in [
            ("tableList", "清单", "项目、完成"),
            ("tableMoney", "开支", "项目、日期、金额合计"),
        ]
        .iter()
        .enumerate()
        {
            let line = row(120. + 58. * i as f32, 50.);
            let active = (i == 1) == draft.money;
            if active {
                ui.glass_selection(line, theme::accent());
            } else if ui.hover(line) {
                ui.fill(line, theme::tint(), 16.);
            }
            ui.hit(line, id);
            ui.bold(
                Rect::new(line.x + 16., line.y, 48., line.h),
                title,
                14.,
                theme::ink(),
            );
            ui.label(
                Rect::new(line.x + 74., line.y, line.w - 118., line.h),
                hint,
                13.,
                theme::muted(),
            );
            if active {
                ui.icon(
                    Rect::new(line.right() - 34., line.y + 15., 20., 20.),
                    "check",
                    theme::accent(),
                );
            }
        }
        ui.label(
            row(244., 23.),
            "表格独立保存。移除引用会保留表格。",
            13.,
            theme::muted(),
        );
        if self.locked() {
            ui.label(
                row(268., 23.),
                "数据表不会继承这篇笔记的单篇密码。",
                13.,
                theme::red(),
            );
        }
        let y = if self.locked() { 310. } else { 287. };
        ui.button(Rect::new(r.x, r.y + y, 94., 38.), "insert", "返回");
        ui.primary(
            Rect::new(r.x + 106., r.y + y, r.w - 106., 38.),
            "tableCreate",
            "创建并插入",
        );
    }

    pub(super) fn create_table(&mut self, ctx: &mut Ctx) -> Result<()> {
        let draft = self
            .new_table
            .as_ref()
            .context("请重新打开新建数据表面板")?;
        ensure!(
            !draft.vault.is_empty()
                && ctx.status["unlocked"] == true
                && ctx.status["vaultId"] == draft.vault
                && draft.id == self.id()
                && draft.rev == self.rev()
                && draft.revision == self.editor.revision()
                && !self.querying()
                && !ctx.form.composing(),
            "笔记或输入状态已变化，请重新打开新建面板"
        );
        if !self.id().is_empty() {
            let head = session::metadata(ctx, self.id())?;
            ensure!(
                head["rev"] == draft.rev && head["locked"] == self.locked(),
                "笔记已变化，请重新打开"
            );
        }
        let mut data = crate::sheets::new_table(ctx.field("tableName"), "项目")?;
        let columns = data["columns"].as_array_mut().context("无效列")?;
        if draft.money {
            columns.push(json!({"id":"date","name":"日期","kind":"date"}));
            columns.push(json!({"id":"amount","name":"金额","kind":"money","summary":"sum"}));
        } else {
            columns.push(json!({"id":"done","name":"完成","kind":"checkbox"}));
        }
        let saved =
            ctx.call(json!({"op":"save","kind":"table","data":data,"vaultId":draft.vault}))?;
        self.dismiss(ctx);
        let id = s(&saved, "id");
        ensure!(
            actions::internal_id(id) && saved["kind"] == "table",
            "未能核对新建表格，请从笔记树查看"
        );
        self.insert_reference(id);
        self.save(ctx, false)
            .context("数据表已独立保存，正文引用仍在编辑器中")
    }

    pub(super) fn insert_reference(&mut self, id: &str) {
        // 在普通表格、列表、代码块中间插入卡片会拆坏 Markdown 结构。
        let text = self.editor.text();
        let caret = self.editor.caret();
        let block_end = plinth_markdown::parse(text)
            .ranges
            .into_iter()
            .find(|range| range.start <= caret && caret < range.end)
            .map_or(caret, |range| range.end);
        let (left, right) = text.split_at(block_end);
        let sep = |src: &str, end: bool| {
            let count = if end {
                src.chars().rev().take_while(|&c| c == '\n').take(2).count()
            } else {
                src.chars().take_while(|&c| c == '\n').take(2).count()
            };
            if src.is_empty() { "" } else { &"\n\n"[count..] }
        };
        let insertion = format!("{}![[table:{id}]]{}", sep(left, true), sep(right, false));
        self.editor.jump(block_end);
        self.editor.insert(&insertion);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_invalid_and_stale_names_cannot_leave_unreferenced_tables() -> Result<()> {
        let (_temp, mut ctx, mut n) = super::super::tests::fixture()?;
        n.enter(&mut ctx, Route::New(None))?;
        n.event(&mut ctx, Input::Insert("周末计划".into()))?;
        let original = ctx.call(json!({"op":"tables"}))?;
        n.action(&mut ctx, "insert")?;
        n.action(&mut ctx, "newTable")?;
        assert!(n.submit(&mut ctx, "tableName").is_err());
        n.action(&mut ctx, "close")?;
        assert!(n.new_table.is_none());
        n.action(&mut ctx, "insert")?;
        n.action(&mut ctx, "newTable")?;
        ctx.set("tableName", "行李");
        ctx.call(
            json!({"op":"save","kind":"note","id":n.id(),"rev":n.rev(),"data":{"body":"另一版"}}),
        )?;
        assert!(n.submit(&mut ctx, "tableName").is_err());
        assert_eq!(ctx.field("tableName"), "行李");
        assert_eq!(n.editor.text(), "周末计划");
        assert_eq!(ctx.call(json!({"op":"tables"}))?, original);
        Ok(())
    }
}
