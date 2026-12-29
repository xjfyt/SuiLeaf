//! 纯内存合成数据，覆盖宿主共用的 JSON 契约。

use anyhow::Result;
use serde_json::{Value, json};
use suileaf_tables::{
    export_csv, ledger_table, parse_csv, query, query_owned, validate_ledger, validate_table,
};

fn expense(id: &str, amount: &str, category: &str) -> Value {
    json!({"id":id,"tableId":"ledger","date":"2024-02-29","direction":"expense",
           "category":category,"currency":"CNY","amount":amount})
}

#[test]
fn filtered_ledger_distinguishes_same_day_rows_and_currency() -> Result<()> {
    let table = ledger_table();
    validate_table(&table)?;
    let mut other = expense("usd", "0.20", "饮品");
    other["currency"] = json!("USD");
    let mut income = expense("bonus", "7.01", "收入");
    income["direction"] = json!("income");
    income["date"] = json!("2024-03-01");
    let rows = vec![
        expense("a", "0.10", "饮品"),
        expense("b", "0.20", "饮品"),
        expense("c", "0.20", "交通"),
        other,
        income,
    ];
    let original = rows.clone();
    let view = json!({"filters":[
        {"column":"category","op":"eq","value":"饮品"},
        {"column":"date","op":"between","value":["2024-02-01","2024-02-29"]}
    ],"columns":["category","amount"]});
    let result = query(&table, &rows, &view)?;
    assert_eq!(result["visible"], 3);
    assert_eq!(result["total"], 5);
    assert_eq!(result["columns"], view["columns"]);
    assert_eq!(
        result["summaries"]["amount"],
        json!({"CNY":"0.30","USD":"0.20"})
    );
    assert_eq!(result["ledger"]["CNY"]["expense"], "0.30");
    assert_eq!(result["ledger"]["USD"]["balance"], "-0.20");
    assert_eq!(
        result["ledgerTotals"]["CNY"],
        json!({"expense":"0.50","income":"7.01","balance":"6.51"})
    );
    let months = query(&table, &rows, &json!("monthly"))?;
    assert_eq!(months["groups"][0]["key"], "2024-03");
    assert_eq!(months["groups"][1]["count"], 4);
    assert_eq!(rows, original);
    Ok(())
}

#[test]
fn private_deleted_foreign_and_conflict_rows_never_reach_totals_or_errors() -> Result<()> {
    let rows = vec![
        expense("a", "1.00", "交通"),
        json!({"id":"lock","locked":true,"amount":"99"}),
        json!({"id":"gone","deleted":true,"amount":"99"}),
        json!({"id":"other","tableId":"other","amount":"99"}),
        json!({"id":"unconfirmed","conflict":true,"amount":"99"}),
    ];
    let result = query(&ledger_table(), &rows, &json!({}))?;
    assert_eq!(result["total"], 1);
    assert_eq!(result["ledger"]["CNY"]["expense"], "1.00");
    assert_eq!(result["errors"], json!([]));
    assert_eq!(result["excludedLocked"], true);
    assert_eq!(result["excludedConflicts"], 1);
    assert!(!result.to_string().contains("99"));
    assert!(
        query(
            &ledger_table(),
            &[rows[0].clone(), rows[0].clone()],
            &json!({})
        )
        .is_err()
    );
    assert!(
        query_owned(
            &ledger_table(),
            vec![rows[0].clone(), rows[0].clone()],
            &json!({})
        )
        .is_err()
    );
    assert_eq!(query_owned(&ledger_table(), rows, &json!({}))?, result);
    Ok(())
}

