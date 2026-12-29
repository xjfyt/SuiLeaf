//! 表格设置页与视图编辑页共用按钮和分页布局。

use super::*;

fn chip(ui: &mut Ui, r: Rect, id: &str, label: &str, selected: bool) {
    ui.pill(r, id, label, selected);
}

fn chips(ui: &mut Ui, r: Rect, key: &str, items: &[(&str, &str)], n: usize) {
    let width = (r.w - 6.) / n as f32;
    ui.fill(
        Rect::new(r.x, r.y - 3., r.w, items.len().div_ceil(n) as f32 * 35.),
        theme::panel().alpha(0.72),
        16.,
    );
    for (i, (value, label)) in items.iter().enumerate() {
        let button = Rect::new(
            r.x + 3. + (i % n) as f32 * width,
            r.y + (i / n) as f32 * 35.,
            width,
            29.,
        );
        let selected = ui.ctx.field(key) == *value;
        chip(ui, button, &format!("{key}:{value}"), label, selected);
    }
}

impl Sheets {
    pub(in crate::sheets) fn draw_config(&self, ui: &mut Ui, area: Rect) {
        let (width, height) = (area.w.min(824.), 564.);
        let card = Rect::new(
            area.x + (area.w - width) * 0.5,
            area.y + (area.h - height).max(0.) * 0.4,
            width,
            height,
        );
        ui.glass(card, 27.);
        let r = card.inset(29., 25.);
        let (x, y, w) = (r.x, r.y, r.w);
        let (label, apply) = match self.page {
            Page::Switch => ("表格笔记", ""),
            Page::Column if self.draft.is_null() => ("添加列", "添加"),
            Page::Column => ("列设置", "保存"),
            Page::Projection => ("显示列与顺序", "应用"),
            Page::Filter => ("筛选与分组", "应用"),
            Page::Views => ("我的视图", "保存视图"),
            _ => return,
        };
        let icon = match self.page {
            Page::Column | Page::Projection => "columns",
            Page::Filter => "filter",
            _ => "table",
        };
        let mark = Rect::new(x, y - 2., 40., 40.);
        ui.fill(mark, theme::accent().alpha(0.10), 20.);
        ui.icon(mark.inset(10., 10.), icon, theme::accent());
        ui.bold(
            Rect::new(x + 53., y, w - 268., 36.),
            label,
            22.,
            theme::ink(),
        );
        if !apply.is_empty() {
            ui.primary(Rect::new(x + w - 96., y, 96., 36.), "apply", apply);
        }
        ui.pill(
            Rect::new(
                x + w - if apply.is_empty() { 90. } else { 198. },
                y,
                90.,
                36.,
            ),
            "back",
            if self.dirty { "放弃修改" } else { "返回" },
            false,
        );
        let body = Rect::new(x, y + 70., w, r.h - 70.);
        match self.page {
            Page::Column => self.draw_column(ui, body),
            Page::Projection => self.draw_projection(ui, body),
            Page::Filter => self.draw_filter(ui, body),
            Page::Switch | Page::Views => self.draw_switch(ui, body),
            _ => {}
        }
    }

    pub(super) fn pager(&self, ui: &mut Ui, x: f32, y: f32) {
        let size = self.page_size();
        if self.items().len() <= size {
            return;
        }
        if self.offset > 0 {
            ui.icon_button(
                Rect::new(x + 18., y - 2., 34., 34.),
                "prev",
                "chevron-left",
                "上一页",
            );
        }
        ui.center(
            Rect::new(x + 58., y, 63., 30.),
            &format!(
                "{} / {}",
                self.offset / size + 1,
                self.items().len().div_ceil(size)
            ),
            12.,
            theme::muted(),
        );
        if self.offset + size < self.items().len() {
            ui.icon_button(
                Rect::new(x + 127., y - 2., 34., 34.),
                "next",
                "chevron-right",
                "下一页",
            );
        }
    }

