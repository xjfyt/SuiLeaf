//! 候选浮层靠近插入点，不接管焦点、输入法组词或编辑器的选区。
use super::*;
use crate::{emoji, library::fit, theme};
use pulldown_cmark::{Event, Parser, Tag};

const ROW: f32 = 48.;
const LABEL: f32 = 32.;
const GAP: f32 = 7.;
const DELAY: Duration = Duration::from_millis(85);

pub(super) fn location(row: &Value) -> String {
    let date = s(row, "date");
    let path = s(row, "path");
    match (date.is_empty() || date == s(row, "title"), path.is_empty()) {
        (false, false) => format!("{path}   ·   {date}"),
        (true, false) => path.to_owned(),
        (false, true) => date.to_owned(),
        (true, true) => "笔记".to_owned(),
    }
}

impl Trigger {
    pub(super) fn detect(body: &str, caret: usize) -> Option<Self> {
        // 只看光标前一小段，常规输入无需扫描全文。中文输入法可直接键入【【。
        let prefix = body.get(..caret)?;
        let base = prefix.ceil_char_boundary(caret.saturating_sub(390));
        let tail = &prefix[base..];
        let opener = tail.rfind(['[', '【'])?;
        let first = tail[..opener].char_indices().next_back()?.0;
        let rest = &tail[first..];
        let (start, close) = if rest.starts_with("[[") {
            ("[[", "]]")
        } else if rest.starts_with("【【") {
            ("【【", "】】")
        } else {
            return None;
        };
        let content = &rest[start.len()..];
        let before = &prefix[..base + first];
        if before.ends_with(['!', '[', '【'])
            || before.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
            || content.contains([']', '】', '|', '`'])
            || content.chars().any(char::is_control)
            || content.chars().count() > 96
        {
            return None;
        }
        let end = if body[caret..].starts_with(close) {
            caret + close.len()
        } else {
            caret
        };
        Some(Self {
            start: base + first,
            query: base + first + start.len(),
            caret,
            end,
        })
    }
}

// 仅在停止输入后对真实候选检查代码区。未配对的反引号视为正在编写的代码。
pub(super) fn in_code(text: &str, at: usize) -> bool {
    let line = text[..at].rsplit(['\n', '\r']).next().unwrap_or_default();
    if line.matches('`').count() % 2 == 1 {
        return true;
    }
    Parser::new(text)
        .into_offset_iter()
        .take_while(|(_, range)| range.start <= at)
        .any(|(event, span)| {
            span.contains(&at)
                && matches!(
                    event,
                    Event::Code(_) | Event::Start(Tag::CodeBlock(_)) | Event::Html(_)
                )
        })
}

fn bounds(body: Rect, caret: Rect, count: usize) -> (Rect, usize) {
    let above = caret.y - body.y - GAP;
    let below = body.bottom() - caret.bottom() - GAP;
    let capacity = (((above.max(below) - LABEL - GAP) / ROW) as usize).clamp(1, 5);
    let height = LABEL + ROW * capacity.min(count.max(1)) as f32 + GAP;
    let width = body.w.min(372.);
    let x = (caret.x - 15.).clamp(body.x, body.x + (body.w - width).max(0.));
    let y = if below >= height || below > above {
        caret.bottom() + GAP
    } else {
        caret.y - GAP - height
    };
    (Rect::new(x, y.max(body.y), width, height), capacity)
}

impl Notes {
    pub(super) fn can_complete(&self, ctx: &Ctx) -> bool {
        self.drawer == Drawer::None
            && self.note.is_object()
            && !self.editing_title
            && !self.locked()
            && !self.querying()
            && self.pending.is_none()
            && !ctx.busy()
            && ctx.status["unlocked"] == true
            && !self.composing
            && !self.editor.composing()
            && !ctx.form.composing()
            && !self.editor.has_menu()
            && self.editor.selection().is_empty()
    }

    pub(in crate::notes) fn schedule_completion(&mut self, ctx: &Ctx) {
        self.links.cancel_completion();
        if self.can_complete(ctx)
            && let Some(trigger) = Trigger::detect(self.editor.text(), self.editor.caret())
        {
            self.links.trigger = Some(trigger);
            self.links.origin = Some(self.link_origin(ctx));
            self.links.due = Some(Instant::now() + DELAY);
        }
    }

    fn insert_choice(&mut self, ctx: &mut Ctx, index: usize) -> Result<()> {
        if !self.current_links(ctx) {
            self.links.cancel_completion();
            return Ok(());
        }
        let Some(item) = self.links.rows.get(index).cloned() else {
            return Ok(());
        };
        let Some(trigger) = self.links.trigger.take() else {
            return Ok(());
        };
        self.links.dismiss();
        // 建日记是一笔独立写入，前一篇已被异地加锁或删除时不要继续。
        if !self.id().is_empty() {
            let metadata = session::metadata(ctx, self.id())?;
            ensure!(
                metadata["locked"] == false && metadata["rev"] == self.rev(),
                "笔记已更新，请先核对当前版本"
            );
        }
        let row = if item["create"] == true {
            let date = s(&item, "date");
            ensure!(date != self.date() && !date.is_empty(), "不能引用当前日记");
            let row = ctx.call(json!({"op":"createDailyLink","date":date,
                "vaultId":ctx.status["vaultId"]}))?;
            ensure!(row["date"] == date, "日记日期已更新，请重新选择");
            row
        } else {
            self.checked_link(ctx, &item)?
        };
        let markdown = self.reference_text(&row)?;
        ensure!(
            !s(&row, "id").is_empty() && row["id"] != self.id() && !markdown.is_empty(),
            "未获取到目标笔记"
        );
        ensure!(
            self.editor
                .replace_range(trigger.start..trigger.end, &markdown),
            "选区已经变化，请重新选择链接"
        );
        self.changed = Some(Instant::now());
        ctx.redraw();
        Ok(())
    }

