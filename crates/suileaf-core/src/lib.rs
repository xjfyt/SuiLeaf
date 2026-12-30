//! 岁笺共享服务。只有受信任的宿主可以发起命令，文档、附件和同步载荷不会被当作命令执行。
mod admission;
mod appearance;
mod background;
mod quickfind;
mod records;
mod sidebar;
mod transfer;
mod writing;

use anyhow::{Context, Result, bail, ensure};
use background::Worker;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
pub use suileaf_import::siyuan_emoji;
use suileaf_store::Vault;

fn text<'a>(req: &'a Value, key: &str) -> Result<&'a str> {
    req[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .with_context(|| format!("缺少参数 {key}"))
}

fn password(req: &Value) -> Result<&str> {
    let pass = text(req, "password")?;
    ensure!(pass.chars().count() >= 8, "库密码至少需要 8 个字符");
    Ok(pass)
}

/// 每个宿主持有一个服务，UI 通过串行命令队列调用；后台同步拥有独立连接。
pub struct Service {
    dir: PathBuf,
    vault: Option<Vault>,
    worker: Worker,
    suggestions: Option<writing::Suggestions>,
    branches: Option<sidebar::Branches>,
}

impl Service {
    /// 不创建目录，便于恢复备份到未使用的位置。
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            vault: None,
            worker: Worker::default(),
            suggestions: None,
            branches: None,
        }
    }

    /// 使用版本化对象的命令协议。响应不回显请求或密钥。
    pub fn call(&mut self, mut req: Value) -> Result<Value> {
        let result = self.dispatch(&req);
        wipe(&mut req);
        result
    }

    fn dispatch(&mut self, req: &Value) -> Result<Value> {
        let op = text(req, "op")?;
        // 补全缓存仅跨连续输入和状态轮询使用。任何锁定、写入或切换先清除它。
        if !matches!(op, "linkSuggestions" | "status") || self.worker.busy() {
            self.suggestions = None;
        }
        // 只在连续折叠时复用可见分支。锁库、变更记录和后台同步都会使此前的目录失效。
        if !matches!(op, "setTreeExpanded" | "status") || self.worker.busy() {
            self.branches = None;
        }
        self.worker.collect(self.vault.as_mut());
        match op {
            "status" => return self.status(),
            "openLocal" => return self.open_local(),
            "verifyLocal" | "allowLocal" | "requirePassword" | "setPassword" | "prepareRestore" => {
                return self.admission(op, req);
            }
            "appearance" => return Ok(appearance::read(&self.dir)),
            "setAppearance" => return appearance::save(&self.dir, req),
            "lock" => {
                self.worker.cancel();
                self.vault.take();
                return self.status();
            }
            "create" | "unlock" | "recover" | "restoreBackup" | "bootstrap" => {
                ensure!(self.vault.is_none(), "当前库已经打开");
                ensure!(!self.worker.busy(), "正在停止上次同步，请稍后再试");
                return self.start(op, req);
            }
            _ => {}
        }
        let vault = self.vault.as_mut().context("请先解锁笔记库")?;
        if matches!(op, "backup" | "configure" | "sync" | "setAutoSync") {
            ensure!(
                vault.has_password(),
                "请先在设置中设置库密码，确保换机后能恢复数据"
            );
        }
        match op {
            "trashPlan" | "trashTree" | "undoTrash" => {
                ensure!(!self.worker.busy(), "请等待同步结束，再操作回收站");
                records::trash(vault, op, req)
            }
            "sidebar" | "overview" | "ancestors" | "notebooks" | "createNotebook"
            | "renameNotebook" | "setNotebookIcon" | "moveTree" | "setTreeExpanded" => {
                if matches!(op, "renameNotebook" | "moveTree") {
                    ensure!(!self.worker.busy(), "请等待同步结束，再整理目录");
                }
                sidebar::run(vault, op, req, &mut self.branches)
            }
            "quickFind" => quickfind::run(vault, req),
            "linkSuggestions" => writing::suggestions(vault, req, &mut self.suggestions),
            "dailyTemplate" | "setDailyTemplate" | "createDailyLink" | "noteLinks"
            | "resolveNoteLink" => writing::run(vault, op, req, self.worker.busy()),
            "save" if req.get("templateId").is_some() || req.get("templateRev").is_some() => {
                writing::run(vault, op, req, self.worker.busy())
            }
            "verifyPassword" => {
                vault
                    .verify_password(text(req, "password")?)
                    .context("库密码不正确")?;
                Ok(json!({}))
            }
            "syncConfig" => background::settings(vault),
            "setAutoSync" => {
                ensure!(!self.worker.busy(), "同步进行中，请完成后再改动设置");
                background::set_auto_sync(vault, req)?;
                self.worker.reset();
                self.status()
            }
            "configure" | "clearSync" => {
                ensure!(!self.worker.busy(), "同步进行中，请完成后再改动设置");
                background::check_scope(vault, req)?;
                background::configure(
                    vault,
                    if op == "configure" {
                        Some(&req["config"])
                    } else {
                        None
                    },
                )?;
                self.worker.reset();
                self.status()
            }
            "probe" => suileaf_sync::probe(&req["config"])
                .context("连接或条件写检验失败，请检查 S3 设置与权限"),
            "sync" | "tick" => {
                self.worker.begin(vault, op == "sync")?;
                self.status()
            }
            "backup" | "export" | "import" | "importPreview" | "csvImport" | "csvPreview" => {
                if matches!(op, "backup" | "export" | "import" | "csvImport") {
                    ensure!(!self.worker.busy(), "请等待同步结束，再处理数据文件");
                }
                transfer::run(vault, req)
            }
            _ => {
                if matches!(op, "protect" | "resolve") {
                    ensure!(
                        !self.worker.busy(),
                        "请等待同步结束，再修改保护范围或处理冲突"
                    );
                }
                records::run(vault, op, req)
            }
        }
    }

    fn start(&mut self, op: &str, req: &Value) -> Result<Value> {
        self.worker.reset();
        if matches!(op, "create" | "restoreBackup" | "bootstrap") {
            ensure!(
                !Vault::exists(&self.dir),
                "已存在笔记库，请解锁或使用新位置"
            );
        }
        let vault = match op {
            "create" => {
                let (vault, code) = Vault::create(&self.dir, password(req)?)
                    .context("创建笔记库失败，请检查存储位置")?;
                self.vault = Some(vault);
                return Ok(json!({"recoveryCode":code}));
            }
            "unlock" => Vault::open(&self.dir, text(req, "password")?)
                .context("解锁失败，请检查密码和库文件")?,
            "recover" => {
                let new_pass = text(req, "newPassword")?;
                ensure!(new_pass.chars().count() >= 8, "新密码至少需要 8 个字符");
                Vault::recover(&self.dir, text(req, "code")?, new_pass)
                    .context("恢复失败，请核对恢复码并保留原文件")?
            }
            "restoreBackup" => {
                let path = Path::new(text(req, "path")?);
                if req["code"].is_string() {
                    let new_pass = text(req, "newPassword")?;
                    ensure!(new_pass.chars().count() >= 8, "新密码至少需要 8 个字符");
                    suileaf_backup::restore_with_recovery(
                        path,
                        &self.dir,
                        text(req, "code")?,
                        new_pass,
                    )
                } else {
                    suileaf_backup::restore(path, &self.dir, text(req, "password")?)
                }
                .context("恢复失败，请核对备份、密码及目标目录，保留原始文件")?
            }
            "bootstrap" => {
                let config = &req["config"];
                let mut vault = suileaf_sync::bootstrap(&self.dir, text(req, "password")?, config)
                    .context("无法从云端建立本机库，请核对设置、库密码及本机存储位置")?;
                background::configure(&mut vault, Some(config))
                    .context("已建立本机库，保存同步设置失败，请重新解锁配置")?;
                self.vault = Some(vault);
                self.worker
                    .begin(self.vault.as_mut().context("请先解锁")?, true)?;
                return self.status();
            }
            _ => bail!("未知的库操作"),
        };
        self.vault = Some(vault);
        self.status()
    }

    fn status(&mut self) -> Result<Value> {
        let Some(vault) = self.vault.as_mut() else {
            let mode = Vault::locked_mode(&self.dir);
            return Ok(
                json!({"exists":Vault::exists(&self.dir),"unlocked":false,"syncing":self.worker.busy(),
                "autoOpen":mode.auto_open,"hasPassword":mode.has_password,"canRestore":false,
                "vaultId":mode.vault_id,
                "pending":0,"conflicts":0,"configured":false,"autoSync":false}),
            );
        };
        let mode = vault.access_mode()?;
        let config = background::settings(vault)?;
        let (pending, conflicts) =
            vault.read_snapshot(|db| Ok((db.pending_count()?, db.conflict_count()?)))?;
        Ok(
            json!({"exists":true,"unlocked":true,"vaultId":vault.vault_id(),
            "autoOpen":mode.auto_open,"hasPassword":mode.has_password,"canRestore":mode.can_restore,
            "pending":pending,"conflicts":conflicts,"syncing":self.worker.busy(),
            "lastSync":vault.get_local("lastSync")?,"syncError":self.worker.error(),
            "syncRevision":config["syncRevision"],
            "configured":config["endpoint"].is_string(),"autoSync":config["autoSync"]==true}),
        )
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.worker.cancel()
    }
}

/// 清除服务拥有的 JSON 请求缓冲，外层平台持有的副本由平台负责。
fn wipe(value: &mut Value) {
    use zeroize::Zeroize;
    match value {
        Value::String(s) => s.zeroize(),
        Value::Array(a) => a.iter_mut().for_each(wipe),
        Value::Object(o) => o.values_mut().for_each(wipe),
        _ => {}
    }
}
