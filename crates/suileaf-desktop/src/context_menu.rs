//! 窗口内的上下文菜单。先由实际命中的控件决定可用动作，执行时复核绑定。
//! 右击和悬停不读取剪贴板，也不在菜单中保存正文、选区或输入框值。
mod items;
#[cfg(test)]
mod tests;
mod view;

use crate::{navigation::SIDEBAR, tree::SidebarTree, ui::*};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, ModifiersState, NamedKey};

pub(crate) use items::Item;

pub(crate) enum Target {
    Editor {
        selected: bool,
        nonempty: bool,
        source: bool,
        table: Option<crate::editor::TableContext>,
        undo: bool,
        redo: bool,
    },
    TableCard {
        stamp: String,
    },
    Note {
        saved: bool,
        protected: bool,
        favorite: bool,
    },
}

enum Binding {
    Sidebar,
    Row(String),
    Field(String),
    Body,
}

#[derive(Default)]
pub(crate) struct Menu(Option<Popup>);

struct Popup {
    binding: Binding,
    vault: String,
    sync: Value,
    note: Option<String>,
    origin: (f32, f32),
    root: List,
    child: Option<List>,
    child_focus: bool,
    pointer: Option<(f32, f32)>,
    reveal_at: Option<Instant>,
}

#[derive(Default)]
struct List {
    items: Vec<Item>,
    active: Option<usize>,
    rect: Rect,
    offset: f32,
    max_scroll: f32,
}

