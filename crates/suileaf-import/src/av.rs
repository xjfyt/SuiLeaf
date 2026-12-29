//! 将思源按列保存的属性视图还原为独立、可编辑的记录。
//! 行成员由主键列决定，视图中的 itemIds 只提供顺序。原值留在对应行，
//! 避免历史值随表定义一起保留而绕开行级访问控制。

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local};
use serde_json::{Value, json};

use crate::object_id;

#[cfg(test)]
mod tests;

pub(crate) struct Converted {
    pub table: Value,
    pub rows: Vec<Value>,
    pub warnings: BTreeMap<String, usize>,
    pub assets: BTreeSet<String>,
}

type Warnings = BTreeMap<String, usize>;

fn warn(warnings: &mut Warnings, code: &str) {
    *warnings.entry(code.to_string()).or_insert(0) += 1;
}

fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

fn source_id(value: &Value) -> Option<&str> {
    nonempty(value).filter(|id| id.len() <= 128 && !id.contains(':'))
}

fn row_id(table: &str, source: &str) -> String {
    object_id("row", &format!("{table}:{source}"))
}

fn column_id(table: &str, source: &str) -> String {
    object_id("column", &format!("{table}:{source}"))
}

fn first_order<'a>(ids: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, usize> {
    let mut order = BTreeMap::new();
    for (i, id) in ids.enumerate() {
        order.entry(id).or_insert(i);
    }
    order
}

fn default_view(av: &Value) -> &Value {
    let views = items(&av["views"]);
    nonempty(&av["viewID"])
        .and_then(|id| views.iter().find(|v| v["id"] == id))
        .or_else(|| views.iter().find(|v| v["table"].is_object()))
        .or_else(|| views.first())
        .unwrap_or(&Value::Null)
}

fn column_kind(key: &Value, warnings: &mut Warnings) -> &'static str {
    match key["type"].as_str().unwrap_or_default() {
        "block" | "text" | "url" | "email" | "phone" => "text",
        // 原表可按列混合多个币种。保留数字和原列显示格式，不擅自套用行级默认币种。
        "number" => "number",
        "date" | "created" | "updated" => "date",
        "select" => "select",
        "mSelect" => "multiSelect",
        "checkbox" => "checkbox",
        "mAsset" => "attachment",
        _ => {
            warn(warnings, "avStaticColumn");
            "text"
        }
    }
}

fn date(millis: &Value) -> Option<String> {
    let instant = DateTime::from_timestamp_millis(millis.as_i64()?)?;
    // 仅生成四位年月日，避免极限时间戳在时区转换时越界。
    if !(-62_135_596_800..=253_402_300_799).contains(&instant.timestamp()) {
        return None;
    }
    let result = instant.with_timezone(&Local).date_naive().to_string();
    (result.len() == 10).then_some(result)
}

/// 将 JSON 科学计数法转为可由定点引擎直接读取的文本，拒绝无限放大。
fn decimal(value: &str) -> Option<String> {
    let value = value.trim();
    if value.len() > 96 {
        return None;
    }
    let (mantissa, exponent) = match value.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (value, 0),
    };
    if !(-96..=96).contains(&exponent) {
        return None;
    }
    let (sign, unsigned) = match mantissa.strip_prefix('-') {
        Some(unsigned) => ("-", unsigned),
        None => ("", mantissa),
    };
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|n| n.is_ascii_digit())
    {
        return None;
    }
    if exponent == 0 {
        return Some(mantissa.to_owned());
    }
    let point = whole.len() as i32 + exponent;
    let digits = format!("{whole}{fraction}");
    let text = if point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-point) as usize))
    } else if point as usize >= digits.len() {
        format!(
            "{sign}{digits}{}",
            "0".repeat(point as usize - digits.len())
        )
    } else {
        let (left, right) = digits.split_at(point as usize);
        format!("{sign}{left}.{right}")
    };
    (text.len() <= 96).then_some(text)
}

