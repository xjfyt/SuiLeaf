//! 库口令与本机解锁方式。提交后销毁输入，恢复码仅在首次设置成功后短暂显示。

mod paint;
#[cfg(test)]
mod tests;

use crate::theme;
use crate::ui::*;
use anyhow::ensure;
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};
use zeroize::Zeroizing;

const CURRENT: &str = "privacy.current";
const NEW: &str = "privacy.new";
const AGAIN: &str = "privacy.again";

#[cfg(target_os = "macos")]
const DEVICE_LABEL: &str = "触控 ID";
#[cfg(target_os = "windows")]
const DEVICE_LABEL: &str = "Windows Hello";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const DEVICE_LABEL: &str = "系统验证";

pub(super) fn can_restore(status: &Value) -> bool {
    status["unlocked"] == true && status["canRestore"] == true
}

fn can_enroll(status: &Value) -> bool {
    status["deviceSupported"] == true
        && status["deviceEnabled"] != true
        && status["hasPassword"] == true
        && status["autoOpen"] == false
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Overview,
    Password,
    Local,
    Require,
    Enroll,
    Remove,
    Receipt,
}

impl Mode {
    fn allowed(self, status: &Value) -> bool {
        let protected = status["hasPassword"] == true;
        match self {
            Self::Password => status["hasPassword"].is_boolean(),
            Self::Local => protected && status["autoOpen"] == false,
            Self::Require => protected && status["autoOpen"] == true,
            Self::Enroll => can_enroll(status),
            Self::Remove => protected && status["deviceEnabled"] == true,
            _ => false,
        }
    }

    fn first_field(self, status: &Value) -> &'static str {
        if self == Self::Password && status["hasPassword"] == false {
            NEW
        } else {
            CURRENT
        }
    }

    fn request(self, ctx: &Ctx) -> Result<Value> {
        let status = &ctx.status;
        ensure!(self.allowed(status), "当前解锁方式已变化，请重新选择");
        let password = ctx.field(CURRENT);
        if self.first_field(status) == CURRENT {
            ensure!(!password.is_empty(), "请输入当前主密码");
        }
        let op = match self {
            Self::Password => {
                let new = ctx.field(NEW);
                ensure!(new.chars().count() >= 8, "新主密码至少需要 8 个字符");
                ensure!(new == ctx.field(AGAIN), "两次输入的密码不一致");
                let mut req =
                    json!({"op":"setPassword","newPassword":new,"vaultId":status["vaultId"]});
                if status["hasPassword"] == true {
                    req["password"] = json!(password);
                }
                return Ok(req);
            }
            Self::Local => "allowLocal",
            Self::Require => "requirePassword",
            Self::Enroll => "deviceEnroll",
            Self::Remove => "deviceRemove",
            _ => bail!("请重新选择解锁方式"),
        };
        Ok(json!({"op":op,"password":password,"vaultId":status["vaultId"]}))
    }
}

struct Pending {
    token: String,
    initial: bool,
}

#[derive(Default)]
pub(super) struct Privacy {
    vault_id: Value,
    mode: Mode,
    pending: Option<Pending>,
    code: Option<Zeroizing<String>>,
    reveal_until: Option<Instant>,
}

impl Privacy {
    pub(super) fn editing(&self) -> bool {
        self.mode != Mode::Overview
    }

    pub(super) fn receiving(&self) -> bool {
        self.mode == Mode::Receipt
    }

    fn in_session(&self, status: &Value) -> bool {
        status["unlocked"] == true
            && self.vault_id.as_str().is_some_and(|id| !id.is_empty())
            && self.vault_id == status["vaultId"]
    }

    fn show(&mut self, ctx: &mut Ctx, mode: Mode) {
        ctx.clear_fields();
        self.code = None;
        self.reveal_until = None;
        self.mode = mode;
        if mode.allowed(&ctx.status) {
            ctx.focus(mode.first_field(&ctx.status));
        }
        ctx.redraw();
    }

    fn start(&mut self, ctx: &mut Ctx, req: Value) -> Result<()> {
        ensure!(self.in_session(&ctx.status), "笔记库已切换，请重新打开设置");
        ensure!(self.pending.is_none(), "请等待当前操作完成");
        let token = format!("privacy-{}", uuid::Uuid::new_v4());
        ctx.start(&token, req)?;
        self.pending = Some(Pending {
            token,
            initial: ctx.status["hasPassword"] == false,
        });
        ctx.clear_fields();
        Ok(())
    }

    pub(super) fn prepare_restore(&mut self, ctx: &mut Ctx) -> Result<()> {
        ensure!(
            !self.editing() && can_restore(&ctx.status),
            "只能在空白笔记库中恢复"
        );
        self.start(ctx, json!({"op":"prepareRestore","vaultId":self.vault_id}))
    }

