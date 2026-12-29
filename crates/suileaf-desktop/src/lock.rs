//! 首次建库、会话解锁、离线恢复与恢复码交接。
//! 密码派生由核心异步完成。本页只保留一次请求的令牌，离开即销毁表单和恢复码。
mod cover;
mod landscape;

use crate::theme;
use crate::ui::*;

use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};
use zeroize::Zeroizing;

const PASSWORD: &str = "vault-password";
const REPEAT: &str = "vault-confirm";
const RECOVERY: &str = "vault-code";

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Step {
    #[default]
    Unlock,
    Create,
    Reset,
    ReceiveCode,
}

impl Step {
    fn first_field(self) -> &'static str {
        match self {
            Self::Reset => RECOVERY,
            Self::Unlock | Self::Create => PASSWORD,
            Self::ReceiveCode => "",
        }
    }

    fn next_field(self, current: &str) -> Option<&'static str> {
        match (self, current) {
            (Self::Reset, RECOVERY) => Some(PASSWORD),
            (Self::Reset, PASSWORD) => Some(REPEAT),
            _ => None,
        }
    }

    // 只修剪复制恢复码时可能带入的空白。密码逐字符传给核心。
    fn request(self, password: &str, confirm: &str, code: &str) -> Result<Value> {
        if self == Self::Reset && code.trim().is_empty() {
            bail!("请输入创建笔记库时保存的恢复码");
        }
        if password.is_empty() {
            bail!("请输入主密码");
        }
        if matches!(self, Self::Create | Self::Reset) && password.chars().count() < 8 {
            bail!("主密码至少需要 8 个字符");
        }
        if self == Self::Reset && password != confirm {
            bail!("两次输入的密码不一致");
        }
        Ok(match self {
            Self::Create => json!({"op":"create", "password":password}),
            Self::Unlock => json!({"op":"unlock", "password":password}),
            Self::Reset => json!({"op":"recover", "code":code.trim(), "newPassword":password}),
            Self::ReceiveCode => bail!("此步骤无需发送密码"),
        })
    }
}

#[derive(Default)]
pub struct Lock {
    step: Step,
    pending: Option<String>,
    opening_local: bool,
    password_fallback: bool,
    code: Option<Zeroizing<String>>,
    reveal_until: Option<Instant>,
    background: cover::Background,
}

impl Lock {
    /// 窗口失去焦点时收起短暂显示的建库密码或恢复码，恢复焦点后需再次主动显示。
    pub fn conceal(&mut self) {
        self.reveal_until = None;
    }

    fn toggle_reveal(&mut self, seconds: u64) {
        let now = Instant::now();
        self.reveal_until = if self.reveal_until.is_some_and(|end| end > now) {
            None
        } else {
            Some(now + Duration::from_secs(seconds))
        };
    }

    fn switch(&mut self, ctx: &mut Ctx, step: Step) {
        ctx.clear_fields();
        ctx.focus(step.first_field());
        *self = Self {
            step,
            ..Self::default()
        };
    }

    fn local(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.pending.is_some() || ctx.status["unlocked"] == true {
            return Ok(());
        }
        if ctx.status["exists"] == true && ctx.status["autoOpen"] != true {
            bail!("请使用主密码或系统验证");
        }
        let token = format!("local-{}", uuid::Uuid::new_v4());
        ctx.start(&token, json!({"op":"openLocal"}))?;
        ctx.clear_fields();
        self.pending = Some(token);
        self.opening_local = true;
        Ok(())
    }

    fn device(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.pending.is_some() || !can_use_device(&ctx.status) {
            return Ok(());
        }
        let token = format!("system-{}", uuid::Uuid::new_v4());
        ctx.start(
            &token,
            json!({"op":"deviceUnlock","vaultId":ctx.status["vaultId"]}),
        )?;
        ctx.clear_fields();
        self.pending = Some(token);
        Ok(())
    }

