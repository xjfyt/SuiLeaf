//! 收支概览与表格操作栏。小计、总计只取共享内核的十进制计算结果。

use super::*;

mod amounts;
mod heading;

pub(super) fn summary<'a>(result: &'a Value, currency: &str, key: &str) -> &'a str {
    result[currency][key].as_str().unwrap_or("0.00")
}

fn filter_label(value: &Value, direction: bool) -> String {
    match value {
        Value::Array(items) => items
            .iter()
            .map(|item| filter_label(item, direction))
            .collect::<Vec<_>>()
            .join("，"),
        Value::String(s) if direction && s == "income" => "收入".into(),
        Value::String(s) if direction && s == "expense" => "支出".into(),
        _ => forms::display(value),
    }
}

fn col_name<'a>(table: &'a Value, id: &'a str) -> &'a str {
    list(&table["columns"])
        .iter()
        .find(|c| c["id"] == id)
        .and_then(|c| c["name"].as_str())
        .unwrap_or(id)
}

pub(super) fn view_description(table: &Value, view: &Value) -> String {
    let mut parts = Vec::new();
    if list(&view["filters"]).len() > 1 {
        parts.push(
            if view["match"] == "any" {
                "满足任一"
            } else {
                "同时满足"
            }
            .to_owned(),
        );
    }
    for filter in list(&view["filters"]) {
        let column = col_name(table, text(&filter["column"]));
        if filter["op"] == "between" {
            let value = &filter["value"];
            parts.push(format!(
                "{column} {} 至 {}",
                forms::display(&value[0]),
                forms::display(&value[1])
            ));
        } else {
            let label = super::configure::op_name(text(&filter["op"]));
            parts.push(format!(
                "{column} {label} {}",
                filter_label(
                    &filter["value"],
                    table["id"] == "ledger" && filter["column"] == "direction"
                )
            ));
        }
    }
    if let Some(by) = view["groupBy"].as_str() {
        let col = match by {
            "month" => "月",
            "year" => "年",
            _ => col_name(table, by),
        };
        parts.push(format!("按{col}分组"));
    }
    for key in list(&view["sort"]) {
        let dir = if key["desc"] == true { "↓" } else { "↑" };
        parts.push(format!("{} {dir}", col_name(table, text(&key["column"]))));
    }
    if parts.is_empty() {
        "全部记录".to_owned()
    } else {
        parts.join("    ·    ")
    }
}

fn date_choice(view: &Value, today: NaiveDate) -> &'static str {
    let mut dates = list(&view["filters"])
        .iter()
        .filter(|filter| filter["column"] == "date");
    let Some(date) = dates.next() else {
        return "all-time";
    };
    if dates.next().is_none()
        && date["op"] == "between"
        && (view["match"] != "any" || list(&view["filters"]).len() == 1)
    {
        for (prev, id) in [(false, "month"), (true, "prev-month")] {
            if let Ok((a, b)) = month_bounds(today, prev)
                && date["value"][0] == a
                && date["value"][1] == b
            {
                return id;
            }
        }
    }
    ""
}

impl Sheets {
    pub(super) fn draw_home(&mut self, ui: &mut Ui, area: Rect) {
        // 打开菜单时，底层表头、工具栏和单元格都不再响应悬停。
        let pointer = ui.surface.pointer;
        let editing = self.page == Page::Title;
        if self.menu || editing {
            ui.surface.pointer = None;
        }
        let ledger = self.table["id"] == "ledger";
        let mut y = area.y + 116.;
        if editing && self.table.is_null() {
            ui.surface.pointer = pointer;
            self.draw_title_input(ui, area);
            return;
        }
        if self.result.is_null() {
            if self.pending.is_some() {
                ui.center(
                    Rect::new(area.x, y, area.w, 80.),
                    "正在核对明细…",
                    14.,
                    theme::muted(),
                );
            } else {
                ui.button(Rect::new(area.x, y, 124., 34.), "refresh", "重新查询");
            }
        } else {
            let currency = if ledger {
                let totals = self.result["ledgerTotals"].as_object();
                let n = totals.map_or(0, |t| t.len());
                let code = totals
                    .and_then(|t| t.keys().nth(self.currency % n.max(1)))
                    .map(String::as_str)
                    .unwrap_or("CNY");
                let height = if list(&self.view["filters"]).is_empty() {
                    96.
                } else {
                    112.
                };
                let summary = Rect::new(area.x, y, area.w, height);
                self.draw_amounts(ui, summary, code);
                y = summary.bottom() + 15.;
                Some((code, n > 1))
            } else {
                None
            };
            self.draw_tools(ui, Rect::new(area.x, y, area.w, 36.), currency);
            y += 48.;
            self.grid.draw(
                ui,
                Rect::new(area.x, y, area.w, (area.bottom() - y).max(60.)),
                &self.table,
                &self.result,
                currency.map(|(code, _)| code),
            );
        }
        if editing {
            ui.surface.pointer = pointer;
            // 标题编辑期间在正文空白处单击可结束输入，不能误触下层行或按钮。
            ui.hit(area, "apply");
            self.draw_title_input(ui, area);
            return;
        }
        let anchor = self.draw_header(ui, area, ledger);
        if self.menu {
            ui.surface.pointer = pointer;
            self.draw_menu(ui, area, anchor);
        }
    }

