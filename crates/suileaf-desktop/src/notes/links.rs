//! 打字仅查询当前库。创建日期目标和插入正文均要求用户选中可见候选。
mod popup;
#[cfg(test)]
pub(super) mod tests;

use super::*;
use anyhow::ensure;
use std::sync::mpsc::{Receiver, TryRecvError};

struct Origin {
    vault: String,
    generation: u64,
    sync: Value,
    id: String,
    rev: String,
    edit: u64,
}

struct Trigger {
    start: usize,
    query: usize,
    caret: usize,
    end: usize,
}

#[derive(Default)]
pub(super) struct Links {
    serial: u64,
    origin: Option<Origin>,
    trigger: Option<Trigger>,
    due: Option<Instant>,
    // 只保留一个在途查询，不把长输入排成长队。
    pending: Option<(u64, Receiver<Result<Value>>)>,
    rows: Vec<Value>,
    selected: usize,
    bounds: Rect,
    outgoing: bool,
}

impl Links {
    pub(super) fn wake_at(&self) -> Option<Instant> {
        if self.pending.is_some() {
            Some(Instant::now() + Duration::from_millis(25))
        } else {
            self.due
        }
    }

    pub(super) fn completing(&self) -> bool {
        self.trigger.is_some()
    }

    pub(super) fn cancel_completion(&mut self) {
        if self.completing() {
            self.dismiss();
        }
    }

    pub(super) fn dismiss(&mut self) {
        *self = Self {
            serial: self.serial.wrapping_add(1),
            pending: self.pending.take(),
            ..Self::default()
        };
    }

    pub(super) fn loading(&self) -> bool {
        self.due.is_some() || self.pending.as_ref().is_some_and(|p| p.0 == self.serial)
    }

    pub(super) fn outgoing(&self) -> bool {
        self.outgoing
    }

    pub(super) fn counts(&self, visible: usize) -> (usize, usize) {
        if self.outgoing {
            (self.rows.len(), visible)
        } else {
            (visible, self.rows.len())
        }
    }
}

impl Notes {
    fn link_origin(&self, ctx: &Ctx) -> Origin {
        Origin {
            vault: s(&ctx.status, "vaultId").to_owned(),
            generation: ctx.generation(),
            sync: ctx.status["lastSync"].clone(),
            id: self.id().to_owned(),
            rev: self.rev().to_owned(),
            edit: self.editor.revision(),
        }
    }

    pub(super) fn current_links(&self, ctx: &Ctx) -> bool {
        ctx.status["unlocked"] == true
            && !self.locked()
            && self.retained_id.is_none()
            && self.pending.is_none()
            && self.links.origin.as_ref().is_some_and(|origin| {
                origin.vault == s(&ctx.status, "vaultId")
                    && origin.generation == ctx.generation()
                    && origin.sync == ctx.status["lastSync"]
                    && origin.id == self.id()
                    && origin.rev == self.rev()
                    && origin.edit == self.editor.revision()
            })
            && match &self.links.trigger {
                Some(t) => self.can_complete(ctx) && self.editor.caret() == t.caret,
                None => self.drawer == Drawer::Backlinks,
            }
    }

    /// 普通自动保存不会移动光标，已显示的候选可以继续选用。在途回执仍按原修订拒收。
    pub(super) fn links_saved(&mut self, ctx: &Ctx, note: &Value) {
        if self.links.completing()
            && !self.links.loading()
            && self.current_links(ctx)
            && let Some(origin) = &mut self.links.origin
        {
            origin.id = s(note, "id").to_owned();
            origin.rev = s(note, "rev").to_owned();
        }
    }

    pub(super) fn load_links(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(!self.locked(), "加锁笔记不参与双向链接索引");
        self.save(ctx, false)?;
        ensure!(!self.id().is_empty(), "先保存笔记即可查看双向链接");
        self.links.origin = Some(self.link_origin(ctx));
        self.links.due = Some(Instant::now());
        Ok(())
    }

    pub(super) fn show_direction(&mut self, outgoing: bool) {
        if self.drawer == Drawer::Backlinks
            && !self.links.loading()
            && self.links.outgoing != outgoing
        {
            self.selected = None;
            std::mem::swap(&mut self.items, &mut self.links.rows);
            self.offset = 0;
            self.links.outgoing = outgoing;
        }
    }

