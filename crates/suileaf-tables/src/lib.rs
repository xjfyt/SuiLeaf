//! 岁笺数据表。查询只接受调用方已获准访问的记录，不执行脚本或读取外部数据。

mod csv_io;
mod formula;
mod schema;
mod summary;
mod view;

use std::{borrow::Cow, collections::HashSet};

use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub use csv_io::{export_csv, export_tsv, parse_csv};
pub use schema::validate_ledger;
use schema::{Schema, as_decimal, check_date, is_blank};
use view::View;

/// 内建收支表。保存自定义视图时保留这些固定字段和类型。
pub fn ledger_table() -> Value {
    json!({
        "id": "ledger", "kind":"table", "title":"收支流水",
        "columns":[
            {"id":"date","name":"日期","kind":"date"},
            {"id":"direction","name":"收支","kind":"select","options":["expense","income"]},
            {"id":"category","name":"分类","kind":"select"},
            {"id":"amount","name":"金额","kind":"money","summary":"sum"},
            {"id":"currency","name":"币种","kind":"select"},
            {"id":"memo","name":"备注","kind":"text"},
            {"id":"noteId","name":"来源笔记","kind":"text"}
        ],
        "views":[
            {"id":"monthly","name":"按月核对","groupBy":"month","sort":[{"column":"date","desc":true}]},
            {"id":"expenses","name":"分类支出","groupBy":"category",
             "filters":[{"column":"direction","op":"eq","value":"expense"}]},
            {"id":"income","name":"收入明细","filters":[{"column":"direction","op":"eq","value":"income"}]}
        ]
    })
}

/// 检查列定义、公式语法和全部保存视图。可在写入表定义前调用。
pub fn validate_table(table: &Value) -> Result<()> {
    let schema = Schema::load(table)?;
    for field in &schema.columns {
        if let Some(formula) = &field.formula {
            formula::compile(formula)?;
        }
    }
    let default_view = View::load(table, &json!({}), &schema)?;
    summary::totals(&schema, &default_view, &[])?;
    ensure!(
        table["views"].is_null() || table["views"].is_array(),
        "视图列表需要数组"
    );
    let mut ids = HashSet::new();
    for view in table["views"].as_array().into_iter().flatten() {
        if let Some(id) = view.get("id") {
            ensure!(
                id.as_str().is_some_and(|s| !s.is_empty() && ids.insert(s)),
                "视图 ID 无效或重复"
            );
        }
        let settings = View::load(table, view, &schema)?;
        summary::totals(&schema, &settings, &[])?;
    }
    Ok(())
}

/// 在保存数据表前把公式中的列名绑定为稳定 ID，保留函数、数字和格式。
/// 遇到未知列、重名或非法定义时整批拒绝，传入表保持原样。
pub fn bind_formulas(table: &mut Value) -> Result<()> {
    validate_table(table)?;
    let schema = Schema::load(table)?;
    let mut updates = Vec::new();
    for (index, column) in schema.columns.iter().enumerate() {
        if let Some(expression) = &column.formula {
            let bound = formula::bind(expression, |key| {
                let field = &schema.columns[schema.reference(key)?];
                ensure!(field.numeric(), "公式只能读取数值列");
                Ok(field.id.clone())
            })?;
            updates.push((index, bound));
        }
    }
    for (index, bound) in updates {
        table["columns"][index]["formula"] = Value::String(bound);
    }
    Ok(())
}

/// 计算派生列、筛选、排序、分组和汇总。输入行与视图不被修改。
///
/// 视图可以是临时配置对象或已保存的视图 ID。非法模式和筛选条件使整个查询失败。
/// 单个单元格错误记录在 errors 中，调用方应提示存在未计入汇总的数据。
pub fn query(table: &Value, rows: &[Value], view: &Value) -> Result<Value> {
    evaluate(table, rows.iter().map(Cow::Borrowed), view)
}

/// 接管调用方已获准读取的行，在原行上计算派生值，移动命中的行到结果。
/// 输入会被消费，适合刚从存储读出的一批记录。权限、筛选和错误与 [query] 相同。
pub fn query_owned(table: &Value, rows: Vec<Value>, view: &Value) -> Result<Value> {
    evaluate(table, rows.into_iter().map(Cow::Owned), view)
}

fn evaluate<'a>(
    table: &Value,
    rows: impl ExactSizeIterator<Item = Cow<'a, Value>>,
    view: &Value,
) -> Result<Value> {
    ensure!(
        table["deleted"] != true && table["locked"] != true && table["conflict"] != true,
        "数据表不可读"
    );
    let schema = Schema::load(table)?;
    let settings = View::load(table, view, &schema)?;
    let programs = schema.compile();
    let mut errors = Vec::new();
    let mut excluded_locked = false;
    let mut excluded_conflicts = 0;
    let mut records = Vec::with_capacity(rows.len());
    for mut row in rows {
        ensure!(row.is_object(), "数据行需要对象");
        if row["deleted"] == true || (!row["tableId"].is_null() && row["tableId"] != table["id"]) {
            continue;
        }
        if row["locked"] == true {
            excluded_locked = true;
            continue;
        }
        if row["conflict"] == true {
            excluded_conflicts += 1;
            continue;
        }
        schema.compute(&mut row, &mut errors, &programs);
        records.push(row);
    }

    // ID 借用自稳定的行存储，避免逐行复制。一旦核对完成即可释放索引。
    let mut ids = HashSet::with_capacity(records.len());
    for row in &records {
        if let Some(id) = row.get("id") {
            ensure!(
                id.as_str().is_some_and(|s| !s.is_empty() && ids.insert(s)),
                "行 ID 无效或重复"
            );
        }
    }
    drop(ids);

    let indices = settings.indices(&records);
    let selected: Vec<_> = indices.iter().map(|&idx| records[idx].as_ref()).collect();
    let (summaries, ledger) = summary::totals(&schema, &settings, &selected)?;
    let (totals, ledger_totals) = if records.len() == selected.len() {
        (summaries.clone(), ledger.clone())
    } else {
        summary::totals(
            &schema,
            &settings,
            &records.iter().map(Cow::as_ref).collect::<Vec<_>>(),
        )?
    };
    let groups = summary::groups(&schema, &settings, &selected)?;
    let ops = summary::operations(&schema, &settings);
    let columns = if settings.columns.is_empty() {
        schema.columns.iter().map(|c| c.id.clone()).collect()
    } else {
        settings.columns
    };
    let mut result = json!({
        "total":records.len(), "visible":selected.len(), "columns":columns,
        "excludedLocked":excluded_locked, "excludedConflicts":excluded_conflicts
    });
    result["summaryOps"] = ops;
    result["summaries"] = summaries;
    result["totals"] = totals;
    result["ledger"] = ledger;
    result["ledgerTotals"] = ledger_totals;
    result["errors"] = Value::Array(errors);
    result["groups"] = Value::Array(groups);
    result["rows"] = Value::Array(
        indices
            .into_iter()
            .map(|i| std::mem::replace(&mut records[i], Cow::Borrowed(&Value::Null)).into_owned())
            .collect(),
    );
    Ok(result)
}
