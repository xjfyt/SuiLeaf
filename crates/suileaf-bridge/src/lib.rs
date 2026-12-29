//! 移动宿主共用的 JSON 请求入口。进程内只绑定一个私有库目录。
//! 工作线程独占 Service，调用方不得在主线程阻塞等待。

use serde_json::{Value, json};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Component, PathBuf},
    sync::{
        OnceLock,
        mpsc::{self, SyncSender},
    },
    thread,
};
use suileaf_core::Service;
use zeroize::Zeroize;

mod c_api;
pub use c_api::{suileaf_call, suileaf_free, suileaf_open};

#[cfg(target_os = "android")]
mod android;

#[cfg(test)]
mod tests;

// 单个 16 MiB 附件在 base64 和 JSON 编码后约为 22 MiB，预留元数据空间。
const MAX_REQUEST_BYTES: usize = 32 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const BAD_REQUEST: &str = "请求格式无效";
const BAD_PATH: &str = "请使用应用私有目录下的绝对路径";
const OFFLINE: &str = "本地服务暂不可用，请重新启动应用";
const INTERRUPTED: &str = "操作意外中断，请重新打开笔记库并核对保存状态";
const NOT_OPEN: &str = "请先打开笔记库";

#[derive(Clone, Copy)]
enum Entry {
    Open,
    Call,
}

impl Entry {
    fn validate(self, input: &str) -> Result<Action, &'static str> {
        match self {
            Entry::Open => {
                if input.len() > MAX_PATH_BYTES || input.contains('\0') {
                    return Err(BAD_PATH);
                }
                let dir = PathBuf::from(input);
                if !dir.is_absolute()
                    || dir.file_name().is_none()
                    || dir.components().any(|c| c == Component::ParentDir)
                {
                    return Err(BAD_PATH);
                }
                Ok(Action::Open(dir))
            }
            Entry::Call => {
                if input.len() > MAX_REQUEST_BYTES {
                    return Err("请求过大，请减小附件或分批处理");
                }
                let mut request: Value = serde_json::from_str(input).map_err(|_| BAD_REQUEST)?;
                if request
                    .get("op")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    scrub(&mut request);
                    return Err(BAD_REQUEST);
                }
                Ok(Action::Call(request))
            }
        }
    }
}

enum Action {
    Open(PathBuf),
    Call(Value),
    #[cfg(test)]
    SimulatePanic,
}

type Outcome = Result<Value, String>;
type Job = (Action, SyncSender<Outcome>);

#[derive(Default)]
struct Binding {
    dir: Option<PathBuf>,
    service: Option<Service>,
}

impl Binding {
    fn handle(&mut self, action: Action) -> Outcome {
        match action {
            Action::Open(dir) => {
                if self.dir.as_ref().is_some_and(|old| old != &dir) {
                    return Err("切换笔记库目录前请重新启动应用".into());
                }
                if self.service.is_none() {
                    self.service = Some(Service::new(dir.clone()));
                    self.dir = Some(dir);
                }
                Ok(json!({}))
            }
            Action::Call(mut request) => {
                let Some(service) = &mut self.service else {
                    scrub(&mut request);
                    return Err(NOT_OPEN.into());
                };
                // Service 的顶层错误是宿主提示，禁止附加完整来源链、堆栈或原始请求。
                service.call(request).map_err(|err| err.to_string())
            }
            #[cfg(test)]
            Action::SimulatePanic => panic!("synthetic bridge interruption"),
        }
    }

    fn process(&mut self, action: Action) -> Outcome {
        match catch_unwind(AssertUnwindSafe(|| self.handle(action))) {
            Ok(result) => result,
            Err(_) => {
                // 部分执行的写入是否落盘需要宿主核对。丢弃解锁状态，禁止自动重放。
                self.service = None;
                Err(INTERRUPTED.into())
            }
        }
    }
}

fn start_worker() -> std::io::Result<SyncSender<Job>> {
    // 零容量通道施加背压，避免长操作期间累积大量正文和附件。
    let (sender, inbox) = mpsc::sync_channel::<Job>(0);
    thread::Builder::new()
        .name("suileaf-core".into())
        .spawn(move || {
            let mut binding = Binding::default();
            while let Ok((action, reply)) = inbox.recv() {
                let result = binding.process(action);
                if let Err(mpsc::SendError(mut lost)) = reply.send(result) {
                    match &mut lost {
                        Ok(value) => scrub(value),
                        Err(message) => message.zeroize(),
                    }
                }
            }
        })?;
    Ok(sender)
}

fn submit(worker: &SyncSender<Job>, action: Action) -> Outcome {
    let (reply, result) = mpsc::sync_channel(1);
    if let Err(mpsc::SendError((action, _))) = worker.send((action, reply)) {
        if let Action::Call(mut request) = action {
            scrub(&mut request);
        }
        return Err(OFFLINE.into());
    }
    result.recv().map_err(|_| OFFLINE.to_owned())?
}

fn dispatch(entry: Entry, input: &str) -> String {
    static WORKER: OnceLock<std::io::Result<SyncSender<Job>>> = OnceLock::new();
    let Ok(sender) = WORKER.get_or_init(start_worker) else {
        return error(OFFLINE);
    };
    let outcome = match entry.validate(input) {
        Ok(action) => submit(sender, action),
        Err(message) => return error(message),
    };
    encode(outcome)
}

fn error(message: &str) -> String {
    encode(Err(message.to_owned()))
}

fn encode(result: Outcome) -> String {
    let mut envelope = json!({"ok":result.is_ok()});
    match result {
        Ok(value) => envelope["data"] = value,
        Err(message) => envelope["error"] = Value::String(message),
    }
    let text = envelope.to_string();
    scrub(&mut envelope);
    text
}

// 只清理桥接层持有的数据。请求交给核心后由核心负责其生命周期。
fn scrub(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(array) => array.iter_mut().for_each(scrub),
        Value::Object(map) => map.values_mut().for_each(scrub),
        _ => {}
    }
}
