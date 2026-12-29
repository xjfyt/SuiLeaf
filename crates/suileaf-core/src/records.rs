//! 宿主通用的数据校验、日历与查询。列表绝不请求独立锁正文。
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Datelike, NaiveDate, Utc};
use serde_json::{Value, json};
use std::collections::HashMap;
use suileaf_store::Vault;
use suileaf_tables as tables;
use uuid::Uuid;
use zeroize::Zeroize;

use super::text;

pub(super) fn readable(item: &Value) -> bool {
    item["deleted"] != true && item["locked"] != true && item["conflict"] != true
}

pub(super) fn day(input: &str) -> Result<NaiveDate> {
    let date = NaiveDate::parse_from_str(input, "%Y-%m-%d").context("日期无效")?;
    ensure!(
        date.to_string() == input && input.len() == 10,
        "日期须使用 YYYY-MM-DD"
    );
    Ok(date)
}

fn calendar(vault: &Vault, req: &Value) -> Result<Value> {
    let today = day(text(req, "date")?)?;
    let mut entries = vec![];
    let mut previous = vec![];
    vault.visit_kind("note", |item| {
        if !readable(&item) {
            return;
        }
        let Some(date) = item["date"].as_str().and_then(|s| day(s).ok()) else {
            return;
        };
        if date == today {
            entries.push(item)
        } else if date.year() < today.year()
            && date.month() == today.month()
            && date.day() == today.day()
        {
            previous.push(item)
        }
    })?;
    previous.sort_by(|a, b| b["date"].as_str().cmp(&a["date"].as_str()));
    Ok(json!({"entries":entries,"anniversaries":previous}))
}

