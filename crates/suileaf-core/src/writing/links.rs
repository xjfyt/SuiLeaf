//! 仅在当前库的可读文档内解析引用，不向文件系统或网络查找目标。
//! 补全只取文档摘要，用户查看双向链接时才解析正文，查询结束即释放引用索引。
use super::{dates, day, field, template};
use crate::{
    records::{self, readable},
    sidebar, text,
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, NaiveDate};
use percent_encoding::percent_decode_str;
use plinth_markdown::note_links::{self, Wiki};
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};
use suileaf_store::{Vault, project_note_tree};

const MAX_TARGET: usize = 4096;
const MAX_SUGGESTIONS: usize = 40;

/// 先投影整棵树，再读取可见祖先。隐藏父项的旧导入路径不得进入搜索或返回值。
struct Catalog {
    rows: Vec<Value>,
    ids: HashMap<String, usize>,
    references: HashMap<usize, Vec<String>>,
}

impl Catalog {
    fn scan(vault: &Vault, extract: bool) -> Result<Self> {
        let mut rows = vec![];
        let mut references = HashMap::new();
        let mut ids = HashMap::new();
        vault.visit_kind("note", |note| {
            let index = rows.len();
            // 失效 ID 仍占用身份，不能把指向加锁笔记的链接重定向给同名文档。
            ids.insert(field(&note, "id").to_owned(), index);
            if extract && readable(&note) {
                let body = field(&note, "body");
                if body.contains(['[', '<']) {
                    let targets: Vec<_> = note_links::extract(body)
                        .map(|link| link.target)
                        .filter(|target| !target.is_empty() && target.len() <= MAX_TARGET)
                        .collect();
                    if !targets.is_empty() {
                        references.insert(index, targets);
                    }
                }
            }
            rows.push(sidebar::brief(note));
        })?;
        project_note_tree(&mut rows);
        for row in &mut rows {
            sidebar::navigation_fields(row);
        }
        // 迭代展开面包屑并复用父项结果，深层文档不递归，不无限复制长路径。
        let mut ready = vec![false; rows.len()];
        let mut clipped = vec![false; rows.len()];
        let mut stack = Vec::new();
        for i in 0..rows.len() {
            let mut current = i;
            while !ready[current] {
                ready[current] = true;
                let Some(&parent) = ids.get(field(&rows[current], "parentId")) else {
                    break;
                };
                stack.push((current, parent));
                current = parent;
            }
            for (child, parent) in stack.drain(..).rev() {
                let base = field(&rows[parent], "path");
                let name = title(&rows[parent]);
                if !clipped[parent] && base.len() + name.len() < MAX_TARGET {
                    rows[child]["path"] = json!(join_path(base, name));
                } else {
                    clipped[child] = true;
                    rows[child]["path"] = json!("");
                }
            }
        }
        Ok(Self {
            rows,
            ids,
            references,
        })
    }

    fn names(&self) -> HashMap<String, Option<usize>> {
        let mut names = HashMap::new();
        for (i, row) in self.rows.iter().enumerate().filter(|(_, r)| readable(r)) {
            let title = field(row, "title").trim();
            if title.is_empty() {
                continue;
            }
            let mut add = |key: String| {
                if key.len() <= MAX_TARGET {
                    names
                        .entry(key.to_lowercase())
                        .and_modify(|v| *v = None)
                        .or_insert(Some(i));
                }
            };
            add(title.to_owned());
            let path = field(row, "path");
            if !path.is_empty() {
                add(join_path(path, title));
            }
        }
        names
    }

    fn target(&self, names: &HashMap<String, Option<usize>>, raw: &str) -> Option<usize> {
        let raw = raw
            .strip_prefix(note_links::WIKI_TARGET)
            .unwrap_or(raw)
            .trim();
        let Wiki::Note(name, _) = note_links::wiki_target(raw) else {
            return None;
        };
        let name = percent_decode_str(name).decode_utf8().ok()?;
        if name.chars().any(char::is_control) {
            return None;
        }
        let by_id = |key: &str| {
            self.ids
                .get(key)
                .copied()
                .filter(|&i| readable(&self.rows[i]))
        };
        for prefix in ["note://", "suileaf://note/"] {
            if let Some(id) = name.strip_prefix(prefix) {
                return by_id(id);
            }
        }
        let name = name.strip_prefix("./").unwrap_or(&name);
        if name.is_empty()
            || name.contains([':', '\\'])
            || name.starts_with('/')
            || name.split('/').any(|s| matches!(s, "." | ".."))
        {
            return None;
        }
        if self.ids.contains_key(name) {
            return by_id(name);
        }
        let key = name.to_lowercase();
        // 字面标题优先；即使标题重名也不得退回另一个匹配。
        if let Some(found) = names.get(&key) {
            return *found;
        }
        let stem = key
            .strip_suffix(".md")
            .or_else(|| key.strip_suffix(".markdown"))?;
        names.get(stem).copied().flatten()
    }
}

