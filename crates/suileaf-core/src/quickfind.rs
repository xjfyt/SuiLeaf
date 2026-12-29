//! 快速搜索仅返回导航字段和匹配处的短摘。所有可读笔记先参与目录投影，
//! 避免在旧思源子文档的原始路径中匹配到已经上锁的祖先名称。
use super::{records::readable, sidebar};
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use serde_json::{Value, json};
use std::cmp::Reverse;
use suileaf_store::{Vault, project_note_tree};

fn field<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn one_line(text: &str, max: usize) -> String {
    let mut chars = text.trim().chars();
    let mut s: String = chars
        .by_ref()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if chars.next().is_some() {
        s.push('…');
    }
    s
}

fn snippet(body: &str, query: &str) -> Option<String> {
    if query.is_empty() || body.is_empty() {
        return None;
    }
    let hit = body.find(query).or_else(|| {
        let lower = body.to_lowercase();
        let pos = lower.find(query)?;
        // 大小写转换可能改变字节数。回到原始字符边界后才截取片段。
        let mut offset = 0;
        for (i, c) in body.char_indices() {
            offset += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            if offset > pos {
                return Some(i);
            }
        }
        Some(0)
    })?;
    let start = body[..hit]
        .char_indices()
        .rev()
        .nth(13)
        .map_or(0, |(i, _)| i);
    let mut text = one_line(&body[start..], 92);
    if start > 0 {
        text.insert(0, '…');
    }
    Some(text)
}

fn rank(row: &Value, query: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let title = field(row, "title").trim().to_lowercase();
    if title == query {
        Some(0)
    } else if title.starts_with(query) {
        Some(1)
    } else if title.contains(query) {
        Some(2)
    } else if ["date", "path", "icon"]
        .iter()
        .any(|k| field(row, k).to_lowercase().contains(query))
        || row["tags"].as_array().is_some_and(|tags| {
            tags.iter().filter_map(Value::as_str).any(|t| {
                !query.trim_start_matches('#').is_empty()
                    && t.to_lowercase().contains(query.trim_start_matches('#'))
            })
        })
    {
        Some(3)
    } else if row["snippet"].is_string() {
        Some(4)
    } else {
        None
    }
}

fn project(row: Value) -> Value {
    let name = field(&row, "title").trim();
    let first = field(&row, "firstLine");
    let fallback = if first.is_empty() {
        field(&row, "date")
    } else {
        first
    };
    let title = if name.is_empty() || name == field(&row, "date") {
        fallback
    } else {
        name
    };
    let title = if title.is_empty() {
        "未命名文档"
    } else {
        title
    };
    json!({
        "kind":"note",
        "id":row["id"],
        "rev":row["rev"],
        "title":one_line(title, 180),
        "date":field(&row,"date"),
        "path":field(&row,"path"),
        "favorite":row["favorite"] == true,
        "updatedAt":field(&row,"updatedAt"),
        "icon":field(&row,"icon"),
        "snippet":field(&row,"snippet"),
    })
}

/// 不同设备的时区可能不同。同一优先级内按绝对更新时间降序，ID 用于确定性排序。
pub(super) fn run(vault: &Vault, req: &Value) -> Result<Value> {
    ensure!(
        req["vaultId"] == vault.vault_id(),
        "笔记库已切换，请重新搜索"
    );
    let query = req["query"].as_str().context("请提供搜索内容")?;
    ensure!(query.len() <= 1024, "搜索内容过长，请缩短后重试");
    let query = query.trim().to_lowercase();
    let scope = req
        .get("scope")
        .map_or(Some("all"), Value::as_str)
        .context("搜索范围无效")?;
    ensure!(
        matches!(scope, "all" | "notes" | "journal" | "favorite"),
        "搜索范围无效"
    );
    let mut rows = vec![];
    vault.visit_kind("note", |note| {
        if !readable(&note) {
            return;
        }
        let extract = snippet(field(&note, "body"), &query);
        let mut row = sidebar::brief(note);
        if let Some(text) = extract {
            row["snippet"] = Value::String(text);
        }
        rows.push(row);
    })?;
    project_note_tree(&mut rows);
    let mut hits: Vec<_> = rows
        .into_iter()
        .filter_map(|mut row| {
            let dated = !field(&row, "date").is_empty();
            if (scope == "journal" && !dated)
                || (scope == "notes" && dated)
                || (scope == "favorite" && row["favorite"] != true)
            {
                return None;
            }
            sidebar::navigation_fields(&mut row);
            let score = rank(&row, &query)?;
            let updated = DateTime::parse_from_rfc3339(field(&row, "updatedAt")).ok();
            Some(((score, Reverse(updated)), row))
        })
        .collect();
    let order = |(ka, a): &(_, Value), (kb, b): &(_, Value)| {
        Ord::cmp(ka, kb).then_with(|| field(a, "id").cmp(field(b, "id")))
    };
    // 打开浮层只显示近期记录，输入后仍然搜索全部内容。
    const RECENT: usize = 80;
    if query.is_empty() && hits.len() > RECENT {
        hits.select_nth_unstable_by(RECENT, order);
        hits.truncate(RECENT);
    }
    hits.sort_unstable_by(order);
    Ok(Value::Array(
        hits.into_iter().map(|(_, r)| project(r)).collect(),
    ))
}
