//! 标准记录与记一笔共用的编辑表单。只提交原行及用户修改，保留原有引用。

use std::collections::BTreeMap;

use super::*;

const PER_PAGE: usize = 8;

fn hint(table: &Value, id: &str) -> &'static str {
    if table["id"] == "ledger" {
        match id {
            "amount" => return "0.00",
            "currency" => return "CNY",
            "category" => return "例如 餐饮、交通、日用",
            "memo" => return "可选",
            _ => {}
        }
    }
    let kind = list(&table["columns"])
        .iter()
        .find(|c| c["id"] == id)
        .map(|c| text(&c["kind"]));
    match kind {
        Some("date") => "YYYY-MM-DD",
        Some("month") => "YYYY-MM",
        Some("multiSelect") => "多个选项用逗号分隔",
        Some("number" | "money") => "请输入十进制数",
        Some("checkbox") => "是 / 否",
        _ => "",
    }
}

impl Sheets {
    pub(super) fn edit_record(&mut self, ctx: &mut Ctx, row: Value) {
        self.show(ctx, Page::Record);
        self.draft = row;
        self.fields = forms::draft(&self.table, &self.draft);
        let ledger = self.table["id"] == "ledger";
        if ledger {
            self.fields.retain(|(id, _, _)| id != "noteId");
            self.fields.sort_by_key(|(id, _, _)| match id.as_str() {
                "amount" => 0,
                "direction" => 1,
                "category" => 2,
                "date" => 3,
                "memo" => 4,
                "currency" => 5,
                _ => 6,
            });
        }
        for (id, _, value) in &self.fields {
            ctx.set(id, value.as_str());
        }
        if let Some((id, _, _)) = self.fields.first() {
            ctx.focus(id);
        }
    }

    pub(super) fn turn_record_page(&mut self, ctx: &mut Ctx, next: bool) {
        let new = if next {
            self.row_page + 1
        } else {
            self.row_page.saturating_sub(1)
        };
        if new != self.row_page
            && let Some((id, _, _)) = self.fields.get(new * PER_PAGE)
        {
            self.row_page = new;
            ctx.focus(id);
        }
    }

    pub(super) fn draw_record(&self, ui: &mut Ui, area: Rect) {
        let ledger = self.table["id"] == "ledger";
        let existing = self.draft["rev"].is_string();
        let linked = !text(&self.draft["noteId"]).is_empty();
        // 标准收支用专门布局。若表结构增加字段则回到通用分页，不隐藏扩展数据。
        let compact = ledger
            && self.fields.iter().map(|f| f.0.as_str()).eq([
                "amount",
                "direction",
                "category",
                "date",
                "memo",
                "currency",
            ]);
        let pages = self.fields.len().div_ceil(PER_PAGE);
        let rows = self.fields.len().clamp(1, PER_PAGE).div_ceil(2);
        let grid_h = if compact { 284. } else { rows as f32 * 83. };
        let status_h = if pages > 1 || linked { 39. } else { 0. };
        let width = area.w.min(if compact { 616. } else { 770. });
        let height = 104. + grid_h + status_h + 83.;
        let card = Rect::new(
            area.x + (area.w - width) * 0.5,
            area.y + (area.h - height).max(0.) * 0.4,
            width,
            height,
        );
        let content = card.inset(31., 26.);
        let title = match (ledger, existing) {
            (true, true) => "编辑收支",
            (true, false) => "记一笔",
            (false, true) => "编辑记录",
            _ => "新增记录",
        };
        ui.glass(card, 27.);
        let mark = Rect::new(content.x, content.y + 1., 46., 46.);
        ui.fill(mark, crate::theme::accent().alpha(0.10), 23.);
        ui.border(
            mark,
            if crate::theme::dark() {
                crate::theme::accent().alpha(0.18)
            } else {
                WHITE.alpha(0.80)
            },
            23.,
        );
        ui.icon(
            mark.inset(12., 12.),
            if ledger { "scale" } else { "table" },
            crate::theme::accent(),
        );
        let title_width = content.w - if compact { 286. } else { 64. };
        ui.bold(
            Rect::new(content.x + 60., content.y - 2., title_width, 28.),
            title,
            22.,
            crate::theme::ink(),
        );
        ui.label(
            Rect::new(content.x + 60., content.y + 27., title_width, 20.),
            text(&self.table["title"]),
            13.,
            crate::theme::muted(),
        );

        let body = Rect::new(content.x, card.y + 104., content.w, grid_h);
        if compact {
            draw_direction(
                ui,
                Rect::new(content.right() - 210., content.y + 4., 210., 40.),
            );
            self.draw_ledger_fields(ui, body);
        } else {
            self.draw_grid_fields(ui, body, ledger);
        }

        let y = body.bottom();
        if pages > 1 {
            let prev = Rect::new(content.x, y, 32., 31.);
            let next = Rect::new(content.x + 104., y, 32., 31.);
            if self.row_page > 0 {
                ui.icon_button(prev, "prev", "chevron-left", "上一页");
            } else {
                ui.icon(
                    prev.inset(8., 7.5),
                    "chevron-left",
                    crate::theme::muted().alpha(0.36),
                );
            }
            ui.center(
                Rect::new(prev.right(), y, 72., 31.),
                &format!("{} / {pages}", self.row_page + 1),
                13.,
                crate::theme::muted(),
            );
            if self.row_page + 1 < pages {
                ui.icon_button(next, "next", "chevron-right", "下一页");
            } else {
                ui.icon(
                    next.inset(8., 7.5),
                    "chevron-right",
                    crate::theme::muted().alpha(0.36),
                );
            }
        }
        if linked {
            let bounds = Rect::new(content.x, y, content.w, 31.);
            let message = "关联来源笔记 · 记录保存在普通账本";
            if pages > 1 {
                ui.right(bounds, message, 13., crate::theme::muted());
            } else {
                ui.label(bounds, message, 13., crate::theme::muted());
            }
        }
        let line = y + status_h;
        ui.fill(
            Rect::new(content.x, line, content.w, 1.),
            crate::theme::line().alpha(0.68),
            0.,
        );
        let footer = line + 21.;
        if existing {
            self.draw_delete(ui, content.x, footer);
        }
        let (back_label, back_w) = if !existing && ui.ctx.return_note.is_some() {
            ("返回笔记", 94.)
        } else {
            ("取消", 74.)
        };
        ui.pill(
            Rect::new(content.right() - 102. - back_w, footer, back_w, 36.),
            "back",
            back_label,
            false,
        );
        ui.primary(
            Rect::new(content.right() - 92., footer, 92., 36.),
            "apply",
            "保存",
        );
    }

