use anyhow::Result;
use serde_json::json;
use suileaf_core::Service;
use uuid::Uuid;

#[test]
fn themes_are_local_and_stay_available_without_a_vault() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("vault");
    let mut app = Service::new(dir.clone());
    let defaults = json!({"mode":"system","accent":"blue"});
    assert_eq!(app.call(json!({"op":"appearance"}))?, defaults);
    assert!(!dir.exists());
    let token = Uuid::new_v4().to_string();
    let chosen = json!({"mode":"abyss","accent":"violet"});
    assert_eq!(
        app.call(json!({"op":"setAppearance","mode":"abyss","accent":"violet","password":token}))?,
        chosen
    );
    assert!(
        app.call(json!({"op":"setAppearance","mode":token,"accent":"blue"}))
            .is_err()
    );
    let file = root.path().join("vault.appearance.json");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file)?)?,
        chosen
    );
    drop(app);
    let mut next = Service::new(dir.clone());
    assert_eq!(next.call(json!({"op":"appearance"}))?, chosen);
    assert!(!dir.exists());
    std::fs::write(file, b"{")?;
    assert_eq!(next.call(json!({"op":"appearance"}))?, defaults);
    next.call(json!({"op":"create","password":token}))?;
    next.call(json!({"op":"setAppearance","mode":"light","accent":"rose"}))?;
    let state = next.call(json!({"op":"status"}))?;
    assert_eq!(state["pending"], 0);
    next.call(json!({"op":"lock"}))?;
    assert_eq!(next.call(json!({"op":"appearance"}))?["accent"], "rose");
    Ok(())
}

#[test]
fn tree_retains_empty_notebooks_without_exposing_private_data() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Service::new(temp.path().join("vault"));
    let password = Uuid::new_v4().to_string();
    assert!(app.call(json!({"op":"sidebar"})).is_err());
    app.call(json!({"op":"create","password":password}))?;
    let notebook = app.call(json!({"op":"createNotebook","path":"春日"}))?;
    assert!(
        app.call(json!({"op":"createNotebook","path":"春日"}))
            .is_err()
    );
    assert_eq!(app.call(json!({"op":"notebooks"}))?[0]["path"], "春日");
    app.call(json!({"op":"save","kind":"note","data":{"date":"2030-03-01","title":"2030-03-01","path":"春日/三月","body":"\n## 湖边散步\n\n不要作为摘要","favorite":true,"tags":["周末"]}}))?;
    app.call(json!({"op":"save","kind":"note","password":password,"data":{"path":"私密目录","title":"私密标题","body":"私密正文"}}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    let text = tree.to_string();
    assert!(!text.contains("私密") && !text.contains("不要作为摘要") && !text.contains("\"body\""));
    assert_eq!(tree["notes"][0]["firstLine"], "湖边散步");
    assert_eq!(tree["notes"][0]["favorite"], true);
    assert_eq!(tree["notes"][0]["tags"][0], "周末");
    assert_eq!(tree["notes"][1]["locked"], true);
    assert_eq!(tree["tables"][0]["id"], "ledger");
    assert!(tree["tables"][0].get("columns").is_none());
    let renamed = app.call(
        json!({"op":"renameNotebook","path":"春日","newPath":"四季","rev":notebook["rev"]}),
    )?;
    assert_eq!(renamed["path"], "四季");
    assert!(
        app.call(
            json!({"op":"renameNotebook","path":"四季","newPath":"春天","rev":notebook["rev"]})
        )
        .is_err()
    );
    assert_eq!(
        app.call(json!({"op":"sidebar"}))?["notes"][0]["path"],
        "四季/三月"
    );
    app.call(json!({"op":"lock"}))?;
    app.call(json!({"op":"unlock","password":password}))?;
    assert_eq!(
        app.call(json!({"op":"sidebar"}))?["notebooks"][0]["path"],
        "四季"
    );
    Ok(())
}