    fn draw_tools(&self, ui: &mut Ui, area: Rect, currency: Option<(&str, bool)>) {
        let mut left = area.x;
        let mut right = area.right();
        if let Some((code, multiple)) = currency {
            let selected = date_choice(&self.view, Local::now().date_naive());
            let tabs = Rect::new(left, area.y, 186., 36.);
            ui.fill(tabs, theme::panel().alpha(0.84), 18.);
            for (i, (action, label)) in [
                ("all-time", "全部"),
                ("month", "本月"),
                ("prev-month", "上月"),
            ]
            .into_iter()
            .enumerate()
            {
                let chip = Rect::new(left + 3. + 60. * i as f32, area.y + 3., 60., 30.);
                if selected == action {
                    ui.glass(chip, 15.);
                    ui.center(chip, label, 13., theme::accent());
                    ui.hit(chip, action);
                } else {
                    ui.pill(chip, action, label, false);
                }
            }
            left += 202.;
            let currency = Rect::new(right - 113., area.y, 68., 36.);
            if multiple {
                ui.pill(currency, "currency", &format!("{code}  ›"), true);
            } else {
                ui.right(currency.inset(9., 0.), code, 13., theme::muted());
            }
            right = currency.x - 4.;
        }
        let refresh = Rect::new(area.right() - 36., area.y, 36., 36.);
        right = right.min(refresh.x - 6.);
        ui.icon_button(refresh, "refresh", "refresh", "刷新明细");
        let name = text(&self.view["name"]);
        let show = !name.is_empty()
            || currency.is_none()
            || !list(&self.view["filters"]).is_empty()
            || self.view["groupBy"].is_string()
            || list(&self.view["sort"]).len() > 1;
        if show {
            let mut desc = view_description(&self.table, &self.view);
            if !name.is_empty() {
                desc = format!("{name}   ·   {desc}");
            }
            let details = Rect::new(left, area.y, (right - left).max(0.), 36.);
            ui.label(details, &desc, 12.5, theme::muted());
            ui.hit(details, "filter");
        }
    }

    fn draw_menu(&self, ui: &mut Ui, area: Rect, anchor: Rect) {
        let menu = Rect::new(anchor.right() - 208., anchor.bottom() + 8., 208., 287.);
        ui.hit(
            Rect::new(area.x - 28., area.y - 16., area.w + 56., area.h + 36.),
            "dismiss-menu",
        );
        ui.f.shadow(menu, 20., 20., 5., theme::ink().alpha(0.14), None);
        ui.fill(menu, theme::panel(), 20.);
        ui.glass(menu, 20.);
        let mut y = menu.y + 8.;
        for (action, icon, label) in [
            ("column", "plus", "添加列"),
            ("projection", "columns", "显示列与顺序"),
            ("clear", "close", "重置视图"),
            ("new-table", "table", "新建表格笔记"),
            ("copy-link", "link", "复制笔记引用"),
            ("transfer", "arrow-up-right", "导入与导出"),
            ("reload", "refresh", "重新打开表格笔记"),
        ] {
            if action == "new-table" {
                ui.fill(
                    Rect::new(menu.x + 16., y + 5., menu.w - 32., 1.),
                    theme::line(),
                    0.,
                );
                y += 12.;
            }
            let row = Rect::new(menu.x + 8., y, menu.w - 16., 37.);
            if ui.hover(row) {
                ui.fill(row, theme::tint(), 12.);
            }
            ui.icon(
                Rect::new(row.x + 10., row.y + 10., 17., 17.),
                icon,
                theme::muted(),
            );
            ui.label(
                Rect::new(row.x + 38., row.y, row.w - 44., row.h),
                label,
                14.,
                theme::ink(),
            );
            ui.hit(row, action);
            y += row.h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_intercepts_underlying_buttons_at_minimum_size() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut ctx = Ctx::new(root.path().join("vault"))?;
        let table = suileaf_tables::ledger_table();
        let result = suileaf_tables::query(&table, &[], &json!({}))?;
        let mut sheets = Sheets {
            table,
            result,
            view: json!({}),
            ..Default::default()
        };
        let mut surface = Surface::default();
        let mut renderer = plinth_render::Renderer::offscreen(767., 646., 1., WHITE, None, None)
            .map_err(anyhow::Error::msg)?;
        let mut paint = |page: &mut Sheets, ctx: &mut Ctx, surface: &mut Surface| {
            surface.reset();
            renderer.draw(|f| {
                let mut ui = Ui {
                    f,
                    ctx: &mut *ctx,
                    surface: &mut *surface,
                };
                page.draw(&mut ui, Rect::new(0., 0., 767., 646.));
            });
        };
        paint(&mut sheets, &mut ctx, &mut surface);
        assert_eq!(
            surface.hits.at(682., 42.).map(String::as_str),
            Some("new-row")
        );
        assert_eq!(surface.hits.at(601., 42.).map(String::as_str), Some("more"));
        sheets.dispatch(&mut ctx, "more")?;
        paint(&mut sheets, &mut ctx, &mut surface);
        assert_eq!(
            surface.hits.at(682., 42.).map(String::as_str),
            Some("dismiss-menu")
        );
        assert_eq!(
            surface.hits.at(512., 96.).map(String::as_str),
            Some("column")
        );
        sheets.blur();
        assert!(!sheets.menu);
        Ok(())
    }

    #[test]
    fn selected_period_matches_the_actual_range_and_keeps_the_view() -> Result<()> {
        let today = NaiveDate::parse_from_str("2024-03-31", "%F")?;
        let view = json!({"filters":[{"column":"category","op":"eq","value":"交通"}],"match":"all","groupBy":"category"});
        let month = period(view.clone(), today, true)?;
        assert_eq!(date_choice(&month, today), "prev-month");
        let all = all_dates(month);
        assert_eq!(date_choice(&all, today), "all-time");
        assert_eq!(all, view);
        Ok(())
    }
}
