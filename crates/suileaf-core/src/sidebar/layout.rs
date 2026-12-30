//! 目录按可见范围生成。手排只记录同级标识，不把顺序写入笔记，也不让私密条目参与排名。
use super::*;
use serde_json::Map;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

type Preferences = Map<String, Value>;

fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn enclosing(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

// 同级顺序绑定稳定的父项 ID。笔记本改名或整本移动时不丢失本内次序。
// 仅有历史路径的隐式目录没有独立 ID，退回到所显示的完整路径。
struct Owners(HashMap<String, String>);

impl Owners {
    fn folder(&self, kind: &str, path: &str) -> String {
        match self.0.get(path) {
            Some(id) => format!("{kind}:id:{id}"),
            None => format!("{kind}:path:{path}"),
        }
    }

    fn notes(&self, path: &str, parent: &str) -> String {
        if parent.is_empty() {
            self.folder("notes", path)
        } else {
            format!("children:{parent}")
        }
    }

    fn group(&self, row: &Value) -> String {
        let path = field(row, "path");
        if row["kind"] == "notebook" {
            self.folder("books", enclosing(path))
        } else {
            self.notes(path, field(row, "parentId"))
        }
    }
}

fn identity(row: &Value) -> String {
    let id = field(row, "id");
    if id.is_empty() {
        format!("/{}", field(row, "path"))
    } else {
        id.to_owned()
    }
}

fn ranks(order: &Value) -> HashMap<&str, usize> {
    order
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect()
}

/// 只交换已排过的同级位置。新笔记仍会按归属日期或标题插入。
fn apply_order(rows: &mut [Value], prefs: &Preferences, owners: &Owners) {
    if prefs.is_empty() {
        return;
    }
    let mut groups = HashMap::<String, Vec<usize>>::new();
    for (i, row) in rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r["treeOrder"].is_u64())
    {
        let key = owners.group(row);
        if prefs.contains_key(&key) {
            groups.entry(key).or_default().push(i);
        }
    }
    for (key, mut ids) in groups {
        let order = ranks(&prefs[&key]);
        ids.retain(|&i| order.contains_key(identity(&rows[i]).as_str()));
        let mut slots: Vec<_> = ids
            .iter()
            .map(|&i| rows[i]["treeOrder"].as_u64().unwrap_or_default())
            .collect();
        slots.sort_unstable();
        ids.sort_by_cached_key(|&i| order.get(identity(&rows[i]).as_str()).copied());
        for (index, slot) in ids.into_iter().zip(slots) {
            rows[index]["treeOrder"] = slot.into();
        }
    }
}

fn directories(
    books: &[Value],
    notes: &[Value],
    tables: &[Value],
    prefs: &Preferences,
    owners: &Owners,
) -> Result<Vec<Value>> {
    let mut paths = BTreeMap::new();
    let mut budget = 32 * 1024 * 1024usize;
    for row in books
        .iter()
        .chain(notes)
        .chain(tables)
        .filter(|r| readable(r))
    {
        let path = field(row, "path")
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        let mut p = path.as_str();
        while !p.is_empty() && !paths.contains_key(p) {
            budget = budget.checked_sub(p.len()).context("目录结构过大")?;
            paths.insert(
                p.to_owned(),
                json!({"kind":"notebook","path":p,"id":"","rev":""}),
            );
            p = enclosing(p);
        }
    }
    for book in books {
        let slot = paths
            .get_mut(field(book, "path"))
            .context("无效笔记本路径")?;
        ensure!(slot["id"] == "", "存在重名笔记本，请先处理冲突");
        *slot = book.clone();
    }
    let mut rows: Vec<_> = paths.into_values().collect();
    rows.sort_by(|a, b| order::natural(field(a, "path"), field(b, "path")));
    for (rank, r) in rows.iter_mut().enumerate() {
        r["treeOrder"] = rank.into();
    }
    apply_order(&mut rows, prefs, owners);
    rows.sort_by_key(|r| r["treeOrder"].as_u64());
    Ok(rows)
}

pub(super) struct Snapshot {
    pub(super) notes: Vec<Value>,
    books: Value,
    pub(super) dirs: Vec<Value>,
    tables: Vec<Value>,
    prefs: Preferences,
    owners: Owners,
    token: String,
}

impl Snapshot {
    pub(super) fn load(vault: &Vault, overview: bool) -> Result<Self> {
        let prefs: Preferences = serde_json::from_value(
            vault
                .get_local("tree-order-v1")?
                .unwrap_or_else(|| json!({})),
        )?;
        let mut notes = if overview {
            vault.overview()?
        } else {
            let mut rows = Vec::new();
            vault.visit_kind("note", |n| {
                if n["deleted"] != true {
                    rows.push(brief(n))
                }
            })?;
            rows
        };
        project_note_tree(&mut notes);
        order::annotate(&mut notes);

        let mut tables = vec![];
        vault.visit_kind("table", |t| {
            if t["id"] != "ledger" && readable(&t) {
                tables.push(brief(t))
            }
        })?;
        let books = notebooks(vault)?;
        let list = books.as_array().context("笔记本列表不可用")?;
        let owners = Owners(
            list.iter()
                .map(|b| (field(b, "path").to_owned(), field(b, "id").to_owned()))
                .collect(),
        );
        apply_order(&mut notes, &prefs, &owners);
        let dirs = directories(list, &notes, &tables, &prefs, &owners)?;
        // 两种宿主快照的摘要宽度不同，绑定相同的可见身份、修订及本地偏好。
        let mut hash = Sha256::new();
        hash.update(vault.vault_id());
        hash.update(serde_json::to_vec(&prefs)?);
        for row in notes
            .iter()
            .filter(|r| readable(r) && r["kind"] == "note")
            .chain(&dirs)
            .chain(&tables)
        {
            hash.update(serde_json::to_vec(&(
                &row["id"],
                &row["rev"],
                &row["path"],
                &row["parentId"],
            ))?);
        }
        let token = format!("{:x}", hash.finalize());
        if overview {
            notes.iter_mut().for_each(display_icon);
        } else {
            notes.iter_mut().for_each(navigation_fields);
            notes.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
        }
        Ok(Self {
            notes,
            books,
            dirs,
            tables,
            prefs,
            owners,
            token,
        })
    }

