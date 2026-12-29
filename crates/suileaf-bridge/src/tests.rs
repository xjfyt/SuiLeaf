use std::ffi::{CStr, CString};
use std::ptr;

use super::*;

fn response(ptr: *const std::ffi::c_char) -> Value {
    assert!(!ptr.is_null());
    // SAFETY: 每次调用传入唯一未释放的本测试 ABI 响应，解析后立即释放。
    unsafe {
        let parsed = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes());
        suileaf_free(ptr);
        parsed.expect("valid bridge response")
    }
}

fn c_call(request: &CStr) -> Value {
    // SAFETY: 请求由调用方持有至同步调用结束。
    response(unsafe { suileaf_call(request.as_ptr()) })
}

fn c_open(directory: &CStr) -> Value {
    // SAFETY: directory 的 CStr 在函数返回前持续有效。
    response(unsafe { suileaf_open(directory.as_ptr()) })
}

#[test]
fn null_bad_unicode_and_invalid_requests_fail_without_disclosing_input() {
    // SAFETY: API 显式容许空指针并拒绝读取。
    unsafe {
        assert_eq!(response(suileaf_call(ptr::null()))["ok"], false);
        assert_eq!(response(suileaf_open(ptr::null()))["ok"], false);
        suileaf_free(ptr::null());
    }
    assert_eq!(c_call(c"\xff")["ok"], false);
    assert_eq!(c_open(c"relative/vault")["ok"], false);
    for invalid in [
        c"{}",
        c"42",
        c"{\"op\":[]}",
        c"{\"op\":\"\"}",
        c"{\"password\":\"synthetic-private-input\",",
    ] {
        let reply = c_call(invalid);
        assert_eq!(reply, json!({"ok":false,"error":BAD_REQUEST}));
    }
}

#[test]
fn c_abi_binds_one_sandbox_and_returns_owned_json_on_success_and_error() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("岁笺 🌿");
    let dir = CString::new(path.to_str().unwrap()).unwrap();
    let other = CString::new(root.path().join("other").to_str().unwrap()).unwrap();
    assert_eq!(c_open(&dir), json!({"ok":true,"data":{}}));
    assert_eq!(c_open(&dir)["ok"], true);
    assert_eq!(c_open(&other)["ok"], false);
    let status = c_call(c"{\"op\":\"status\"}");
    assert_eq!(status["ok"], true);
    assert_eq!(status["data"]["exists"], false);
    assert_eq!(status["data"]["unlocked"], false);
    assert!(
        !path.exists(),
        "opening a service must not pre-create a vault"
    );
    assert_eq!(c_call(c"{\"op\":\"list\"}")["ok"], false);
}

#[test]
fn path_validation_rejects_traversal_and_nuls() {
    let root = tempfile::tempdir().unwrap();
    let traversal = root.path().join("nested").join("..").join("vault");
    for input in [
        traversal.to_str().unwrap(),
        "a\0b",
        "",
        &"x".repeat(MAX_PATH_BYTES + 1),
    ] {
        assert!(matches!(Entry::Open.validate(input), Err(BAD_PATH)));
    }
}

#[test]
fn encoding_preserves_unicode_arrays_and_embedded_nuls() {
    let data = json!([{"title":"日记\0🌿","tags":["图书","o\u{308}"]}]);
    let output = encode(Ok(data.clone()));
    assert!(!output.contains('\0'));
    let decoded: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(decoded, json!({"ok":true,"data":data}));
    let mut value = data;
    scrub(&mut value);
    assert_eq!(value, json!([{"title":"","tags":["",""]}]));
}

#[test]
fn panic_drops_the_service_and_never_replays_a_write() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Action::Open(dir.path().join("vault"));
    let call = |op: &str| Action::Call(json!({"op":op}));
    let sender = start_worker().unwrap();
    assert_eq!(submit(&sender, call("status")).unwrap_err(), NOT_OPEN);
    submit(&sender, open()).unwrap();
    let create = json!({"op":"create","password":"合成口令-abcd"});
    let created = submit(&sender, Action::Call(create)).unwrap();
    assert!(created["recoveryCode"].is_string());
    assert_eq!(submit(&sender, call("status")).unwrap()["unlocked"], true);
    let error = submit(&sender, Action::SimulatePanic).unwrap_err();
    assert_eq!(error, INTERRUPTED);
    assert_eq!(submit(&sender, call("status")).unwrap_err(), NOT_OPEN);
    assert!(submit(&sender, Action::Open(dir.path().join("elsewhere"))).is_err());
    submit(&sender, open()).unwrap();
    let status = submit(&sender, call("status")).unwrap();
    assert_eq!(status["exists"], true);
    assert_eq!(status["unlocked"], false);
}

#[test]
fn concurrent_clients_receive_only_their_own_reply() {
    let dir = tempfile::tempdir().unwrap();
    let sender = start_worker().unwrap();
    submit(&sender, Action::Open(dir.path().join("vault"))).unwrap();
    thread::scope(|scope| {
        for n in 0..16 {
            let worker = sender.clone();
            scope.spawn(move || {
                let op = if n % 2 == 0 { "status" } else { "list" };
                let result = submit(&worker, Action::Call(json!({"op":op})));
                if op == "status" {
                    assert_eq!(result.unwrap()["unlocked"], false);
                } else {
                    assert!(result.is_err());
                }
            });
        }
    });
}
