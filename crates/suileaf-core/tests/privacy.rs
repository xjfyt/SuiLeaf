//! 视图、导航与导出只应暴露明确允许的数据。
use anyhow::Result;
use serde_json::json;
use suileaf_core::Service;

#[test]
fn filtered_csv_respects_column_projection_and_metadata_has_no_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Service::new(dir.path().join("vault"));
    app.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    let note =
        app.call(json!({"op":"save","kind":"note","data":{"title":"本地示例","body":"散步"}}))?;
    let meta = app.call(json!({"op":"metadata","id":note["id"]}))?;
    assert_eq!(meta["rev"], note["rev"]);
    assert!(meta.get("title").is_none() && meta.get("body").is_none());
    let row=app.call(json!({"op":"save","kind":"row","data":{"tableId":"ledger","date":"2030-01-01","amount":"21.10","direction":"expense","memo":"界面已隐藏的内容"}}))?;
    let result =
        app.call(json!({"op":"csvExport","tableId":"ledger","view":{"columns":["amount"]}}))?;
    let csv = result["text"].as_str().unwrap();
    assert!(csv.contains("21.10") && !csv.contains("界面已隐藏的内容"));
    let overview = app.call(json!({"op":"overview"}))?;
    assert_eq!(overview.as_array().unwrap().len(), 1);
    app.call(json!({"op":"delete","id":row["id"],"rev":row["rev"]}))?;
    let trash = app.call(json!({"op":"list","deletedOnly":true}))?;
    assert_eq!(trash[0]["id"], row["id"]);
    assert!(trash[0].get("memo").is_none());
    Ok(())
}

#[test]
fn branch_credentials_are_typed_and_never_echoed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Service::new(dir.path().join("vault"));
    app.call(json!({"op":"create","password":uuid::Uuid::new_v4().to_string()}))?;
    let pass = uuid::Uuid::new_v4().to_string();
    let note =
        app.call(json!({"op":"save","kind":"note","password":pass,"data":{"body":"独立锁"}}))?;
    let rev = note["rev"].as_str().unwrap();
    let mut req = json!({"op":"getRevision","id":note["id"],"rev":rev,"passwords":{(rev):pass}});
    let item = app.call(req.clone())?;
    assert_eq!(item["body"], "独立锁");
    assert!(!item.to_string().contains(&pass));
    req["passwords"][rev] = json!([pass]);
    assert!(!format!("{:#}", app.call(req).unwrap_err()).contains(&pass));
    assert!(
        app.call(json!({"op":"getRevision","id":note["id"],"rev":rev}))
            .is_err()
    );
    Ok(())
}
