//! 合成属性视图，不访问工作区文件。

use super::*;

fn fixture() -> Value {
    serde_json::from_str(
        r#"{
        "id":"av", "name":"按月明细", "keyIDs":["title","cost","peak"], "viewID":"monthly",
        "keyValues":[
            {"key":{"id":"cost","name":"费用","type":"number","numberFormat":"CNY"},"values":[
                {"blockID":"a","number":{"content":0,"isNotEmpty":true}},
                {"blockID":"b","number":{"content":0,"isNotEmpty":false}},
                {"blockID":"c","number":{"content":12345678901234567890.125,"isNotEmpty":true}}
            ]},
            {"key":{"id":"title","name":"月份","type":"block"},"values":[
                {"blockID":"a","isDetached":true,"block":{"content":"2001-01"}},
                {"blockID":"b","isDetached":true,"block":{"content":"2001-01"}},
                {"blockID":"c","block":{"id":"note","content":"2001-02"}}
            ]},
            {"key":{"id":"peak","name":"峰值","type":"number"},"values":[
                {"blockID":"b","number":{"content":1.75}}
            ]}
        ],
        "views":[
            {"id":"other","type":"table","table":{"columns":[
                {"id":"cost","calc":{"operator":"Average"}}]}},
            {"id":"monthly","name":"按月","type":"table","itemIds":["b"],"pageSize":1,
                "sorts":[{"column":"title","order":"DESC"}],
                "filters":[{"combination":"and","filters":[
                    {"column":"cost","operator":">=","value":{"number":{"content":0}}}]}],
                "table":{"columns":[{"id":"title"},
                    {"id":"cost","calc":{"operator":"Sum"}},
                    {"id":"peak","hidden":true,"calc":{"operator":"Max"}}]}}
        ]
    }"#,
    )
    .unwrap()
}

#[test]
fn preserves_all_rows_field_types_and_per_view_rules() {
    let result = convert(&fixture()).unwrap();
    assert!(result.warnings.is_empty());
    let costs = column_id("av", "cost");
    let peaks = column_id("av", "peak");
    let titles = column_id("av", "title");
    let rows = result.rows;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], row_id("av", "b"));
    assert_eq!(rows[1]["id"], row_id("av", "a"));
    assert_eq!(rows[0][&titles], rows[1][&titles]);
    assert!(rows[0][&costs].is_null());
    assert_eq!(rows[1][&costs], "0");
    assert_eq!(rows[2][&costs], "12345678901234567890.125");
    assert_eq!(rows[0][&peaks], "1.75");
    let table = result.table;
    let view = &table["views"][1];
    assert_eq!(table["viewId"], view["id"]);
    assert_eq!(table["columns"][0]["id"], titles);
    assert_eq!(table["columns"][1]["summary"], "sum");
    assert_eq!(table["columns"][2]["summary"], "max");
    assert_eq!(table["columns"][1]["numberFormat"], "CNY");
    assert_eq!(view["columns"], json!([titles, costs]));
    assert_eq!(view["summaries"][&peaks], "max");
    assert_eq!(table["views"][0]["summaries"][&costs], "average");
    assert_eq!(view["sort"], json!([{"column":titles,"desc":true}]));
    assert_eq!(
        view["filters"],
        json!([{"column":costs,"op":"gte","value":"0"}])
    );
    assert_eq!(rows[2]["siyuanCells"][1]["block"]["id"], "note");
    assert_eq!(table["siyuan"]["keyValues"][0]["values"], json!([]));
}

#[test]
fn keeps_orphans_and_duplicate_cells_inert() {
    let mut av = fixture();
    av["keyValues"][2]["values"] = json!([
        {"blockID":"b","number":{"content":2}},
        {"blockID":"b","number":{"content":3}},
        {"blockID":"unknown","number":{"content":4}}
    ]);
    let converted = convert(&av).unwrap();
    assert_eq!(converted.warnings["avUnmatchedCell"], 1);
    assert_eq!(converted.warnings["avDuplicateCell"], 1);
    assert_eq!(converted.rows.len(), 3);
    assert_eq!(converted.rows[0][&column_id("av", "peak")], "2");
    assert_eq!(
        converted.rows[0]["siyuanCells"].as_array().unwrap().len(),
        4
    );
    assert_eq!(
        converted.table["siyuan"]["keyValues"][2]["values"][0]["blockID"],
        "unknown"
    );
}

