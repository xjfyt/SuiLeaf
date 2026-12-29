//! 桌面视图和字段编辑。临时条件只保存在当前面板，明确保存才创建或替换视图。

use super::*;

mod paint;
mod projection;

const FILTERS_PER_PAGE: usize = 3;

const KINDS: &[(&str, &str)] = &[
    ("text", "文本"),
    ("number", "数字"),
    ("money", "金额"),
    ("date", "日期"),
    ("month", "月份"),
    ("select", "单选"),
    ("multiSelect", "多选"),
    ("checkbox", "勾选"),
    ("attachment", "附件"),
    ("formula", "公式"),
];
const OPS: &[(&str, &str)] = &[
    ("eq", "等于"),
    ("ne", "不等于"),
    ("contains", "包含"),
    ("in", "多选"),
    ("gt", "大于"),
    ("gte", "至少"),
    ("lt", "小于"),
    ("lte", "至多"),
    ("between", "范围"),
    ("isEmpty", "空值"),
    ("notEmpty", "非空"),
];
const SUMMARY: &[(&str, &str)] = &[
    ("none", "不统计"),
    ("count", "总行数"),
    ("filled", "非空数"),
    ("empty", "空值数"),
    ("unique", "去重数"),
    ("sum", "求和"),
    ("average", "平均值"),
    ("min", "最小值"),
    ("max", "最大值"),
];

pub(super) fn op_name(code: &str) -> &'static str {
    OPS.iter()
        .find(|(id, _)| *id == code)
        .map(|(_, label)| *label)
        .unwrap_or_default()
}

pub(crate) fn new_table(title: &str, first: &str) -> Result<Value> {
    if title.trim().is_empty() {
        bail!("请输入标题")
    }
    let col = forms::column("c1", first, "text", "", "")?;
    Ok(json!({"title":title.trim(),"columns":[col],"views":[]}))
}

fn replace_column(table: &Value, definition: &Value) -> Result<Value> {
    let mut data = table.clone();
    // 使用共享解析器绑定旧名称，避免文本替换误改引用同名 ID 的公式。
    if list(&data["columns"])
        .iter()
        .any(|c| c["id"] == definition["id"] && c["name"] != definition["name"])
    {
        suileaf_tables::bind_formulas(&mut data)?;
    }
    let cols = data["columns"].as_array_mut().context("当前表格缺少列")?;
    if cols
        .iter()
        .any(|other| other["id"] != definition["id"] && other["name"] == definition["name"])
    {
        bail!("表中已有同名列")
    }
    if let Some(existing) = cols.iter_mut().find(|c| c["id"] == definition["id"]) {
        let old_computed = !existing["formula"].is_null();
        if old_computed == definition["formula"].is_null() {
            bail!("请在新列中添加表达式，原列的数据将保留")
        }
        let raw = existing.as_object_mut().context("列格式无效")?;
        raw.remove("formula");
        raw.remove("summary");
        raw.extend(definition.as_object().context("列定义无效")?.clone());
    } else {
        cols.push(definition.clone());
    }
    suileaf_tables::bind_formulas(&mut data)?;
    Ok(data)
}

impl Sheets {
    pub(super) fn edit_title(&mut self, ctx: &mut Ctx) {
        self.show(ctx, Page::Title);
        ctx.set("noteTitle", text(&self.table["title"]));
        ctx.focus("noteTitle");
    }

    fn save_title(&mut self, ctx: &mut Ctx) -> Result<()> {
        let title = ctx.field("noteTitle").trim();
        if title.is_empty() {
            bail!("请输入标题")
        }
        if self.table.is_null() {
            let data = new_table(title, "项目")?;
            let saved = ctx.call(json!({"op":"save","kind":"table","data":data}))?;
            let id = saved["id"]
                .as_str()
                .context("请在笔记树中查找新建的表格笔记")?;
            self.show(ctx, Page::Data);
            ctx.go(Route::Table(id.to_owned()));
        } else {
            if title != text(&self.table["title"]) {
                let mut changed = self.table.clone();
                changed["title"] = json!(title);
                self.write_table(ctx, &changed)?;
            }
            self.show(ctx, Page::Data);
        }
        Ok(())
    }

    pub(super) fn page_size(&self) -> usize {
        match self.page {
            Page::Filter => 9,
            Page::Switch => 8,
            Page::Projection => 7,
            _ => 6,
        }
    }

