//! UTF-8 C ABI。所有字符串所有权均由 include/suileaf_bridge.h 定义。

use std::{
    ffi::{CStr, CString, c_char},
    panic::catch_unwind,
    ptr,
};
use zeroize::Zeroize;

use crate::{Entry, INTERRUPTED, dispatch, error};

unsafe fn receive(entry: Entry, input: *const c_char) -> *const c_char {
    let text = catch_unwind(|| {
        if input.is_null() {
            return error("输入指针为空");
        }
        // SAFETY: 导出入口要求调用方传入有效、只读、以 NUL 结尾的连续字节。
        let input = unsafe { CStr::from_ptr(input) };
        match input.to_str() {
            Ok(input) => dispatch(entry, input),
            Err(_) => error("输入必须是有效的 UTF-8"),
        }
    })
    .unwrap_or_else(|_| error(INTERRUPTED));
    // serde_json 会将字段中的 NUL 编码为转义序列。额外拒绝裸 NUL 以防截断。
    match CString::new(text) {
        Ok(output) => output.into_raw().cast_const(),
        Err(unexpected) => {
            unexpected.into_vec().zeroize();
            ptr::null()
        }
    }
}

/// 将服务绑定到应用的私有绝对目录。同一路径可重复绑定，不主动解锁。
///
/// # Safety
/// 非空入参须指向在调用期间保持有效的只读、以 NUL 结尾的 UTF-8 字符串。
/// 对非空返回值先复制，再用 [suileaf_free] 释放一次。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn suileaf_open(directory: *const c_char) -> *const c_char {
    // SAFETY: 本函数与 receive 约定相同。
    unsafe { receive(Entry::Open, directory) }
}

/// 同步执行一项请求并返回 JSON。失败时也必须释放响应。
///
/// # Safety
/// 入参和返回指针约定见 [suileaf_open]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn suileaf_call(request_json: *const c_char) -> *const c_char {
    // SAFETY: 本函数与 receive 约定相同。
    unsafe { receive(Entry::Call, request_json) }
}

/// 清零并释放 Rust 分配的响应。空指针不做处理。
///
/// # Safety
/// 只能传入本库返回且从未修改或释放的原始地址，调用后禁止再访问该内存。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn suileaf_free(response: *const c_char) {
    if !response.is_null() {
        let _ = catch_unwind(|| {
            // SAFETY: response 与本库中一次 CString::into_raw 一一对应。
            let output = unsafe { CString::from_raw(response.cast_mut()) };
            output.into_bytes_with_nul().zeroize();
        });
    }
}