#[test]
fn handles_old_layout_and_unsupported_filters_without_changing_membership() {
    let mut av = fixture();
    av["views"] = json!([{"type":"table","table":{
        "rowIds":["c","b","a"],
        "filters":[{"column":"title","operator":"Contains","value":{"type":"text","text":{"content":"01"}}}],
        "sorts":[{"column":"peak","order":"ASC"}]
    }}]);
    let first = convert(&av).unwrap();
    assert_eq!(first.rows[0]["id"], row_id("av", "c"));
    assert_eq!(first.table["views"][0]["filters"][0]["op"], "contains");
    assert_eq!(first.table["views"][0]["sort"][0]["desc"], false);
    av["views"][0]["table"]["filters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"operator":"custom"}));
    let second = convert(&av).unwrap();
    assert_eq!(first.rows, second.rows);
    assert!(second.table["views"][0]["filters"].is_null());
    assert_eq!(second.warnings["avUnsupportedFilter"], 1);
}

#[test]
fn extracts_assets_and_retains_untrusted_templates_as_data() {
    let av = json!({"id":"av","keyValues":[
        {"key":{"type":"block","id":"main"},"values":[{"blockID":"a","block":{"content":"示例"}}]},
        {"key":{"type":"mAsset","id":"docs"},"values":[{"blockID":"a","mAsset":[
            {"content":"assets/demo.png"},{"content":"https://example.invalid/p.png"}]}]},
        {"key":{"type":"template","id":"tpl","template":"{{ .data }}"},"values":[]},
        {"key":{"type":"checkbox","id":"ok"},"values":[{"blockID":"a","checkbox":{"checked":false}}]},
        {"key":{"type":"mSelect","id":"tags","options":[{"name":"甲"},{"name":"乙"}]},
            "values":[{"blockID":"a","mSelect":[{"content":"甲"},{"content":"乙"}]}]}
    ]});
    let result = convert(&av).unwrap();
    assert_eq!(result.assets.len(), 2);
    assert!(result.assets.contains("assets/demo.png"));
    assert_eq!(result.rows[0][&column_id("av", "ok")], false);
    assert_eq!(
        result.rows[0][&column_id("av", "tags")],
        json!(["甲", "乙"])
    );
    assert_eq!(result.table["columns"][4]["options"], json!(["甲", "乙"]));
    assert!(result.table["columns"][2]["formula"].is_null());
    assert_eq!(
        result.table["siyuan"]["keyValues"][2]["key"]["template"],
        "{{ .data }}"
    );
    assert_eq!(result.warnings["avStaticColumn"], 1);
}

#[test]
fn rejects_ambiguous_record_identity() {
    let mut av = fixture();
    av["keyValues"][1]["values"][1]["blockID"] = json!("a");
    assert!(convert(&av).is_err());
    av["keyValues"][1]["values"][1]["blockID"] = Value::Null;
    assert!(convert(&av).is_err());
    assert!(convert(&json!({"id":"broken"})).is_err());
}

#[test]
fn preserves_decimal_lexemes_without_floats_or_unbounded_expansion() {
    assert_eq!(decimal("1.207e+2").as_deref(), Some("120.7"));
    assert_eq!(decimal("-2e-7").as_deref(), Some("-0.0000002"));
    assert_eq!(decimal("1E2").as_deref(), Some("100"));
    assert_eq!(decimal("0.1000").as_deref(), Some("0.1000"));
    assert!(decimal("1e2147483647").is_none());
    assert!(decimal("-0.eE").is_none());
}

#[test]
fn date_range_keeps_original_millis_and_reports_projection() {
    let mut warnings = Warnings::new();
    let value = cell_value(
        &json!({"date":{"content":0,"isNotEmpty":true,"hasEndDate":true,"content2":86400000}}),
        "date",
        &mut warnings,
    );
    assert!(matches!(value.as_str(), Some("1970-01-01" | "1969-12-31")));
    assert_eq!(warnings["avDateRangeStartOnly"], 1);
    assert_eq!(
        cell_value(
            &json!({"date":{"content":0,"isNotEmpty":false}}),
            "date",
            &mut warnings
        ),
        Value::Null
    );
}

#[test]
fn imported_views_query_all_records_even_when_source_page_was_short() {
    let converted = convert(&fixture()).unwrap();
    suileaf_tables::validate_table(&converted.table).unwrap();
    let costs = column_id("av", "cost");
    let peaks = column_id("av", "peak");
    let filtered = suileaf_tables::query(
        &converted.table,
        &converted.rows,
        &converted.table["viewId"],
    )
    .unwrap();
    assert_eq!(filtered["total"], 3);
    assert_eq!(filtered["visible"], 2);
    assert_eq!(filtered["rows"][0]["id"], row_id("av", "c"));
    assert_eq!(filtered["summaries"][&costs], "12345678901234567890.125");
    assert!(filtered["summaries"][&peaks].is_null());
    assert_eq!(filtered["totals"][&peaks], "1.75");
    assert_eq!(filtered["errors"], json!([]));
    let other = suileaf_tables::query(
        &converted.table,
        &converted.rows,
        &converted.table["views"][0]["id"],
    )
    .unwrap();
    assert_eq!(other["visible"], 3);
    assert!(other["summaries"].get(&peaks).is_none());
}