    pub(in crate::notes) fn handle_completion(
        &mut self,
        ctx: &mut Ctx,
        input: &Input,
    ) -> Result<bool> {
        if !self.links.completing() {
            return Ok(false);
        }
        let n = self.links.rows.len();
        match input {
            Input::Action(id) if id.starts_with("wiki:") => {
                if let Some((serial, index)) = id[5..].split_once(':')
                    && serial.parse().ok() == Some(self.links.serial)
                    && let Ok(i) = index.parse()
                {
                    self.insert_choice(ctx, i)?;
                }
            }
            Input::Key(Key::Named(key), mods) if mods.is_empty() && self.current_links(ctx) => {
                use NamedKey::*;
                match key {
                    Escape => self.links.cancel_completion(),
                    ArrowDown if n > 0 => self.links.selected = (self.links.selected + 1) % n,
                    ArrowUp if n > 0 => self.links.selected = (self.links.selected + n - 1) % n,
                    Enter | Tab if n > 0 => self.insert_choice(ctx, self.links.selected)?,
                    _ => {
                        self.links.cancel_completion();
                        return Ok(false);
                    }
                }
            }
            Input::Scroll(x, y, _, dy) if self.links.bounds.contains(*x, *y) && n > 0 => {
                if dy.abs() >= 0.5 {
                    self.links.selected = self
                        .links
                        .selected
                        .saturating_add_signed((dy.signum() * (dy.abs() / ROW).ceil()) as isize)
                        .min(n - 1);
                }
            }
            Input::Tick | Input::Up => return Ok(false),
            Input::Preedit(t) if t.is_empty() => return Ok(false),
            _ => {
                self.links.cancel_completion();
                return Ok(false);
            }
        }
        ctx.redraw();
        Ok(true)
    }

    pub(in crate::notes) fn draw_completion(&mut self, ui: &mut Ui, caret: Rect) {
        if !self.links.completing() || self.links.loading() || !self.current_links(ui.ctx) {
            return;
        }
        let links = &mut self.links;
        let n = links.rows.len();
        let (panel, capacity) = bounds(self.body, caret, n);
        links.bounds = panel;
        ui.hit(panel, "wiki:panel");
        ui.fill(panel, theme::panel().alpha(0.91), 17.);
        ui.glass(panel, 17.);
        let heading = Rect::new(panel.x + 17., panel.y + 2., panel.w - 34., LABEL - 2.);
        ui.bold(heading, "链接笔记", 12., theme::muted());
        if n == 0 {
            ui.center(
                Rect::new(panel.x, panel.y + LABEL, panel.w, ROW),
                "没有匹配的笔记，试试标题或“明天”",
                13.,
                theme::muted(),
            );
            return;
        }
        ui.right(
            heading,
            &format!("{} / {n}     ↑↓ 选择    ↵ 插入", links.selected + 1),
            12.,
            theme::muted(),
        );
        let offset = links
            .selected
            .saturating_sub(capacity / 2)
            .min(n.saturating_sub(capacity));
        for (i, item) in links.rows.iter().enumerate().skip(offset).take(capacity) {
            let cell = Rect::new(
                panel.x + GAP,
                panel.y + LABEL + (i - offset) as f32 * ROW,
                panel.w - GAP * 2.,
                ROW,
            );
            ui.hit(cell, &format!("wiki:{}:{i}", links.serial));
            let selected = links.selected == i;
            if selected || ui.hover(cell) {
                ui.fill(
                    cell,
                    if selected {
                        theme::tint()
                    } else {
                        theme::muted().alpha(0.09)
                    },
                    11.,
                );
            }
            let icon = Rect::new(cell.x + 11., cell.y + 14., 20., 20.);
            if !s(item, "icon").is_empty() {
                emoji::paint(ui, icon.inset(-2., -2.), s(item, "icon"));
            } else {
                ui.icon(
                    icon,
                    if s(item, "date").is_empty() {
                        "notes"
                    } else {
                        "calendar"
                    },
                    if selected {
                        theme::accent()
                    } else {
                        theme::muted()
                    },
                );
            }
            let create = item["create"] == true;
            let label = Rect::new(
                cell.x + 43.,
                cell.y + 3.,
                cell.w - if create { 102. } else { 54. },
                22.,
            );
            let title = fit(ui, s(item, "title"), label.w, 14.);
            let hint = fit(ui, &location(item), label.w, 12.);
            ui.label(label, &title, 14., theme::ink());
            ui.label(
                Rect::new(label.x, label.y + 20., label.w, 19.),
                &hint,
                12.,
                theme::muted(),
            );
            if create {
                let chip = Rect::new(cell.right() - 54., cell.y + 12., 44., 24.);
                ui.fill(chip, theme::accent().alpha(0.12), 12.);
                ui.center(chip, "新建", 12., theme::accent());
            }
        }
    }
}
