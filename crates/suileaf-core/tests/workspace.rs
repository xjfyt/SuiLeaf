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
    assert_eq!(tree["tables"], json!([]));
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

#[test]
fn ledger_is_available_to_note_components_without_a_sidebar_entry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Service::new(temp.path().join("vault"));
    app.call(json!({"op":"openLocal"}))?;
    assert_eq!(app.call(json!({"op":"sidebar"}))?["tables"], json!([]));
    let ledger = app.call(json!({"op":"tables"}))?[0].clone();
    assert_eq!(ledger["id"], "ledger");
    app.call(json!({"op":"save", "kind":"table", "id":"ledger", "data":ledger}))?;
    app.call(json!({"op":"save", "kind":"row", "data":{
        "tableId":"ledger", "date":"2032-02-29", "amount":"4.00",
        "currency":"CNY","direction":"expense","category":"合成示例"
    }}))?;
    let custom = app.call(json!({"op":"save", "kind":"table", "data":{
        "title":"收支流水", "columns":[{"id":"day","name":"日期","kind":"date"}]
    }}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    assert_eq!(tree["tables"].as_array().unwrap().len(), 1);
    assert_eq!(tree["tables"][0]["id"], custom["id"]);
    assert!(tree["tables"][0].get("columns").is_none());
    let totals = app.call(json!({"op":"query","tableId":"ledger"}))?;
    assert_eq!(totals["ledger"]["CNY"]["expense"], "4.00");
    Ok(())
}

#[test]
fn notebook_icons_validate_scope_identity_emoji_and_current_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Service::new(temp.path().join("vault"));
    let status = app.call(json!({"op":"openLocal"}))?;
    let book = app.call(json!({"op":"createNotebook","path":"日记"}))?;
    let edit = json!({
        "op":"setNotebookIcon", "vaultId":status["vaultId"],
        "path":"日记", "rev":book["rev"], "icon":"👩🏻‍🌾"
    });
    for (key, bad) in [
        ("icon", json!(false)),
        ("icon", json!("📚📕")),
        ("icon", json!("1f331")),
        ("icon", json!(" 图 ")),
        ("icon", json!("../icon.svg")),
        ("icon", json!("")),
        ("path", json!("新名")),
        ("rev", json!("")),
        ("rev", json!(null)),
        ("vaultId", json!("other")),
    ] {
        let mut invalid = edit.clone();
        invalid[key] = bad;
        assert!(app.call(invalid).is_err(), "{key}");
    }
    for key in ["icon", "rev"] {
        let mut invalid = edit.clone();
        invalid.as_object_mut().unwrap().remove(key);
        assert!(app.call(invalid).is_err());
    }
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], 1);
    let updated = app.call(edit.clone())?;
    assert_eq!(updated["id"], book["id"]);
    assert_ne!(updated["rev"], book["rev"]);
    assert_eq!(updated["icon"], edit["icon"]);
    assert!(app.call(edit.clone()).is_err());
    assert_eq!(app.call(json!({"op":"sidebar"}))?["notebooks"][0], updated);
    let renamed = app.call(json!({
        "op":"renameNotebook","path":"日记","rev":updated["rev"],"newPath":"日常"
    }))?;
    assert_eq!(renamed["icon"], edit["icon"]);
    app.call(json!({"op":"lock"}))?;
    assert!(app.call(edit).is_err());
    app.call(json!({"op":"openLocal"}))?;
    assert_eq!(app.call(json!({"op":"notebooks"}))?[0]["icon"], "👩🏻‍🌾");
    let restored = app.call(json!({
        "op":"setNotebookIcon","path":"日常","rev":renamed["rev"],"icon":null
    }))?;
    assert_eq!(restored["id"], book["id"]);
    assert!(restored.get("icon").is_none());
    let again = app.call(json!({
        "op":"setNotebookIcon","path":"日常","rev":restored["rev"],"icon":null
    }))?;
    assert_eq!(restored, again);
    Ok(())
}

#[test]
fn implicit_directories_can_be_pinned_without_touching_their_documents() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = Service::new(temp.path().join("vault"));
    app.call(json!({"op":"openLocal"}))?;
    let note = app.call(json!({
        "op":"save", "kind":"note","data":{"title":"样例","path":"作品/手工"}
    }))?;
    app.call(json!({
        "op":"save", "kind":"note", "password":Uuid::new_v4().to_string(),
        "data":{"title":"不可见", "path":"私人"}
    }))?;
    let edit = json!({"op":"setNotebookIcon","path":"作品","rev":null,"icon":"🎨"});
    for path in ["私", "私人", "作", "并不存在", "作品/.."] {
        let mut missing = edit.clone();
        missing["path"] = json!(path);
        assert!(app.call(missing).is_err());
    }
    let mut clear = edit.clone();
    clear["icon"] = json!(null);
    app.call(clear)?;
    assert_eq!(app.call(json!({"op":"notebooks"}))?, json!([]));
    let pinned = app.call(edit.clone())?;
    assert_eq!(pinned["path"], "作品");
    assert_eq!(pinned["icon"], "🎨");
    assert!(pinned["rev"].is_string());
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], 3);
    assert!(app.call(edit).is_err());
    let current = app.call(json!({"op":"get","id":note["id"]}))?;
    assert_eq!(current, note);
    Ok(())
}