    fn submit(&mut self, ctx: &mut Ctx) -> Result<()> {
        if self.step == Step::ReceiveCode || self.pending.is_some() {
            return Ok(());
        }
        self.conceal();
        let request =
            self.step
                .request(ctx.field(PASSWORD), ctx.field(REPEAT), ctx.field(RECOVERY))?;
        let token = format!("vault-{}", uuid::Uuid::new_v4());
        ctx.start(&token, request)?;
        self.pending = Some(token);
        ctx.clear_fields();
        Ok(())
    }

    fn complete(&mut self, ctx: &mut Ctx, token: &str, result: Result<Value>) -> Result<()> {
        // 在核对令牌之前接管恢复码，使迟到回执中的敏感值也能被擦除。
        let result = result.map(|mut response| {
            let code = match response.get_mut("recoveryCode").map(Value::take) {
                Some(Value::String(value)) => Some(Zeroizing::new(value)),
                _ => None,
            };
            (response, code)
        });
        if self.pending.as_deref() != Some(token) {
            return Ok(());
        }
        self.pending = None;
        if std::mem::take(&mut self.opening_local) {
            if ctx.status["exists"] == true {
                self.switch(ctx, Step::Unlock);
            }
            if result.is_err() && ctx.status["hasPassword"] == true {
                self.password_fallback = true;
            }
            let (response, _) = result?;
            if response["unlocked"] == true
                && ctx.status["unlocked"] == true
                && response["vaultId"] == ctx.status["vaultId"]
            {
                ctx.go(Route::Today);
            } else if ctx.status["exists"] == false {
                bail!("未能打开本机笔记库，请检查存储位置");
            }
            return Ok(());
        }
        ctx.focus(self.step.first_field());
        let (response, code) = result?;
        if self.step == Step::Create {
            let Some(code) = code.filter(|s| !s.is_empty()) else {
                ctx.call(json!({"op":"lock"}))?;
                self.switch(ctx, Step::Unlock);
                bail!("笔记库已创建，但没有收到恢复码。请用主密码重新解锁。");
            };
            self.switch(ctx, Step::ReceiveCode);
            self.code = Some(code);
        } else if response["unlocked"] == true {
            ctx.go(Route::Today);
        } else {
            bail!("笔记库仍处于锁定状态，请重新解锁");
        }
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, action: &str) -> Result<()> {
        match (self.step, action) {
            (_, "vault-open-local") => self.local(ctx)?,
            (Step::Unlock, "vault-password-instead") if ctx.status["hasPassword"] == true => {
                self.password_fallback = true;
                ctx.focus(PASSWORD);
            }
            (Step::Unlock, "vault-device") => self.device(ctx)?,
            (_, "vault-submit") => self.submit(ctx)?,
            (Step::Create, "vault-check-password") => {
                ctx.focus(PASSWORD);
                if !ctx.field(PASSWORD).is_empty() {
                    self.toggle_reveal(8);
                }
            }
            (Step::Create, "vault-bootstrap") => ctx.go(Route::Bootstrap),
            (Step::Unlock, "vault-reset") => self.switch(ctx, Step::Reset),
            (Step::Reset, "vault-back") => self.switch(ctx, Step::Unlock),
            (Step::ReceiveCode, "vault-reveal") => self.toggle_reveal(30),
            (Step::ReceiveCode, "vault-copy") => {
                if let Some(code) = &self.code {
                    ctx.copy(code)?;
                    ctx.toast("恢复码已复制，请妥善保存并清理系统剪贴板");
                    self.conceal();
                }
            }
            (Step::ReceiveCode, "vault-continue") => ctx.go(Route::Today),
            _ => {}
        }
        Ok(())
    }
}

impl Panel for Lock {
    fn blur(&mut self) {
        self.conceal();
    }