fn join_path(base: &str, title: &str) -> String {
    if base.is_empty() {
        title.to_owned()
    } else {
        format!("{base}/{title}")
    }
}

fn title(row: &Value) -> &str {
    [field(row, "title"), field(row, "date")]
        .into_iter()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .unwrap_or("未命名文档")
}

fn navigation(row: &Value) -> Value {
    let id = field(row, "id");
    let title = title(row);
    // 别名可能来自同步或导入，不能提前闭合链接或注入下一行。
    let alias: String = title
        .chars()
        .take(180)
        .map(|ch| match ch {
            '|' => '｜',
            '<' => '＜',
            '>' => '＞',
            '[' => '［',
            ']' => '］',
            '\\' => '＼',
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => ' ',
            c => c,
        })
        .collect();
    let markdown = if id.is_empty() {
        String::new()
    } else {
        // 存储层按字面量识别附件，引用名称不能意外建立附件所有权。
        let alias = alias.replace("asset://", "asset：//");
        format!("[[{id}|{alias}]]")
    };
    json!({
        "kind":"note","id":id,"rev":field(row,"rev"),"title":title,
        "path":field(row,"path"),"icon":field(row,"icon"),"date":field(row,"date"),
        "markdown":markdown,"create":id.is_empty()
    })
}

/// 只保留补全需要的导航字段。不缓存正文、首行、标签、历史或任何私有条目。
pub(crate) struct Suggestions {
    tail: (usize, Option<String>),
    rows: Vec<Value>,
}

impl Drop for Suggestions {
    fn drop(&mut self) {
        self.rows.iter_mut().for_each(crate::wipe);
    }
}

pub(crate) fn suggestions(
    vault: &Vault,
    req: &Value,
    cache: &mut Option<Suggestions>,
) -> Result<Value> {
    ensure!(
        req["vaultId"] == vault.vault_id(),
        "笔记库已切换，请重新选择"
    );
    let query = req["query"].as_str().context("请提供笔记名称")?;
    ensure!(query.len() <= 1024, "笔记名称过长，请缩短后重试");
    let query = query.trim().to_lowercase();
    let today = day(text(req, "today")?)?;
    let date = dates::parse(&query, today).map(|d| d.to_string());
    // 所有保护、删除及导入均追加修订。只在同一会话且修订尾部未变化时复用。
    vault.read_snapshot(|db| {
        let tail = db.revision_tail()?;
        if cache.as_ref().is_none_or(|c| c.tail != tail) {
            *cache = None;
            let mut rows = Catalog::scan(db, false)?.rows;
            rows.retain(readable);
            for row in &mut rows {
                if let Some(fields) = row.as_object_mut() {
                    fields.retain(|key, _| {
                        matches!(
                            key.as_str(),
                            "id" | "rev" | "title" | "path" | "icon" | "date" | "updatedAt"
                        )
                    });
                }
            }
            *cache = Some(Suggestions { tail, rows });
        }
        Ok(())
    })?;
    let rows = &cache.as_ref().context("无法取得笔记候选")?.rows;
    let mut create = date.is_some();
    let mut matches = vec![];
    for row in rows {
        let same_day = date.as_ref().is_some_and(|d| row["date"] == *d);
        create &= !same_day;
        if req["excludeId"] == row["id"] {
            continue;
        }
        let name = title(row).to_lowercase();
        let rank = if same_day {
            0
        } else if query.is_empty() || name == query {
            1
        } else if name.starts_with(&query) {
            2
        } else if name.contains(&query) {
            3
        } else if join_path(field(row, "path"), &name)
            .to_lowercase()
            .contains(&query)
            || field(row, "date").contains(&query)
        {
            4
        } else {
            continue;
        };
        let time = DateTime::parse_from_rfc3339(field(row, "updatedAt")).ok();
        matches.push((rank, Reverse(time), row));
    }
    // 扫描顺序已按 ID 排好，相同修改时间保持稳定次序。
    matches.sort_by_key(|(rank, time, _)| (*rank, *time));
    let mut result = vec![];
    if create {
        result.push(navigation(&json!({"date":date,"path":"日记"})));
    }
    let remaining = MAX_SUGGESTIONS - result.len();
    result.extend(
        matches
            .into_iter()
            .take(remaining)
            .map(|(_, _, r)| navigation(r)),
    );
    Ok(Value::Array(result))
}

