//! 本地日记与普通笔记共享的编辑页。窗口切换前同步确认本机已落盘。
//! 只有保存回执可前移修订基线，任何错误都不会清空当前编辑器。
mod actions;
mod assets;
mod card;
mod hierarchy;
mod history;
mod insert_table;
mod links;
mod media;
mod panels;
mod session;
mod table;
mod template;
#[cfg(test)]
mod tests;
mod view;

use crate::{context_menu::Target, editor::Editor, ui::*};
use chrono::{Local, NaiveDate};
pub(crate) use history::ReadingPosition;
use std::time::{Duration, Instant};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use zeroize::Zeroizing;

#[derive(Default, Copy, Clone, Eq, PartialEq)]
enum Drawer {
    #[default]
    None,
    More,
    Insert,
    Details,
    Format,
    History,
    Attachments,
    Protect,
    ProtectCopy,
    Unprotect,
    Delete,
    Review,
    Outline,
    References,
    Backlinks,
    SaveFailed,
}

#[derive(Default)]
pub struct Notes {
    editor: Editor,
    links: links::Links,
    table_size: table::Size,
    new_table: Option<insert_table::Draft>,
    template: template::DailyTemplate,
    // 仅打开时保存原始元数据，正文由 Editor 持有。关闭锁定后仅 retained_id 有值。
    note: Value,
    // 目录树指定的起始路径本身不构成一次编辑。
    draft_path: String,
    // 新建时固定父文档修订。刷新导航标签不能替用户确认一个后来变动的父文档。
    draft_parent_rev: String,
    parents: Vec<(String, String)>,
    projected_path: Option<String>,
    icon_rect: Rect,
    editing_title: bool,
    retained_id: Option<String>,
    password: Option<Zeroizing<String>>,
    drawer: Drawer,
    // 当前面板可见条目，离开抽屉即清理。
    items: Vec<Value>,
    reference_options: Vec<Value>,
    offset: usize,
    page_size: usize,
    selected: Option<usize>,
    saved_revision: u64,
    last_sync: Value,
    changed: Option<Instant>,
    failed: bool,
    pending: Option<Pending>,
    body: Rect,
    dragging: bool,
    last_click: Option<(Instant, f32, f32, u8)>,
    preview_bytes: usize,
    skipped_previews: usize,
    composing: bool,
    character_count: usize,
    last_counted: u64,
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

impl Notes {
    fn id(&self) -> &str {
        s(&self.note, "id")
    }
    fn rev(&self) -> &str {
        s(&self.note, "rev")
    }
    fn date(&self) -> &str {
        s(&self.note, "date")
    }
    fn locked(&self) -> bool {
        self.password.is_some()
    }
    fn dirty(&self) -> bool {
        self.changed.is_some() || self.saved_revision != self.editor.revision()
    }
    fn querying(&self) -> bool {
        self.editor.is_filtering() || self.editor.is_searching()
    }
}

struct Pending {
    token: String,
    id: String,
    rev: String,
    protected: bool,
    vault_id: String,
    editor_revision: u64,
    command: Operation,
}
enum Operation {
    CreateProtected,
    Unlock(Zeroizing<String>),
    History,
    Restore,
    Protect,
    Unprotect,
    Delete,
}

impl Panel for Notes {
    fn document_target(&self) -> Option<DocumentTarget> {
        (!self.locked() && !self.id().is_empty() && !self.rev().is_empty()).then(|| {
            DocumentTarget {
                kind: "note",
                id: self.id().to_owned(),
                rev: self.rev().to_owned(),
                path: self.display_path().to_owned(),
                label: s(&self.note, "title").chars().take(100).collect(),
            }
        })
    }

    fn prepare_trash(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.drawer == Drawer::More {
            self.dismiss(ctx);
        } else if self.drawer != Drawer::None {
            bail!("请先处理当前笔记面板中的操作");
        }
        self.suspend(ctx)
    }

    fn sensitive(&self) -> bool {
        self.locked()
            || (self.failed && self.template_preview())
            || matches!(
                self.drawer,
                Drawer::Protect | Drawer::ProtectCopy | Drawer::Unprotect
            )
    }

    fn pump(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.pump_links(ctx)
    }

    fn wake_at(&self) -> Option<Instant> {
        self.links.wake_at()
    }