    fn enter(&mut self, ctx: &mut Ctx, _: Route) -> Result<()> {
        let step = if ctx.status["exists"] == false {
            Step::Create
        } else {
            Step::Unlock
        };
        self.switch(ctx, step);
        if ctx.status["autoOpen"] == true {
            ctx.focus("");
        }
        Ok(())
    }

    fn leave(&mut self, ctx: &mut Ctx) -> Result<()> {
        ctx.clear_fields();
        *self = Self::default();
        Ok(())
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        match input {
            Input::Done(token, result) => self.complete(ctx, &token, result)?,
            _ if self.pending.is_some() => {}
            Input::Action(action) => self.action(ctx, &action)?,
            Input::Down(..) | Input::Change(_) if self.step == Step::Create => self.conceal(),
            Input::Submit(id) => {
                if let Some(next) = self.step.next_field(&id) {
                    ctx.focus(next);
                } else {
                    self.submit(ctx)?;
                }
            }
            Input::Key(Key::Named(NamedKey::Escape), _) => {
                if self.step == Step::Reset {
                    self.switch(ctx, Step::Unlock);
                }
                self.conceal();
            }
            Input::Tick if self.reveal_until.is_some_and(|t| t <= Instant::now()) => {
                self.conceal();
                ctx.redraw();
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        if self.opening_local {
            // 不在自动打开期间闪现口令框或恢复码。
            return;
        }
        let (art, form) = layout(area, self.step);
        self.background.paint(ui, area, art, form);
        if self.step == Step::Create && !ui.ctx.focused(PASSWORD) {
            self.conceal();
        }
        let deadline = self.reveal_until.filter(|t| *t > Instant::now());
        if let Some(end) = deadline {
            ui.surface.schedule(end);
        }
        if self.step == Step::Unlock && ui.ctx.status["autoOpen"] == true && !self.password_fallback
        {
            heading(ui, form, "已遮挡笔记", "本机已设置为直接打开。", "notes");
            submit_button(
                ui,
                Rect::new(form.x, form.y + 162., form.w, 44.),
                "vault-open-local",
                "继续写作",
            );
            if ui.ctx.status["hasPassword"] == true {
                auxiliary(
                    ui,
                    Rect::new(form.x, form.y + 220., form.w, 32.),
                    "vault-password-instead",
                    "使用主密码",
                    "key",
                );
            }
        } else if let Some(code) = &self.code {
            recovery(ui, form, code, deadline.is_some());
        } else {
            credentials(ui, form, self.step, deadline.is_some());
        }
    }
}

// 画布全幅绘制。保留左侧日轮、小舟与落款，右侧表单居中于玻璃板内。
// 小于支持的最小宽度时把面板移至屏幕中央，防止切换屏幕期间表单越界。
fn layout(area: Rect, step: Step) -> (Rect, Rect) {
    let wide = area.w >= 840.;
    let card_w = (area.w * 0.43)
        .clamp(422., 472.)
        .min((area.w - 32.).max(1.));
    let width = (card_w - 84.).max(1.);
    let height = match step {
        Step::Unlock | Step::Create => 300.,
        Step::Reset => 490.,
        Step::ReceiveCode => 406.,
    };
    let center = if wide { 0.73 * area.w } else { area.w * 0.5 };
    let x = area.x + center - width * 0.5;
    let y = area.y + ((area.h - height) * 0.5).max(0.);
    let art_width = if wide { center - card_w * 0.5 } else { 0. };
    (
        Rect::new(area.x, area.y, art_width, area.h),
        Rect::new(x.round(), y.round(), width, height),
    )
}

fn heading(ui: &mut Ui<'_, '_>, form: Rect, title: &str, detail: &str, icon: &str) {
    let cx = form.x + form.w * 0.5;
    let badge = Rect::new(cx - 26., form.y, 52., 52.);
    cover::badge(ui, badge, icon);
    let tw = ui.width(title, 26.) + 2.;
    ui.bold(
        Rect::new(cx - tw * 0.5, form.y + 61., tw, 36.),
        title,
        26.,
        theme::ink(),
    );
    ui.center(
        Rect::new(form.x, form.y + 102., form.w, 23.),
        detail,
        14.,
        theme::muted(),
    );
}

/// 保留整个胶囊的单一命中区，箭头与图标不会抢占按钮事件。
fn submit_button(ui: &mut Ui<'_, '_>, r: Rect, id: &str, label: &str) {
    ui.primary(r, id, label);
    ui.icon(
        Rect::new(r.right() - 36., r.y + (r.h - 17.) / 2., 17., 17.),
        "arrow-right",
        WHITE,
    );
}

/// 次要链接仅在悬停时呈现轻量高亮，避免与主按钮争夺注意力。
fn auxiliary(ui: &mut Ui<'_, '_>, r: Rect, id: &str, label: &str, icon: &str) {
    let width = (ui.width(label, 13.5) + 22.).min(r.w);
    let x = r.x + (r.w - width) * 0.5;
    let target = Rect::new(x - 14., r.y, width + 28., r.h);
    ui.hit(target, id);
    if ui.hover(target) {
        let level = ui.surface.hover_level();
        ui.fill(target, theme::accent().alpha(0.075 * level), target.h / 2.);
    }
    let color = theme::accent();
    ui.icon(Rect::new(x, r.y + (r.h - 16.) / 2., 16., 16.), icon, color);
    ui.label(
        Rect::new(x + 22., r.y, width - 20., r.h),
        label,
        13.5,
        color,
    );
}

fn can_use_device(status: &Value) -> bool {
    status["deviceEnabled"] == true
        && status["deviceSupported"] == true
        && status["autoOpen"] == false
        && status["hasPassword"] == true
        && status["unlocked"] == false
}

fn device_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "使用触控 ID"
    } else {
        "Windows Hello"
    }
}

