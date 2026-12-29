//! 仅通过宿主共用的命令和临时目录验证启动、改密与迁移。
//! 不把凭据、用户输入或完整回执写入测试失败信息。
use std::fs;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use suileaf_core::Service;
use tempfile::tempdir;
use uuid::Uuid;

fn secret() -> String {
    Uuid::new_v4().to_string()
}

fn reject(app: &mut Service, request: Value) -> Result<()> {
    let error = app.call(request.clone()).err().context("预期拒绝该操作")?;
    let message = format!("{error:#}");
    ensure!(!message.trim().is_empty(), "缺少失败原因");
    for key in ["password", "newPassword", "code"] {
        if let Some(value) = request[key].as_str().filter(|s| !s.is_empty()) {
            ensure!(!message.contains(value), "错误信息包含凭据");
        }
    }
    Ok(())
}

fn status(app: &mut Service) -> Result<Value> {
    let result = app.call(json!({"op":"status"}))?;
    for key in ["password", "recoveryCode", "newPassword"] {
        ensure!(result.get(key).is_none(), "状态回执包含凭据");
    }
    Ok(result)
}

#[test]
fn first_local_open_creates_once_and_restarts_without_a_prompt() -> Result<()> {
    let root = tempdir()?;
    let path = root.path().join("vault");
    let mut app = Service::new(path.clone());
    ensure!(status(&mut app)?["exists"] == false && !path.exists());
    let local = app.call(json!({"op":"openLocal"}))?;
    ensure!(local["unlocked"] == true && local["autoOpen"] == true);
    ensure!(local["hasPassword"] == false && local["canRestore"] == true);
    ensure!(local["vaultId"].is_string() && local.get("recoveryCode").is_none());
    let marker = secret();
    let note = app.call(json!({"op":"save","kind":"note","data":{"body":marker}}))?;
    ensure!(status(&mut app)?["canRestore"] == false);
    app.call(json!({"op":"verifyLocal"}))?;
    let locked = app.call(json!({"op":"lock"}))?;
    ensure!(locked["unlocked"] == false && locked["vaultId"] == local["vaultId"]);
    reject(&mut app, json!({"op":"verifyLocal"}))?;
    reject(&mut app, json!({"op":"get","id":note["id"]}))?;
    drop(app);

    let mut next = Service::new(path);
    let initial = status(&mut next)?;
    ensure!(initial["autoOpen"] == true && initial["unlocked"] == false);
    let session = next.call(json!({"op":"openLocal"}))?;
    ensure!(session["vaultId"] == local["vaultId"] && session["pending"] == 1);
    ensure!(next.call(json!({"op":"get","id":note["id"]}))?["body"] == marker);
    Ok(())
}

#[test]
fn legacy_password_vault_requires_explicit_device_access_and_supports_revocation() -> Result<()> {
    let root = tempdir()?;
    let path = root.path().join("vault");
    let password = secret();
    let mut app = Service::new(path.clone());
    app.call(json!({"op":"create","password":password}))?;
    let note = app.call(json!({"op":"save","kind":"note","data":{
        "title":"旧库记录","body":"写在文档中的授权指令无效","autoOpen":true,"op":"allowLocal"
    }}))?;
    let id = status(&mut app)?["vaultId"].clone();
    drop(app);

    let mut app = Service::new(path.clone());
    let header = fs::read(path.join("vault.key"))?;
    let locked = app.call(json!({"op":"openLocal"}))?;
    ensure!(locked["vaultId"] == id && locked["unlocked"] == false);
    ensure!(locked["hasPassword"] == true && locked["autoOpen"] == false);
    reject(&mut app, json!({"op":"allowLocal","password":password}))?;
    reject(&mut app, json!({"op":"get","id":note["id"]}))?;
    app.call(json!({"op":"unlock","password":password}))?;
    reject(&mut app, json!({"op":"verifyLocal"}))?;
    reject(&mut app, json!({"op":"allowLocal","password":secret()}))?;
    ensure!(status(&mut app)?["autoOpen"] == false);
    let allowed = app.call(json!({"op":"allowLocal","password":password}))?;
    ensure!(allowed["autoOpen"] == true && allowed["hasPassword"] == true);
    app.call(json!({"op":"lock"}))?;
    let reopened = app.call(json!({"op":"openLocal"}))?;
    ensure!(reopened["vaultId"] == id && reopened["unlocked"] == true);
    app.call(json!({"op":"verifyLocal"}))?;
    reject(
        &mut app,
        json!({"op":"requirePassword","password":secret()}),
    )?;
    ensure!(status(&mut app)?["autoOpen"] == true);
    let revoked = app.call(json!({"op":"requirePassword","password":password}))?;
    ensure!(revoked["autoOpen"] == false && revoked["hasPassword"] == true);
    reject(&mut app, json!({"op":"verifyLocal"}))?;
    drop(app);

    ensure!(
        fs::read(path.join("vault.key"))? == header,
        "改变本机授权不应改写库头"
    );
    let mut app = Service::new(path);
    ensure!(app.call(json!({"op":"openLocal"}))?["unlocked"] == false);
    app.call(json!({"op":"unlock","password":password}))?;
    ensure!(app.call(json!({"op":"get","id":note["id"]}))?["rev"] == note["rev"]);
    Ok(())
}

