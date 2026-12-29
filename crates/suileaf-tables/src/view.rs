//! 临时筛选和保存视图共用一套检查与求值逻辑。只调整引用，保留原表顺序。

use std::{
    borrow::{Borrow, Cow},
    cmp::Reverse,
    collections::BTreeMap,
};

use anyhow::{Result, anyhow, ensure};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;

use crate::{Schema, as_decimal, check_date, is_blank};

pub(crate) struct View {
    pub group_by: Option<String>,
    pub columns: Vec<String>,
    pub summaries: BTreeMap<String, String>,
    filters: Vec<Predicate>,
    any: bool,
    sort: Vec<(Field, bool)>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Definition {
    #[serde(rename = "id")]
    _id: Option<String>,
    #[serde(rename = "name")]
    _name: Option<String>,
    columns: Vec<String>,
    group_by: Option<String>,
    summaries: BTreeMap<String, String>,
    filters: Vec<Filter>,
    sort: Vec<Sort>,
    #[serde(rename = "match")]
    mode: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sort {
    column: String,
    #[serde(default)]
    desc: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    column: String,
    op: Op,
    #[serde(default)]
    value: Value,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Op {
    Eq,
    Ne,
    In,
    Contains,
    Gt,
    Gte,
    Lt,
    Lte,
    Between,
    IsEmpty,
    NotEmpty,
}

struct Field {
    id: String,
    kind: String,
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum Cell<'a> {
    Number(Decimal),
    Checked(bool),
    Text(Cow<'a, str>),
}

impl Cell<'_> {
    // 只有保存到视图中的条件需要独立持有文本。筛选、排序时直接借用原始行。
    fn into_owned(self) -> Cell<'static> {
        match self {
            Self::Number(n) => Cell::Number(n),
            Self::Checked(b) => Cell::Checked(b),
            Self::Text(text) => Cell::Text(Cow::Owned(text.into_owned())),
        }
    }
}

impl Field {
    fn load(schema: &Schema, id: String) -> Result<Self> {
        let kind = schema.column(&id)?.kind.clone();
        Ok(Self { id, kind })
    }

    fn cell<'a>(&self, value: &'a Value) -> Result<Cell<'a>> {
        ensure!(!is_blank(value), "空值请用空白条件筛选");
        match self.kind.as_str() {
            "number" | "money" | "formula" => Ok(Cell::Number(as_decimal(value)?)),
            "checkbox" => value
                .as_bool()
                .map(Cell::Checked)
                .ok_or_else(|| anyhow!("需要布尔值")),
            kind => {
                let text = value
                    .as_str()
                    .ok_or_else(|| anyhow!("筛选条件需要字符串"))?;
                if matches!(kind, "date" | "month") {
                    check_date(text, kind == "month")?;
                }
                Ok(Cell::Text(Cow::Borrowed(text)))
            }
        }
    }
}

struct Predicate {
    field: Field,
    op: Op,
    operands: Vec<Cell<'static>>,
}

impl Predicate {
    fn load(schema: &Schema, filter: Filter) -> Result<Self> {
        let field = Field::load(schema, filter.column)?;
        let op = filter.op;
        let raw = match op {
            Op::IsEmpty | Op::NotEmpty => {
                ensure!(filter.value.is_null(), "空白条件无需提供值");
                Vec::new()
            }
            Op::Between | Op::In => {
                let Value::Array(values) = filter.value else {
                    return Err(anyhow!("范围和多选条件需要数组"));
                };
                ensure!(!values.is_empty(), "筛选值不可为空数组");
                ensure!(
                    !matches!(op, Op::Between) || values.len() == 2,
                    "范围需要两个端点"
                );
                values
            }
            _ => vec![filter.value],
        };
        if matches!(
            field.kind.as_str(),
            "multiSelect" | "attachment" | "checkbox"
        ) {
            ensure!(
                !matches!(op, Op::Gt | Op::Gte | Op::Lt | Op::Lte | Op::Between),
                "此列不支持范围比较"
            );
        }
        if matches!(op, Op::Contains) {
            ensure!(
                matches!(
                    field.kind.as_str(),
                    "text" | "select" | "multiSelect" | "attachment"
                ),
                "此列不支持包含条件"
            );
        }
        let operands = raw
            .iter()
            .map(|v| field.cell(v).map(Cell::into_owned))
            .collect::<Result<Vec<_>>>()?;
        if matches!(op, Op::Between) {
            ensure!(operands[0] <= operands[1], "范围下限不能大于上限");
        }
        Ok(Self {
            field,
            op,
            operands,
        })
    }

