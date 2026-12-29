//! 侧栏快照只保留导航和重命名所需的字段。笔记本路径是库内逻辑名称，不用于文件访问。
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, NaiveDate};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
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
    fn new(kind: Kind, title: &str) -> Self {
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
        row.path = normalize(field(raw, "path"));
        row.favorite = raw["favorite"] == true;
        row.label = if kind == Kind::Table {
            match row.title.trim() {
                "" if id == "ledger" => "收支流水".to_owned(),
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
        Ok(())
    }

    fn add(&mut self, mut row: Row) -> Result<()> {
        let parent = self.folder(&row.path, true)?;
        let branch = &mut self.folders[parent];
        row.depth = branch.row.as_ref().map_or(0, |r| r.depth + 1);
        branch.documents.push(row);
        Ok(())
    }

    fn flatten(mut self, items: &mut Vec<Row>) {
        let root = &self.folders[0];
        items.push(Row::header(
            "notebooks",
            "笔记本",
            root.children.len() + root.documents.len(),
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
                stack.extend(node.children.values().rev().map(|&index| (index, false)));
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Model {
    items: Vec<Row>,
}

impl Model {
    /// 从同一库的快照构建顺序稳定的树。快照无法完整表达时返回错误，不沿用过期的可编辑身份。
    pub(super) fn build(notes: &Value, tables: &Value, notebooks: &Value) -> Result<Model> {
        let mut index = Index::new();
        for book in records(notebooks)? {
            if book["locked"] != true {
                index.notebook(book)?;
            }
        }
        let mut entries = Vec::new();
        for raw in records(notes)? {
            if raw["kind"].as_str().is_some_and(|k| k != "note") {
                continue;
            }
            let row = Row::document(raw, Kind::Note)?;
            let stamp = if row.locked { None } else { updated(raw) };
            entries.push((stamp, row));
        }
        entries.sort_unstable_by(|(ta, a), (tb, b)| {
            a.locked
                .cmp(&b.locked)
                .then(tb.cmp(ta))
                .then(a.label.cmp(&b.label))
                .then(a.id.cmp(&b.id))
        });
        let mut items = Vec::new();
        // 少量未归档笔记已全部直接可见，收藏状态由行图标显示。
        let shortcuts = entries.len() > 4 || entries.iter().any(|(_, row)| !row.path.is_empty());
        let mut recent = Vec::new();
        let mut favorites = Vec::new();
        for (_, row) in entries {
            if shortcuts && !row.locked && recent.len() < 4 {
                recent.push(row.clone());
            }
            if shortcuts && row.favorite {
                favorites.push(row.clone());
            }
            index.add(row)?;
        }
        let mut sheets = Vec::new();
        for raw in records(tables)? {
            if raw["kind"].as_str().is_some_and(|k| k != "table") {
                continue;
            }
            sheets.push(Row::document(raw, Kind::Table)?);
        }
        sheets.sort_unstable_by(|a, b| {
            (a.id != "ledger")
                .cmp(&(b.id != "ledger"))
                .then(a.label.cmp(&b.label))
                .then(a.id.cmp(&b.id))
        });
        for sheet in sheets {
            index.add(sheet)?;
        }
        for (key, title, group) in [("recent", "最近", recent), ("favorites", "收藏", favorites)]
        {
            if !group.is_empty() {
                items.push(Row::header(key, title, group.len()));
                items.extend(group);
            }
        }
        index.flatten(&mut items);
        Ok(Self { items })
    }

    /// 分组和各级目录按独立的稳定键折叠。展开父目录时保留子目录原有状态。
    pub(super) fn rows(&self, collapsed: &HashSet<String>) -> Vec<Row> {
        let mut out = Vec::new();
        let mut hidden_group = false;
        let mut hidden_depth = None;
        let mut group = "";
        let mut recent_roots = Vec::new();
        for item in &self.items {
            if item.kind == Kind::Header {
                group = item.key.as_str();
                hidden_group = false;
                hidden_depth = None;
            } else if hidden_group || hidden_depth.is_some_and(|depth| item.depth > depth) {
                continue;
            } else {
                hidden_depth = None;
            }
            // 最近已展开的未归档笔记不在根节点重复。收起最近后，笔记自动回到原位。
            if item.kind == Kind::Note && item.path.is_empty() {
                match group {
                    "recent" => recent_roots.push(item.id.as_str()),
                    "notebooks" if recent_roots.contains(&item.id.as_str()) => continue,
                    _ => {}
                }
            }
            let mut row = item.clone();
            if row.key == "notebooks" {
                row.count = row.count.saturating_sub(recent_roots.len());
            }
            if !row.key.is_empty() && collapsed.contains(&row.key) {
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
        assert!(visible.iter().any(|r| r.id == "ledger" && r.depth == 0));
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
            "ledger"
        );
        Ok(())
    }

    #[test]
    fn notes_and_tables_share_the_notebook_root_without_extra_groups() -> Result<()> {
        let sheets = json!([{"id":"ledger","kind":"table","favorite":true}]);
        let empty = Model::build(&json!([]), &sheets, &json!([]))?;
        let visible = rows(&empty, &[]);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].key, "notebooks");
        assert_eq!(visible[0].count, 1);
        assert!(visible[1].kind == Kind::Table && visible[1].id == "ledger");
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
            assert_eq!(visible.iter().filter(|r| r.id == "ledger").count(), 1);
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
            for id in ["1", "2", "3", "4", "5", "ledger", "log"] {
                assert_eq!(visible.iter().filter(|r| r.id == id).count(), 1);
            }
            let root = visible.iter().find(|r| r.key == "notebooks").unwrap();
            assert_eq!(root.count, if collapsed.is_empty() { 3 } else { 7 });
            assert!(
                visible
                    .iter()
                    .all(|r| r.key != "tables" && r.key != "unfiled")
            );
        }
        Ok(())
    }

    #[test]
    fn malformed_batches_do_not_create_arbitrary_edit_targets() {
        assert!(Model::build(&json!({}), &json!([]), &json!([])).is_err());
        let books = json!([{"id":"a","rev":"r1","path":"春"},{"id":"b","rev":"r2","path":"春"}]);
        assert!(Model::build(&json!([]), &json!([]), &books).is_err());
    }
}
