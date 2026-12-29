//! 隐私设置只绘制当前步骤。恢复码隐藏时不把原文传给排版器。
use super::super::badge;
use super::*;

pub(super) fn draw(ui: &mut Ui<'_, '_>, area: Rect, mode: Mode, code: Option<&str>, reveal: bool) {
    match mode {
        Mode::Overview => overview(ui, area),
        Mode::Receipt => receipt(ui, area, code.filter(|s| reveal && !s.is_empty())),
        _ => credentials(ui, area, mode),
    }
}

fn overview(ui: &mut Ui<'_, '_>, area: Rect) {
    let status = &ui.ctx.status;
    let password = status["hasPassword"] == true;
    let local = status["autoOpen"] == true;
    let enabled = status["deviceEnabled"] == true;
    let device = enabled || can_enroll(status);
    let restore = can_restore(status);
    let count = 1 + usize::from(password) + usize::from(device) + usize::from(restore);
    let height = (area.h / count as f32).clamp(86., 100.);
    let card = Rect::new(area.x, area.y, area.w, height * count as f32);
    ui.glass(card, 22.);
    let mut y = card.y;
    let mut row = |icon: &str, title: &str, hint: &str, id: &str, action: &str| {
        let mid = y + height / 2.;
        if y > card.y {
            ui.fill(
                Rect::new(card.x + 78., y, card.w - 98., 1.),
                theme::line(),
                0.,
            );
        }
        badge(
            ui,
            Rect::new(card.x + 20., mid - 22., 44., 44.),
            icon,
            theme::accent(),
        );
        let line = |offset| Rect::new(card.x + 78., mid + offset, card.w - 230., 26.);
        ui.bold(line(-27.), title, 16., theme::ink());
        ui.label(line(2.), hint, 13., theme::muted());
        let button = Rect::new(card.right() - 132., mid - 18., 112., 36.);
        if !password && id == "privacy.password" {
            ui.primary(button, id, action);
        } else {
            ui.button(button, id, action);
        }
        y += height;
    };
    if password {
        row(
            "key",
            "主密码",
            "用于解锁笔记库和恢复加密备份。",
            "privacy.password",
            "更改密码",
        );
        if local {
            row(
                "unlock",
                "本机免密打开",
                "使用此系统账户的人可以直接阅读笔记。",
                "privacy.require",
                "关闭免密",
            );
        } else {
            row(
                "lock",
                "打开时验证身份",
                "开启免密仅影响本机，主密码仍然保留。",
                "privacy.local",
                "开启免密",
            );
        }
    } else {
        row(
            "key",
            "主密码",
            "设置主密码后可使用加密备份和设备同步。",
            "privacy.password",
            "设置主密码",
        );
    }
    if device {
        if enabled {
            row(
                "shield",
                DEVICE_LABEL,
                if local {
                    "本机免密期间暂停验证。关闭免密后恢复。"
                } else {
                    "已开启。也可使用主密码解锁。"
                },
                "privacy.remove",
                "关闭",
            );
        } else {
            row(
                "shield",
                DEVICE_LABEL,
                "通过本机的系统验证快速解锁。",
                "privacy.enroll",
                "开启",
            );
        }
    }
    if restore {
        row(
            "backup",
            "恢复已有笔记库",
            "当前笔记库为空，可从加密备份或 S3 恢复。",
            "prefs.restore",
            "恢复笔记库",
        );
    }
    if !password {
        ui.label(
            Rect::new(card.x + 6., card.bottom() + 12., card.w - 12., 28.),
            "本机免密打开。使用此系统账户的人可以直接阅读笔记。",
            13.,
            theme::muted(),
        );
    }
}

fn heading(ui: &mut Ui<'_, '_>, card: Rect, icon: &str, title: &str, hint: &str) {
    ui.glass(card, 22.);
    badge(
        ui,
        Rect::new(card.x + 24., card.y + 24., 46., 46.),
        icon,
        theme::accent(),
    );
    let line = |y| Rect::new(card.x + 86., card.y + y, card.w - 110., 26.);
    ui.bold(line(19.), title, 17., theme::ink());
    ui.label(line(47.), hint, 13., theme::muted());
}