fn search(vault: &Vault, req: &Value) -> Result<Value> {
    let query = req["query"].as_str().unwrap_or("").trim().to_lowercase();
    let mut hits = Vec::new();
    let matches = |note: &Value| {
        let tags = note["tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(tag) = req["tag"].as_str().filter(|s| !s.is_empty())
            && !tags.iter().any(|t| t == tag)
        {
            return false;
        }
        if let Some(path) = req["path"].as_str().filter(|s| !s.is_empty()) {
            let parent = note["path"].as_str().unwrap_or_default();
            if parent != path
                && !parent
                    .strip_prefix(path)
                    .is_some_and(|s| s.starts_with('/'))
            {
                return false;
            }
        }
        if let Some(date) = req["date"].as_str().filter(|s| !s.is_empty())
            && note["date"] != date
        {
            return false;
        }
        query.is_empty()
            || ["title", "body", "path", "date"]
                .iter()
                .map(|k| &note[*k])
                .chain(tags)
                .filter_map(Value::as_str)
                .any(|s| s.to_lowercase().contains(&query))
    };
    vault.visit_kind("note", |note| {
        if readable(&note) && matches(&note) {
            hits.push(note);
        }
    })?;
    hits.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
    Ok(Value::Array(hits))
}

pub(super) fn table_list(vault: &Vault) -> Result<Vec<Value>> {
    let mut all = vault.list_kind("table")?;
    let mut ledger = tables::ledger_table();
    if let Some(n) = all.iter().position(|t| t["id"] == "ledger") {
        ledger = all.remove(n);
    }
    all.retain(readable);
    all.insert(0, ledger);
    Ok(all)
}

fn query(vault: &Vault, req: &Value, export: bool) -> Result<Value> {
    let id = text(req, "tableId")?;
    let (table, rows) = vault.read_snapshot(|vault| {
        let table = table_list(vault)?
            .into_iter()
            .find(|t| t["id"] == id && readable(t))
            .context("数据表不存在或无法访问")?;
        let mut rows = vec![];
        // 锁定的行不暴露 tableId，提示有未包含的记录且不列出明细。
        vault.visit_kind("row", |r| {
            if r["tableId"] == id || r["locked"] == true || r["conflict"] == true {
                rows.push(r);
            }
        })?;
        Ok((table, rows))
    })?;
    let view = if req["view"].is_null() {
        json!({})
    } else {
        req["view"].clone()
    };
    let result = tables::query_owned(&table, rows, &view)?;
    if !export {
        return Ok(result);
    }
    let selected = result["rows"].as_array().context("筛选结果缺少明细")?;
    // 导出遵循视图列顺序，用户隐藏的列不应在输出里重新出现。
    let mut projected = table.clone();
    if let (Some(visible), Some(columns)) =
        (result["columns"].as_array(), table["columns"].as_array())
    {
        let cols = visible
            .iter()
            .map(|id| {
                columns
                    .iter()
                    .find(|c| c["id"] == *id)
                    .cloned()
                    .context("视图引用了已移除的列")
            })
            .collect::<Result<Vec<_>>>()?;
        projected["columns"] = Value::Array(cols);
    }
    let text = tables::export_csv(&projected, selected)?;
    Ok(
        json!({"text":text,"count":selected.len(),"excludedLocked":result["excludedLocked"],
        "excludedConflicts":result["excludedConflicts"],"errors":result["errors"]}),
    )
}

fn check_note(data: &Value) -> Result<()> {
    for key in ["title", "body", "path", "icon", "date", "parentId"] {
        ensure!(
            data[key].is_null() || data[key].is_string(),
            "笔记字段必须是文本"
        )
    }
    if let Some(s) = data["date"].as_str().filter(|s| !s.is_empty()) {
        day(s)?;
    }
    if !data["tags"].is_null() {
        ensure!(
            data["tags"]
                .as_array()
                .is_some_and(|t| t.iter().all(Value::is_string)),
            "标签列表无效"
        );
    }
    Ok(())
}

fn check_table(data: &mut Value, id: &str) -> Result<()> {
    data["id"] = json!(id);
    if id == "ledger" {
        let built_in = tables::ledger_table();
        let columns = data["columns"].as_array().context("缺少收支列")?;
        for required in built_in["columns"].as_array().context("内建列无效")? {
            ensure!(
                columns
                    .iter()
                    .any(|col| col["id"] == required["id"] && col["kind"] == required["kind"]),
                "请保留收支表标准列和字段类型"
            );
        }
    }
    tables::bind_formulas(data)
}

fn check_row(vault: &Vault, data: &mut Value, password: Option<&str>) -> Result<()> {
    let table_id = text(data, "tableId")?;
    if table_id == "ledger" {
        tables::validate_ledger(data)?;
        if data["currency"].is_null() || data["currency"] == "" {
            data["currency"] = json!("CNY")
        }
        if let Some(id) = data["noteId"].as_str().filter(|s| !s.is_empty()) {
            let note = vault
                .get(id, password)
                .context("请检查来源笔记与独立密码")?;
            ensure!(
                note["kind"] == "note" && note["deleted"] != true && note["conflict"] != true,
                "来源笔记不可用"
            );
        }
    } else {
        let table = vault
            .get(table_id, None)
            .context("数据表不存在或不可访问")?;
        ensure!(
            table["kind"] == "table" && readable(&table),
            "无法向此表录入"
        );
        let preview = tables::query(&table, std::slice::from_ref(data), &json!({}))?;
        // 公式可在录入尚未完成时出错；类型错误要在落盘前提示。
        if let (Some(errors), Some(cols)) =
            (preview["errors"].as_array(), table["columns"].as_array())
        {
            ensure!(
                !errors.iter().any(|e| cols
                    .iter()
                    .any(|col| e["column"] == col["id"] && col["kind"] != "formula")),
                "输入值与列类型不符"
            );
        }
    }
    Ok(())
}

fn save(vault: &mut Vault, req: &Value) -> Result<Value> {
    if let Some(expected) = req.get("vaultId") {
        ensure!(expected == vault.vault_id(), "笔记库已切换，请保留草稿");
    }
    let kind = text(req, "kind")?;
    let id = req["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let rev = req["rev"].as_str().filter(|s| !s.is_empty());
    let pass = req["password"].as_str().filter(|s| !s.is_empty());
    let diary_tree = req["diaryTree"] == true;
    ensure!(
        (req["diaryTree"].is_null() || req["diaryTree"].is_boolean())
            && (req["parentRev"].is_null() || req["parentRev"].is_string()),
        "请检查文档位置参数"
    );
    let parent_rev = req["parentRev"].as_str().filter(|s| !s.is_empty());
    ensure!(
        kind == "note" || (!diary_tree && parent_rev.is_none()),
        "仅笔记支持多级文档"
    );
    let mut data = req["data"].clone();
    let fields = data.as_object_mut().context("请提供对象内容")?;
    for key in ["id", "kind", "rev", "conflict", "locked", "deleted"] {
        fields.remove(key);
    }
    ensure!(id != "ledger" || kind == "table", "保留的表标识不可用");
    if rev.is_none() {
        data["createdAt"] = json!(Utc::now().to_rfc3339());
    }
    data["updatedAt"] = json!(Utc::now().to_rfc3339());
    match kind {
        "note" => {
            check_note(&data)?;
            if let Some(note) = data.as_object_mut() {
                note.remove("storedPath");
                note.remove("treeOrder");
            }
            if data["body"].is_null() {
                data["body"] = json!("");
            }
            if diary_tree {
                ensure!(
                    rev.is_none()
                        && parent_rev.is_none()
                        && (data["parentId"].is_null() || data["parentId"] == "")
                        && matches!(data["path"].as_str(), None | Some("" | "日记")),
                    "请仅为没有指定父文档的新日记自动建立年月目录"
                );
                ensure!(
                    data["date"].as_str().is_some_and(|s| !s.is_empty()),
                    "请先选择日记日期"
                );
                return vault.create_diary(&id, data, pass).context(
                    "日记未保存，请检查年月文档的重名、加锁和冲突状态。请保留当前编辑内容",
                );
            }
            return vault
                .put_note(&id, rev, &data, pass, parent_rev)
                .context("保存失败，请核对笔记版本、父文档、密码和可用空间。请保留当前编辑内容");
        }
        "table" => {
            ensure!(pass.is_none(), "数据表不能单独加锁");
            check_table(&mut data, &id)?
        }
        "row" => check_row(vault, &mut data, pass)?,
        "asset" => {
            const LIMIT: usize = 16 * 1024 * 1024;
            let bytes = data["base64"].as_str().context("附件数据缺失")?;
            ensure!(
                bytes.len() <= LIMIT.div_ceil(3) * 4
                    && STANDARD.decode(bytes).is_ok_and(|b| b.len() <= LIMIT),
                "附件格式无效或超过 16 MiB"
            );
            let name = text(&data, "name")?;
            ensure!(
                !name.contains(['/', '\\', '\0']) && name != "." && name != "..",
                "请使用有效附件名"
            );
        }
        _ => bail!("不支持的记录类型"),
    }
    vault
        .put(&id, kind, rev, &data, pass)
        .context("保存失败，请检查版本、密码和可用空间。请保留当前编辑内容")
}

/// 分支可能在不同设备上分别加锁。只有本次查看或裁决可使用这些凭据。
fn with_credentials(
    req: &Value,
    action: impl FnOnce(&HashMap<String, String>) -> Result<Value>,
) -> Result<Value> {
    let mut passwords = HashMap::new();
    if !req["passwords"].is_null() {
        let map = req["passwords"].as_object().context("请按版本提供密码")?;
        ensure!(
            map.iter()
                .all(|(k, v)| !k.is_empty() && v.as_str().is_some_and(|s| !s.is_empty())),
            "版本号或密码为空"
        );
        for (rev, value) in map {
            if let Some(pass) = value.as_str() {
                passwords.insert(rev.clone(), pass.to_owned());
            }
        }
    }
    let result = action(&passwords);
    passwords.values_mut().for_each(Zeroize::zeroize);
    result
}

/// 树操作必须来自当前库。隐式笔记本没有记录身份，根笔记没有路径，均须显式传空串。
pub(super) fn trash(vault: &mut Vault, op: &str, req: &Value) -> Result<Value> {
    ensure!(
        text(req, "vaultId")? == vault.vault_id(),
        "笔记库已切换，请重新选择"
    );
    if op == "undoTrash" {
        vault
            .undo_trash(&req["items"])
            .context("无法整批撤销，请到回收站核对版本和同名笔记本")?;
        return Ok(json!({}));
    }
    let kind = text(req, "kind")?;
    let id = req["id"].as_str().context("缺少条目标识")?;
    let rev = req["rev"].as_str().context("缺少条目版本")?;
    let path = req["path"].as_str().context("缺少笔记本路径")?;
    match op {
        "trashPlan" => vault
            .trash_plan(kind, id, rev, path)
            .context("无法核对回收范围，请刷新目录后重新选择"),
        "trashTree" => vault
            .trash_tree(kind, id, rev, path, text(req, "token")?)
            .context("未能移入回收站，请核对目录、版本和可用空间后重试"),
        _ => bail!("无法识别的回收站操作"),
    }
}

pub(super) fn run(vault: &mut Vault, op: &str, req: &Value) -> Result<Value> {
    let id = || text(req, "id");
    let rev = || text(req, "rev");
    let pass = req["password"].as_str().filter(|s| !s.is_empty());
    match op {
        "metadata" => vault.metadata(id()?).context("找不到该记录"),
        "list" if req["deletedOnly"] == true => {
            let mut rows = vault.deleted()?;
            if let Some(kind) = req["kind"].as_str() {
                rows.retain(|r| r["kind"] == kind)
            }
            Ok(Value::Array(rows))
        }
        "list" => Ok(Value::Array(match req["kind"].as_str() {
            Some(k) => vault.list_kind(k)?,
            None => vault.list()?,
        })),
        "get" => vault
            .get(id()?, pass)
            .context("笔记或附件不可用，请核对密码与版本"),
        "getRevision" => with_credentials(req, |credentials| {
            vault
                .get_revision_with_passwords(id()?, rev()?, pass, credentials)
                .context("无法打开此版本")
        }),
        "save" => save(vault, req),
        "delete" => {
            ensure!(id()? != "ledger", "内建收支表不可删除");
            vault
                .delete(id()?, rev()?, pass)
                .context("移入回收站失败，请核对版本及密码")?;
            Ok(json!({}))
        }
        "restore" => vault
            .restore(
                id()?,
                rev()?,
                req["targetRev"].as_str().unwrap_or_default(),
                pass,
            )
            .context("无法恢复此版本，原记录已保留"),
        "history" => Ok(Value::Array(
            vault
                .history(id()?, pass)
                .context("无法打开历史版本，请核对密码")?,
        )),
        "protect" => {
            let new = req["newPassword"].as_str();
            ensure!(new.is_none_or(|p| !p.is_empty()), "独立密码不能为空");
            ensure!(
                vault.metadata(id()?)?["kind"] == "note",
                "请在所属笔记上修改保护设置"
            );
            vault
                .protect(
                    id()?,
                    rev()?,
                    req["oldPassword"].as_str().filter(|s| !s.is_empty()),
                    new,
                )
                .context("保护设置修改失败，请检查版本、原密码和关联记录")
        }
        "conflicts" => Ok(Value::Array(vault.conflicts()?)),
        "resolve" => with_credentials(req, |credentials| {
            vault
                .resolve_with_passwords(id()?, rev()?, text(req, "chosenRev")?, pass, credentials)
                .context("解决冲突失败，请重新核对候选版本")
        }),
        "search" => search(vault, req),
        "today" => calendar(vault, req),
        "tables" => Ok(Value::Array(table_list(vault)?)),
        "query" | "csvExport" => query(vault, req, op == "csvExport"),
        _ => bail!("未知操作"),
    }
}
