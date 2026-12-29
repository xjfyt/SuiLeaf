//! 桌面本机认证。只有已核对当前库主密码的设置页可以申请登记。
//! 这里只负责设备凭据。调用者必须再次核对会话和库标识，再让本机库验证解锁结果。
use anyhow::{Result, ensure};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
#[path = "device_auth/macos.rs"]
mod platform;
#[cfg(target_os = "windows")]
#[path = "device_auth/windows.rs"]
mod platform;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;

    pub(super) fn supported() -> bool {
        false
    }

    pub(super) fn enabled(_: &str) -> bool {
        false
    }

    pub(super) fn enroll(_: &str, _: &str) -> Result<()> {
        anyhow::bail!("当前系统不支持快捷解锁")
    }

    pub(super) fn unlock(_: &str) -> Result<Zeroizing<String>> {
        anyhow::bail!("当前系统不支持快捷解锁，请使用主密码")
    }

    pub(super) fn remove(_: &str) -> Result<()> {
        anyhow::bail!("当前系统不支持快捷解锁")
    }
}

// 只有快捷解锁受系统凭据大小限制。较长的口令仍可直接解锁笔记库。
const MAX_PASSWORD_BYTES: usize = 1024;

fn valid_id(id: &str) -> bool {
    id.len() == 36
        && Uuid::parse_str(id).is_ok_and(|uuid| {
            uuid.get_version_num() == 4
                && uuid.get_variant() == uuid::Variant::RFC4122
                && uuid.to_string() == id
        })
}

fn valid_password(password: &str) -> Result<()> {
    ensure!(!password.is_empty(), "请输入主密码");
    ensure!(
        password.len() <= MAX_PASSWORD_BYTES,
        "口令过长，无法存入系统凭据。请继续使用主密码。"
    );
    Ok(())
}

/// 两个查询都不得弹窗。测试进程完全隔离实际设备凭据。
pub fn supported() -> bool {
    !cfg!(test) && platform::supported()
}

pub fn enabled(vault_id: &str) -> bool {
    !cfg!(test) && valid_id(vault_id) && platform::enabled(vault_id)
}

fn check_scope(vault_id: &str) -> Result<()> {
    ensure!(valid_id(vault_id), "笔记库标识无效");
    ensure!(!cfg!(test), "测试环境不访问系统凭据");
    Ok(())
}

/// 仅在显式操作时从后台线程调用。密码由上层服务先校验，不能从设置文档读取。
pub fn enroll(vault_id: &str, password: &str) -> Result<()> {
    check_scope(vault_id)?;
    valid_password(password)?;
    platform::enroll(vault_id, password)
}

pub fn unlock(vault_id: &str) -> Result<Zeroizing<String>> {
    check_scope(vault_id)?;
    let secret = platform::unlock(vault_id)?;
    valid_password(&secret)?;
    Ok(secret)
}

pub fn remove(vault_id: &str) -> Result<()> {
    check_scope(vault_id)?;
    platform::remove(vault_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_credentials_only_accept_canonical_vault_identifiers() {
        let vault = Uuid::new_v4().to_string();
        assert!(valid_id(&vault));
        for id in [
            "",
            "../vault",
            "ad3eab87-1111-4444-8888-AAAAAAAAAAAA",
            "ad3eab87-1111-4444-4888-aaaaaaaaaaaa",
            "ad3eab87-1111-3444-8888-aaaaaaaaaaaa",
            &format!("{vault}\0other"),
        ] {
            assert!(!valid_id(id));
            assert!(!enabled(id));
            assert!(enroll(id, "test").is_err());
            assert!(unlock(id).is_err());
            assert!(remove(id).is_err());
        }
    }

    #[test]
    fn tests_never_touch_an_actual_account_or_prompt_for_consent() {
        let vault = Uuid::new_v4().to_string();
        assert!(!supported());
        assert!(!enabled(&vault));
        assert!(enroll(&vault, "test").is_err());
        assert!(unlock(&vault).is_err());
        assert!(remove(&vault).is_err());
    }

    #[test]
    fn credential_size_is_measured_in_utf8_bytes_and_never_truncated() {
        let max = "📝".repeat(MAX_PASSWORD_BYTES / 4);
        assert!(valid_password(&max).is_ok());
        assert!(valid_password(&format!("{max} ")).is_err());
        assert!(valid_password("").is_err());
        assert!(valid_password(" 口令\0 仍是原文 ").is_ok());
    }
}
