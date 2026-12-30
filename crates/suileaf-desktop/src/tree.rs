//! 主窗口的笔记树。列表只取轻量快照，新建子文档或确认改名时核对原始修订。
//! 侧栏借用单行输入组件，切换焦点或退出编辑均不清空正文页面的表单。

mod drag;
mod menu;
mod model;
mod view;

pub(crate) use drag::Release;
pub(crate) use menu::Place;

use std::collections::HashSet;

use anyhow::ensure;
use winit::keyboard::{Key, NamedKey};

use crate::ui::*;
use model::{Kind, Model, Row};

/// 数据表卡片只分享本次可见标题，不再请求正文、行或附件。
pub(crate) type TableTitles =
    std::rc::Rc<std::collections::HashMap<String, plinth_typeset::NoteEmbed>>;

const FIELD: &str = "tree.title";
const DRAFT: &str = "draft";

/// 绑定开始输入时的对象和修订。后台刷新可移动可见行，不能把旧输入套用到新对象。
struct Edit {
    at: usize,
    create: bool,
    target: Row,
}

#[derive(Default)]
pub struct SidebarTree {
    model: Model,
    token: String,
    rows: Vec<Row>,
    collapsed: HashSet<String>,
    vault_id: Value,
    area: Rect,
    capacity: usize,
    offset: usize,
    residual: f32,
    drag: Option<drag::Drag>,
    edit: Option<Edit>,
    route: Option<Route>,
    open_note_id: Option<String>,
    drawn: bool,
}

impl SidebarTree {
    pub(crate) fn tree_token(&self, ctx: &Ctx) -> Result<&str> {
        ensure!(
            !ctx.sidebar_dirty
                && !self.token.is_empty()
                && ctx.status["unlocked"] == true
                && self.vault_id.is_string()
                && self.vault_id == ctx.status["vaultId"],
            "目录已经改变，请重新选择"
        );
        Ok(&self.token)
    }

    pub fn table_titles(&self, ctx: &Ctx) -> Option<&TableTitles> {
        (ctx.status["unlocked"] == true
            && !ctx.sidebar_dirty
            && self.vault_id.is_string()
            && self.vault_id == ctx.status["vaultId"])
            .then_some(&self.model.table_titles)
    }

    pub fn refresh(&mut self, ctx: &mut Ctx) -> Result<()> {
        if ctx.status["unlocked"] != true || self.vault_id != ctx.status["vaultId"] {
            self.cancel(ctx);
            *self = Self::default();
        }
        if ctx.status["unlocked"] != true {
            return Ok(());
        }
        self.vault_id = ctx.status["vaultId"].clone();
        let model = ctx
            .call(json!({"op":"sidebar","includeExpansion":true}))
            .and_then(|snapshot| {
                self.token = snapshot["treeToken"]
                    .as_str()
                    .context("缺少目录版本")?
                    .to_owned();
                let model = Model::ordered(
                    &snapshot["notes"],
                    &snapshot["tables"],
                    &snapshot["notebooks"],
                    &snapshot["bookOrder"],
                )?;
                self.collapsed =
                    model.restore_folds(&self.model, &self.collapsed, &snapshot["expansion"]);
                Ok(model)
            });
        // 同步或加锁后读取失败时不沿用上次的可见标题。
        match model {
            Ok(model) => self.model = model,
            Err(error) => {
                self.cancel(ctx);
                *self = Self::default();
                return Err(error.context("未能刷新笔记树"));
            }
        }
        if !self.rebuild() {
            self.cancel(ctx);
            ctx.error("侧栏条目已移除或上锁，请重新选择");
        }
        ctx.sidebar_dirty = false;
        ctx.redraw();
        Ok(())
    }

    /// 空白文档与待命名的笔记本只在界面中占一行。离开空稿不会写入数据库。
    fn rebuild(&mut self) -> bool {
        // 新快照或折叠改变行号，不能把未释放的手势移交给新行。
        self.drag = None;
        self.rows = self.model.rows(&self.collapsed);
        if self.open_note_id.is_none() {
            self.insert_draft();
        }
        let mut bound = true;
        if let Some(edit) = self.edit.as_mut() {
            if let Some(at) = edit.locate(&self.rows) {
                edit.at = at;
                if edit.create {
                    edit.at += 1;
                    self.rows.insert(edit.at, Row::new(Kind::Folder, ""));
                }
            } else {
                bound = false;
            }
        }
        self.offset = self
            .offset
            .min(self.rows.len().saturating_sub(self.capacity));
        self.drawn = false;
        bound
    }

