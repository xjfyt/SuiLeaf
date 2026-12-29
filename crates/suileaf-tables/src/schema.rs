//! 表字段与单元格校验。借用行仅在填充默认值、写入派生列或清除非法值时复制。

use std::{borrow::Cow, collections::HashMap};

use anyhow::{Context, Result, bail, ensure};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::formula;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Column {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub kind: String,
    pub formula: Option<String>,
    pub summary: Option<String>,
}

impl Column {
    pub fn numeric(&self) -> bool {
        matches!(self.kind.as_str(), "money" | "number" | "formula")
    }

    fn validate(&self, value: &Value) -> Result<()> {
        if value.is_null() || value.as_str().is_some_and(|t| t.trim().is_empty()) {
            return Ok(());
        }
        let text = || value.as_str().context("需要文本");
        match self.kind.as_str() {
            "money" | "number" => {
                as_decimal(value)?;
            }
            "date" | "month" => check_date(text()?, self.kind == "month")?,
            "checkbox" => ensure!(value.is_boolean(), "需要布尔值"),
            "multiSelect" => ensure!(
                value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string)),
                "需要多选文本数组"
            ),
            "attachment" => ensure!(value.is_array() || value.is_string(), "需要附件引用"),
            _ => {
                text()?;
            }
        }
        Ok(())
    }
}

pub(crate) fn is_blank(value: &Value) -> bool {
    value.is_null()
        || value.as_str().is_some_and(|text| text.trim().is_empty())
        || value.as_array().is_some_and(Vec::is_empty)
}

pub(crate) fn as_decimal(value: &Value) -> Result<Decimal> {
    let owned;
    let input = match value {
        Value::Number(number) => {
            owned = number.to_string();
            owned.as_str()
        }
        Value::String(text) => text.trim(),
        _ => bail!("需要十进制数"),
    };
    ensure!(
        !input.is_empty()
            && input.len() <= 96
            && input
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+')),
        "需要十进制数"
    );
    Decimal::from_str_exact(input).map_err(|_| anyhow::anyhow!("数字无效或超出可表示范围"))
}

pub(crate) fn check_date(value: &str, month: bool) -> Result<()> {
    let expected = if month { 7 } else { 10 };
    ensure!(
        value.len() == expected
            && value
                .bytes()
                .enumerate()
                .all(|(pos, b)| if matches!(pos, 4 | 7) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }),
        "日期格式错误"
    );
    // 固定宽度与 ASCII 数字已在上方校验，年月列无需临时拼接日期字符串。
    let digits = |slice: &str| {
        slice
            .bytes()
            .fold(0_u32, |n, b| n * 10 + u32::from(b - b'0'))
    };
    let year = digits(&value[..4]) as i32;
    let month_number = digits(&value[5..7]);
    let day = if month { 1 } else { digits(&value[8..]) };
    ensure!(
        NaiveDate::from_ymd_opt(year, month_number, day).is_some(),
        "日期不存在"
    );
    Ok(())
}

pub(crate) fn currency(row: &Value) -> Result<&str> {
    if row["currency"].is_null()
        || row["currency"]
            .as_str()
            .is_some_and(|s| s.trim().is_empty())
    {
        return Ok("CNY");
    }
    let key = row["currency"].as_str().context("货币代码应为大写字母")?;
    ensure!(
        key.len() == 3 && key.bytes().all(|b| b.is_ascii_uppercase()),
        "货币代码格式错误"
    );
    Ok(key)
}

/// 校验一条收支流水。货币采用大写三字母代码，金额符号由收支方向决定。
pub fn validate_ledger(row: &Value) -> Result<()> {
    ensure!(
        matches!(row["direction"].as_str(), Some("income" | "expense")),
        "收支方向无效"
    );
    check_date(row["date"].as_str().context("缺少日期")?, false)?;
    ensure!(
        as_decimal(&row["amount"])? >= Decimal::ZERO,
        "收支金额不得为负数"
    );
    currency(row)?;
    for field in ["memo", "category", "noteId"] {
        ensure!(
            row[field].is_null() || row[field].is_string(),
            "收支文本字段格式错误"
        );
    }
    Ok(())
}

pub(crate) struct Schema {
    pub columns: Vec<Column>,
    ids: HashMap<String, usize>,
    labels: HashMap<String, Option<usize>>,
    pub ledger: bool,
    formulas: Vec<usize>,
}