    fn items(&self) -> &[Value] {
        match self.page {
            Page::Switch => &self.tables,
            Page::Views => list(&self.table["views"]),
            Page::Filter | Page::Projection => list(&self.table["columns"]),
            _ => &[],
        }
    }

    pub(super) fn shift(&mut self, size: usize, next: bool) {
        let last = self.items().len().saturating_sub(1) / size * size;
        self.offset = if next {
            (self.offset + size).min(last)
        } else {
            self.offset.saturating_sub(size)
        };
    }

    pub(super) fn edit_column(&mut self, ctx: &mut Ctx, key: &str) -> Result<()> {
        let col = if key.is_empty() {
            Value::Null
        } else {
            list(&self.table["columns"])
                .iter()
                .find(|c| c["id"] == key)
                .cloned()
                .context("该列不存在")?
        };
        self.show(ctx, Page::Column);
        ctx.set("name", text(&col["name"]));
        ctx.set("kind", col["kind"].as_str().unwrap_or("text"));
        ctx.set("summary", col["summary"].as_str().unwrap_or("none"));
        ctx.set("formula", text(&col["formula"]));
        self.draft = col;
        ctx.focus("name");
        Ok(())
    }

    fn fixed_field(&self) -> bool {
        self.table["id"] == "ledger"
            && matches!(
                text(&self.draft["id"]),
                "amount" | "currency" | "date" | "category" | "direction" | "memo" | "noteId"
            )
    }

    fn write_table(&mut self, ctx: &mut Ctx, data: &Value) -> Result<()> {
        let mut req = json!({"op":"save","kind":"table","id":self.table["id"],"data":data});
        if self.table["rev"].is_string() {
            req["rev"] = self.table["rev"].clone();
        }
        let updated = ctx.call(req)?;
        if let Some(old) = self.tables.iter_mut().find(|t| t["id"] == updated["id"]) {
            *old = updated.clone();
        }
        self.table = updated;
        Ok(())
    }