    fn blur(&mut self) {
        self.links.cancel_completion();
        self.dragging = false;
        self.editor.cancel_column_drag();
        // 调用 preedit 会请求下一帧跟随光标。未组词时保持手动滚动的阅读位置。
        if self.composing || self.editor.composing() {
            self.composing = false;
            self.editor.preedit("");
        }
    }

    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        self.open(ctx, route)
    }

    fn table_titles(&mut self, titles: Option<&crate::tree::TableTitles>) {
        self.editor.set_table_titles(titles);
    }

    fn sidebar_changed(&mut self, ctx: &mut Ctx) {
        self.refresh_parents(ctx);
    }

    fn context(&mut self, ctx: &mut Ctx, x: f32, y: f32) -> Result<Option<Target>> {
        if self.pending.is_some()
            || self.retained_id.is_some()
            || !self.note.is_object()
            || self.drawer != Drawer::None
            || self.editor.has_menu()
            || self.composing
            || self.editor.composing()
            || ctx.form.composing()
            || ctx.busy()
            || ctx.status["unlocked"] != true
        {
            return Ok(None);
        }
        self.links.cancel_completion();
        self.dragging = false;
        self.editor.cancel_column_drag();
        self.last_click = None;
        if !self.body.contains(x, y) {
            return Ok(Some(Target::Note {
                saved: !self.id().is_empty(),
                protected: self.locked(),
                favorite: self.note["favorite"] == true,
            }));
        }
        if !self.editor.prepare_context(x, y) {
            return Ok(None);
        }
        if let Some(card) = self.card_menu(x, y) {
            return Ok(Some(card));
        }
        Ok(Some(Target::Editor {
            selected: !self.editor.selection().is_empty(),
            nonempty: !self.editor.text().is_empty(),
            source: self.editor.is_source(),
            table: self.editor.table_context(),
            undo: self.editor.can_undo(),
            redo: self.editor.can_redo(),
        }))
    }

    fn suspend(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.pending.is_some() {
            bail!("请等待当前操作结束");
        }
        if self.composing || self.editor.composing() || ctx.form.composing() {
            bail!("请先完成输入法组词");
        }
        if matches!(self.drawer, Drawer::Protect | Drawer::ProtectCopy)
            && self.dirty()
            && !self.locked()
        {
            bail!("请先完成加锁，或关闭密码面板并保留普通笔记");
        }
        self.links.cancel_completion();
        self.dragging = false;
        self.editor.cancel_column_drag();
        self.last_click = None;
        // 弹出搜索或设置时仍保留原输入框、选区和滚动位置。确认保存后才允许切换。
        if self.editing_title {
            let title = Zeroizing::new(ctx.field("noteTitle").to_owned());
            self.rename(ctx, &title)?;
        }
        if self.drawer == Drawer::Details && self.details_changed(ctx) {
            self.stage_details(ctx)?;
        }
        self.save(ctx, false)
    }

    fn resume(&mut self, ctx: &mut Ctx) -> Result<()> {
        // 弹层可能改动回收站或处理冲突，即使 lastSync 不变也要复核。
        if (!self.id().is_empty() || self.template_preview()) && !self.dirty() {
            self.refresh_clean(ctx)?;
        }
        self.refresh_parents(ctx);
        self.refresh_drawer(ctx)
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.leave_for_history(ctx).map(drop)
    }

    fn leave_for_history(&mut self, ctx: &mut Ctx) -> Result<Option<ReadingPosition>> {
        // 已结束的页面只保留提交过的内容，不将候选文本写入库。
        if self.composing || self.editor.composing() {
            self.blur();
        }
        self.suspend(ctx)?;
        let position = self.reading_position(ctx);
        ctx.clear_fields();
        // 桌面会话在 leave 后收走新创建的 ID，以便从设置等页面返回这篇笔记。
        *self = Self::default();
        Ok(position)
    }

    fn restore_position(&mut self, position: ReadingPosition) {
        self.restore_reading_position(position);
    }

