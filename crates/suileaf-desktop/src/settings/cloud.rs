//! 桶与凭据只在明确授权的操作中使用。目录或收件主机变化后不沿用旧密钥。

use crate::theme;
use crate::ui::*;
use chrono::{DateTime, Local};

const KEYS: [&str; 4] = ["endpoint", "region", "bucket", "prefix"];
const ACCESS: &str = "s3.access";
const SECRET: &str = "s3.secret";
const PASSWORD: &str = "s3.password";

#[derive(Default)]
pub(super) struct Cloud {
    restore: bool,
    vault_id: Option<String>,
    editing: bool,
    saved: Option<Value>,
    auto: bool,
    path_style: bool,
    verified: bool,
    forgetting: bool,
}

fn same_destination(previous: &Value, current: &Value) -> bool {
    KEYS.into_iter()
        .all(|k| previous[k].is_string() && previous[k] == current[k])
        && previous["pathStyle"].is_boolean()
        && previous["pathStyle"] == current["pathStyle"]
}

fn last_check(status: &Value) -> String {
    let Some(when) = status["lastSync"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
    else {
        return "尚未确认过云端版本".into();
    };
    format!(
        "上次确认　{}",
        when.with_timezone(&Local).format("%Y-%m-%d %H:%M")
    )
}

fn overview(status: &Value) -> (String, String, Color) {
    let waiting = status["pending"].as_u64().unwrap_or(0);
    let conflicts = status["conflicts"].as_u64().unwrap_or(0);
    if status["configured"] != true {
        return (
            "仅在本机保存".into(),
            "请为当前笔记库分配独立的 S3 存储前缀，避免与现有目录混用。".into(),
            theme::ink(),
        );
    }
    if status["syncing"] == true {
        return (
            "正在同步".into(),
            format!("待上传 {waiting} 项　{}", last_check(status)),
            theme::accent(),
        );
    }
    if let Some(error) = status["syncError"].as_str().filter(|s| !s.is_empty()) {
        return (
            format!("同步未完成　待上传 {waiting} 项"),
            error.into(),
            theme::red(),
        );
    }
    let title = if conflicts > 0 {
        format!("{conflicts} 项冲突待核对")
    } else if waiting > 0 {
        format!("{waiting} 项改动待上传")
    } else if status["lastSync"].is_string() {
        "云端已确认".into()
    } else {
        "等待首次同步".into()
    };
    let detail = if conflicts > 0 && waiting > 0 {
        format!("待上传 {waiting} 项　{}", last_check(status))
    } else if status["lastSync"].is_string() {
        last_check(status)
    } else if status["autoSync"] == true {
        "已保存连接，前台将自动核对云端版本。".into()
    } else {
        "已保存连接，点击「立即同步」开始核对。".into()
    };
    (
        title,
        detail,
        if conflicts > 0 {
            theme::gold()
        } else {
            theme::accent()
        },
    )
}

impl Cloud {
    pub(super) fn disconnecting(&self) -> bool {
        self.forgetting || self.editing
    }

    fn active_profile(&self, ctx: &Ctx) -> bool {
        self.saved
            .as_ref()
            .and_then(|config| config["syncRevision"].as_str())
            == ctx.status["syncRevision"].as_str()
    }

    fn scoped(&self, op: &str) -> Value {
        json!({
            "op": op, "vaultId": self.vault_id,
            "syncRevision": self.saved.as_ref().and_then(|cfg| cfg["syncRevision"].as_str())
        })
    }

    fn needs_password(&self, ctx: &Ctx) -> bool {
        !self.restore && ctx.status["hasPassword"] == false
    }

    fn reset(&mut self, ctx: &mut Ctx, restore: bool) -> Result<()> {
        *self = Self {
            restore,
            vault_id: ctx.status["vaultId"].as_str().map(str::to_owned),
            path_style: true,
            ..Default::default()
        };
        ctx.clear_fields();
        if self.needs_password(ctx) {
            return Ok(());
        }
        if !restore && ctx.status["configured"] == true {
            let config = ctx.call(json!({"op":"syncConfig"}))?;
            if config["syncRevision"] != ctx.status["syncRevision"] {
                bail!("同步设置已变化，请重新打开设备同步");
            }
            self.path_style = config["pathStyle"].as_bool().unwrap_or(true);
            self.auto = config["autoSync"] == true;
            self.saved = Some(config);
        } else {
            ctx.set("region", "us-east-1");
            ctx.set("prefix", "suileaf");
        }
        Ok(())
    }

    fn destination(&self, ctx: &Ctx) -> Value {
        json!({
            "endpoint": ctx.field("endpoint").trim(),
            "region": ctx.field("region").trim(),
            "bucket": ctx.field("bucket").trim(),
            "prefix": ctx.field("prefix").trim(),
            "pathStyle": self.path_style,
            "autoSync": self.auto
        })
    }

    fn reuse(&self, ctx: &Ctx) -> bool {
        self.saved
            .as_ref()
            .is_some_and(|saved| same_destination(saved, &self.destination(ctx)))
            && ctx.field(ACCESS).is_empty()
            && ctx.field(SECRET).is_empty()
    }

    fn forget_secrets(&mut self, ctx: &mut Ctx) {
        self.verified = false;
        ctx.set(ACCESS, "");
        ctx.set(SECRET, "");
    }

    fn request(&mut self, ctx: &mut Ctx, op: &str) -> Result<()> {
        if self.restore && ctx.status["exists"] == true {
            bail!("当前设备已有笔记库，请返回登录");
        }
        if op == "bootstrap" && ctx.field(PASSWORD).is_empty() {
            ctx.focus(PASSWORD);
            bail!("请输入原笔记库主密码");
        }
        let mut config = self.destination(ctx);
        for key in KEYS {
            if config[key] == "" {
                ctx.focus(key);
                bail!("请填写 S3 服务地址、区域、桶名与前缀");
            }
        }
        if !ctx.field("endpoint").trim().starts_with("https://") {
            ctx.focus("endpoint");
            bail!("服务端点必须使用 HTTPS");
        }

        // 编辑连接时，只有同一目标可以沿用本机凭据。
        if op != "configure" || !self.reuse(ctx) {
            if ctx.field(ACCESS).trim().is_empty() || ctx.field(SECRET).is_empty() {
                ctx.focus(if ctx.field(ACCESS).trim().is_empty() {
                    ACCESS
                } else {
                    SECRET
                });
                bail!("请同时填写 Access Key 与 Secret Key");
            }
            if op == "configure" && !self.verified {
                bail!("请先验证新配置的读写权限");
            }
            config["accessKey"] = ctx.field(ACCESS).trim().into();
            config["secretKey"] = ctx.field(SECRET).into();
        }
        let mut request = if op == "configure" {
            self.scoped(op)
        } else {
            json!({"op": op})
        };
        request["config"] = config;
        if op == "bootstrap" {
            request["password"] = ctx.field(PASSWORD).into();
            ctx.set(PASSWORD, "");
        }
        self.forgetting = false;
        ctx.focus("");
        ctx.start(op, request)
    }

    fn completed(&mut self, ctx: &mut Ctx, op: &str, reply: Result<Value>) -> Result<()> {
        match op {
            "probe" => {
                self.verified = false;
                let result = reply?;
                if result["ok"] != true || result["conditionalWrites"] != true {
                    bail!("服务端未通过条件写入验证，请检查权限与兼容性");
                }
                self.verified = true;
                ctx.toast("读写验证通过");
            }
            "bootstrap" if self.restore => {
                let status = reply?;
                self.forget_secrets(ctx);
                if status["unlocked"] != true {
                    bail!("请核对笔记库恢复状态并重新解锁");
                }
                ctx.status = status;
                ctx.go(Route::Today);
            }
            "configure" | "clearSync" | "setAutoSync" if !self.restore => {
                let status = reply?;
                // Shell 在分发前已读取当前库。迟到的回执不能覆盖较新的开关。
                if status["unlocked"] != true
                    || status["vaultId"] != ctx.status["vaultId"]
                    || status["syncRevision"] != ctx.status["syncRevision"]
                {
                    ctx.clear_fields();
                    *self = Self::default();
                    bail!("同步设置已变化，请重新打开设备同步");
                }
                self.reset(ctx, false)?;
                ctx.toast(match op {
                    "configure" => "同步设置已保存",
                    "clearSync" => "本机已断开同步",
                    _ if self.auto => "已开启自动同步",
                    _ => "已切换为手动同步",
                });
            }
            "sync" if !self.restore => {
                // 状态已由会话统一读取。不要用较早的启动回执覆盖完成状态。
                reply?;
            }
            _ => bail!("同步请求已失效，请重新打开设置"),
        }
        Ok(())
    }

    fn connected_action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        if self.forgetting {
            match id {
                "s3.cancel" => self.forgetting = false,
                "s3.confirm" => {
                    self.forgetting = false;
                    ctx.start("clearSync", self.scoped("clearSync"))?;
                }
                _ => {}
            }
            return Ok(());
        }
        if ctx.status["syncing"] == true {
            bail!("请等待本次同步结束");
        }
        match id {
            "s3.auto" => {
                let mut request = self.scoped("setAutoSync");
                request["autoSync"] = json!(!self.auto);
                // 以核心返回的已保存状态为准，失败时保持原开关位置。
                ctx.start("setAutoSync", request)?;
            }
            "s3.now" => ctx.start("sync", json!({"op":"sync"}))?,
            "s3.edit" => {
                if let Some(config) = &self.saved {
                    ctx.clear_fields();
                    for key in KEYS {
                        ctx.set(key, config[key].as_str().unwrap_or(""));
                    }
                    self.editing = true;
                }
            }
            "s3.forget" => self.forgetting = true,
            _ => {}
        }
        Ok(())
    }

    fn action(&mut self, ctx: &mut Ctx, id: &str) -> Result<()> {
        if self.saved.is_some() && !self.editing {
            return self.connected_action(ctx, id);
        }
        match id {
            "s3.style" => {
                self.path_style = !self.path_style;
                self.forget_secrets(ctx);
                self.recheck_target(ctx);
            }
            "s3.auto" => self.auto = !self.auto,
            "s3.verify" if !self.restore => {
                self.verified = false;
                self.request(ctx, "probe")?;
            }
            "s3.save" if !self.restore => self.request(ctx, "configure")?,
            "s3.connect" if self.restore => self.request(ctx, "bootstrap")?,
            "s3.reset" => self.reset(ctx, self.restore)?,
            _ => {}
        }
        Ok(())
    }

    fn recheck_target(&mut self, ctx: &Ctx) {
        if let Some(saved) = &self.saved {
            // 新目标需要重新同意自动上传，返回原目标时保留原先的选择。
            self.auto =
                same_destination(saved, &self.destination(ctx)) && saved["autoSync"] == true;
        }
    }
}

