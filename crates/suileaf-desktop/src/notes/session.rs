//! 处理文档生命周期和带身份、版本及授权检查的操作回执。
use super::*;
use anyhow::ensure;
use uuid::Uuid;

pub(super) fn metadata(ctx: &mut Ctx, id: &str) -> Result<Value> {
    let item = ctx
        .call(json!({"op":"metadata","id":id}))
        .context("无法核对笔记版本")?;
    ensure!(
        s(&item, "kind") == "note"
            && s(&item, "id") == id
            && !s(&item, "rev").is_empty()
            && item["locked"].is_boolean(),
        "笔记身份无效"
    );
    ensure!(item["deleted"] != true, "本篇已移至回收站");
    ensure!(item["conflict"] != true, "请先处理同步冲突");
    Ok(item)
}

fn validate(note: &Value, id: &str, protected: bool) -> Result<()> {
    ensure!(
        s(note, "kind") == "note"
            && note["deleted"] != true
            && note["body"].is_string()
            && !s(note, "id").is_empty()
            && (id.is_empty() || s(note, "id") == id)
            && !s(note, "rev").is_empty()
            && (note["locked"] == true) == protected,
        "笔记身份、权限或版本发生变化，请重新打开"
    );
    Ok(())
}

fn empty(date: Option<String>) -> Value {
    let mut note = json!({"title":"","tags":[],"path":"","favorite":false});
    if let Some(date) = date {
        note["title"] = json!(date);
        note["date"] = json!(date);
    }
    note
}

pub(super) fn data_for_save(metadata: &Value, body: &str, copy: bool) -> Value {
    let mut data = metadata.clone();
    if let Some(fields) = data.as_object_mut() {
        for system in [
            "id",
            "kind",
            "rev",
            "deleted",
            "locked",
            "conflict",
            "updatedAt",
        ] {
            fields.remove(system);
        }
        if copy {
            fields.remove("createdAt");
            fields.insert(
                "title".to_owned(),
                json!(format!("{} · 副本", s(metadata, "title"))),
            );
        }
        fields.insert("body".to_owned(), json!(body));
    }
    data
}

impl Notes {
    pub(super) fn open(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        *self = Self::default();
        self.last_sync = ctx.status["lastSync"].clone();
        ctx.clear_fields();
        ctx.open_note_id = None;
        match route {
            Route::New(None) => self.new_document(ctx, String::new(), None)?,
            Route::New(date) => self.note = empty(date),
            Route::NewIn(path) => self.new_document(ctx, path, None)?,
            Route::NewChild { parent_id, path } => self.new_document(ctx, path, Some(parent_id))?,
            Route::Today => {
                let date = Local::now().date_naive().to_string();
                let today = ctx.call(json!({"op":"today","date":date}))?;
                let entries = today["entries"].as_array().context("无法读取今天的日记")?;
                if let Some(entry) = entries
                    .iter()
                    .find(|n| n["locked"] != true && n["deleted"] != true && n["conflict"] != true)
                {
                    self.load(ctx, entry.clone(), s(entry, "id"), None)?;
                } else {
                    self.note = empty(Some(date));
                }
            }
            Route::Note(id) => {
                let object = match ctx.call(json!({"op":"get","id":id})) {
                    Ok(value) => value,
                    Err(error) => {
                        if metadata(ctx, &id).is_ok_and(|n| n["locked"] == true) {
                            self.lock(ctx, id);
                            return Ok(());
                        }
                        return Err(error);
                    }
                };
                self.load(ctx, object, &id, None)?;
            }
            _ => bail!("无效的笔记入口"),
        }
        if self.id().is_empty() && !self.date().is_empty() {
            self.preview_daily_template(ctx);
        }
        Ok(())
    }

    fn new_document(&mut self, ctx: &mut Ctx, path: String, parent: Option<String>) -> Result<()> {
        let mut draft = empty(None);
        draft["path"] = json!(path);
        if let Some(id) = parent {
            self.draft_parent_rev = self.read_parents(ctx, &id, &path, true)?;
            draft["parentId"] = json!(id);
        }
        self.note = draft;
        self.draft_path = path;
        self.edit_title(ctx);
        Ok(())
    }

    fn load(
        &mut self,
        ctx: &mut Ctx,
        mut note: Value,
        id: &str,
        password: Option<Zeroizing<String>>,
    ) -> Result<()> {
        validate(&note, id, password.is_some())?;
        let body = note["body"].take();
        let mut editor = Editor::default();
        editor.load(body.as_str().unwrap_or_default());
        ctx.clear_fields();
        *self = Self {
            saved_revision: editor.revision(),
            last_sync: ctx.status["lastSync"].clone(),
            editor,
            note,
            password,
            ..Self::default()
        };
        ctx.open_note_id = Some(self.id().to_owned());
        self.refresh_parents(ctx);
        self.load_previews(ctx);
        Ok(())
    }

    fn lock(&mut self, ctx: &mut Ctx, id: String) {
        ctx.clear_fields();
        ctx.open_note_id = Some(id.clone());
        *self = Self {
            retained_id: Some(id),
            ..Self::default()
        };
        ctx.focus("notePassword");
    }

