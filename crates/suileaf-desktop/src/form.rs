//! 单行输入控件。光标与选区保存为 UTF-8 字节偏移，只能位于字素簇边界。
//! 密码默认掩码显示，短时核对仍禁止复制与剪切。输入法组词仅在确认后改变表单值。

use std::{collections::HashMap, ops::Range};

use plinth_render::{ColorStop, Faux, GradientShape, Path, StrokeStyle};
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use zeroize::{Zeroize, Zeroizing};

use crate::ui::*;

const MAX_BYTES: usize = 256 * 1024;

#[derive(Default)]
struct Field {
    text: Zeroizing<String>,
    cursor: usize,
    anchor: usize,
    // 只在明确绘制为普通字段后允许复制。
    copyable: bool,
    scroll: f32,
    stops: Vec<(usize, f32)>,
}

impl Field {
    fn range(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    fn position(&self, x: f32) -> usize {
        self.stops
            .windows(2)
            .find(|pair| x < (pair[0].1 + pair[1].1) * 0.5)
            .map_or(self.text.len(), |pair| pair[0].0)
    }

    fn selected_at(&self, x: f32) -> bool {
        let range = self.range();
        let stop = |pos| {
            self.stops
                .binary_search_by_key(&pos, |s| s.0)
                .ok()
                .map(|i| self.stops[i].1)
        };
        !range.is_empty()
            && stop(range.start).is_some_and(|left| x >= left)
            && stop(range.end).is_some_and(|right| x <= right)
    }

    fn jump(&mut self, pos: usize, extend: bool) {
        self.cursor = pos;
        if !extend {
            self.anchor = pos;
        }
    }

    fn previous(&self, by_word: bool) -> usize {
        let before = &self.text[..self.cursor];
        if by_word {
            before.unicode_word_indices().next_back().map_or(0, |v| v.0)
        } else {
            before.grapheme_indices(true).next_back().map_or(0, |v| v.0)
        }
    }

    fn next(&self, by_word: bool) -> usize {
        let after = &self.text[self.cursor..];
        let offset = if by_word {
            after
                .unicode_word_indices()
                .next()
                .map_or(after.len(), |(i, s)| i + s.len())
        } else {
            after.graphemes(true).next().map_or(0, str::len)
        };
        self.cursor + offset
    }

    fn navigate(&mut self, key: NamedKey, mods: ModifiersState) {
        let shift = mods.shift_key();
        let select = !shift && !self.range().is_empty();
        let word = if cfg!(target_os = "macos") {
            mods.alt_key()
        } else {
            mods.control_key()
        };
        let line = cfg!(target_os = "macos") && mods.super_key();
        let dest = match key {
            NamedKey::Home | NamedKey::ArrowUp => 0,
            NamedKey::End | NamedKey::ArrowDown => self.text.len(),
            NamedKey::ArrowLeft if line => 0,
            NamedKey::ArrowRight if line => self.text.len(),
            NamedKey::ArrowLeft if select => self.range().start,
            NamedKey::ArrowRight if select => self.range().end,
            NamedKey::ArrowLeft => self.previous(word),
            NamedKey::ArrowRight => self.next(word),
            _ => return,
        };
        self.jump(dest, shift);
    }

    fn replace(&mut self, input: &str) -> Result<bool> {
        let selected = self.range();
        let new_len = self.text.len() - selected.len() + input.len();
        if new_len > MAX_BYTES && new_len >= self.text.len() {
            bail!("单行内容过长，请缩短后再输入")
        }
        if input.is_empty() && selected.is_empty() {
            return Ok(false);
        }
        let caret = selected.start + input.len();
        // 避免 String 扩容、截断时留下被替换的旧字节。
        let mut next = Zeroizing::new(String::with_capacity(new_len));
        next.push_str(&self.text[..selected.start]);
        next.push_str(input);
        next.push_str(&self.text[selected.end..]);
        self.text = next;
        // 插入组合符、ZWJ 或删除中间字符可能让左右两个簇合并。
        let boundary = if caret == self.text.len() || caret == 0 {
            caret
        } else {
            self.text
                .grapheme_indices(true)
                .map(|(pos, _)| pos)
                .find(|&pos| pos >= caret)
                .unwrap_or(self.text.len())
        };
        self.jump(boundary, false);
        self.stops.clear();
        Ok(true)
    }

    fn erase(&mut self, back: bool, mods: ModifiersState) -> Result<bool> {
        if self.range().is_empty() {
            let word = if cfg!(target_os = "macos") {
                mods.alt_key()
            } else {
                mods.control_key()
            };
            self.anchor = match (cfg!(target_os = "macos") && mods.super_key(), back) {
                (true, true) => 0,
                (true, false) => self.text.len(),
                (false, true) => self.previous(word),
                (false, false) => self.next(word),
            };
        }
        self.replace("")
    }

    fn insert(&mut self, input: Zeroizing<String>) -> Result<bool> {
        if input.is_empty() {
            return Ok(false);
        }
        if input.len() > MAX_BYTES {
            bail!("粘贴内容超过单行长度限制")
        }
        if !input.contains(char::is_control) {
            return self.replace(&input);
        }
        if !self.copyable {
            bail!("密码或密钥中含有换行或控制字符，请核对后再输入")
        }
        let mut clean = Zeroizing::new(String::with_capacity(input.len()));
        for c in input.chars() {
            match c {
                '\n' | '\t' => clean.push(' '),
                c if c.is_control() => (),
                c => clean.push(c),
            }
        }
        if clean.is_empty() {
            return Ok(false);
        }
        self.replace(&clean)
    }
}

/// 每页拥有一个表单。重置、覆盖或释放时，字段值和未确认的组词均由 Zeroizing 清理。
#[derive(Default)]
pub struct Form {
    fields: HashMap<String, Field>,
    active: String,
    preedit: Zeroizing<String>,
}

impl Form {
    pub fn field(&self, id: &str) -> &str {
        self.fields.get(id).map_or("", |f| f.text.as_str())
    }