#[test]
fn owned_query_reuses_cells_and_matches_borrowed_formulas_and_groups() -> Result<()> {
    let mut table = ledger_table();
    table["columns"].as_array_mut().unwrap().push(json!({
        "id":"double","kind":"money","formula":"[amount] * 2","summary":"sum"
    }));
    let mut usd = expense("b", "4.00", "文具");
    usd["currency"] = json!("USD");
    let rows = vec![
        expense("a", "3.00", "文具"),
        usd,
        expense("c", "1.00", "交通"),
        expense("d", "0.00000000000000000000000000001", "其他"),
    ];
    let view = json!({
        "filters":[{"column":"double","op":"gte","value":"6.00"}],
        "sort":[{"column":"amount","desc":true}],
        "columns":["category","double"],
        "groupBy":"category"
    });
    let expected = query(&table, &rows, &view)?;
    assert!(rows[1].get("double").is_none());
    let original_text = rows[1]["category"].as_str().unwrap().as_ptr();
    let actual = query_owned(&table, rows, &view)?;
    assert_eq!(actual, expected);
    assert_eq!(actual["columns"], view["columns"]);
    assert_eq!(
        actual["rows"][0]["category"].as_str().unwrap().as_ptr(),
        original_text
    );
    assert_eq!(actual["rows"][0]["id"], "b");
    assert_eq!(actual["rows"][0]["amount"], "4.00");
    assert_eq!(actual["groups"][0]["rows"], actual["rows"]);
    assert_eq!(
        actual["summaries"]["double"],
        json!({"USD":"8.00","CNY":"6.00"})
    );
    assert_eq!(
        actual["totals"]["double"],
        json!({"USD":"8.00","CNY":"8.00"})
    );
    assert_eq!(actual["errors"][0]["rowId"], "d");
    Ok(())
}

#[test]
fn changing_amount_summary_preserves_ledger_and_does_not_sum_unrequested_values() -> Result<()> {
    let table = ledger_table();
    let mut incoming = expense("b", "5.50", "其他");
    incoming["direction"] = json!("income");
    let mut rows = vec![expense("a", "1.00", "文具"), incoming];
    for (op, amount) in [("max", "5.50"), ("sum", "6.50"), ("none", "")] {
        let output = query_owned(&table, rows.clone(), &json!({"summaries":{"amount":op}}))?;
        assert_eq!(output["ledger"]["CNY"]["balance"], "4.50");
        if op == "none" {
            assert!(output["summaryOps"].get("amount").is_none());
            assert!(output["summaries"].get("amount").is_none());
        } else {
            assert_eq!(output["summaryOps"]["amount"], op);
            assert_eq!(output["summaries"]["amount"]["CNY"], amount);
        }
    }
    rows[0]["amount"] = json!("79228162514264337593543950335");
    rows[1]["amount"] = json!("79228162514264337593543950335");
    assert!(query_owned(&table, rows.clone(), &json!({"summaries":{"amount":"sum"}})).is_err());
    let output = query_owned(&table, rows, &json!({"summaries":{"amount":"none"}}))?;
    assert_eq!(output["ledger"]["CNY"]["balance"], "0.00");
    Ok(())
}

#[test]
fn validation_rejects_bad_amount_date_or_currency_before_counting() -> Result<()> {
    let row = expense("test", "0.0001", "其他");
    validate_ledger(&row)?;
    for (field, invalid) in [
        ("amount", "-0.01"),
        ("amount", "10_00"),
        ("amount", "1.2.3"),
        ("direction", "unknown"),
        ("amount", "0.00000000000000000000000000001"),
        ("currency", "CN"),
        ("date", "2026-02-29"),
    ] {
        let mut bad = row.clone();
        bad[field] = json!(invalid);
        assert!(validate_ledger(&bad).is_err());
        let result = query(&ledger_table(), &[bad], &json!({}))?;
        assert!(result["errors"][0]["message"].is_string());
        assert_eq!(result["ledger"], json!({}));
    }
    let overflow = [
        expense("a", "79228162514264337593543950335", "其他"),
        expense("b", "0.01", "其他"),
    ];
    assert!(query(&ledger_table(), &overflow, &json!({})).is_err());
    Ok(())
}

