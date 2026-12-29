//! 仅传递调用期间有效的 UTF-8 字节，不把口令转成以零结尾的字符串或回显原生错误。
use super::*;
use anyhow::{Context, bail};

unsafe extern "C" {
    fn sl_touch_sdk_ready() -> bool;
    fn sl_touch_available() -> bool;
    fn sl_touch_registered(id: *const u8) -> bool;
    fn sl_touch_enroll(id: *const u8, data: *const u8, count: usize) -> i32;
    fn sl_touch_open(id: *const u8, output: *mut u8, capacity: usize) -> i32;
    fn sl_touch_remove(id: *const u8) -> i32;
}

pub(super) fn supported() -> bool {
    // SAFETY: 只查询设备能力，不请求身份验证。
    unsafe { sl_touch_sdk_ready() && sl_touch_available() }
}

pub(super) fn enabled(id: &str) -> bool {
    // SAFETY: 上层核对了完整的 36 字节 UUID，原生层不会保留借用。
    unsafe { sl_touch_sdk_ready() && sl_touch_registered(id.as_ptr()) }
}

fn require_sdk() -> Result<()> {
    // SAFETY: 由 C 判断版本，旧设备不进入 Swift 运行时。
    ensure!(
        unsafe { sl_touch_sdk_ready() },
        "触控 ID 解锁需要 macOS 14 或更高版本"
    );
    Ok(())
}

fn check(code: i32) -> Result<()> {
    match code {
        0 => Ok(()),
        -1 => bail!("此设备暂时无法使用触控 ID，请用主密码解锁"),
        -2 => bail!("触控 ID 验证未完成，请重试或使用主密码"),
        -3 => bail!("系统凭据不可用，请用主密码解锁后重新启用触控 ID"),
        -4 => bail!("无法更新系统钥匙串，请检查访问权限"),
        _ => bail!("触控 ID 操作未完成，请使用主密码"),
    }
}

pub(super) fn enroll(id: &str, password: &str) -> Result<()> {
    require_sdk()?;
    // SAFETY: 后台线程同步调用。原生层只读取校验过的标识及指定长度的口令。
    check(unsafe { sl_touch_enroll(id.as_ptr(), password.as_ptr(), password.len()) })
}

pub(super) fn unlock(id: &str) -> Result<Zeroizing<String>> {
    require_sdk()?;
    let mut data = Zeroizing::new(vec![0u8; MAX_PASSWORD_BYTES]);
    // SAFETY: 已核对标识，缓冲区在同步调用期间独占，原生层核对容量后才拷贝。
    let code = unsafe { sl_touch_open(id.as_ptr(), data.as_mut_ptr(), data.len()) };
    if code <= 0 {
        check(code)?;
        bail!("未能读取系统凭据，请使用主密码");
    }
    let text = data
        .get(..code as usize)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .context("系统凭据格式无效，请使用主密码")?;
    Ok(Zeroizing::new(text.to_owned()))
}

pub(super) fn remove(id: &str) -> Result<()> {
    require_sdk()?;
    // SAFETY: 同步删除指定 UUID 的专属条目，标识已经校验。
    check(unsafe { sl_touch_remove(id.as_ptr()) })
}

#[cfg(test)]
mod tests {
    #[test]
    fn biometric_errors_cannot_turn_into_an_empty_successful_password() {
        for code in [-1, -2, -3, -4, -5, i32::MIN, i32::MAX] {
            assert!(super::check(code).is_err());
        }
        assert!(super::check(0).is_ok());
    }
}
