//! 本机准入只由受信宿主发起。文档内容和同步数据均不能配置本机访问方式。

use super::{Result, Service, Value, Vault, ensure, text};
use anyhow::Context;
use zeroize::Zeroizing;

impl Service {
    /// Open only the explicitly selected existing vault for a local, single-use
    /// host. No initialization, credential fallback, sync settings or worker.
    pub fn open_existing(&mut self, expected: &str, password: Option<&str>) -> Result<()> {
        ensure!(
            self.vault.is_none() && !self.worker.busy(),
            "当前服务仍在使用"
        );
        let mode = Vault::locked_mode(&self.dir);
        ensure!(
            !expected.is_empty() && mode.vault_id.as_deref() == Some(expected),
            "请核对所选笔记库"
        );
        let vault = if let Some(password) = password {
            ensure!(!password.is_empty(), "请输入库密码");
            Vault::open(&self.dir, password)?
        } else {
            ensure!(mode.auto_open, "未启用本机直接打开");
            Vault::open_existing_local(&self.dir)?.context("本机授权不可用")?
        };
        ensure!(vault.vault_id() == expected, "笔记库已切换");
        self.worker.reset();
        self.vault = Some(vault);
        Ok(())
    }

    /// Confirm the current exclusive session without loading sync settings.
    pub fn check_open_vault(&self, expected: &str) -> Result<()> {
        ensure!(
            !self.worker.busy()
                && self
                    .vault
                    .as_ref()
                    .is_some_and(|v| v.vault_id() == expected),
            "笔记库已切换或正在同步"
        );
        Ok(())
    }

    /// Visit current notes in ID order, one at a time, without retaining all
    /// bodies or opening attachments. Protected heads are metadata-only and
    /// must be excluded before projecting results. Discard results on error.
    pub fn visit_note_heads(&self, mut visit: impl FnMut(&Value)) -> Result<()> {
        let vault = self.vault.as_ref().context("请先打开笔记库")?;
        vault.visit_kind("note", |note| visit(&note))
    }

    pub(super) fn open_local(&mut self) -> Result<Value> {
        ensure!(self.vault.is_none(), "当前库已经打开");
        ensure!(!self.worker.busy(), "正在停止上次同步，请稍后再试");
        self.worker.reset();
        self.vault = Vault::open_local(&self.dir)
            .context("无法自动打开。请保留库及本机访问文件，检查目录或使用密码解锁")?;
        self.status()
    }

    pub(super) fn admission(&mut self, op: &str, req: &Value) -> Result<Value> {
        let vault = self.vault.as_mut().context("请先打开笔记库")?;
        if let Some(id) = req.get("vaultId") {
            ensure!(id == vault.vault_id(), "笔记库已切换，请重新操作");
        }
        if op == "verifyLocal" {
            vault.verify_local().context("本机授权已失效，请重新验证")?;
            return self.status();
        }
        ensure!(!self.worker.busy(), "请等待同步完成后再更改访问方式");
        let mut code: Option<Zeroizing<String>> = None;
        match op {
            "setPassword" => {
                let new = text(req, "newPassword")?;
                ensure!(new.chars().count() >= 8, "新密码至少需要 8 个字符");
                if vault.has_password() {
                    vault
                        .change_password(text(req, "password")?, new)
                        .context("改密未完成，请核对原密码及存储空间，保留新旧密码")?;
                } else {
                    code = Some(
                        vault
                            .enroll_password(new)
                            .context("设置密码未完成，请保留新密码和本机访问文件，检查存储空间")?,
                    );
                }
            }
            "allowLocal" => vault
                .allow_local(text(req, "password")?)
                .context("无法启用直接打开，请核对密码和本机存储权限")?,
            "requirePassword" => vault
                .require_password(text(req, "password")?)
                .context("无法关闭直接打开，请核对密码和本机存储权限")?,
            "prepareRestore" => {
                ensure!(
                    vault.access_mode()?.can_restore,
                    "仅空白本机库可切换到恢复模式"
                );
                Vault::park_empty(&mut self.vault)
                    .context("无法保留空白库，请检查库目录和本机权限")?;
                self.worker.reset();
            }
            _ => anyhow::bail!("未知的访问设置"),
        }
        let mut status = self.status()?;
        if let Some(mut recovery) = code {
            status["recoveryCode"] = Value::String(std::mem::take(&mut *recovery));
        }
        Ok(status)
    }
}
