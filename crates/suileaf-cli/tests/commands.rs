//! End-to-end tests use short-lived local vaults created only by the test
//! harness. Never read the desktop's settings or use an installed vault.
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use suileaf_core::Service;
use tempfile::tempdir;

const BIN: &str = env!("CARGO_BIN_EXE_suileaf-cli");
const LOCAL: &[&str] = &["--local"];
const READ: &[&str] = &["--local", "--content"];
const STDIN: &[&str] = &["--password-stdin"];

fn invoke(vault: &Path, flags: &[&str], input: &str, ok: bool) -> Value {
    let mut process = Command::new(BIN)
        .arg("--vault")
        .arg(vault)
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = process.wait_with_output().unwrap();
    assert!(out.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["ok"], out.status.success());
    assert_eq!(
        out.status.success(),
        ok,
        "unexpected CLI outcome {:?}",
        reply["error"]["code"]
    );
    if ok {
        reply["data"].clone()
    } else {
        assert!(reply["error"]["code"].is_string());
        assert!(reply["error"]["message"].is_string());
        assert!(reply.get("data").is_none());
        reply["error"].clone()
    }
}

fn call(dir: &Path, flags: &[&str], req: Value, ok: bool) -> Value {
    invoke(dir, flags, &req.to_string(), ok)
}

fn status() -> Value {
    json!({"version":1,"op":"status"})
}

