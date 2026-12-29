//! Windows 桌面使用有父窗口的 Hello 验证。仅在工作线程调用，避免阻塞消息泵。
//! DPAPI 保护当前登录用户的凭据，CredWrite 仅持久化本机密文。Hello 是应用内的
//! 交互门槛，不能防御已能以同一 Windows 用户身份执行任意代码的进程。

use ::windows::{
    Security::Credentials::UI::{
        UserConsentVerificationResult as Verdict, UserConsentVerifier as Verifier,
        UserConsentVerifierAvailability as Availability,
    },
    Win32::{
        Foundation::{ERROR_NOT_FOUND, HLOCAL, HWND, LocalFree},
        Security::{
            Credentials::{
                CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
                CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
            },
            Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
            },
        },
        System::WinRT::{
            IUserConsentVerifierInterop, RO_INIT_MULTITHREADED, RoGetActivationFactory,
            RoInitialize, RoUninitialize,
        },
        UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
    core::{HRESULT, HSTRING, PCWSTR, PWSTR, RuntimeName},
};
use anyhow::{Result, anyhow, bail, ensure};
use windows_future::IAsyncOperation;
use zeroize::{Zeroize, Zeroizing};

const UNAVAILABLE: &str = "Windows Hello 暂不可用，请使用笔记库密码";
const UNREADABLE: &str = "无法读取本机凭据，请使用笔记库密码并重新启用 Windows Hello";

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // 每次成功的 RoInitialize（含 S_FALSE）都在当前线程配对释放。
        unsafe { RoUninitialize() };
    }
}

// 字段按声明顺序释放，确保先释放验证器再退出该线程的 WinRT 环境。
struct Session {
    factory: IUserConsentVerifierInterop,
    _apartment: Apartment,
}

fn verifier() -> Result<Session> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| anyhow!(UNAVAILABLE))?;
    let apartment = Apartment;
    // 在不支持 Win32 窗口互操作的系统上直接报告不可用。不可调用 UWP 的无窗口接口。
    let factory = unsafe { RoGetActivationFactory(&HSTRING::from(Verifier::NAME)) }
        .map_err(|_| anyhow!(UNAVAILABLE))?;
    let availability = Verifier::CheckAvailabilityAsync()
        .and_then(|operation| operation.join())
        .map_err(|_| anyhow!(UNAVAILABLE))?;
    ensure!(availability == Availability::Available, UNAVAILABLE);
    Ok(Session {
        factory,
        _apartment: apartment,
    })
}

pub(super) fn supported() -> bool {
    verifier().is_ok()
}

fn check_verdict(result: Verdict) -> Result<()> {
    match result {
        Verdict::Verified => Ok(()),
        Verdict::Canceled => bail!("已取消 Windows Hello 验证"),
        _ => bail!("Windows Hello 验证未通过，请使用笔记库密码"),
    }
}

fn owner_thread(window: HWND) -> Result<u32> {
    ensure!(!window.is_invalid(), "请在笔记窗口中重试");
    let mut owner = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    ensure!(
        thread != 0 && owner == std::process::id(),
        "请让笔记窗口保持在前台后重试"
    );
    Ok(thread)
}

fn verify(message: &str) -> Result<()> {
    let session = verifier()?;
    let window = unsafe { GetForegroundWindow() };
    let thread = owner_thread(window)?;
    let operation: IAsyncOperation<Verdict> = unsafe {
        session
            .factory
            .RequestVerificationForWindowAsync(window, &HSTRING::from(message))
    }
    .map_err(|_| anyhow!(UNAVAILABLE))?;
    check_verdict(operation.join().map_err(|_| anyhow!(UNAVAILABLE))?)?;
    ensure!(
        owner_thread(window)? == thread,
        "笔记窗口已变化，请重新验证"
    );
    Ok(())
}

