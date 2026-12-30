//! macOS 只负责窗口装饰和画布后方的原生材质。输入与正文仍由 winit 和 CPUI 接管。
use plinth_render::Rect;
use std::ffi::c_void;
use winit::platform::macos::WindowAttributesExtMacOS;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowAttributes};

unsafe extern "C" {
    fn sl_install(view: *mut c_void);
    fn sl_fullscreen(view: *mut c_void) -> bool;
    fn sl_set_dark(view: *mut c_void, dark: bool, follow_system: bool);
    fn sl_system_dark() -> bool;
    fn sl_sidebar(view: *mut c_void, x: f64, y: f64, width: f64, height: f64, radius: f64) -> bool;
    fn sl_titlebar_press(view: *mut c_void) -> bool;
    fn sl_reduced_motion() -> bool;
    fn sl_increased_contrast() -> bool;
    fn sl_reduced_transparency() -> bool;
}

pub fn customize(attrs: WindowAttributes) -> WindowAttributes {
    attrs
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(false)
        .with_fullsize_content_view(true)
        .with_movable_by_window_background(false)
}

// 裸指针不离开窗口句柄的借用范围。所有桥接函数还会检查主线程及视图是否已挂到窗口。
fn with_view<T: Default>(window: &Window, f: impl FnOnce(*mut c_void) -> T) -> T {
    let Ok(handle) = window.window_handle() else {
        return T::default();
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return T::default();
    };
    f(handle.ns_view.as_ptr())
}

/// 在 winit 创建窗口后安装统一工具栏，保留原生按钮及全屏行为。
pub fn install(window: &Window) {
    // SAFETY: winit 持有的 AppKit NSView 在同步调用期间有效。原生层不存储该指针。
    with_view(window, |view| unsafe { sl_install(view) });
}

/// 同步读取原生窗口的全屏位，普通的双击放大不隐藏红绿灯。
pub fn fullscreen(window: &Window) -> bool {
    // SAFETY: 只在借用期内读取当前 NSView 所属窗口的 styleMask。
    with_view(window, |view| unsafe { sl_fullscreen(view) })
}

/// 手动选定的浅色或深色外观仅影响当前窗口，重复绘制不会重新设置系统材质。
pub fn set_dark(window: &Window, dark: bool) {
    // SAFETY: 视图在调用期间存活。原生层只在主线程同步更新所属窗口。
    with_view(window, |view| unsafe { sl_set_dark(view, dark, false) });
}

/// 恢复外观继承，让 winit 继续派发系统主题变化。
pub fn follow_system(window: &Window) {
    // SAFETY: 同上，仅在当前窗口曾指定过外观时移除覆盖。
    with_view(window, |view| unsafe { sl_set_dark(view, false, true) });
}

/// 从应用读取系统外观，切换自动模式时不受窗口先前的手动选择影响。
pub fn system_dark() -> bool {
    // SAFETY: 只在主线程查询有效外观。无法查询时返回浅色。
    unsafe { sl_system_dark() }
}

/// 矩形使用左上原点的逻辑像素。隐藏、锁定或失焦传 None，返回 false 时须用不透明底色。
pub fn sidebar(window: &Window, area: Option<Rect>, radius: f32) -> bool {
    let r = area.unwrap_or_default();
    // SAFETY: 借用存活窗口的 NSView，所有尺寸按值传递，由原生层校验边界。
    with_view(window, |view| unsafe {
        sl_sidebar(
            view,
            r.x.into(),
            r.y.into(),
            r.w.into(),
            r.h.into(),
            radius.into(),
        )
    })
}

/// 仅在标题栏空白处收到主键按下时调用，返回是否被 AppKit 接管。
pub fn drag_titlebar(window: &Window) -> bool {
    // SAFETY: 视图在本次调用期间有效，原生层只处理这个窗口当前的鼠标事件。
    with_view(window, |view| unsafe { sl_titlebar_press(view) })
}

pub fn reduced_motion() -> bool {
    // SAFETY: 只读取主线程上的系统偏好，Objective-C 端以 C bool 返回。
    unsafe { sl_reduced_motion() }
}

pub fn reduced_transparency() -> bool {
    // SAFETY: 同上。无法查询时按降低透明度处理。
    unsafe { sl_reduced_transparency() }
}

pub fn increased_contrast() -> bool {
    // SAFETY: 只读取主线程上的系统偏好，桥接层不传出 AppKit 对象。
    unsafe { sl_increased_contrast() }
}
