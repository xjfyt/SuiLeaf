//! 日记模板只预填新页的正文。预览、选区变化、输入法组词及撤销到原样都不创建记录。
use super::*;
use anyhow::ensure;

#[derive(Default)]
pub(super) enum DailyTemplate {
    #[default]
    None,
    // 打开“更多”时所见的设置，不能误将随后选中的另一篇取消或覆盖。
    Menu(Source),
    // 只保留身份和长度，正文由编辑器持有。
    Draft {
        source: Source,
        bytes: usize,
    },
}

#[derive(PartialEq)]
pub(super) struct Source {
    vault: String,
    id: String,
    rev: String,
}

impl Source {
    fn read(ctx: &mut Ctx, date: Option<&str>) -> Result<(Self, Zeroizing<String>)> {
        let vault = s(&ctx.status, "vaultId").to_owned();
        ensure!(
            ctx.status["unlocked"] == true && !vault.is_empty(),
            "请先解锁笔记库"
        );
        let mut request = json!({"op":"dailyTemplate","vaultId":vault});
        if let Some(date) = date {
            request["date"] = json!(date);
        }
        let mut value = ctx.call(request)?;
        let Some(Value::String(body)) = value.get_mut("body").map(Value::take) else {
            bail!("无法读取日记模板")
        };
        let body = Zeroizing::new(body);
        let source = Self {
            vault,
            id: value["id"].as_str().context("模板身份无效")?.to_owned(),
            rev: value["rev"].as_str().context("模板版本无效")?.to_owned(),
        };
        ensure!(
            source.id.is_empty() == source.rev.is_empty()
                && (body.is_empty() || (date.is_some() && !source.id.is_empty())),
            "日记模板回执不完整"
        );
        Ok((source, body))
    }

    fn check_vault(&self, ctx: &Ctx) -> Result<()> {
        ensure!(
            ctx.status["unlocked"] == true && ctx.status["vaultId"] == self.vault,
            "笔记库已切换或锁定，请重新打开"
        );
        Ok(())
    }
}

/// 首个空行适合直接输入。无空行时光标落到末尾，避免打断开头的 Markdown 标记。
fn first_blank(body: &str) -> usize {
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.trim().is_empty() {
            break;
        }
        offset += line.len();
    }
    offset
}

impl Notes {
    pub(super) fn template_preview(&self) -> bool {
        matches!(self.template, DailyTemplate::Draft { .. })
    }

    /// 只在打开或复核未编辑的新日记时调用。无权读取旧来源时，连同编辑历史一起撤下。
    pub(super) fn preview_daily_template(&mut self, ctx: &mut Ctx) {
        if self.dirty()
            || self.composing
            || self.editor.composing()
            || self.editing_title
            || (self.drawer == Drawer::Details && self.details_changed(ctx))
        {
            return;
        }
        if let DailyTemplate::Draft { source, .. } = &self.template
            && source.check_vault(ctx).is_err()
        {
            *self = Self::default();
            ctx.clear_fields();
            ctx.go(Route::Library);
            return;
        }
        self.last_sync = ctx.status["lastSync"].clone();
        let (source, body) = match Source::read(ctx, Some(self.date())) {
            Ok((source, body)) if !body.trim().is_empty() => (Some(source), body),
            Ok(_) => (None, Zeroizing::default()),
            Err(_) => {
                ctx.toast("日记模板暂不可用，可从空白页开始写");
                (None, Zeroizing::default())
            }
        };
        if let DailyTemplate::Draft { source: old, .. } = &self.template {
            if Some(old) == source.as_ref() {
                return;
            }
            self.dismiss(ctx);
            self.character_count = 0;
            ctx.redraw();
        }
        self.editor.load(&body);
        self.template = if let Some(source) = source {
            self.editor.jump(first_blank(&body));
            DailyTemplate::Draft {
                source,
                bytes: body.len(),
            }
        } else {
            DailyTemplate::None
        };
        self.saved_revision = self.editor.revision();
    }

