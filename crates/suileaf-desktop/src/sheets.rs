//! 表格笔记。正文引用、笔记树和内置收支表共用此面板。

mod configure;
pub(crate) use configure::new_table;
mod forms;
mod grid;
mod home;
mod records;
mod transfer;

use crate::theme;
use crate::ui::*;
use chrono::{Datelike, Local, Months, NaiveDate};
use uuid::Uuid;
use winit::keyboard::{Key, NamedKey};

fn income() -> Color {
    Color::hex(if theme::dark() { 0x74dabd } else { 0x087f67 })
}

fn expense() -> Color {
    Color::hex(if theme::dark() { 0xffaf8a } else { 0xb65a38 })
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Data,
    Switch,
    Record,
    Title,
    Column,
    Projection,
    Filter,
    Views,
    Transfer,
}

enum Request {
    Open(Route),
    Query {
        view: Value,
        changed_row: Option<String>,
    },
}

#[derive(Default)]
pub struct Sheets {
    page: Page,
    pending: Option<(String, Request)>,
    tables: Vec<Value>,
    table: Value,
    result: Value,
    view: Value,
    grid: grid::Grid,
    transfer: transfer::Transfer,
    // 表单与当前结果分开，未提交的编辑不受临时筛选影响。
    draft: Value,
    fields: Vec<(String, String, String)>,
    row_page: usize,
    dirty: bool,
    confirm_delete: bool,
    choice: usize,
    offset: usize,
    filter_page: usize,
    currency: usize,
    menu: bool,
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn month_bounds(day: NaiveDate, prev: bool) -> Result<(String, String)> {
    let first = day.with_day(1).context("日期不正确")?;
    let start = if prev {
        first
            .checked_sub_months(Months::new(1))
            .context("月份超出范围")?
    } else {
        first
    };
    let end = start
        .checked_add_months(Months::new(1))
        .and_then(|next| next.pred_opt())
        .context("月份超出范围")?;
    Ok((start.to_string(), end.to_string()))
}

fn all_dates(mut view: Value) -> Value {
    if let Some(filters) = view["filters"].as_array_mut() {
        filters.retain(|f| f["column"] != "date");
    }
    view
}

fn period(view: Value, day: NaiveDate, prev: bool) -> Result<Value> {
    let (a, b) = month_bounds(day, prev)?;
    let mut view = all_dates(view);
    let mut filters = list(&view["filters"]).to_vec();
    filters.push(json!({"column":"date","op":"between","value":[a,b]}));
    view["filters"] = json!(filters);
    view["match"] = json!("all");
    Ok(view)
}

fn sorted(mut view: Value, col: &str) -> Value {
    let mut keys = list(&view["sort"]).to_vec();
    if let Some(i) = keys.iter().position(|s| s["column"] == col) {
        if keys[i]["desc"] == true {
            keys.remove(i);
        } else {
            keys[i]["desc"] = json!(true);
        }
    } else {
        keys.push(json!({"column":col,"desc":false}));
    }
    view["sort"] = json!(keys);
    view
}

impl Panel for Sheets {
    fn blur(&mut self) {
        self.menu = false;
    }

    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        *self = Self::default();
        if matches!(&route, Route::Table(id) if id.is_empty()) {
            self.edit_title(ctx);
            return Ok(());
        }
        self.request(ctx, json!({"op":"tables"}), Request::Open(route))
    }

