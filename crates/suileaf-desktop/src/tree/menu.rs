//! 右键菜单从同一帧的可见行生成，执行时再核对身份。命令只携带行号，不携带标题或路径。
use super::*;
use crate::context_menu::Item;
use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) struct Place {
    pub item: Value,
    pub label: String,
    pub trail: String,
    pub icon: String,
}

impl SidebarTree {
    /// 从完整层级生成一份可选目标。排除自身与整棵子树，折叠状态不影响搜索。
    pub(crate) fn destinations(&self, source: &Value) -> Vec<Place> {
        let rows = self
            .model
            .rows(&HashSet::from(["recent".into(), "favorites".into()]));
        let mut places = vec![Place {
            item: json!({"kind":"root"}),
            label: "根目录".into(),
            trail: String::new(),
            icon: String::new(),
        }];
        let mut ancestors = Vec::new();
        let mut notes = Vec::new();
        let mut skip = None;
        for row in &rows {
            if row.kind == Kind::Header || skip.is_some_and(|depth| row.depth > depth) {
                continue;
            }
            skip = None;
            ancestors.truncate(row.depth);
            if row.id == source["id"] {
                skip = Some(row.depth);
                continue;
            }
            if source["kind"] == "notebook" && row.kind != Kind::Folder {
                continue;
            }
            if let Some(item) = row.move_ref() {
                // 长链不为每个后代复制完整祖先路径。展示直接关联的最近几层。
                let from = ancestors.len().saturating_sub(5);
                let trail = ancestors[from..].join(" › ");
                let destination = Place {
                    item,
                    label: row.label.clone(),
                    trail,
                    icon: row.icon.clone(),
                };
                if row.kind == Kind::Folder {
                    places.push(destination);
                } else {
                    notes.push(destination);
                }
                ancestors.push(row.label.as_str());
            }
        }
        // 大笔记本下的上千篇文档不能把其余笔记本挤出首屏。
        places.extend(notes);
        places
    }

    fn menu_row(&self, ctx: &Ctx, at: usize) -> Result<&Row> {
        ensure!(
            self.drawn
                && self.edit.is_none()
                && !ctx.sidebar_dirty
                && self.vault_id == ctx.status["vaultId"],
            "请先完成命名或刷新笔记树"
        );
        self.rows.get(at).context("请重新选择笔记或笔记本")
    }

    pub(crate) fn move_source(&self, ctx: &Ctx, at: usize) -> Result<(Value, String)> {
        let row = self.menu_row(ctx, at)?;
        ensure!(row.can_move(), "请先选择可移动的笔记或笔记本");
        Ok((row.move_ref().context("条目已变更")?, row.label.clone()))
    }

    pub(crate) fn document_target(&self, ctx: &Ctx, at: usize) -> Result<DocumentTarget> {
        let row = self.menu_row(ctx, at)?;
        ensure!(row.can_trash(), "请重新选择笔记或笔记本");
        Ok(DocumentTarget {
            kind: if row.kind == Kind::Folder {
                "notebook"
            } else {
                "note"
            },
            id: row.id.clone(),
            rev: row.rev.clone(),
            path: row.path.clone(),
            label: row.label.clone(),
        })
    }

    pub(crate) fn context_items(&self, x: f32, y: f32) -> Option<(String, Vec<Item>)> {
        if !self.drawn || !self.area.contains(x, y) {
            return None;
        }
        let line = ((y - self.area.y) / view::STEP) as usize;
        if line >= self.capacity || !view::row_at(self.area, line).contains(x, y) {
            return None;
        }
        let at = self.offset + line;
        let row = self.rows.get(at)?;
        let current_table = row.kind == Kind::Table
            && matches!(&self.route, Some(Route::Table(id)) if *id == row.id);
        let editing = self.edit.as_ref().is_some_and(|edit| edit.at == at);
        let mut stamp = DefaultHasher::new();
        (
            self.vault_id.as_str(),
            at,
            &row.key,
            &row.id,
            &row.rev,
            row.kind as u8,
            row.locked,
            row.collapsed,
            row.count,
            current_table,
            editing,
        )
            .hash(&mut stamp);
        let items = if editing || row.key == DRAFT {
            Vec::new()
        } else {
            row.menu(at, current_table)
        };
        Some((stamp.finish().to_string(), items))
    }

