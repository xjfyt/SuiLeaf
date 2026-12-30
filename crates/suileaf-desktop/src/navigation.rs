//! 侧栏只显示导航和加密库状态，标题栏由系统管理。正文从独立版心开始。
use crate::{theme, tree::SidebarTree, ui::*};
use plinth_render::{ColorStop, Corners, GradientShape};

pub const SIDEBAR: f32 = 213.;
pub const RADIUS: f32 = 23.;
pub const MAC_TITLE_HEIGHT: f32 = 40.;

pub fn sidebar_rect(area: Rect) -> Rect {
    let top = if cfg!(target_os = "macos") { 4. } else { 7. };
    Rect::new(
        area.x + 7.,
        area.y + top,
        SIDEBAR - 7.,
        (area.h - top - 7.).max(1.),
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

fn inside(ui: &mut Ui, r: Rect, route: &Route, tree: &mut SidebarTree, history: [bool; 2]) {
    let apple = cfg!(target_os = "macos");
    let slots = [
        (
            "$back",
            "chevron-left",
            "后退   ⌘ [",
            "后退   Alt ←",
            history[0],
        ),
        (
            "$forward",
            "chevron-right",
            "前进   ⌘ ]",
            "前进   Alt →",
            history[1],
        ),
        ("$search", "search", "搜索   ⌘ P", "搜索   Ctrl P", true),
        ("$new", "write", "新建笔记   ⌘ N", "新建笔记   Ctrl N", true),
    ];
    // 窗口模式给红绿灯留位。全屏时左右边距与下方设置按钮对齐。
    let settings = Rect::new(r.x + 9., r.bottom() - 47., r.w - 18., 35.);
    let count = slots.len() as f32;
    let width = if ui.surface.mac_fullscreen {
        (settings.w - 4.) / count
    } else if apple {
        28.
    } else {
        36.
    };
    let span = count * width + 4.;
    // 普通窗口与 AppKit 紧凑工具栏的红绿灯共用中线。全屏整行由画布接管。
    let (top, height) = if ui.surface.mac_fullscreen {
        (r.y + 4., 32.)
    } else if apple {
        ((MAC_TITLE_HEIGHT - 30.) * 0.5, 30.)
    } else {
        (r.y + 1., 36.)
    };
    let bar = Rect::new(settings.right() - span, top, span, height);
    ui.glass(bar, height * 0.5);
    for (i, (id, icon, mac, other, enabled)) in slots.into_iter().enumerate() {
        let rect = Rect::new(
            bar.x + 2. + i as f32 * width,
            bar.y + 1.,
            width,
            height - 2.,
        );
        if enabled {
            ui.icon_button(rect, id, icon, if apple { mac } else { other });
        } else {
            let side = width.min(rect.h) * 0.57;
            let glyph = rect.inset((width - side) * 0.5, (rect.h - side) * 0.5);
            ui.icon(glyph, icon, theme::muted().alpha(0.45));
        }
    }
    let tree_top = bar.bottom() + if apple { 6. } else { 8. };
    tree.draw(
        ui,
        Rect::new(r.x, tree_top, r.w, settings.y - tree_top - 7.),
        route,
    );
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

pub fn sidebar(ui: &mut Ui, area: Rect, route: &Route, tree: &mut SidebarTree, history: [bool; 2]) {
    let r = sidebar_rect(area);
    backdrop(ui, r);
    if ui.surface.native_sidebar {
        ui.f.with_translucent(|f| {
            let mut inner = Ui {
                f,
                ctx: ui.ctx,
                surface: ui.surface,
            };
            inside(&mut inner, r, route, tree, history);
        });
    } else {
        inside(ui, r, route, tree, history);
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
