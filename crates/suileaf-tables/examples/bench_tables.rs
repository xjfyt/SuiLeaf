//! 仅测内存表引擎，输入由本程序合成。详见 docs/04-modules/02-tables.md。

use std::time::Instant;

use anyhow::{Result, ensure};
use serde_json::json;
use suileaf_tables::{ledger_table, query_owned};

fn main() -> Result<()> {
    let count = std::env::args()
        .nth(1)
        .as_deref()
        .unwrap_or("10000")
        .parse::<usize>()?;
    ensure!(matches!(count, 10000 | 100000), "请选择 10000 或 100000 行");
    let table = ledger_table();
    let view = json!({
        "filters":[{"column":"category","op":"eq","value":"文具"}],
        "summaries":{"amount":"sum"}
    });
    let rows = (0..count)
        .map(|i| {
            json!({
                "id":format!("row-{i}"), "kind":"row", "locked":false,
                "deleted":false, "rev":format!("test-{i}"), "tableId":"ledger",
                "date":"2040-08-01", "category":if i % 10 == 0 {"文具"} else {"其他"},
                "currency":"CNY", "direction":"expense", "amount":"0.01", "memo":"合成流水"
            })
        })
        .collect();
    let start = Instant::now();
    let result = query_owned(&table, rows, &view)?;
    let elapsed = start.elapsed();
    assert_eq!(result["visible"], count / 10);
    assert_eq!(
        result["summaries"]["amount"]["CNY"],
        format!("{}.00", count / 1000)
    );
    assert_eq!(
        result["ledgerTotals"]["CNY"]["expense"],
        format!("{}.00", count / 100)
    );
    println!("{count} 行，命中 {} 行，查询耗时 {elapsed:?}", count / 10);
    Ok(())
}