    pub(super) fn copy_label(&self, ctx: &mut Ctx, row: &Row, action: &str) -> Result<()> {
        ensure!(
            !ctx.sidebar_dirty && !row.locked && row.key != DRAFT,
            "条目已变化，请重新选择"
        );
        let kind = match row.kind {
            Kind::Folder => "notebook",
            Kind::Table => "table",
            Kind::Note => "note",
            Kind::Header => bail!("请选择笔记、笔记本或表格"),
        };
        // 仅由路径产生的父目录没有独立记录，此时只使用当前可见的目录名。
        if row.kind != Kind::Folder || !row.id.is_empty() {
            let current = ctx.call(json!({"op":"metadata","id":row.id}))?;
            verify_record(row, &current, kind)?;
        }
        let text = if action == "tree.path" {
            &row.path
        } else {
            &row.title
        };
        ensure!(!text.trim().is_empty(), "没有可复制的内容");
        ctx.copy(text)?;
        ctx.toast(if action == "tree.path" {
            "已复制笔记本路径"
        } else {
            "已复制名称"
        });
        Ok(())
    }
}

impl Row {
    fn can_move(&self) -> bool {
        editable(self)
            && matches!(self.kind, Kind::Note | Kind::Folder)
            && self.move_ref().is_some()
    }

    fn can_trash(&self) -> bool {
        self.key != DRAFT
            && !self.locked
            && match self.kind {
                Kind::Note => editable(self),
                Kind::Folder => !self.path.is_empty() && self.id.is_empty() == self.rev.is_empty(),
                _ => false,
            }
    }