#[test]
fn missing_or_implicit_vault_is_never_initialized() {
    let root = tempdir().unwrap();
    for option in ["--help", "--version"] {
        let out = Command::new(BIN)
            .arg(option)
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(out.status.success() && !out.stdout.is_empty());
    }
    let out = Command::new(BIN).current_dir(root.path()).output().unwrap();
    assert!(!out.status.success());
    let list = json!({"version":1,"op":"list","vaultId":"unselected"});
    for dir in [root.path().join("absent"), root.path().to_owned()] {
        call(&dir, &[], status(), false);
        call(&dir, LOCAL, list.clone(), false);
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[test]
fn locked_vault_needs_explicit_password_channel_and_current_id() {
    let root = tempdir().unwrap();
    let dir = root.path().join("vault");
    let secret = root.path().file_name().unwrap().to_str().unwrap().repeat(2);
    let mut service = Service::new(dir.clone());
    service
        .call(json!({"op":"create","password":secret}))
        .unwrap();
    let id = service.call(json!({"op":"status"})).unwrap()["vaultId"].clone();
    drop(service);
    assert_eq!(
        call(&dir, &[], status(), true),
        json!({"exists":true,"autoOpen":false,"hasPassword":true,"vaultId":id})
    );
    let list = json!({"version":1,"op":"list","vaultId":id});
    call(&dir, &[], list.clone(), false);
    call(&dir, LOCAL, list.clone(), false);
    call(&dir, STDIN, list.clone(), false);
    let wrong = invoke(&dir, STDIN, &format!("{secret}x\n{list}"), false);
    assert!(!wrong.to_string().contains(&secret));
    let stale = json!({"version":1,"op":"list","vaultId":"other"});
    invoke(&dir, STDIN, &format!("{secret}\n{stale}"), false);
    let page = invoke(&dir, STDIN, &format!("{secret}\r\n{list}"), true);
    assert_eq!(page["total"], 0);
    assert!(!page.to_string().contains(&secret));
    call(&dir, LOCAL, list, false);
    assert_eq!(call(&dir, &[], status(), true)["autoOpen"], false);
}

#[test]
fn deny_unlisted_dispatch_unknown_keys_duplicate_keys_and_mismatched_scopes() {
    let root = tempdir().unwrap();
    let dir = root.path().join("vault");
    let mut app = Service::new(dir.clone());
    let id = app.call(json!({"op":"openLocal"})).unwrap()["vaultId"].clone();
    let list = json!({"version":1,"op":"list","vaultId":id});
    // Another user of the same directory already owns the exclusive lease.
    assert_eq!(
        call(&dir, LOCAL, list.clone(), false)["code"],
        "accessDenied"
    );
    drop(app);
    for op in [
        "sync",
        "syncConfig",
        "unlock",
        "openLocal",
        "save",
        "get",
        "delete",
        "export",
        "backup",
        "import",
    ] {
        call(
            &dir,
            LOCAL,
            json!({"version":1,"op":op,"vaultId":id}),
            false,
        );
    }
    for extra in [
        json!({"password":"untrusted-input"}),
        json!({"version":2}),
        json!({"query":"untrusted-input"}),
        json!({"limit":0}),
        json!({"limit":101}),
        json!({"vaultId":"elsewhere"}),
    ] {
        let mut altered = list.clone();
        altered
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(
            !call(&dir, LOCAL, altered, false)
                .to_string()
                .contains("untrusted-input")
        );
    }
    call(
        &dir,
        &[],
        json!({"version":1,"op":"status","extra":1}),
        false,
    );
    call(&dir, &["--local", "--password-stdin"], list.clone(), false);
    call(&dir, &["--local", "--apply"], list.clone(), false);
    call(&dir, READ, list.clone(), false);
    invoke(&dir, LOCAL, &format!("{list}\n{list}"), false);
    invoke(
        &dir,
        LOCAL,
        &format!(r#"{{"version":1,"op":"list","op":"list","vaultId":{id}}}"#),
        false,
    );
    assert_eq!(call(&dir, LOCAL, list, true)["total"], 0);
}

#[test]
fn search_never_discloses_protected_or_implicit_body_data_and_edits_recheck_revision() {
    let root = tempdir().unwrap();
    let dir = root.path().join("vault");
    let mut app = Service::new(dir.clone());
    let id = app.call(json!({"op":"openLocal"})).unwrap()["vaultId"].clone();
    let create = |name: &str| {
        json!({"op":"save","kind":"note","id":name,"data":{
            "title":name,"body":"合成正文 MixedCase","path":"手帐","tags":["散步"],"sourcePath":"原始元数据"
        }})
    };
    let a = app.call(create("a")).unwrap();
    app.call(create("b")).unwrap();
    let hidden = app.call(create("private")).unwrap();
    let deleted = app.call(create("trash")).unwrap();
    app.call(json!({"op":"delete","id":"trash","rev":deleted["rev"]}))
        .unwrap();
    let key = root.path().file_name().unwrap().to_str().unwrap().repeat(2);
    let lock = app
        .call(json!({"op":"protect","id":"private","rev":hidden["rev"],"newPassword":key}))
        .unwrap();
    drop(app);
    let list = json!({"version":1,"op":"list","vaultId":id,"offset":1,"limit":1});
    let page = call(&dir, LOCAL, list, true);
    assert_eq!(page["total"], 2);
    assert_eq!(page["items"][0]["id"], "b");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    let search = json!({"version":1,"op":"search","vaultId":id,"query":"mixedCASE"});
    let page = call(&dir, LOCAL, search, true);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    for denied in ["MixedCase", "合成正文", "原始元数据", "private", "trash"] {
        assert!(!page.to_string().contains(denied));
    }
    let read = |note: &Value| json!({"version":1,"op":"read","vaultId":id,"id":note["id"],"rev":note["rev"]});
    call(&dir, LOCAL, read(&a), false);
    call(&dir, READ, read(&lock), false);
    let selected = call(&dir, READ, read(&a), true);
    assert_eq!(selected["body"], "合成正文 MixedCase");
    assert!(selected.get("sourcePath").is_none());
    let mut plan = json!({"version":1,"op":"organizePreview","vaultId":id,
        "changes":[{"id":"a","rev":a["rev"],"title":"新标题"}]});
    let preview = call(&dir, LOCAL, plan.clone(), true);
    plan["op"] = "organizeApply".into();
    plan["fingerprint"] = preview["fingerprint"].clone();
    call(&dir, LOCAL, plan.clone(), false);
    assert_eq!(
        call(&dir, &["--local", "--apply"], plan.clone(), true)["applied"],
        1
    );
    call(&dir, &["--local", "--apply"], plan, false);
    call(&dir, READ, read(&a), false);
}

#[test]
fn legacy_import_paths_cannot_disclose_a_protected_ancestor() {
    let root = tempdir().unwrap();
    let dir = root.path().join("vault");
    let mut vault = suileaf_store::Vault::open_local(&dir).unwrap().unwrap();
    let id = vault.vault_id().to_owned();
    let records = [
        json!({"id":"year","kind":"note","data":{"title":"隐藏标题","path":"园艺",
            "siyuanId":"a","notebook":{"name":"园艺"}}}),
        json!({"id":"month","kind":"note","data":{"title":"花卉","path":"园艺/隐藏标题",
            "siyuanId":"b","parentId":"year","notebook":{"name":"园艺"}}}),
    ];
    vault.import_new(records.into_iter().map(Ok)).unwrap();
    let key = root.path().file_name().unwrap().to_str().unwrap().repeat(2);
    let parent = vault.metadata("year").unwrap();
    let month = vault.metadata("month").unwrap();
    // Finish the fixture under the original exclusive lease. Reopening it here
    // races process creation by other CLI tests while descriptors are inherited.
    vault
        .protect("year", parent["rev"].as_str().unwrap(), None, Some(&key))
        .unwrap();
    drop(vault);
    let search = json!({"version":1,"op":"search","vaultId":id,"query":"隐藏标题"});
    assert_eq!(call(&dir, LOCAL, search, true)["total"], 0);
    let list = json!({"version":1,"op":"list","vaultId":id});
    let items = call(&dir, LOCAL, list, true);
    assert_eq!(items["total"], 1);
    assert_eq!(items["items"][0]["path"], "园艺");
    let request = json!({"version":1,"op":"read","vaultId":id,"id":"month","rev":month["rev"]});
    let data = call(&dir, READ, request, true);
    assert_eq!(data["path"], "园艺");
    assert!(!data.to_string().contains("隐藏标题"));
}

#[test]
fn revoked_device_grant_cannot_reopen_or_recreate_the_vault() {
    let root = tempdir().unwrap();
    let dir = root.path().join("vault");
    let mut app = Service::new(dir.clone());
    let opened = app.call(json!({"op":"openLocal"})).unwrap();
    let id = opened["vaultId"].as_str().unwrap();
    let key = root.path().file_name().unwrap().to_str().unwrap().repeat(2);
    app.call(json!({"op":"setPassword","newPassword":key}))
        .unwrap();
    app.call(json!({"op":"allowLocal","password":key})).unwrap();
    drop(app);
    let list = json!({"version":1,"op":"list","vaultId":id});
    call(&dir, LOCAL, list.clone(), true);
    let mut app = Service::new(dir.clone());
    app.open_existing(id, None).unwrap();
    app.call(json!({"op":"requirePassword","password":key}))
        .unwrap();
    drop(app);
    call(&dir, LOCAL, list.clone(), false);
    let hints = call(&dir, &[], status(), true);
    assert_eq!(hints["vaultId"], id);
    assert_eq!(hints["autoOpen"], false);
    invoke(&dir, STDIN, &format!("{key}\n{list}"), true);
}
