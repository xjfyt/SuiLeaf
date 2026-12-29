//! 桌面单行表单与共享数据表字段之间的转换，原行只读，计算列始终由表引擎求值。

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use chrono::{Local, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Value, json};

fn reserved(id: &str) -> bool {
    matches!(
        id,
        "" | "id"
            | "kind"
            | "rev"
            | "tableId"
            | "locked"
            | "deleted"
            | "conflict"
            | "createdAt"
            | "updatedAt"
    )
}

fn computed(col: &Value) -> bool {
    col["kind"] == "formula" || !col["formula"].is_null()
}

/// 单元格和汇总共用的展示文本。币种汇总始终保留币种标识。
pub(super) fn display(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(true) => "是".into(),
        Value::Bool(false) => "否".into(),
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => items.iter().map(display).collect::<Vec<_>>().join("，"),
        Value::Object(values) => values
            .iter()
            .map(|(key, v)| format!("{key} {}", display(v)))
            .collect::<Vec<_>>()
            .join(" · "),
    }
}

// 只改显示，保留原始金额的所有小数位。各列均使用等宽数字。
pub(super) fn money(input: &str) -> String {
    let amount = input.trim();
    let unsigned = amount.strip_prefix(['-', '+']).unwrap_or(amount);
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if whole.is_empty() && fraction.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return input.to_owned();
    }
    let mut text = String::with_capacity(amount.len() + 8);
    text.push_str(&amount[..amount.len() - unsigned.len()]);
    if whole.is_empty() {
        text.push('0');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text.push('.');
    text.push_str(fraction);
    for _ in fraction.len()..2 {
        text.push('0');
    }
    text
}

fn edit_text(id: &str, value: &Value, ledger: bool) -> String {
    if ledger && id == "direction" {
        match value.as_str() {
            Some("income") => return "收入".into(),
            Some("expense") => return "支出".into(),
            _ => {}
        }
    }
    display(value)
}

/// 依照字段定义生成输入框。新收支行的预填日期与来源笔记优先于默认值。
pub(super) fn draft(table: &Value, row: &Value) -> Vec<(String, String, String)> {
    let ledger = table["id"] == "ledger";
    table["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|col| {
            let id = col["id"].as_str()?;
            if reserved(id) || computed(col) {
                return None;
            }
            let name = col["name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .unwrap_or(id);
            let text = if ledger && row["rev"].is_null() && row[id].is_null() {
                match id {
                    "date" => Local::now().date_naive().to_string(),
                    "direction" => "支出".into(),
                    "currency" => "CNY".into(),
                    _ => String::new(),
                }
            } else {
                edit_text(id, &row[id], ledger)
            };
            Some((id.to_owned(), name.to_owned(), text))
        })
        .collect()
}