    pub fn set(&mut self, id: &str, value: impl Into<String>) {
        if self.focused(id) {
            self.preedit.zeroize();
        }
        let text = Zeroizing::new(value.into());
        let cursor = text.len();
        self.fields.insert(
            id.into(),
            Field {
                text,
                cursor,
                anchor: cursor,
                ..Field::default()
            },
        );
    }

    pub fn active_id(&self) -> &str {
        &self.active
    }

    pub fn select_all(&mut self, id: &str) {
        self.focus(id);
        self.preedit.zeroize();
        if let Some(field) = self.fields.get_mut(id) {
            field.anchor = 0;
            field.cursor = field.text.len();
        }
    }

    pub fn active(&self) -> bool {
        !self.active.is_empty()
    }

    pub fn focused(&self, id: &str) -> bool {
        self.active == id
    }

    /// 传入空字符串结束当前输入。切换输入框时不提交旧输入法候选文本。
    pub fn focus(&mut self, id: &str) {
        if self.active != id {
            self.preedit.zeroize();
            if !id.is_empty() {
                self.fields.entry(id.to_owned()).or_default();
            }
            self.active = id.to_owned();
        }
    }

    /// 取绘制时记录的实际字素间距，适配中英文混排、变长字形与横向滚动。
    pub fn click(&mut self, id: &str, x: f32, shift: bool) {
        let extend = shift && self.focused(id);
        self.focus(id);
        self.preedit.zeroize();
        let Some(f) = self.fields.get_mut(id) else {
            return;
        };
        f.jump(f.position(x), extend);
    }

    pub fn composing(&self) -> bool {
        !self.preedit.is_empty()
    }

    /// 右键只根据实际选区和字段权限生成菜单，不读取剪贴板或提交候选字。
    pub(crate) fn context(&mut self, id: &str, x: f32) -> Option<(bool, bool, bool)> {
        if self.composing() || id.is_empty() || !x.is_finite() {
            return None;
        }
        let focused = self.focused(id);
        let f = self.fields.get_mut(id)?;
        if f.stops.is_empty() {
            return None;
        }
        if !focused || !f.selected_at(x) {
            f.jump(f.position(x), false);
        }
        let state = (!f.range().is_empty(), !f.text.is_empty(), f.copyable);
        self.focus(id);
        Some(state)
    }