impl Menu {
    pub(crate) fn is_open(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn close(&mut self) {
        self.0 = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open(
        &mut self,
        ctx: &mut Ctx,
        surface: &Surface,
        tree: &SidebarTree,
        panel: &mut dyn Panel,
        route: &Route,
        x: f32,
        y: f32,
    ) -> Result<()> {
        let previous = self.0.take();
        ctx.redraw();
        if ctx.busy()
            || ctx.status["unlocked"] != true
            || ctx.form.composing()
            || !(route.has_tree() || route.modal())
            || previous.is_some_and(|p| p.contains(x, y))
        {
            return Ok(());
        }
        let Some(vault) = ctx.status["vaultId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
        else {
            return Ok(());
        };
        let hit = surface.hits.at(x, y).map(String::as_str);
        let (binding, items) = if let Some(id) = hit.and_then(|s| s.strip_prefix("$field:")) {
            let Some((selected, nonempty, copyable)) = ctx.form.context(id, x) else {
                return Ok(());
            };
            (
                Binding::Field(id.to_owned()),
                items::clipboard(selected, nonempty, copyable),
            )
        } else if route.modal() {
            // 搜索与设置浮层只开放自身输入框，背景笔记树和编辑区不接受命令。
            return Ok(());
        } else if x < SIDEBAR {
            if let Some((stamp, items)) = tree.context_items(x, y) {
                (Binding::Row(stamp), items)
            } else {
                (Binding::Sidebar, items::sidebar())
            }
        } else if let Some(target) = panel.context(ctx, x, y)? {
            (Binding::Body, target.items())
        } else {
            return Ok(());
        };
        if items.iter().any(Item::enabled) {
            self.0 = Some(Popup {
                binding,
                vault,
                sync: ctx.status["lastSync"].clone(),
                note: ctx.open_note_id.clone(),
                origin: (x, y),
                root: List::new(items),
                child: None,
                child_focus: false,
                pointer: surface.pointer,
                reveal_at: None,
            });
        }
        Ok(())
    }

    /// 消费点按和键盘事件，关闭后仅向原控件投递一个经过复核的动作。
    pub(crate) fn event(
        &mut self,
        ctx: &mut Ctx,
        tree: &SidebarTree,
        input: Input,
    ) -> Result<Option<Input>> {
        let Some(mut popup) = self.0.take() else {
            return Ok(None);
        };
        ctx.redraw();
        if !popup.current(ctx) {
            return Ok(None);
        }
        // 快捷键已取到的内容原样转交，避免再次读取被其他程序更改的剪贴板。
        // 正文右键时若焦点还在未提交的标题框，不能把正文粘贴误交给该字段。
        if matches!(input, Input::Paste(_)) {
            let allowed = matches!(popup.binding, Binding::Field(_)) || !ctx.form.active();
            let paste = popup
                .root
                .items
                .iter()
                .any(|i| i.enabled() && i.action == "editor:paste");
            return Ok((allowed && paste).then_some(input));
        }
        let outcome = popup.event(input);
        let action = match outcome {
            Outcome::Keep => {
                self.0 = Some(popup);
                return Ok(None);
            }
            Outcome::Close => return Ok(None),
            Outcome::Send(action) => action,
        };
        match &popup.binding {
            Binding::Row(stamp) => {
                let (x, y) = popup.origin;
                if !tree.context_items(x, y).is_some_and(|(key, items)| {
                    key == *stamp && items.iter().any(|i| i.enabled() && i.action == action)
                }) {
                    bail!("目录已变化，请重新选择条目");
                }
            }
            Binding::Field(_) => {
                // 单行字段复用键盘通道，保持掩码禁止复制、粘贴校验和 Change 通知。
                let key = match action.as_str() {
                    "editor:cut" => "x",
                    "editor:copy" => "c",
                    "editor:paste" => "v",
                    "editor:selectAll" => "a",
                    _ => return Ok(None),
                };
                let mods = if cfg!(target_os = "macos") {
                    ModifiersState::SUPER
                } else {
                    ModifiersState::CONTROL
                };
                return Ok(Some(Input::Key(Key::Character(key.into()), mods)));
            }
            _ => {}
        }
        Ok(Some(Input::Action(action)))
    }

    pub(crate) fn draw(&mut self, ui: &mut Ui, area: Rect) {
        let Some(popup) = self.0.as_mut() else { return };
        if !popup.current(ui.ctx) {
            self.close();
            return;
        }
        ui.surface.tooltip = None;
        ui.surface.ime = None;
        ui.surface.text_area = None;
        ui.surface.tabs.clear();
        popup.draw(ui, area);
    }
}

enum Outcome {
    Keep,
    Close,
    Send(String),
}

impl Popup {
    fn current(&self, ctx: &Ctx) -> bool {
        ctx.status["unlocked"] == true
            && ctx.status["vaultId"] == self.vault
            && ctx.status["lastSync"] == self.sync
            && !ctx.busy()
            && ctx.open_note_id == self.note
            && !matches!(&self.binding,Binding::Field(id) if !ctx.focused(id))
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.root.rect.contains(x, y)
            || self
                .child
                .as_ref()
                .is_some_and(|list| list.rect.contains(x, y))
    }

    fn draw(&mut self, ui: &mut Ui, area: Rect) {
        let (x, y) = self.origin;
        self.root.place(area, Rect::new(x, y, 0., 0.), false);
        if self.pointer != ui.surface.pointer {
            self.pointer = ui.surface.pointer;
            self.hover();
        }
        if let Some(at) = self.reveal_at {
            if Instant::now() >= at {
                self.reveal(false);
            } else {
                ui.surface.schedule(at);
            }
        }
        self.root.draw(ui, false);
        if let Some(list) = self.child.as_mut()
            && let Some(at) = self.root.active
        {
            let row = self.root.row(at);
            list.place(
                area,
                Rect::new(self.root.rect.x, row.y, self.root.rect.w, row.h),
                true,
            );
            list.draw(ui, true);
        }
    }

    fn hide_child(&mut self) {
        self.child = None;
        self.child_focus = false;
        self.reveal_at = None;
    }

    fn reveal(&mut self, keyboard: bool) {
        self.reveal_at = None;
        if let Some(item) = self.root.selected()
            && !item.children.is_empty()
        {
            let mut list = List::new(item.children.clone());
            if keyboard {
                list.step(false);
            }
            self.child = Some(list);
            self.child_focus = keyboard;
        }
    }

    fn hover(&mut self) {
        let Some((x, y)) = self.pointer else {
            self.hide_child();
            self.root.active = None;
            return;
        };
        if let Some(list) = self.child.as_mut()
            && list.rect.contains(x, y)
        {
            self.child_focus = true;
            list.active = list.hit(x, y);
        } else if self.root.rect.contains(x, y) {
            let at = self.root.hit(x, y);
            if self.child.is_some() && at.is_none() {
                // 横穿圆角内边缘时保持子菜单，避免一移开父项就收起。
                return;
            }
            self.child_focus = false;
            if self.root.active != at {
                self.hide_child();
                self.root.active = at;
                if self
                    .root
                    .selected()
                    .is_some_and(|item| !item.children.is_empty())
                {
                    self.reveal_at = Some(Instant::now() + Duration::from_millis(140));
                }
            }
        } else if self.child.is_none() {
            self.root.active = None;
            self.reveal_at = None;
        }
    }

    fn focused(&mut self) -> &mut List {
        if self.child_focus
            && let Some(list) = self.child.as_mut()
        {
            return list;
        }
        &mut self.root
    }

    fn choose(&mut self, keyboard: bool) -> Outcome {
        let Some(item) = self.focused().selected() else {
            return Outcome::Keep;
        };
        if !item.children.is_empty() {
            self.reveal(keyboard);
            Outcome::Keep
        } else {
            Outcome::Send(item.action.clone())
        }
    }

    fn press(&mut self, x: f32, y: f32) -> Outcome {
        if let Some(list) = self.child.as_mut()
            && list.rect.contains(x, y)
        {
            self.child_focus = true;
            list.active = list.hit(x, y);
        } else if self.root.rect.contains(x, y) {
            self.hide_child();
            self.root.active = self.root.hit(x, y);
        } else {
            return Outcome::Close;
        }
        self.choose(false)
    }

    fn event(&mut self, event: Input) -> Outcome {
        match event {
            Input::Down(x, y, _) => return self.press(x, y),
            Input::Scroll(x, y, _, dy) => {
                if let Some(list) = self.child.as_mut()
                    && list.rect.contains(x, y)
                {
                    list.scroll(dy);
                } else if self.root.rect.contains(x, y) && self.root.max_scroll > 0. {
                    self.hide_child();
                    self.root.scroll(dy);
                }
            }
            Input::Key(Key::Named(key), mods) => match key {
                NamedKey::Escape => return Outcome::Close,
                NamedKey::ArrowLeft if self.child.is_some() => self.hide_child(),
                NamedKey::ArrowRight if !self.child_focus => self.reveal(true),
                NamedKey::Enter | NamedKey::Space => return self.choose(true),
                NamedKey::ArrowDown
                | NamedKey::ArrowUp
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::Tab => {
                    if !self.child_focus {
                        self.hide_child();
                    }
                    let list = self.focused();
                    if matches!(key, NamedKey::Home | NamedKey::End) {
                        list.active = None;
                    }
                    list.step(
                        matches!(key, NamedKey::ArrowUp | NamedKey::End)
                            || key == NamedKey::Tab && mods.shift_key(),
                    );
                }
                _ => {}
            },
            Input::Insert(s) if s == " " => return self.choose(true),
            Input::Key(Key::Character(ch), mods)
                if (if cfg!(target_os = "macos") {
                    mods.super_key()
                } else {
                    mods.control_key()
                }) && !mods.alt_key() =>
            {
                let key = ch.to_ascii_uppercase();
                let hint = match (cfg!(target_os = "macos"), mods.shift_key()) {
                    (true, false) => format!("⌘{key}"),
                    (true, true) => format!("⇧⌘{key}"),
                    (false, false) => format!("Ctrl+{key}"),
                    (false, true) => format!("Ctrl+Shift+{key}"),
                };
                if let Some(item) = self
                    .root
                    .items
                    .iter()
                    .flat_map(|i| std::iter::once(i).chain(i.children.iter()))
                    .find(|i| i.enabled() && i.shortcut == hint)
                {
                    return Outcome::Send(item.action.clone());
                }
            }
            _ => {}
        }
        Outcome::Keep
    }
}

impl List {
    fn new(items: Vec<Item>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }
    fn selected(&self) -> Option<&Item> {
        self.active
            .and_then(|i| self.items.get(i))
            .filter(|item| item.enabled())
    }

    fn step(&mut self, backward: bool) {
        let len = self.items.len();
        let mut next = self
            .active
            .unwrap_or_else(|| if backward { 0 } else { len.saturating_sub(1) });
        for _ in 0..len {
            next = if backward {
                (next + len - 1) % len
            } else {
                (next + 1) % len
            };
            if self.items[next].enabled() {
                self.active = Some(next);
                break;
            }
        }
    }
    fn scroll(&mut self, dy: f32) {
        if self.max_scroll > 0. {
            self.offset = (self.offset + dy).clamp(0., self.max_scroll);
            self.active = None;
        }
    }
}