fn target(vault_id: &str) -> String {
    format!("com.xjfyt.suileaf/hello/v1/{vault_id}")
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// 输入缓冲区在本次 DPAPI 调用内借用。SDK 结构的指针为可写类型，两个函数均只读输入。
fn borrowed(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len())?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

struct LocalBlob(CRYPT_INTEGER_BLOB);

impl LocalBlob {
    fn as_slice(&self) -> Result<&[u8]> {
        ensure!(
            !self.0.pbData.is_null()
                && (1..=CRED_MAX_CREDENTIAL_BLOB_SIZE).contains(&self.0.cbData),
            UNREADABLE
        );
        // 成功调用后由 DPAPI 分配 cbData 字节，归 LocalBlob 所有。
        Ok(unsafe { std::slice::from_raw_parts(self.0.pbData, self.0.cbData as usize) })
    }
}

impl Drop for LocalBlob {
    fn drop(&mut self) {
        let bytes = self.0.pbData;
        if !bytes.is_null() {
            // 此时已无其他借用。先抹除系统返回的缓冲区（含明文），再交还 DPAPI 分配器。
            unsafe {
                std::slice::from_raw_parts_mut(bytes, self.0.cbData as usize).zeroize();
                let _ = LocalFree(Some(HLOCAL(bytes.cast())));
            }
        }
    }
}

struct StoredCredential(*mut CREDENTIALW);

impl Drop for StoredCredential {
    fn drop(&mut self) {
        // CredReadW 返回单个连续分配，不能对其中的 Blob 再单独释放。
        unsafe { CredFree(self.0.cast()) };
    }
}

impl StoredCredential {
    fn read(name: &str) -> Result<Self> {
        let name = wide(name);
        let mut ptr = std::ptr::null_mut();
        unsafe { CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut ptr) }
            .map_err(|_| anyhow!(UNREADABLE))?;
        ensure!(!ptr.is_null(), UNREADABLE);
        let stored = Self(ptr);
        // ptr 及其成员在 stored 析构前均有效。拒绝漫游、空白及超长的无效凭据。
        let entry = unsafe { &*stored.0 };
        ensure!(
            entry.Type == CRED_TYPE_GENERIC
                && entry.Persist == CRED_PERSIST_LOCAL_MACHINE
                && !entry.CredentialBlob.is_null()
                && (1..=CRED_MAX_CREDENTIAL_BLOB_SIZE).contains(&entry.CredentialBlobSize),
            UNREADABLE
        );
        Ok(stored)
    }

    fn decrypt(&self, name: &str) -> Result<Zeroizing<String>> {
        let entry = unsafe { &*self.0 };
        let sealed = CRYPT_INTEGER_BLOB {
            cbData: entry.CredentialBlobSize,
            pbData: entry.CredentialBlob,
        };
        let salt = borrowed(name.as_bytes())?;
        let mut result = CRYPT_INTEGER_BLOB::default();
        unsafe {
            CryptUnprotectData(
                &sealed,
                None,
                Some(&salt),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        }
        .map_err(|_| anyhow!(UNREADABLE))?;
        let clear = LocalBlob(result);
        let bytes = clear.as_slice()?;
        ensure!(bytes.len() <= super::MAX_PASSWORD_BYTES, UNREADABLE);
        let text = std::str::from_utf8(bytes).map_err(|_| anyhow!(UNREADABLE))?;
        Ok(Zeroizing::new(text.to_owned()))
    }
}

pub(super) fn enabled(vault_id: &str) -> bool {
    // 只检查外层密文，避免切换设置页时触发 Hello 或取出明文。
    StoredCredential::read(&target(vault_id)).is_ok()
}

pub(super) fn enroll(vault_id: &str, password: &str) -> Result<()> {
    verify("为此笔记库启用 Windows Hello")?;
    let name = target(vault_id);
    let mut wide_name = wide(&name);
    let salt = borrowed(name.as_bytes())?;
    let clear = borrowed(password.as_bytes())?;
    let mut result = CRYPT_INTEGER_BLOB::default();
    // 不使用 CRYPTPROTECT_LOCAL_MACHINE。库标识参与密文绑定，不能在各库之间移植。
    unsafe {
        CryptProtectData(
            &clear,
            PCWSTR::null(),
            Some(&salt),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut result,
        )
    }
    .map_err(|_| anyhow!("系统未能保护本机凭据"))?;
    let sealed = LocalBlob(result);
    sealed.as_slice()?;
    let item = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(wide_name.as_mut_ptr()),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        CredentialBlob: sealed.0.pbData,
        CredentialBlobSize: sealed.0.cbData,
        ..CREDENTIALW::default()
    };
    // 同一目标一次写入。失败时不先清除已经存在的凭据。
    unsafe { CredWriteW(&item, 0) }.map_err(|_| anyhow!("无法保存 Windows Hello 本机凭据"))
}

pub(super) fn unlock(vault_id: &str) -> Result<Zeroizing<String>> {
    verify("解锁笔记库")?;
    let name = target(vault_id);
    StoredCredential::read(&name)?.decrypt(&name)
}

pub(super) fn remove(vault_id: &str) -> Result<()> {
    let name = wide(&target(vault_id));
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(error) if error.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => Ok(()),
        Err(_) => bail!("未能删除本机的 Windows Hello 凭据，请重试"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_verified_allows_access_even_with_future_result_values() {
        assert!(check_verdict(Verdict::Verified).is_ok());
        for result in [
            Verdict::Canceled,
            Verdict::DeviceNotPresent,
            Verdict::NotConfiguredForUser,
            Verdict::DisabledByPolicy,
            Verdict::DeviceBusy,
            Verdict::RetriesExhausted,
            Verdict(i32::MAX),
        ] {
            assert!(check_verdict(result).is_err());
        }
    }

    #[test]
    fn each_vault_uses_a_distinct_local_credential_and_entropy() {
        let first = target("first");
        let second = target("second");
        assert_ne!(first, second);
        assert_eq!(wide(&first).last(), Some(&0));
        assert_ne!(wide(&first), wide(&second));
    }
}
