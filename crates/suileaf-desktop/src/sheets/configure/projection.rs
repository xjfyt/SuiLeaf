//! 显示列和顺序只影响当前视图。隐藏字段保留原值，恢复全部列时回到表定义顺序。

use super::*;
use std::collections::{HashMap, HashSet};

fn ids(table: &Value) -> Vec<Value> {
    list(&table["columns"])
        .iter()
        .map(|c| c["id"].clone())
        .collect()
}

fn edit(view: &mut Value, op: &str, key: &str) -> Result<Option<usize>> {
    let visible = view["columns"].as_array_mut().context("当前视图缺少列")?;
    let index = visible.iter().position(|id| id == key);
    if op == "reveal" && index.is_none() {
        visible.push(json!(key));
        return Ok(Some(visible.len() - 1));
    }
    let i = index.context("该列已隐藏")?;
    let j = match op {
        "hide" => {
            if visible.len() < 2 {
                bail!("请保留至少一列")
            }
            visible.remove(i);
            return Ok(None);
        }
        "first" => 0,
        "earlier" => i.saturating_sub(1),
        "later" => (i + 1).min(visible.len() - 1),
        _ => return Ok(None),
    };
    if i != j {
        let id = visible.remove(i);
        visible.insert(j, id);
    }
    Ok(Some(j))
}

fn ordered_columns<'a>(fields: &'a [Value], visible: &[Value]) -> Vec<&'a Value> {
    let by_id: HashMap<_, _> = fields.iter().map(|col| (text(&col["id"]), col)).collect();
    let mut shown = HashSet::new();
    let mut order = Vec::with_capacity(fields.len());
    for id in visible {
        if shown.insert(text(id))
            && let Some(field) = by_id.get(text(id))
        {
            order.push(*field);
        }
    }
    order.extend(
        fields
            .iter()
            .filter(|col| !shown.contains(text(&col["id"]))),
    );
    order
}

impl Sheets {
    pub(in crate::sheets) fn edit_projection(&mut self, ctx: &mut Ctx) {
        self.show(ctx, Page::Projection);
        self.draft = self.view.clone();
        if list(&self.draft["columns"]).is_empty() {
            self.draft["columns"] = Value::Array(ids(&self.table));
        }
    }

    pub(super) fn projection_action(&mut self, ctx: &mut Ctx, op: &str, key: &str) -> Result<()> {
        match op {
            "apply" => {
                let mut view = self.draft.clone();
                if list(&view["columns"]) == ids(&self.table)
                    && let Some(map) = view.as_object_mut()
                {
                    map.remove("columns");
                }
                return self.query(ctx, view, None);
            }
            "restore-columns" => {
                self.draft["columns"] = Value::Array(ids(&self.table));
                self.offset = 0;
            }
            "hide" | "first" | "earlier" | "later" | "reveal" => {
                if !self.items().iter().any(|col| col["id"] == key) {
                    bail!("该列已变更，请刷新数据表")
                }
                if let Some(i) = edit(&mut self.draft, op, key)? {
                    let page = self.page_size();
                    self.offset = i / page * page;
                }
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn draw_projection(&self, ui: &mut Ui, area: Rect) {
        let visible = list(&self.draft["columns"]);
        let n = visible.len();
        let fields = self.items();
        let ordered = ordered_columns(fields, visible);
        let x = area.x;
        let right = area.right();
        let y = area.y;
        ui.label(
            Rect::new(x, y, area.w - 128., 32.),
            &format!(
                "显示 {n} / {} 列   ·   首列固定，当前视图导出时只包含显示列",
                fields.len()
            ),
            13.,
            theme::muted(),
        );
        ui.button(
            Rect::new(right - 114., y, 114., 32.),
            "restore-columns",
            "恢复全部列",
        );
        for (i, col) in ordered
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.page_size())
        {
            let id = text(&col["id"]);
            let title = text(&col["name"]);
            let top = y + 50. + (i - self.offset) as f32 * 48.;
            let row = Rect::new(x, top, area.w, 42.);
            if ui.hover(row) || i == 0 {
                ui.fill(
                    row,
                    if i == 0 {
                        theme::tint()
                    } else {
                        theme::panel()
                    },
                    13.,
                );
            }
            ui.center(
                Rect::new(x, top, 54., 42.),
                &if i < n {
                    (i + 1).to_string()
                } else {
                    "—".into()
                },
                13.,
                theme::muted(),
            );
            ui.bold(
                Rect::new(x + 58., top, area.w - 328., 42.),
                title,
                14.,
                if i < n { theme::ink() } else { theme::muted() },
            );
            let mut button = |index: f32, op: &str, label: &str| {
                let r = Rect::new(right - 64. * index, top + 4., 62., 34.);
                let action = format!("{op}:{id}");
                match op {
                    "earlier" => ui.icon_button(r.inset(14., 0.), &action, "chevron-left", label),
                    "later" => ui.icon_button(r.inset(14., 0.), &action, "chevron-right", label),
                    _ => ui.pill(r, &action, label, op == "reveal"),
                }
            };
            if i < n {
                if i > 0 {
                    button(4., "first", "设首列");
                    button(3., "earlier", "前移");
                }
                if i + 1 < n {
                    button(2., "later", "后移");
                }
                if n > 1 {
                    button(1., "hide", "隐藏");
                }
            } else {
                button(1., "reveal", "显示");
            }
        }
        self.pager(ui, x, y + 401.);
        ui.right(
            Rect::new(x + 196., y + 401., area.w - 196., 30.),
            "应用后可在「视图」中保存此次调整",
            12.,
            theme::muted(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_and_reordering_affects_only_the_selected_view() -> Result<()> {
        let table = suileaf_tables::ledger_table();
        let row = json!({"date":"2024-02-29","direction":"expense","memo":"保留","amount":"3.20","currency":"CNY"});
        let mut view = json!({"columns":ids(&table)});
        edit(&mut view, "hide", "memo")?;
        edit(&mut view, "first", "amount")?;
        let rows = [row];
        let filtered = suileaf_tables::query(&table, &rows, &view)?;
        assert_eq!(filtered["columns"][0], "amount");
        assert!(!list(&filtered["columns"]).iter().any(|id| id == "memo"));
        assert_eq!(filtered["rows"][0]["memo"], "保留");
        let order = ordered_columns(list(&table["columns"]), list(&view["columns"]));
        assert_eq!(order.last().map(|col| text(&col["id"])), Some("memo"));
        edit(&mut view, "reveal", "memo")?;
        assert_eq!(list(&view["columns"]).len(), ids(&table).len());
        assert_eq!(table["columns"][0]["id"], "date");
        Ok(())
    }

    #[test]
    fn cannot_hide_the_final_column() {
        let mut view = json!({"columns":["c1"]});
        assert!(edit(&mut view, "hide", "c1").is_err());
        assert_eq!(view["columns"], json!(["c1"]));
    }
}
