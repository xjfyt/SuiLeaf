//! 统计按查询范围独立计算。货币列先按币种隔离，汇总不随分页变化。

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result, ensure};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use crate::schema::{Column, currency};
use crate::{Schema, as_decimal, is_blank, view::View};

fn exact_sum(lhs: Decimal, rhs: Decimal) -> Result<Decimal> {
    let sum = lhs.checked_add(rhs).context("合计超出数字范围")?;
    // Decimal 在放大比例后可能丢掉最低位，账务汇总发现精度损失就中止。
    if sum.scale() < lhs.scale().max(rhs.scale()) {
        ensure!(
            sum.checked_sub(lhs) == Some(rhs) && sum.checked_sub(rhs) == Some(lhs),
            "合计精度不足"
        );
    }
    Ok(sum)
}

fn format_money(value: Decimal) -> String {
    let mut text = value.normalize().to_string();
    match text.split_once('.').map(|(_, fraction)| fraction.len()) {
        None => text.push_str(".00"),
        Some(1) => text.push('0'),
        _ => {}
    }
    text
}

#[derive(Default)]
struct Aggregate {
    count: u64,
    amount: Option<Decimal>,
}

impl Aggregate {
    fn add(&mut self, op: &str, value: Decimal) -> Result<()> {
        self.amount = Some(match (op, self.amount) {
            (_, None) => value,
            ("max", Some(previous)) => previous.max(value),
            ("min", Some(previous)) => previous.min(value),
            (_, Some(previous)) => exact_sum(previous, value)?,
        });
        self.count += 1;
        Ok(())
    }

    fn output(&self, op: &str, money: bool) -> Result<Value> {
        let Some(mut amount) = self.amount else {
            return Ok(Value::Null);
        };
        if op == "average" {
            amount = amount
                .checked_div(Decimal::from(self.count))
                .context("无法计算平均值")?;
        }
        Ok(Value::String(if money {
            format_money(amount)
        } else {
            amount.normalize().to_string()
        }))
    }
}

fn summarize(field: &Column, op: &str, rows: &[&Value]) -> Result<Value> {
    let values = rows.iter().map(|r| &r[&field.id]);
    match op {
        "count" => return Ok(json!(rows.len())),
        "empty" => return Ok(json!(values.filter(|v| is_blank(v)).count())),
        "filled" => return Ok(json!(values.filter(|v| !is_blank(v)).count())),
        "unique" => {
            let mut seen = HashSet::new();
            for row in rows {
                let value = &row[&field.id];
                if is_blank(value) {
                    continue;
                }
                seen.insert(if field.kind == "money" {
                    format!("{}:{}", currency(row)?, as_decimal(value)?.normalize())
                } else if field.numeric() {
                    as_decimal(value)?.normalize().to_string()
                } else {
                    value.to_string()
                });
            }
            return Ok(json!(seen.len()));
        }
        _ => {
            ensure!(
                matches!(op, "sum" | "average" | "min" | "max"),
                "不支持的列汇总方式"
            );
            ensure!(field.numeric(), "数值统计仅适用于数值列");
        }
    }
    let mut aggregate = Aggregate::default();
    let mut amounts = BTreeMap::<&str, Aggregate>::new();
    for row in rows {
        let value = &row[&field.id];
        if is_blank(value) {
            continue;
        }
        let target = if field.kind == "money" {
            amounts.entry(currency(row)?).or_default()
        } else {
            &mut aggregate
        };
        target.add(op, as_decimal(value)?)?;
    }
    if field.kind != "money" {
        return aggregate.output(op, false);
    }
    let mut result = json!({});
    for (key, stat) in amounts {
        result[key] = stat.output(op, true)?;
    }
    Ok(result)
}

#[derive(Default)]
struct CurrencyTotals {
    income: Decimal,
    expense: Decimal,
    amount: Decimal,
}

