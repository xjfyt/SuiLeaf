//! 仅桌面宿主的本机认证命令。在存储线程处理，不能由文档或者同步设置发起。
//! 系统验证只负责取得本机凭据，核心仍须在当前笔记库重新检查密码。
use crate::device_auth;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use suileaf_core::Service;
use zeroize::Zeroizing;

#[derive(Default)]
pub struct Device {
    supported: Option<bool>,
}

impl Device {
    fn attach(&mut self, state: &mut Value) {
        if !state["unlocked"].is_boolean() || !state["exists"].is_boolean() {
            return;
        }
        let enabled = state["vaultId"].as_str().is_some_and(device_auth::enabled);
        state["deviceEnabled"] = json!(enabled);
        state["deviceSupported"] =
            json!(*self.supported.get_or_insert_with(device_auth::supported));
    }

    pub fn dispatch(&mut self, service: &mut Service, mut request: Value) -> Result<Value> {
        let mut response = match request["op"].as_str() {
            Some("deviceUnlock" | "deviceEnroll" | "deviceRemove" | "deviceVerify") => {
                let password = match request["password"].take() {
                    Value::String(s) => Zeroizing::new(s),
                    _ => Zeroizing::new(String::new()),
                };
                let id = request["vaultId"].as_str().context("笔记库标识缺失")?;
                self.authenticate(
                    service,
                    id,
                    request["op"].as_str().unwrap_or_default(),
                    &password,
                )?
            }
            Some("setPassword" | "recover") => {
                // 旧密码不应再作为快捷方式保留。删除失败不会让已经失效的密码生效。
                let before = service.call(json!({"op":"status"}))?;
                let mut state = service.call(request)?;
                if let Some(id) = before["vaultId"].as_str()
                    && state["vaultId"] == id
                    && device_auth::enabled(id)
                    && device_auth::remove(id).is_err()
                {
                    state["deviceCleanupFailed"] = json!(true);
                }
                state
            }
            Some(
                "status" | "tick" | "lock" | "unlock" | "openLocal" | "allowLocal"
                | "requirePassword" | "configure" | "setAutoSync" | "clearSync" | "sync"
                | "bootstrap" | "restoreBackup",
            ) => service.call(request)?,
            _ => return service.call(request),
        };
        self.attach(&mut response);
        Ok(response)
    }

    fn authenticate(
        &mut self,
        service: &mut Service,
        id: &str,
        action: &str,
        password: &str,
    ) -> Result<Value> {
        let status = service.call(json!({"op":"status"}))?;
        let open = action != "deviceUnlock";
        ensure!(
            status["vaultId"] == id
                && !id.is_empty()
                && status["unlocked"] == open
                && status["hasPassword"] == true,
            "笔记库状态已变，请重新打开"
        );
        match action {
            "deviceEnroll" | "deviceRemove" => {
                service.call(json!({"op":"verifyPassword","password":password}))?;
                if action == "deviceEnroll" {
                    ensure!(status["autoOpen"] == false, "请先关闭直接打开");
                    ensure!(device_auth::supported(), "这台设备暂不支持系统验证");
                    device_auth::enroll(id, password)?;
                } else {
                    device_auth::remove(id)?;
                }
                self.supported = None;
            }
            "deviceUnlock" | "deviceVerify" => {
                ensure!(
                    status["autoOpen"] == false && device_auth::enabled(id),
                    "请使用主密码解锁"
                );
                let secret = device_auth::unlock(id)?;
                // 认证期间应用可能失去焦点，锁定的库也可能被外部替换。
                let current = service.call(json!({"op":"status"}))?;
                ensure!(
                    current["vaultId"] == id
                        && current["unlocked"] == open
                        && current["autoOpen"] == false,
                    "笔记库状态已变，请重新打开"
                );
                let check = if open { "verifyPassword" } else { "unlock" };
                service
                    .call(json!({"op":check,"password":secret.as_str()}))
                    .context("系统凭据已失效，请改用主密码")?;
            }
            _ => bail!("不支持的验证方式"),
        }
        let state = service.call(json!({"op":"status"}))?;
        if state["vaultId"] != id || state["unlocked"] != true {
            if !open {
                let _ = service.call(json!({"op":"lock"}));
            }
            bail!("笔记库已切换，请重新解锁");
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_wrong_vault_and_bad_password_before_requesting_system_authentication() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut core = Service::new(temp.path().join("test"));
        let mut auth = Device::default();
        core.call(json!({"op":"create","password":"fixture vault only"}))?;
        let status = auth.dispatch(&mut core, json!({"op":"status"}))?;
        assert_eq!(status["deviceEnabled"], false);
        assert_eq!(status["deviceSupported"], false);
        for op in [
            "deviceEnroll",
            "deviceRemove",
            "deviceUnlock",
            "deviceVerify",
        ] {
            for id in [json!("different"), status["vaultId"].clone()] {
                assert!(
                    auth.dispatch(
                        &mut core,
                        json!({"op":op,"vaultId":id,"password":"incorrect"})
                    )
                    .is_err()
                );
            }
        }
        let locked = auth.dispatch(&mut core, json!({"op":"lock"}))?;
        assert_eq!(locked["unlocked"], false);
        assert!(
            auth.dispatch(
                &mut core,
                json!({"op":"deviceUnlock","vaultId":status["vaultId"]})
            )
            .is_err()
        );
        assert_eq!(core.call(json!({"op":"status"}))?["unlocked"], false);
        Ok(())
    }
}
