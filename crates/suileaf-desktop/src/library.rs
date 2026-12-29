//! 文档库与日历共用一份轻量列表。所有读取都以当前已解锁库为界。
//! 同步完成、离开面板时失效旧缓存，搜索和日历不缓存独立锁内容。

mod browser;
mod calendar;
mod catalog;

use crate::theme;
use crate::ui::*;
pub(crate) use browser::fit;
use calendar::Calendar;
use catalog::{Entry, Scope, Tree};
use chrono::NaiveDate;
use winit::keyboard::{Key, NamedKey};

const QUERY: &str = "library.query";
const FETCH: &str = "library.fetch";
const FILTERS: [Scope; 4] = [Scope::All, Scope::Favorite, Scope::Journal, Scope::Locked];

#[derive(Default, Clone, Copy)]
enum Order {
    #[default]
    Recent,
    Date,
    Title,
}

#[derive(Default)]
pub struct Library {
    calendar: Calendar,
    on_calendar: bool,
    searching: bool,
    request: Option<String>,
    last_sync: Value,
    vault_id: Value,
    conflicts: usize,
    entries: Vec<Entry>,
    query: String,
    tree: Tree,
    scope: Scope,
    counts: [usize; 4],
    order: Order,
    results: Vec<usize>,
    cursor: Option<usize>,
    folders: Window,
    list: Window,
    failed: bool,
}

/// 可见行窗口。按完整行绘制，触控板产生的亚行位移保留到下一次滚动。
#[derive(Default)]
struct Window {
    area: Rect,
    capacity: usize,
    offset: usize,
    residual: f32,
}

impl Window {
    fn layout(&mut self, area: Rect, row: f32, count: usize) -> std::ops::Range<usize> {
        self.area = area;
        self.capacity = ((area.h / row).floor() as usize).max(1);
        self.offset = self.offset.min(count.saturating_sub(self.capacity));
        self.offset..(self.offset + self.capacity).min(count)
    }

    fn scroll(&mut self, delta: f32, row: f32, count: usize) {
        self.residual += delta;
        let amount = (self.residual / row).trunc() as isize;
        self.residual -= amount as f32 * row;
        self.offset = self
            .offset
            .saturating_add_signed(amount)
            .min(count.saturating_sub(self.capacity));
    }

    fn reveal(&mut self, cursor: usize) {
        let lower = cursor.saturating_sub(self.capacity.saturating_sub(1));
        self.offset = self.offset.clamp(lower, cursor);
        self.residual = 0.0;
    }
}

impl Library {
    fn fetch(&mut self, ctx: &mut Ctx, query: String) -> Result<()> {
        let request = if query.is_empty() {
            json!({"op":"list","kind":"note"})
        } else {
            json!({"op":"search","query":query})
        };
        self.last_sync = ctx.status["lastSync"].clone();
        self.vault_id = ctx.status["vaultId"].clone();
        self.failed = true;
        self.entries.clear();
        self.results.clear();
        self.counts = [0; 4];
        self.cursor = None;
        self.tree.folders.clear();
        self.tree.visible.clear();
        self.request = None;
        self.query.clone_from(&query);
        ctx.start(FETCH, request)?;
        self.request = Some(query);
        Ok(())
    }

    fn fetched(&mut self, data: Value, query: String) -> Result<()> {
        let rows = data.as_array().context("笔记列表响应无效，请重试。")?;
        let locked = !self.on_calendar && query.is_empty();
        self.conflicts = rows
            .iter()
            .filter(|r| r["kind"] == "note" && r["conflict"] == true)
            .count();
        self.entries = rows
            .iter()
            .filter_map(|row| Entry::for_search(row, locked, &query))
            .collect();
        self.query = query;
        self.failed = false;
        if self.on_calendar {
            self.calendar.update(&self.entries);
            return Ok(());
        }
        self.tree.build(&self.entries);
        self.tree
            .expanded
            .retain(|path| self.tree.folders.iter().any(|folder| &folder.path == path));
        if matches!(&self.scope, Scope::Folder(path) if !self.tree.folders.iter().any(|f| &f.path == path))
        {
            self.scope = Scope::All;
        }
        self.filtered();
        Ok(())
    }