    fn complete(&mut self, ctx: &mut Ctx, token: &str, reply: Result<Value>) -> Result<()> {
        // 恢复码绝不进入共享状态。过期的回执也先接管并擦除敏感值。
        let reply = reply.map(|mut status| {
            let code = match status
                .as_object_mut()
                .and_then(|obj| obj.remove("recoveryCode"))
            {
                Some(Value::String(raw)) => Some(Zeroizing::new(raw)),
                _ => None,
            };
            (status, code)
        });
        let Some(pending) = self.pending.as_ref().filter(|p| p.token == token) else {
            return Ok(());
        };
        let initial = pending.initial;
        self.pending = None;
        if self.mode != Mode::Overview && !self.in_session(&ctx.status) {
            self.show(ctx, Mode::Overview);
            bail!("笔记库已切换，请重新打开设置");
        }
        let (status, code) = match reply {
            Ok(data) => data,
            Err(err) => {
                if self.mode.allowed(&ctx.status) {
                    ctx.focus(self.mode.first_field(&ctx.status));
                }
                return Err(err);
            }
        };
        if self.mode == Mode::Overview {
            // 只有 prepareRestore 从概览发起。成功后旧空库已安全移出，不再携带旧库 ID。
            ensure!(
                status["exists"] == false
                    && status["unlocked"] == false
                    && (self.in_session(&ctx.status)
                        || (ctx.status["unlocked"] == false && ctx.status["exists"] == false)),
                "笔记库状态已变化，请重新检查恢复条件"
            );
            ctx.status = status;
            ctx.go(Route::Bootstrap);
            return Ok(());
        }
        ensure!(
            self.in_session(&status) && status["hasPassword"] == true,
            "未能确认笔记库状态，请重新检查解锁方式"
        );
        ctx.status = status;
        if self.mode == Mode::Password && initial {
            let Some(code) = code.filter(|c| !c.is_empty()) else {
                self.show(ctx, Mode::Overview);
                bail!("主密码已设置，但未收到恢复码，请妥善保存主密码");
            };
            self.show(ctx, Mode::Receipt);
            self.code = Some(code);
        } else {
            let text = match self.mode {
                Mode::Password => "主密码已更改",
                Mode::Require if ctx.status["autoOpen"] == false => "已关闭本机免密打开",
                Mode::Local if ctx.status["autoOpen"] == true => "本机将自动打开笔记库",
                Mode::Enroll if ctx.status["deviceEnabled"] == true => "已开启系统验证",
                Mode::Remove if ctx.status["deviceEnabled"] == false => "已关闭系统验证",
                _ => bail!("未能确认本机解锁方式，请重新检查设置"),
            };
            self.show(ctx, Mode::Overview);
            if ctx.status["deviceCleanupFailed"] == true {
                ctx.error("主密码已更改，旧系统凭据未能移除。请关闭后重新开启系统验证。");
            } else {
                ctx.toast(text);
            }
        }
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        ensure!(self.in_session(&ctx.status), "请重新打开笔记库");
        if self.receiving() {
            match id {
                "privacy.reveal" => {
                    self.reveal_until = if self.visible() {
                        None
                    } else {
                        Some(Instant::now() + Duration::from_secs(30))
                    };
                }
                "privacy.copy" => {
                    self.blur();
                    if let Some(code) = &self.code {
                        ctx.copy(code)?;
                        ctx.toast("已复制恢复码，请妥善保存并清理系统剪贴板");
                    }
                }
                "privacy.saved" => self.show(ctx, Mode::Overview),
                _ => {}
            }
        } else if self.editing() {
            match id {
                "privacy.submit" => {
                    let req = self.mode.request(ctx)?;
                    self.start(ctx, req)?;
                }
                "privacy.cancel" => self.show(ctx, Mode::Overview),
                _ => {}
            }
        } else {
            let mode = match id {
                "privacy.password" => Mode::Password,
                "privacy.local" => Mode::Local,
                "privacy.require" => Mode::Require,
                "privacy.enroll" => Mode::Enroll,
                "privacy.remove" => Mode::Remove,
                _ => return Ok(()),
            };
            ensure!(mode.allowed(&ctx.status), "当前解锁方式不可用");
            self.show(ctx, mode);
        }
        Ok(())
    }

    fn visible(&self) -> bool {
        self.reveal_until.is_some_and(|end| end > Instant::now())
    }
}

impl Panel for Privacy {
    fn enter(&mut self, ctx: &mut Ctx, _: Route) -> Result<()> {
        self.vault_id = ctx.status["vaultId"].clone();
        self.show(ctx, Mode::Overview);
        Ok(())
    }

    fn blur(&mut self) {
        self.reveal_until = None;
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        self.blur();
        ensure!(self.pending.is_none(), "请等待当前操作完成");
        ensure!(!self.receiving(), "请先离线保存恢复码，再确认已妥善保存");
        *self = Self::default();
        ctx.clear_fields();
        Ok(())
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        match input {
            Input::Done(token, reply) => self.complete(ctx, &token, reply)?,
            _ if self.pending.is_some() => {}
            _ if !self.in_session(&ctx.status) => self.show(ctx, Mode::Overview),
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Submit(id) if self.mode.allowed(&ctx.status) => match (self.mode, id.as_str()) {
                (Mode::Password, CURRENT) => ctx.focus(NEW),
                (Mode::Password, NEW) => ctx.focus(AGAIN),
                (Mode::Password, AGAIN) | (_, CURRENT) => self.action(ctx, "privacy.submit")?,
                _ => {}
            },
            Input::Key(Key::Named(NamedKey::Escape), _) if self.receiving() => self.blur(),
            Input::Key(Key::Named(NamedKey::Escape), _) => self.show(ctx, Mode::Overview),
            Input::Tick if self.reveal_until.is_some() && !self.visible() => {
                self.blur();
                ctx.redraw();
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if !self.in_session(&ui.ctx.status) {
            ui.center(area, "请重新打开笔记库", 15., theme::muted());
            return;
        }
        let reveal = self.visible();
        if let Some(end) = self.reveal_until.filter(|_| reveal) {
            ui.surface.schedule(end);
        }
        let code = self.code.as_ref().filter(|_| reveal).map(|s| s.as_str());
        paint::draw(ui, area, self.mode, code, reveal);
    }
}
