//! 全局搜索浮层只保存当前解锁会话的一次查询。串行存储线程执行匹配，
//! 输入框、方向键和关闭操作不等待查询完成。旧结果不能触发回车或覆盖新查询。
#[cfg(test)]
mod tests;
mod view;

use crate::ui::*;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};

const QUERY: &str = "palette.query";
const SCOPES: [(&str, &str); 4] = [
    ("all", "全部"),
    ("notes", "笔记"),
    ("journal", "日记"),
    ("favorite", "收藏"),
];
const ACTIONS: [(&str, &str, &str); 2] = [
    ("palette.new", "新建笔记", "write"),
    ("palette.today", "今天的日记", "calendar"),
];
const DEBOUNCE: Duration = Duration::from_millis(115);
const POLL: Duration = Duration::from_millis(14);

struct Pending {
    serial: u64,
    result: Receiver<Result<Value>>,
}

#[derive(Default)]
pub struct Palette {
    vault: String,
    generation: u64,
    sync: Value,
    serial: u64,
    scope: usize,
    searching: bool,
    due: Option<Instant>,
    pending: Option<Pending>,
    activate: bool,
    failure: Option<&'static str>,
    rows: Vec<Value>,
    cursor: usize,
    offset: usize,
    residual: f32,
    capacity: usize,
    viewport: Rect,
    pointer: Option<(f32, f32)>,
}

fn available(row: &Value) -> bool {
    row["kind"] == "note"
        && row["deleted"] != true
        && row["locked"] != true
        && row["conflict"] != true
        && row["id"].as_str().is_some_and(|v| !v.is_empty())
        && row["rev"].as_str().is_some_and(|v| !v.is_empty())
}

impl Palette {
    fn current(&self, ctx: &Ctx) -> bool {
        ctx.status["unlocked"] == true
            && ctx.status["vaultId"] == self.vault
            && self.generation == ctx.generation()
    }

    fn quick(&self) -> usize {
        if !self.searching && self.scope == 0 {
            ACTIONS.len()
        } else {
            0
        }
    }

    fn count(&self) -> usize {
        self.quick() + self.rows.len()
    }

    fn schedule(&mut self, ctx: &mut Ctx, delay: Duration) {
        self.serial = self.serial.wrapping_add(1);
        self.sync = ctx.status["lastSync"].clone();
        self.searching = !ctx.field(QUERY).trim().is_empty();
        self.failure = (ctx.field(QUERY).len() > 1024).then_some("搜索内容过长，请缩短后重试");
        self.due = self.failure.is_none().then(|| Instant::now() + delay);
        self.rows.clear();
        self.activate = false;
        self.cursor = 0;
        self.offset = 0;
        self.residual = 0.;
        ctx.redraw();
    }