    fn save_column(&mut self, ctx: &mut Ctx) -> Result<()> {
        let key = self.draft["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if ctx.field("kind") == "date"
                    && !list(&self.table["columns"])
                        .iter()
                        .any(|c| c["id"] == "date")
                {
                    "date".into()
                } else {
                    format!("c{}", id())
                }
            });
        let formula = if self.fixed_field() {
            ""
        } else {
            ctx.field("formula")
        };
        let def = forms::column(
            &key,
            ctx.field("name"),
            ctx.field("kind"),
            formula,
            ctx.field("summary"),
        )?;
        let data = replace_column(&self.table, &def)?;
        self.write_table(ctx, &data)?;
        if self.draft.is_null()
            && let Some(visible) = self.view["columns"].as_array_mut()
            && !visible.is_empty()
        {
            visible.push(json!(key));
        }
        if let Some(s) = self.view["summaries"].as_object_mut() {
            s.remove(&key);
        }
        ctx.toast("列设置已保存");
        self.refresh(ctx, None)
    }

    fn save_view(&mut self, ctx: &mut Ctx) -> Result<()> {
        let name = ctx.field("name").trim();
        if name.is_empty() {
            bail!("请填写视图名称")
        }
        let mut table = self.table.clone();
        let mut view = self.view.clone();
        let mut views = list(&table["views"]).to_vec();
        view["name"] = json!(name);
        if let Some(existing) = views.iter_mut().find(|v| v["name"] == name) {
            if existing["id"] != view["id"] || !view["id"].is_string() {
                bail!("视图名称已使用，请换一个名称")
            }
            *existing = view.clone();
        } else {
            view["id"] = json!(id());
            views.push(view.clone());
        }
        table["views"] = json!(views);
        suileaf_tables::validate_table(&table)?;
        self.write_table(ctx, &table)?;
        self.view = view;
        self.show(ctx, Page::Data);
        ctx.toast("视图已保存");
        Ok(())
    }

    fn add_filter(&mut self, ctx: &mut Ctx) -> Result<()> {
        let col = self.items().get(self.choice).context("请选择一列")?;
        let next = forms::filter_for(col, ctx.field("op"), ctx.field("value"))?;
        let mut filters = list(&self.draft["filters"]).to_vec();
        filters.push(next);
        let mut candidate = self.draft.clone();
        candidate["filters"] = json!(filters);
        suileaf_tables::query(&self.table, &[], &candidate)?;
        self.draft = candidate;
        self.filter_page = self.last_filter_page();
        self.dirty = true;
        ctx.set("op", "eq");
        ctx.set("value", "");
        Ok(())
    }

    fn last_filter_page(&self) -> usize {
        list(&self.draft["filters"]).len().saturating_sub(1) / FILTERS_PER_PAGE
    }

    fn filter_action(&mut self, ctx: &mut Ctx, op: &str, arg: &str) -> Result<()> {
        match op {
            "choose" => {
                self.choice = arg.parse()?;
                ctx.focus("value");
                return Ok(());
            }
            "op" => {
                ctx.set("op", arg);
                if matches!(arg, "isEmpty" | "notEmpty") {
                    ctx.set("value", "");
                }
            }
            "append" => self.add_filter(ctx)?,
            "reset-filters" => {
                self.draft["filters"] = json!([]);
                self.filter_page = 0;
                ctx.set("value", "");
                ctx.set("op", "eq");
            }
            "filters-next" => {
                self.filter_page = (self.filter_page + 1).min(self.last_filter_page());
                return Ok(());
            }
            "filters-prev" => {
                self.filter_page = self.filter_page.saturating_sub(1);
                return Ok(());
            }
            "drop-filter" => {
                let index = arg.parse::<usize>()?;
                if let Some(items) = self.draft["filters"].as_array_mut()
                    && index < items.len()
                {
                    items.remove(index);
                }
                self.filter_page = self.filter_page.min(self.last_filter_page());
            }
            "match" => self.draft["match"] = json!(arg),
            "group" => {
                let by = match arg {
                    "column" => self.items().get(self.choice).context("请选择一列")?["id"].clone(),
                    "" => Value::Null,
                    _ => json!(arg),
                };
                self.draft["groupBy"] = by;
            }
            "apply" => {
                if !ctx.field("value").is_empty()
                    || matches!(ctx.field("op"), "isEmpty" | "notEmpty")
                {
                    self.add_filter(ctx)?;
                }
                return self.query(ctx, self.draft.clone(), None);
            }
            _ => return Ok(()),
        }
        self.dirty = true;
        Ok(())
    }

    pub(super) fn config_action(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        let (op, arg) = action.split_once(':').unwrap_or((action, ""));
        if matches!(op, "prev" | "next") {
            self.shift(self.page_size(), op == "next");
            return Ok(());
        }
        match (self.page, op) {
            (Page::Switch, "select") => ctx.go(Route::Table(arg.to_owned())),
            (Page::Views, "select") => {
                let view = self
                    .items()
                    .get(arg.parse::<usize>()?)
                    .cloned()
                    .context("请选择一个视图")?;
                self.query(ctx, view, None)?;
            }
            (Page::Views, "apply") => self.save_view(ctx)?,
            (Page::Filter, _) => self.filter_action(ctx, op, arg)?,
            (Page::Projection, _) => self.projection_action(ctx, op, arg)?,
            (Page::Title, "apply") => self.save_title(ctx)?,
            (Page::Column, "kind") if !self.fixed_field() => {
                ctx.set("kind", arg);
                if !matches!(arg, "formula" | "money" | "number") {
                    ctx.set("formula", "");
                    if matches!(ctx.field("summary"), "sum" | "average" | "min" | "max") {
                        ctx.set("summary", "none");
                    }
                }
                self.dirty = true;
            }
            (Page::Column, "summary") => {
                ctx.set("summary", arg);
                self.dirty = true;
            }
            (Page::Column, "apply") => self.save_column(ctx)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn column_rename_preserves_extensions_and_links_formula_by_id() -> Result<()> {
        let table = json!({"columns":[{"id":"q","name":"数量","kind":"number","extension":"keep"},
        {"id":"f","name":"小计","kind":"formula","formula":"[数量]*2"}]});
        let column = forms::column("q", "份数", "number", "", "sum")?;
        let revised = replace_column(&table, &column)?;
        assert_eq!(revised["columns"][0]["extension"], "keep");
        assert_eq!(revised["columns"][1]["formula"], "[q]*2");
        assert_eq!(table["columns"][1]["formula"], "[数量]*2");
        Ok(())
    }

    #[test]
    fn cannot_convert_manual_values_to_computed_on_save() -> Result<()> {
        let table = new_table("核对", "名称")?;
        let def = forms::column("c1", "名称", "formula", "1", "")?;
        assert!(replace_column(&table, &def).is_err());
        Ok(())
    }
}