    fn draw_ledger_fields(&self, ui: &mut Ui, body: Rect) {
        let income = matches!(ui.ctx.field("direction"), "收入" | "income");
        let label = if income {
            "收入金额"
        } else {
            "支出金额"
        };
        ui.bold(
            Rect::new(body.x, body.y, body.w, 21.),
            label,
            13.,
            crate::theme::ink(),
        );
        // 继续由共享输入控件绘制金额，数值、选区与输入法共用相同的字形位置。
        ui.field(
            Rect::new(body.x, body.y + 28., body.w, 66.),
            "amount",
            "0.00",
            false,
        );

        let gap = 18.;
        let currency = 106.;
        let date = 161.;
        let category = body.w - currency - date - 2. * gap;
        let fields = [
            ("category", "分类", 0., 115., category),
            ("date", "日期", category + gap, 115., date),
            ("currency", "币种", body.w - currency, 115., currency),
            ("memo", "备注", 0., 201., body.w),
        ];
        for (id, label, dx, dy, w) in fields {
            let x = body.x + dx;
            let y = body.y + dy;
            ui.label(Rect::new(x, y, w, 21.), label, 13., crate::theme::ink());
            if id == "date" {
                ui.icon(
                    Rect::new(x + 33., y + 3., 15., 15.),
                    "calendar",
                    crate::theme::muted(),
                );
            }
            ui.field(
                Rect::new(x, y + 27., w, 39.),
                id,
                hint(&self.table, id),
                false,
            );
        }
    }

    fn draw_grid_fields(&self, ui: &mut Ui, body: Rect, ledger: bool) {
        let columns = self
            .fields
            .len()
            .saturating_sub(PER_PAGE * self.row_page)
            .min(PER_PAGE);
        if columns == 0 {
            ui.center(body, "此表仅有计算列", 14., crate::theme::muted());
            return;
        }
        let gap = 22.;
        let w = (body.w - gap) / 2.;
        for (i, (id, label, _)) in self
            .fields
            .iter()
            .skip(PER_PAGE * self.row_page)
            .take(PER_PAGE)
            .enumerate()
        {
            let x = body.x + (i % 2) as f32 * (w + gap);
            let y = body.y + (i / 2) as f32 * 83.;
            let span = if columns == 1 { body.w } else { w };
            ui.label(Rect::new(x, y, span, 21.), label, 13., crate::theme::ink());
            let field = Rect::new(x, y + 27., span, 38.);
            if ledger && id == "direction" {
                draw_direction(ui, field);
            } else {
                ui.field(field, id, hint(&self.table, id), false);
            }
        }
    }