    pub fn clear_fields(&mut self) {
        *self = Self::default();
    }
}

/// 将提交过的值变更送回面板，候选文本和选区移动仅影响输入框。
pub fn handle(ctx: &mut Ctx, input: Input) -> Result<Option<Input>> {
    if !ctx.form.active() {
        return Ok(Some(input));
    }
    let id = ctx.form.active.clone();
    let Some(field) = ctx.form.fields.get_mut(&id) else {
        return Ok(Some(input));
    };
    let changed = match input {
        Input::Preedit(s) => {
            ctx.form.preedit = Zeroizing::new(s);
            return Ok(None);
        }
        Input::Insert(s) | Input::Paste(s) => {
            ctx.form.preedit.zeroize();
            field.insert(Zeroizing::new(s))?
        }
        Input::Key(key, mods) => {
            if !ctx.form.preedit.is_empty() {
                if key == Key::Named(NamedKey::Escape) {
                    ctx.form.preedit.zeroize();
                }
                return Ok(None);
            }
            let command = if cfg!(target_os = "macos") {
                mods.super_key()
            } else {
                mods.control_key() && !mods.alt_key()
            };
            match &key {
                Key::Named(NamedKey::Enter) => return Ok(Some(Input::Submit(id))),
                // 查询框的上下键控制结果行，左右键仍在文字中移动。组词时由上方的输入法分支接管。
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)
                    if matches!(id.as_str(), "palette.query" | "destination.query") =>
                {
                    return Ok(Some(Input::Key(key, mods)));
                }
                Key::Named(NamedKey::Backspace) => field.erase(true, mods)?,
                Key::Named(NamedKey::Delete) => field.erase(false, mods)?,
                Key::Named(
                    k @ (NamedKey::Home
                    | NamedKey::End
                    | NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown),
                ) => {
                    field.navigate(*k, mods);
                    return Ok(None);
                }
                Key::Character(c) if command && c.eq_ignore_ascii_case("a") => {
                    field.anchor = 0;
                    field.cursor = field.text.len();
                    return Ok(None);
                }
                Key::Character(c)
                    if command && (c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("x")) =>
                {
                    if !field.copyable || field.range().is_empty() {
                        return Ok(None);
                    }
                    let text = Zeroizing::new(field.text[field.range()].to_owned());
                    ctx.copy(&text)?;
                    if c.eq_ignore_ascii_case("c") {
                        return Ok(None);
                    }
                    ctx.form
                        .fields
                        .get_mut(&id)
                        .context("焦点已切换")?
                        .replace("")?
                }
                Key::Character(c) if command && c.eq_ignore_ascii_case("v") => {
                    let value = Zeroizing::new(ctx.paste()?);
                    ctx.form
                        .fields
                        .get_mut(&id)
                        .context("焦点已切换")?
                        .insert(value)?
                }
                _ => return Ok(Some(Input::Key(key, mods))),
            }
        }
        other => return Ok(Some(other)),
    };
    Ok(changed.then_some(Input::Change(id)))
}

fn mask(value: &str, secret: bool) -> std::borrow::Cow<'_, str> {
    if secret {
        "•".repeat(value.graphemes(true).count()).into()
    } else {
        value.into()
    }
}

/// 只将可见文本（或密码掩码）交给渲染器，保存字素的横坐标用于点击选区。
fn positions(frame: &mut Frame<'_>, f: &mut Field, secret: bool, font: f32) {
    f.stops.clear();
    f.stops.push((0, 0.0));
    if secret {
        let advance = frame.measure(FontKind::Ui, font, "•");
        for (i, (pos, part)) in f.text.grapheme_indices(true).enumerate() {
            f.stops.push((pos + part.len(), (i + 1) as f32 * advance));
        }
    } else {
        let mut chars = Zeroizing::new(Vec::with_capacity(f.text.chars().count()));
        chars.extend(f.text.chars());
        let widths = frame.advances_faux(FontKind::Ui, Faux::default(), font, &chars);
        let mut advances = widths.into_iter();
        let mut x = 0.0;
        for (pos, part) in f.text.grapheme_indices(true) {
            x += advances.by_ref().take(part.chars().count()).sum::<f32>();
            f.stops.push((pos + part.len(), x));
        }
    }
}

/// 标题和金额主输入区的字号、选区和点击映射必须一起放大。
struct Geometry {
    font: f32,
    clip: Rect,
    radius: f32,
    lock: bool,
}

impl Geometry {
    fn new(r: Rect, id: &str, secret: bool) -> Self {
        let large = r.h >= 60. && id == "amount";
        let title = r.h >= 50. && id == "noteTitle";
        let padding = if title {
            12.
        } else if large {
            20.
        } else {
            (r.h * 0.36).clamp(9., 16.)
        };
        let mut clip = r.inset(padding, 3.);
        let lock = secret && clip.w >= 95. && clip.h >= 20.;
        if lock {
            clip.w -= 22.;
        }
        Self {
            font: if large || title {
                28.
            } else if id == "palette.query" {
                18.
            } else {
                14.
            },
            clip,
            radius: (r.h * 0.43).min(24.).min(r.w * 0.5),
            lock,
        }
    }
}