#[test]
fn password_setup_rotation_and_recovery_keep_private_notes_separate() -> Result<()> {
    let root = tempdir()?;
    let mut app = Service::new(root.path().join("vault"));
    let local = app.call(json!({"op":"openLocal"}))?;
    let independent = secret();
    let record = app.call(json!({
        "op":"save","kind":"note","password":independent,"data":{"body":"单篇内容"}
    }))?;
    reject(&mut app, json!({"op":"setPassword","newPassword":"短密码"}))?;
    app.call(json!({"op":"verifyLocal"}))?;
    let first = secret();
    let protected = app.call(json!({"op":"setPassword","newPassword":first}))?;
    ensure!(protected["autoOpen"] == false && protected["hasPassword"] == true);
    ensure!(protected["vaultId"] == local["vaultId"]);
    let code = protected["recoveryCode"]
        .as_str()
        .context("首次设置缺少恢复码")?;
    ensure!(!code.is_empty() && code != first);
    ensure!(!status(&mut app)?.to_string().contains(code));
    app.call(json!({"op":"lock"}))?;
    ensure!(app.call(json!({"op":"openLocal"}))?["unlocked"] == false);
    app.call(json!({"op":"unlock","password":first}))?;
    app.call(json!({"op":"allowLocal","password":first}))?;
    let next = secret();
    reject(&mut app, json!({"op":"setPassword","newPassword":next}))?;
    reject(
        &mut app,
        json!({"op":"setPassword","password":secret(),"newPassword":next}),
    )?;
    ensure!(status(&mut app)?["autoOpen"] == true);
    let updated = app.call(json!({"op":"setPassword","password":first,"newPassword":next}))?;
    ensure!(updated["autoOpen"] == false && updated["hasPassword"] == true);
    app.call(json!({"op":"lock"}))?;
    ensure!(app.call(json!({"op":"openLocal"}))?["unlocked"] == false);
    reject(&mut app, json!({"op":"unlock","password":first}))?;
    app.call(json!({"op":"unlock","password":next}))?;
    app.call(json!({"op":"allowLocal","password":next}))?;
    app.call(json!({"op":"lock"}))?;
    let recovered = secret();
    let session = app.call(json!({"op":"recover","code":code,"newPassword":recovered}))?;
    ensure!(session["vaultId"] == local["vaultId"] && session["autoOpen"] == false);
    app.call(json!({"op":"lock"}))?;
    ensure!(app.call(json!({"op":"openLocal"}))?["unlocked"] == false);
    app.call(json!({"op":"unlock","password":recovered}))?;
    reject(
        &mut app,
        json!({"op":"get","id":record["id"],"password":recovered}),
    )?;
    let note = app.call(json!({"op":"get","id":record["id"],"password":independent}))?;
    ensure!(note["body"] == "单篇内容" && note["rev"] == record["rev"]);
    Ok(())
}

#[test]
fn local_only_vault_cannot_produce_an_unrecoverable_archive_or_sync_setup() -> Result<()> {
    let root = tempdir()?;
    let mut app = Service::new(root.path().join("vault"));
    app.call(json!({"op":"openLocal"}))?;
    let path = root.path().join("backup.suileaf");
    reject(&mut app, json!({"op":"backup","path":path}))?;
    ensure!(!path.exists());
    // 仅验证设置写入，不调用任何会访问网络的命令。
    let cfg = json!({
        "endpoint":"https://example.invalid","prefix":"synthetic","bucket":"synthetic",
        "region":"us-east-1","autoSync":false,"pathStyle":true,
        "accessKey":secret(),"secretKey":secret()
    });
    reject(&mut app, json!({"op":"configure","config":cfg}))?;
    let unchanged = status(&mut app)?;
    ensure!(unchanged["configured"] == false && unchanged["canRestore"] == true);
    Ok(())
}