    fn insert_draft(&mut self) {
        let key = match &self.route {
            Some(Route::New(None)) => "notebooks".to_owned(),
            Some(Route::NewIn(path)) => format!("path:{path}"),
            Some(Route::NewChild { parent_id, .. }) => format!("note:{parent_id}"),
            _ => return,
        };
        let Some(at) = self.rows.iter().position(|r| r.key == key && !r.locked) else {
            return;
        };
        let parent = &mut self.rows[at];
        if let Some(Route::NewChild { path, .. }) = &self.route
            && *path != parent.path
        {
            return;
        }
        parent.count += 1;
        // 首篇子文档仍是草稿时，模型中的父项还没有可折叠的持久化子节点。
        parent.collapsed = self.collapsed.contains(&parent.key);
        if parent.collapsed {
            return;
        }
        let mut draft = Row::new(Kind::Note, "未命名");
        draft.key = DRAFT.into();
        draft.depth = parent.depth + usize::from(parent.kind != Kind::Header);
        self.rows.insert(at + 1, draft);
    }

    /// 只在切换文档或首次保存草稿后展开祖先，不抢回用户手动折叠的目录。
    fn follow(&mut self, route: &Route, open_id: Option<&str>) -> bool {
        if self.route.as_ref() == Some(route) && self.open_note_id.as_deref() == open_id {
            return false;
        }
        let had_draft = self.open_note_id.is_none()
            && matches!(
                self.route,
                Some(Route::New(None) | Route::NewIn(_) | Route::NewChild { .. })
            );
        let opening_diary = self.route.is_none() && matches!(route, Route::Today);
        self.route = Some(route.clone());
        self.open_note_id = open_id.map(str::to_owned);
        // 启动和解锁自动载入今天的正文，不应替用户展开整条日记路径。
        if opening_diary {
            return false;
        }
        let mut changed = had_draft;
        if let Some(id) = open_id {
            changed |= self.model.reveal(id, &mut self.collapsed);
        } else {
            match route {
                Route::NewChild { parent_id, .. } => {
                    self.model.reveal(parent_id, &mut self.collapsed);
                    let key = format!("note:{parent_id}");
                    self.collapsed.remove(&key);
                    // 最近分组去重时，单独的根笔记可能只在快捷区可见。
                    if !self.rows.iter().any(|r| r.key == key) {
                        self.collapsed.insert("recent".into());
                    }
                    changed = true;
                }
                Route::NewIn(path) => {
                    self.expand(path);
                    changed = true;
                }
                Route::New(None) => {
                    self.collapsed.remove("notebooks");
                    changed = true;
                }
                Route::Note(id) => changed |= self.model.reveal(id, &mut self.collapsed),
                _ => {}
            }
        }
        if changed {
            self.rebuild();
        }
        true
    }

    /// 由宿主统一的 form::handle 先处理输入法与选区。只截获属于侧栏的剩余事件。
    pub fn owns(&self, ctx: &Ctx, input: &Input) -> bool {
        match input {
            Input::Action(id) | Input::Submit(id) | Input::Change(id) => id.starts_with("tree."),
            Input::Key(..) | Input::Preedit(_) | Input::Insert(_) | Input::Paste(_) => {
                self.edit.is_some() && ctx.focused(FIELD)
            }
            Input::Scroll(x, y, ..) | Input::Down(x, y, _) => self.area.contains(*x, *y),
            _ => false,
        }
    }

    pub fn event(&mut self, ctx: &mut Ctx, event: Input) -> Result<()> {
        if ctx.status["unlocked"] != true || self.vault_id != ctx.status["vaultId"] {
            self.cancel(ctx);
            *self = Self::default();
            return Ok(());
        }
        match event {
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Submit(id) if id == FIELD => self.accept(ctx)?,
            Input::Key(Key::Named(NamedKey::Escape), _) | Input::Down(..) => self.cancel(ctx),
            Input::Scroll(_, _, _, dy) if self.edit.is_none() => self.scroll(dy),
            _ => {}
        }
        ctx.redraw();
        Ok(())
    }

    fn scroll(&mut self, delta: f32) {
        self.residual += delta;
        let steps = (self.residual / view::STEP).trunc() as isize;
        self.residual -= steps as f32 * view::STEP;
        self.drawn &= steps == 0;
        self.offset = self
            .offset
            .saturating_add_signed(steps)
            .min(self.rows.len().saturating_sub(self.capacity));
    }

    pub fn cancel(&mut self, ctx: &mut Ctx) {
        self.drag = None;
        let previous = self.edit.take();
        if previous.as_ref().is_some_and(|edit| edit.create) {
            self.rebuild();
        }
        if previous.is_some() || ctx.focused(FIELD) {
            ctx.set(FIELD, "");
            if ctx.focused(FIELD) {
                ctx.focus("");
            }
        }
    }