/// 只绘制输入框本身的材质，避免采样底下的文本。密码框以不透明底色隔开后层。
fn surface(ui: &mut Ui<'_, '_>, r: Rect, radius: f32, focused: bool, secret: bool) {
    let solid = ui.surface.reduced_transparency;
    let hover = ui.hover(r);
    if !solid {
        let tint = if focused {
            crate::theme::accent().alpha(0.16)
        } else {
            crate::theme::ink().alpha(0.085)
        };
        // 半透明底会显出跳过内部像素的矩形边缘，因此完整绘制投影。
        ui.f.shadow(r, radius, 5., 1.3, tint, None);
    }
    if focused {
        let halo = r.inset(-1.25, -1.25);
        ui.f.stroke_rounded(
            halo,
            radius + 1.25,
            StrokeStyle::new(2.5),
            if solid {
                crate::theme::accent()
            } else {
                crate::theme::accent().alpha(0.38)
            },
            r.inset(-3., -3.),
        );
    }
    if solid {
        ui.fill(r, crate::theme::card(), radius);
    } else {
        let alpha: f32 = if secret {
            1.
        } else if focused || hover {
            0.89
        } else {
            0.68
        };
        let frost = if focused {
            crate::theme::tint().mix(crate::theme::card(), 0.5)
        } else {
            crate::theme::pair(0xf1f6fc, 0x122944)
        };
        ui.f.fill_gradient(
            r,
            radius,
            GradientShape::Linear(180.),
            &[
                ColorStop::new(crate::theme::card().alpha((alpha + 0.18).min(1.0)), 0.),
                ColorStop::new(crate::theme::card().alpha(alpha), 0.48),
                ColorStop::new(frost.alpha(alpha), 1.),
            ],
            r,
        );
        let shine = Rect::new(r.x, r.y, r.w, r.h * 0.46);
        ui.f.stroke_rounded(
            r.inset(1.25, 1.25),
            radius - 1.25,
            StrokeStyle::new(1.),
            WHITE.alpha(if crate::theme::dark() { 0.12 } else { 0.97 }),
            shine,
        );
    }
    let rim = if focused {
        crate::theme::accent()
    } else if solid {
        if hover {
            crate::theme::accent()
        } else {
            crate::theme::muted()
        }
    } else if hover {
        crate::theme::accent().alpha(0.46)
    } else {
        crate::theme::ink().alpha(0.14)
    };
    ui.border(r, rim, radius);
}

fn lock_glyph(ui: &mut Ui<'_, '_>, r: Rect, focused: bool) {
    let x = r.right() - 20.;
    let y = r.y + r.h * 0.5;
    let mut path = Path::new();
    path.move_to(x - 3.2, y - 1.5)
        .line_to(x - 3.2, y - 3.4)
        .cubic_to(x - 3.2, y - 7.8, x + 3.2, y - 7.8, x + 3.2, y - 3.4)
        .line_to(x + 3.2, y - 1.5)
        .rounded_rect(Rect::new(x - 5., y - 1.5, 10., 7.7), 2.)
        .move_to(x, y + 1.1)
        .line_to(x, y + 3.7);
    ui.f.stroke_path(
        &path,
        StrokeStyle::new(1.35),
        if focused {
            crate::theme::accent()
        } else {
            crate::theme::muted()
        },
        r,
    );
}

enum Display {
    Plain,
    Secret,
    CheckPassword { visible: bool },
}

pub fn paint(ui: &mut Ui<'_, '_>, r: Rect, id: &str, hint: &str, secret: bool) {
    let display = if secret {
        Display::Secret
    } else {
        Display::Plain
    };
    paint_field(ui, r, id, hint, display);
}

/// 仅用于主动核对建库密码。右侧预留给显示开关，复制策略始终与密码框一致。
pub fn paint_password(ui: &mut Ui<'_, '_>, r: Rect, id: &str, hint: &str, visible: bool) {
    if r.intersect(ui.f.bounds()).h > 0. {
        ui.surface.tabs.push(id.to_owned());
    }
    paint_field(ui, r, id, hint, Display::CheckPassword { visible });
}

