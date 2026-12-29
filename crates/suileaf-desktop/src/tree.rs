//! 主窗口的笔记树。列表只取轻量快照，改名才读取目标笔记的完整版本。
//! 侧栏借用单行输入组件，切换焦点或退出编辑均不清空正文页面的表单。

mod model;
mod view;

use std::collections::HashSet;

use anyhow::ensure;
use winit::keyboard::{Key, NamedKey};

use crate::ui::*;
use model::{Kind, Model, Row};

const FIELD: &str = "tree.title";

/// 绑定开始输入时的对象和修订。后台刷新可移动可见行，不能把旧输入套用到新对象。
struct Edit {
    at: usize,
    create: bool,
    target: Row,
}

#[derive(Default)]
pub struct SidebarTree {
    model: Model,
    rows: Vec<Row>,
    collapsed: HashSet<String>,
    vault_id: Value,
    area: Rect,
    capacity: usize,
    offset: usize,
    residual: f32,
    edit: Option<Edit>,
    route: Option<Route>,
    drawn: bool,
}

impl SidebarTree {
    pub fn refresh(&mut self, ctx: &mut Ctx) -> Result<()> {
        if ctx.status["unlocked"] != true || self.vault_id != ctx.status["vaultId"] {
            self.cancel(ctx);
            *self = Self::default();
        }
        if ctx.status["unlocked"] != true {
            return Ok(());
        }
        self.vault_id = ctx.status["vaultId"].clone();
        let model = ctx.call(json!({"op":"sidebar"})).and_then(|snapshot| {
            Model::build(
                &snapshot["notes"],
                &snapshot["tables"],
                &snapshot["notebooks"],
            )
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
        self.rebuild();
        ctx.sidebar_dirty = false;
        if let Some(edit) = &mut self.edit {
            if let Some(at) = edit.locate(&self.rows) {
                edit.at = at;
            } else {
                self.cancel(ctx);
                ctx.error("侧栏条目已移除或上锁，请重新选择");
            }
        }
        ctx.redraw();
        Ok(())
    }

    fn rebuild(&mut self) {
        self.rows = self.model.rows(&self.collapsed);
        self.offset = self
            .offset
            .min(self.rows.len().saturating_sub(self.capacity));
        self.drawn = false;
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
        self.offset = self
            .offset
            .saturating_add_signed(steps)
            .min(self.rows.len().saturating_sub(self.capacity));
    }

    pub fn cancel(&mut self, ctx: &mut Ctx) {
        if self.edit.take().is_some() || ctx.focused(FIELD) {
            ctx.set(FIELD, "");
            if ctx.focused(FIELD) {
                ctx.focus("");
            }
        }
    }

    fn begin(&mut self, ctx: &mut Ctx, at: usize, create: bool) -> Result<()> {
        let target = self.rows.get(at).context("未找到侧栏条目")?;
        if create {
            ensure!(target.key == "notebooks", "未找到笔记本分组");
        } else {
            ensure!(editable(target), "请先解锁或选择可重命名的条目");
            ensure!(
                target.kind != Kind::Table
                    || !matches!(&self.route, Some(Route::Table(id)) if *id == target.id),
                "请点按当前表格的标题修改名称"
            );
        }
        ctx.set(FIELD, if create { "" } else { &target.title });
        ctx.focus(FIELD);
        self.edit = Some(Edit {
            at,
            create,
            target: target.clone(),
        });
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
                    "tree.new" if row.kind == Kind::Folder => {
                        self.cancel(ctx);
                        ctx.go(Route::NewIn(row.path));
                    }
                    "tree.open" => {
                        self.cancel(ctx);
                        match row.kind {
                            Kind::Header | Kind::Folder => {
                                if !self.collapsed.remove(&row.key) {
                                    self.collapsed.insert(row.key);
                                }
                                self.rebuild();
                            }
                            Kind::Note => ctx.go(Route::Note(row.id)),
                            Kind::Table => ctx.go(Route::Table(row.id)),
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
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
            ctx.toast("已新建笔记本");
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
            ctx.toast("已重命名");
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

fn rename_request(row: &Row, title: &str, mut current: Value) -> Result<Value> {
    let kind = match row.kind {
        Kind::Note => "note",
        Kind::Table => "table",
        _ => bail!("无法重命名此条目"),
    };
    ensure!(
        editable(row)
            && current["kind"] == kind
            && current["id"] == row.id
            && current["rev"] == row.rev
            && current["deleted"] != true
            && current["locked"] != true
            && current["conflict"] != true,
        "笔记状态已变化，请刷新后重新命名"
    );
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