#[test]
fn monthly_custom_columns_compute_forward_dependencies_and_distinguish_blanks() -> Result<()> {
    let table = json!({"id":"monthly", "columns":[
        {"id":"month","name":"归属月","kind":"month"},
        {"id":"result","name":"结果","kind":"formula","formula":"ROUND([小计]*1.2, 2)", "summary":"sum"},
        {"id":"subtotal","name":"小计","kind":"number","formula":"[q]*[price]","summary":"max"},
        {"id":"q","name":"个数","kind":"number","summary":"average"},
        {"id":"price","name":"单价","kind":"number","summary":"unique"}
    ]});
    let rows = [
        json!({"month":"2025-12","q":"2","price":"1.25","result":"900"}),
        json!({"month":"2025-12","q":"0","price":"1.250"}),
        json!({"month":"2025-12","q":"","price":"1.25"}),
    ];
    validate_table(&table)?;
    let result = query(&table, &rows, &json!({"groupBy":"month"}))?;
    assert_eq!(
        result["summaries"],
        json!({"result":"3","subtotal":"2.5","q":"1","price":1})
    );
    assert_eq!(result["groups"][0]["count"], 3);
    assert_eq!(result["errors"], json!([]));
    assert!(result["rows"][2]["result"].is_null());
    assert_eq!(rows[0]["result"], "900");
    let filtered = query(
        &table,
        &rows,
        &json!({
            "filters":[{"column":"result","op":"gte","value":0}],
            "summaries":{"subtotal":"min","q":"filled","result":"none"}
        }),
    )?;
    assert_eq!(
        filtered["summaryOps"],
        json!({"subtotal":"min","q":"filled","price":"unique"})
    );
    assert_eq!(filtered["summaries"]["subtotal"], "0");
    assert_eq!(filtered["summaries"]["q"], 2);
    let exported = export_csv(&table, filtered["rows"].as_array().unwrap())?;
    assert_eq!(parse_csv(&exported)?["rows"].as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn cells_report_cycles_without_evaluating_skipped_dependencies_or_scripts() -> Result<()> {
    let table = json!({"columns":[
        {"id":"x","kind":"number","formula":"IF(n, y, 4)"},
        {"id":"y","kind":"number","formula":"x + 3"},
        {"id":"n","kind":"number"},
        {"id":"z","kind":"formula","formula":"2/n"}
    ]});
    let result = query(
        &table,
        &[json!({"id":"zero","n":"0"}), json!({"id":"one","n":"1"})],
        &json!({}),
    )?;
    assert_eq!(result["rows"][0]["x"], "4");
    assert_eq!(result["rows"][0]["y"], "7");
    assert!(result["rows"][1]["x"].is_null());
    assert!(result["rows"][1]["y"].is_null());
    assert_eq!(result["errors"].as_array().unwrap().len(), 3);
    assert_eq!(result["errors"][0]["column"], "z");
    assert_eq!(result["errors"][0]["rowId"], "zero");
    assert!(
        validate_table(&json!({"columns":[{"id":"x","kind":"formula","formula":"HTTP(1)"}]}))
            .is_err()
    );
    assert!(validate_table(&json!({"columns":[{"id":"rev","kind":"text"}]})).is_err());
    Ok(())
}

#[test]
fn bind_ids_renames_without_rewriting_partial_or_invalid_expressions() -> Result<()> {
    let mut table = json!({"columns":[
        {"id":"fixed-q","name":"数量","kind":"number"},
        {"id":"v","name":"金额","kind":"number"},
        {"id":"out","name":"结果","kind":"formula","formula":"=SUM(数量 , [ 金额 ], 数量)"}
    ]});
    suileaf_tables::bind_formulas(&mut table)?;
    assert_eq!(
        table["columns"][2]["formula"],
        "=SUM([fixed-q] , [v], [fixed-q])"
    );
    table["columns"][0]["name"] = json!("新名称");
    suileaf_tables::bind_formulas(&mut table)?;
    let output = query(&table, &[json!({"fixed-q":1,"v":8})], &json!({}))?;
    assert_eq!(output["rows"][0]["out"], "10");
    table["columns"][2]["formula"] = json!("金额+未知列");
    let before = table.clone();
    assert!(suileaf_tables::bind_formulas(&mut table).is_err());
    assert_eq!(table, before);
    for reserved in [
        "id",
        "kind",
        "rev",
        "locked",
        "conflict",
        "deleted",
        "tableId",
        "createdAt",
        "updatedAt",
    ] {
        assert!(validate_table(&json!({"columns":[{"id":reserved,"kind":"text"}]})).is_err());
    }
    Ok(())
}
