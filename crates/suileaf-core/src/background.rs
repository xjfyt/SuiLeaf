//! 本机同步配置不进入版本记录。网络层只持有独立数据库连接，锁定会使回执失效。
use super::wipe;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};
use suileaf_store::Vault;
use uuid::Uuid;

#[cfg(test)]
mod tests;

const PROFILE: &str = "s3Profile";
const TARGET: [&str; 5] = ["endpoint", "bucket", "prefix", "region", "pathStyle"];
const CREDENTIALS: [&str; 2] = ["accessKey", "secretKey"];

/// 配置只在本机读取，连打开连接或启动工作线程失败的路径也要擦除密钥。
struct Profile(Value);

impl Drop for Profile {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl Profile {
    fn read(vault: &Vault) -> Result<Self> {
        Ok(Self(vault.get_local(PROFILE)?.unwrap_or_default()))
    }

    fn revision(&self) -> Option<&str> {
        // 老版本未保存修订。首次改动后换成随机标识，绝不从密钥派生。
        self.0["endpoint"].as_str()?;
        Some(self.0["syncRevision"].as_str().unwrap_or("legacy"))
    }

    fn check_revision(&self, req: &Value) -> Result<()> {
        ensure!(
            self.revision() == req["syncRevision"].as_str(),
            "同步设置已变化，请重新打开设备同步"
        );
        Ok(())
    }

    fn save(&mut self, vault: &mut Vault, same: bool) -> Result<()> {
        suileaf_sync::validate_config(&self.0)
            .context("请检查 HTTPS 地址、桶名、专用前缀、区域和凭据")?;
        self.0["syncRevision"] = json!(Uuid::new_v4().to_string());
        if same {
            vault.set_local(PROFILE, &self.0)
        } else {
            vault.set_local_batch(&[(PROFILE, &self.0), ("lastSync", &Value::Null)])
        }
    }
}

pub(super) fn settings(vault: &Vault) -> Result<Value> {
    let mut cfg = Profile::read(vault)?;
    let mut visible = json!({"autoSync":cfg.0["autoSync"]==true});
    if let Some(revision) = cfg.revision() {
        visible["syncRevision"] = json!(revision);
    }
    for k in TARGET {
        if !cfg.0[k].is_null() {
            visible[k] = cfg.0[k].take()
        }
    }
    Ok(visible)
}

/// 兼容既有配置命令。新版宿主还会提交打开连接表单时的库和配置标识。
pub(super) fn check_scope(vault: &Vault, req: &Value) -> Result<()> {
    if let Some(id) = req.get("vaultId") {
        ensure!(id == vault.vault_id(), "笔记库已切换，请重新打开设备同步");
    }
    if let Some(rev) = req.get("syncRevision") {
        ensure!(rev.is_string() || rev.is_null(), "同步配置标识无效");
        Profile::read(vault)?.check_revision(req)?;
    }
    Ok(())
}

/// 开关只授权改变这台设备的调度。不能借开关提交新地址、凭据或其他配置。
pub(super) fn set_auto_sync(vault: &mut Vault, req: &Value) -> Result<()> {
    ensure!(
        req["vaultId"] == vault.vault_id(),
        "笔记库已切换，请重新打开设备同步"
    );
    ensure!(
        req["syncRevision"].is_string() && req.as_object().is_some_and(|o| o.len() == 4),
        "请使用当前设备的同步开关"
    );
    let enabled = req["autoSync"].as_bool().context("请选择自动同步方式")?;
    let mut cfg = Profile::read(vault)?;
    ensure!(cfg.revision().is_some(), "请先配置同步");
    cfg.check_revision(req)?;
    cfg.0["autoSync"] = json!(enabled);
    cfg.save(vault, true)
}

pub(super) fn configure(vault: &mut Vault, input: Option<&Value>) -> Result<()> {
    let Some(input) = input else {
        return vault.set_local_batch(&[(PROFILE, &Value::Null), ("lastSync", &Value::Null)]);
    };
    let mut cfg = Profile(json!({"autoSync":input["autoSync"]==true}));
    for k in TARGET.into_iter().chain(CREDENTIALS) {
        cfg.0[k] = input[k].clone()
    }
    if cfg.0["pathStyle"].is_null() {
        cfg.0["pathStyle"] = json!(true)
    }
    if cfg.0["region"].is_null() {
        cfg.0["region"] = json!("us-east-1")
    }
    let mut old = Profile::read(vault)?;
    let same = TARGET.iter().all(|key| cfg.0[*key] == old.0[*key]);
    if same
        && CREDENTIALS
            .iter()
            .all(|key| cfg.0[*key].is_null() || cfg.0[*key] == "")
    {
        for k in CREDENTIALS {
            cfg.0[k] = old.0[k].take()
        }
    }
    cfg.save(vault, same)
}

struct Job {
    vault_id: String,
    cancelled: Arc<AtomicBool>,
    handle: JoinHandle<Result<Value>>,
}

#[derive(Default)]
pub(super) struct Worker {
    job: Option<Job>,
    next: Option<Instant>,
    attempts: u32,
    error: Option<&'static str>,
}

impl Worker {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn error(&self) -> Option<&str> {
        self.error
    }

    pub(super) fn reset(&mut self) {
        self.attempts = 0;
        self.next = None;
        self.error = None;
    }

    pub(super) fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.cancelled.store(true, Ordering::Release);
        }
        self.reset();
    }

    pub(super) fn begin(&mut self, vault: &Vault, manual: bool) -> Result<()> {
        self.begin_with(vault, manual, suileaf_sync::sync_cancellable)
    }

    fn begin_with(
        &mut self,
        vault: &Vault,
        manual: bool,
        exchange: impl FnOnce(&mut Vault, &Value, &AtomicBool) -> Result<Value> + Send + 'static,
    ) -> Result<()> {
        if self.busy() || (!manual && self.next.is_some_and(|t| Instant::now() < t)) {
            return Ok(());
        }
        let config = Profile::read(vault)?;
        if !manual && (!vault.has_password() || config.0["autoSync"] != true) {
            return Ok(());
        }
        ensure!(config.0.is_object(), "请先配置同步");
        let mut connection = vault.fork()?;
        let vault_id = vault.vault_id().to_owned();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let handle = Builder::new()
            .name("suileaf-sync".into())
            .spawn(move || exchange(&mut connection, &config.0, &flag))
            .context("无法启动同步线程")?;
        self.error = None;
        self.job = Some(Job {
            vault_id,
            handle,
            cancelled,
        });
        Ok(())
    }

    pub(super) fn collect(&mut self, vault: Option<&mut Vault>) {
        if !self.job.as_ref().is_some_and(|j| j.handle.is_finished()) {
            return;
        }
        let Some(job) = self.job.take() else { return };
        let result = job.handle.join();
        let Some(vault) = vault else { return };
        if job.cancelled.load(Ordering::Acquire) || job.vault_id != vault.vault_id() {
            return;
        }
        self.next = Some(Instant::now() + Duration::from_secs(30));
        if let Ok(Ok(_)) = result {
            self.attempts = 0;
            self.error = vault
                .set_local("lastSync", &json!(chrono::Utc::now().to_rfc3339()))
                .err()
                .map(|_| "同步已结束，无法保存本机核对时间");
        } else {
            self.attempts = (self.attempts + 1).min(5);
            self.next = Some(Instant::now() + Duration::from_secs(15 << self.attempts));
            self.error = Some(match result {
                Ok(Err(error)) => suileaf_sync::failure_message(&error),
                _ => "同步线程意外停止，请重新核对云端。已保留本机内容",
            });
        }
    }
}