    fn filtered(&mut self) {
        self.counts = std::array::from_fn(|n| {
            self.entries
                .iter()
                .filter(|e| FILTERS[n].matches(e))
                .count()
        });
        self.results = (0..self.entries.len())
            .filter(|&i| self.scope.matches(&self.entries[i]))
            .collect();
        let entries = &self.entries;
        let order = self.order;
        self.results.sort_unstable_by(|&a, &b| {
            let (a, b) = (&entries[a], &entries[b]);
            match order {
                Order::Recent => b.updated.cmp(&a.updated).then(b.date.cmp(&a.date)),
                Order::Date => b.date.cmp(&a.date).then(b.updated.cmp(&a.updated)),
                Order::Title => a.sort_key().cmp(b.sort_key()),
            }
            .then_with(|| a.id.cmp(&b.id))
        });
        self.cursor = None;
    }

    fn select(&mut self, scope: Scope) {
        self.scope = scope;
        self.filtered();
        self.list.reveal(0);
    }

    fn favorite(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        let Some(index) = self.entries.iter().position(|e| e.id == id && !e.locked) else {
            bail!("列表已变化，请重新选择笔记。");
        };
        let item = &self.entries[index];
        let record = ctx.call(json!({"op":"get","id":id}))?;
        let response = ctx.call(item.toggle_request(record)?)?;
        let saved = Entry::for_search(&response, false, &self.query)
            .filter(|v| v.id == id)
            .context("未能确认收藏状态。")?;
        ctx.toast(if saved.favorite {
            "已收藏"
        } else {
            "已取消收藏"
        });
        self.entries[index] = saved;
        self.filtered();
        Ok(())
    }