    fn receive_links(&mut self, response: Value) -> Result<()> {
        if self.links.completing() {
            self.links.rows = response
                .as_array()
                .context("未收到笔记候选")?
                .iter()
                .filter(|item| {
                    if item["create"] == true {
                        !s(item, "date").is_empty() && item["date"] != self.date()
                    } else {
                        !s(item, "id").is_empty() && item["id"] != self.id()
                    }
                })
                .cloned()
                .collect();
        } else {
            let collect = |key: &str| -> Result<Vec<Value>> {
                Ok(response[key]
                    .as_array()
                    .context("未收到双向链接")?
                    .iter()
                    .cloned()
                    .map(|mut row| {
                        row["hint"] = json!(popup::location(&row));
                        row
                    })
                    .collect())
            };
            self.items = collect("incoming")?;
            self.links.rows = collect("outgoing")?;
            self.show_direction(self.items.is_empty() && !self.links.rows.is_empty());
        }
        Ok(())
    }

    pub(super) fn pump_links(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.links.origin.is_some() && !self.current_links(ctx) {
            // 保存或同步可能改变草稿身份。丢弃旧列表，当前选区仍相同才重新查询。
            if self.links.completing() {
                let retry = self.links.origin.as_ref().is_some_and(|o| {
                    o.vault == s(&ctx.status, "vaultId")
                        && o.generation == ctx.generation()
                        && o.edit == self.editor.revision()
                });
                self.links.dismiss();
                if retry {
                    self.schedule_completion(ctx);
                }
            } else {
                self.dismiss(ctx);
            }
            ctx.redraw();
        }
        if let Some((serial, rx)) = &self.links.pending {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => Err(anyhow!("未收到笔记列表")),
                Ok(result) => result,
            };
            let fresh = *serial == self.links.serial;
            self.links.pending = None;
            if fresh {
                ctx.redraw();
                if let Err(error) = result.and_then(|value| self.receive_links(value)) {
                    if self.links.completing() {
                        self.links.dismiss();
                    } else {
                        self.dismiss(ctx);
                        return Err(error);
                    }
                }
            }
        }
        if !self.links.due.is_some_and(|t| Instant::now() >= t) || ctx.busy() {
            return Ok(());
        }
        self.links.due = None;
        let vault = &ctx.status["vaultId"];
        let req = if let Some(t) = &self.links.trigger {
            if popup::in_code(self.editor.text(), t.start) {
                self.links.dismiss();
                return Ok(());
            }
            let query = &self.editor.text()[t.query..t.caret];
            let mut req = json!({"op":"linkSuggestions","vaultId":vault,"query":query,
                "today":Local::now().date_naive().to_string()});
            if !self.id().is_empty() {
                req["excludeId"] = json!(self.id());
            }
            req
        } else {
            json!({"op":"noteLinks","vaultId":vault,"id":self.id(),"rev":self.rev()})
        };
        self.links.pending = Some((self.links.serial, ctx.request(req)?));
        Ok(())
    }

    /// Wiki 别名分隔符会在 Markdown 表格中产生多余的列。
    /// 使用同一个目标的行内链接，标题中的 Markdown 标点不参与解析。
    pub(super) fn reference_text(&self, row: &Value) -> Result<String> {
        let id = s(row, "id");
        ensure!(actions::internal_id(id), "未获取到有效的笔记链接");
        if !self.editor.in_table() {
            return Ok(s(row, "markdown").to_owned());
        }
        let mut title = String::new();
        for ch in s(row, "title").chars().take(180) {
            match ch {
                '|' => title.push('｜'),
                ch if ch.is_control() => title.push(' '),
                ch if ch.is_ascii_punctuation() => {
                    title.push('\\');
                    title.push(ch);
                }
                ch => title.push(ch),
            }
        }
        Ok(format!("[{title}](note://{id})"))
    }

    fn resolve_link(&self, ctx: &mut Ctx, target: &str) -> Result<Value> {
        let row = ctx.call(
            json!({"op":"resolveNoteLink", "vaultId":ctx.status["vaultId"],
            "target":target}),
        )?;
        ensure!(!s(&row, "id").is_empty(), "未找到可打开的笔记");
        Ok(row)
    }

    pub(super) fn checked_link(&self, ctx: &mut Ctx, item: &Value) -> Result<Value> {
        if self.drawer == Drawer::Backlinks {
            ensure!(self.current_links(ctx), "笔记列表已更新，请重新选择");
        }
        let row = self.resolve_link(ctx, s(item, "id"))?;
        ensure!(
            row["id"] == item["id"]
                && row["rev"] == item["rev"]
                && !s(&row, "rev").is_empty()
                && !s(&row, "markdown").is_empty(),
            "目标笔记已更新，请重新选择"
        );
        Ok(row)
    }

    pub(super) fn open_link(&self, ctx: &mut Ctx, target: &str) -> Result<()> {
        if target.contains("://")
            && !target.starts_with("note://")
            && !target.starts_with("suileaf://note/")
        {
            ctx.toast("外部链接默认不打开");
            return Ok(());
        }
        let row = self.resolve_link(ctx, target)?;
        ctx.go(Route::Note(s(&row, "id").to_owned()));
        Ok(())
    }
}