pub(super) fn create_daily(vault: &mut Vault, date: NaiveDate) -> Result<Value> {
    // 建议可能已过期，重新检查当天，只在没有任何可读项时创建。
    let key = date.to_string();
    let catalog = Catalog::scan(vault, false)?;
    let mut existing = catalog
        .rows
        .iter()
        .filter(|r| readable(r) && r["date"] == key);
    if let Some(row) = existing.next() {
        ensure!(
            existing.next().is_none(),
            "当日已有多篇日记，请重新选择目标"
        );
        return Ok(navigation(row));
    }
    let body = template::render(vault, date)?;
    let note = records::run(
        vault,
        "save",
        &json!({
            "kind":"note","diaryTree":true,"data":{"date":key,"title":key,"body":body}
        }),
    )?;
    Ok(navigation(&note))
}

pub(super) fn resolve(vault: &Vault, raw: &str) -> Result<Value> {
    ensure!(raw.len() <= MAX_TARGET, "链接目标过长");
    // 建议选中时通常只有稳定 ID。此路径只查目标及其可见祖先，不解密全库。
    let target = raw.split('#').next().unwrap_or_default().trim();
    let scoped = target
        .strip_prefix("note://")
        .or_else(|| target.strip_prefix("suileaf://note/"));
    let id = scoped.unwrap_or(target);
    if let Some(nav) = vault.read_snapshot(|db| -> Result<Option<Value>> {
        let Some(meta) = db.metadata_if_present(id)? else {
            return Ok(None);
        };
        ensure!(
            meta["kind"] == "note" && readable(&meta),
            "找不到唯一可读的目标笔记"
        );
        let mut row = sidebar::brief(db.get(id, None)?);
        if row["parentId"].is_string() {
            let mut chain = db.ancestors(id, None)?;
            let leaf = chain.pop().context("无法核对文档路径")?;
            let mut path = field(&leaf, "path").to_owned();
            for item in chain {
                let label = title(&item);
                if path.len() + label.len() >= MAX_TARGET {
                    path.clear();
                    break;
                }
                path = join_path(&path, label);
            }
            row["path"] = Value::String(path);
        }
        sidebar::navigation_fields(&mut row);
        Ok(Some(navigation(&row)))
    })? {
        return Ok(nav);
    }
    ensure!(scoped.is_none(), "找不到唯一可读的目标笔记");
    let catalog = Catalog::scan(vault, false)?;
    let target = catalog
        .target(&catalog.names(), raw)
        .context("找不到唯一可读的目标笔记")?;
    Ok(navigation(&catalog.rows[target]))
}

pub(super) fn related(vault: &Vault, id: &str, rev: &str) -> Result<Value> {
    let catalog = Catalog::scan(vault, true)?;
    let &index = catalog
        .ids
        .get(id)
        .filter(|&&i| readable(&catalog.rows[i]) && catalog.rows[i]["rev"] == rev)
        .context("笔记不可读或已变更，请重新打开")?;
    let names = catalog.names();
    let mut incoming = vec![];
    let mut outgoing = vec![];
    let mut seen = HashSet::new();
    for (i, row) in catalog.rows.iter().enumerate() {
        let Some(references) = catalog.references.get(&i) else {
            continue;
        };
        for link in references {
            let Some(target) = catalog.target(&names, link) else {
                continue;
            };
            if target == i {
                continue;
            }
            if target == index {
                incoming.push(navigation(row));
                break;
            }
            if i == index && seen.insert(target) {
                outgoing.push(navigation(&catalog.rows[target]));
            }
        }
    }
    Ok(json!({"incoming":incoming,"outgoing":outgoing}))
}