    fn search(&mut self, ctx: &mut Ctx) -> Result<()> {
        let query = ctx.field(QUERY).trim().to_owned();
        ctx.focus("");
        self.scope = Scope::All;
        self.list.reveal(0);
        self.folders.reveal(0);
        self.fetch(ctx, query)
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        match id {
            "notes.create" => ctx.go(Route::New(None)),
            "notes.conflicts" => ctx.go(Route::Conflicts),
            "notes.journal" => ctx.go(Route::Calendar),
            "notes.search" if ctx.field(QUERY).is_empty() && self.query.is_empty() => {
                ctx.focus(QUERY)
            }
            "notes.search" => self.search(ctx)?,
            "notes.reset" => {
                ctx.set(QUERY, "");
                self.search(ctx)?;
            }
            "notes.order" => {
                self.order = match self.order {
                    Order::Recent => Order::Date,
                    Order::Date => Order::Title,
                    Order::Title => Order::Recent,
                };
                self.select(self.scope.clone());
            }
            "notes.prev" | "notes.next" => {
                self.cursor = None;
                self.list.offset = if id == "notes.next" {
                    self.list.offset.saturating_add(self.list.capacity)
                } else {
                    self.list.offset.saturating_sub(self.list.capacity)
                };
            }
            _ => {
                let Some((action, argument)) = id.split_once(':') else {
                    return Ok(());
                };
                let index = argument.parse::<usize>().unwrap_or(usize::MAX);
                match action {
                    "scope" => {
                        if let Some(scope) = FILTERS.get(index) {
                            self.select(scope.clone())
                        }
                    }
                    "open" => {
                        if self.entries.iter().any(|entry| entry.id == argument) {
                            ctx.go(Route::Note(argument.to_owned()));
                        }
                    }
                    "star" => {
                        if let Err(error) = self.favorite(ctx, argument) {
                            self.fetch(ctx, self.query.clone())?;
                            return Err(error);
                        }
                    }
                    "folder" | "fold" => {
                        let Some(folder) = self.tree.folders.get(index) else {
                            return Ok(());
                        };
                        let path = folder.path.clone();
                        let branch = folder.branch;
                        if action == "folder" {
                            self.select(Scope::Folder(path.clone()));
                        }
                        if branch {
                            if action != "fold" || !self.tree.expanded.remove(&path) {
                                self.tree.expanded.insert(path);
                            }
                            self.tree.reveal();
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn key(&mut self, ctx: &mut Ctx, key: Key, command: bool) -> Result<()> {
        match key {
            Key::Character(ch) if command && ch.eq_ignore_ascii_case("f") => ctx.focus(QUERY),
            Key::Character(ch) if command && ch.eq_ignore_ascii_case("n") => {
                ctx.go(Route::New(None))
            }
            Key::Named(NamedKey::Escape)
                if !ctx.field(QUERY).is_empty() || !self.query.is_empty() =>
            {
                self.action(ctx, "notes.reset")?
            }
            Key::Named(NamedKey::Enter) => {
                if let Some(&index) = self.cursor.and_then(|i| self.results.get(i)) {
                    ctx.go(Route::Note(self.entries[index].id.clone()));
                }
            }
            Key::Named(direction) if !self.results.is_empty() => {
                let first = self.list.offset;
                let cursor = self.cursor.unwrap_or(first);
                let position = match direction {
                    NamedKey::ArrowDown => {
                        if self.cursor.is_none() {
                            first
                        } else {
                            cursor + 1
                        }
                    }
                    NamedKey::ArrowUp => cursor.saturating_sub(1),
                    NamedKey::PageDown => cursor + self.list.capacity,
                    NamedKey::PageUp => cursor.saturating_sub(self.list.capacity),
                    NamedKey::Home => 0,
                    NamedKey::End => self.results.len() - 1,
                    _ => return Ok(()),
                }
                .min(self.results.len() - 1);
                ctx.focus("");
                self.cursor = Some(position);
                self.list.reveal(position);
            }
            _ => {}
        }
        Ok(())
    }
}

impl Panel for Library {
    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        self.on_calendar = route == Route::Calendar;
        self.searching = route == Route::Search;
        if self.searching {
            ctx.focus(QUERY);
        }
        self.fetch(ctx, String::new())
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        ctx.clear_fields();
        *self = Self::default();
        Ok(())
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        if let Input::Done(token, result) = input {
            if token == FETCH
                && let Some(query) = self.request.take()
            {
                if ctx.status["unlocked"] != true || self.vault_id != ctx.status["vaultId"] {
                    *self = Self::default();
                    ctx.go(Route::Lock);
                    return Ok(());
                }
                if self.last_sync != ctx.status["lastSync"] {
                    return self.fetch(ctx, query);
                }
                self.fetched(result?, query)?;
            }
            return Ok(());
        }
        if self.request.is_some() {
            return Ok(());
        }
        if let Input::Action(id) = &input
            && id == "notes.refresh"
        {
            return self.fetch(ctx, self.query.clone());
        }
        if let Input::Tick = input
            && self.last_sync != ctx.status["lastSync"]
        {
            self.tree = Tree::default();
            ctx.redraw();
            return self.fetch(ctx, self.query.clone());
        }
        if self.failed {
            return Ok(());
        }
        if self.on_calendar {
            return self.calendar.event(ctx, input, &self.entries);
        }
        match input {
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Submit(id) if id == QUERY => self.search(ctx)?,
            Input::Scroll(x, y, _, dy) => {
                if self.folders.area.contains(x, y) {
                    self.folders
                        .scroll(dy, browser::BRANCH, self.tree.visible.len());
                } else {
                    self.list.scroll(dy, browser::ROW, self.results.len());
                    self.cursor = None;
                }
            }
            Input::Key(key, mods) => self.key(ctx, key, mods.control_key() || mods.super_key())?,
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if self.request.is_some() {
            ui.center(area, "正在读取笔记…", 15., theme::muted());
        } else if self.failed {
            ui.center(area, "未能读取笔记", 15., theme::red());
            ui.button(
                Rect::new(
                    area.x + area.w / 2. - 46.,
                    area.y + area.h / 2. + 26.,
                    92.,
                    34.,
                ),
                "notes.refresh",
                "重试",
            );
        } else if self.on_calendar {
            self.calendar.draw(ui, area, &self.entries);
        } else {
            self.browser(ui, area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_window_clamps_at_ends_and_after_filter() {
        let mut view = Window::default();
        let area = Rect::new(250., 120., 400., 350.);
        assert_eq!(view.layout(area, 70., 40), 0..5);
        view.scroll(35., 70., 40);
        view.scroll(36., 70., 40);
        assert_eq!(view.layout(area, 70., 40), 1..6);
        view.reveal(39);
        assert_eq!(view.layout(area, 70., 40), 35..40);
        assert_eq!(view.layout(area, 70., 1), 0..1);
        assert_eq!(view.layout(area, 70., 0), 0..0);
    }

    #[test]
    fn search_does_not_include_locked_or_deleted_rows() {
        let mut library = Library::default();
        let rows = json!([
            {"kind":"note","id":"normal","rev":"a","date":"2023-02-10","favorite":true},
            {"kind":"note","id":"removed","rev":"b","deleted":true},
            {"kind":"note","id":"sealed","rev":"c","locked":true},
            {"kind":"row","id":"r","rev":"d"},
            {"kind":"note","id":"conflicted","rev":"x","conflict":true}
        ]);
        library.fetched(rows.clone(), String::new()).unwrap();
        assert_eq!(library.counts, [2, 1, 1, 1]);
        assert_eq!(library.conflicts, 1);
        library.fetched(rows, "查询".to_owned()).unwrap();
        assert_eq!(library.counts, [1, 1, 1, 0]);
    }
}
