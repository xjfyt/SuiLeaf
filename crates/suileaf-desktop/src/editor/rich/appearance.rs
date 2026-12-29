//! 与窗口同步的 Markdown 颜色。排版缓存保存真实颜色，切换主题时只重建视觉结果。

use crate::theme;
use plinth_render::Color;
use plinth_syntax::TokenKind;
use plinth_theme::{DocColors, Theme};
use plinth_typeset::Colors;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Palette {
    pub(super) dark: bool,
    pub(super) ink: Color,
    pub(super) bg: Color,
    pub(super) muted: Color,
    pub(super) accent: Color,
    pub(super) panel: Color,
    line: Color,
    tint: Color,
    gold: Color,
    red: Color,
}

impl Palette {
    fn current() -> Self {
        Self {
            dark: theme::dark(),
            ink: theme::ink(),
            bg: theme::bg(),
            muted: theme::muted(),
            accent: theme::accent(),
            panel: theme::panel(),
            line: theme::line(),
            tint: theme::tint(),
            gold: theme::gold(),
            red: theme::red(),
        }
    }

    fn colors(self) -> Colors {
        let builtin = Theme::default();
        let Some(mut variant) = (if self.dark {
            builtin.dark
        } else {
            builtin.light
        }) else {
            return Colors::new(self.ink, self.muted, self.accent, self.dark);
        };
        variant.palette.dark = self.dark;
        variant.palette.text = self.ink;
        variant.palette.text_muted = self.muted;
        variant.palette.accent = self.accent;
        variant.colors = DocColors {
            headings: [
                Some(self.ink),
                Some(self.accent.mix(self.ink, 0.33)),
                Some(self.accent),
                None,
                None,
                None,
            ],
            list_marker: Some(self.accent),
            table_head: Some(self.panel),
            table_head_text: Some(self.ink),
            table_border: Some(self.line),
            table_line: Some(self.line),
            quote_bar: Some(self.accent.alpha(0.75)),
            quote_bg: Some(self.tint.alpha(0.52)),
            quote_text: Some(self.ink.mix(self.muted, 0.78)),
            code_bg: Some(self.panel),
            code_border: Some(self.line),
            inline_code_bg: Some(self.tint),
            inline_code_text: Some(if self.dark {
                Color::hex(0xffc890)
            } else {
                Color::hex(0x874321)
            }),
            hr: Some(self.line),
            link: Some(self.accent),
            mark_bg: Some(self.gold.alpha(if self.dark { 0.30 } else { 0.23 })),
            mark_text: Some(self.ink),
            ..DocColors::default()
        };
        Colors::from_theme(&variant)
    }

    pub(super) fn token(self, kind: TokenKind) -> Color {
        use TokenKind::*;
        let pair = |light, dark| Color::hex(if self.dark { dark } else { light });
        match kind {
            Keyword | Strong | Tag => pair(0x863967, 0xf09cd2),
            Builtin | Type | Function | Heading => pair(0x20549a, 0x88c2ff),
            String | Inserted => pair(0x106c53, 0x6edab4),
            Link => self.accent,
            Property | Decorator | Attribute | Variable => pair(0x674b94, 0xc1abff),
            Escape | Number => pair(0x924512, 0xffbf84),
            Warning => self.gold,
            Deleted => self.red,
            Comment => self.muted,
            _ => self.ink,
        }
    }
}

pub(super) struct Appearance {
    pub(super) palette: Palette,
    pub(super) colors: Colors,
    pub(super) revision: u64,
}

impl Default for Appearance {
    fn default() -> Self {
        let palette = Palette::current();
        Self {
            palette,
            colors: palette.colors(),
            revision: 1,
        }
    }
}

impl Appearance {
    /// 只在实际配色变化时推进代数，同时使 Laid 和测字缓存失效。
    pub(super) fn refresh(&mut self) {
        self.update(Palette::current());
    }

    fn update(&mut self, next: Palette) {
        if self.palette != next {
            self.palette = next;
            self.colors = next.colors();
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_scheme_and_accent_change_typeset_revision() {
        let mut appearance = Appearance::default();
        let first = appearance.palette;
        appearance.update(first);
        assert_eq!(appearance.revision, 1);
        let other = Palette {
            dark: !first.dark,
            ..first
        };
        appearance.update(other);
        assert_eq!(appearance.revision, 2);
        assert_ne!(
            first.token(TokenKind::String),
            other.token(TokenKind::String)
        );
        let accent = Color::hex(0x9f36cc);
        appearance.update(Palette { accent, ..other });
        assert_eq!(appearance.revision, 3);
        assert_eq!(appearance.colors.elements.link, Some(accent));
    }
}