    /// 同长度的改动才需要重新比对正文，不把撤销或“输入又删掉”当作已填写。
    pub(super) fn unchanged_template(&self, ctx: &mut Ctx) -> bool {
        let DailyTemplate::Draft { source, bytes } = &self.template else {
            return false;
        };
        self.editor.text().len() == *bytes
            && source.check_vault(ctx).is_ok()
            && Source::read(ctx, Some(self.date())).is_ok_and(|(current, body)| {
                &current == source && body.as_str() == self.editor.text()
            })
    }

    /// 包括首次直接加锁保存。来源的修订及同日占用由核心在写入时再次核验。
    pub(super) fn bind_template(&self, request: &mut Value, copy: bool) {
        if let DailyTemplate::Draft { source, .. } = &self.template {
            request["vaultId"] = json!(source.vault);
            if !copy {
                request["templateId"] = json!(source.id);
                request["templateRev"] = json!(source.rev);
            }
        }
    }

    pub(super) fn check_template_save(&self, ctx: &mut Ctx, plain_copy: bool) -> Result<()> {
        if let DailyTemplate::Draft { source, .. } = &self.template {
            source.check_vault(ctx)?;
            if plain_copy {
                ensure!(ctx.status["syncing"] != true, "请等待同步完成再另存副本");
                let current = session::metadata(ctx, &source.id);
                ensure!(
                    current.is_ok_and(|note| note["locked"] == false),
                    "模板已加锁或不可用，请另存为加锁副本"
                );
            }
        }
        Ok(())
    }

    /// 打开菜单只查询来源身份，不读取模板正文。失败时仍可使用其余菜单项。
    pub(super) fn refresh_template_menu(&mut self, ctx: &mut Ctx) {
        if self.template_preview() {
            return;
        }
        self.template = DailyTemplate::None;
        if !self.locked()
            && (!self.id().is_empty() || !self.editor.text().trim().is_empty())
            && let Ok((source, _)) = Source::read(ctx, None)
        {
            self.template = DailyTemplate::Menu(source);
        }
    }

