//! 合成配置仅写入独立临时库。通过内存回执验证自动调度，始终不连接 S3。
use super::*;
use crate::Service;
use tempfile::tempdir;

fn token() -> String {
    Uuid::new_v4().to_string()
}

fn profile() -> Value {
    json!({
        "endpoint":"https://storage.example.invalid", "region":"us-east-1",
        "bucket":"samples", "prefix":"tests", "pathStyle":true,
        "accessKey":token(), "secretKey":token(), "autoSync":false,
    })
}

fn toggle(status: &Value, enabled: bool) -> Value {
    json!({
        "op":"setAutoSync", "vaultId":status["vaultId"],
        "syncRevision":status["syncRevision"], "autoSync":enabled,
    })
}

#[test]
fn toggle_requires_explicit_scope_and_preserves_credentials_and_receipt() -> Result<()> {
    let root = tempdir()?;
    let mut service = Service::new(root.path().join("vault"));
    let local = service.call(json!({"op":"openLocal"}))?;
    ensure!(service.call(toggle(&local, true)).is_err());
    let password = token();
    let empty = service.call(json!({"op":"setPassword","newPassword":password}))?;
    ensure!(service.call(toggle(&empty, true)).is_err());
    let saved = Profile(profile());
    let before = service.call(json!({"op":"configure","config":saved.0}))?;
    ensure!(before["configured"] == true && before["autoSync"] == false);
    let stamp = json!("2026-05-03T12:00:00Z");
    service
        .vault
        .as_mut()
        .unwrap()
        .set_local("lastSync", &stamp)?;
    for (key, bad) in [
        ("vaultId", json!(token())),
        ("syncRevision", json!(token())),
        ("autoSync", json!("true")),
        ("secretKey", json!(token())),
        ("endpoint", json!("https://different.invalid")),
    ] {
        let mut invalid = toggle(&before, true);
        invalid[key] = bad;
        ensure!(service.call(invalid).is_err());
    }
    let enabled = service.call(toggle(&before, true))?;
    ensure!(enabled["autoSync"] == true && enabled["syncing"] == false);
    ensure!(enabled["syncRevision"] != before["syncRevision"]);
    ensure!(enabled["lastSync"] == stamp);
    ensure!(service.call(toggle(&before, false)).is_err());
    let visible = service.call(json!({"op":"syncConfig"}))?;
    let stored = Profile::read(service.vault.as_ref().unwrap())?;
    for key in TARGET.into_iter().chain(CREDENTIALS) {
        ensure!(stored.0[key] == saved.0[key], "切换改变了连接配置");
    }
    for key in CREDENTIALS {
        let needle = saved.0[key].as_str().unwrap();
        ensure!(!visible.to_string().contains(needle));
        ensure!(!enabled.to_string().contains(needle));
    }
    let locked = service.call(json!({"op":"lock"}))?;
    ensure!(locked["syncRevision"].is_null() && service.call(toggle(&enabled, false)).is_err());
    let reopened = service.call(json!({"op":"unlock","password":password}))?;
    ensure!(reopened["autoSync"] == true && reopened["syncRevision"] == enabled["syncRevision"]);
    let disabled = service.call(toggle(&reopened, false))?;
    ensure!(disabled["autoSync"] == false && disabled["lastSync"] == stamp);
    Ok(())
}

#[test]
fn prior_revision_cannot_authorize_a_replaced_account_or_clear_it() -> Result<()> {
    let root = tempdir()?;
    let mut app = Service::new(root.path().join("vault"));
    app.call(json!({"op":"create", "password":token()}))?;
    // 模拟升级前没有配置修订标识的库。
    app.vault.as_mut().unwrap().set_local(PROFILE, &profile())?;
    let old = app.call(json!({"op":"status"}))?;
    ensure!(old["syncRevision"] == "legacy");
    let first = app.call(toggle(&old, true))?;
    ensure!(first["syncRevision"] != "legacy");
    let new = app.call(json!({"op":"configure","config":profile()}))?;
    ensure!(app.call(toggle(&first, true)).is_err());
    for op in ["configure", "clearSync"] {
        let request = json!({"op":op, "config":profile(), "vaultId":first["vaultId"],
            "syncRevision":first["syncRevision"]});
        ensure!(app.call(request).is_err());
    }
    let current = app.call(json!({"op":"status"}))?;
    ensure!(current["syncRevision"] == new["syncRevision"] && current["autoSync"] == false);
    Ok(())
}

fn finish(worker: &mut Worker, vault: &mut Vault) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(5);
    while worker.busy() {
        ensure!(Instant::now() < limit, "临时任务未结束");
        std::thread::yield_now();
        worker.collect(Some(vault));
    }
    Ok(())
}

#[test]
fn scheduler_only_runs_enabled_profiles_and_retries_after_delay() -> Result<()> {
    let root = tempdir()?;
    let (mut vault, _) = Vault::create(&root.path().join("vault"), &token())?;
    let mut worker = Worker::default();
    let disabled = profile();
    configure(&mut vault, Some(&disabled))?;
    let unexpected = |_: &mut Vault, _: &Value, _: &AtomicBool| -> Result<Value> {
        anyhow::bail!("未授权自动调用")
    };
    worker.begin_with(&vault, false, unexpected)?;
    ensure!(!worker.busy());
    let mut details = settings(&vault)?;
    details["vaultId"] = json!(vault.vault_id());
    set_auto_sync(&mut vault, &toggle(&details, true))?;
    worker.begin_with(&vault, false, |_, config, _| {
        ensure!(config["autoSync"] == true && config["secretKey"].is_string());
        Ok(json!({}))
    })?;
    ensure!(worker.busy());
    finish(&mut worker, &mut vault)?;
    let stamp = vault.get_local("lastSync")?;
    ensure!(worker.error().is_none() && stamp.is_some());
    worker.begin_with(&vault, false, unexpected)?;
    ensure!(!worker.busy());
    // 手动核对不等待下一轮。失败不改上次成功时间，随后自动调用遵守退避。
    worker.begin_with(&vault, true, |_, _, _| anyhow::bail!("合成超时"))?;
    finish(&mut worker, &mut vault)?;
    ensure!(worker.error().is_some() && vault.get_local("lastSync")? == stamp);
    worker.begin_with(&vault, false, unexpected)?;
    ensure!(!worker.busy());
    worker.next = Some(Instant::now());
    worker.begin_with(&vault, false, |_, _, _| Ok(json!({})))?;
    ensure!(worker.busy());
    worker.cancel();
    finish(&mut worker, &mut vault)?;
    ensure!(worker.error().is_none() && vault.get_local("lastSync")? == stamp);
    Ok(())
}
