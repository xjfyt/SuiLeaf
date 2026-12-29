//! Kotlin 对象 app.suileaf.NativeBridge 的 JNI 入口。局部引用只在调用线程使用。

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};

use jni::{
    JNIEnv,
    objects::{JObject, JString},
    sys::jstring,
};
use zeroize::Zeroizing;

use crate::{Entry, INTERRUPTED, dispatch, error};

fn execute(env: &mut JNIEnv<'_>, entry: Entry, input: &JString<'_>) -> String {
    if input.is_null() {
        return error("输入字符串为空");
    }
    let request = {
        let Ok(raw) = env.get_string(input) else {
            return error("无法读取系统字符串");
        };
        // 严格解码 JNI 的 Modified UTF-8，避免将非法代理项替换后写入日记。
        let Ok(decoded) = cesu8::from_java_cesu8(raw.to_bytes()) else {
            return error("输入包含无效的 Unicode 字符");
        };
        Zeroizing::new(decoded.into_owned())
    };
    dispatch(entry, &request)
}

fn invoke(mut env: JNIEnv<'_>, entry: Entry, input: JString<'_>) -> jstring {
    catch_unwind(AssertUnwindSafe(|| {
        let text = Zeroizing::new(
            catch_unwind(AssertUnwindSafe(|| execute(&mut env, entry, &input)))
                .unwrap_or_else(|_| error(INTERRUPTED)),
        );
        // 有待处理异常时保留 JVM 的异常，禁止继续分配 Java 对象。
        if !matches!(env.exception_check(), Ok(false)) {
            return ptr::null_mut();
        }
        match env.new_string(text.as_str()) {
            Ok(response) => response.into_raw(),
            Err(_) => {
                if matches!(env.exception_check(), Ok(false)) {
                    let _ =
                        env.throw_new("java/lang/IllegalStateException", "无法返回本地服务结果");
                }
                ptr::null_mut()
            }
        }
    }))
    .unwrap_or(ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_suileaf_NativeBridge_open(
    env: JNIEnv<'_>,
    _this: JObject<'_>,
    dir: JString<'_>,
) -> jstring {
    invoke(env, Entry::Open, dir)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_suileaf_NativeBridge_call(
    env: JNIEnv<'_>,
    _this: JObject<'_>,
    request: JString<'_>,
) -> jstring {
    invoke(env, Entry::Call, request)
}
