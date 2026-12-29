//! 只使用当前笔记树快照查找父级。用户选择的是目标身份，不是路径文本或可变行号。
mod paint;

use super::*;
use crate::tree::Place;
use winit::keyboard::{Key, NamedKey};

const QUERY: &str = "destination.query";
const ROW: f32 = 45.;
const CAPACITY: usize = 8;

#[derive(Default)]
pub(super) struct Picker(Option<List>);

enum Choice {
    Cancel,
    Pick(usize),
}

struct List {
    source: Value,
    title: String,
    vault: Value,
    token: String,
    generation: u64,
    sync: Value,
    previous: String,
    places: Vec<Place>,
    found: Vec<usize>,
    offset: usize,
    selected: Option<usize>,
    residual: f32,
    drawn: bool,
}

impl List {
    fn search(&mut self, query: &str) {
        self.offset = 0;
        self.residual = 0.;
        self.drawn = false;
        self.found.clear();
        self.selected = None;
        let query = query.trim();
        if query.len() > 256 {
            return;
        }
        if query.is_empty() {
            self.found.extend(0..self.places.len());
            return;
        }
        let query = query.to_lowercase();
        let words = query
            .split(['/', '›'])
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>();
        if words.is_empty() {
            return;
        }
        let mut related = Vec::new();
        for (index, entry) in self.places.iter().enumerate() {
            let name = entry.label.to_lowercase();
            if name.contains(&query) {
                self.found.push(index);
            } else {
                let path = entry.trail.to_lowercase();
                if words
                    .iter()
                    .all(|&word| name.contains(word) || path.contains(word))
                {
                    related.push(index);
                }
            }
        }
        self.found.extend(related);
        self.selected = (!self.found.is_empty()).then_some(0);
    }

    fn visible(&self) -> std::ops::Range<usize> {
        self.offset..(self.offset + CAPACITY).min(self.found.len())
    }

    fn step(&mut self, direction: isize) {
        if self.found.is_empty() {
            return;
        }
        let next = self
            .selected
            .map_or(self.offset, |i| i.saturating_add_signed(direction))
            .min(self.found.len() - 1);
        self.selected = Some(next);
        self.offset = self.offset.clamp((next + 1).saturating_sub(CAPACITY), next);
        self.drawn = false;
    }

    fn input(&mut self, input: Input, ctx: &Ctx) -> Option<Choice> {
        match input {
            Input::Key(Key::Named(NamedKey::Escape), _) => return Some(Choice::Cancel),
            Input::Action(id) if id == "destination.cancel" => return Some(Choice::Cancel),
            Input::Change(id) if id == QUERY => self.search(ctx.field(QUERY)),
            Input::Key(Key::Named(NamedKey::ArrowDown), _) => self.step(1),
            Input::Key(Key::Named(NamedKey::ArrowUp), _) => self.step(-1),
            Input::Scroll(_, _, _, dy) => {
                self.residual += dy;
                let rows = (self.residual / 36.).trunc() as isize;
                self.residual -= rows as f32 * 36.;
                if rows != 0 {
                    self.offset = self
                        .offset
                        .saturating_add_signed(rows)
                        .min(self.found.len().saturating_sub(CAPACITY));
                    self.selected = None;
                    self.drawn = false;
                }
            }
            Input::Submit(id) if id == QUERY => {
                return self
                    .selected
                    .and_then(|i| self.found.get(i))
                    .copied()
                    .map(Choice::Pick);
            }
            Input::Action(id) if self.drawn && !ctx.form.composing() => {
                let index = id
                    .strip_prefix("destination.pick:")?
                    .parse::<usize>()
                    .ok()?;
                if self.found[self.visible()].contains(&index) {
                    return Some(Choice::Pick(index));
                }
            }
            _ => {}
        }
        None
    }
}

impl Picker {
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn cancel(&mut self, ctx: &mut Ctx) {
        if let Some(list) = self.0.take() {
            ctx.set(QUERY, "");
            if ctx.focused(QUERY) {
                let same = ctx.status["unlocked"] == true
                    && ctx.status["vaultId"] == list.vault
                    && ctx.generation() == list.generation;
                ctx.focus(if same { &list.previous } else { "" });
            }
        }
    }

    pub(super) fn invalidate(&mut self, ctx: &mut Ctx, tree: &SidebarTree) {
        if self.0.as_ref().is_some_and(|list| {
            ctx.status["unlocked"] != true
                || list.vault != ctx.status["vaultId"]
                || list.generation != ctx.generation()
                || list.sync != ctx.status["lastSync"]
                || !tree.tree_token(ctx).is_ok_and(|token| token == list.token)
        }) {
            self.cancel(ctx);
            ctx.error("目录已更新，请重新选择移动位置");
        }
    }
}

impl Shell {
    pub(super) fn tree_overlay(&self) -> bool {
        self.trash.modal() || self.destination.is_open()
    }

    pub(super) fn destination_action(&mut self, cmd: &str) -> Result<bool> {
        if let Some(at) = cmd.strip_prefix("tree.reset-order:") {
            let (source, _) = self.tree.move_source(&self.ctx, at.parse()?)?;
            self.reset_order(source)?;
            return Ok(true);
        }
        let (source, title) = if let Some(at) = cmd.strip_prefix("tree.move:") {
            self.tree.move_source(&self.ctx, at.parse()?)?
        } else if cmd == "document.move" {
            let note = self
                .panel
                .document_target()
                .filter(|n| self.ctx.open_note_id.as_deref() == Some(n.id.as_str()))
                .context("笔记已变更，请重新打开")?;
            let title = if note.label.trim().is_empty() {
                "未命名笔记".into()
            } else {
                note.label
            };
            (
                json!({"kind":note.kind,"id":note.id,"rev":note.rev,"path":note.path}),
                title,
            )
        } else {
            return Ok(false);
        };
        let token = self.tree.tree_token(&self.ctx)?.to_owned();
        let places = self.tree.destinations(&source);
        let mut list = List {
            source,
            title,
            token,
            places,
            vault: self.ctx.status["vaultId"].clone(),
            generation: self.ctx.generation(),
            sync: self.ctx.status["lastSync"].clone(),
            previous: self.ctx.form.active_id().to_owned(),
            found: Vec::new(),
            offset: 0,
            selected: None,
            residual: 0.,
            drawn: false,
        };
        list.search("");
        self.destination.0 = Some(list);
        self.ctx.set(QUERY, "");
        self.ctx.focus(QUERY);
        self.ctx.notice = None;
        self.surface.reset();
        Ok(true)
    }

    pub(super) fn destination_input(&mut self, event: Input) -> Result<()> {
        self.destination.invalidate(&mut self.ctx, &self.tree);
        let Some(list) = self.destination.0.as_mut() else {
            return Ok(());
        };
        let Some(input) = form::handle(&mut self.ctx, event)? else {
            return Ok(());
        };
        let Some(choice) = list.input(input, &self.ctx) else {
            return Ok(());
        };
        let selected = match choice {
            Choice::Cancel => None,
            Choice::Pick(index) => Some((list.source.clone(), list.places[index].item.clone())),
        };
        self.destination.cancel(&mut self.ctx);
        self.surface.reset();
        if let Some((source, target)) = selected {
            self.relocate(source, target, "inside")?;
        }
        Ok(())
    }
}
