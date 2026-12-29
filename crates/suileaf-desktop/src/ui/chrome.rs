//! 设置和笔记浮层共用的关闭控件，坐标和命中范围按宿主平台确定。
use super::*;
use crate::theme;

#[derive(Clone, Copy, PartialEq)]
pub enum CloseStyle {
    Apple,
    Windows,
    Desktop,
}

impl CloseStyle {
    pub const fn native() -> Self {
        if cfg!(target_os = "macos") {
            Self::Apple
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Desktop
        }
    }

    pub fn leading(self) -> bool {
        self == Self::Apple
    }

    fn rect(self, bounds: Rect) -> Rect {
        let width = if self == Self::Windows { 46. } else { bounds.h };
        let x = if self.leading() {
            bounds.x
        } else {
            bounds.right() - width
        };
        Rect::new(x, bounds.y, width, bounds.h)
    }

    pub fn draw(self, ui: &mut Ui, bounds: Rect, id: &str, hint: &str) {
        let r = self.rect(bounds);
        let face = ui.press_transform(r);
        if self != Self::Windows {
            ui.glass(face, face.h * 0.5);
            ui.icon_button(r, id, "close", hint);
            return;
        }
        ui.hit(r, id);
        let color = if ui.hover(r) {
            ui.surface.tooltip = Some((r, hint.into()));
            ui.fill(face, Color::hex(0xc42b1c), 6.);
            WHITE
        } else {
            theme::ink()
        };
        ui.icon(
            face.inset((face.w - 17.) / 2., (face.h - 17.) / 2.),
            "close",
            color,
        );
    }
}

#[test]
fn platform_close_buttons_share_the_same_header_inset() {
    let bounds = Rect::new(23., 16., 600., 34.);
    let mac = CloseStyle::Apple.rect(bounds);
    assert_eq!((mac.x, mac.w), (bounds.x, 34.));
    for (style, w) in [(CloseStyle::Windows, 46.), (CloseStyle::Desktop, 34.)] {
        let rect = style.rect(bounds);
        assert_eq!((rect.right(), rect.w), (bounds.right(), w));
        assert_eq!((rect.y, rect.h), (mac.y, mac.h));
    }
}
