//! 仅在合成库验证侧栏折叠与可见范围。
use anyhow::{Context, Result};
use serde_json::{Value, json};
use suileaf_core::Service;
use uuid::Uuid;

fn sidebar(app: &mut Service) -> Result<Value> {
    app.call(json!({"op":"sidebar","includeExpansion":true}))
}

fn toggle(scope: &Value, key: &str, expanded: bool) -> Value {
    json!({"op":"setTreeExpanded","vaultId":scope["vaultId"],"key":key,"expanded":expanded})
}

fn branch(app: &mut Service, path: &str) -> Result<(Value, Value)> {
    let parent =
        app.call(json!({"op":"save","kind":"note","data":{"path":path,"title":"2030年"}}))?;
    let child = app.call(json!({"op":"save","kind":"note","parentRev":parent["rev"],
        "data":{"title":"1月","parentId":parent["id"]}}))?;
    Ok((parent, child))
}

#[test]
fn local_expansion_tracks_ids_across_restarts_and_renames_without_writing_notes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("test");
    let mut app = Service::new(dir.clone());
    let scope = app.call(json!({"op":"openLocal"}))?;
    let book = app.call(json!({"op":"createNotebook","path":"日志"}))?;
    let (parent, _) = branch(&mut app, "日志")?;
    let pending = app.call(json!({"op":"status"}))?["pending"].clone();
    let tree = sidebar(&mut app)?;
    assert_eq!(tree["expansion"], json!({}));
    let book_key = format!("book:{}", book["id"].as_str().context("missing book id")?);
    let note_key = format!("note:{}", parent["id"].as_str().context("missing note id")?);
    for (key, state) in [
        ("notebooks", false),
        ("favorites", true),
        ("recent", true),
        (book_key.as_str(), false),
        (note_key.as_str(), true),
        ("recent", false),
    ] {
        app.call(toggle(&scope, key, state))?;
    }
    let expected = json!({"notebooks":false, "favorites":true, "recent":false,
        (book_key):false, (note_key):true});
    let saved = sidebar(&mut app)?;
    assert_eq!(saved["expansion"], expected);
    assert_eq!(saved["treeToken"], tree["treeToken"]);
    assert_eq!(app.call(json!({"op":"get","id":parent["id"]}))?, parent);
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], pending);
    for query in [
        json!({"op":"sidebar"}),
        json!({"op":"overview","includeBooks":true,"includeExpansion":true}),
    ] {
        assert!(app.call(query)?.get("expansion").is_none());
    }
    app.call(json!({"op":"renameNotebook","path":"日志","newPath":"随笔","rev":book["rev"]}))?;
    app.call(json!({"op":"lock"}))?;
    assert!(app.call(toggle(&scope, "notebooks", true)).is_err());
    drop(app);
    let mut reopened = Service::new(dir);
    reopened.call(json!({"op":"openLocal"}))?;
    assert_eq!(sidebar(&mut reopened)?["expansion"], expected);
    Ok(())
}

#[test]
fn hidden_parent_and_implicit_folders_cannot_leak_or_receive_stale_clicks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Service::new(root.path().join("test"));
    let scope = app.call(json!({"op":"openLocal"}))?;
    let (parent, child) = branch(&mut app, "记录/临时")?;
    let key = format!(
        "note:{}",
        parent["id"].as_str().context("missing parent id")?
    );
    let leaf = format!("note:{}", child["id"].as_str().context("missing child id")?);
    let mut malformed = toggle(&scope, "recent", true);
    malformed["expanded"] = json!("yes");
    for req in [
        toggle(&json!({"vaultId":"stale"}), "notebooks", true),
        malformed,
        toggle(&scope, &leaf, true),
        toggle(&scope, "path:不存在", false),
        toggle(&scope, "book:unknown", true),
    ] {
        assert!(app.call(req).is_err());
    }
    app.call(toggle(&scope, &key, true))?;
    app.call(toggle(&scope, "path:记录/临时", false))?;
    assert_eq!(
        sidebar(&mut app)?["expansion"],
        json!({(key.clone()):true,"path:记录/临时":false})
    );
    for note in [parent, child] {
        app.call(json!({"op":"protect","id":note["id"],"rev":note["rev"],"newPassword":Uuid::new_v4().to_string()}))?;
    }
    for hidden in [key.as_str(), "path:记录/临时", "path:记录"] {
        assert!(app.call(toggle(&scope, hidden, true)).is_err());
    }
    let view = sidebar(&mut app)?;
    assert_eq!(view["expansion"], json!({}));
    assert!(!view.to_string().contains("临时"));
    Ok(())
}