fn credentials(ui: &mut Ui<'_, '_>, area: Rect, mode: Mode) {
    let changing = ui.ctx.status["hasPassword"] == true;
    let (icon, title, hint, button) = match mode {
        Mode::Password if changing => (
            "key",
            "更改主密码",
            if ui.ctx.status["autoOpen"] == true || ui.ctx.status["deviceEnabled"] == true {
                "更改后需重新开启免密或系统验证。已有备份仍需原密码或恢复码。"
            } else {
                "单篇密码保持不变。已有备份仍需原密码或恢复码。"
            },
            "更改密码",
        ),
        Mode::Password => (
            "key",
            "设置主密码",
            "下一步请将离线恢复码保存在安全的位置。",
            "设置主密码",
        ),
        Mode::Require => (
            "lock",
            "关闭本机免密打开",
            "请验证主密码。以后打开笔记库时需要验证身份。",
            "关闭免密",
        ),
        Mode::Local => (
            "unlock",
            "开启本机免密打开",
            "此系统账户可直接阅读笔记。备份和换机时仍需主密码。",
            "开启免密",
        ),
        Mode::Enroll => (
            "shield",
            DEVICE_LABEL,
            "输入主密码后，根据系统提示完成验证。",
            "继续",
        ),
        Mode::Remove => (
            "shield",
            DEVICE_LABEL,
            "验证主密码后关闭本机的系统解锁。主密码保持不变。",
            "确认关闭",
        ),
        _ => return,
    };
    let count = match mode {
        Mode::Password if changing => 3,
        Mode::Password => 2,
        _ => 1,
    };
    let card = Rect::new(area.x, area.y, area.w, 164. + count as f32 * 56.);
    heading(ui, card, icon, title, hint);
    let mut top = card.y + 92.;
    let mut field = |key: &str, title: &str, hint: &str| {
        ui.label(
            Rect::new(card.x + 26., top, 100., 40.),
            title,
            14.,
            theme::ink(),
        );
        ui.field(
            Rect::new(card.x + 128., top, card.w - 152., 40.),
            key,
            hint,
            true,
        );
        top += 56.;
    };
    if changing || !matches!(mode, Mode::Password) {
        field(CURRENT, "当前主密码", "输入主密码");
    }
    if matches!(mode, Mode::Password) {
        field(NEW, "新主密码", "至少 8 个字符");
        field(AGAIN, "确认密码", "再输入一次新主密码");
    }
    let y = card.bottom() - 60.;
    ui.button(
        Rect::new(card.right() - 248., y, 94., 36.),
        "privacy.cancel",
        "取消",
    );
    ui.primary(
        Rect::new(card.right() - 142., y, 118., 36.),
        "privacy.submit",
        button,
    );
}

fn receipt(ui: &mut Ui<'_, '_>, area: Rect, visible_code: Option<&str>) {
    let card = Rect::new(area.x, area.y, area.w, 302.);
    heading(
        ui,
        card,
        "key",
        "保存离线恢复码",
        "忘记主密码时可用它重设密码。请与笔记库分开保管。",
    );
    let line = |y, h| Rect::new(card.x + 24., card.y + y, card.w - 48., h);
    let code_box = line(93., 58.);
    ui.fill(code_box, theme::panel(), 14.);
    ui.border(code_box, theme::line(), 14.);
    let toggle = if let Some(code) = visible_code {
        let font = FontKind::Mono;
        let width = ui.f.measure(font, 16., code).max(1.);
        let size = 16. * ((code_box.w - 24.) / width).min(1.);
        let x = code_box.x + (code_box.w - ui.f.measure(font, size, code)) / 2.;
        let y = code_box.y + (code_box.h + ui.f.metrics(font, size).cap_height) / 2.;
        ui.f.text(font, size, x, y, code, theme::ink(), code_box);
        "隐藏恢复码"
    } else {
        ui.center(
            code_box,
            "••••••••    ••••••••    ••••••••    ••••••••",
            14.,
            theme::muted(),
        );
        "显示恢复码"
    };
    ui.label(
        line(164., 25.),
        "离开此页后无法再次查看恢复码。",
        14.,
        theme::ink(),
    );
    ui.label(
        line(190., 24.),
        "复制后请留意剪贴板历史与跨设备同步。",
        13.,
        theme::muted(),
    );
    let y = card.bottom() - 62.;
    ui.button(
        Rect::new(code_box.x, y, 112., 38.),
        "privacy.reveal",
        toggle,
    );
    ui.button(
        Rect::new(code_box.x + 124., y, 112., 38.),
        "privacy.copy",
        "复制恢复码",
    );
    ui.primary(
        Rect::new(code_box.right() - 136., y, 136., 38.),
        "privacy.saved",
        "已妥善保存",
    );
}