impl Schema {
    pub fn load(table: &Value) -> Result<Self> {
        let fields = table["columns"].as_array().context("表格缺少列定义")?;
        ensure!(
            !fields.is_empty() && fields.len() <= 512,
            "表格应有 1 到 512 列"
        );
        let mut schema = Self {
            columns: Vec::with_capacity(fields.len()),
            ids: HashMap::new(),
            labels: HashMap::new(),
            ledger: table["id"] == "ledger",
            formulas: Vec::new(),
        };
        for (index, field) in fields.iter().enumerate() {
            let column: Column = serde_json::from_value(field.clone())
                .map_err(|_| anyhow::anyhow!("第 {} 列定义不完整", index + 1))?;
            ensure!(
                !column.id.trim().is_empty()
                    && column.id.len() <= 128
                    && column.id.trim() == column.id
                    && !column.id.contains([']', '['])
                    && !column.id.chars().any(char::is_control)
                    && !matches!(
                        column.id.as_str(),
                        "id" | "rev"
                            | "kind"
                            | "locked"
                            | "deleted"
                            | "conflict"
                            | "tableId"
                            | "createdAt"
                            | "updatedAt"
                    ),
                "无效或受保留的列 ID"
            );
            ensure!(
                schema.ids.insert(column.id.clone(), index).is_none(),
                "列 ID 重复"
            );
            ensure!(
                matches!(
                    column.kind.as_str(),
                    "text"
                        | "number"
                        | "money"
                        | "date"
                        | "month"
                        | "select"
                        | "multiSelect"
                        | "checkbox"
                        | "attachment"
                        | "formula"
                ),
                "未知列类型"
            );
            if !column.name.is_empty() {
                schema
                    .labels
                    .entry(column.name.clone())
                    .and_modify(|id| *id = None)
                    .or_insert(Some(index));
            }
            if column.kind == "formula" || column.formula.is_some() {
                ensure!(
                    column.numeric()
                        && column
                            .formula
                            .as_ref()
                            .is_some_and(|f| !f.trim().is_empty()),
                    "公式需要表达式及数值类型"
                );
                schema.formulas.push(index);
            }
            schema.columns.push(column);
        }
        if schema.ledger {
            for (id, kind) in [
                ("date", "date"),
                ("direction", "select"),
                ("amount", "money"),
                ("currency", "select"),
            ] {
                let field = schema.column(id)?;
                ensure!(
                    field.kind == kind && field.formula.is_none(),
                    "内建收支字段不可改为其他类型或公式"
                );
            }
        }
        Ok(schema)
    }

    pub fn column(&self, id: &str) -> Result<&Column> {
        Ok(&self.columns[*self.ids.get(id).context("未找到指定列")?])
    }

    pub fn reference(&self, name: &str) -> Result<usize> {
        if let Some(index) = self.ids.get(name) {
            return Ok(*index);
        }
        self.labels
            .get(name)
            .context("公式引用未知列")?
            .context("列名有歧义，请改用列 ID")
    }

    pub fn compile(&self) -> Vec<Option<Result<formula::Program<'_>>>> {
        self.columns
            .iter()
            .map(|c| c.formula.as_deref().map(formula::compile))
            .collect()
    }

    pub fn compute(
        &self,
        row: &mut Cow<'_, Value>,
        errors: &mut Vec<Value>,
        programs: &[Option<Result<formula::Program<'_>>>],
    ) {
        let source = row.as_ref();
        let mut invalid = Vec::new();
        let mut failed = vec![
            false;
            if self.formulas.is_empty() {
                0
            } else {
                self.columns.len()
            }
        ];
        let mut report = |input: &Value, index: usize, err: anyhow::Error| {
            errors.push(json!({"rowId": input["id"], "column": self.columns[index].id, "message": err.to_string()}));
        };
        for (index, column) in self.columns.iter().enumerate() {
            if column.formula.is_some() {
                continue;
            }
            let checked = if self.ledger && column.id == "amount" {
                validate_ledger(source)
            } else if column.kind == "money" {
                currency(source).and_then(|_| column.validate(&source[&column.id]))
            } else {
                column.validate(&source[&column.id])
            };
            if let Err(error) = checked {
                report(source, index, error);
                if !failed.is_empty() {
                    failed[index] = true;
                }
                invalid.push(index);
            }
        }
        let valid_currency = self.formulas.is_empty() || currency(source).is_ok();
        // 先按原始内容完整检查一行。普通只读行只有出错或需要派生值时才会复制。
        for index in invalid {
            row.to_mut()[&self.columns[index].id] = Value::Null;
        }
        if self.ledger && is_blank(&row["currency"]) {
            row.to_mut()["currency"] = json!("CNY");
        }
        if self.formulas.is_empty() {
            return;
        }
        // 对未求值依赖显式入栈，避免长链与表达式嵌套相乘导致移动端线程栈耗尽。
        let mut pending = vec![false; self.columns.len()];
        for &i in &self.formulas {
            pending[i] = true;
        }
        let mut stack = Vec::new();
        for &root in &self.formulas {
            if !pending[root] {
                continue;
            }
            stack.push(root);
            while let Some(&i) = stack.last() {
                let column = &self.columns[i];
                let mut dependency = None;
                let computed = programs[i]
                    .as_ref()
                    .context("缺少公式")
                    .and_then(|result| result.as_ref().map_err(|e| anyhow::anyhow!(e.to_string())))
                    .and_then(|program| {
                        formula::run(program, &mut |name| {
                            let index = self.reference(name)?;
                            let field = &self.columns[index];
                            ensure!(field.numeric(), "公式只能读取数值列");
                            if pending[index] {
                                ensure!(!stack.contains(&index), "公式循环引用");
                                dependency = Some(index);
                                bail!("等待依赖列");
                            }
                            ensure!(!failed[index], "公式依赖的单元格有误");
                            let value = &row[&field.id];
                            if is_blank(value) {
                                Ok(None)
                            } else {
                                Ok(Some(as_decimal(value)?))
                            }
                        })
                    });
                if let Some(next) = dependency {
                    stack.push(next);
                    continue;
                }
                pending[i] = false;
                stack.pop();
                let result = computed.and_then(|value| {
                    if column.kind == "money" {
                        ensure!(valid_currency, "货币代码格式错误");
                    }
                    Ok(value)
                });
                let value = match result {
                    Ok(Some(decimal)) => Value::String(decimal.to_string()),
                    Ok(None) => Value::Null,
                    Err(error) => {
                        failed[i] = true;
                        report(row, i, error);
                        Value::Null
                    }
                };
                row.to_mut()[&column.id] = value;
            }
        }
    }
}