    fn begin(&mut self, ctx: &mut Ctx, at: usize, create: bool) -> Result<()> {
        let target = self.rows.get(at).cloned().context("未找到侧栏条目")?;
        if create {
            ensure!(target.key == "notebooks", "未找到笔记本分组");
        } else {
            ensure!(editable(&target), "请先解锁或选择可重命名的条目");
            ensure!(
                target.kind != Kind::Table
                    || !matches!(&self.route, Some(Route::Table(id)) if *id == target.id),
                "请点按当前表格的标题修改名称"
            );
        }
        self.cancel(ctx);
        if create {
            self.collapsed.remove("notebooks");
            ctx.set(FIELD, "");
        } else {
            ctx.set(FIELD, &target.title);
        }
        ctx.form.select_all(FIELD);
        self.edit = Some(Edit { at, create, target });
        self.rebuild();
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        match action {
            "tree.cancel" => self.cancel(ctx),
            "tree.accept" => self.accept(ctx)?,
            "tree.new" => {
                self.cancel(ctx);
                ctx.go(Route::New(None));
            }
            "tree.table" => {
                self.cancel(ctx);
                ctx.go(Route::Table(String::new()));
            }
            "tree.create" => {
                let at = self
                    .rows
                    .iter()
                    .position(|r| r.key == "notebooks")
                    .context("请先刷新笔记树")?;
                self.begin(ctx, at, true)?;
            }
            _ => {
                // 快照变更后，旧帧的行号在下一次绘制前一律失效。
                if !self.drawn {
                    return Ok(());
                }
                let Some((action, index)) = action.split_once(':') else {
                    return Ok(());
                };
                let Ok(at) = index.parse::<usize>() else {
                    return Ok(());
                };
                let Some(row) = self.rows.get(at).cloned() else {
                    return Ok(());
                };
                match action {
                    "tree.rename" => self.begin(ctx, at, false)?,
                    "tree.new" if row.kind == Kind::Folder && !row.path.is_empty() => {
                        self.cancel(ctx);
                        self.route = None;
                        ctx.go(Route::NewIn(row.path));
                    }
                    "tree.new" if row.kind == Kind::Note && editable(&row) => {
                        let current = ctx.call(json!({"op":"metadata","id":row.id}))?;
                        verify_record(&row, &current, "note")?;
                        self.cancel(ctx);
                        self.route = None;
                        ctx.go(Route::NewChild {
                            parent_id: row.id,
                            path: row.path,
                        });
                    }
                    "tree.icon" if can_pick_icon(&row) => {
                        if let Some(anchor) = self.icon_anchor(at) {
                            self.cancel(ctx);
                            if row.kind == Kind::Folder {
                                ctx.pick_notebook_icon(row.path, row.id, row.rev, row.icon, anchor);
                            } else {
                                ctx.pick_icon(&row.id, &row.rev, &row.icon, anchor);
                            }
                        }
                    }
                    "tree.copy" | "tree.path" => self.copy_label(ctx, &row, action)?,
                    "tree.fold"
                        if row.kind == Kind::Note && row.count > 0 && !row.key.is_empty() =>
                    {
                        self.cancel(ctx);
                        self.toggle_branch(ctx, row)?;
                    }
                    "tree.open" if row.key != DRAFT => {
                        self.cancel(ctx);
                        match row.kind {
                            Kind::Header | Kind::Folder => self.toggle_branch(ctx, row)?,
                            Kind::Note => {
                                if self.open_note_id.as_deref() == Some(&row.id) {
                                    self.route = None;
                                }
                                ctx.go(Route::Note(row.id));
                            }
                            Kind::Table => ctx.go(Route::Table(row.id)),
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn toggle_branch(&mut self, ctx: &mut Ctx, row: Row) -> Result<()> {
        self.tree_token(ctx)?;
        // 唯一子项还是空白草稿时，库内尚无这个分支，沿用临时折叠。
        let draft_only = row.kind == Kind::Note
            && row.count == 1
            && self.open_note_id.is_none()
            && matches!(&self.route, Some(Route::NewChild { parent_id, .. }) if *parent_id == row.id);
        if !draft_only {
            ctx.call(json!({
                "op":"setTreeExpanded", "vaultId":self.vault_id, "key":row.fold_key(),
                "expanded":self.collapsed.contains(&row.key)
            }))?;
        }
        self.toggle(row.key);
        Ok(())
    }

    fn toggle(&mut self, key: String) {
        if !self.collapsed.remove(&key) {
            self.collapsed.insert(key);
        }
        self.rebuild();
    }

    fn accept(&mut self, ctx: &mut Ctx) -> Result<()> {
        let Some(edit) = &self.edit else {
            return Ok(());
        };
        let row = &edit.target;
        let name = ctx.field(FIELD).trim().to_owned();
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "请输入名称"
        );
        if edit.create {
            let result = ctx.call(json!({"op":"createNotebook","path":name}))?;
            let path = result["path"]
                .as_str()
                .filter(|p| !p.is_empty())
                .context("未能确认新笔记本，请刷新列表")?;
            self.cancel(ctx);
            self.expand(path);
            self.refresh(ctx)
                .context("笔记本已创建，暂时无法刷新列表")?;
            if let Some(index) = self
                .rows
                .iter()
                .position(|r| r.kind == Kind::Folder && r.path == path)
            {
                self.offset = self
                    .offset
                    .clamp(index.saturating_sub(self.capacity.saturating_sub(1)), index);
            }
            return Ok(());
        }
        if row.title == name {
            self.cancel(ctx);
            return Ok(());
        }
        ensure!(editable(row), "条目不可修改");
        if row.kind == Kind::Note && ctx.open_note_id.as_deref() == Some(row.id.as_str()) {
            // 当前笔记可能有尚未落盘的正文，交由其编辑会话统一处理。
            ctx.go(Route::Rename(row.id.clone(), name));
        } else if row.kind == Kind::Folder {
            let new_path = renamed_path(&row.path, &name)?;
            ctx.go(Route::RenameNotebook {
                path: row.path.clone(),
                new_path,
                rev: row.rev.clone(),
            });
        } else {
            let current = ctx.call(json!({"op":"get","id":row.id}))?;
            let response = ctx.call(rename_request(row, &name, current)?)?;
            ensure!(
                response["id"] == row.id && response["title"] == name,
                "未能确认名称，请刷新笔记树"
            );
            self.cancel(ctx);
            self.refresh(ctx).context("名称已保存，暂时无法刷新列表")?;
            return Ok(());
        }
        self.cancel(ctx);
        Ok(())
    }

    fn expand(&mut self, path: &str) {
        self.collapsed.remove("notebooks");
        let mut ancestor = Some(path);
        while let Some(current) = ancestor {
            self.collapsed.remove(&format!("path:{current}"));
            ancestor = current.rsplit_once('/').map(|(parent, _)| parent);
        }
    }
}

impl Edit {
    fn locate(&self, rows: &[Row]) -> Option<usize> {
        let same = |r: &Row| {
            r.kind == self.target.kind
                && !r.locked
                && r.id == self.target.id
                && r.key == self.target.key
        };
        if rows.get(self.at).is_some_and(same) {
            Some(self.at)
        } else {
            rows.iter().position(same)
        }
    }
}

fn can_pick_icon(row: &Row) -> bool {
    match row.kind {
        Kind::Folder => !row.path.is_empty() && !row.locked,
        Kind::Note => editable(row),
        _ => false,
    }
}

fn editable(row: &Row) -> bool {
    row.kind != Kind::Header && !row.locked && !row.id.is_empty() && !row.rev.is_empty()
}

fn renamed_path(path: &str, name: &str) -> Result<String> {
    ensure!(
        !matches!(name, "" | "." | "..") && !name.contains(['/', '\\']),
        "重命名时请输入单个笔记本名称"
    );
    Ok(match path.rsplit_once('/') {
        Some((parent, _)) => format!("{parent}/{name}"),
        None => name.to_owned(),
    })
}

fn verify_record(row: &Row, current: &Value, kind: &str) -> Result<()> {
    ensure!(
        editable(row)
            && current["kind"] == kind
            && current["id"] == row.id
            && current["rev"] == row.rev
            && current["deleted"] == false
            && current["locked"] == false
            && current["conflict"] != true,
        "笔记状态已变化，请刷新后重试"
    );
    Ok(())
}

fn rename_request(row: &Row, title: &str, mut current: Value) -> Result<Value> {
    let kind = match row.kind {
        Kind::Note => "note",
        Kind::Table => "table",
        _ => bail!("无法重命名此条目"),
    };
    verify_record(row, &current, kind)?;
    let fields = current.as_object_mut().context("记录格式无效")?;
    for key in [
        "id",
        "kind",
        "rev",
        "locked",
        "deleted",
        "conflict",
        "choices",
        "updatedAt",
    ] {
        fields.remove(key);
    }
    fields.insert("title".into(), json!(title));
    Ok(json!({"op":"save","kind":kind,"id":row.id,"rev":row.rev,"data":current}))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
impl SidebarTree {
    pub(crate) fn visible_row(&self, key: &str) -> Result<usize> {
        self.rows
            .iter()
            .rposition(|row| row.key == key)
            .context("未找到预期的文档树行")
    }
}
