//! 侧栏快照只保留导航和重命名所需的字段。笔记本路径是库内逻辑名称，不用于文件访问。
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, NaiveDate};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Header,
    Folder,
    Note,
    Table,
}

#[derive(Clone)]
pub(super) struct Row {
    pub kind: Kind,
    pub id: String,
    pub rev: String,
    /// 保留原值供重命名使用。日期生成的显示名称不应回写成用户标题。
    pub title: String,
    pub label: String,
    pub icon: String,
    pub path: String,
    pub favorite: bool,
    pub locked: bool,
    pub key: String,
    pub collapsed: bool,
    pub depth: usize,
    pub count: usize,
}

impl Row {
    /// 目录行的路径会随改名、移动改变。已建笔记本按记录标识记住展开状态。
    pub(super) fn fold_key(&self) -> Cow<'_, str> {
        if self.kind == Kind::Folder && !self.id.is_empty() {
            format!("book:{}", self.id).into()
        } else {
            self.key.as_str().into()
        }
    }

    /// 创建尚未关联记录的展示行，供目录与内联新建输入使用。
    pub(super) fn new(kind: Kind, title: &str) -> Self {
        Self {
            kind,
            id: String::new(),
            rev: String::new(),
            title: title.to_owned(),
            label: title.to_owned(),
            icon: String::new(),
            path: String::new(),
            favorite: false,
            locked: false,
            key: String::new(),
            collapsed: false,
            depth: 0,
            count: 0,
        }
    }

    fn header(key: &str, title: &str, count: usize) -> Self {
        let mut row = Self::new(Kind::Header, title);
        row.key = key.to_owned();
        row.count = count;
        row
    }

    fn document(raw: &Value, kind: Kind) -> Result<Self> {
        let id = field(raw, "id");
        ensure!(!id.is_empty(), "侧栏记录缺少标识");
        // 不将附件、日期、原目录、修订号或收藏状态复制到独立锁的显示模型。
        if raw["locked"] == true {
            let mut row = Self::new(
                kind,
                if kind == Kind::Table {
                    "已上锁的表格"
                } else {
                    "已上锁的笔记"
                },
            );
            row.id = id.to_owned();
            row.title.clear();
            row.locked = true;
            return Ok(row);
        }
        let mut row = Self::new(kind, field(raw, "title"));
        row.id = id.to_owned();
        row.rev = field(raw, "rev").to_owned();
        // 展示目录可规范化，父子判定和创建子文档须保留原始路径。
        row.path = field(raw, "path").to_owned();
        row.favorite = raw["favorite"] == true;
        row.label = if kind == Kind::Table {
            match row.title.trim() {
                "" => "无标题表格".to_owned(),
                title => line(title, 100),
            }
        } else {
            row.icon = line(field(raw, "icon"), 4);
            note_label(raw)
        };
        Ok(row)
    }
}

fn field<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap_or_default()
}

fn line(text: &str, limit: usize) -> String {
    text.trim()
        .graphemes(true)
        .take(limit)
        .map(|g| {
            if g.chars().any(char::is_control) {
                " "
            } else {
                g
            }
        })
        .collect()
}

fn normalize(path: &str) -> String {
    path.split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// 只使用核心允许发送的短标题，不从原始正文补读。日期默认值和显示标题分开。
fn note_label(raw: &Value) -> String {
    let title = field(raw, "title").trim();
    let date = field(raw, "date");
    if title.is_empty() || title == date {
        let heading = field(raw, "firstLine").trim();
        // 归档到年、月后的日记保留日期，即使正文首行很长也先看得到是哪一天。
        if !field(raw, "parentId").is_empty()
            && field(raw, "path") == "日记"
            && let Ok(day) = NaiveDate::parse_from_str(date, "%Y-%m-%d")
        {
            let label = format!("{}日", day.day());
            if heading.is_empty() || heading == date || heading == label {
                return label;
            }
            return format!("{label}  {}", line(heading, 72));
        }
        if !heading.is_empty() {
            return line(heading, 72);
        }
        if !date.is_empty() {
            return line(date, 32);
        }
    }
    if title.is_empty() {
        "无标题笔记".to_owned()
    } else {
        line(title, 100)
    }
}

fn updated(raw: &Value) -> Option<i64> {
    ["updatedAt", "createdAt"]
        .into_iter()
        .find_map(|k| {
            DateTime::parse_from_rfc3339(field(raw, k))
                .ok()
                .map(|d| d.timestamp_micros())
        })
        .or_else(|| {
            NaiveDate::parse_from_str(field(raw, "date"), "%Y-%m-%d")
                .ok()?
                .and_hms_opt(0, 0, 0)
                .map(|d| d.and_utc().timestamp_micros())
        })
}

fn records(input: &Value) -> Result<impl Iterator<Item = &Value>> {
    let values = input.as_array().context("侧栏列表格式无效")?;
    ensure!(values.iter().all(Value::is_object), "侧栏条目格式无效");
    Ok(values
        .iter()
        .filter(|n| n["deleted"] != true && n["conflict"] != true))
}

struct Note<'a> {
    row: Row,
    parent: &'a str,
    stamp: Option<i64>,
    tree_order: u64,
}

