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

const PROFILE: &str = "s3Profile";
const TARGET: [&str; 5] = ["endpoint", "bucket", "prefix", "region", "pathStyle"];
const CREDENTIALS: [&str; 2] = ["accessKey", "secretKey"];

pub(super) fn settings(vault: &Vault) -> Result<Value> {
    let mut cfg = vault.get_local(PROFILE)?.unwrap_or_default();
    let mut visible = json!({"autoSync":cfg["autoSync"]==true});
    for k in TARGET {
        if !cfg[k].is_null() {
            visible[k] = cfg[k].take()
        }
    }
    wipe(&mut cfg);
    Ok(visible)
}

pub(super) fn configure(vault: &mut Vault, input: Option<&Value>) -> Result<()> {
    let Some(input) = input else {
        return vault.set_local_batch(&[(PROFILE, &Value::Null), ("lastSync", &Value::Null)]);
    };
    let mut cfg = json!({"autoSync":input["autoSync"]==true});
    for k in TARGET.into_iter().chain(CREDENTIALS) {
        cfg[k] = input[k].clone()
    }
    if cfg["pathStyle"].is_null() {
        cfg["pathStyle"] = json!(true)
    }
    if cfg["region"].is_null() {
        cfg["region"] = json!("us-east-1")
    }
    let mut old = vault.get_local(PROFILE)?.unwrap_or_default();
    let same = TARGET.iter().all(|key| cfg[*key] == old[*key]);
    if same
        && CREDENTIALS
            .iter()
            .all(|key| cfg[*key].is_null() || cfg[*key] == "")
    {
        for k in CREDENTIALS {
            cfg[k] = old[k].take()
        }
    }
    wipe(&mut old);
    let outcome = (|| {
        suileaf_sync::validate_config(&cfg)
            .context("请检查 HTTPS 地址、桶名、专用前缀、区域和凭据")?;
        if same {
            vault.set_local(PROFILE, &cfg)
        } else {
            vault.set_local_batch(&[(PROFILE, &cfg), ("lastSync", &Value::Null)])
        }
    })();
    wipe(&mut cfg);
    outcome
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
        if self.busy() || (!manual && self.next.is_some_and(|t| Instant::now() < t)) {
            return Ok(());
        }
        let mut config = vault.get_local(PROFILE)?.unwrap_or_default();
        if !manual && config["autoSync"] != true {
            wipe(&mut config);
            return Ok(());
        }
        ensure!(config.is_object(), "请先配置同步");
        let mut connection = vault.fork()?;
        let vault_id = vault.vault_id().to_owned();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let handle = Builder::new()
            .name("suileaf-sync".into())
            .spawn(move || {
                let result = suileaf_sync::sync_cancellable(&mut connection, &config, &flag);
                wipe(&mut config);
                result
            })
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