    fn matches<'a>(&'a self, row: &'a Value) -> bool {
        let value = &row[&self.field.id];
        match self.op {
            Op::IsEmpty => return is_blank(value),
            Op::NotEmpty => return !is_blank(value),
            _ if is_blank(value) => return false,
            _ => {}
        }
        let args: &[Cell<'a>] = &self.operands;
        if let Some(items) = value.as_array() {
            let matched = items
                .iter()
                .any(|v| self.field.cell(v).is_ok_and(|c| args.contains(&c)));
            return if matches!(self.op, Op::Ne) {
                !matched
            } else {
                matched
            };
        }
        let Ok(cell) = self.field.cell(value) else {
            return false;
        };
        match self.op {
            Op::Eq | Op::In => args.contains(&cell),
            Op::Ne => cell != args[0],
            Op::Gt => cell > args[0],
            Op::Gte => cell >= args[0],
            Op::Lt => cell < args[0],
            Op::Lte => cell <= args[0],
            Op::Between => args[0] <= cell && cell <= args[1],
            Op::Contains => {
                matches!((&cell, &args[0]), (Cell::Text(s), Cell::Text(sub)) if s.contains(sub.as_ref()))
            }
            Op::IsEmpty | Op::NotEmpty => false,
        }
    }
}

fn saved<'a>(table: &'a Value, id: &str) -> Result<&'a Value> {
    let mut views = table["views"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["id"].as_str() == Some(id));
    let selected = views.next().ok_or_else(|| anyhow!("保存视图不存在"))?;
    ensure!(views.next().is_none(), "保存视图 ID 重复");
    Ok(selected)
}

