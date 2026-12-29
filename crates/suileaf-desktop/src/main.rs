#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
//! 岁笺 Windows、macOS 与 Linux 共用的 CPUI 桌面宿主。
mod context;
mod context_menu;
mod credentials;
mod device_auth;
mod editor;
mod emoji;
mod form;
mod icons;
mod library;
mod lock;
#[cfg(target_os = "macos")]
mod macwindow;
mod navigation;
mod notes;
mod palette;
mod settings;
mod sheets;
mod shell;
mod theme;
mod tree;
mod ui;

use std::env;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use directories::ProjectDirs;
use plinth_render::{FontSet, Renderer};
use shell::Shell;
use ui::{Ctx, Input};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, Window, WindowId};

fn vault_path() -> Result<PathBuf> {
    let home = match env::var_os("SUILEAF_HOME") {
        Some(path) => {
            let dir = PathBuf::from(path);
            anyhow::ensure!(dir.is_absolute(), "SUILEAF_HOME 需要使用绝对路径");
            dir
        }
        None => ProjectDirs::from("io.github", "xjfyt", "SuiLeaf")
            .context("找不到个人数据目录")?
            .data_local_dir()
            .to_path_buf(),
    };
    Ok(home.join("vault"))
}

fn main() {
    if run().is_err() {
        rfd::MessageDialog::new()
            .set_title("无法打开笔记库")
            .set_level(rfd::MessageLevel::Error)
            .set_description("请检查用户数据目录、桌面显示和系统字体。")
            .show();
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let events = EventLoop::new()?;
    let mut app = Desktop {
        shell: Shell::new(Ctx::new(vault_path()?)?)?,
        view: None,
        dragging: false,
        startup_error: None,
    };
    events.run_app(&mut app)?;
    match app.startup_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

struct View {
    renderer: Renderer,
    window: Arc<Window>,
    occluded: bool,
}

impl View {
    fn open(events: &ActiveEventLoop) -> Result<Self> {
        let attrs = Window::default_attributes()
            .with_title("笔记")
            .with_min_inner_size(LogicalSize::new(980., 680.))
            .with_inner_size(LogicalSize::new(1190., 790.));
        #[cfg(target_os = "macos")]
        let attrs = macwindow::customize(attrs);
        let window = Arc::new(events.create_window(attrs)?);
        window.set_ime_allowed(true);
        theme::set_system(window.theme() == Some(winit::window::Theme::Dark));
        plinth_i18n::set_locale(plinth_i18n::Locale::ZhCn);
        plinth_render::set_cjk_language(Some("zh-cn"));
        let renderer = Renderer::new(window.clone(), crate::theme::bg(), FontSet::default(), 400)
            .map_err(|e| anyhow!("无法启动绘制组件：{e}"))?;
        #[cfg(target_os = "macos")]
        macwindow::install(&window);
        window.request_redraw();
        Ok(Self {
            renderer,
            window,
            occluded: false,
        })
    }

    fn paint(&mut self, shell: &mut Shell) {
        shell.ctx.dirty = false;
        let size = self.window.inner_size();
        if self.occluded || size.width == 0 || size.height == 0 {
            return;
        }
        shell.surface.interactive = true;
        #[cfg(target_os = "macos")]
        {
            if theme::follow_system() {
                theme::set_system(macwindow::system_dark());
                macwindow::follow_system(&self.window);
            } else {
                macwindow::set_dark(&self.window, theme::dark());
            }
            // winit 同时跟踪系统绿灯和快捷键触发的全屏。普通缩放仍需避开窗口按钮。
            shell.surface.mac_fullscreen = self.window.fullscreen().is_some();
            shell.surface.reduced_motion = macwindow::reduced_motion();
            shell.surface.increased_contrast = macwindow::increased_contrast();
            shell.surface.reduced_transparency =
                macwindow::reduced_transparency() || shell.surface.increased_contrast;
            let (width, height) = self.renderer.logical_size();
            let area = (shell.show_sidebar() && !shell.surface.reduced_transparency)
                .then(|| navigation::sidebar_rect(ui::Rect::new(0., 0., width, height)));
            let active = macwindow::sidebar(&self.window, area, navigation::RADIUS);
            shell.surface.native_sidebar = active;
            self.renderer.set_window_opaque(!active);
        }
        self.renderer.set_background(theme::bg());
        // 合成器可能暂时占用了所有缓冲。下一帧重试，避免遮挡或锁定画面停留在旧内容上。
        if !self.renderer.draw(|frame| shell.draw(frame)) {
            self.window.request_redraw();
            return;
        }
        if let Some((x, y)) = shell.surface.ime {
            self.window
                .set_ime_cursor_area(LogicalPosition::new(x, y), LogicalSize::new(2., 20.));
        }
        self.cursor(shell);
    }

    fn cursor(&self, shell: &Shell) {
        let hit = shell
            .surface
            .pointer
            .and_then(|(x, y)| shell.surface.hits.at(x, y));
        let cursor = if shell.ctx.busy() {
            CursorIcon::Progress
        } else if let Some(allowed) = shell.allowed_drop() {
            if allowed {
                CursorIcon::Grabbing
            } else {
                CursorIcon::NotAllowed
            }
        } else if shell.surface.over_divider(shell.surface.pointer) {
            CursorIcon::ColResize
        } else if hit.is_some_and(|id| id.starts_with("$field:")) {
            CursorIcon::Text
        } else if hit.is_some_and(|id| {
            matches!(
                id.as_str(),
                "$palette-close" | "palette.surface" | "prefs.surface"
            ) || (id == "prefs.close"
                && shell.surface.pointer.is_some_and(|(x, y)| {
                    !shell
                        .surface
                        .hits
                        .rect_of(id)
                        .is_some_and(|r| r.contains(x, y))
                }))
        }) {
            CursorIcon::Default
        } else if hit.is_some() {
            CursorIcon::Pointer
        } else if shell.surface.over_text(shell.surface.pointer) {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        };
        self.window.set_cursor(cursor);
    }

    fn interact(
        &mut self,
        shell: &mut Shell,
        event: WindowEvent,
        dragging: &mut bool,
    ) -> Result<()> {
        let scale = self.window.scale_factor();
        if shell.tree_captured()
            && (shell.ctx.busy()
                || matches!(
                    event,
                    WindowEvent::MouseInput {
                        state: ElementState::Pressed,
                        ..
                    } | WindowEvent::CursorLeft { .. }
                        | WindowEvent::Occluded(true)
                        | WindowEvent::ScaleFactorChanged { .. }
                        | WindowEvent::Resized(_)
                ))
        {
            shell.cancel_tree_drag();
        }
        // 即使按下按钮启动了后台任务，也要让材质回弹。
        if matches!(
            event,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            }
        ) {
            shell.surface.release_feedback();
            shell.ctx.redraw();
        }
        match event {
            WindowEvent::RedrawRequested => self.paint(shell),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.renderer.resize();
                shell.ctx.redraw();
            }
            WindowEvent::Focused(focused) => {
                *dragging = false;
                self.renderer.set_foreground(focused);
                shell.focus(focused);
                // 先执行失焦遮挡或返回时的过期检查，再立即提交对应画面。
                self.paint(shell);
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                if occluded {
                    shell.surface.clear_feedback();
                }
                self.renderer.set_occluded(occluded);
                #[cfg(target_os = "macos")]
                if occluded {
                    macwindow::sidebar(&self.window, None, navigation::RADIUS);
                    self.renderer.set_window_opaque(true);
                    shell.surface.native_sidebar = false;
                }
                if !occluded {
                    // 切换桌面时可能先收到聚焦事件，那时窗口仍被完全遮住。
                    self.paint(shell);
                }
            }
            WindowEvent::ThemeChanged(mode) => {
                theme::set_system(mode == winit::window::Theme::Dark);
                shell.ctx.redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => shell.ctx.mods = modifiers.state(),
            _ if shell.obscured() => {}
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed => {
                if !shell.ctx.busy() {
                    shell.activity();
                }
                key(shell, event)?;
            }
            _ if shell.ctx.busy() => {}
            WindowEvent::Ime(Ime::Preedit(text, _)) => shell.dispatch(Input::Preedit(text))?,
            WindowEvent::Ime(Ime::Commit(text)) => {
                shell.activity();
                shell.dispatch(Input::Insert(text))?;
            }
            WindowEvent::Ime(Ime::Disabled) => shell.dispatch(Input::Preedit(String::new()))?,
            WindowEvent::CursorMoved { position, .. } => {
                let pos = position.to_logical::<f32>(scale);
                let previous = shell.surface.pointer.replace((pos.x, pos.y));
                if *dragging || shell.tree_captured() {
                    shell.activity();
                    shell.dispatch(Input::Drag(pos.x, pos.y))?;
                } else if shell
                    .surface
                    .hits
                    .hover_changed(previous, shell.surface.pointer)
                    || shell.surface.over_divider(previous)
                    || shell.surface.over_divider(shell.surface.pointer)
                {
                    shell.surface.hover_since = Some(std::time::Instant::now());
                    self.cursor(shell);
                    shell.ctx.redraw();
                } else if shell.surface.over_text(previous)
                    != shell.surface.over_text(shell.surface.pointer)
                {
                    self.cursor(shell);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if !*dragging {
                    shell.surface.pointer = None;
                    shell.surface.hover_since = None;
                    shell.ctx.redraw();
                }
            }
            WindowEvent::MouseInput {
                button: button @ (MouseButton::Back | MouseButton::Forward),
                state: ElementState::Pressed,
                ..
            } if !*dragging => {
                shell.activity();
                shell.travel(if button == MouseButton::Back {
                    shell::Direction::Back
                } else {
                    shell::Direction::Forward
                })?;
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            } => {
                shell.activity();
                *dragging = false;
                if let Some((x, y)) = shell.surface.pointer {
                    shell.secondary(x, y)?;
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                shell.activity();
                if let Some((x, y)) = shell.surface.pointer {
                    match state {
                        ElementState::Pressed => {
                            #[cfg(target_os = "macos")]
                            if shell.ctx.mods.control_key() {
                                *dragging = false;
                                return shell.secondary(x, y);
                            }
                            #[cfg(target_os = "macos")]
                            if y < 48.
                                && !shell.transient()
                                && shell.surface.hits.at(x, y).is_none()
                                && macwindow::drag_titlebar(&self.window)
                            {
                                *dragging = false;
                                return Ok(());
                            }
                            *dragging = shell.pointer_press(x, y)?;
                        }
                        ElementState::Released => {
                            if *dragging || shell.tree_captured() {
                                shell.dispatch(Input::Up)?;
                            }
                            *dragging = false;
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                shell.activity();
                if let Some((x, y)) = shell.surface.pointer {
                    let (dx, dy) = match delta {
                        MouseScrollDelta::PixelDelta(point) => {
                            let pos = point.to_logical::<f32>(scale);
                            (-pos.x, -pos.y)
                        }
                        MouseScrollDelta::LineDelta(x, y) => (-x * 36., -y * 36.),
                    };
                    shell.dispatch(Input::Scroll(x, y, dx, dy))?;
                }
            }
            WindowEvent::DroppedFile(path) => {
                shell.activity();
                shell.dispatch(Input::Drop(path))?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn key(shell: &mut Shell, event: KeyEvent) -> Result<()> {
    let mods = shell.ctx.mods;
    // macOS 的 Option + 方向键是系统按词移动光标。该平台用 ⌘[ 与 ⌘] 导航。
    #[cfg(not(target_os = "macos"))]
    if mods == winit::keyboard::ModifiersState::ALT {
        match &event.logical_key {
            Key::Named(NamedKey::ArrowLeft) => return shell.travel(shell::Direction::Back),
            Key::Named(NamedKey::ArrowRight) => return shell.travel(shell::Direction::Forward),
            _ => {}
        }
    }
    let command = if cfg!(target_os = "macos") {
        mods.super_key()
    } else {
        mods.control_key() && !mods.alt_key()
    };
    let mut logical = event.logical_key.clone();
    if command && let Key::Character(c) = event.key_without_modifiers() {
        let base = c.to_lowercase();
        if !mods.shift_key() && !mods.alt_key() && shell.shortcut(&base)? {
            return Ok(());
        }
        if !shell.ctx.busy()
            && base == "v"
            && let Ok(text) = shell.ctx.paste()
        {
            return shell.dispatch(Input::Paste(text));
        }
        logical = Key::Character(base.into());
    }
    if shell.ctx.busy() {
        return Ok(());
    }
    if logical == Key::Named(NamedKey::Tab) && shell.tab(mods.shift_key()) {
        return Ok(());
    }
    if !command
        && (!mods.control_key() || mods.alt_key())
        && !mods.super_key()
        && let Some(text) = event
            .text
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
    {
        return shell.dispatch(Input::Insert(text.to_string()));
    }
    shell.dispatch(Input::Key(logical, mods))
}

struct Desktop {
    shell: Shell,
    view: Option<View>,
    dragging: bool,
    startup_error: Option<anyhow::Error>,
}

impl ApplicationHandler for Desktop {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.view.is_none() {
            match View::open(events) {
                Ok(view) => self.view = Some(view),
                Err(error) => {
                    self.startup_error = Some(error);
                    events.exit();
                }
            }
        }
    }

    fn suspended(&mut self, _events: &ActiveEventLoop) {
        self.shell.lock();
        if let Some(view) = &mut self.view {
            view.paint(&mut self.shell);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else {
            return;
        };
        if id != view.window.id() {
            return;
        }
        let result = match event {
            WindowEvent::CloseRequested => self.shell.close().map(|()| events.exit()),
            #[cfg(target_os = "macos")]
            WindowEvent::KeyboardInput {
                ref event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed
                && self.shell.ctx.mods.super_key()
                && !self.shell.ctx.mods.alt_key()
                && !self.shell.ctx.mods.shift_key()
                && matches!(event.key_without_modifiers(), Key::Character(ref k) if k == "w" || k == "q") =>
            {
                self.shell.close().map(|()| events.exit())
            }
            WindowEvent::Destroyed => {
                events.exit();
                return;
            }
            _ => view.interact(&mut self.shell, event, &mut self.dragging),
        };
        if let Err(error) = result {
            self.shell.ctx.error(error.to_string());
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Err(error) = self.shell.pump() {
            self.shell.ctx.error(error.to_string());
        }
        if let Some(view) = &mut self.view {
            if self.shell.ctx.dirty && !view.occluded {
                view.window.request_redraw();
            } else if !self.shell.ctx.busy()
                && view
                    .renderer
                    .purgeable_at()
                    .is_some_and(|deadline| deadline <= std::time::Instant::now())
            {
                view.renderer.make_idle_purgeable();
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.shell.wake_at()));
    }
}
