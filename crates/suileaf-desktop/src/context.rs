//! 核心服务在独立线程中串行运行。每个长操作拥有专属的单次响应通道。
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use arboard::Clipboard;
use serde_json::{Value, json};
use suileaf_core::Service;
use winit::keyboard::ModifiersState;

use crate::form::Form;
use crate::ui::{Input, Rect, Route};

pub struct IconRequest {
    // 隐式笔记本和未保存的文档都没有 id。显式携带目录，避免将图标写到当前草稿。
    pub notebook: Option<String>,
    pub id: String,
    pub rev: String,
    pub icon: String,
    pub anchor: Rect,
}

struct Call {
    request: Value,
    tx: Sender<Result<Value>>,
}

struct Pending {
    token: String,
    generation: u64,
    started: Instant,
    changes_tree: bool,
    reply: Receiver<Result<Value>>,
}

pub struct Notice {
    pub text: String,
    pub expires: Instant,
    pub error: bool,
}

pub struct Ctx {
    sender: Sender<Call>,
    pending: Option<Pending>,
    clipboard: Option<Clipboard>,
    generation: u64,
    pub status: Value,
    pub mods: ModifiersState,
    pub form: Form,
    pub notice: Option<Notice>,
    pub next: Option<Route>,
    pub dirty: bool,
    pub check_status: bool,
    pub sidebar_dirty: bool,
    pub open_note_id: Option<String>,
    pub icon_request: Option<IconRequest>,
    pub return_note: Option<String>,
}

impl Ctx {
    pub fn new(path: PathBuf) -> Result<Self> {
        let (sender, requests) = mpsc::channel::<Call>();
        thread::Builder::new()
            .name("suileaf-service".into())
            .spawn(move || {
                let mut service = Service::new(path);
                let mut auth = crate::credentials::Device::default();
                while let Ok(call) = requests.recv() {
                    let result = auth.dispatch(&mut service, call.request);
                    let _ = call.tx.send(result);
                }
            })
            .context("无法启动本机存储服务")?;
        let mut ctx = Self {
            sender,
            pending: None,
            clipboard: None,
            generation: 0,
            mods: ModifiersState::empty(),
            status: Value::Null,
            form: Form::default(),
            notice: None,
            next: None,
            dirty: true,
            check_status: false,
            sidebar_dirty: true,
            open_note_id: None,
            icon_request: None,
            return_note: None,
        };
        ctx.refresh(false)?;
        let appearance = ctx.call(json!({"op":"appearance"}))?;
        ctx.apply_appearance(&appearance);
        Ok(ctx)
    }