    pub(super) fn template_label(&self) -> Option<&'static str> {
        let DailyTemplate::Menu(current) = &self.template else {
            return None;
        };
        if !current.id.is_empty() && current.id == self.id() {
            Some("取消日记模板")
        } else if self.editor.text().trim().is_empty() {
            None
        } else if current.id.is_empty() {
            Some("设为日记模板")
        } else {
            Some("替换日记模板")
        }
    }

    pub(super) fn toggle_daily_template(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(
            self.template_label().is_some()
                && !self.locked()
                && !self.composing
                && !self.editor.composing()
                && !ctx.form.composing(),
            "请在普通笔记中完成输入后再选择模板"
        );
        let DailyTemplate::Menu(previous) = std::mem::take(&mut self.template) else {
            bail!("请重新打开更多菜单")
        };
        previous.check_vault(ctx)?;
        let mut request = json!({"op":"setDailyTemplate","vaultId":previous.vault,
            "expectedId":previous.id,"id":null,"rev":null});
        if !previous.id.is_empty() {
            request["expectedRev"] = json!(previous.rev);
        }
        let clear = !previous.id.is_empty() && previous.id == self.id();
        if !clear {
            self.save(ctx, false)?;
            ensure!(!self.id().is_empty(), "请先保存模板正文");
            request["id"] = json!(self.id());
            request["rev"] = json!(self.rev());
        }
        let receipt = ctx.call(request)?;
        ensure!(
            if clear {
                receipt["id"] == "" && receipt["rev"] == ""
            } else {
                receipt["id"] == self.id() && receipt["rev"] == self.rev()
            },
            "请重新核对日记模板设置"
        );
        ctx.toast(if clear {
            "已取消日记模板"
        } else {
            "已设为日记模板。可用 {{date}} 和 {{weekday}} 自动填入日期和星期"
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::tests::{fixture, receipt};
    use uuid::Uuid;

    const DAY: &str = "2024-02-29";
    const BODY: &str = "## {{date}} · {{weekday}}\r\n\r\n## 回顾\r\n";

    fn choose(ctx: &mut Ctx, n: &mut Notes) -> Result<Value> {
        let source = ctx.call(json!({"op":"save","kind":"note",
            "data":{"title":"日记格式","path":"示例","tags":["示例"],"body": BODY}}))?;
        n.enter(ctx, Route::Note(s(&source, "id").to_owned()))?;
        n.action(ctx, "more")?;
        ensure!(
            n.more_rows()
                .iter()
                .any(|row| row.0 == "toggleDailyTemplate")
        );
        n.action(ctx, "toggleDailyTemplate")?;
        n.leave(ctx)?;
        Ok(source)
    }

    #[test]
    fn previews_are_ephemeral_until_real_input_then_save_only_new_diary() -> Result<()> {
        let (_root, mut ctx, mut n) = fixture()?;
        let source = choose(&mut ctx, &mut n)?;
        n.enter(&mut ctx, Route::Today)?;
        ensure!(n.template_preview() && n.editor.text().contains(n.date()));
        n.event(&mut ctx, Input::Preedit("jin".into()))?;
        n.leave(&mut ctx)?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        ensure!(n.editor.text() == "## 2024-02-29 · 星期四\r\n\r\n## 回顾\r\n");
        ensure!(n.editor.caret() == "## 2024-02-29 · 星期四\r\n".len());
        n.event(&mut ctx, Input::Insert("试写".into()))?;
        n.action(&mut ctx, "editor:undo")?;
        n.suspend(&mut ctx)?;
        n.resume(&mut ctx)?;
        ensure!(n.template_preview() && !n.dirty() && ctx.open_note_id.is_none());
        let list = ctx.call(json!({"op":"list","kind":"note"}))?;
        ensure!(list.as_array().is_some_and(|rows| rows.len() == 1));
        n.event(&mut ctx, Input::Insert("正文".into()))?;
        n.changed = Some(Instant::now() - Duration::from_secs(2));
        ctx.status["syncing"] = json!(true);
        n.event(&mut ctx, Input::Tick)?;
        ensure!(n.dirty() && !n.failed && n.id().is_empty());
        ctx.status["syncing"] = json!(false);
        n.event(&mut ctx, Input::Tick)?;
        ensure!(!n.dirty() && !n.template_preview() && !n.id().is_empty());
        let saved = ctx.call(json!({"op":"get","id":n.id()}))?;
        ensure!(saved["path"] == "日记" && saved["date"] == DAY && saved["tags"] == json!([]));
        ensure!(saved["body"] == "## 2024-02-29 · 星期四\r\n正文\r\n## 回顾\r\n");
        ensure!(saved.get("templateId").is_none());
        n.leave(&mut ctx)?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        ensure!(n.editor.text().is_empty() && !n.template_preview());
        n.leave(&mut ctx)?;
        n.enter(&mut ctx, Route::Note(s(&source, "id").into()))?;
        ensure!(n.editor.text() == BODY && n.rev() == source["rev"]);
        n.action(&mut ctx, "more")?;
        ensure!(n.template_label() == Some("取消日记模板"));
        n.action(&mut ctx, "toggleDailyTemplate")?;
        n.leave(&mut ctx)?;
        n.enter(&mut ctx, Route::New(Some("2024-03-01".into())))?;
        ensure!(n.editor.text().is_empty());
        Ok(())
    }

    #[test]
    fn stale_menu_and_changed_vault_cannot_replace_another_selection() -> Result<()> {
        let (_root, mut ctx, mut n) = fixture()?;
        let source = choose(&mut ctx, &mut n)?;
        n.enter(&mut ctx, Route::Note(s(&source, "id").into()))?;
        n.action(&mut ctx, "more")?;
        let vault = ctx.status["vaultId"].clone();
        let new = ctx.call(json!({"op":"save","kind":"note","data":{"body":"第二份"}}))?;
        ctx.call(json!({"op":"setDailyTemplate","vaultId":vault,"id":new["id"],"rev":new["rev"]}))?;
        ensure!(n.action(&mut ctx, "toggleDailyTemplate").is_err());
        n.action(&mut ctx, "more")?;
        ensure!(n.template_label() == Some("替换日记模板"));
        ctx.status["vaultId"] = json!("other");
        ensure!(n.action(&mut ctx, "toggleDailyTemplate").is_err());
        ctx.status["vaultId"] = vault;
        n.leave(&mut ctx)?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        ensure!(n.editor.text() == "第二份" && n.editor.caret() == n.editor.text().len());
        ctx.status["vaultId"] = json!("other");
        n.resume(&mut ctx)?;
        ensure!(n.editor.text().is_empty() && !n.template_preview());
        Ok(())
    }

    #[test]
    fn clean_preview_drops_unavailable_text_after_sync_or_restore() -> Result<()> {
        let (_root, mut ctx, mut n) = fixture()?;
        let source = choose(&mut ctx, &mut n)?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        let id = &source["id"];
        let updated = ctx.call(json!({"op":"save","kind":"note","id":id,
            "rev":source["rev"],"data":{"body":"新版"}}))?;
        ctx.status["lastSync"] = json!("update");
        n.event(&mut ctx, Input::Tick)?;
        ensure!(n.editor.text() == "新版" && !n.dirty());
        let password = Uuid::new_v4().to_string();
        let locked =
            ctx.call(json!({"op":"protect","id":id,"rev":updated["rev"],"newPassword":password}))?;
        ctx.status["lastSync"] = json!("protected");
        n.event(&mut ctx, Input::Tick)?;
        ensure!(n.editor.text().is_empty() && !n.editor.can_undo() && !n.template_preview());
        n.leave(&mut ctx)?;
        let restored =
            ctx.call(json!({"op":"protect","id":id,"rev":locked["rev"],"oldPassword":password}))?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        ensure!(n.template_preview());
        n.suspend(&mut ctx)?;
        ctx.call(json!({"op":"delete","id":id,"rev":restored["rev"]}))?;
        n.resume(&mut ctx)?;
        ensure!(n.editor.text().is_empty() && !n.template_preview());
        Ok(())
    }

    #[test]
    fn late_diary_and_locked_source_retain_edits_for_explicit_protected_copy() -> Result<()> {
        let (_root, mut ctx, mut n) = fixture()?;
        let source = choose(&mut ctx, &mut n)?;
        n.enter(&mut ctx, Route::New(Some(DAY.into())))?;
        n.event(&mut ctx, Input::Insert("本地补充".into()))?;
        let vault = ctx.status["vaultId"].take();
        ensure!(n.save(&mut ctx, false).is_err() && n.dirty());
        ctx.status["vaultId"] = vault;
        let other =
            ctx.call(json!({"op":"save","kind":"note","data":{"date":DAY,"body":"另一端"}}))?;
        ensure!(n.save(&mut ctx, false).is_err() && n.editor.text().contains("本地补充"));
        // 直接加锁保存也需检查日期占用，不能绕过首次创建的检查。
        let password = Uuid::new_v4().to_string();
        n.action(&mut ctx, "protectPage")?;
        ctx.set("setPassword", password.clone());
        ctx.set("repeatPassword", password.clone());
        n.action(&mut ctx, "protect")?;
        ensure!(receipt(&mut n, &mut ctx).is_err() && n.dirty() && n.id().is_empty());
        n.action(&mut ctx, "close")?;
        ctx.call(json!({"op":"protect","id":source["id"],"rev":source["rev"],
            "newPassword":Uuid::new_v4().to_string()}))?;
        n.action(&mut ctx, "saveFailed")?;
        ensure!(n.action(&mut ctx, "saveCopy").is_err() && n.dirty());
        n.action(&mut ctx, "protectCopy")?;
        ctx.set("setPassword", password.clone());
        ctx.set("repeatPassword", password.clone());
        n.action(&mut ctx, "protect")?;
        receipt(&mut n, &mut ctx)?;
        let copy_id = n.retained_id.as_ref().context("加锁副本未保留")?;
        let copy = ctx.call(json!({"op":"get","id":copy_id,"password":password}))?;
        ensure!(copy["locked"] == true && s(&copy, "body").contains("本地补充"));
        ensure!(ctx.call(json!({"op":"get","id":other["id"]}))?["rev"] == other["rev"]);
        Ok(())
    }
}