    fn menu(&self, at: usize, current_table: bool) -> Vec<Item> {
        let mut items = vec![];
        let command = |name: &str| format!("tree.{name}:{at}");
        let open = command("open");
        let note = self.kind == Kind::Note;
        let folder = self.kind == Kind::Folder;
        if note || self.kind == Kind::Table {
            let (icon, label) = if self.locked {
                ("unlock", "解锁并打开")
            } else if note {
                ("notes", "打开笔记")
            } else {
                ("table", "打开表格")
            };
            items.push(Item::new(icon, label, open.clone()));
            if self.locked {
                return items;
            }
        }
        if self.key == "notebooks" {
            items.push(Item::new("folder-plus", "新建笔记本", "tree.create"));
            items.push(Item::new("file-plus", "新建笔记", "tree.new"));
        }
        if folder || (note && editable(self)) {
            let label = if folder {
                "新建笔记"
            } else {
                "新建子文档"
            };
            items.push(Item::new("file-plus", label, command("new")));
        }
        if self.count > 0 && !self.key.is_empty() {
            let (icon, label) = if self.collapsed {
                ("chevron-down", "展开")
            } else {
                ("chevron-up", "折叠")
            };
            items.push(Item::new(
                icon,
                label,
                if note { command("fold") } else { open },
            ));
        }
        if self.kind == Kind::Header {
            return items;
        }
        let can_rename = editable(self) && !current_table;
        if can_rename || can_pick_icon(self) {
            items.push(Item::separator());
            if can_rename {
                items.push(Item::new("write", "重命名", command("rename")));
            }
            if can_pick_icon(self) {
                items.push(Item::new("palette", "更换图标", command("icon")));
            }
        }
        if self.can_move() {
            items.push(Item::new("arrow-right", "移动到…", command("move")));
            items.push(Item::new(
                "refresh",
                "恢复同级默认排序",
                command("reset-order"),
            ));
        }
        let title = !self.title.trim().is_empty();
        let path = !self.path.is_empty() && (!folder || self.path.contains('/'));
        if title || path {
            items.push(Item::separator());
            if title {
                items.push(Item::new("copy", "复制名称", command("copy")));
            }
            if path {
                items.push(Item::new("folder", "复制笔记本路径", command("path")));
            }
        }
        if self.can_trash() {
            items.push(Item::separator());
            items.push(Item::new("trash", "移入回收站…", command("trash")));
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_commands_target_visible_rows_only_and_expire_on_changes() -> Result<()> {
        let mut tree = SidebarTree {
            model: Model::build(
                &json!([
                    {"id":"a","path":"花园","rev":"n1","title":"尝试种花"},
                    {"id":"b","locked":true,"rev":"n2","title":"不可见"}
                ]),
                &json!([]),
                &json!([{"id":"book","path":"花园","rev":"r1"}]),
            )?,
            area: Rect::new(5., 60., 206., 136.),
            capacity: 4,
            ..SidebarTree::default()
        };
        tree.rebuild();
        let book = tree.visible_row("path:花园")?;
        let row = view::row_at(tree.area, book);
        let (x, y) = (row.x + 40., row.y + 10.);
        assert!(tree.context_items(x, y).is_none());
        tree.drawn = true;
        let (first, entries) = tree.context_items(x, y).unwrap();
        assert!(entries.len() >= 4);
        assert!(tree.context_items(row.x - 5., y).is_none());
        assert!(tree.context_items(x, tree.area.bottom() + 1.).is_none());
        tree.rows[book].rev = "r2".into();
        assert_ne!(tree.context_items(x, y).unwrap().0, first);
        let note = tree.visible_row("note:b")?;
        let offscreen = view::row_at(tree.area, note);
        assert!(tree.context_items(x, offscreen.y + 10.).is_none());
        tree.offset = note + 1 - tree.capacity;
        let locked = view::row_at(tree.area, note - tree.offset);
        assert_eq!(tree.context_items(x, locked.y + 10.).unwrap().1.len(), 1);
        tree.offset = 0;
        tree.toggle("path:花园".into());
        assert!(tree.context_items(x, y).is_none());
        tree.drawn = true;
        assert_ne!(tree.context_items(x, y).unwrap().0, first);
        Ok(())
    }

    #[test]
    fn keyboard_context_icon_action_opens_the_bound_notebook_without_navigation() -> Result<()> {
        use crate::context_menu::Menu;
        use crate::notes::Notes;
        let temp = tempfile::tempdir()?;
        let mut ctx = Ctx::new(temp.path().join("vault"))?;
        ctx.status = ctx.call(json!({"op":"openLocal"}))?;
        let book = ctx.call(json!({"op":"createNotebook","path":"旅行"}))?;
        let mut tree = SidebarTree::default();
        tree.refresh(&mut ctx)?;
        tree.area = Rect::new(7., 90., 206., 170.);
        tree.capacity = 5;
        tree.drawn = true;
        let at = tree.visible_row("path:旅行")?;
        let row = view::row_at(tree.area, at);
        let mut menu = Menu::default();
        let mut panel = Notes::default();
        let key = |code| Input::Key(Key::Named(code), Default::default());
        let surface = Surface::default();
        menu.open(
            &mut ctx,
            &surface,
            &tree,
            &mut panel,
            &Route::Today,
            row.x + 60.,
            row.y + 10.,
        )?;
        assert!(menu.is_open());
        // 空笔记本依次提供新建、重命名和更换图标。方向键跳过分隔线。
        for _ in 0..3 {
            assert!(
                menu.event(&mut ctx, &tree, key(NamedKey::ArrowDown))?
                    .is_none()
            );
        }
        let action = menu
            .event(&mut ctx, &tree, key(NamedKey::Enter))?
            .context("未收到换图标动作")?;
        tree.event(&mut ctx, action)?;
        let req = ctx.icon_request.take().context("未产生笔记本图标请求")?;
        assert_eq!(req.notebook.as_deref(), Some("旅行"));
        assert_eq!(req.rev, book["rev"]);
        assert!(ctx.next.is_none() && !menu.is_open());
        Ok(())
    }
}
