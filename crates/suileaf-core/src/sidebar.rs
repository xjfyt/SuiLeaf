//! Read a single snapshot of the user's notebook tree. Never send the full
//! document, table rows, ownership graph or certificates to the sidebar.
use super::records::{readable, table_list};
use super::text;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use suileaf_store::Vault;

fn brief(mut item: Value) -> Value {
    let private = !readable(&item);
    let mut result = json!({});
    for key in ["id", "kind", "rev", "locked", "conflict", "deleted"] {
        if !item[key].is_null() {
            result[key] = item[key].take()
        }
    }
    if private {
        return result;
    }
    for key in [
        "path",
        "title",
        "icon",
        "date",
        "favorite",
        "createdAt",
        "updatedAt",
    ] {
        if item[key].is_string() || (key == "favorite" && item[key].is_boolean()) {
            result[key] = item[key].take();
        }
    }
    if result["kind"] == "note"
        && item["tags"]
            .as_array()
            .is_some_and(|tags| tags.iter().all(Value::is_string))
    {
        result["tags"] = item["tags"].take();
    }
    if result["kind"] == "note"
        && (result["title"] == result["date"]
            || result["title"].as_str().is_none_or(|s| s.trim().is_empty()))
        && let Some(line) = item["body"]
            .as_str()
            .and_then(|s| s.lines().map(str::trim).find(|v| !v.is_empty()))
    {
        let line = line.trim_start_matches('#').trim();
        if !line.starts_with("![[table:") && !line.contains("asset://") {
            result["firstLine"] = Value::String(line.chars().take(72).collect());
        }
    }
    result
}

fn notebooks(vault: &Vault) -> Result<Value> {
    let mut list = Vec::new();
    vault.visit_kind("notebook", |item| {
        if readable(&item) {
            list.push(brief(item))
        }
    })?;
    list.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(Value::Array(list))
}

pub(super) fn run(vault: &mut Vault, op: &str, req: &Value) -> Result<Value> {
    match op {
        "notebooks" => notebooks(vault),
        "createNotebook" => vault
            .create_notebook(text(req, "path")?)
            .context("无法新建笔记本，请检查名称或同名笔记本"),
        "renameNotebook" => vault
            .rename_notebook(text(req, "path")?, text(req, "newPath")?, text(req, "rev")?)
            .context("无法重命名笔记本，请刷新并检查名称、版本及同名目录"),
        "sidebar" => vault.read_snapshot(|vault| {
            let mut notes = vec![];
            vault.visit_kind("note", |note| {
                if note["deleted"] != true {
                    notes.push(brief(note))
                }
            })?;
            notes.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
            let tables = table_list(vault)?.into_iter().map(brief).collect();
            let mut result = json!({});
            result["notes"] = Value::Array(notes);
            result["tables"] = Value::Array(tables);
            result["notebooks"] = notebooks(vault)?;
            Ok(result)
        }),
        _ => anyhow::bail!("未知的笔记本操作"),
    }
}