fn typed(kind: &str, input: &str) -> Result<Value> {
    let text = input.trim();
    if text.is_empty() {
        return Ok(Value::Null);
    }
    match kind {
        "date" | "month" => {
            let date = if kind == "month" {
                format!("{text}-01")
            } else {
                text.to_owned()
            };
            ensure!(
                date.len() == 10
                    && NaiveDate::parse_from_str(&date, "%Y-%m-%d")
                        .is_ok_and(|dt| dt.to_string() == date),
                "请填写有效日期 YYYY-MM-DD 或月份 YYYY-MM"
            );
            Ok(json!(text))
        }
        "number" | "money" | "formula" => {
            ensure!(
                text.len() <= 96
                    && text
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
                    && Decimal::from_str_exact(text).is_ok(),
                "请填写有效的十进制数"
            );
            Ok(json!(text))
        }
        "checkbox" => match text.to_ascii_lowercase().as_str() {
            "1" | "true" | "是" | "✓" => Ok(json!(true)),
            "0" | "false" | "否" => Ok(json!(false)),
            _ => bail!("勾选字段请填写「是」或「否」"),
        },
        "multiSelect" => {
            let values = text
                .split([',', '，', '、'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            ensure!(!values.is_empty(), "请填写至少一个选项");
            Ok(json!(values))
        }
        "select" => Ok(json!(text)),
        "text" | "attachment" => Ok(json!(input)),
        _ => bail!("未知的字段类型"),
    }
}

fn direction(value: &str) -> Result<&'static str> {
    match value.trim() {
        "支出" | "expense" => Ok("expense"),
        "收入" | "income" => Ok("income"),
        _ => bail!("收支方向请填写「收入」或「支出」"),
    }
}

/// 仅修改列定义中可录入的字段，保留未展示的扩展值、修订等元数据。
pub(super) fn changes(
    table: &Value,
    row: &Value,
    inputs: &BTreeMap<String, String>,
) -> Result<Value> {
    let table_id = table["id"].as_str().context("缺少数据表标识")?;
    ensure!(row.is_null() || row.is_object(), "行数据格式错误");
    ensure!(
        row["tableId"].is_null() || row["tableId"] == table_id,
        "记录不属于当前表"
    );
    let mut result = if row.is_null() {
        json!({})
    } else {
        row.clone()
    };
    result["tableId"] = json!(table_id);
    let ledger = table_id == "ledger";
    if ledger && row["rev"].is_null() {
        if result["date"].is_null() {
            result["date"] = json!(Local::now().date_naive().to_string());
        }
        if result["currency"].is_null() {
            result["currency"] = json!("CNY");
        }
        if result["direction"].is_null() {
            result["direction"] = json!("expense");
        }
    }
    for (index, col) in table["columns"]
        .as_array()
        .context("缺少字段定义")?
        .iter()
        .enumerate()
    {
        let id = col["id"].as_str().context("缺少字段标识")?;
        ensure!(!reserved(id), "字段标识与记录元数据冲突");
        if computed(col) {
            if let Some(fields) = result.as_object_mut() {
                fields.remove(id);
            }
            continue;
        }
        let Some(input) = inputs.get(id) else {
            continue;
        };
        // 只读过的数组或数字保留原始 JSON 值，避免展示后再解析导致类型、精度丢失。
        if edit_text(id, &result[id], ledger) == *input {
            continue;
        }
        let kind = col["kind"].as_str().context("缺少字段类型")?;
        result[id] = match (ledger, id) {
            (true, "direction") => json!(direction(input)?),
            (true, "currency") if input.trim().is_empty() => json!("CNY"),
            (true, "currency") => json!(input.trim().to_ascii_uppercase()),
            _ => typed(kind, input).with_context(|| format!("请检查第 {} 列的值", index + 1))?,
        };
    }
    if ledger {
        suileaf_tables::validate_ledger(&result)?;
    }
    Ok(result)
}

/// 构造单列定义。列间依赖和公式执行错误由共享查询器报告。
pub(super) fn column(
    id: &str,
    name: &str,
    kind: &str,
    formula: &str,
    summary: &str,
) -> Result<Value> {
    let name = name.trim();
    let formula = formula.trim();
    ensure!(
        !reserved(id) && !id.trim().is_empty() && id.len() <= 128,
        "字段标识无效"
    );
    ensure!(!name.is_empty(), "请输入列名");
    let numeric = matches!(kind, "money" | "number" | "formula");
    ensure!(
        numeric
            || matches!(
                kind,
                "text" | "date" | "month" | "select" | "multiSelect" | "attachment" | "checkbox"
            ),
        "未知列类型"
    );
    ensure!(kind != "formula" || !formula.is_empty(), "请输入行公式");
    let mut col = json!({"id":id, "name":name, "kind":kind});
    if !formula.is_empty() {
        ensure!(numeric, "仅数字、金额或公式列支持表达式");
        ensure!(formula.len() <= 4096, "公式长度超过限制");
        col["formula"] = json!(formula);
    }
    match summary {
        "" | "none" => {}
        "count" | "empty" | "filled" | "unique" => col["summary"] = json!(summary),
        "sum" | "average" | "min" | "max" if numeric => col["summary"] = json!(summary),
        _ => bail!("请选择适合该列的汇总方式"),
    }
    suileaf_tables::validate_table(&json!({"columns":[&col]}))?;
    Ok(col)
}

/// 显式区分空白条件、范围与多选，防止多余的输入值改变条件语义。
pub(super) fn filter(id: &str, op: &str, value: &str) -> Result<Value> {
    ensure!(!id.trim().is_empty(), "请选择筛选列");
    let mut def = json!({"column":id,"op":op});
    if matches!(op, "isEmpty" | "notEmpty") {
        return Ok(def);
    }
    let value = value.trim();
    ensure!(!value.is_empty(), "请输入筛选值");
    def["value"] = match op {
        "between" | "in" => {
            let parts = if op == "between" && value.contains("..") {
                value.split("..").map(str::trim).collect::<Vec<_>>()
            } else {
                value
                    .split([',', '，', '、'])
                    .map(str::trim)
                    .collect::<Vec<_>>()
            };
            ensure!(parts.iter().all(|s| !s.is_empty()), "请补全筛选值");
            ensure!(
                op != "between" || parts.len() == 2,
                "范围需要两个端点，使用 .. 分隔"
            );
            json!(parts)
        }
        "eq" | "ne" | "contains" | "gt" | "gte" | "lt" | "lte" => json!(value),
        _ => bail!("未知筛选方式"),
    };
    Ok(def)
}

/// 多值筛选拆分成标量后再按列类型转换，防止布尔值作为字符串传给查询器。
pub(super) fn filter_for(col: &Value, op: &str, value: &str) -> Result<Value> {
    let id = col["id"].as_str().context("请选择筛选列")?;
    let kind = col["kind"].as_str().context("缺少字段类型")?;
    let mut def = filter(id, op, value)?;
    let convert = |item: &mut Value| -> Result<()> {
        let value = item.as_str().context("筛选值格式错误")?;
        if id == "direction" && matches!(value, "支出" | "收入") {
            *item = json!(direction(value)?);
        } else if matches!(
            kind,
            "date" | "month" | "checkbox" | "formula" | "number" | "money"
        ) {
            *item = typed(kind, value)?;
        }
        Ok(())
    };
    match def.get_mut("value") {
        Some(Value::Array(items)) => {
            for item in items {
                convert(item)?;
            }
        }
        Some(item) => convert(item)?,
        None => {}
    }
    Ok(def)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_add_keeps_the_source_note_and_day() -> Result<()> {
        let note = json!({"date":"2024-02-29","noteId":"synthetic"});
        let table = suileaf_tables::ledger_table();
        let mut inputs = draft(&table, &note)
            .into_iter()
            .map(|(id, _, text)| (id, text))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(inputs["date"], "2024-02-29");
        assert_eq!(inputs["direction"], "支出");
        assert_eq!(inputs["currency"], "CNY");
        assert!(inputs["amount"].is_empty());
        assert!(changes(&table, &note, &inputs).is_err());
        inputs.insert("amount".into(), "0.0001".into());
        let saved = changes(&table, &note, &inputs)?;
        assert_eq!(saved["amount"], "0.0001");
        assert_eq!(saved["direction"], "expense");
        assert_eq!(saved["noteId"], "synthetic");
        inputs.insert("amount".into(), "-0.01".into());
        assert!(changes(&table, &note, &inputs).is_err());
        inputs.insert("amount".into(), "1".into());
        inputs.insert("date".into(), "2025-02-29".into());
        assert!(changes(&table, &note, &inputs).is_err());
        Ok(())
    }

    #[test]
    fn untouched_imported_types_survive_an_edit() -> Result<()> {
        let table = json!({"id":"monthly","columns":[
            {"id":"a","kind":"number"},
            {"id":"b","kind":"number"},
            {"id":"c","kind":"money","formula":"[a] + [b]"},
            {"id":"tags","kind":"multiSelect"},
            {"id":"checked","kind":"checkbox"}
        ]});
        let row =
            json!({"id":"keep","rev":"r1","a":1,"b":"3","c":"4","tags":["甲，乙","丙"],"other":9});
        let mut inputs = draft(&table, &row)
            .into_iter()
            .map(|(id, _, text)| (id, text))
            .collect::<BTreeMap<_, _>>();
        assert!(!inputs.contains_key("c"));
        inputs.insert("b".into(), "0".into());
        inputs.insert("checked".into(), "否".into());
        inputs.insert("id".into(), "replacement".into());
        let result = changes(&table, &row, &inputs)?;
        assert_eq!(result["id"], "keep");
        assert_eq!(result["a"], 1);
        assert_eq!(result["b"], "0");
        assert_eq!(result["checked"], false);
        assert_eq!(result["other"], 9);
        assert_eq!(result["tags"], row["tags"]);
        assert!(result.get("c").is_none());
        inputs.insert("b".into(), String::new());
        assert!(changes(&table, &row, &inputs)?["b"].is_null());
        assert_eq!(row["c"], "4");
        Ok(())
    }

    #[test]
    fn filters_use_typed_operands_and_validate_ranges() -> Result<()> {
        let check = column("check", "核对", "checkbox", "", "count")?;
        assert_eq!(
            filter_for(&check, "in", "是，否")?["value"],
            json!([true, false])
        );
        let date = column("date", "日期", "date", "", "")?;
        assert!(filter_for(&date, "between", "2022-01-01..2022-02-29").is_err());
        assert_eq!(
            filter_for(&date, "between", "2024-01-01..2024-02-29")?["value"],
            json!(["2024-01-01", "2024-02-29"])
        );
        assert!(filter("id", "between", "1,2,3").is_err());
        assert!(filter("id", "isEmpty", "ignored")?.get("value").is_none());
        assert!(column("amount", "金额", "formula", "", "sum").is_err());
        assert!(column("memo", "备注", "text", "", "sum").is_err());
        assert_eq!(
            display(&json!({"CNY":"0.00","USD":"24.00"})),
            "CNY 0.00 · USD 24.00"
        );
        Ok(())
    }
}