    fn draw_delete(&self, ui: &mut Ui, x: f32, y: f32) {
        let (action, label, width) = if self.confirm_delete {
            ("confirm-delete", "确认移入回收站", 145.)
        } else {
            ("delete", "移入回收站", 117.)
        };
        let r = Rect::new(x, y, width, 36.);
        let tint = if self.confirm_delete {
            crate::theme::red()
        } else {
            crate::theme::muted()
        };
        let hover = ui.hover(r);
        if hover || self.confirm_delete {
            ui.fill(
                r,
                crate::theme::red().alpha(if hover { 0.13 } else { 0.08 }),
                18.,
            );
        }
        let color = if hover { crate::theme::red() } else { tint };
        ui.icon(Rect::new(r.x + 11., r.y + 9., 17., 17.), "trash", color);
        ui.label(Rect::new(r.x + 35., r.y, r.w - 35., r.h), label, 13., color);
        ui.hit(r, action);
        if self.confirm_delete {
            ui.pill(
                Rect::new(r.right() + 8., y, 92., 36.),
                "keep",
                "保留记录",
                false,
            );
        }
    }

    pub(super) fn record_action(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        match action {
            "income" | "expense" => {
                ctx.set(
                    "direction",
                    if action == "income" {
                        "收入"
                    } else {
                        "支出"
                    },
                );
                self.dirty = true;
                self.confirm_delete = false;
            }
            "next" | "prev" => self.turn_record_page(ctx, action == "next"),
            "delete" => self.confirm_delete = true,
            "keep" => self.confirm_delete = false,
            "confirm-delete" if self.confirm_delete && self.draft["rev"].is_string() => {
                ctx.call(json!({"op":"delete","id":self.draft["id"],"rev":self.draft["rev"]}))?;
                ctx.toast("记录已移入回收站");
                self.refresh(ctx, None)?;
            }
            "apply" => {
                let input = self
                    .fields
                    .iter()
                    .map(|(id, _, _)| (id.clone(), ctx.field(id).to_owned()))
                    .collect::<BTreeMap<_, _>>();
                let data = forms::changes(&self.table, &self.draft, &input)?;
                let mut req = json!({"op":"save","kind":"row","data":data});
                if self.draft["rev"].is_string() {
                    req["id"] = self.draft["id"].clone();
                    req["rev"] = self.draft["rev"].clone();
                }
                let written = ctx.call(req)?;
                self.refresh(ctx, Some(text(&written["id"]).to_owned()))?;
            }
            _ => {}
        }
        Ok(())
    }
}

/// 仅当前选项浮起，箭头和文字同时表达资金流向。
fn draw_direction(ui: &mut Ui, track: Rect) {
    let dark = crate::theme::dark();
    let well = if dark {
        crate::theme::bg()
    } else {
        crate::theme::ink().alpha(0.07)
    };
    ui.fill(track, well, track.h / 2.);
    ui.border(track, crate::theme::line().alpha(0.52), track.h / 2.);
    let inner = track.inset(3., 3.);
    for (i, (action, name, icon, tone)) in [
        ("expense", "支出", "arrow-up-right", super::expense()),
        ("income", "收入", "arrow-down-left", super::income()),
    ]
    .into_iter()
    .enumerate()
    {
        let w = inner.w / 2.;
        let r = Rect::new(inner.x + i as f32 * w, inner.y, w, inner.h);
        let selected = ui.ctx.field("direction");
        let active = selected == name || selected == action;
        let radius = r.h / 2.;
        if active {
            ui.fill(
                Rect::new(r.x, r.y + 1.5, r.w, r.h),
                if dark {
                    crate::theme::bg()
                } else {
                    crate::theme::ink().alpha(0.10)
                },
                radius,
            );
            let face = if dark { crate::theme::panel() } else { WHITE };
            let rim = if ui.surface.increased_contrast {
                tone
            } else if dark {
                crate::theme::line()
            } else {
                WHITE
            };
            ui.fill(r, face, radius);
            ui.border(r, rim, radius);
        } else if ui.hover(r) {
            ui.fill(r, crate::theme::ink().alpha(0.06), radius);
        }
        let color = if active { tone } else { crate::theme::muted() };
        let start = r.x + (w - 52.) / 2.;
        ui.icon(
            Rect::new(start, r.y + (r.h - 16.) / 2., 16., 16.),
            icon,
            color,
        );
        let label = Rect::new(start + 22., r.y, 34., r.h);
        if active {
            ui.bold(label, name, 14., color);
        } else {
            ui.label(label, name, 14., color);
        }
        ui.hit(r, action);
    }
}