fn cell_value(cell: &Value, ty: &str, warnings: &mut Warnings) -> Value {
    let payload = &cell[ty];
    let content = &payload["content"];
    match ty {
        "select" | "mSelect" | "mAsset" => {
            let list = if ty == "mAsset" {
                payload
            } else {
                &cell["mSelect"]
            };
            let values: Vec<&str> = items(list)
                .iter()
                .filter_map(|entry| entry["content"].as_str())
                .collect();
            if ty == "select" {
                if values.len() > 1 {
                    warn(warnings, "avMultipleSingleSelection");
                }
                json!(values.first().copied().or_else(|| content.as_str()))
            } else {
                json!(values)
            }
        }
        "number" | "date" | "created" | "updated" if payload["isNotEmpty"] == false => Value::Null,
        "number" => {
            // serde_json 的 arbitrary_precision 使这里不必经由 f64。
            let value = match content {
                Value::Number(number) => decimal(&number.to_string()),
                Value::String(number) if !number.trim().is_empty() => decimal(number),
                Value::Null | Value::String(_) => return Value::Null,
                _ => None,
            };
            if value.is_none() {
                warn(warnings, "avInvalidNumber");
            }
            json!(value)
        }
        "date" | "created" | "updated" => {
            if payload["hasEndDate"] == true || payload["isNotEmpty2"] == true {
                warn(warnings, "avDateRangeStartOnly");
            }
            let result = date(content);
            if result.is_none() && !content.is_null() {
                warn(warnings, "avInvalidDate");
            }
            json!(result)
        }
        "checkbox" => payload["checked"].clone(),
        "location" => {
            json!(nonempty(&payload["name"]).or_else(|| nonempty(&payload["originalInput"])))
        }
        "relation" => {
            let ids = items(&payload["blockIDs"])
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            Value::String(ids.join(", "))
        }
        "rollup" => {
            let texts = items(&payload["contents"])
                .iter()
                .filter_map(|entry| {
                    let ty = entry["type"].as_str()?;
                    let value = &entry[ty]["content"];
                    match value {
                        Value::String(s) => Some(s.clone()),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>();
            Value::String(texts.join(", "))
        }
        _ => content.clone(),
    }
}

fn summary(operator: &str) -> Option<&'static str> {
    match operator {
        "Sum" => Some("sum"),
        "Average" => Some("average"),
        "Min" => Some("min"),
        "Max" => Some("max"),
        "Count all" => Some("count"),
        "Count empty" => Some("empty"),
        "Count not empty" => Some("filled"),
        "Count unique values" => Some("unique"),
        _ => None,
    }
}

/// 保留筛选整体语义。嵌套逻辑或动态条件无法精确表达时不应用半套条件。
fn filters(
    view: &Value,
    fields: &BTreeMap<&str, &str>,
    av_id: &str,
) -> Option<(&'static str, Vec<Value>)> {
    let roots = items(view.get("filters").unwrap_or(&view["table"]["filters"]));
    let (logic, leaves) = match roots {
        [group] if nonempty(&group["combination"]).is_some() || group["filters"].is_array() => {
            let logic = match nonempty(&group["combination"]).unwrap_or("and") {
                "or" => "any",
                "and" => "all",
                _ => return None,
            };
            (logic, items(&group["filters"]))
        }
        _ => ("all", roots),
    };
    let mut result = Vec::new();
    for leaf in leaves {
        if !leaf["relativeDate"].is_null()
            || !leaf["relativeDate2"].is_null()
            || leaf["valueSource"] == "rendered"
            || !matches!(nonempty(&leaf["quantifier"]), None | Some("Any"))
            || !matches!(nonempty(&leaf["dateEndpoint"]), None | Some("start"))
        {
            return None;
        }
        let source = nonempty(&leaf["column"])?;
        let field = *fields.get(source)?;
        let op = match nonempty(&leaf["operator"])? {
            "=" | "Is true" | "Is false" => "eq",
            "!=" => "ne",
            ">" => "gt",
            ">=" => "gte",
            "<" => "lt",
            "<=" => "lte",
            "Contains"
                if !matches!(
                    field,
                    "date" | "created" | "updated" | "number" | "checkbox"
                ) =>
            {
                "contains"
            }
            "Is empty" => "isEmpty",
            "Is not empty" => "notEmpty",
            "Is between" => "between",
            _ => return None,
        };
        let raw = &leaf["value"];
        let ty = nonempty(&raw["type"]).unwrap_or(field);
        let mut issues = Warnings::new();
        let value = match leaf["operator"].as_str()? {
            "Is true" if field == "checkbox" => Value::Bool(true),
            "Is false" if field == "checkbox" => Value::Bool(false),
            "Is true" | "Is false" => return None,
            "Is empty" | "Is not empty" => Value::Null,
            "Is between" if matches!(ty, "date" | "created" | "updated") => {
                let start = date(&raw[ty]["content"])?;
                let end = date(&raw[ty]["content2"])?;
                if start > end {
                    return None;
                }
                json!([start, end])
            }
            "Is between" => return None,
            _ => {
                let value = cell_value(raw, ty, &mut issues);
                if !issues.is_empty() {
                    return None;
                }
                match field {
                    "checkbox" if !value.is_boolean() => return None,
                    "checkbox" => (),
                    "date" | "created" | "updated"
                        if !matches!(ty, "date" | "created" | "updated") =>
                    {
                        return None;
                    }
                    "number" if ty != "number" => return None,
                    _ if nonempty(&value).is_none() => return None,
                    _ => (),
                }
                value
            }
        };
        result.push(json!({"column":column_id(av_id, source),"op":op,"value":value}));
    }
    Some((logic, result))
}

fn convert_view(
    av_id: &str,
    view: &Value,
    index: usize,
    fields: &BTreeMap<&str, &str>,
    warnings: &mut Warnings,
) -> Value {
    if nonempty(&view["type"]).is_some_and(|kind| kind != "table") {
        warn(warnings, "avAlternateLayout");
    }
    let name = nonempty(&view["name"])
        .map(str::to_owned)
        .unwrap_or_else(|| format!("视图 {}", index + 1));
    let id = nonempty(&view["id"])
        .map(str::to_owned)
        .unwrap_or_else(|| format!("missing-{index}"));
    let mut output = json!({
        "id":object_id("view",&format!("{av_id}:{id}")),
        "name":name,
        "summaries":{},
        "columns":[],
    });
    let mut columns = Vec::new();
    for col in items(&view["table"]["columns"]) {
        let Some(source) = nonempty(&col["id"]).filter(|key| fields.contains_key(*key)) else {
            warn(warnings, "avUnknownViewColumn");
            continue;
        };
        let id = column_id(av_id, source);
        if let Some(operator) = nonempty(&col["calc"]["operator"]) {
            if let Some(op) = summary(operator)
                && (fields[source] == "number" || !matches!(op, "sum" | "min" | "max" | "average"))
            {
                output["summaries"][&id] = json!(op);
            } else {
                warn(warnings, "avUnsupportedSummary");
            }
        }
        if col["hidden"] != true {
            columns.push(id);
        }
    }
    output["columns"] = json!(columns);
    if let Some((logic, conditions)) = filters(view, fields, av_id) {
        output["match"] = json!(logic);
        output["filters"] = json!(conditions);
    } else {
        warn(warnings, "avUnsupportedFilter");
    }
    let mut sort = Vec::new();
    for rule in items(view.get("sorts").unwrap_or(&view["table"]["sorts"])) {
        let column = nonempty(&rule["column"]).filter(|id| fields.contains_key(*id));
        if let Some(source) = column
            && rule["valueSource"] != "rendered"
            && matches!(rule["order"].as_str(), Some("ASC" | "DESC"))
            && !matches!(nonempty(&rule["dateEndpoint"]), Some("end"))
        {
            sort.push(json!({"column":column_id(av_id,source),"desc":rule["order"]=="DESC"}));
        } else {
            warn(warnings, "avUnsupportedSort");
            sort.clear();
            break;
        }
    }
    output["sort"] = json!(sort);
    let group = &view["group"];
    if let Some(key) = nonempty(&group["field"]) {
        if fields.contains_key(key)
            && group["method"].as_i64().unwrap_or(0) == 0
            && group["valueSource"] != "rendered"
        {
            output["groupBy"] = json!(column_id(av_id, key));
        } else {
            warn(warnings, "avUnsupportedGroup");
        }
    }
    output
}

pub(crate) fn convert(av: &Value) -> Result<Converted> {
    let av_id = source_id(&av["id"]).context("属性视图缺少有效标识")?;
    let table_id = object_id("table", av_id);
    let mut warnings = Warnings::new();
    let mut assets = BTreeSet::new();
    let fields = items(&av["keyValues"]);
    ensure!(fields.len() <= 512, "属性视图超出列数限制");
    let mut types = BTreeMap::new();
    for field in fields {
        let key = &field["key"];
        let id = source_id(&key["id"]).context("属性视图缺少有效列标识")?;
        let ty = nonempty(&key["type"]).context("属性视图缺少列类型")?;
        ensure!(types.insert(id, ty).is_none(), "属性视图存在重复列标识");
        ensure!(
            field["values"].is_null() || field["values"].is_array(),
            "属性视图的列值格式错误"
        );
    }
    let mut primary_fields = fields.iter().filter(|f| f["key"]["type"] == "block");
    let primary = primary_fields.next().context("属性视图缺少主列")?;
    ensure!(primary_fields.next().is_none(), "属性视图包含多个主列");
    let active = default_view(av);
    let mut views: Vec<_> = items(&av["views"])
        .iter()
        .enumerate()
        .map(|(i, v)| convert_view(av_id, v, i, &types, &mut warnings))
        .collect();
    let selected_index = items(&av["views"])
        .iter()
        .position(|v| std::ptr::eq(v, active));
    let mut seen = BTreeSet::new();
    for view in &views {
        ensure!(
            seen.insert(view["id"].as_str().context("缺少视图标识")?),
            "属性视图包含重复视图标识"
        );
    }
    let selected = selected_index.and_then(|index| views.get(index));
    let selected_id = selected.map(|view| view["id"].clone());
    let col_order = first_order(
        items(&active["table"]["columns"])
            .iter()
            .filter_map(|c| nonempty(&c["id"]))
            .chain(items(&av["keyIDs"]).iter().filter_map(nonempty)),
    );
    let row_order = first_order(
        items(&active["itemIds"])
            .iter()
            .chain(items(&active["table"]["rowIds"]).iter())
            .filter_map(nonempty),
    );

    let mut positions = BTreeMap::new();
    let mut rows = Vec::with_capacity(items(&primary["values"]).len());
    for item in items(&primary["values"]) {
        let id = source_id(&item["blockID"]).context("属性视图主行缺少有效行标识")?;
        ensure!(
            positions.insert(id, rows.len()).is_none(),
            "属性视图存在重复主行标识"
        );
        let row = json!({"id":row_id(av_id,id),"tableId":table_id,
            "siyuanRowId":id,"siyuanCells":[]});
        rows.push(row);
    }

    let mut columns = Vec::new();
    // 不克隆全部 cells，以便边处理边将原始值归入唯一所属行。
    let mut metadata = Value::Object(
        av.as_object()
            .context("属性视图格式错误")?
            .iter()
            .filter(|(key, _)| key.as_str() != "keyValues")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    );
    let mut source_fields = Vec::with_capacity(fields.len());
    // 模板和自动化只保留为普通源数据。永远不把外来表达式当作岁笺公式。
    if av["automations"].is_object() || !items(&av["newItemTemplates"]).is_empty() {
        warn(&mut warnings, "avInactiveAutomation");
    }
    for (index, field) in fields.iter().enumerate() {
        let key = &field["key"];
        let source = nonempty(&key["id"]).context("缺少列标识")?;
        let id = column_id(av_id, source);
        let ty = types[source];
        let kind = column_kind(key, &mut warnings);
        let name = nonempty(&key["name"])
            .map(str::to_owned)
            .unwrap_or_else(|| format!("列 {}", index + 1));
        let mut column = json!({"id":id,"name":name,"kind":kind,"siyuanColumnId":source});
        if let Some(op) = selected.and_then(|v| v["summaries"].get(id.as_str())) {
            column["summary"] = op.clone();
        }
        if let Some(format) = nonempty(&key["numberFormat"]) {
            column["numberFormat"] = json!(format);
        }
        if let Some(options) = key["options"].as_array() {
            column["options"] = json!(
                options
                    .iter()
                    .filter_map(|o| o["name"].as_str())
                    .collect::<Vec<_>>()
            );
        }
        if nonempty(&key["renderTemplate"]).is_some() {
            warn(&mut warnings, "avStaticDisplay");
        }
        columns.push(column);
        let mut unmatched = Vec::new();
        for cell in items(&field["values"]) {
            for attachment in items(&cell["mAsset"]) {
                if let Some(path) = nonempty(&attachment["content"]) {
                    assets.insert(path.to_string());
                }
            }
            let Some(position) =
                nonempty(&cell["blockID"]).and_then(|source| positions.get(source))
            else {
                // 孤立单元格不得新增幽灵账目，也不能丢失原始数据。
                unmatched.push(cell);
                warn(&mut warnings, "avUnmatchedCell");
                continue;
            };
            let row = &mut rows[*position];
            row["siyuanCells"]
                .as_array_mut()
                .context("记录缺少原始值集合")?
                .push(cell.clone());
            if row.get(&id).is_some() {
                warn(&mut warnings, "avDuplicateCell");
                continue;
            }
            if nonempty(&cell["type"]).is_some_and(|kind| kind != ty)
                || nonempty(&cell["keyID"]).is_some_and(|key_id| key_id != source)
            {
                warn(&mut warnings, "avCellSchemaMismatch");
            }
            row[&id] = cell_value(cell, ty, &mut warnings);
        }
        let mut source_field = Value::Object(
            field
                .as_object()
                .context("属性视图列格式错误")?
                .iter()
                .filter(|(k, _)| k.as_str() != "values")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        source_field["values"] = json!(unmatched);
        source_fields.push(source_field);
    }
    metadata["keyValues"] = Value::Array(source_fields);
    rows.sort_by_key(|row| {
        row_order
            .get(row["siyuanRowId"].as_str().unwrap_or_default())
            .copied()
            .unwrap_or(usize::MAX)
    });
    columns.sort_by_key(|column| {
        col_order
            .get(column["siyuanColumnId"].as_str().unwrap_or_default())
            .copied()
            .unwrap_or(usize::MAX)
    });
    // 其他视图显式停用缺省视图特有的汇总，避免跨视图串用统计规则。
    for view in &mut views {
        for column in columns.iter().filter(|c| !c["summary"].is_null()) {
            if let Some(id) = column["id"].as_str()
                && view["summaries"][id].is_null()
            {
                view["summaries"][id] = json!("none");
            }
        }
    }
    let mut table = json!({
        "id":table_id,
        "title":nonempty(&av["name"]).unwrap_or("未命名表格"),
    });
    table["views"] = Value::Array(views);
    table["columns"] = Value::Array(columns);
    if let Some(id) = selected_id {
        table["viewId"] = id;
    }
    table["siyuan"] = metadata;
    Ok(Converted {
        table,
        rows,
        warnings,
        assets,
    })
}
