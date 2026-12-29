//! Read a single snapshot of the user's notebook tree. Never send the full
//! document, table rows, ownership graph or certificates to the sidebar.
use super::records::readable;
use super::text;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use suileaf_store::{Vault, project_note_tree};

/// Older SiYuan imports used hexadecimal sequences as icon strings. Decode
/// them only for presentation. Edits always start with the original via get.
fn display_icon(item: &mut Value) {
    if item["siyuanId"].is_string()
        && item["sourceIcon"].is_null()
        && let Some(raw) = item["icon"].as_str()
    {
        if let Some(icon) = suileaf_import::siyuan_emoji(raw) {
            item["icon"] = json!(icon);
        } else if let Some(data) = item.as_object_mut() {
            data.remove("icon");
        }
    }
}

pub(super) fn navigation_fields(item: &mut Value) {
    display_icon(item);
    if let Some(fields) = item.as_object_mut() {
        fields.remove("siyuanId");
        fields.remove("notebook");
    }
}

pub(super) fn brief(mut item: Value) -> Value {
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
        "parentId",
        "siyuanId",
        "sourcePath",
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
    if result["siyuanId"].is_string()
        && let Some(name) = item["notebook"]["name"].as_str()
    {
        result["notebook"] = json!({"name":name});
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

fn notebook_emoji(icon: &str) -> bool {
    super::siyuan_emoji(icon).as_deref() == Some(icon)
}

fn notebooks(vault: &Vault) -> Result<Value> {
    let mut list = Vec::new();
    vault.visit_kind("notebook", |mut item| {
        if readable(&item) {
            // 只向界面传递当前端能识别的单个表情。保留未来版本的原始修订。
            if item["icon"].as_str().is_some_and(|s| !notebook_emoji(s))
                && let Some(fields) = item.as_object_mut()
            {
                fields.remove("icon");
            }
            list.push(brief(item))
        }
    })?;
    list.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    Ok(Value::Array(list))
}

pub(super) fn run(vault: &mut Vault, op: &str, req: &Value) -> Result<Value> {
    match op {
        "overview" => {
            let mut notes = vault.overview()?;
            project_note_tree(&mut notes);
            notes.iter_mut().for_each(display_icon);
            Ok(Value::Array(notes))
        }
        "ancestors" => {
            let mut chain = vault
                .ancestors(text(req, "id")?, req["path"].as_str())
                .context("无法读取上级文档，请刷新笔记目录")?;
            chain.iter_mut().for_each(navigation_fields);
            Ok(Value::Array(chain))
        }
        "notebooks" => notebooks(vault),
        "createNotebook" => vault
            .create_notebook(text(req, "path")?)
            .context("无法新建笔记本，请检查名称或同名笔记本"),
        "setNotebookIcon" => {
            if let Some(id) = req.get("vaultId") {
                ensure!(id == vault.vault_id(), "笔记库已切换，请重新选择图标");
            }
            let rev = match req.get("rev") {
                Some(Value::Null) => None,
                Some(Value::String(r)) if !r.is_empty() => Some(r.as_str()),
                _ => bail!("笔记本修订号无效，请刷新目录"),
            };
            let icon = match req.get("icon") {
                Some(Value::Null) => None,
                Some(Value::String(s)) if notebook_emoji(s) => Some(s.as_str()),
                _ => bail!("请选择单个表情，或恢复默认图标"),
            };
            vault
                .set_notebook_icon(text(req, "path")?, rev, icon)
                .context("无法更换笔记本图标，请刷新目录后重试")
        }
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
            project_note_tree(&mut notes);
            notes.iter_mut().for_each(navigation_fields);
            notes.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
            // 收支是笔记中的组件。即便用户改过内建表的视图，也不要把它列为独立文档。
            let mut tables = Vec::new();
            vault.visit_kind("table", |table| {
                if table["id"] != "ledger" && readable(&table) {
                    tables.push(brief(table));
                }
            })?;
            let mut result = json!({});
            result["notes"] = Value::Array(notes);
            result["tables"] = Value::Array(tables);
            result["notebooks"] = notebooks(vault)?;
            Ok(result)
        }),
        _ => anyhow::bail!("未知的笔记本操作"),
    }
}

#[test]
fn notebook_picker_emits_only_supported_icons() {
    for (line, row) in include_str!("../../../assets/emoji.tsv")
        .lines()
        .enumerate()
    {
        let icon = row.split('\t').nth(1).expect("missing emoji");
        assert!(notebook_emoji(icon), "unsupported icon at row {}", line + 1);
    }
}