fn credentials(ui: &mut Ui<'_, '_>, form: Rect, step: Step, visible: bool) {
    let (title, hint, submit) = match step {
        Step::Create => (
            "创建笔记库",
            "设置主密码，在本机加密保存笔记。",
            "创建笔记库",
        ),
        Step::Unlock => ("解锁笔记库", "输入主密码，打开本机的笔记库。", "解锁"),
        Step::Reset => (
            "重设主密码",
            "使用离线恢复码重设主密码。单篇密码保持不变。",
            "重设密码并解锁",
        ),
        Step::ReceiveCode => return,
    };
    let r = |y, h| Rect::new(form.x, form.y + y, form.w, h);
    let icon = if step == Step::Reset { "key" } else { "lock" };
    heading(ui, form, title, hint, icon);
    let input = r(147., 44.);
    let y = match step {
        Step::Create => {
            crate::form::paint_password(ui, input, PASSWORD, "主密码，至少 8 个字符", visible);
            let (icon, tip) = if visible {
                ("eye-off", "隐藏主密码")
            } else {
                ("eye", "显示主密码 8 秒")
            };
            ui.icon_button(
                Rect::new(input.right() - 36., input.y + 6., 32., 32.),
                "vault-check-password",
                icon,
                tip,
            );
            203.
        }
        Step::Unlock => {
            ui.field(input, PASSWORD, "主密码", true);
            203.
        }
        Step::Reset => {
            let mut y = 147.;
            for (name, id, hint) in [
                ("离线恢复码", RECOVERY, "粘贴或输入完整恢复码"),
                ("新主密码", PASSWORD, "至少 8 个字符"),
                ("确认密码", REPEAT, "再输入一次"),
            ] {
                ui.bold(r(y, 20.), name, 13., theme::ink());
                ui.field(r(y + 24., 42.), id, hint, true);
                y += 82.;
            }
            y
        }
        Step::ReceiveCode => return,
    };
    if step == Step::Unlock && can_use_device(&ui.ctx.status) {
        let gap = 10.;
        let w = (form.w - gap) * 0.5;
        ui.button(
            Rect::new(form.x, form.y + y + 8., w, 44.),
            "vault-submit",
            "密码解锁",
        );
        ui.primary(
            Rect::new(form.x + w + gap, form.y + y + 8., w, 44.),
            "vault-device",
            device_label(),
        );
    } else {
        submit_button(ui, r(y + 8., 44.), "vault-submit", submit);
    }
    let (id, text, icon) = match step {
        Step::Create => ("vault-bootstrap", "从备份或 S3 恢复", "cloud"),
        Step::Unlock => ("vault-reset", "忘记主密码？使用恢复码", "key"),
        _ => ("vault-back", "返回解锁", "lock"),
    };
    auxiliary(ui, r(y + 64., 32.), id, text, icon);
}