    pub(super) fn response(self, tables: bool) -> Value {
        let paths = self
            .dirs
            .into_iter()
            .map(|mut b| b["path"].take())
            .collect();
        let mut result = json!({"treeToken":self.token});
        result["notes"] = Value::Array(self.notes);
        result["notebooks"] = self.books;
        result["bookOrder"] = Value::Array(paths);
        if tables {
            result["tables"] = Value::Array(self.tables);
        }
        result
    }

    fn rows(&self, book: bool) -> impl Iterator<Item = &Value> {
        let list = if book { &self.dirs } else { &self.notes };
        list.iter()
            .filter(|r| r["treeOrder"].is_u64() && readable(r))
    }

    fn resolve(&self, selection: &Value) -> Result<&Value> {
        let kind = text(selection, "kind")?;
        ensure!(matches!(kind, "note" | "notebook"), "请选择笔记本或笔记");
        self.rows(kind == "notebook")
            .find(|row| {
                selection["id"] == row["id"]
                    && selection["rev"] == row["rev"]
                    && selection["path"].as_str() == Some(field(row, "path"))
            })
            .context("目录条目已变化，请重新选择")
    }

    fn plan(self, req: &Value) -> Result<(Value, Value)> {
        ensure!(req["treeToken"] == self.token, "目录已变化，请重新选择");
        let source = self.resolve(&req["source"])?;
        let id = text(source, "id")?;
        let book = source["kind"] == "notebook";
        let mut prefs = self.prefs.clone();
        let position = text(req, "position")?;
        let old = self.owners.group(source);
        if position == "reset" {
            prefs.remove(&old);
            return Ok((Value::Null, Value::Object(prefs)));
        }
        let inside = position == "inside";
        ensure!(
            inside || matches!(position, "before" | "after"),
            "未知的放置位置"
        );
        let raw = &req["target"];
        let target = if inside && raw["kind"] == "root" {
            raw
        } else {
            self.resolve(raw)?
        };
        ensure!(target["id"] != id, "不能移动到自身");
        ensure!(
            inside || target["kind"] == source["kind"],
            "同级排序需要相同的条目类型"
        );
        let path = field(source, "path");
        let dest = if target["kind"] == "root" {
            ""
        } else {
            field(target, "path")
        };
        let (new_path, parent_id, parent_rev, next) = if book {
            ensure!(target["kind"] != "note", "笔记本不能放在文档内");
            let base = if inside { dest } else { enclosing(dest) };
            let name = path.rsplit('/').next().context("无效名称")?;
            let new_path = if base.is_empty() {
                name.to_owned()
            } else {
                format!("{base}/{name}")
            };
            (new_path, "", "", self.owners.folder("books", base))
        } else {
            let parent = if !inside {
                field(target, "parentId")
            } else if target["kind"] == "note" {
                text(target, "id")?
            } else {
                ""
            };
            let rev = if parent.is_empty() {
                ""
            } else {
                let owner = self
                    .rows(false)
                    .find(|n| n["id"] == parent && field(n, "path") == dest)
                    .context("找不到目标父文档")?;
                text(owner, "rev")?
            };
            (
                dest.to_owned(),
                parent,
                rev,
                self.owners.notes(dest, parent),
            )
        };
        let movement = if old == next {
            Value::Null
        } else {
            if let Some(ids) = prefs.get_mut(&old).and_then(Value::as_array_mut) {
                ids.retain(|i| i != id);
            }
            json!({"kind":source["kind"],"id":id,"rev":source["rev"],"path":path,
                   "newPath":new_path,"parentId":parent_id,"parentRev":parent_rev})
        };
        if !inside {
            let mut siblings: Vec<_> = self
                .rows(book)
                .filter(|r| r["id"] != id && self.owners.group(r) == next)
                .collect();
            siblings.sort_by_key(|r| r["treeOrder"].as_u64());
            let index = siblings
                .iter()
                .position(|r| std::ptr::eq(*r, target))
                .context("目标位置已失效")?;
            siblings.insert(index + usize::from(position == "after"), source);
            prefs.insert(
                next,
                Value::Array(
                    siblings
                        .into_iter()
                        .map(|row| Value::String(identity(row)))
                        .collect(),
                ),
            );
        }
        Ok((movement, Value::Object(prefs)))
    }
}

pub(super) fn relocate(vault: &mut Vault, req: &Value) -> Result<Value> {
    ensure!(
        text(req, "vaultId")? == vault.vault_id(),
        "笔记库已切换，请重新选择"
    );
    vault
        .move_tree(|v| Snapshot::load(v, false)?.plan(req))
        .context("移动未完成，请检查层级、同名笔记本和当前版本")
}