fn sorted_notes(input: &Value) -> Result<Vec<Note<'_>>> {
    let mut entries = Vec::new();
    for raw in records(input)? {
        if raw["kind"].as_str().is_some_and(|k| k != "note") {
            continue;
        }
        let row = Row::document(raw, Kind::Note)?;
        let (stamp, parent) = if row.locked {
            (None, "")
        } else {
            (updated(raw), field(raw, "parentId"))
        };
        let tree_order = if row.locked {
            u64::MAX
        } else {
            raw["treeOrder"].as_u64().unwrap_or(u64::MAX)
        };
        entries.push(Note {
            row,
            parent,
            stamp,
            tree_order,
        });
    }
    entries.sort_unstable_by(|a, b| {
        a.row
            .locked
            .cmp(&b.row.locked)
            .then(b.stamp.cmp(&a.stamp))
            .then(a.row.label.cmp(&b.row.label))
            .then(a.row.id.cmp(&b.row.id))
    });
    Ok(entries)
}

/// 仅解析同一笔记本内可见的父项。临时缺少父文档时，子树保留在原笔记本顶层。
fn note_parents(notes: &[Note<'_>]) -> Result<Vec<Option<usize>>> {
    let mut ids = HashMap::with_capacity(notes.len());
    for (i, note) in notes.iter().enumerate() {
        ensure!(
            ids.insert(note.row.id.as_str(), i).is_none(),
            "侧栏收到重复文档，请刷新列表"
        );
    }
    let mut parents: Vec<_> = notes
        .iter()
        .map(|note| {
            ids.get(note.parent).copied().filter(|&i| {
                let parent = &notes[i].row;
                !parent.locked && parent.path == note.row.path
            })
        })
        .collect();

    // 同一次向上遍历再次经过的节点构成环。仅断开环上成员的入边，保留其余子树。
    // 遇到先前已处理的分支立即停止，超深文档链也只需线性工作量。
    let mut visited = vec![None; notes.len()];
    for start in 0..notes.len() {
        let mut cursor = Some(start);
        while let Some(i) = cursor {
            if let Some(mark) = visited[i] {
                if mark == start {
                    while let Some(j) = cursor {
                        cursor = parents[j].take();
                    }
                }
                break;
            }
            visited[i] = Some(start);
            cursor = parents[i];
        }
    }
    Ok(parents)
}

#[derive(Default)]
struct Folder {
    row: Option<Row>,
    children: BTreeMap<String, usize>,
    documents: Vec<Row>,
}

/// 用序号连接父子节点。导入深层路径时，构建、遍历和销毁都不递归调用。
struct Index {
    folders: Vec<Folder>,
    path_bytes: usize,
}

impl Index {
    fn new() -> Self {
        Self {
            folders: vec![Folder::default()],
            path_bytes: 0,
        }
    }

    fn folder(&mut self, path: &str, adding: bool) -> Result<usize> {
        let mut parent = 0;
        let mut end = 0;
        for (depth, name) in path.split('/').filter(|name| !name.is_empty()).enumerate() {
            end += usize::from(depth > 0) + name.len();
            let index = if let Some(&index) = self.folders[parent].children.get(name) {
                index
            } else {
                // 超深输入会令全部祖先路径所占空间呈平方增长。超预算时整批拒绝，避免部分树误导操作。
                self.path_bytes = self.path_bytes.saturating_add(end);
                ensure!(
                    self.path_bytes <= 32 * 1024 * 1024,
                    "目录结构过大，无法显示完整笔记树"
                );
                let mut row = Row::new(Kind::Folder, name);
                row.path = path[..end].to_owned();
                row.key = format!("path:{}", row.path);
                row.depth = depth;
                row.label = line(name, 100);
                let index = self.folders.len();
                self.folders[parent].children.insert(name.to_owned(), index);
                self.folders.push(Folder {
                    row: Some(row),
                    ..Folder::default()
                });
                index
            };
            if adding && let Some(folder) = self.folders[index].row.as_mut() {
                folder.count += 1;
            }
            parent = index;
        }
        Ok(parent)
    }

    fn notebook(&mut self, raw: &Value) -> Result<()> {
        let path = normalize(field(raw, "path"));
        ensure!(!path.is_empty(), "笔记本路径无效");
        let index = self.folder(&path, false)?;
        let row = self.folders[index].row.as_mut().context("笔记本缺少目录")?;
        let id = field(raw, "id");
        let rev = field(raw, "rev");
        ensure!(!id.is_empty() && !rev.is_empty(), "笔记本缺少标识或修订号");
        ensure!(
            row.id.is_empty() || (row.id == id && row.rev == rev),
            "同一路径收到多个笔记本，请先检查冲突"
        );
        row.id = id.to_owned();
        row.rev = rev.to_owned();
        row.icon = line(field(raw, "icon"), 1);
        Ok(())
    }

    fn add(&mut self, mut row: Row) -> Result<()> {
        let parent = self.folder(&normalize(&row.path), true)?;
        let branch = &mut self.folders[parent];
        row.depth += branch.row.as_ref().map_or(0, |r| r.depth + 1);
        branch.documents.push(row);
        Ok(())
    }

    fn flatten(mut self, items: &mut Vec<Row>, book_order: &Value) {
        let ranks: HashMap<_, _> = book_order
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .enumerate()
            .map(|(rank, path)| (path, rank))
            .collect();
        let root = &self.folders[0];
        items.push(Row::header(
            "notebooks",
            "笔记本",
            root.children.len() + root.documents.iter().filter(|r| r.depth == 0).count(),
        ));
        // 根目录与普通笔记本共用遍历顺序，未归档内容紧跟在一级目录之后。
        let mut stack = vec![(0, false)];
        while let Some((index, children_done)) = stack.pop() {
            let node = &mut self.folders[index];
            if children_done {
                items.append(&mut node.documents);
            } else {
                if let Some(folder) = node.row.take() {
                    items.push(folder);
                }
                stack.push((index, true));
                let mut children: Vec<_> = node.children.values().copied().collect();
                children.sort_by_key(|&i| {
                    self.folders[i]
                        .row
                        .as_ref()
                        .and_then(|r| ranks.get(r.path.as_str()))
                        .copied()
                        .unwrap_or(usize::MAX)
                });
                stack.extend(children.into_iter().rev().map(|index| (index, false)));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Model {
    pub(super) table_titles: super::TableTitles,
    items: Vec<Row>,
    /// 只有独立的未归档笔记可以从根节点去重。父文档和子文档须保留完整的层级关系。
    recent_roots: Vec<String>,
}

impl Model {
    fn notes(&mut self, notes: &Value, index: &mut Index) -> Result<()> {
        let entries = sorted_notes(notes)?;
        let parents = note_parents(&entries)?;
        let mut children = vec![Vec::new(); entries.len()];
        let mut roots = Vec::new();
        for (i, parent) in parents.iter().enumerate() {
            if let Some(p) = parent {
                children[*p].push(i);
            } else {
                roots.push(i);
            }
        }

        // 只重排同一级的索引。「最近」与「收藏」仍使用按修改时间排列的快照。
        for group in std::iter::once(&mut roots).chain(&mut children) {
            group.sort_by_key(|&i| entries[i].tree_order);
        }

        // 快捷分组只显示入口。折叠键、子文档计数和深度属于笔记本里的本体。
        let shortcuts = entries.len() > 4 || entries.iter().any(|n| !n.row.path.is_empty());
        let mut recent = Vec::new();
        let mut favorites = Vec::new();
        let mut documents = Vec::with_capacity(entries.len());
        for (i, entry) in entries.into_iter().enumerate() {
            let mut row = entry.row;
            if shortcuts && !row.locked && recent.len() < 4 {
                if row.path.is_empty() && parents[i].is_none() && children[i].is_empty() {
                    self.recent_roots.push(row.id.clone());
                }
                recent.push(row.clone());
            }
            if shortcuts && row.favorite {
                favorites.push(row.clone());
            }
            row.key = format!("note:{}", row.id);
            row.count = children[i].len();
            documents.push(Some(row));
        }
        for (key, title, group) in [("recent", "最近", recent), ("favorites", "收藏", favorites)]
        {
            if !group.is_empty() {
                self.items.push(Row::header(key, title, group.len()));
                self.items.extend(group);
            }
        }

        // 倒序压栈后以先序展开，折叠只需跳过更深的连续行。
        let mut stack: Vec<_> = roots.into_iter().rev().map(|i| (i, 0)).collect();
        while let Some((i, depth)) = stack.pop() {
            let mut row = documents[i].take().context("文档层级重复")?;
            row.depth = depth;
            index.add(row)?;
            stack.extend(children[i].iter().rev().map(|&child| (child, depth + 1)));
        }
        Ok(())
    }

    /// 从同一库的快照构建顺序稳定的树。快照无法完整表达时返回错误，不沿用过期的可编辑身份。
    #[cfg(test)]
    pub(super) fn build(notes: &Value, tables: &Value, notebooks: &Value) -> Result<Model> {
        Self::ordered(notes, tables, notebooks, &Value::Null)
    }

    pub(super) fn ordered(
        notes: &Value,
        tables: &Value,
        notebooks: &Value,
        book_order: &Value,
    ) -> Result<Model> {
        let mut index = Index::new();
        for book in records(notebooks)? {
            if book["locked"] != true {
                index.notebook(book)?;
            }
        }
        let mut model = Model::default();
        model.notes(notes, &mut index)?;
        let mut sheets = Vec::new();
        for raw in records(tables)? {
            // 旧版快照可能列出内置收支组件。普通表格保留原位置，收支只从文中打开。
            if raw["id"] == "ledger" || raw["kind"].as_str().is_some_and(|k| k != "table") {
                continue;
            }
            sheets.push(Row::document(raw, Kind::Table)?);
        }
        sheets.sort_unstable_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
        let titles = std::rc::Rc::make_mut(&mut model.table_titles);
        for sheet in sheets {
            if !sheet.locked {
                // Plinth 取 file_stem 绘制卡片。虚拟父级固定，保留标题中的点号，
                // 替换目录分隔符和盘符，任何平台都不把标题当成真实路径。
                let label = sheet
                    .label
                    .replace('/', "／")
                    .replace('\\', "＼")
                    .replace(':', "：");
                let card =
                    plinth_typeset::NoteEmbed::Found(format!("打开数据表/{label}.md").into());
                titles.insert(sheet.id.clone(), card);
            }
            index.add(sheet)?;
        }
        index.flatten(&mut model.items, book_order);
        Ok(model)
    }

    fn branches(&self) -> impl Iterator<Item = &Row> {
        self.items.iter().filter(|row| {
            !row.locked
                && !row.key.is_empty()
                && match row.kind {
                    Kind::Header | Kind::Folder => true,
                    Kind::Note => row.count > 0,
                    Kind::Table => false,
                }
        })
    }

    /// 刷新时保留本次会话中临时展开的路径，包括藏在折叠父项里的分支。
    /// 初次打开或新增分支才读本机选择。年、月等父文档默认收起。
    pub(super) fn restore_folds(
        &self,
        previous: &Self,
        collapsed: &HashSet<String>,
        saved: &Value,
    ) -> HashSet<String> {
        let current: HashMap<_, _> = previous
            .branches()
            .map(|r| (r.fold_key(), !collapsed.contains(&r.key)))
            .collect();
        self.branches()
            .filter(|row| {
                let key = row.fold_key();
                let expanded = current
                    .get(key.as_ref())
                    .copied()
                    .or_else(|| saved.get(key.as_ref()).and_then(Value::as_bool))
                    .unwrap_or(row.kind == Kind::Folder || row.key == "notebooks");
                !expanded
            })
            .map(|row| row.key.clone())
            .collect()
    }

    /// 展开目标所在的分组及祖先，保留目标本身和其他分支的折叠状态。
    /// 未找到目标或该分支已可见时返回 false。
    pub(super) fn reveal(&self, id: &str, collapsed: &mut HashSet<String>) -> bool {
        let Some(at) = self.items.iter().rposition(|r| {
            matches!(r.kind, Kind::Note | Kind::Folder) && r.id == id && !r.key.is_empty()
        }) else {
            return false;
        };
        let mut changed = collapsed.remove("notebooks");
        let mut depth = self.items[at].depth;
        for ancestor in self.items[..at].iter().rev() {
            if depth == 0 {
                break;
            }
            if ancestor.depth < depth {
                changed |= collapsed.remove(&ancestor.key);
                depth = ancestor.depth;
            }
        }
        changed
    }

    /// 分组和各级目录按独立的稳定键折叠。展开父目录时保留子目录原有状态。
    pub(super) fn rows(&self, collapsed: &HashSet<String>) -> Vec<Row> {
        let mut out = Vec::new();
        let mut hidden_group = false;
        let mut hidden_depth = None;
        let recent_visible = !collapsed.contains("recent");
        for item in &self.items {
            if item.kind == Kind::Header {
                hidden_group = false;
                hidden_depth = None;
            } else if hidden_group || hidden_depth.is_some_and(|depth| item.depth > depth) {
                continue;
            } else {
                hidden_depth = None;
            }
            if recent_visible
                && item.kind == Kind::Note
                && !item.key.is_empty()
                && self.recent_roots.contains(&item.id)
            {
                continue;
            }
            let mut row = item.clone();
            if recent_visible && row.key == "notebooks" {
                row.count = row.count.saturating_sub(self.recent_roots.len());
            }
            if !row.key.is_empty()
                && (row.kind != Kind::Note || row.count > 0)
                && collapsed.contains(&row.key)
            {
                row.collapsed = true;
                if row.kind == Kind::Header {
                    hidden_group = true;
                } else {
                    hidden_depth = Some(row.depth);
                }
            }
            out.push(row);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(model: &Model, closed: &[&str]) -> Vec<Row> {
        model.rows(&closed.iter().map(|key| (*key).to_owned()).collect())
    }

    #[test]
    fn table_cards_share_only_visible_titles_as_single_components() -> Result<()> {
        let model = Model::build(
            &json!([]),
            &json!([
                {"kind":"table","id":"sheet","title":"../C:\\行程.12"},
                {"kind":"table","id":"private","locked":true,"title":"锁定"},
                {"kind":"table","id":"removed","deleted":true,"title":"回收"},
                {"kind":"table","id":"conflict","conflict":true,"title":"冲突"}
            ]),
            &json!([]),
        )?;
        assert_eq!(model.table_titles.len(), 1);
        let plinth_typeset::NoteEmbed::Found(label) = &model.table_titles["sheet"] else {
            panic!("没有可见的表名");
        };
        assert_eq!(label.parent(), Some(std::path::Path::new("打开数据表")));
        assert_eq!(label.file_stem().unwrap(), "..／C：＼行程.12");
        Ok(())
    }

    #[test]
    fn all_ancestors_are_visible_and_only_explicit_notebooks_are_renamable() -> Result<()> {
        let model = Model::build(
            &json!([
                {"kind":"note","id":"note","path":" /生活/相册//冬日/ ","title":"雪景"},
                {"kind":"note","id":"parent","path":"生活","title":"目录"},
                {"kind":"note","id":"loose","title":"未整理"},
                {"kind":"note","id":"locked","locked":true}
            ]),
            &json!([{"id":"ledger","kind":"table"},{"id":"prices","kind":"table","path":"生活/相册","title":"相纸"}]),
            &json!([{"id":"empty","path":"生活/空白","rev":"r1"},{"id":"book","path":"生活","rev":"r2"}]),
        )?;
        let visible = rows(&model, &["recent"]);
        let folders = visible
            .iter()
            .filter(|r| r.kind == Kind::Folder)
            .collect::<Vec<_>>();
        assert_eq!(folders.len(), 4);
        let root = folders.iter().find(|r| r.path == "生活").unwrap();
        assert_eq!(
            (root.id.as_str(), root.rev.as_str(), root.depth, root.count),
            ("book", "r2", 0, 3)
        );
        let last = folders.iter().find(|r| r.label == "冬日").unwrap();
        assert!(last.rev.is_empty() && last.id.is_empty());
        assert_eq!((last.depth, last.count), (2, 1));
        assert!(
            visible
                .iter()
                .any(|r| r.id == "empty" && r.count == 0 && r.depth == 1)
        );
        assert!(
            visible
                .iter()
                .any(|r| r.id == "prices" && r.kind == Kind::Table && r.depth == 2)
        );
        assert!(visible.iter().any(|r| r.id == "note" && r.depth == 3));
        let partial = rows(&model, &["path:生活/相册", "recent"]);
        assert!(!partial.iter().any(|r| r.id == "note" || r.id == "prices"));
        assert!(partial.iter().any(|r| r.id == "empty"));
        assert!(partial.iter().any(|r| r.id == "parent"));
        assert!(
            partial
                .iter()
                .any(|r| r.key == "path:生活/相册" && r.collapsed)
        );
        assert_eq!(visible.iter().filter(|r| r.id == "prices").count(), 1);
        assert!(visible.iter().any(|r| r.id == "loose" && r.depth == 0));
        assert!(!visible.iter().any(|r| r.id == "ledger"));
        let closed = rows(&model, &["notebooks", "recent"]);
        assert!(closed.iter().all(|r| r.kind == Kind::Header));
        Ok(())
    }

    #[test]
    fn locked_content_cannot_leak_into_groups_or_rename_fields() -> Result<()> {
        let model = Model::build(
            &json!([
                {"id":"secret","locked":true,"rev":"rev","path":"secret","title":"secret",
                 "icon":"star","favorite":true,"firstLine":"secret","date":"2026-06-02"},
                {"id":"conflict","conflict":true,"path":"pending"},
                {"id":"gone","deleted":true,"path":"gone"},
                {"id":"row","kind":"row","path":"other"}
            ]),
            &json!([]),
            &json!([{"id":"hidden","locked":true,"path":"book"}]),
        )?;
        let all = rows(&model, &[]);
        assert!(
            !all.iter()
                .any(|r| r.kind == Kind::Folder || r.key == "recent" || r.key == "favorites")
        );
        let notes = all
            .iter()
            .filter(|r| r.kind == Kind::Note)
            .collect::<Vec<_>>();
        assert_eq!(notes.len(), 1);
        let note = notes[0];
        assert!(note.locked && !note.favorite);
        assert_eq!(note.label, "已上锁的笔记");
        assert!(
            note.icon.is_empty()
                && note.title.is_empty()
                && note.path.is_empty()
                && note.rev.is_empty()
        );
        Ok(())
    }

    #[test]
    fn daily_documents_keep_the_day_visible_without_overwriting_manual_titles() {
        let mut day = json!({
            "path":"日记", "date":"2026-12-29", "title":"2026-12-29",
            "firstLine":"河边散步", "parentId":"month"
        });
        assert_eq!(note_label(&day), "29日  河边散步");
        day["firstLine"] = Value::Null;
        assert_eq!(note_label(&day), "29日");
        day["title"] = json!("秋日傍晚");
        assert_eq!(note_label(&day), "秋日傍晚");
    }

    #[test]
    fn tree_orders_siblings_without_disturbing_shortcuts_or_splitting_branches() -> Result<()> {
        let model = Model::build(
            &json!([
                {"id":"year","title":"2032","path":"日记","treeOrder":5},
                {"id":"oct","title":"10月","path":"日记","parentId":"year","treeOrder":4},
                {"id":"feb","title":"2月","path":"日记","parentId":"year","treeOrder":3},
                {"id":"last","date":"2032-02-23","path":"日记","parentId":"feb","favorite":true,"treeOrder":2},
                {"id":"first","date":"2032-02-01","path":"日记","parentId":"feb","favorite":true,"treeOrder":0},
                {"id":"other","date":"2032-10-01","path":"日记","parentId":"oct","treeOrder":1}
            ]),
            &json!([]),
            &json!([]),
        )?;
        let all = rows(&model, &[]);
        let order = all
            .iter()
            .filter(|row| row.kind == Kind::Note && !row.key.is_empty())
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(order, ["year", "feb", "first", "last", "oct", "other"]);
        assert_eq!(all[1].id, "other");
        let favorites = all.iter().position(|row| row.key == "favorites").unwrap();
        assert_eq!(all[favorites + 1].id, "last");
        assert_eq!(all[favorites + 2].id, "first");
        Ok(())
    }

    #[test]
    fn latest_four_by_absolute_time_keep_distinct_same_day_records() -> Result<()> {
        let model = Model::build(
            &json!([
                {"id":"one","date":"2026-01-01","title":"2026-01-01","firstLine":"晨间","updatedAt":"2026-01-01T12:30:00+08:00"},
                {"id":"two","date":"2026-01-01","title":"晚间","firstLine":"忽略","updatedAt":"2026-01-01T06:00:00Z"},
                {"id":"three","updatedAt":"2026-01-01T05:00:00Z","firstLine":"取第一行"},
                {"id":"four","date":"2025-12-31"},
                {"id":"five","date":"2025-01-02","favorite":true}
            ]),
            &json!([{"id":"rates","title":"折算"},{"id":"ledger"}]),
            &json!([]),
        )?;
        let all = rows(&model, &[]);
        let recent = all
            .iter()
            .skip(1)
            .take_while(|r| r.kind == Kind::Note)
            .collect::<Vec<_>>();
        assert_eq!(
            recent.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["two", "three", "one", "four"]
        );
        assert_eq!(recent[0].label, "晚间");
        assert_eq!(recent[1].label, "取第一行");
        assert_eq!(recent[2].label, "晨间");
        assert_eq!(recent[2].title, "2026-01-01");
        assert_eq!(recent[3].label, "2025-12-31");
        assert!(all.iter().any(|r| r.favorite && r.id == "five"));
        assert_eq!(
            all.iter().find(|r| r.kind == Kind::Table).unwrap().id,
            "rates"
        );
        Ok(())
    }

    #[test]
    fn notes_and_tables_share_the_notebook_root_without_extra_groups() -> Result<()> {
        let sheets = json!([{"id":"ledger","kind":"table","favorite":true}]);
        let empty = Model::build(&json!([]), &sheets, &json!([]))?;
        let visible = rows(&empty, &[]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].key, "notebooks");
        assert_eq!(visible[0].count, 0);
        let sheets = json!([{"id":"ledger","kind":"table"},{"id":"monthly","kind":"table","title":"收支流水"}]);
        for n in 1usize..=4 {
            let notes = Value::Array((0..n).map(|i| json!({
                "id": i.to_string(), "title": "一篇", "favorite": i == 0, "locked": i == 3
            })).collect());
            let model = Model::build(&notes, &sheets, &json!([]))?;
            let visible = rows(&model, &[]);
            assert_eq!(visible.len(), n + 2);
            assert_eq!(visible[0].key, "notebooks");
            assert_eq!(visible[0].count, n + 1);
            assert_eq!(visible.iter().filter(|r| r.kind == Kind::Note).count(), n);
            assert!(!visible.iter().any(|r| r.id == "ledger"));
            assert!(
                visible
                    .iter()
                    .any(|r| r.id == "monthly" && r.label == "收支流水")
            );
            assert_eq!(rows(&model, &["notebooks"]).len(), 1);
        }
        Ok(())
    }

    #[test]
    fn collapsing_recent_restores_the_complete_root() -> Result<()> {
        let model = Model::build(
            &json!([{"id":"1"},{"id":"2"},{"id":"3"},{"id":"4"},{"id":"5"}]),
            &json!([{"id":"ledger"},{"id":"log","path":"记录","favorite":true}]),
            &json!([]),
        )?;
        for collapsed in [&[][..], &["recent"][..]] {
            let visible = rows(&model, collapsed);
            for id in ["1", "2", "3", "4", "5", "log"] {
                assert_eq!(visible.iter().filter(|r| r.id == id).count(), 1);
            }
            let root = visible.iter().find(|r| r.key == "notebooks").unwrap();
            assert_eq!(root.count, if collapsed.is_empty() { 2 } else { 6 });
            assert!(
                visible
                    .iter()
                    .all(|r| r.key != "tables" && r.key != "unfiled")
            );
        }
        Ok(())
    }

    #[test]
    fn parent_ids_survive_renames_and_reveal_only_the_selected_branch() -> Result<()> {
        let mut notes = json!([
            {"id":"day", "title":"29 日", "parentId":"month", "path":"生活/日记", "icon":"🧑‍🌾"},
            {"id":"month", "title":"12 月", "parentId":"year", "path":"生活/日记"},
            {"id":"other", "title":"12 月", "parentId":"year", "path":"生活/日记"},
            {"id":"year", "title":"2026 年", "path":"生活/日记"},
            {"id":"other-day", "title":"29 日", "parentId":"other", "path":"生活/日记"}
        ]);
        for title in ["2026 年", "这一年"] {
            notes[3]["title"] = json!(title);
            let model = Model::build(&notes, &json!([]), &json!([]))?;
            let visible = rows(&model, &["recent"]);
            let docs: Vec<_> = visible
                .iter()
                .filter(|row| row.kind == Kind::Note)
                .map(|row| (row.key.as_str(), row.depth, row.count))
                .collect();
            assert_eq!(
                docs,
                [
                    ("note:year", 2, 2),
                    ("note:month", 3, 1),
                    ("note:day", 4, 0),
                    ("note:other", 3, 1),
                    ("note:other-day", 4, 0)
                ]
            );
            let mut closed = [
                "notebooks",
                "path:生活",
                "path:生活/日记",
                "note:year",
                "note:month",
                "note:other",
                "note:day",
                "recent",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            assert!(!model.reveal("gone", &mut closed));
            assert!(model.reveal("day", &mut closed));
            assert!(!model.reveal("day", &mut closed));
            assert_eq!(closed.len(), 3);
            assert!(
                closed.contains("recent")
                    && closed.contains("note:day")
                    && closed.contains("note:other")
            );
            let selected = model.rows(&closed);
            assert!(!selected.iter().any(|row| row.id == "other-day"));
            assert!(
                selected
                    .iter()
                    .any(|row| row.id == "day" && row.icon == "🧑‍🌾")
            );
        }
        Ok(())
    }

    #[test]
    fn recent_and_favorites_do_not_split_the_document_hierarchy() -> Result<()> {
        let model = Model::build(
            &json!([
                {"id":"a", "favorite":true}, {"id":"b", "parentId":"a"},
                {"id":"c", "parentId":"b"}, {"id":"d"}, {"id":"e"}
            ]),
            &json!([]),
            &json!([]),
        )?;
        let visible = rows(&model, &[]);
        assert_eq!(
            visible.iter().find(|r| r.key == "notebooks").unwrap().count,
            2
        );
        assert_eq!(visible.iter().filter(|r| r.id == "d").count(), 1);
        assert!(
            visible
                .iter()
                .filter(|r| r.key.is_empty())
                .all(|r| r.count == 0 && r.depth == 0)
        );
        assert!(visible.iter().any(|r| r.key == "note:c" && r.depth == 2));
        let folded = rows(&model, &["note:a"]);
        assert!(
            folded
                .iter()
                .any(|r| r.id == "a" && r.collapsed && r.count == 1)
        );
        assert!(
            folded
                .iter()
                .any(|r| r.id == "a" && r.favorite && !r.collapsed)
        );
        assert!(
            !folded
                .iter()
                .any(|r| r.key == "note:b" || r.key == "note:c")
        );
        assert!(folded.iter().any(|r| r.id == "b" && r.key.is_empty()));
        assert!(folded.iter().any(|r| r.key == "note:e"));
        Ok(())
    }

    #[test]
    fn invalid_links_do_not_hide_notes_or_expose_locked_metadata() -> Result<()> {
        let model = Model::build(
            &json!([
                {"id":"a", "parentId":"b"}, {"id":"b", "parentId":"c"},
                {"id":"c", "parentId":"b"}, {"id":"self", "parentId":"self"},
                {"id":"locked", "locked":true, "parentId":"b", "title":"私密", "path":"隐藏"},
                {"id":"public", "parentId":"locked"},
                {"id":"outside", "parentId":"b", "path":"其他"},
                {"id":"orphan", "parentId":"missing"},
                {"id":"pending", "conflict":true}, {"id":"child", "parentId":"pending"},
                {"id":"deleted", "deleted":true}, {"id":"survivor", "parentId":"deleted"}
            ]),
            &json!([]),
            &json!([]),
        )?;
        let visible = rows(&model, &["recent", "note:locked"]);
        assert!(visible.iter().any(|r| r.id == "locked" && !r.collapsed));
        let found: HashMap<_, _> = visible
            .iter()
            .filter(|r| r.kind == Kind::Note)
            .map(|r| (r.id.as_str(), (r.depth, r.count)))
            .collect();
        assert_eq!(found.len(), 10);
        for id in [
            "c", "self", "locked", "public", "orphan", "child", "survivor",
        ] {
            assert_eq!(found[id], (0, 0));
        }
        assert_eq!(found["b"], (0, 1));
        assert_eq!(found["a"], (1, 0));
        assert_eq!(found["outside"], (1, 0));
        assert!(
            !visible
                .iter()
                .any(|r| r.label == "私密" || r.path == "隐藏")
        );
        Ok(())
    }

    #[test]
    fn very_deep_chains_keep_stable_order_without_call_stack_growth() -> Result<()> {
        const COUNT: usize = 8192;
        let notes = Value::Array(
            (0..COUNT)
                .map(|i| {
                    json!({
                        "id": format!("{i:04}"),
                        "parentId": format!("{:04}", i + 1),
                        "title": "同名"
                    })
                })
                .collect(),
        );
        let model = Model::build(&notes, &json!([]), &json!([]))?;
        let folded = rows(&model, &["recent", "note:8191"]);
        assert_eq!(folded.iter().filter(|r| r.kind == Kind::Note).count(), 1);
        let mut closed = [
            "recent".to_owned(),
            "note:8191".to_owned(),
            "note:0001".to_owned(),
        ]
        .into_iter()
        .collect();
        assert!(model.reveal("0000", &mut closed));
        let all = model.rows(&closed);
        assert_eq!(all.iter().filter(|r| r.kind == Kind::Note).count(), COUNT);
        assert!(
            all.last()
                .is_some_and(|r| r.id == "0000" && r.depth == COUNT - 1)
        );
        Ok(())
    }

    #[test]
    fn malformed_batches_do_not_create_arbitrary_edit_targets() {
        assert!(Model::build(&json!({}), &json!([]), &json!([])).is_err());
        let duplicate = json!([{"id":"same","path":"A"},{"id":"same","path":"B"}]);
        assert!(Model::build(&duplicate, &json!([]), &json!([])).is_err());
        let books = json!([{"id":"a","rev":"r1","path":"春"},{"id":"b","rev":"r2","path":"春"}]);
        assert!(Model::build(&json!([]), &json!([]), &books).is_err());
    }
}