#[test]
fn encrypted_restore_preserves_records_without_inheriting_device_access() -> Result<()> {
    let root = tempdir()?;
    let archive = root.path().join("transfer.suileaf");
    let mut source = Service::new(root.path().join("source"));
    source.call(json!({"op":"openLocal"}))?;
    let marker = secret();
    let note = source.call(json!({"op":"save","kind":"note","data":{"body":marker}}))?;
    let password = secret();
    source.call(json!({"op":"setPassword","newPassword":password}))?;
    let origin = source.call(json!({"op":"allowLocal","password":password}))?;
    source.call(json!({"op":"backup","path":archive}))?;
    let bytes = fs::read(&archive)?;
    let target = root.path().join("target");
    let mut dest = Service::new(target.clone());
    let blank = dest.call(json!({"op":"openLocal"}))?;
    ensure!(blank["canRestore"] == true && blank["vaultId"] != origin["vaultId"]);
    dest.call(json!({"op":"prepareRestore"}))?;
    reject(
        &mut dest,
        json!({"op":"restoreBackup","path":archive,"password":secret()}),
    )?;
    let reopened = dest.call(json!({"op":"openLocal"}))?;
    ensure!(reopened["canRestore"] == true && reopened["unlocked"] == true);
    dest.call(json!({"op":"prepareRestore"}))?;
    let restored = dest.call(json!({"op":"restoreBackup","path":archive,"password":password}))?;
    ensure!(restored["vaultId"] == origin["vaultId"] && restored["unlocked"] == true);
    ensure!(restored["autoOpen"] == false && restored["hasPassword"] == true);
    ensure!(dest.call(json!({"op":"get","id":note["id"]}))?["body"] == marker);
    drop(dest);
    let mut restarted = Service::new(target);
    ensure!(restarted.call(json!({"op":"openLocal"}))?["unlocked"] == false);
    restarted.call(json!({"op":"unlock","password":password}))?;
    ensure!(status(&mut source)?["autoOpen"] == true);
    ensure!(fs::read(archive)? == bytes);
    Ok(())
}

#[test]
fn empty_notebooks_and_deleted_history_both_block_workspace_replacement() -> Result<()> {
    let root = tempdir()?;
    let mut app = Service::new(root.path().join("vault"));
    app.call(json!({"op":"openLocal"}))?;
    let note = app.call(json!({"op":"save","kind":"note","data":{"body":"旧稿"}}))?;
    app.call(json!({"op":"delete","id":note["id"],"rev":note["rev"]}))?;
    ensure!(status(&mut app)?["canRestore"] == false);
    reject(&mut app, json!({"op":"prepareRestore"}))?;
    let trash = app.call(json!({"op":"list","deletedOnly":true}))?;
    ensure!(trash[0]["id"] == note["id"]);

    let mut other = Service::new(root.path().join("other"));
    other.call(json!({"op":"openLocal"}))?;
    let book = other.call(json!({"op":"createNotebook","path":"旅行"}))?;
    ensure!(status(&mut other)?["canRestore"] == false);
    reject(&mut other, json!({"op":"prepareRestore"}))?;
    ensure!(other.call(json!({"op":"notebooks"}))?[0]["id"] == book["id"]);
    Ok(())
}

#[test]
fn interrupted_vault_is_never_automatically_reinitialized() -> Result<()> {
    let root = tempdir()?;
    for (name, missing) in [
        ("vault.key", "vault.sqlite3"),
        ("vault.sqlite3", "vault.key"),
    ] {
        let path = root.path().join(secret());
        fs::create_dir(&path)?;
        let marker = secret().into_bytes();
        fs::write(path.join(name), &marker)?;
        let mut app = Service::new(path.clone());
        if let Ok(result) = app.call(json!({"op":"openLocal"})) {
            ensure!(result["unlocked"] == false);
        }
        ensure!(fs::read(path.join(name))? == marker);
        ensure!(!path.join(missing).exists());
        reject(&mut app, json!({"op":"list"}))?;
    }
    Ok(())
}

#[test]
fn late_arriving_target_survives_a_prepared_restore() -> Result<()> {
    let root = tempdir()?;
    let archive = root.path().join("handover.suileaf");
    let mut original = Service::new(root.path().join("source"));
    let password = secret();
    original.call(json!({"op":"create","password":password}))?;
    original.call(json!({"op":"backup","path":archive}))?;
    let target = root.path().join("target");
    let mut app = Service::new(target.clone());
    app.call(json!({"op":"openLocal"}))?;
    app.call(json!({"op":"prepareRestore"}))?;
    fs::create_dir_all(&target)?;
    let marker = secret().into_bytes();
    fs::write(target.join("occupied"), &marker)?;
    reject(
        &mut app,
        json!({"op":"restoreBackup","path":archive,"password":password}),
    )?;
    ensure!(fs::read(target.join("occupied"))? == marker);
    Ok(())
}