    fn draw_switch(&self, ui: &mut Ui, r: Rect) {
        let mut y = r.y;
        let views = self.page == Page::Views;
        if views {
            ui.field(
                Rect::new(r.x, y + 4., r.w, 37.),
                "name",
                "输入新名称，保存当前筛选、排序与分组",
                false,
            );
            let matches = self
                .items()
                .iter()
                .any(|v| v["id"] == self.view["id"] && v["name"] == ui.ctx.field("name"));
            ui.label(
                Rect::new(r.x, y + 48., r.w, 24.),
                if matches {
                    "同名保存将更新当前视图。另存请修改名称。"
                } else {
                    "选择已有视图，或者给当前视图命名后保存。"
                },
                13.,
                theme::muted(),
            );
            y += 85.;
        }
        for (index, item) in self
            .items()
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.page_size())
        {
            let row = Rect::new(r.x, y, r.w, 43.);
            let (id, label, selected) = if views {
                (
                    index.to_string(),
                    text(&item["name"]),
                    item["id"] == self.view["id"],
                )
            } else {
                (
                    text(&item["id"]).to_owned(),
                    text(&item["title"]),
                    item["id"] == self.table["id"],
                )
            };
            if selected || ui.hover(row) {
                ui.fill(
                    row,
                    if selected {
                        theme::tint()
                    } else {
                        theme::panel()
                    },
                    13.,
                );
            }
            ui.icon(
                Rect::new(r.x + 12., y + 13., 17., 17.),
                if selected {
                    "check"
                } else if views {
                    "filter"
                } else {
                    "table"
                },
                if selected {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
            ui.label(
                Rect::new(r.x + 40., y, r.w * 0.47 - 47., 43.),
                label,
                15.,
                theme::ink(),
            );
            let detail = if views {
                super::super::home::view_description(&self.table, item)
            } else {
                format!(
                    "{} 列   ·   {} 个视图",
                    list(&item["columns"]).len(),
                    list(&item["views"]).len()
                )
            };
            ui.right(
                Rect::new(r.x + r.w * 0.47, y, r.w * 0.53 - 15., 43.),
                &detail,
                12.,
                theme::muted(),
            );
            ui.hit(row, &format!("select:{id}"));
            y += 49.;
        }
        self.pager(ui, r.x, y + 10.);
    }

    fn draw_column(&self, ui: &mut Ui, r: Rect) {
        let x = r.x;
        let y = r.y;
        let title = |ui: &mut Ui, dy: f32, label: &str| {
            ui.bold(Rect::new(x, y + dy, r.w, 22.), label, 13., theme::ink())
        };
        title(ui, 0., "列名");
        ui.field(
            Rect::new(x, y + 26., r.w, 35.),
            "name",
            "例如 数量、单价、支出",
            false,
        );
        title(ui, 77., "数据类型");
        if self.fixed_field() {
            ui.label(
                Rect::new(x, y + 107., r.w, 28.),
                "账本基础字段使用固定类型",
                14.,
                theme::muted(),
            );
        } else {
            let allow_formula = self.draft.is_null() || self.draft["formula"].is_string();
            chips(
                ui,
                Rect::new(x, y + 106., r.w, 70.),
                "kind",
                &KINDS[..if allow_formula { 10 } else { 9 }],
                5,
            );
        }
        let numeric = matches!(ui.ctx.field("kind"), "money" | "number" | "formula");
        if numeric
            && !self.fixed_field()
            && (self.draft.is_null() || self.draft["formula"].is_string())
        {
            title(ui, 186., "行公式     用 [列名] 引用其他数值列");
            ui.field(
                Rect::new(x, y + 213., r.w, 35.),
                "formula",
                "例如 ROUND([数量] * [单价], 2)",
                false,
            );
        } else {
            ui.label(
                Rect::new(x, y + 201., r.w, 26.),
                "需要自动计算时，单独添加一个公式列即可。",
                13.,
                theme::muted(),
            );
        }
        title(ui, 273., "列底统计");
        chips(
            ui,
            Rect::new(x, y + 300., r.w, 70.),
            "summary",
            &SUMMARY[..if numeric { 9 } else { 5 }],
            5,
        );
        ui.label(
            Rect::new(x, y + 385., r.w, 26.),
            "统计会随筛选更新。金额按币种分别汇总。",
            13.,
            theme::muted(),
        );
    }

    fn draw_filter(&self, ui: &mut Ui, r: Rect) {
        let y = r.y;
        let x = r.x + 205.;
        let w = r.w - 205.;
        ui.bold(Rect::new(r.x, y, 182., 23.), "选择一列", 14., theme::ink());
        for (i, col) in self
            .items()
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(self.page_size())
        {
            let row = Rect::new(r.x, y + 34. + (i - self.offset) as f32 * 39., 180., 32.);
            chip(
                ui,
                row,
                &format!("choose:{i}"),
                text(&col["name"]),
                i == self.choice,
            );
        }
        self.pager(ui, r.x, y + 398.);
        let column = self
            .items()
            .get(self.choice)
            .map(|col| text(&col["name"]))
            .unwrap_or("");
        ui.bold(
            Rect::new(x, y, w, 23.),
            &format!("筛选方式   ·   {column}"),
            14.,
            theme::ink(),
        );
        chips(ui, Rect::new(x, y + 34., w, 100.), "op", OPS, 4);
        let op = ui.ctx.field("op");
        let hint = match op {
            "between" => "起点 .. 终点（含两端）",
            "in" => "请输入多个值，用逗号分隔",
            _ => "输入筛选值",
        };
        if !matches!(op, "isEmpty" | "notEmpty") {
            ui.field(Rect::new(x, y + 145., w - 102., 34.), "value", hint, false);
        }
        ui.button(
            Rect::new(x + w - 92., y + 145., 92., 34.),
            "append",
            "加入条件",
        );
        let any = self.draft["match"] == "any";
        chip(
            ui,
            Rect::new(x, y + 197., 82., 29.),
            "match:all",
            "同时满足",
            !any,
        );
        chip(
            ui,
            Rect::new(x + 88., y + 197., 82., 29.),
            "match:any",
            "满足任一",
            any,
        );
        ui.link(
            Rect::new(r.right() - 90., y + 195., 90., 30.),
            "reset-filters",
            "清空条件",
        );
        let filters = list(&self.draft["filters"]);
        let start = self.filter_page * FILTERS_PER_PAGE;
        for (i, f) in filters
            .iter()
            .enumerate()
            .skip(start)
            .take(FILTERS_PER_PAGE)
        {
            let yy = y + 237. + (i - start) as f32 * 29.;
            let caption =
                super::super::home::view_description(&self.table, &json!({"filters":[f]}));
            ui.label(Rect::new(x, yy, w - 53., 26.), &caption, 13., theme::ink());
            ui.link(
                Rect::new(r.right() - 50., yy, 50., 26.),
                &format!("drop-filter:{i}"),
                "移除",
            );
        }
        if filters.len() > FILTERS_PER_PAGE {
            if self.filter_page > 0 {
                ui.link(Rect::new(x, y + 322., 65., 26.), "filters-prev", "上一组");
            }
            ui.center(
                Rect::new(x + 70., y + 322., 110., 26.),
                &format!(
                    "条件  {} / {}",
                    self.filter_page + 1,
                    self.last_filter_page() + 1
                ),
                12.,
                theme::muted(),
            );
            if self.filter_page < self.last_filter_page() {
                ui.link(
                    Rect::new(x + 185., y + 322., 65., 26.),
                    "filters-next",
                    "下一组",
                );
            }
        }
        ui.bold(Rect::new(x, y + 356., w, 23.), "分组", 14., theme::ink());
        let group = text(&self.draft["groupBy"]);
        let current = self
            .items()
            .get(self.choice)
            .and_then(|col| col["id"].as_str())
            .unwrap_or("");
        let supports_month = self
            .items()
            .iter()
            .any(|c| c["kind"] == "date" && c["id"] == "date");
        for (i, (action, label, selected)) in [
            ("group:", "不分组", group.is_empty()),
            ("group:column", "按选中列", group == current),
            ("group:month", "按月", group == "month"),
            ("group:year", "按年", group == "year"),
        ]
        .into_iter()
        .take(if supports_month { 4 } else { 2 })
        .enumerate()
        {
            chip(
                ui,
                Rect::new(x + i as f32 * 94., y + 388., 88., 31.),
                action,
                label,
                selected,
            );
        }
    }
}