    pub fn apply_appearance(&mut self, settings: &Value) {
        crate::theme::configure(settings);
        self.redraw();
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    // 搜索使用独立的只读回执，输入和关闭无需等待。写入操作仍使用 start。
    pub(crate) fn quick_find(
        &self,
        vault: &str,
        query: &str,
        scope: &str,
    ) -> Result<Receiver<Result<Value>>> {
        self.request(json!({"op":"quickFind","vaultId":vault,"query":query,"scope":scope}))
    }

    pub(crate) fn request(&self, request: Value) -> Result<Receiver<Result<Value>>> {
        ensure!(!self.busy(), "请等待当前任务结束");
        let (tx, rx) = mpsc::channel();
        self.sender
            .send(Call { request, tx })
            .map_err(|_| anyhow!("本机服务已退出，请先保留未保存的内容"))?;
        Ok(rx)
    }

    pub fn call(&mut self, request: Value) -> Result<Value> {
        let changed = matches!(
            request["op"].as_str(),
            Some(
                "save"
                    | "createDailyLink"
                    | "setDailyTemplate"
                    | "delete"
                    | "restore"
                    | "protect"
                    | "resolve"
                    | "configure"
                    | "sync"
                    | "createNotebook"
                    | "renameNotebook"
                    | "moveTree"
                    | "setNotebookIcon"
                    | "csvImport"
            )
        );
        let result = self
            .request(request)?
            .recv()
            .context("未收到本机服务回执")??;
        self.check_status |= changed;
        self.sidebar_dirty |= changed;
        Ok(result)
    }

    pub fn start(&mut self, token: &str, request: Value) -> Result<()> {
        let changes_tree = matches!(
            request["op"].as_str(),
            Some(
                "create"
                    | "openLocal"
                    | "deviceUnlock"
                    | "unlock"
                    | "bootstrap"
                    | "restoreBackup"
                    | "recover"
                    | "save"
                    | "protect"
                    | "restore"
                    | "delete"
                    | "trashTree"
                    | "moveTree"
                    | "undoTrash"
                    | "resolve"
                    | "import"
                    | "csvImport"
            )
        );
        let reply = self.request(request)?;
        self.pending = Some(Pending {
            changes_tree,
            token: token.into(),
            generation: self.generation,
            started: Instant::now(),
            reply,
        });
        Ok(())
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn show_progress(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.started.elapsed() >= Duration::from_millis(220))
    }

    pub fn poll(&mut self) -> Option<Input> {
        let current = self.pending.as_ref()?;
        let result = match current.reply.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow!("没有收到处理结果，请检查本机状态")),
        };
        let done = self.pending.take()?;
        if done.generation != self.generation {
            return None;
        }
        self.check_status = true;
        self.sidebar_dirty |= done.changes_tree;
        Some(Input::Done(done.token, result))
    }

    pub fn refresh(&mut self, automatic: bool) -> Result<()> {
        let updated = self.call(json!({"op":if automatic {"tick"} else {"status"}}))?;
        if updated != self.status {
            self.sidebar_dirty |= self.status["lastSync"] != updated["lastSync"]
                || self.status["vaultId"] != updated["vaultId"];
            self.status = updated;
            self.redraw();
        }
        self.check_status = false;
        Ok(())
    }

    pub fn pick_icon(&mut self, id: &str, rev: &str, icon: &str, anchor: Rect) {
        self.icon_request = Some(IconRequest {
            notebook: None,
            id: id.to_owned(),
            rev: rev.to_owned(),
            icon: icon.to_owned(),
            anchor,
        });
        self.redraw();
    }

    pub fn pick_notebook_icon(
        &mut self,
        path: String,
        id: String,
        rev: String,
        icon: String,
        anchor: Rect,
    ) {
        self.icon_request = Some(IconRequest {
            notebook: Some(path),
            id,
            rev,
            icon,
            anchor,
        });
        self.redraw();
    }

    pub fn reset(&mut self) {
        self.icon_request = None;
        self.generation = self.generation.wrapping_add(1);
        self.form.clear_fields();
        self.notice = None;
        self.next = None;
        self.redraw();
    }

    pub fn go(&mut self, route: Route) {
        self.next = Some(route);
    }

    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            expires: Instant::now() + Duration::from_secs(4),
            error: false,
        });
        self.redraw();
    }

    pub fn error(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            expires: Instant::now() + Duration::from_secs(10),
            error: true,
        });
        self.redraw();
    }

    pub fn field(&self, id: &str) -> &str {
        self.form.field(id)
    }

    pub fn set(&mut self, id: &str, value: impl Into<String>) {
        self.form.set(id, value);
        self.redraw();
    }

    pub fn focus(&mut self, id: &str) {
        self.form.focus(id);
        self.redraw();
    }

    pub fn focused(&self, id: &str) -> bool {
        self.form.focused(id)
    }

    pub fn clear_fields(&mut self) {
        self.form.clear_fields();
        self.redraw();
    }

    fn clipboard(&mut self) -> Result<&mut Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Some(Clipboard::new().context("剪贴板不可用")?);
        }
        self.clipboard.as_mut().context("无法连接剪贴板")
    }

    pub fn copy(&mut self, text: &str) -> Result<()> {
        self.clipboard()?.set_text(text).context("写入剪贴板失败")
    }

    pub fn paste(&mut self) -> Result<String> {
        self.clipboard()?.get_text().context("剪贴板没有可用文本")
    }
}
