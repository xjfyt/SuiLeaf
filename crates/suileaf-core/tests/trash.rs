use anyhow::{Result, ensure};
use serde_json::json;
use suileaf_core::Service;

#[test]
fn trash_requires_the_same_vault_and_complete_confirmed_scope() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut app = Service::new(root.path().join("trash"));
    let status = app.call(json!({"op":"openLocal"}))?;
    let mut request = json!({"op":"trashPlan","kind":"notebook","path":"旅行","id":"","rev":""});
    let add = || json!({"op":"save","kind":"note","data":{"path":"旅行","title":"出发"}});
    let note = app.call(add())?;
    ensure!(app.call(request.clone()).is_err());
    request["vaultId"] = status["vaultId"].clone();
    let plan = app.call(request.clone())?;
    ensure!(plan["notes"] == 1);
    request["token"] = plan["token"].clone();
    request["op"] = json!("trashTree");
    app.call(add())?;
    ensure!(app.call(request.clone()).is_err());
    ensure!(app.call(json!({"op":"get","id":note["id"]}))? == note);
    request["op"] = json!("trashPlan");
    request["token"] = app.call(request.clone())?["token"].clone();
    request["op"] = json!("trashTree");
    request["vaultId"] = json!("another");
    ensure!(app.call(request.clone()).is_err());
    request["vaultId"] = status["vaultId"].clone();
    let moved = app.call(request)?;
    ensure!(moved["notes"] == 2);
    ensure!(app.call(json!({"op":"sidebar"}))?["notes"] == json!([]));
    let mut undo = json!({"op":"undoTrash","vaultId":"another","items":moved["undo"]});
    ensure!(app.call(undo.clone()).is_err());
    undo["vaultId"] = status["vaultId"].clone();
    app.call(undo.clone())?;
    ensure!(app.call(undo).is_err());
    ensure!(app.call(json!({"op":"get","id":note["id"]}))?["title"] == "出发");
    Ok(())
}