impl View {
    pub fn load(table: &Value, requested: &Value, schema: &Schema) -> Result<Self> {
        let selected = match requested.as_str() {
            Some(id) => saved(table, id)?,
            None => requested,
        };
        ensure!(selected.is_object(), "视图必须是对象或保存视图 ID");
        let def = Definition::deserialize(selected).map_err(|_| anyhow!("视图字段或操作符无效"))?;
        let any = match def.mode.as_deref().unwrap_or("all") {
            "any" => true,
            "all" => false,
            _ => return Err(anyhow!("未知筛选组合方式")),
        };
        for id in def.columns.iter().chain(def.summaries.keys()) {
            schema.column(id)?;
        }
        if let Some(id) = &def.group_by {
            if matches!(id.as_str(), "month" | "year") && schema.column(id).is_err() {
                ensure!(
                    schema.column("date")?.kind == "date",
                    "按年月分组需要日期列"
                );
            } else {
                schema.column(id)?;
            }
        }
        let filters = def
            .filters
            .into_iter()
            .map(|f| Predicate::load(schema, f))
            .collect::<Result<Vec<_>>>()?;
        let sort = def
            .sort
            .into_iter()
            .map(|s| Ok((Field::load(schema, s.column)?, s.desc)))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            group_by: def.group_by,
            columns: def.columns,
            summaries: def.summaries,
            filters,
            any,
            sort,
        })
    }

    #[cfg(test)]
    fn select<'a>(&self, rows: &'a [Value]) -> Vec<&'a Value> {
        self.indices(rows)
            .into_iter()
            .map(|index| &rows[index])
            .collect()
    }

    pub fn indices(&self, rows: &[impl Borrow<Value>]) -> Vec<usize> {
        let mut selected: Vec<_> = if self.filters.is_empty() {
            (0..rows.len()).collect()
        } else {
            (0..rows.len())
                .filter(|&index| {
                    let row = rows[index].borrow();
                    if self.any {
                        self.filters.iter().any(|p| p.matches(row))
                    } else {
                        self.filters.iter().all(|p| p.matches(row))
                    }
                })
                .collect()
        };
        // 从次要排序键开始稳定排序。每列只解析一次，空值在两个方向都排在末尾。
        #[derive(Eq, PartialEq, Ord, PartialOrd)]
        enum Key<'a> {
            Asc(Cell<'a>),
            Desc(Reverse<Cell<'a>>),
            Empty,
        }
        for (field, desc) in self.sort.iter().rev() {
            selected.sort_by_cached_key(|&index| {
                let value = &rows[index].borrow()[&field.id];
                if is_blank(value) {
                    return Key::Empty;
                }
                let cell = if value.is_array() {
                    Cell::Text(Cow::Owned(value.to_string()))
                } else if let Ok(cell) = field.cell(value) {
                    cell
                } else {
                    return Key::Empty;
                };
                if *desc {
                    Key::Desc(Reverse(cell))
                } else {
                    Key::Asc(cell)
                }
            });
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table() -> Value {
        json!({
            "columns":[{"id":"n","kind":"money"},{"id":"date","kind":"date"},
                {"id":"tags","kind":"multiSelect"},{"id":"ok","kind":"checkbox"}],
            "views":[{"id":"v","name":"金额区间","filters":[
                {"column":"n","op":"between","value":["2.00",10]},
                {"column":"tags","op":"in","value":["甲","乙"]}],
                "sort":[{"column":"n","desc":true},{"column":"date"}]}]
        })
    }

    #[test]
    fn saved_range_and_stable_secondary_keys() -> Result<()> {
        let table = table();
        let view = View::load(&table, &json!("v"), &Schema::load(&table)?)?;
        let rows = [
            json!({"n":2,"tags":["甲"]}),
            json!({"n":"10.00","date":"2026-04-02","tags":["丙","乙"]}),
            json!({"n":10,"date":"2026-04-01","tags":["乙"]}),
            json!({"n":"9.99","tags":["丙"]}),
            json!({"n":"10.01","tags":["甲"]}),
        ];
        assert_eq!(view.select(&rows), [&rows[2], &rows[1], &rows[0]]);
        Ok(())
    }

    #[test]
    fn any_mode_preserves_zero_false_and_sorts_null_last() -> Result<()> {
        let table = table();
        let view = View::load(
            &table,
            &json!({
                "match":"any","filters":[{"column":"ok","op":"eq","value":false},
                    {"column":"n","op":"eq","value":0}],
                "sort":[{"column":"n","desc":true}]
            }),
            &Schema::load(&table)?,
        )?;
        let rows = [json!({"ok":false}), json!({"n":"0.00"}), json!({"ok":true})];
        assert_eq!(view.select(&rows), [&rows[1], &rows[0]]);
        Ok(())
    }

    #[test]
    fn textual_filters_and_sort_borrow_the_input() -> Result<()> {
        let table = crate::ledger_table();
        let schema = Schema::load(&table)?;
        let rows = [
            json!({"date":"2026-01-02","memo":"苹果派"}),
            json!({"date":"2026-01-02","memo":"苹果"}),
            json!({"date":"2026-01-01","memo":"苹果"}),
        ];
        for name in ["date", "memo"] {
            let field = Field::load(&schema, name.to_owned())?;
            assert!(matches!(
                field.cell(&rows[0][name])?,
                Cell::Text(Cow::Borrowed(_))
            ));
        }
        let view = View::load(
            &table,
            &json!({
                "filters":[{"column":"memo","op":"contains","value":"苹果"},
                           {"column":"date","op":"gte","value":"2026-01-02"}],
                "sort":[{"column":"memo"}]
            }),
            &schema,
        )?;
        assert_eq!(view.indices(&rows), [1, 0]);
        Ok(())
    }

    #[test]
    fn malformed_view_never_silently_shows_all_rows() -> Result<()> {
        let table = table();
        let schema = Schema::load(&table)?;
        for view in [
            json!("missing"),
            json!({"filter":[]}),
            json!({"groupBy":"missing"}),
            json!({"filters":[{"column":"date","op":"gt","value":"2026-02-29"}]}),
            json!({"filters":[{"column":"tags","op":"gt","value":"甲"}]}),
            json!({"filters":[{"column":"n","op":"between","value":[9,2]}]}),
            json!({"filters":[{"column":"n","op":"greater","value":1}]}),
        ] {
            assert!(View::load(&table, &view, &schema).is_err());
        }
        Ok(())
    }
}