    pub(super) fn auth(&self, mut req: Value) -> Value {
        if let Some(password) = &self.password {
            req["password"] = json!(password.as_str());
        }
        req
    }

    pub(super) fn save(&mut self, ctx: &mut Ctx, copy: bool) -> Result<()> {
        if !self.dirty() || self.retained_id.is_some() {
            return Ok(());
        }
        if self.id().is_empty() && (self.editor.text().is_empty() || self.unchanged_template(ctx)) {
            let mut blank = empty(self.note["date"].as_str().map(str::to_owned));
            blank["path"] = json!(self.draft_path);
            if !self.draft_parent_rev.is_empty() {
                blank["parentId"] = self.note["parentId"].clone();
            }
            if self.note == blank {
                self.changed = None;
                self.saved_revision = self.editor.revision();
                self.failed = false;
                return Ok(());
            }
        }
        if copy && !self.locked() && !self.id().is_empty() {
            // 另一端可能刚刚将原文加锁。不要从旧编辑器创建可搜索的明文副本。
            let current = metadata(ctx, self.id())?;
            ensure!(current["locked"] == false, "原笔记已加锁，请另存为加锁副本");
        }
        let mut req = self.auth(json!({"op":"save","kind":"note",
            "data":data_for_save(&self.note,self.editor.text(),copy)}));
        if !copy && !self.id().is_empty() {
            req["id"] = json!(self.id());
            req["rev"] = json!(self.rev());
        } else {
            self.prepare_create(&mut req, copy);
        }
        let save_result = self
            .check_template_save(ctx, copy)
            .and_then(|()| ctx.call(req))
            .and_then(|n| {
                validate(&n, if copy { "" } else { self.id() }, self.locked())?;
                ensure!(s(&n, "body") == self.editor.text(), "笔记内容回执不完整");
                Ok(n)
            });
        match save_result {
            Ok(mut note) => {
                if let Some(fields) = note.as_object_mut() {
                    fields.remove("body");
                }
                if !copy {
                    self.links_saved(ctx, &note);
                }
                let created = copy || self.id().is_empty();
                self.note = note;
                if created {
                    if self.template_preview() {
                        self.template = template::DailyTemplate::None;
                    }
                    self.draft_parent_rev.clear();
                    self.refresh_parents(ctx);
                }
                ctx.open_note_id = Some(self.id().to_owned());
                self.draft_path.clear();
                self.saved_revision = self.editor.revision();
                self.changed = None;
                self.failed = false;
                if self.drawer == Drawer::SaveFailed {
                    self.dismiss(ctx);
                }
                if copy {
                    ctx.toast("已另存为副本");
                }
                Ok(())
            }
            Err(error) => {
                self.failed = true;
                ctx.redraw();
                Err(error.context("本机保存失败，编辑内容已保留"))
            }
        }
    }

    pub(super) fn tick(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.composing
            || self.failed
            || matches!(self.drawer, Drawer::Protect | Drawer::ProtectCopy)
        {
            return Ok(());
        }
        if !self.dirty() {
            if self.drawer == Drawer::None
                && (!self.id().is_empty() || self.template_preview())
                && self.last_sync != ctx.status["lastSync"]
            {
                self.refresh_clean(ctx)?;
            }
            return Ok(());
        }
        // 模板首次写入需在同步完成后重新核对来源和日期，暂缓自动保存。
        if self.template_preview() && ctx.status["syncing"] == true {
            return Ok(());
        }
        // 解锁单篇需进行口令派生。连续输入时推迟计算，离开和手动保存仍立即落盘。
        let delay = Duration::from_millis(if self.locked() { 2500 } else { 580 });
        if self.changed.is_none_or(|time| time.elapsed() >= delay) {
            self.save(ctx, false)?;
            ctx.redraw();
        }
        Ok(())
    }

    pub(super) fn refresh_clean(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.template_preview() {
            self.preview_daily_template(ctx);
            return Ok(());
        }
        let id = self.id().to_owned();
        let current = match metadata(ctx, &id) {
            Ok(head) => head,
            Err(error) => {
                *self = Self::default();
                ctx.clear_fields();
                ctx.open_note_id = None;
                ctx.go(Route::Library);
                ctx.toast(format!("同步后无法继续打开本篇，{error}"));
                return Ok(());
            }
        };
        self.last_sync = ctx.status["lastSync"].clone();
        if s(&current, "rev") == self.rev() && (current["locked"] == true) == self.locked() {
            return Ok(());
        }
        // 未保存草稿和输入法组字均已在上层排除。新修订的单篇密码需要重新输入。
        if current["locked"] == true {
            self.lock(ctx, id);
            ctx.toast("同步后本篇已更新，请重新解锁");
            return Ok(());
        }
        self.open(ctx, Route::Note(id))?;
        ctx.toast("已显示同步后的最新版本");
        Ok(())
    }