    fn suspend(&mut self, _ctx: &mut Ctx) -> Result<()> {
        if self.dirty {
            bail!("还有未提交的表格变更，请先保存或取消");
        }
        if self.transfer.busy() {
            bail!("正在处理文件，请稍候");
        }
        Ok(())
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.suspend(ctx)?;
        *self = Self::default();
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect) {
        let margin = ((area.w - 688.) * 0.5).clamp(20., 46.);
        let w = (area.w - margin * 2.).clamp(100., 1120.);
        let body = Rect::new(
            area.x + (area.w - w) * 0.5,
            area.y + 16.,
            w,
            (area.h - 36.).max(50.),
        );
        if self.table.is_null() && self.page != Page::Title {
            if self.pending.is_some() {
                ui.center(body, "正在打开表格笔记…", 15., theme::muted());
            } else {
                ui.pill(
                    Rect::new(body.x, body.y, 118., 36.),
                    "return-note",
                    "返回笔记",
                    false,
                );
                ui.center(body, "这篇表格笔记暂时无法打开", 15., theme::muted());
            }
            return;
        }
        match self.page {
            Page::Data | Page::Title => self.draw_home(ui, body),
            Page::Record => self.draw_record(ui, body),
            Page::Transfer => self.transfer.draw(ui, body, &self.table, &self.result),
            _ => self.draw_config(ui, body),
        }
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        if matches!(&input, Input::Action(id) if id == "tables.refresh-list") {
            self.tables = list(&ctx.call(json!({"op":"tables"}))?).to_vec();
            return Ok(());
        }
        if self.page == Page::Transfer {
            if let Some(table) = self.transfer.event(ctx, input, &self.table, &self.view)? {
                self.show(ctx, Page::Data);
                if !table.is_empty() {
                    ctx.go(Route::Table(table));
                }
            }
            return Ok(());
        }
        match input {
            Input::Done(token, result) => self.complete(ctx, token, result),
            _ if self.pending.is_some() => Ok(()),
            Input::Action(action) => self.dispatch(ctx, &action),
            Input::Change(_) => {
                self.dirty = true;
                self.confirm_delete = false;
                Ok(())
            }
            Input::Submit(_) => self.dispatch(ctx, "apply"),
            Input::Key(Key::Named(NamedKey::Escape), _) if self.menu => {
                self.menu = false;
                Ok(())
            }
            Input::Key(Key::Named(NamedKey::Escape), _) if self.page == Page::Title => {
                self.dispatch(ctx, "back")
            }
            Input::Key(Key::Named(NamedKey::Escape), _) if self.page != Page::Data => {
                if self.dirty {
                    bail!("请点取消放弃未保存的内容");
                }
                self.dispatch(ctx, "back")
            }
            Input::Key(Key::Character(key), mods) if mods.super_key() || mods.control_key() => {
                match key.to_lowercase().as_str() {
                    "s" if self.page != Page::Data => self.dispatch(ctx, "apply"),
                    "v" if self.page == Page::Data => {
                        let input = ctx.paste()?;
                        self.show(ctx, Page::Transfer);
                        self.transfer
                            .event(ctx, Input::Paste(input), &self.table, &self.view)?;
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            Input::Scroll(_, _, dx, dy) => {
                if self.menu {
                    self.menu = false;
                } else if self.page == Page::Data {
                    self.grid.scroll(dx, dy);
                } else if self.page == Page::Record && dy.abs() > 0. {
                    self.turn_record_page(ctx, dy > 0.);
                } else if dy.abs() > 0. {
                    let size = self.page_size();
                    self.shift(size, dy > 0.);
                }
                Ok(())
            }
            received @ (Input::Drop(_) | Input::Paste(_)) if self.page == Page::Data => {
                self.show(ctx, Page::Transfer);
                self.transfer
                    .event(ctx, received, &self.table, &self.view)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl Sheets {
    fn show(&mut self, ctx: &mut Ctx, page: Page) {
        self.page = page;
        self.menu = false;
        self.dirty = false;
        self.confirm_delete = false;
        self.choice = 0;
        self.offset = 0;
        self.filter_page = 0;
        self.row_page = 0;
        self.draft = Value::Null;
        self.fields.clear();
        self.transfer = transfer::Transfer::default();
        ctx.clear_fields();
    }

    fn request(&mut self, ctx: &mut Ctx, req: Value, kind: Request) -> Result<()> {
        let token = format!("sheets-{}", id());
        ctx.start(&token, req)?;
        self.pending = Some((token, kind));
        Ok(())
    }

    fn complete(&mut self, ctx: &mut Ctx, token: String, result: Result<Value>) -> Result<()> {
        if self
            .pending
            .as_ref()
            .is_none_or(|(current, _)| current != &token)
        {
            return Ok(());
        }
        let Some((_, kind)) = self.pending.take() else {
            return Ok(());
        };
        let result = result?;
        match kind {
            Request::Open(route) => {
                let selected = match &route {
                    Route::Table(id) => id.as_str(),
                    _ => "ledger",
                };
                self.tables = list(&result).to_vec();
                self.table = self
                    .tables
                    .iter()
                    .find(|t| t["id"] == selected)
                    .cloned()
                    .context("找不到此表，可能已删除或已加锁")?;
                self.view = if selected == "ledger" {
                    json!({"sort":[{"column":"date","desc":true}]})
                } else {
                    json!({})
                };
                if let Route::Ledger { date, note_id } = route {
                    let mut initial = json!({"date":date});
                    if let Some(note) = note_id.filter(|s| !s.is_empty()) {
                        let raw = ctx.call(json!({"op":"get","id":note}))?;
                        if raw["kind"] != "note" || raw["locked"] == true || raw["deleted"] == true
                        {
                            bail!("受保护的笔记无法关联到普通账本");
                        }
                        initial["noteId"] = json!(note);
                    }
                    self.edit_record(ctx, initial);
                    Ok(())
                } else {
                    self.query(ctx, self.view.clone(), None)
                }
            }
            Request::Query { view, changed_row } => {
                self.view = view;
                self.result = result;
                self.currency = 0;
                self.grid.set_sort(&self.view["sort"]);
                self.grid.refresh();
                self.show(ctx, Page::Data);
                if let Some(saved) = changed_row {
                    let visible = list(&self.result["rows"]).iter().any(|r| r["id"] == saved);
                    ctx.toast(if visible {
                        "记录已保存在本机"
                    } else {
                        "记录已保存，当前条件已将它筛除"
                    });
                }
                Ok(())
            }
        }
    }

    fn query(&mut self, ctx: &mut Ctx, view: Value, changed_row: Option<String>) -> Result<()> {
        let req = json!({"op":"query","tableId":self.table["id"],"view":view});
        self.request(ctx, req, Request::Query { view, changed_row })
    }

    fn refresh(&mut self, ctx: &mut Ctx, changed_row: Option<String>) -> Result<()> {
        // 写入成功后即关闭编辑页。查询重试时不能重发新增请求。
        self.show(ctx, Page::Data);
        self.result = Value::Null;
        self.query(ctx, self.view.clone(), changed_row)
    }

    fn dispatch(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        if action == "more" && self.page == Page::Data {
            self.menu = !self.menu;
            return Ok(());
        }
        self.menu = false;
        let close_draft = action == "back"
            && (self.page == Page::Title && self.table.is_null()
                || self.page == Page::Record
                    && self.draft["rev"].is_null()
                    && ctx.return_note.is_some());
        if close_draft || (action == "return-note" && self.page == Page::Data) {
            self.dirty = false;
            ctx.go(ctx
                .return_note
                .clone()
                .map(Route::Note)
                .unwrap_or(Route::Library));
            return Ok(());
        }
        if action == "back" {
            self.show(ctx, Page::Data);
            if self.result.is_null() {
                return self.query(ctx, self.view.clone(), None);
            }
            return Ok(());
        }
        if self.page == Page::Record {
            return self.record_action(ctx, action);
        }
        if self.page != Page::Data {
            return self.config_action(ctx, action);
        }
        let (op, arg) = action.split_once(':').unwrap_or((action, ""));
        match op {
            "reload" => {
                let route = self.table["id"]
                    .as_str()
                    .map(|s| Route::Table(s.into()))
                    .unwrap_or(Route::Sheets);
                ctx.go(route);
            }
            "refresh" => return self.query(ctx, self.view.clone(), None),
            "switch" => self.show(ctx, Page::Switch),
            "new-row" => self.edit_record(ctx, json!({})),
            "new-table" => ctx.go(Route::Table(String::new())),
            "title" => self.edit_title(ctx),
            "copy-link" => {
                let table = self.table["id"].as_str().context("请先保存表格笔记")?;
                ctx.copy(&format!("![[table:{table}]]"))?;
                ctx.toast("已复制表格笔记引用");
            }
            "transfer" => self.show(ctx, Page::Transfer),
            "grid" => self.grid.action(action),
            "currency" => self.currency = self.currency.wrapping_add(1),
            "note" => ctx.go(Route::Note(arg.into())),
            "row" => {
                // 读取原值以保留未投影列、原始数字和无效单元格，避免把计算结果当作原文写回。
                let original = ctx.call(json!({"op":"get","id":arg}))?;
                if original["kind"] != "row"
                    || original["tableId"] != self.table["id"]
                    || original["deleted"] == true
                    || original["locked"] == true
                {
                    bail!("此记录已变动，请刷新");
                }
                if original["conflict"] == true {
                    bail!("记录有多个版本，请先在冲突列表中核对");
                }
                self.edit_record(ctx, original)
            }
            "column" => self.edit_column(ctx, arg)?,
            "projection" => self.edit_projection(ctx),
            "views" => {
                self.show(ctx, Page::Views);
                ctx.set("name", text(&self.view["name"]));
            }
            "filter" => {
                self.show(ctx, Page::Filter);
                self.draft = self.view.clone();
                ctx.set("op", "eq");
                ctx.focus("value");
            }
            "clear" => return self.query(ctx, json!({}), None),
            "all-time" => return self.query(ctx, all_dates(self.view.clone()), None),
            "sort" => return self.query(ctx, sorted(self.view.clone(), arg), None),
            "month" | "prev-month" => {
                return self.query(
                    ctx,
                    period(
                        self.view.clone(),
                        Local::now().date_naive(),
                        op == "prev-month",
                    )?,
                    None,
                );
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_period_handles_leap_year_and_replaces_dates_only() -> Result<()> {
        let day = NaiveDate::parse_from_str("2024-03-31", "%F")?;
        let previous = period(
            json!({"filters":[{"column":"date"},{"column":"category"}]}),
            day,
            true,
        )?;
        assert_eq!(previous["filters"][0]["column"], "category");
        assert_eq!(
            previous["filters"][1]["value"],
            json!(["2024-02-01", "2024-02-29"])
        );
        assert_eq!(
            month_bounds(NaiveDate::parse_from_str("2024-01-01", "%F")?, true)?.0,
            "2023-12-01"
        );
        Ok(())
    }

    #[test]
    fn multi_sort_preserves_priority_and_can_be_removed() {
        let view = sorted(sorted(json!({}), "date"), "amount");
        let reversed = sorted(view, "date");
        assert_eq!(reversed["sort"][0]["desc"], true);
        assert_eq!(
            sorted(reversed, "date")["sort"],
            json!([{"column":"amount","desc":false}])
        );
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    use std::time::{Duration, Instant};

    fn settle(page: &mut Sheets, ctx: &mut Ctx) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while ctx.busy() {
            if let Some(reply) = ctx.poll() {
                page.event(ctx, reply)?;
            } else {
                if Instant::now() >= deadline {
                    bail!("表格查询未在时限内返回")
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    }

    #[test]
    fn table_note_uses_inline_title_and_keeps_the_referring_note() -> Result<()> {
        let sandbox = tempfile::tempdir()?;
        let mut ctx = Ctx::new(sandbox.path().join("vault"))?;
        ctx.call(json!({"op":"create","password":id()}))?;
        let source =
            ctx.call(json!({"op":"save","kind":"note","data":{"title":"读书摘录","body":""}}))?;
        ctx.return_note = Some(text(&source["id"]).to_owned());
        let mut page = Sheets::default();
        page.enter(&mut ctx, Route::Table(String::new()))?;
        assert!(ctx.focused("noteTitle"));
        assert!(!ctx.busy());
        assert!(page.dispatch(&mut ctx, "apply").is_err());
        ctx.set("noteTitle", "阅读清单");
        page.event(&mut ctx, Input::Submit("noteTitle".into()))?;
        let route = ctx.next.take().context("未打开新建的表格笔记")?;
        page.leave(&mut ctx)?;
        page.enter(&mut ctx, route)?;
        settle(&mut page, &mut ctx)?;
        assert_eq!(page.table["title"], "阅读清单");
        assert_eq!(page.table["columns"][0]["name"], "项目");
        let original = page.table.clone();
        page.dispatch(&mut ctx, "title")?;
        ctx.set("noteTitle", "今年的阅读清单");
        page.dispatch(&mut ctx, "apply")?;
        assert_eq!(page.table["id"], original["id"]);
        assert_ne!(page.table["rev"], original["rev"]);
        assert_eq!(page.table["title"], "今年的阅读清单");
        page.dispatch(&mut ctx, "return-note")?;
        assert_eq!(ctx.next, ctx.return_note.clone().map(Route::Note));
        page.leave(&mut ctx)?;
        ctx.call(json!({"op":"lock"}))?;
        Ok(())
    }

    #[test]
    fn record_filter_view_and_delete_roundtrip() -> Result<()> {
        let sandbox = tempfile::tempdir()?;
        let mut ctx = Ctx::new(sandbox.path().join("vault"))?;
        ctx.call(json!({"op":"create","password":id()}))?;
        ctx.refresh(false)?;
        let mut page = Sheets::default();
        page.enter(
            &mut ctx,
            Route::Ledger {
                date: "2024-02-29".into(),
                note_id: None,
            },
        )?;
        settle(&mut page, &mut ctx)?;
        assert_eq!(ctx.field("date"), "2024-02-29");
        ctx.set("amount", "6.70");
        ctx.set("category", "交通");
        page.event(&mut ctx, Input::Change("amount".into()))?;
        assert!(page.leave(&mut ctx).is_err());
        page.dispatch(&mut ctx, "apply")?;
        settle(&mut page, &mut ctx)?;
        assert_eq!(page.result["ledger"]["CNY"]["expense"], "6.70");
        let row = text(&page.result["rows"][0]["id"]).to_owned();
        page.dispatch(&mut ctx, "filter")?;
        page.dispatch(&mut ctx, "choose:2")?;
        ctx.set("value", "餐饮");
        page.dispatch(&mut ctx, "apply")?;
        settle(&mut page, &mut ctx)?;
        assert_eq!(page.result["visible"], 0);
        assert_eq!(page.result["total"], 1);
        assert_eq!(page.result["ledgerTotals"]["CNY"]["expense"], "6.70");
        page.dispatch(&mut ctx, "views")?;
        ctx.set("name", "只看餐饮");
        page.dispatch(&mut ctx, "apply")?;
        let saved = ctx.call(json!({"op":"tables"}))?;
        assert!(
            list(&saved[0]["views"])
                .iter()
                .any(|v| v["name"] == "只看餐饮")
        );
        page.dispatch(&mut ctx, "clear")?;
        settle(&mut page, &mut ctx)?;
        page.dispatch(&mut ctx, &format!("row:{row}"))?;
        assert_eq!(ctx.field("category"), "交通");
        page.dispatch(&mut ctx, "delete")?;
        assert!(page.confirm_delete);
        page.dispatch(&mut ctx, "confirm-delete")?;
        settle(&mut page, &mut ctx)?;
        assert_eq!(page.result["total"], 0);
        page.leave(&mut ctx)?;
        ctx.call(json!({"op":"lock"}))?;
        Ok(())
    }
}
