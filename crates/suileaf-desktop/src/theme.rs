//! 在 UI 线程按系统与用户偏好选择颜色。用户附件、原图与文字内容不参与颜色变换。
use std::cell::Cell;

use plinth_render::Color;
use serde_json::Value;

#[derive(Clone, Copy, Default)]
enum Mode {
    #[default]
    System,
    Light,
    Abyss,
}

#[derive(Clone, Copy, Default)]
struct State {
    mode: Mode,
    system_dark: bool,
    accent: &'static str,
}

thread_local! {
    static STATE: Cell<State> = Cell::new(State::default());
}

pub fn configure(data: &Value) {
    let mut state = STATE.get();
    state.mode = match data["mode"].as_str() {
        Some("light") => Mode::Light,
        Some("abyss") => Mode::Abyss,
        _ => Mode::System,
    };
    state.accent = match data["accent"].as_str() {
        Some("violet") => "violet",
        Some("rose") => "rose",
        Some("teal") => "teal",
        _ => "blue",
    };
    STATE.set(state);
}

pub fn set_system(dark: bool) {
    let mut state = STATE.get();
    state.system_dark = dark;
    STATE.set(state);
}

#[cfg(target_os = "macos")]
pub fn follow_system() -> bool {
    matches!(STATE.get().mode, Mode::System)
}

pub fn dark() -> bool {
    let state = STATE.get();
    match state.mode {
        Mode::System => state.system_dark,
        Mode::Light => false,
        Mode::Abyss => true,
    }
}

pub fn pair(light: u32, abyss: u32) -> Color {
    Color::hex(if dark() { abyss } else { light })
}

pub fn bg() -> Color {
    pair(0xffffff, 0x000c18)
}
pub fn panel() -> Color {
    pair(0xf3f7fd, 0x051336)
}
pub fn card() -> Color {
    pair(0xffffff, 0x0c1d31)
}
pub fn ink() -> Color {
    pair(0x182333, 0xced5df)
}
pub fn muted() -> Color {
    pair(0x617087, 0x96abc4)
}
pub fn line() -> Color {
    pair(0xe1e8f2, 0x233b56)
}
pub fn gold() -> Color {
    pair(0x956128, 0xe8bc78)
}
pub fn red() -> Color {
    pair(0xba3748, 0xff8898)
}
pub fn accent() -> Color {
    accent_sample(STATE.get().accent, dark())
}
pub fn tint() -> Color {
    accent().mix(card(), if dark() { 0.23 } else { 0.12 })
}

pub fn accent_sample(name: &str, dark: bool) -> Color {
    let (light, abyss) = match name {
        "teal" => (0x007d77, 0x36c8be),
        "violet" => (0x7353db, 0xb09aff),
        "rose" => (0xc03f75, 0xff86b5),
        _ => (0x1677e6, 0x409fff),
    };
    Color::hex(if dark { abyss } else { light })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn system_changes_dont_override_explicit_theme_and_text_stays_legible() {
        set_system(true);
        configure(&json!({"mode":"system","accent":"blue"}));
        assert_eq!(bg(), Color::hex(0x000c18));
        assert_eq!(panel(), Color::hex(0x051336));
        assert_eq!(accent(), Color::hex(0x409fff));
        for mode in ["light", "abyss"] {
            for color in ["blue", "teal", "violet", "rose"] {
                configure(&json!({"mode":mode,"accent":color}));
                set_system(mode == "light");
                assert_eq!(dark(), mode == "abyss");
                assert_eq!(accent(), accent_sample(color, dark()));
                assert!(ink().contrast(bg()) > 7.0);
                assert!(muted().contrast(card()) > 4.5);
                assert!(accent().contrast(bg()) > 3.0);
            }
        }
        set_system(false);
        configure(&Value::Null);
        assert_eq!(bg(), Color::hex(0xffffff));
        assert_eq!(accent(), Color::hex(0x1677e6));
    }
}