    pub(super) fn begin(&mut self, ctx: &mut Ctx, command: Operation, req: Value) -> Result<()> {
        ensure!(self.pending.is_none(), "请稍等，正在处理上一项操作");
        if matches!(command, Operation::CreateProtected) {
            self.check_template_save(ctx, false)?;
        }
        let pending = Pending {
            token: format!("note-{}", Uuid::new_v4()),
            id: self
                .retained_id
                .clone()
                .unwrap_or_else(|| self.id().to_owned()),
            rev: self.rev().to_owned(),
            protected: self.locked(),
            vault_id: s(&ctx.status, "vaultId").to_owned(),
            editor_revision: self.editor.revision(),
            command,
        };
        ctx.start(&pending.token, req)?;
        self.pending = Some(pending);
        Ok(())
    }

    pub(super) fn unlock(&mut self, ctx: &mut Ctx) -> Result<()> {
        let Some(id) = self.retained_id.as_ref() else {
            bail!("未选择加锁笔记")
        };
        let password = Zeroizing::new(ctx.field("notePassword").to_owned());
        ensure!(!password.is_empty(), "请输入单篇密码");
        let request = json!({"op":"get","id":id,"password":password.as_str()});
        ctx.set("notePassword", "");
        self.begin(ctx, Operation::Unlock(password), request)
    }

    pub(super) fn relock(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(self.locked(), "此篇尚未设置密码");
        self.save(ctx, false)?;
        self.lock(ctx, self.id().to_owned());
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        ctx: &mut Ctx,
        token: &str,
        result: Result<Value>,
    ) -> Result<()> {
        if self.pending.as_ref().is_none_or(|p| p.token != token) {
            return Ok(());
        }
        let pending = self.pending.take().context("请求已失效")?;
        let id = self.retained_id.as_deref().unwrap_or_else(|| self.id());
        ensure!(
            id == pending.id
                && self.rev() == pending.rev
                && self.locked() == pending.protected
                && pending.vault_id == s(&ctx.status, "vaultId")
                && ctx.status["unlocked"] == true
                && pending.editor_revision == self.editor.revision(),
            "笔记会话已改变，请重新打开"
        );
        let value = result?;
        match pending.command {
            Operation::CreateProtected => {
                validate(&value, "", true)?;
                ensure!(s(&value, "body") == self.editor.text(), "正文回执不匹配");
                self.lock(ctx, s(&value, "id").to_owned());
                ctx.toast("已保存并加锁");
            }
            Operation::Unlock(password) => {
                let current = metadata(ctx, &pending.id)?;
                ensure!(
                    current["rev"] == value["rev"] && current["locked"] == true,
                    "笔记版本已改变，请重新打开"
                );
                self.load(ctx, value, &pending.id, Some(password))?
            }
            Operation::History => {
                let current = metadata(ctx, &pending.id)?;
                ensure!(
                    s(&current, "rev") == pending.rev
                        && (current["locked"] == true) == pending.protected,
                    "笔记版本已改变，请重新打开"
                );
                let items = value.as_array().context("无法读取版本记录")?;
                self.items = items
                    .iter()
                    .filter(|n| validate(n, &pending.id, pending.protected).is_ok())
                    .cloned()
                    .collect();
                self.drawer = Drawer::History;
                self.offset = 0;
                self.selected = None;
            }
            Operation::Delete => {
                *self = Self::default();
                ctx.clear_fields();
                ctx.open_note_id = None;
                ctx.toast("已移至回收站");
                ctx.go(Route::Library);
            }
            Operation::Protect => {
                validate(&value, &pending.id, true)?;
                self.lock(ctx, pending.id);
                ctx.toast("单篇密码已生效");
            }
            Operation::Unprotect => {
                self.load(ctx, value, &pending.id, None)?;
                ctx.toast("单篇密码已移除");
            }
            Operation::Restore => {
                self.load(ctx, value, &pending.id, self.password.clone())?;
                ctx.toast("已还原所选版本");
            }
        }
        ctx.redraw();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_does_not_replace_import_extensions_or_leak_system_fields() {
        let meta = json!({"id":"abc","rev":"1","date":"2026-10-02","title":"练习","body":"旧版",
            "createdAt":"yesterday","locked":true,"conflict":true,"sy":{"icon":"leaf"}});
        let data = data_for_save(&meta, "新稿 🪴", false);
        assert_eq!(data["body"], "新稿 🪴");
        assert_eq!(data["sy"], meta["sy"]);
        for k in ["id", "rev", "locked", "conflict"] {
            assert!(data.get(k).is_none());
        }
        let copy = data_for_save(&meta, "新稿 🪴", true);
        assert!(copy.get("createdAt").is_none());
        assert_eq!(meta["body"], "旧版");
    }

    #[test]
    fn wrong_id_or_protection_boundary_rejected() {
        let note = json!({"kind":"note","rev":"1","id":"A","locked":true,"body":""});
        assert!(validate(&note, "A", true).is_ok());
        assert!(validate(&note, "B", true).is_err());
        assert!(validate(&note, "A", false).is_err());
        assert!(
            validate(
                &json!({"kind":"note","id":"A","rev":"1","locked":true}),
                "A",
                true
            )
            .is_err()
        );
    }
}