// 账本默认同时显示收支余额和金额列合计，单次解析即可更新两者。
fn ledger(rows: &[&Value], sum_amount: bool) -> Result<(Value, Value)> {
    let mut totals = BTreeMap::<&str, CurrencyTotals>::new();
    for row in rows {
        if is_blank(&row["amount"]) {
            continue;
        }
        let values = totals.entry(currency(row)?).or_default();
        let amount = as_decimal(&row["amount"])?;
        let subtotal = if row["direction"] == "expense" {
            &mut values.expense
        } else {
            &mut values.income
        };
        *subtotal = exact_sum(*subtotal, amount)?;
        if sum_amount {
            values.amount = exact_sum(values.amount, amount)?;
        }
    }
    let mut result = json!({});
    let mut amounts = json!({});
    for (
        key,
        CurrencyTotals {
            income,
            expense,
            amount,
        },
    ) in totals
    {
        result[key] = json!({
            "income": format_money(income),
            "expense": format_money(expense),
            "balance": format_money(exact_sum(income, -expense)?),
        });
        if sum_amount {
            amounts[key] = Value::String(format_money(amount));
        }
    }
    Ok((result, amounts))
}

fn operation(column: &Column, view: &View) -> Option<String> {
    view.summaries
        .get(&column.id)
        .or(column.summary.as_ref())
        .map(|op| op.to_ascii_lowercase())
        .filter(|op| !matches!(op.as_str(), "" | "none"))
}

pub(crate) fn operations(schema: &Schema, view: &View) -> Value {
    let mut ops = json!({});
    for column in &schema.columns {
        if let Some(op) = operation(column, view) {
            ops[&column.id] = Value::String(op);
        }
    }
    ops
}

pub(crate) fn totals(schema: &Schema, view: &View, rows: &[&Value]) -> Result<(Value, Value)> {
    let mut summary = json!({});
    let mut sum_amount = false;
    for column in &schema.columns {
        if let Some(op) = operation(column, view) {
            if schema.ledger && column.id == "amount" && op == "sum" {
                sum_amount = true;
            } else {
                summary[&column.id] = summarize(column, &op, rows)?;
            }
        }
    }
    if !schema.ledger {
        return Ok((summary, json!({})));
    }
    let (balances, amounts) = ledger(rows, sum_amount)?;
    if sum_amount {
        summary["amount"] = amounts;
    }
    Ok((summary, balances))
}

fn group_key(column: Option<&Column>, by: &str, row: &Value) -> Result<Value> {
    if let Some(field) = column {
        let value = &row[by];
        if is_blank(value) {
            return Ok(Value::Null);
        }
        if field.numeric() {
            let number = as_decimal(value)?.normalize().to_string();
            return Ok(if field.kind == "money" {
                json!([currency(row)?, number])
            } else {
                json!(number)
            });
        }
        return Ok(value.clone());
    }
    let width = if by == "year" { 4 } else { 7 };
    Ok(json!(row["date"].as_str().and_then(|s| s.get(..width))))
}

pub(crate) fn groups(schema: &Schema, view: &View, rows: &[&Value]) -> Result<Vec<Value>> {
    let Some(by) = view.group_by.as_deref() else {
        return Ok(Vec::new());
    };
    let field = schema.column(by).ok();
    let mut positions = BTreeMap::new();
    let mut grouped: Vec<(Value, Vec<&Value>)> = Vec::new();
    for &row in rows {
        let key = group_key(field, by, row)?;
        let index = *positions.entry(key.to_string()).or_insert_with(|| {
            grouped.push((key, Vec::new()));
            grouped.len() - 1
        });
        grouped[index].1.push(row);
    }
    let mut output = Vec::with_capacity(grouped.len());
    for (key, items) in grouped {
        let (summaries, ledger) = totals(schema, view, &items)?;
        let mut group = json!({"count":items.len()});
        group["key"] = key;
        group["summaries"] = summaries;
        group["ledger"] = ledger;
        group["rows"] = Value::Array(items.into_iter().cloned().collect());
        output.push(group);
    }
    Ok(output)
}
