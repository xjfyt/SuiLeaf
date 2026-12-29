//! 侧栏只显示导航和加密库状态，标题栏由系统管理。正文从独立版心开始。
use crate::{theme, tree::SidebarTree, ui::*};
use plinth_render::{ColorStop, Corners, GradientShape};

pub const SIDEBAR: f32 = 213.;
pub const RADIUS: f32 = 23.;

pub fn sidebar_rect(area: Rect) -> Rect {
    Rect::new(
        area.x + 7.,
        area.y + 7.,
        SIDEBAR - 7.,
        (area.h - 14.).max(1.),
    )
}

fn sync_label(status: &Value) -> (String, Color, &'static str) {
    let conflicts = status["conflicts"].as_u64().unwrap_or(0);
    let pending = status["pending"].as_u64().unwrap_or(0);
    if conflicts > 0 {
        (format!("{conflicts} 项待核对"), theme::red(), "$conflicts")
    } else if status["configured"] != true {
        ("本机加密存储".to_owned(), theme::accent(), "$settings")
    } else if status["syncing"] == true {
        ("正在同步".to_owned(), theme::gold(), "$settings")
    } else if status["syncError"].as_str().is_some_and(|e| !e.is_empty()) {
        ("同步失败 · 查看".to_owned(), theme::red(), "$settings")
    } else if pending > 0 {
        (format!("待上传 {pending} 项"), theme::gold(), "$settings")
    } else if status["lastSync"].as_str().is_some_and(|v| !v.is_empty()) {
        ("云端已确认".to_owned(), theme::accent(), "$settings")
    } else {
        ("已配置同步".to_owned(), theme::muted(), "$settings")
    }
}

pub(crate) fn backdrop(ui: &mut Ui, r: Rect) {
    let shade = Color::hex(0x11233d);
    ui.f.shadow(r, RADIUS, 13., 2.5, shade.alpha(0.072), None);
    ui.f.shadow(r, RADIUS, 4., 0.8, shade.alpha(0.05), None);
    if ui.surface.native_sidebar && !ui.surface.reduced_transparency {
        // 只在原生材质覆盖的区域写入透明通道，正文始终完全不透明。
        let opacity = if theme::dark() { 0.62 } else { 0.23 };
        ui.f.clear_rect(r, theme::panel().alpha(opacity));
        ui.f.round_corners(r, RADIUS, theme::bg());
    } else if ui.surface.reduced_transparency {
        ui.fill(r, theme::panel(), RADIUS);
    } else {
        ui.f.fill_gradient(
            r,
            Corners::all(RADIUS),
            GradientShape::Linear(165.),
            &[
                ColorStop::new(theme::panel(), 0.),
                ColorStop::new(theme::accent().mix(theme::panel(), 0.055), 0.49),
                ColorStop::new(theme::panel(), 1.),
            ],
            r,
        );
    }
    ui.border(
        r,
        if ui.surface.increased_contrast {
            theme::muted()
        } else {
            theme::ink().alpha(0.065)
        },
        RADIUS,
    );
    ui.border(
        r.inset(1., 1.),
        WHITE.alpha(if theme::dark() { 0.075 } else { 0.85 }),
        RADIUS - 1.,
    );
}

fn inside(ui: &mut Ui, r: Rect, route: &Route, tree: &mut SidebarTree) {
    let apple = cfg!(target_os = "macos");
    // 原生红绿灯在标题栏左侧，其余空间留给拖窗与两个主要动作。
    let buttons = Rect::new(r.right() - 91., 8., 78., 36.);
    ui.glass(buttons, 18.);
    ui.icon_button(
        Rect::new(buttons.x + 4., buttons.y + 1., 34., 34.),
        "$search",
        "search",
        if apple {
            "搜索   ⌘ P"
        } else {
            "搜索   Ctrl P"
        },
    );
    ui.icon_button(
        Rect::new(buttons.x + 40., buttons.y + 1., 34., 34.),
        "$new",
        "write",
        if apple {
            "新建笔记   ⌘ N"
        } else {
            "新建笔记   Ctrl N"
        },
    );
    let home = Rect::new(r.x + 9., 49., r.w - 18., 33.);
    ui.hit(home, "$today");
    if ui.hover(home) {
        let level = ui.surface.hover_level();
        ui.fill(home, theme::tint().alpha(level), 16.5);
        ui.surface.tooltip = Some((home, "打开今天的日记".into()));
    }
    ui.icon(
        Rect::new(home.x + 10., home.y + 7., 19., 19.),
        "calendar",
        theme::accent(),
    );
    ui.label(
        Rect::new(home.x + 38., home.y, home.w - 46., home.h),
        "今天",
        14.,
        theme::ink(),
    );
    let settings = Rect::new(r.x + 9., r.bottom() - 47., r.w - 18., 35.);
    tree.draw(ui, Rect::new(r.x, 90., r.w, settings.y - 97.), route);
    ui.hit(settings, "$settings");
    let active = matches!(route, Route::Settings | Route::Conflicts | Route::Trash);
    let ink = if active {
        theme::accent()
    } else {
        theme::ink()
    };
    if active {
        ui.glass_selection(settings, theme::accent());
    } else if ui.hover(settings) {
        let level = ui.surface.hover_level();
        ui.fill(settings, theme::tint().alpha(level), 17.5);
    }
    ui.icon(
        Rect::new(settings.x + 10., settings.y + 8., 19., 19.),
        "settings",
        ink,
    );
    ui.label(
        Rect::new(settings.x + 38., settings.y, 62., settings.h),
        "设置",
        14.,
        ink,
    );
    let (text, color, _) = sync_label(&ui.ctx.status);
    let icon = if ui.ctx.status["configured"] != true {
        "shield"
    } else if color == theme::red() {
        "alert"
    } else if color == theme::accent() {
        "cloud-check"
    } else {
        "cloud"
    };
    let indicator = Rect::new(settings.right() - 31., settings.y + 9., 17., 17.);
    ui.icon(indicator, icon, color);
    if ui.hover(settings) {
        ui.surface.tooltip = Some((settings, text));
    }
}

pub fn sidebar(ui: &mut Ui, area: Rect, route: &Route, tree: &mut SidebarTree) {
    let r = sidebar_rect(area);
    backdrop(ui, r);
    if ui.surface.native_sidebar {
        ui.f.with_translucent(|f| {
            let mut inner = Ui {
                f,
                ctx: ui.ctx,
                surface: ui.surface,
            };
            inside(&mut inner, r, route, tree);
        });
    } else {
        inside(ui, r, route, tree);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_cloud_confirmation_before_ack() {
        for status in [
            json!({"configured":false,"lastSync":"x"}),
            json!({"configured":true,"pending":1,"lastSync":"x"}),
            json!({"configured":true,"conflicts":1,"lastSync":"x"}),
            json!({"configured":true,"syncError":"timeout","lastSync":"x"}),
            json!({"configured":true}),
        ] {
            assert_ne!(sync_label(&status).0, "云端已确认");
        }
    }
}
