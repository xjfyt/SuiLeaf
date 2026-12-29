//! Host requests bind the identities seen in a single sidebar snapshot.
use anyhow::{Context, Result};
use serde_json::{Value, json};
use suileaf_core::Service;

fn item(v: &Value) -> Value {
    json!({"kind":v["kind"],"id":v["id"],"rev":v["rev"],"path":v["path"].as_str().unwrap_or_default()})
}

fn rows(view: &Value) -> Vec<String> {
    let mut notes: Vec<_> = view["notes"].as_array().unwrap().iter().collect();
    notes.sort_by_key(|v| v["treeOrder"].as_u64());
    notes
        .into_iter()
        .map(|v| v["title"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn local_reorder_is_reversible_and_does_not_rewrite_documents() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Service::new(dir.path().join("order"));
    let status = app.call(json!({"op":"openLocal"}))?;
    let create = |day| {
        json!({"op":"save","kind":"note","data":{"path":"日记",
        "title":format!("{day}日"),"date":format!("2032-11-{day:02}")}})
    };
    let a = app.call(create(2))?;
    let b = app.call(create(10))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    let mobile = app.call(json!({"op":"overview","includeBooks":true}))?;
    assert_eq!(mobile["treeToken"], tree["treeToken"]);
    assert_eq!(rows(&tree), ["2日", "10日"]);
    let pending = app.call(json!({"op":"status"}))?["pending"].clone();
    let mut request = json!({"op":"moveTree","vaultId":status["vaultId"],"treeToken":tree["treeToken"],
        "source":item(&b),"position":"before","target":item(&a)});
    assert_eq!(app.call(request.clone())?["updated"], 0);
    assert!(app.call(request.clone()).is_err());
    app.call(json!({"op":"lock"}))?;
    app.call(json!({"op":"openLocal"}))?;
    let manual = app.call(json!({"op":"overview","includeBooks":true}))?;
    assert_eq!(rows(&manual), ["10日", "2日"]);
    assert_eq!(app.call(json!({"op":"get","id":b["id"]}))?, b);
    assert_eq!(app.call(json!({"op":"status"}))?["pending"], pending);
    app.call(create(1))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    assert_eq!(rows(&tree), ["1日", "10日", "2日"]);
    request["treeToken"] = tree["treeToken"].clone();
    request["position"] = json!("reset");
    app.call(request)?;
    assert_eq!(
        rows(&app.call(json!({"op":"sidebar"}))?),
        ["1日", "2日", "10日"]
    );
    Ok(())
}

#[test]
fn moving_across_books_checks_the_rendered_destination_and_retains_descendants() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Service::new(dir.path().join("move"));
    let status = app.call(json!({"op":"openLocal"}))?;
    let a = app.call(json!({"op":"createNotebook","path":"A"}))?;
    let b = app.call(json!({"op":"createNotebook","path":"B"}))?;
    let page = app.call(json!({"op":"save","kind":"note","data":{"title":"树","path":"A"}}))?;
    let leaf = app.call(json!({"op":"save","kind":"note","parentRev":page["rev"],"data":{"title":"枝","parentId":page["id"]}}))?;
    let dest = app.call(json!({"op":"save","kind":"note","data":{"title":"林","path":"B"}}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    let mut request = json!({"op":"moveTree","vaultId":status["vaultId"],"treeToken":tree["treeToken"],"position":"after",
        "source":item(&a),"target":item(&b)});
    app.call(request.clone())?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    assert_eq!(tree["bookOrder"], json!(["B", "A"]));
    request["treeToken"] = tree["treeToken"].clone();
    request["position"] = json!("inside");
    request["source"] = item(&page);
    request["target"] = item(&leaf);
    assert!(app.call(request.clone()).is_err());
    request["target"] = item(&dest);
    request["target"]["rev"] = json!("old");
    assert!(app.call(request.clone()).is_err());
    request["target"] = item(&dest);
    request["vaultId"] = json!("stale");
    assert!(app.call(request.clone()).is_err());
    request["vaultId"] = status["vaultId"].clone();
    assert_eq!(app.call(request.clone())?["updated"], 2);
    let moved = app.call(json!({"op":"get","id":page["id"]}))?;
    assert_eq!(moved["parentId"], dest["id"]);
    let child = app.call(json!({"op":"get","id":leaf["id"]}))?;
    assert_eq!(child["parentId"], page["id"]);
    assert_eq!(child["path"], "B");
    let tree = app.call(json!({"op":"sidebar"}))?;
    request["treeToken"] = tree.get("treeToken").context("missing token")?.clone();
    request["source"] = item(&moved);
    request["target"] = json!({"kind":"root"});
    app.call(request)?;
    let moved = app.call(json!({"op":"get","id":page["id"]}))?;
    assert!(moved["parentId"].is_null() || moved["parentId"] == "");
    assert_eq!(moved["path"], "");
    Ok(())
}

#[test]
fn renaming_or_moving_the_owner_keeps_its_internal_order() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = Service::new(dir.path().join("book-order"));
    let status = app.call(json!({"op":"openLocal"}))?;
    let book = app.call(json!({"op":"createNotebook","path":"A"}))?;
    let first = app.call(json!({"op":"save","kind":"note","data":{"title":"01","path":"A"}}))?;
    let second = app.call(json!({"op":"save","kind":"note","data":{"title":"02","path":"A"}}))?;
    let tree = app.call(json!({"op":"sidebar"}))?;
    app.call(
        json!({"op":"moveTree","treeToken":tree["treeToken"],"vaultId":status["vaultId"],
        "position":"before","source":item(&second),"target":item(&first)}),
    )?;
    app.call(json!({"op":"renameNotebook","path":"A","newPath":"B/A","rev":book["rev"]}))?;
    let changed = app.call(json!({"op":"sidebar"}))?;
    assert_eq!(rows(&changed), ["02", "01"]);
    assert_eq!(changed["bookOrder"], json!(["B", "B/A"]));
    Ok(())
}
