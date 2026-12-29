//! 本机日记模板只保存来源 ID，预览和首次保存分别核对当前可见版本。
//! 只复制正文。笔记身份、目录、日期、标签和保护设置均由新草稿决定。

use super::{day, field};
use crate::{records::readable, text};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use plinth_markdown::note_links::extract_references;
use serde_json::{Value, json};
use suileaf_store::Vault;

const KEY: &str = "dailyTemplate";

fn linked(body: &str) -> bool {
    // 存储层按原文建立附件所有权，连代码段中的 asset:// 也不能自动复制。
    // 同时检查解析后的链接，避免 Markdown 转义或引用式链接绕过检查。
    body.contains("asset://")
        || body.contains("![[table:")
        || extract_references(body).any(|link| {
            let target = link.target.trim_start();
            target.starts_with("asset://") || target.starts_with("table:")
        })
}

fn source(vault: &Vault, id: &str) -> Result<Option<Value>> {
    let Some(meta) = vault.metadata_if_present(id).context("无法核对模板来源")? else {
        return Ok(None);
    };
    if meta["kind"] != "note" || !readable(&meta) {
        return Ok(None);
    }
    let note = vault.get(id, None).context("无法读取模板来源")?;
    Ok((readable(&note) && !linked(field(&note, "body"))).then_some(note))
}

fn current(vault: &Vault) -> Result<Option<Value>> {
    match vault.get_local(KEY).context("无法读取本机日记模板设置")? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) if !id.is_empty() => source(vault, &id),
        _ => anyhow::bail!("本机日记模板设置无效，请重新选择模板"),
    }
}

fn occupied(vault: &Vault, date: NaiveDate) -> Result<bool> {
    let day = date.to_string();
    let mut found = false;
    vault
        .visit_kind("note", |note| {
            found |= readable(&note) && note["date"] == day;
        })
        .context("无法核对当日日记，请保留草稿")?;
    Ok(found)
}

fn expand(note: &Value, date: NaiveDate) -> String {
    let weekday = [
        "星期一",
        "星期二",
        "星期三",
        "星期四",
        "星期五",
        "星期六",
        "星期日",
    ][date.weekday().num_days_from_monday() as usize];
    field(note, "body")
        .replace("{{date}}", &date.to_string())
        .replace("{{weekday}}", weekday)
}

fn receipt(note: Option<&Value>, body: String) -> Value {
    let note = note.unwrap_or(&Value::Null);
    let mut result = json!({
        "id": field(note, "id"),
        "rev": field(note, "rev"),
        "title": field(note, "title")
    });
    result["body"] = Value::String(body);
    result
}

/// 不指定日期时只返回模板摘要，指定日期也不覆盖已有可读日记。
pub(super) fn read(vault: &Vault, req: &Value) -> Result<Value> {
    let date = req
        .get("date")
        .map(|_| day(text(req, "date")?))
        .transpose()?;
    // 调用方的同一读快照同时覆盖来源检查和日期检查。
    let note = current(vault)?;
    let body = match (&note, date) {
        (Some(note), Some(date)) if !occupied(vault, date)? => expand(note, date),
        _ => String::new(),
    };
    Ok(receipt(note.as_ref(), body))
}

/// 显式传入两个 null 才清除模板，避免字段丢失导致误操作。
/// 服务串行执行本机设置写入，并在后台同步结束后才允许更换来源。
pub(super) fn set(vault: &mut Vault, req: &Value) -> Result<Value> {
    if req.get("expectedId").is_some() || req.get("expectedRev").is_some() {
        let before = current(vault)?;
        let before = before.as_ref().unwrap_or(&Value::Null);
        for (key, field_name) in [("expectedId", "id"), ("expectedRev", "rev")] {
            if let Some(value) = req.get(key) {
                ensure!(value == field(before, field_name), "模板已变更，请重新选择");
            }
        }
    }
    let note = if req.get("id") == Some(&Value::Null) && req.get("rev") == Some(&Value::Null) {
        None
    } else {
        let id = text(req, "id")?;
        let rev = text(req, "rev")?;
        let note =
            source(vault, id)?.context("请选择可读的普通笔记，模板中不能包含共享附件或数据表")?;
        ensure!(note["rev"] == rev, "来源笔记已变更，请重新选择模板");
        Some(note)
    };
    let id = note.as_ref().map_or(&Value::Null, |n| &n["id"]);
    vault.set_local(KEY, id).context("本机日记模板设置未保存")?;
    Ok(receipt(note.as_ref(), String::new()))
}

/// 只允许带来源凭据的新建请求。失败时宿主应保留草稿并提示重新核对。
pub(super) fn validate_draft(vault: &Vault, req: &Value) -> Result<()> {
    ensure!(
        req["kind"] == "note"
            && (req["id"].is_null() || req["id"] == "")
            && (req["rev"].is_null() || req["rev"] == ""),
        "日记模板只能用于新建笔记"
    );
    let id = text(req, "templateId")?;
    let rev = text(req, "templateRev")?;
    let note = current(vault)?.context("模板已停用或无法访问，请保留草稿")?;
    ensure!(
        note["id"] == id && note["rev"] == rev,
        "模板已变更，请保留草稿并核对来源"
    );
    let date = field(&req["data"], "date");
    if !date.is_empty() {
        ensure!(
            !occupied(vault, day(date)?)?,
            "当日已有日记，请保留草稿并核对日期"
        );
    }
    Ok(())
}

/// 创建日期引用时，调用方已确认该日无可读记录，避免重复扫描。
pub(super) fn render(vault: &Vault, date: NaiveDate) -> Result<String> {
    Ok(current(vault)?
        .map(|note| expand(&note, date))
        .unwrap_or_default())
}