fn recovery(ui: &mut Ui<'_, '_>, form: Rect, code: &str, visible: bool) {
    heading(
        ui,
        form,
        "保存离线恢复码",
        "忘记主密码时，凭此码可以重新打开笔记库。",
        "key",
    );
    let r = |y, h| Rect::new(form.x, form.y + y, form.w, h);
    let box_area = r(150., 56.);
    let card = if theme::dark() {
        theme::panel()
    } else {
        WHITE.alpha(0.86)
    };
    ui.fill(box_area, card, 14.);
    ui.border(box_area, theme::line(), 14.);
    if visible {
        // Base64url 编码的 32 字节随机值。用等宽字体和完整行宽显示，避免手抄漏字。
        let size = 14.;
        let measured = ui.f.measure(FontKind::Mono, size, code).max(1.);
        let adjusted = size * ((box_area.w - 16.) / measured).clamp(0.1, 1.);
        let width = ui.f.measure(FontKind::Mono, adjusted, code);
        let baseline =
            box_area.y + (box_area.h + ui.f.metrics(FontKind::Mono, adjusted).cap_height) * 0.5;
        ui.f.text(
            FontKind::Mono,
            adjusted,
            box_area.x + (box_area.w - width) * 0.5,
            baseline,
            code,
            theme::ink(),
            box_area,
        );
    } else {
        ui.center(
            box_area,
            "••••••••    ••••••••    ••••••••    ••••••••",
            14.,
            theme::muted(),
        );
    }
    let half = (form.w - 12.) / 2.;
    let (action, toggle) = if visible {
        ("隐藏恢复码", "eye-off")
    } else {
        ("显示 30 秒", "eye")
    };
    for (x, id, text, icon) in [
        (form.x, "vault-reveal", action, toggle),
        (form.x + half + 12., "vault-copy", "复制恢复码", "copy"),
    ] {
        let r = Rect::new(x, form.y + 219., half, 36.);
        ui.pill(r, id, text, false);
        ui.icon(
            Rect::new(x + 14., r.y + 10., 16., 16.),
            icon,
            theme::accent(),
        );
    }
    ui.label(
        r(279., 22.),
        "离开此页后无法再次查看，请单独妥善保管。",
        13.,
        theme::ink(),
    );
    ui.label(
        r(303., 22.),
        "恢复码无法解锁使用独立密码的笔记。",
        13.,
        theme::muted(),
    );
    submit_button(ui, r(360., 44.), "vault-continue", "已保存，开始写作");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reset_requires_confirmation_and_password_is_used_verbatim() -> Result<()> {
        let password = " 甲乙丙丁戊己庚 ";
        assert!(Step::Create.request("一二三四五六七", "", "").is_err());
        assert!(
            Step::Reset
                .request(password, password.trim(), "示例")
                .is_err()
        );
        assert_eq!(
            Step::Create.request(password, "", "")?,
            json!({"op":"create", "password":password})
        );
        assert_eq!(
            Step::Reset.request(password, password, " 示例 ")?,
            json!({"op":"recover", "newPassword":password, "code":"示例"})
        );
        assert!(Step::Reset.request(password, password, " ").is_err());
        Ok(())
    }

    #[test]
    fn enter_advances_without_accidentally_skipping_recovery() {
        assert_eq!(Step::Create.next_field(PASSWORD), None);
        assert_eq!(Step::Unlock.next_field(PASSWORD), None);
        assert_eq!(Step::Reset.next_field(RECOVERY), Some(PASSWORD));
        assert_eq!(Step::Reset.next_field(PASSWORD), Some(REPEAT));
        assert!(
            Step::ReceiveCode
                .request("example!", "example!", "")
                .is_err()
        );
    }

    #[test]
    fn password_check_expires_and_ends_on_edit_blur_or_submission() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut ctx = Ctx::new(directory.path().join("vault"))?;
        let mut panel = Lock::default();
        panel.enter(&mut ctx, Route::Lock)?;
        panel.action(&mut ctx, "vault-check-password")?;
        assert!(panel.reveal_until.is_none());
        ctx.set(PASSWORD, "abc");
        panel.action(&mut ctx, "vault-check-password")?;
        assert!(panel.reveal_until.is_some());
        panel.blur();
        assert!(panel.reveal_until.is_none());
        panel.action(&mut ctx, "vault-check-password")?;
        panel.event(&mut ctx, Input::Change(PASSWORD.into()))?;
        assert!(panel.reveal_until.is_none());
        panel.reveal_until = Some(Instant::now());
        panel.event(&mut ctx, Input::Tick)?;
        assert!(panel.reveal_until.is_none());
        panel.action(&mut ctx, "vault-check-password")?;
        assert!(
            panel
                .event(&mut ctx, Input::Submit(PASSWORD.into()))
                .is_err()
        );
        assert!(panel.reveal_until.is_none());
        panel.switch(&mut ctx, Step::Unlock);
        assert!(ctx.field(PASSWORD).is_empty());
        ctx.set(PASSWORD, "abc");
        panel.action(&mut ctx, "vault-check-password")?;
        assert!(panel.reveal_until.is_none());
        Ok(())
    }

    #[test]
    fn only_the_current_creation_receipt_can_show_a_recovery_code() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut ctx = Ctx::new(directory.path().join("vault"))?;
        let mut panel = Lock::default();
        panel.enter(&mut ctx, Route::Lock)?;
        panel.pending = Some("current".into());
        let receipt = || Ok(json!({"recoveryCode":"synthetic-for-test"}));
        panel.complete(&mut ctx, "expired", receipt())?;
        assert!(panel.code.is_none());
        assert_eq!(panel.pending.as_deref(), Some("current"));
        panel.complete(&mut ctx, "current", receipt())?;
        assert!(panel.code.is_some() && panel.reveal_until.is_none());
        panel.action(&mut ctx, "vault-reveal")?;
        assert!(panel.reveal_until.is_some());
        panel.conceal();
        assert!(panel.reveal_until.is_none());
        assert!(ctx.next.is_none());
        panel.action(&mut ctx, "vault-continue")?;
        assert_eq!(ctx.next, Some(Route::Today));
        panel.leave(&mut ctx)?;
        assert!(panel.code.is_none());
        Ok(())
    }

    #[test]
    fn form_fits_at_minimum_and_large_window_sizes() {
        for (w, h) in [(980., 680.), (1920., 1080.), (768., 520.)] {
            for step in [Step::Create, Step::Unlock, Step::Reset, Step::ReceiveCode] {
                let area = Rect::new(13., 17., w, h);
                let (art, form) = layout(area, step);
                assert!(art.right() < form.x);
                let glass = cover::glass_bounds(area, form);
                assert!(glass.x >= area.x && glass.right() <= area.right());
                assert!(glass.y >= area.y && glass.bottom() <= area.bottom());
                if w >= 980. {
                    assert!(glass.x > area.x + 0.46 * w);
                    assert!(glass.y >= 52.);
                }
                assert!(form.bottom() < area.bottom() && form.right() < area.right());
            }
        }
    }
}
