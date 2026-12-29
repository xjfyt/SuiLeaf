//! 记录编辑、授权和跳转。正文中的 URI 只允许跳转库内记录，绝不交给系统打开。
use super::*;
use anyhow::ensure;
use std::collections::HashSet;
use unicode_segmentation::UnicodeSegmentation;

fn tags(note: &Value) -> String {
    note["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn split_tags(text: &str) -> Vec<&str> {
    let mut seen = HashSet::new();
    text.split([',', '，'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && seen.insert(*s))
        .collect()
}

pub(super) fn internal_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn shortcut(mods: ModifiersState) -> bool {
    if cfg!(target_os = "macos") {
        mods.super_key()
    } else {
        mods.control_key()
    }
}

fn display_note(note: &Value, hint: &str) -> Value {
    json!({"id":note["id"],"rev":note["rev"],"icon":note["icon"],"title":note["title"],"hint":hint,"kind":note["kind"]})
}

impl Notes {
    pub(super) fn edit_title(&mut self, ctx: &mut Ctx) {
        self.editor.preedit("");
        self.composing = false;
        self.dragging = false;
        self.editing_title = true;
        ctx.set("noteTitle", s(&self.note, "title"));
        ctx.focus("noteTitle");
        ctx.form.select_all("noteTitle");
    }

    pub(super) fn set_icon(&mut self, ctx: &mut Ctx, icon: &str) -> Result<()> {
        ensure!(
            icon.len() <= 256
                && !icon.chars().any(char::is_control)
                && icon.graphemes(true).count() <= 1,
            "请选择一个图标"
        );
        if self.drawer == Drawer::Details {
            ctx.set("icon", icon);
            return Ok(());
        }
        ensure!(self.drawer == Drawer::None, "请先关闭面板，再更改笔记图标");
        if self.display_icon() == icon {
            return Ok(());
        }
        if icon.is_empty() && self.id().is_empty() {
            if let Some(fields) = self.note.as_object_mut() {
                fields.remove("icon");
            }
        } else {
            self.note["icon"] = json!(icon);
        }
        self.changed = Some(Instant::now());
        if !self.editing_title {
            self.save(ctx, false)?;
        }
        Ok(())
    }

    pub(super) fn rename(&mut self, ctx: &mut Ctx, title: &str) -> Result<()> {
        let title = title.trim();
        ensure!(!title.chars().any(char::is_control), "标题不能含有控制字符");
        if title != s(&self.note, "title") {
            self.note["title"] = json!(title);
            self.changed = Some(Instant::now());
        }
        self.save(ctx, false)
    }

    pub(super) fn finish_title(&mut self, ctx: &mut Ctx, commit: bool) -> Result<()> {
        let title = Zeroizing::new(ctx.field("noteTitle").to_owned());
        self.editing_title = false;
        ctx.set("noteTitle", "");
        if ctx.focused("noteTitle") {
            ctx.focus("");
        }
        if commit {
            self.rename(ctx, &title)?;
        }
        Ok(())
    }

    pub(super) fn dismiss(&mut self, ctx: &mut Ctx) {
        self.new_table = None;
        self.links.dismiss();
        self.drawer = Drawer::None;
        self.items.clear();
        self.reference_options.clear();
        self.selected = None;
        self.offset = 0;
        self.dragging = false;
        self.composing = false;
        self.editor.preedit("");
        ctx.clear_fields();
    }

    fn details(&mut self, ctx: &mut Ctx) {
        ctx.set("title", s(&self.note, "title"));
        ctx.set("date", self.date());
        ctx.set("path", self.display_path());
        ctx.set("icon", self.display_icon().into_owned());
        ctx.set("tags", tags(&self.note));
        ctx.focus("title");
        self.drawer = Drawer::Details;
    }

    pub(super) fn details_changed(&self, ctx: &Ctx) -> bool {
        ctx.field("title") != s(&self.note, "title")
            || ctx.field("date") != self.date()
            || ctx.field("path").trim() != self.display_path().trim()
            || ctx.field("icon") != self.display_icon()
            || ctx.field("tags") != tags(&self.note)
    }

    pub(super) fn stage_details(&mut self, ctx: &Ctx) -> Result<()> {
        let date = ctx.field("date").trim();
        ensure!(
            date.is_empty()
                || NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| d.to_string() == date),
            "请输入有效日期，格式为 YYYY-MM-DD"
        );
        if self.details_changed(ctx) {
            if ctx.field("path").trim() != self.display_path().trim() {
                self.note["path"] = json!(ctx.field("path").trim());
                // 明确改换笔记本时不沿用另一笔记本中父文档的身份。
                if !s(&self.note, "parentId").is_empty() {
                    self.note["parentId"] = Value::Null;
                    self.draft_parent_rev.clear();
                    self.parents.clear();
                    self.projected_path = None;
                }
            }
            if ctx.field("icon") != self.display_icon() {
                self.note["icon"] = json!(ctx.field("icon").trim());
            }
            for key in ["title", "date"] {
                let text = ctx.field(key);
                if text != s(&self.note, key) {
                    self.note[key] = json!(text.trim());
                }
            }
            if ctx.field("tags") != tags(&self.note) {
                self.note["tags"] = json!(split_tags(ctx.field("tags")));
            }
            self.changed = Some(Instant::now());
        }
        Ok(())
    }

    pub(super) fn apply_details(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.stage_details(ctx)?;
        self.save(ctx, false)?;
        self.dismiss(ctx);
        Ok(())
    }

    pub(super) fn filter_references(&mut self, text: &str) {
        let query = text.trim().to_lowercase();
        self.offset = 0;
        self.items = self
            .reference_options
            .iter()
            .filter(|item| {
                query.is_empty()
                    || ["title", "hint"]
                        .iter()
                        .any(|key| s(item, key).to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
    }

    fn drawer(&mut self, ctx: &mut Ctx, kind: Drawer) -> Result<()> {
        self.dismiss(ctx);
        match kind {
            Drawer::More => self.refresh_template_menu(ctx),
            Drawer::Details => self.details(ctx),
            Drawer::History => {
                self.save(ctx, false)?;
                ensure!(!self.id().is_empty(), "写下第一段文字后即可查看历史");
                return self.begin(
                    ctx,
                    Operation::History,
                    self.auth(json!({"op":"history","id":self.id()})),
                );
            }
            Drawer::Protect | Drawer::ProtectCopy => ctx.focus("setPassword"),
            Drawer::Delete => {
                self.save(ctx, false)?;
                ensure!(!self.id().is_empty(), "新建空白页尚未保存，无需删除");
            }
            Drawer::Outline => {
                self.items = self
                    .editor
                    .headings()
                    .into_iter()
                    .map(|(at, title)| json!({"at":at,"title":title}))
                    .collect();
            }
            Drawer::Review => {
                ensure!(!self.date().is_empty(), "本篇未设置日记日期");
                let day = ctx.call(json!({"op":"today","date":self.date()}))?;
                for key in ["entries", "anniversaries"] {
                    let notes = day[key].as_array().context("无法读取回顾列表")?;
                    for note in notes {
                        if s(note, "id") == self.id()
                            || note["locked"] == true
                            || note["deleted"] == true
                        {
                            continue;
                        }
                        let hint = if key == "entries" {
                            "同日记录"
                        } else {
                            "往年今日"
                        };
                        self.items
                            .push(display_note(note, &format!("{hint}   {}", s(note, "date"))));
                    }
                }
            }
            Drawer::Backlinks => self.load_links(ctx)?,
            Drawer::References | Drawer::Insert => {
                let tables = kind == Drawer::Insert;
                let req = if tables {
                    json!({"op":"tables"})
                } else {
                    json!({"op":"sidebar"})
                };
                let rows = match ctx.call(req) {
                    Ok(mut tree) if !tables => tree["notes"].take(),
                    Ok(rows) => rows,
                    Err(_) if tables => {
                        // 普通 Markdown 插入不依赖数据表服务。
                        ctx.toast("暂时无法读取表格笔记");
                        json!([])
                    }
                    Err(error) => return Err(error),
                };
                for item in rows.as_array().context("无法获取可引用内容")? {
                    if item["deleted"] == true
                        || item["locked"] == true
                        || item["conflict"] == true
                        || s(item, "id") == self.id()
                        || !internal_id(s(item, "id"))
                    {
                        continue;
                    }
                    if tables && item["kind"] == "table" && item["id"] != "ledger" {
                        self.items.push(display_note(item, "数据表"));
                    } else if !tables && item["kind"] == "note" {
                        let hint = if s(item, "path").is_empty() {
                            "笔记"
                        } else {
                            s(item, "path")
                        };
                        self.reference_options.push(display_note(item, hint));
                    }
                }
                if !tables {
                    self.filter_references("");
                    ctx.focus("refQuery");
                }
            }
            Drawer::Attachments => self.list_assets(ctx)?,
            _ => {}
        }
        self.drawer = kind;
        Ok(())
    }

    /// 本篇未变也可能有其他记录被加锁或删除，不能复用浮层出现前的标题和引用目标。
    pub(super) fn refresh_drawer(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.new_table.is_some() {
            return Ok(());
        }
        let kind = self.drawer;
        if matches!(
            kind,
            Drawer::More
                | Drawer::Review
                | Drawer::References
                | Drawer::Insert
                | Drawer::Backlinks
                | Drawer::Attachments
        ) {
            let form = std::mem::take(&mut ctx.form);
            self.drawer(ctx, kind)?;
            ctx.form = form;
            if kind == Drawer::References {
                self.filter_references(ctx.field("refQuery"));
            }
        }
        Ok(())
    }

    fn pick(&mut self, ctx: &mut Ctx, index: usize) -> Result<()> {
        let item = self.items.get(index).context("列表已更新，请重新选择")?;
        let id = s(item, "id");
        match self.drawer {
            Drawer::History => self.selected = Some(index),
            Drawer::Review | Drawer::Backlinks if internal_id(id) => {
                let target = self.checked_link(ctx, item)?;
                ctx.go(Route::Note(s(&target, "id").to_owned()))
            }
            Drawer::Outline => {
                let at = item["at"].as_u64().context("标题位置无效")? as usize;
                self.dismiss(ctx);
                self.editor.jump(at);
            }
            Drawer::References | Drawer::Insert if internal_id(id) => {
                if item["kind"] == "table" {
                    let id = id.to_owned();
                    self.dismiss(ctx);
                    self.insert_reference(&id);
                } else {
                    let target = self.checked_link(ctx, item)?;
                    let link = self.reference_text(&target)?;
                    self.dismiss(ctx);
                    self.editor.insert(&link);
                }
            }
            Drawer::Attachments => self.export_asset(ctx, id)?,
            _ => bail!("此条目无法打开"),
        }
        Ok(())
    }

    fn confirm_protect(&mut self, ctx: &mut Ctx, remove: bool) -> Result<()> {
        ensure!(
            if remove {
                self.drawer == Drawer::Unprotect
            } else {
                matches!(self.drawer, Drawer::Protect | Drawer::ProtectCopy)
            },
            "请先确认操作"
        );
        if !remove {
            ensure!(
                ctx.field("setPassword").chars().count() >= 8,
                "单篇密码至少需要 8 个字符"
            );
            ensure!(
                ctx.field("setPassword") == ctx.field("repeatPassword"),
                "两次输入的密码不一致"
            );
        } else {
            ensure!(self.locked(), "本篇未设置独立密码");
        }
        let mut req;
        let operation;
        if self.id().is_empty() || self.drawer == Drawer::ProtectCopy {
            // 允许从空白页建立第一条受保护修订，不产生普通明文版本。
            let data = session::data_for_save(
                &self.note,
                self.editor.text(),
                self.drawer == Drawer::ProtectCopy,
            );
            req =
                json!({"op":"save","kind":"note","data":data,"password":ctx.field("setPassword")});
            self.prepare_create(&mut req, self.drawer == Drawer::ProtectCopy);
            operation = Operation::CreateProtected;
        } else {
            self.save(ctx, false)?;
            req = json!({"op":"protect","id":self.id(),"rev":self.rev()});
            if let Some(password) = &self.password {
                req["oldPassword"] = json!(password.as_str());
            }
            if remove {
                operation = Operation::Unprotect;
            } else {
                req["newPassword"] = json!(ctx.field("setPassword"));
                operation = Operation::Protect;
            }
        }
        ctx.set("setPassword", "");
        ctx.set("repeatPassword", "");
        self.begin(ctx, operation, req)
    }

    fn restore(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(self.drawer == Drawer::History, "请先选取版本");
        let target = self
            .selected
            .and_then(|i| self.items.get(i))
            .context("未选取历史版本")?;
        ensure!(
            s(target, "id") == self.id()
                && !s(target, "rev").is_empty()
                && s(target, "rev") != self.rev(),
            "请选择另一版本"
        );
        let req = self.auth(
            json!({"op":"restore","id":self.id(),"rev":self.rev(),"targetRev":target["rev"]}),
        );
        self.begin(ctx, Operation::Restore, req)
    }

    /// 菜单和快捷键共用剪贴板与 Markdown 编辑命令。只有实际点击命令才访问剪贴板。
    fn editor_action(&mut self, ctx: &mut Ctx, command: &str) -> Result<()> {
        ensure!(
            self.drawer == Drawer::None
                && !self.composing
                && !self.editor.composing()
                && !self.querying()
                && ctx.status["unlocked"] == true,
            "请先结束当前输入或操作"
        );
        match command {
            "copy" | "cut" => {
                if !self.editor.selection().is_empty() {
                    ctx.copy(self.editor.selection())?;
                    if command == "cut" {
                        drop(Zeroizing::new(self.editor.cut()));
                    }
                }
            }
            "paste" => self.paste_clipboard(ctx)?,
            _ if command.starts_with("openCard:") || command.starts_with("unlinkCard:") => {
                self.card_action(ctx, command)?;
            }
            "reference" => self.drawer(ctx, Drawer::References)?,
            "format" => self.drawer(ctx, Drawer::Format)?,
            "insert" => self.drawer(ctx, Drawer::Insert)?,
            _ if !self.editor.command(command) => ctx.toast("当前位置无法执行该操作"),
            _ => {}
        }
        Ok(())
    }

    pub(super) fn action(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        if let Some(command) = action.strip_prefix("editor:") {
            return self.editor_action(ctx, command);
        }
        if self.querying()
            && action != "exitQuery"
            && (action.starts_with("fmt:")
                || action.starts_with("template:")
                || matches!(
                    action,
                    "insert" | "attach" | "attachments" | "references" | "format" | "outline"
                ))
        {
            bail!("请先退出查找或表格筛选");
        }
        if self.drawer == Drawer::More && action != "noop" {
            self.dismiss(ctx);
        }
        match action {
            "exitQuery" if self.editor.is_searching() => {
                self.editor.command("closeFind");
            }
            "exitQuery" => {
                self.editor
                    .key(&Key::Named(NamedKey::Escape), false, false, false);
            }
            "template:day" | "template:tasks" | "template:reading"
                if self.editor.text().is_empty() =>
            {
                let (text, position) = match action {
                    "template:day" => (
                        "## 今天的事\n\n\n\n## 值得记住\n\n\n\n## 明天的计划\n\n- [ ] ",
                        "## 今天的事\n\n".len(),
                    ),
                    "template:tasks" => ("- [ ] \n- [ ] \n- [ ] ", 6),
                    _ => (
                        "## 阅读摘记\n\n> \n\n## 我的想法\n\n",
                        "## 阅读摘记\n\n> ".len(),
                    ),
                };
                self.editor.insert(text);
                self.editor.jump(position);
            }
            "close" => self.dismiss(ctx),
            "more" => self.drawer(ctx, Drawer::More)?,
            "toggleDailyTemplate" => self.toggle_daily_template(ctx)?,
            "editTitle" if self.drawer == Drawer::None => self.edit_title(ctx),
            "pickIcon" if matches!(self.drawer, Drawer::None | Drawer::Details) => {
                let icon = if self.drawer == Drawer::Details {
                    ctx.field("icon").to_owned()
                } else {
                    self.display_icon().into_owned()
                };
                ctx.pick_icon(self.id(), self.rev(), &icon, self.icon_rect);
            }
            _ if self.drawer == Drawer::None && action.starts_with("parent:") => {
                self.open_parent(ctx, action["parent:".len()..].parse()?)?;
            }
            "insert" => self.drawer(ctx, Drawer::Insert)?,
            _ if self.drawer == Drawer::Insert && action.starts_with("tableSize:") => {
                self.table_size.adjust(action);
            }
            "date" => ctx.go(Route::Calendar),
            "newTable" if self.drawer == Drawer::Insert => {
                self.start_table(ctx)?;
            }
            "tableCreate" if self.drawer == Drawer::Insert => self.create_table(ctx)?,
            "tableList" | "tableMoney" if self.new_table.is_some() => {
                self.choose_table(ctx, action == "tableMoney");
            }
            "save" => self.save(ctx, false)?,
            "saveCopy" if self.drawer == Drawer::SaveFailed => self.save(ctx, true)?,
            "protectCopy" if self.drawer == Drawer::SaveFailed => {
                self.drawer(ctx, Drawer::ProtectCopy)?
            }
            "saveFailed" => self.drawer(ctx, Drawer::SaveFailed)?,
            "details" => self.drawer(ctx, Drawer::Details)?,
            "apply" if self.drawer == Drawer::Details => self.apply_details(ctx)?,
            "favorite" => {
                self.note["favorite"] = json!(self.note["favorite"] != true);
                self.changed = Some(Instant::now());
                self.save(ctx, false)?;
            }
            "history" => self.drawer(ctx, Drawer::History)?,
            "restore" => self.restore(ctx)?,
            "protectPage" => self.drawer(ctx, Drawer::Protect)?,
            "protect" => self.confirm_protect(ctx, false)?,
            "unprotect" if self.locked() => self.drawer(ctx, Drawer::Unprotect)?,
            "confirmUnprotect" => self.confirm_protect(ctx, true)?,
            "relock" => self.relock(ctx)?,
            "delete" => self.drawer(ctx, Drawer::Delete)?,
            "confirmDelete" if self.drawer == Drawer::Delete => {
                self.begin(
                    ctx,
                    Operation::Delete,
                    self.auth(json!({"op":"delete","id":self.id(),"rev":self.rev()})),
                )?;
            }
            "review" => self.drawer(ctx, Drawer::Review)?,
            "insertLedger"
                if self.drawer == Drawer::Insert && self.new_table.is_none() && !self.locked() =>
            {
                self.dismiss(ctx);
                self.insert_reference("ledger");
            }
            "ledger" if self.locked() => ctx.toast("加锁笔记无法关联新账目"),
            "ledger" if !matches!(self.drawer, Drawer::None | Drawer::More | Drawer::Insert) => {
                ctx.toast("请先完成当前操作，再关联账目");
            }
            "ledger" => {
                self.save(ctx, false)?;
                ctx.go(Route::Ledger {
                    date: if self.date().is_empty() {
                        Local::now().date_naive().to_string()
                    } else {
                        self.date().to_owned()
                    },
                    note_id: (!self.id().is_empty()).then(|| self.id().to_owned()),
                });
            }
            "format" => self.drawer(ctx, Drawer::Format)?,
            "outline" => self.drawer(ctx, Drawer::Outline)?,
            "references" => self.drawer(ctx, Drawer::References)?,
            "backlinks" => self.drawer(ctx, Drawer::Backlinks)?,
            "linksIn" | "linksOut" => self.show_direction(action == "linksOut"),
            "attachments" => self.drawer(ctx, Drawer::Attachments)?,
            "attach" => {
                if let Some(path) = rfd::FileDialog::new().set_title("添加本机附件").pick_file()
                {
                    self.dismiss(ctx);
                    self.attach_file(ctx, &path)?;
                }
            }
            "prevPage" => self.offset = self.offset.saturating_sub(self.page_size),
            "nextPage" => {
                self.offset = self
                    .offset
                    .saturating_add(self.page_size)
                    .min(self.items.len())
            }
            "clearSelection" => self.selected = None,
            _ if action.starts_with("fmt:") => {
                self.dismiss(ctx);
                if !self.editor.command(&action[4..]) {
                    ctx.toast("当前位置无法执行该操作");
                }
            }
            _ if action.starts_with("pick:") => self.pick(ctx, action[5..].parse()?)?,
            _ if self.drawer == Drawer::Insert && action.starts_with("openTable:") => {
                let index = action["openTable:".len()..].parse::<usize>()?;
                let table = self.items.get(index).context("表格列表已变化")?;
                let id = s(table, "id");
                ensure!(table["kind"] == "table" && internal_id(id), "表格不可打开");
                ctx.go(Route::Table(id.to_owned()));
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn submit(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        match (self.drawer, id) {
            (Drawer::Details, _) => self.apply_details(ctx)?,
            (Drawer::Insert, "tableName") => self.create_table(ctx)?,
            (Drawer::References, "refQuery") if !self.items.is_empty() => self.pick(ctx, 0)?,
            (Drawer::Protect | Drawer::ProtectCopy, "setPassword") => ctx.focus("repeatPassword"),
            (Drawer::Protect | Drawer::ProtectCopy, "repeatPassword") => {
                self.confirm_protect(ctx, false)?
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if self.drawer != Drawer::None {
            if dy.abs() >= 0.5 {
                let steps = (dy.abs() / 56.).ceil() as usize;
                self.offset = if dy < 0. {
                    self.offset.saturating_sub(steps)
                } else {
                    self.offset
                        .saturating_add(steps)
                        .min(self.items.len().saturating_sub(self.page_size))
                };
            }
        } else if self.body.contains(x, y) {
            if dx != 0. {
                self.editor.scroll_table(x, y, dx);
            }
            if dy != 0. {
                self.editor.scroll(dy);
            }
        }
    }

    pub(super) fn mouse_down(&mut self, ctx: &mut Ctx, x: f32, y: f32, shift: bool) -> Result<()> {
        if !self.querying()
            && !shift
            && !shortcut(ctx.mods)
            && let Some(table) = self.editor.table_at(x, y).filter(|id| internal_id(id))
        {
            ctx.go(Route::Table(table));
            return Ok(());
        }
        if !self.querying()
            && shortcut(ctx.mods)
            && let Some(link) = self.editor.link_at(x, y)
        {
            if let Some(id) = link.strip_prefix("asset://").filter(|id| internal_id(id)) {
                self.export_asset(ctx, id)?;
            } else if let Some(id) = link.strip_prefix("table:").filter(|id| internal_id(id)) {
                ctx.go(Route::Table(id.to_owned()));
            } else {
                self.open_link(ctx, &link)?;
            }
            return Ok(());
        }
        self.dragging = true;
        let count = match self.last_click {
            Some((last, lx, ly, n))
                if last.elapsed() < Duration::from_millis(390)
                    && (lx - x).abs() + (ly - y).abs() < 6. =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((Instant::now(), x, y, count));
        self.editor.click(x, y, shift, count);
        Ok(())
    }

    pub(super) fn key(&mut self, ctx: &mut Ctx, key: &Key, mods: ModifiersState) -> Result<()> {
        if self.drawer == Drawer::More {
            let rows = self.more_rows();
            let count = rows.len();
            match key {
                Key::Named(NamedKey::ArrowDown) => {
                    self.selected = Some(self.selected.map_or(0, |i| (i + 1) % count))
                }
                Key::Named(NamedKey::ArrowUp) => {
                    self.selected =
                        Some(self.selected.map_or(count - 1, |i| (i + count - 1) % count))
                }
                Key::Named(NamedKey::Enter) => {
                    if let Some((id, ..)) = self.selected.and_then(|i| rows.get(i)) {
                        self.action(ctx, id)?;
                    }
                }
                Key::Named(NamedKey::Escape) => self.dismiss(ctx),
                _ => {}
            }
            return Ok(());
        }
        if self.drawer != Drawer::None {
            if self.drawer == Drawer::Backlinks {
                match key {
                    Key::Named(NamedKey::ArrowLeft) => self.show_direction(false),
                    Key::Named(NamedKey::ArrowRight) => self.show_direction(true),
                    Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp)
                        if !self.items.is_empty() =>
                    {
                        let count = self.items.len();
                        let next = if *key == Key::Named(NamedKey::ArrowDown) {
                            self.selected.map_or(0, |i| (i + 1) % count)
                        } else {
                            self.selected.map_or(count - 1, |i| (i + count - 1) % count)
                        };
                        self.selected = Some(next);
                        self.offset = self
                            .offset
                            .min(next)
                            .max((next + 1).saturating_sub(self.page_size.max(1)));
                    }
                    Key::Named(NamedKey::Enter) => {
                        if let Some(i) = self.selected {
                            self.pick(ctx, i)?;
                        }
                    }
                    _ => {}
                }
            }
            if matches!(key, Key::Named(NamedKey::Escape)) {
                self.dismiss(ctx);
            }
            return Ok(());
        }
        if self.composing {
            return Ok(());
        }
        if self.querying() {
            self.editor
                .key(key, shortcut(mods), mods.shift_key(), mods.alt_key());
            return Ok(());
        }
        let cmd = shortcut(mods);
        if let Key::Character(ch) = key
            && cmd
        {
            match ch.to_ascii_lowercase().as_str() {
                "s" => return self.save(ctx, false),
                "c" => return self.editor_action(ctx, "copy"),
                "x" => return self.editor_action(ctx, "cut"),
                "v" => return self.editor_action(ctx, "paste"),
                _ => {}
            }
        }
        self.editor.key(key, cmd, mods.shift_key(), mods.alt_key());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_targets_have_no_path_or_url_equivalents() {
        for id in [
            "",
            "..",
            "/a",
            "https://example.invalid",
            "asset://x",
            "A&x=1",
        ] {
            assert!(!internal_id(id));
        }
        assert!(internal_id("valid_A-1"));
    }

    #[test]
    fn deduplicate_tag_labels_without_collapsing_spaces() {
        assert_eq!(
            split_tags("  读书, 生活 片段，读书,,"),
            ["读书", "生活 片段"]
        );
    }
}