    fn receive(&mut self, ctx: &mut Ctx) -> Result<()> {
        let Some(pending) = &self.pending else {
            return Ok(());
        };
        let serial = pending.serial;
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(anyhow!("笔记库连接中断")),
        };
        self.pending = None;
        // 字段内容和范围在回执到达前可能已经变化。即使用户又打回相同内容也丢弃旧回执。
        if serial != self.serial {
            return Ok(());
        }
        ctx.redraw();
        let Ok(Value::Array(rows)) = result else {
            self.failure = Some("暂时无法搜索");
            self.activate = false;
            return Ok(());
        };
        self.rows = rows.into_iter().filter(available).collect();
        if std::mem::take(&mut self.activate) && !self.rows.is_empty() {
            self.choose(ctx, self.cursor)?;
        }
        Ok(())
    }

    fn choose(&mut self, ctx: &mut Ctx, pos: usize) -> Result<()> {
        let Some(index) = pos.checked_sub(self.quick()) else {
            ctx.go(if pos == 0 {
                Route::New(None)
            } else {
                Route::Today
            });
            return Ok(());
        };
        let Some(row) = self.rows.get(index) else {
            // 用户可直接在最后一个字输入后回车，不需要再按一次。
            if self.due.is_some() || self.pending.is_some() {
                if self.due.is_some() {
                    self.due = Some(Instant::now());
                }
                self.activate = true;
            }
            return Ok(());
        };
        let id = row["id"].as_str().context("笔记已变化")?;
        let current = ctx.call(json!({"op":"metadata","id":id}));
        if current
            .as_ref()
            .is_ok_and(|meta| available(meta) && meta["id"] == id && meta["rev"] == row["rev"])
        {
            ctx.go(Route::Note(id.to_owned()));
        } else {
            self.schedule(ctx, Duration::ZERO);
            ctx.toast("笔记已变化，请重新选择");
        }
        Ok(())
    }

    fn key(&mut self, ctx: &mut Ctx, key: NamedKey) -> Result<()> {
        let step = self.capacity.max(1);
        self.cursor = match key {
            NamedKey::Enter => return self.choose(ctx, self.cursor),
            NamedKey::ArrowUp => self.cursor.saturating_sub(1),
            NamedKey::ArrowDown => self.cursor + 1,
            NamedKey::PageUp => self.cursor.saturating_sub(step),
            NamedKey::PageDown => self.cursor + step,
            _ => return Ok(()),
        }
        .min(self.count().saturating_sub(1));
        self.activate = false;
        self.residual = 0.;
        let index = self.cursor.saturating_sub(self.quick());
        self.offset = self.offset.clamp(index.saturating_sub(step - 1), index);
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        ctx.focus(QUERY);
        if let Some(which) = ACTIONS
            .iter()
            .take(self.quick())
            .position(|(key, ..)| id == *key)
        {
            return self.choose(ctx, which);
        }
        if let Some(id) = id.strip_prefix("palette.open:") {
            if let Some(index) = self.rows.iter().position(|v| v["id"] == id) {
                self.choose(ctx, index + self.quick())?;
            }
        } else if id == "palette.clear" || id == "palette.retry" {
            if id == "palette.clear" {
                ctx.set(QUERY, "");
            }
            self.schedule(ctx, Duration::ZERO);
        } else if let Some(id) = id.strip_prefix("palette.")
            && let Some(scope) = SCOPES.iter().position(|(k, _)| *k == id)
            && self.scope != scope
        {
            self.scope = scope;
            self.schedule(ctx, Duration::ZERO);
        }
        Ok(())
    }
}

impl Panel for Palette {
    fn enter(&mut self, ctx: &mut Ctx, _route: Route) -> Result<()> {
        self.vault = ctx.status["vaultId"]
            .as_str()
            .context("请先打开笔记库")?
            .to_owned();
        self.generation = ctx.generation();
        ctx.focus(QUERY);
        self.schedule(ctx, Duration::ZERO);
        self.pump(ctx)
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        *self = Self::default();
        ctx.clear_fields();
        Ok(())
    }

    fn blur(&mut self) {
        self.activate = false;
    }

    fn pump(&mut self, ctx: &mut Ctx) -> Result<()> {
        if !self.current(ctx) {
            self.leave(ctx)?;
            ctx.go(Route::Lock);
            return Ok(());
        }
        if self.sync != ctx.status["lastSync"] {
            self.schedule(ctx, Duration::ZERO);
        }
        self.receive(ctx)?;
        if self.pending.is_none() && self.due.is_some_and(|at| at <= Instant::now()) {
            self.due = None;
            match ctx.quick_find(&self.vault, ctx.field(QUERY), SCOPES[self.scope].0) {
                Ok(result) => {
                    self.pending = Some(Pending {
                        serial: self.serial,
                        result,
                    })
                }
                Err(_) => {
                    self.failure = Some("暂时无法搜索");
                    self.activate = false;
                    ctx.redraw();
                }
            }
        }
        Ok(())
    }

    fn wake_at(&self) -> Option<Instant> {
        if self.pending.is_some() {
            Some(Instant::now() + POLL)
        } else {
            self.due
        }
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        if !self.current(ctx) {
            return self.pump(ctx);
        }
        if self.sync != ctx.status["lastSync"] {
            self.schedule(ctx, Duration::ZERO);
        }
        match input {
            Input::Change(id) if id == QUERY => self.schedule(ctx, DEBOUNCE),
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Submit(id) if id == QUERY => self.choose(ctx, self.cursor)?,
            Input::Key(Key::Named(key), _) => self.key(ctx, key)?,
            Input::Scroll(x, y, _, dy) if self.viewport.contains(x, y) => {
                self.residual += dy;
                let step = (self.residual / 36.).trunc();
                self.residual -= step * 36.;
                self.offset = self
                    .offset
                    .saturating_add_signed(step as isize)
                    .min(self.rows.len().saturating_sub(self.capacity));
                if !self.rows.is_empty() && self.capacity > 0 {
                    let first = self.quick() + self.offset;
                    self.cursor = self
                        .cursor
                        .clamp(first, first + self.capacity - 1)
                        .min(self.count() - 1);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        self.paint(ui, area);
    }
}
