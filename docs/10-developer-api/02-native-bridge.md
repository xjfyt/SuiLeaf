# 移动端 Rust 桥接协议

> **对应代码** — [串行服务](../../crates/suileaf-bridge/src/lib.rs)、[C 接口](../../crates/suileaf-bridge/src/c_api.rs)、[JNI 接口](../../crates/suileaf-bridge/src/android.rs)、[共享命令](../../crates/suileaf-core/src/lib.rs)
> **维护提示** — 修改入口签名、包名、空值、错误、长度、会话有效期或所有权时，同步更新两端宿主及测试。
> **最后验证** — 2026-12-29（源码静态核对，编译、模拟器和真机待验证）

## 一、初始化与生命周期

`suileaf-bridge` 只供应用内受信任的原生代码调用。Windows、macOS 和 Linux 桌面宿主直接调用 Rust 共享服务。iOS 使用静态库 `libsuileaf_bridge.a`，Android 使用共享库 `libsuileaf_bridge.so`。两者都在宿主后台串行队列中同步调用。

1. 宿主确定应用沙盒内的私有笔记库目录，保证其父目录可信，路径不得来自文档或链接。传入最多 4,096 个 UTF-8 字节的绝对路径。拒绝空值、根目录、路径中的父级跳转及嵌入的 NUL。
2. 调用 `open` 绑定该目录。目录可尚未创建。首次成功返回 `{"ok":true,"data":{}}`。同一路径再次调用不会改变当前解锁状态。切换库路径必须先重新启动进程。
3. 通过 `call` 提交 `{"op":"status"}`，根据 `data.exists` 和 `data.unlocked` 进入创建、恢复、解锁或已打开界面。
4. 进入后台时，宿主先遮挡隐私内容、停止发出旧会话请求、妥善保存已编辑的草稿，再串行执行 `{"op":"lock"}`。收到响应时，宿主确认会话、文档、修订和操作仍有效后再显示。锁定前已完成的操作不能通过丢弃回调撤回。

Rust 工作线程独占一个服务实例。每个请求使用自己的回复通道。阻塞中的调用会等待前一条完成，并发调用的先后由工作线程的接收顺序决定。需要先保存再锁定等顺序保证时，宿主按顺序发起。不得持有主线程所需的锁等待返回。

## 二、请求与响应

单条请求是含非空字符串 `op` 的 JSON 对象，长度上限为 32 MiB，按解码后的 UTF-8 字节计。一次新增附件仍受核心的原始大小限制。桥接层通过 `serde_json` 解析，完整命令交给共享服务。禁止把 Markdown、导入包或同步内容直接解释成桥接命令。

| 结果 | 宿主处理 |
| --- | --- |
| `{"ok":true,"data":{}}` | 按具体命令读取 `data`。它也可能是数组或标量 |
| `{"ok":false,"error":"请先打开笔记库"}` | 展示错误，将未保存修改保留在受保护环境中，重新检查初始化和会话 |
| C 返回空指针、Java 抛异常或解码失败 | 此次请求的最终状态未知。核对本地修订，再决定是否重试。不得直接重复创建记录 |
| Rust 工作线程捕获到可展开的 panic | 丢弃服务和解锁状态，保留目录绑定。重新打开相同路径、解锁并核对现存记录。桥接层不会重放请求 |

业务错误只传核心提供的可展示顶层信息。请勿将原始请求、响应、输入指针内容或异常堆栈写入日志及分析服务。进程中止、内存耗尽及无效原生指针不在 Rust 异常捕获能力内。

## 三、iOS 调用约定

[公共头文件](../../crates/suileaf-bridge/include/suileaf_bridge.h)由 [iOS 桥接头](../../mobile/ios/SuiLeafBridge.h) 引入。[Swift 宿主](../../mobile/ios/SuiLeaf/App/Bridge.swift)使用以下三个入口。

```c
const char *suileaf_open(const char *directory);
const char *suileaf_call(const char *request_json);
void suileaf_free(const char *response);
```

宿主拥有入参缓冲区，须提供可读、以单个 NUL 结尾的 UTF-8 串，调用结束前保持地址及内容不变。入参不可含裸 NUL，正文中的空字符应由 JSON 编码器转义。收到非空返回地址后，先复制结果，随后在所有成功和失败路径调用一次 `suileaf_free`，Swift 使用 `defer`。只能传回 Rust 返回的原始地址。不得修改、重复释放、通过系统分配器释放或在释放后使用。释放时 Rust 会清零响应字节。空指针无需释放。

## 四、Android 调用约定

[Kotlin 宿主](../../mobile/android/app/src/main/java/app/suileaf/NativeBridge.kt)加载 `suileaf_bridge`，包名为 `app.suileaf`，对象名为 `NativeBridge`。打包时[保留原始类名和方法名](../../mobile/android/app/proguard-rules.pro)。

```kotlin
external fun open(dir: String): String
external fun call(request: String): String
```

JNI 入口校验 Java 字符串的 Modified UTF-8，拒绝孤立的代理项，返回值由 JVM 管理。JNI 局部引用保留在调用线程。出现待处理的 JVM 异常时，桥接层会保留异常并停止创建新对象。宿主只需捕获和处理调用错误，不得把 Java 字符串交给 C 的释放入口。

桥接层清理自有的临时字符串和序列化前的响应值，平台侧仍可能保有副本。宿主应在锁定时清除界面缓存、密码暂存与过期异步结果。禁止依赖垃圾回收时间保证敏感数据立即消失。

## 五、验证范围

在仓库根目录运行 `cargo test -p suileaf-bridge`。测试使用临时目录和合成数据，覆盖非法请求、UTF-8 与表情、空指针、路径绑定、并发调用和中断后的重新初始化。测试代码见[桥接测试](../../crates/suileaf-bridge/src/tests.rs)。

发布前还需分别在 iOS 和 Android 加载实际库，覆盖中文与表情往返、前后台切换、快速连续保存再锁定、错误密码、损坏备份、附件和失败重试。检查签名与发布模式下的符号解析、内存峰值和日志脱敏。静态阅读或桌面单元测试无法代替设备验收。