    fn history_blocked(&self) -> bool {
        self.composing
            || self.editor.composing()
            || self.pending.is_some()
            || self.editor.has_menu()
            || self.dragging
            || self.drawer != Drawer::None
            || self.links.completing()
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if self.retained_id.is_some() {
            self.draw_locked(ui, area);
        } else if self.note.is_object() && self.drawer != Drawer::None {
            let pointer = ui.surface.pointer.take();
            self.draw_note(ui, area);
            ui.surface.pointer = pointer;
            ui.surface.tooltip = None;
            self.draw_drawer(ui, area);
        } else if self.note.is_object() {
            self.draw_note(ui, area);
        } else {
            ui.center(
                area,
                "笔记不可用，请从目录重新打开",
                15.,
                crate::theme::muted(),
            );
        }
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        if let Input::Done(token, result) = input {
            return self.finish(ctx, &token, result);
        }
        if self.pending.is_some() {
            return Ok(());
        }
        if self.retained_id.is_some() {
            return match input {
                Input::Action(id) | Input::Submit(id)
                    if id == "unlockNote" || id == "notePassword" =>
                {
                    self.unlock(ctx)
                }
                Input::Action(id) if id == "library" => {
                    ctx.go(Route::Library);
                    Ok(())
                }
                Input::Action(id) if id == "ledger" => {
                    ctx.toast("加锁笔记无法关联新账目");
                    Ok(())
                }
                Input::Rename(_) => bail!("请先解锁本篇，再单击标题改名"),
                _ => Ok(()),
            };
        }
        if !self.note.is_object() {
            return Ok(());
        }
        if let Input::Icon(icon) = input {
            return self.set_icon(ctx, &icon);
        }
        if self.editing_title {
            match &input {
                // 弹层会恢复标题输入与选区，不抢先落盘仍在命名的草稿。
                Input::Action(id) if id == "pickIcon" => return self.action(ctx, id),
                Input::Key(Key::Named(NamedKey::Escape), _) => {
                    return self.finish_title(ctx, false);
                }
                Input::Key(Key::Character(ch), mods)
                    if (mods.control_key() || mods.super_key()) && ch.eq_ignore_ascii_case("s") =>
                {
                    return self.finish_title(ctx, true);
                }
                Input::Submit(id) if id == "noteTitle" => return self.finish_title(ctx, true),
                // 属于输入框的字符已由 form::handle 消费。余下的字符属于正文，
                // 例如目录编辑结束后直接打字，必须先结束标题编辑再完整地转交。
                Input::Down(..)
                | Input::Drop(_)
                | Input::Action(_)
                | Input::Insert(_)
                | Input::Paste(_)
                | Input::Preedit(_) => self.finish_title(ctx, true)?,
                Input::Rename(_) => bail!("请先结束当前标题编辑"),
                _ => return Ok(()),
            }
        }
        let before = self.editor.revision();
        let typing = matches!(
            input,
            Input::Insert(_) | Input::Key(Key::Named(NamedKey::Backspace | NamedKey::Delete), _)
        );
        if self.handle_completion(ctx, &input)? {
            return Ok(());
        }
        match input {
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Rename(title) => {
                if self.locked() {
                    bail!("请单击正文上方的标题修改加锁笔记名称");
                }
                if self.drawer != Drawer::None {
                    bail!("请先关闭当前面板再改名");
                }
                self.rename(ctx, &title)?;
            }
            Input::Submit(id) => self.submit(ctx, &id)?,
            Input::Change(id) if id == "refQuery" && self.drawer == Drawer::References => {
                self.filter_references(ctx.field("refQuery"));
            }
            Input::Tick => self.tick(ctx)?,
            Input::Scroll(x, y, dx, dy) => self.scroll(x, y, dx, dy),
            Input::Key(key, mods) => self.key(ctx, &key, mods)?,
            _ if self.drawer != Drawer::None => {}
            Input::Insert(text) => {
                self.composing = false;
                self.editor.insert(&text);
            }
            Input::Preedit(text) => {
                self.composing = !text.is_empty();
                self.editor.preedit(&text);
            }
            Input::Paste(text) => self.editor.paste(&text),
            Input::Drop(_) if self.querying() => bail!("请先退出查找或表格筛选"),
            Input::Drop(path) => self.attach_file(ctx, &path)?,
            Input::Down(x, y, shift) if self.body.contains(x, y) => {
                self.mouse_down(ctx, x, y, shift)?
            }
            Input::Drag(x, y) if self.dragging => self.editor.drag(x, y),
            Input::Up => {
                self.dragging = false;
                self.editor.finish_column_drag();
            }
            _ => {}
        }
        if before != self.editor.revision() && self.editor.revision() != self.saved_revision {
            self.changed = Some(Instant::now());
        }
        if typing && before != self.editor.revision() {
            self.schedule_completion(ctx);
        }
        if self.editor.take_table_request() && self.drawer == Drawer::None {
            self.action(ctx, "insert")?;
        }
        Ok(())
    }
}