impl Panel for Cloud {
    fn enter(&mut self, ctx: &mut Ctx, route: Route) -> Result<()> {
        self.reset(ctx, route == Route::Bootstrap)
    }

    fn event(&mut self, ctx: &mut Ctx, input: Input) -> Result<()> {
        if self.needs_password(ctx) {
            // 旧窗口的命中或异步回执都不能恢复凭据、重新发起同步或覆盖当前状态。
            if matches!(&input, Input::Action(id) if id.starts_with("s3."))
                || matches!(&input, Input::Done(..))
            {
                self.reset(ctx, false)?;
                bail!("请先在「隐私与解锁」设置主密码，再开启同步");
            }
            return Ok(());
        }
        let completed_change = matches!(&input, Input::Done(op, Ok(_))
            if matches!(op.as_str(), "configure" | "clearSync" | "setAutoSync"));
        if !self.restore
            && ((self.vault_id.is_some() && ctx.status["unlocked"] != true)
                || self.vault_id.as_deref() != ctx.status["vaultId"].as_str()
                || (!completed_change && !self.active_profile(ctx)))
        {
            ctx.clear_fields();
            *self = Self::default();
            if matches!(input, Input::Tick) {
                return Ok(());
            }
            bail!("笔记库或同步配置已变化，请重新打开设备同步");
        }
        match input {
            Input::Action(id) => self.action(ctx, &id)?,
            Input::Done(op, reply) => self.completed(ctx, &op, reply)?,
            Input::Key(winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape), _) => {
                if self.editing {
                    self.reset(ctx, false)?;
                }
                self.forgetting = false;
            }
            Input::Change(id) => {
                self.forgetting = false;
                if KEYS.contains(&id.as_str()) {
                    self.forget_secrets(ctx);
                    self.recheck_target(ctx);
                } else if id != PASSWORD {
                    self.verified = false;
                }
            }
            Input::Submit(id) => {
                let fields = [
                    "endpoint", "region", "bucket", "prefix", ACCESS, SECRET, PASSWORD,
                ];
                let next = fields
                    .iter()
                    .position(|item| *item == id)
                    .and_then(|i| fields.get(i + 1));
                ctx.focus(
                    next.copied()
                        .filter(|n| *n != PASSWORD || self.restore)
                        .unwrap_or(""),
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect) {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(area.x + x, area.y + y, w, h);
        let w = area.w;
        if self.needs_password(ui.ctx) {
            ui.glass(r(0., 0., w, 108.), 20.);
            super::badge(ui, r(18., 31., 46., 46.), "cloud", theme::accent());
            ui.bold(
                r(80., 25., w - 225., 26.),
                "同步前请先设置主密码",
                16.,
                theme::ink(),
            );
            ui.label(
                r(80., 55., w - 225., 25.),
                "在其他设备上打开云端笔记库时需要主密码。",
                13.,
                theme::muted(),
            );
            ui.primary(r(w - 130., 36., 110., 36.), "prefs.privacy", "隐私与解锁");
            if super::privacy::can_restore(&ui.ctx.status) {
                super::archive::restore_link(ui, r(0., 124., w, 36.));
            }
            return;
        }
        // 小窗口保留全部表单与底部确认区，大窗口把余量分给行距。
        let gap = ((area.h - 494.) / 8.).clamp(0., 6.);
        let status_h = 72. + gap;
        let top = status_h + 14. + gap;
        let first = top + 12. + gap;
        let spacing = 70. + gap;
        let extra = first + 2. * spacing + 72.;
        let line = extra + if self.restore { 50. } else { 0. };
        let bottom = line + 52. + gap;
        let half = (w - 60.) / 2.;
        let configured = self.saved.is_some();
        let syncing = ui.ctx.status["syncing"] == true;
        let failed = configured
            && !syncing
            && ui.ctx.status["syncError"]
                .as_str()
                .is_some_and(|s| !s.is_empty());

        ui.glass(r(0., 0., w, status_h), 20.);
        let (title, detail, tone) = if self.restore {
            (
                "连接已有云端笔记库".into(),
                "填写与原设备相同的存储桶和前缀，解锁后同步云端数据。".into(),
                theme::ink(),
            )
        } else {
            overview(&ui.ctx.status)
        };
        let (icon, tint) = if failed {
            ("alert", theme::red())
        } else {
            ("cloud", theme::accent())
        };
        super::badge(ui, r(18., status_h / 2. - 22., 44., 44.), icon, tint);
        let available = if configured && !self.editing && !syncing && !self.forgetting {
            ui.button(
                r(w - 128., status_h / 2. - 17., 110., 34.),
                "s3.now",
                "立即同步",
            );
            w - 220.
        } else {
            w - 96.
        };
        ui.bold(
            r(76., status_h / 2. - 25., available, 25.),
            &title,
            16.,
            tone,
        );
        ui.label(
            r(76., status_h / 2. + 1., available, 24.),
            &detail,
            13.,
            theme::muted(),
        );

        if configured && !self.editing {
            self.connected_view(ui, r(0., top, w, area.h - top), syncing);
            return;
        }
        ui.glass(r(0., top, w, bottom - top), 20.);
        let reuse = self.reuse(ui.ctx);
        let hint = if reuse {
            "留空沿用当前凭据"
        } else {
            "输入凭据"
        };
        let fields = [
            ("endpoint", "服务端点", "https://s3.example.com", false),
            ("region", "区域", "us-east-1", false),
            ("bucket", "存储桶", "bucket", false),
            ("prefix", "专用前缀", "suileaf", false),
            (ACCESS, "Access Key", hint, true),
            (SECRET, "Secret Key", hint, true),
        ];
        for (i, (id, name, placeholder, secret)) in fields.iter().enumerate() {
            let x = 20. + (i % 2) as f32 * (half + 20.);
            let y = first + spacing * (i / 2) as f32;
            ui.label(r(x + 2., y, half - 4., 19.), name, 13., theme::ink());
            ui.field(r(x, y + 23., half, 36.), id, placeholder, *secret);
        }
        if self.restore {
            ui.label(r(22., extra, 108., 36.), "笔记库主密码", 13., theme::ink());
            ui.field(
                r(132., extra, w - 152., 36.),
                PASSWORD,
                "输入原笔记库主密码",
                true,
            );
        }
        ui.fill(r(20., line, w - 40., 1.), theme::line(), 0.);
        let switches = |x| r(x, line + 6., half, 40. + gap);
        toggle(ui, switches(20.), "s3.style", "路径式访问", self.path_style);
        toggle(
            ui,
            switches(40. + half),
            "s3.auto",
            if self.restore {
                "恢复后自动同步"
            } else {
                "保存后自动同步"
            },
            self.auto,
        );

        let (icon, hint, tone) = if self.restore {
            (
                "lock",
                "恢复将读取原云端目录。凭据仅保存在本机加密库内。",
                theme::muted(),
            )
        } else if self.verified {
            (
                "check",
                "读写验证已通过。请核对存储目标后保存设置。",
                theme::accent(),
            )
        } else if reuse {
            (
                "lock",
                "沿用本机凭据可留空。更换凭据后请重新验证。",
                theme::muted(),
            )
        } else {
            (
                "lock",
                "验证会在专用前缀下写入测试对象。凭据仅保存在本机加密库内。",
                theme::muted(),
            )
        };
        ui.icon(r(6., bottom + 12., 16., 16.), icon, tone);
        ui.label(r(30., bottom + 8., w - 36., 24.), hint, 13., tone);
        let y = bottom + 42. + gap;
        let reset_x = if self.restore { w - 224. } else { w - 329. };
        ui.pill(
            r(reset_x, y, 76., 36.),
            "s3.reset",
            if self.editing { "取消" } else { "重置" },
            false,
        );
        if self.restore {
            ui.primary(r(w - 134., y, 134., 36.), "s3.connect", "恢复并同步");
        } else {
            let verify = r(w - 240., y, 114., 36.);
            let save = r(w - 114., y, 114., 36.);
            if self.verified || reuse {
                ui.button(verify, "s3.verify", "验证读写");
                ui.primary(save, "s3.save", "保存设置");
            } else {
                ui.primary(verify, "s3.verify", "验证读写");
                ui.button(save, "s3.save", "保存设置");
            }
        }
    }
}

impl Cloud {
    fn connected_view(&self, ui: &mut Ui<'_, '_>, area: Rect, syncing: bool) {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(area.x + x, area.y + y, w, h);
        let w = area.w;
        let enabled = !syncing && !self.forgetting;
        ui.glass(r(0., 0., w, 84.), 20.);
        let switch = r(14., 8., w - 28., 68.);
        if enabled && ui.hover(switch) {
            ui.fill(switch, theme::accent().alpha(0.06), 14.);
        }
        ui.bold(r(22., 15., w - 100., 26.), "自动同步", 15., theme::ink());
        ui.label(
            r(22., 42., w - 100., 24.),
            if syncing {
                "本次同步结束后即可切换。"
            } else if self.auto {
                "在前台定期核对云端，离线时保留本机改动。"
            } else {
                "开启后，前台自动上传本机改动并接收其他设备的更新。"
            },
            13.,
            theme::muted(),
        );
        draw_switch(ui, switch.inset(8., 0.), self.auto, enabled, 1);
        if enabled {
            ui.hit(switch, "s3.auto");
        }

        ui.glass(r(0., 98., w, 84.), 20.);
        ui.bold(r(22., 113., w - 180., 26.), "S3 连接", 15., theme::ink());
        let config = self.saved.as_ref().expect("已连接状态应有配置");
        let address = format!(
            "{} / {}",
            config["bucket"].as_str().unwrap_or(""),
            config["prefix"].as_str().unwrap_or("")
        );
        ui.label(r(22., 140., w - 180., 24.), &address, 13., theme::muted());
        if enabled {
            ui.button(r(w - 128., 123., 110., 34.), "s3.edit", "编辑连接");
        }
        if self.forgetting {
            ui.label(
                r(6., 204., w - 225., 36.),
                "移除本机凭据并停止同步？云端数据保留。",
                14.,
                theme::red(),
            );
            ui.button(r(w - 207., 204., 112., 36.), "s3.confirm", "确认断开");
            ui.button(r(w - 84., 204., 84., 36.), "s3.cancel", "取消");
        } else if enabled {
            ui.button(r(0., 204., 108., 36.), "s3.forget", "断开同步");
        }
    }
}

fn toggle(ui: &mut Ui<'_, '_>, r: Rect, id: &str, title: &str, on: bool) {
    if ui.hover(r) {
        ui.fill(
            r,
            theme::accent().alpha(if theme::dark() { 0.11 } else { 0.06 }),
            12.,
        );
    }
    ui.label(
        Rect::new(r.x + 2., r.y, r.w - 50., r.h),
        title,
        14.,
        theme::ink(),
    );
    draw_switch(ui, r, on, true, if id == "s3.auto" { 1 } else { 2 });
    ui.hit(r, id);
}

fn draw_switch(ui: &mut Ui<'_, '_>, r: Rect, on: bool, enabled: bool, slot: usize) {
    let x = r.right() - 38.;
    let y = r.y + (r.h - 22.) / 2.;
    let track = Rect::new(x, y, 38., 22.);
    let track_color = if on {
        theme::accent()
    } else if ui.surface.increased_contrast {
        theme::muted()
    } else {
        theme::muted().alpha(if theme::dark() { 0.48 } else { 0.34 })
    };
    ui.fill(
        track,
        if enabled {
            track_color
        } else {
            track_color.alpha(0.4)
        },
        11.,
    );
    // 与外观页不同时绘制，复用两条轨道。用局部坐标避免弹窗缩放后滑块跑出底槽。
    let logical = Rect::new(if on { 18. } else { 2. }, 0., 18., 18.);
    let thumb = x + ui.surface.glide(slot, logical).x.clamp(2., 18.);
    ui.fill(
        Rect::new(thumb, y + 3., 18., 18.),
        Color::hex(0x000000).alpha(if theme::dark() { 0.32 } else { 0.16 }),
        9.,
    );
    ui.fill(Rect::new(thumb, y + 2., 18., 18.), WHITE, 9.);
}

#[cfg(test)]
mod tests;