/// 绘制一个单行输入框。候选词替代选区显示，可左右滚动跟随光标。
fn paint_field(ui: &mut Ui<'_, '_>, r: Rect, id: &str, hint: &str, display: Display) {
    if r.w < 4. || r.h < 4. || r.intersect(ui.f.bounds()).h <= 0. {
        return;
    }
    let focused = ui.ctx.form.focused(id);
    let secret = !matches!(display, Display::Plain);
    let Geometry {
        font,
        clip,
        radius,
        lock,
    } = Geometry::new(r, id, secret);
    ui.hit(r, &format!("$field:{id}"));
    // 搜索栏与文档标题直接在各自的页面上编辑。
    if !matches!(id, "library.query" | "palette.query" | "noteTitle") || secret {
        surface(ui, r, radius, focused, secret);
    }
    if lock && matches!(display, Display::Secret) {
        lock_glyph(ui, r, focused);
    }
    if clip.w <= 0.0 || clip.h <= 0.0 {
        return;
    }
    let f = ui.ctx.form.fields.entry(id.to_owned()).or_default();
    f.copyable = !secret;
    let composing = focused && !ui.ctx.form.preedit.is_empty();
    let masked = match display {
        Display::Plain => false,
        Display::Secret => true,
        Display::CheckPassword { visible } => !visible || !focused || composing,
    };
    positions(ui.f, f, masked, font);

    let x_at = |pos| {
        f.stops
            .binary_search_by_key(&pos, |s| s.0)
            .map_or(0.0, |i| f.stops[i].1)
    };
    let selected = f.range();
    let a = x_at(selected.start);
    let b = x_at(selected.end);
    let preedit = if composing {
        mask(ui.ctx.form.preedit.as_str(), secret)
    } else {
        "".into()
    };
    let pre_width = ui.f.measure(FontKind::Ui, font, &preedit);
    let caret = if composing {
        a + pre_width
    } else {
        x_at(f.cursor)
    };
    let size = x_at(f.text.len()) + if composing { pre_width - (b - a) } else { 0.0 };
    if focused {
        let room = (clip.w - 2.0).max(0.0);
        f.scroll = f
            .scroll
            .clamp((caret - room).max(0.0), caret.max(0.0))
            .min((size - room).max(0.0));
    } else {
        f.scroll = 0.0;
    }
    let x = clip.x - f.scroll;
    let mid = r.y + r.h * 0.5;
    let m = ui.f.metrics(FontKind::Ui, font);
    let base = mid + (m.ascent - m.descent) * 0.5;
    let bar_height = (font * 1.28).min(clip.h);
    let top = mid - bar_height * 0.5;
    if focused && (composing || a < b) {
        let width = if composing { pre_width } else { b - a };
        let highlight = if composing {
            crate::theme::tint()
        } else {
            crate::theme::accent().mix(crate::theme::card(), 0.25)
        };
        ui.f.rect_clipped(
            Rect::new(x + a, top - 1., width, bar_height + 2.),
            highlight,
            3.5,
            clip,
        );
    }
    if composing {
        let before = mask(&f.text[..selected.start], secret);
        let after = mask(&f.text[selected.end..], secret);
        ui.f.text(
            FontKind::Ui,
            font,
            x,
            base,
            &before,
            crate::theme::ink(),
            clip,
        );
        ui.f.text(
            FontKind::Ui,
            font,
            x + a,
            base,
            &preedit,
            crate::theme::accent(),
            clip,
        );
        ui.f.rect_clipped(
            Rect::new(x + a, top + bar_height - 0.5, pre_width, 1.5),
            crate::theme::accent(),
            0.75,
            clip,
        );
        ui.f.text(
            FontKind::Ui,
            font,
            x + caret,
            base,
            &after,
            crate::theme::ink(),
            clip,
        );
    } else if f.text.is_empty() {
        ui.f.text(
            FontKind::Ui,
            font,
            x,
            base,
            hint,
            crate::theme::muted(),
            clip,
        );
    } else {
        let text = mask(&f.text, masked);
        ui.f.text(
            FontKind::Ui,
            font,
            x,
            base,
            &text,
            crate::theme::ink(),
            clip,
        );
    }
    for (byte, stop) in &mut f.stops {
        if composing && *byte >= selected.end {
            *stop += pre_width - (b - a);
        }
        *stop += x;
    }
    if focused {
        let bar = Rect::new(x + caret, top, 2., bar_height).intersect(clip);
        ui.f.rounded(bar, crate::theme::accent(), 1.);
        ui.ime(bar.x, bar.bottom());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_respects_selected_graphemes_and_secret_fields() {
        let mut form = Form::default();
        form.set("title", "甲👩‍🚀乙");
        form.focus("title");
        let f = form.fields.get_mut("title").unwrap();
        f.copyable = true;
        let end = "甲👩‍🚀".len();
        f.stops = vec![(0, 8.), (3, 24.), (end, 48.), (end + 3, 64.)];
        f.anchor = 3;
        f.cursor = end;
        assert_eq!(form.context("title", 47.), Some((true, true, true)));
        let f = &form.fields["title"];
        assert_eq!(&f.text[f.range()], "👩‍🚀");
        assert_eq!(form.context("title", 55.), Some((false, true, true)));
        assert_eq!(form.fields["title"].cursor, end);
        form.set("secret", "示例");
        form.fields.get_mut("secret").unwrap().stops = vec![(0, 8.), (3, 16.), (6, 24.)];
        form.select_all("secret");
        assert_eq!(form.context("secret", 20.), Some((true, true, false)));
        form.preedit.push_str("pin");
        assert_eq!(form.context("title", 12.), None);
        assert!(form.focused("secret") && form.composing());
        assert_eq!(form.fields["secret"].range(), 0..6);
    }

    #[test]
    fn enlarged_amount_field_preserves_the_text_inset() {
        let r = Rect::new(21., 12., 280., 60.);
        let amount = Geometry::new(r, "amount", false);
        assert_eq!(amount.font, 28.);
        assert_eq!(amount.clip.x, r.x + 20.);
        assert_eq!(amount.clip.right(), r.right() - 20.);
        assert_eq!(Geometry::new(r, "name", false).font, 14.);
        assert_eq!(
            Geometry::new(Rect { h: 38., ..r }, "amount", false).font,
            14.
        );
    }

    #[test]
    fn secret_field_keeps_text_outside_the_lock_glyph() {
        let r = Rect::new(0., 0., 330., 42.);
        let field = Geometry::new(r, "password", true);
        assert!(field.lock);
        assert!(field.clip.right() < r.right() - 26.);
        assert!(!Geometry::new(Rect { w: 64., ..r }, "password", true).lock);
    }

    #[test]
    fn extended_clusters_survive_selection_and_erase() -> Result<()> {
        let mut f = Field::default();
        f.replace("早👩‍🌾e\u{301}春")?;
        f.navigate(NamedKey::ArrowLeft, ModifiersState::SHIFT);
        assert_eq!(&f.text[f.range()], "春");
        f.erase(true, ModifiersState::empty())?;
        f.erase(true, ModifiersState::empty())?;
        assert_eq!(f.text.as_str(), "早👩‍🌾");
        f.erase(true, ModifiersState::empty())?;
        assert_eq!(f.text.as_str(), "早");
        Ok(())
    }

    #[test]
    fn inserted_joiner_keeps_caret_on_a_valid_boundary() -> Result<()> {
        let mut f = Field::default();
        f.replace("👨👧")?;
        f.jump("👨".len(), false);
        f.replace("\u{200d}")?;
        assert_eq!(f.cursor, f.text.len());
        assert_eq!(mask(f.text.as_str(), true), "•");
        Ok(())
    }

    #[test]
    fn secret_input_rejects_controls_without_destroying_selection() -> Result<()> {
        let mut f = Field::default();
        f.replace("临时")?;
        f.anchor = 0;
        assert!(f.insert(Zeroizing::new("换行\n".to_owned())).is_err());
        assert_eq!(&f.text[f.range()], "临时");
        Ok(())
    }

    #[test]
    fn focusing_another_field_cancels_composition_and_preserves_committed_text() {
        let mut form = Form::default();
        form.set("one", "正文");
        form.focus("one");
        form.preedit.push_str("pin");
        form.focus("two");
        assert!(form.preedit.is_empty());
        assert_eq!(form.field("one"), "正文");
        form.clear_fields();
        assert!(!form.active());
        assert!(form.field("one").is_empty());
    }

    #[test]
    fn preedit_does_not_submit_or_change_the_field_until_commit() -> Result<()> {
        let data = tempfile::tempdir()?;
        let mut ctx = Ctx::new(data.path().join("test-vault"))?;
        ctx.focus("name");
        assert!(handle(&mut ctx, Input::Preedit("huo".into()))?.is_none());
        assert!(ctx.field("name").is_empty());
        let enter = || Input::Key(Key::Named(NamedKey::Enter), ModifiersState::empty());
        assert!(handle(&mut ctx, enter())?.is_none());
        assert!(
            matches!(handle(&mut ctx, Input::Insert("火".into()))?, Some(Input::Change(id)) if id=="name")
        );
        assert_eq!(ctx.field("name"), "火");
        assert!(matches!(handle(&mut ctx, enter())?, Some(Input::Submit(id)) if id=="name"));
        Ok(())
    }

    #[test]
    fn password_and_ime_pixels_depend_only_on_cluster_count() -> Result<()> {
        let data = tempfile::tempdir()?;
        let mut ctx = Ctx::new(data.path().join("test-vault"))?;
        let mut renderer =
            plinth_render::Renderer::offscreen(280., 60., 2., crate::theme::panel(), None, None)
                .map_err(|err| anyhow!(err))?;
        let mut render = |value: &str, candidate: &str, solid: bool| -> Result<Vec<u32>> {
            let mut surface = Surface {
                reduced_transparency: solid,
                ..Default::default()
            };
            let area = Rect::new(10., 8., 260., 44.);
            ctx.set("secret", value);
            ctx.focus("secret");
            assert!(handle(&mut ctx, Input::Preedit(candidate.into()))?.is_none());
            renderer.invalidate();
            assert!(renderer.draw(|f| {
                let mut ui = Ui {
                    f,
                    ctx: &mut ctx,
                    surface: &mut surface,
                };
                ui.fill(ui.f.bounds(), crate::theme::panel(), 0.);
                ui.field(area, "secret", "", true);
            }));
            assert!(surface.ime.is_some_and(|(x, y)| area.contains(x, y)));
            Ok(renderer.image().context("没有离屏图像")?.pixels.clone())
        };
        for solid in [false, true] {
            let first = render("abc", "xy", solid)?;
            let second = render("夏👩‍🌾日", "柳树", solid)?;
            assert!(first == second);
        }
        Ok(())
    }

    #[test]
    fn checking_a_password_only_changes_visible_pixels_while_focused() -> Result<()> {
        let data = tempfile::tempdir()?;
        let mut ctx = Ctx::new(data.path().join("test-vault"))?;
        let mut renderer =
            plinth_render::Renderer::offscreen(280., 60., 1., crate::theme::panel(), None, None)
                .map_err(|err| anyhow!(err))?;
        let mut render = |visible, focused, candidate: &str| -> Result<Vec<u32>> {
            let mut surface = Surface::default();
            ctx.set("credential", "example-one");
            ctx.focus(if focused { "credential" } else { "" });
            if focused {
                assert!(handle(&mut ctx, Input::Preedit(candidate.into()))?.is_none());
            }
            renderer.invalidate();
            assert!(renderer.draw(|f| {
                let mut ui = Ui {
                    f,
                    ctx: &mut ctx,
                    surface: &mut surface,
                };
                ui.fill(ui.f.bounds(), crate::theme::panel(), 0.);
                paint_password(
                    &mut ui,
                    Rect::new(10., 8., 260., 44.),
                    "credential",
                    "",
                    visible,
                );
            }));
            assert!(!ctx.form.fields["credential"].copyable);
            Ok(renderer.image().context("没有离屏图像")?.pixels.clone())
        };
        assert!(render(true, true, "")? != render(false, true, "")?);
        assert!(render(true, false, "")? == render(false, false, "")?);
        assert!(render(true, true, "foo")? == render(false, true, "bar")?);
        Ok(())
    }

    #[test]
    fn secret_shortcuts_never_cut_or_copy() -> Result<()> {
        let data = tempfile::tempdir()?;
        let mut ctx = Ctx::new(data.path().join("test-vault"))?;
        ctx.set("field", "合成样本");
        ctx.focus("field");
        let command = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::CONTROL
        };
        for ch in ["a", "x", "c"] {
            assert!(handle(&mut ctx, Input::Key(Key::Character(ch.into()), command))?.is_none());
        }
        assert_eq!(ctx.field("field"), "合成样本");
        Ok(())
    }
}
