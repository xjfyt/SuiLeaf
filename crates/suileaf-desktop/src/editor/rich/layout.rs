//! 为当前打开的笔记维护一份解析快照。普通编辑增量更新语法树，滚动时仅补排新进入视口的块。

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use plinth_render::{Color, Frame, Rect};
use plinth_richtext::{
    ByteOffset, DocumentSession, Key, Laid, LayoutInput, Memo, NEAR_BLOCKS, Near, SessionInput,
    SourceBridge, layout::TextDirection,
};
use plinth_syntax::TokenKind;
use plinth_theme::{QuoteStyle, TableStyle, TypesetStyle};
use plinth_typeset::{ImageMetrics, ImageStatus, NoteEmbed};
use ropey::Rope;

use super::{Image, appearance::Appearance, tables::Widths};

pub(super) const BASE: f32 = 17.0;
pub(super) const LINE_HEIGHT: f32 = 1.72;

const STYLE: TypesetStyle = {
    let mut style = TypesetStyle::BUILTIN;
    style.line_height = LINE_HEIGHT;
    style.paragraph_gap = 0.76;
    style.headings[0].scale = 1.68;
    style.headings[1].scale = 1.36;
    style.headings[2].scale = 1.16;
    style.quote = QuoteStyle::Tinted;
    style.quote_bar_width = Some(3.0);
    style.quote_radius = 6.0;
    style.code_radius = 8.0;
    // 保留 Grid 以让长表格启用 Plinth 的单行增量排版。
    style.table = TableStyle::Grid;
    style.table_scale = 0.91;
    style.table_padding_y = Some(0.48);
    style.hr_height = 1.0;
    style
};

#[derive(Default)]
pub(super) struct Assets {
    pub(super) images: HashMap<PathBuf, Image>,
    pub(super) table_titles: Option<crate::tree::TableTitles>,
    pub(super) revision: u64,
}

impl ImageMetrics for Assets {
    fn image_status(&self, path: &Path) -> Option<ImageStatus> {
        Some(
            self.images
                .get(path)
                .map_or(ImageStatus::Failed, |image| ImageStatus::Ready {
                    width: image.width,
                    height: image.height,
                    density: 1,
                }),
        )
    }

    fn note_embed(&self, url: &str) -> Option<&NoteEmbed> {
        // 仅作为卡片标签。打开时由宿主解析目标并验证访问权限。
        static TABLE: LazyLock<NoteEmbed> =
            LazyLock::new(|| NoteEmbed::Found(PathBuf::from("打开数据表/关联表格")));
        static NOTE: LazyLock<NoteEmbed> =
            LazyLock::new(|| NoteEmbed::Found(PathBuf::from("打开笔记/关联笔记")));
        if let Some(id) = url.strip_prefix("table:") {
            if !valid_id(id) {
                return None;
            }
            Some(
                self.table_titles
                    .as_ref()
                    .and_then(|names| names.get(id))
                    .unwrap_or(&TABLE),
            )
        } else {
            valid_id(url).then_some(&*NOTE)
        }
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// 只接受应用内附件地址，返回内存缓存的键，不解析文件路径或发起网络请求。
pub(super) fn image_path(url: &str) -> Option<PathBuf> {
    let id = url.strip_prefix("asset://")?;
    valid_id(id).then(|| PathBuf::from(id))
}

pub(super) struct Document {
    pub(super) session: DocumentSession<u64>,
    pub(super) rope: Rope,
    pub(super) assets: Assets,
    pub(super) appearance: Appearance,
    pub(super) has_table_embed: bool,
    pub(super) widths: Widths,
    memo: Memo,
    toggled: HashSet<u64>,
}

impl Default for Document {
    fn default() -> Self {
        let mut session = DocumentSession::default();
        session.reset(Some(1));
        session.set_preserve_line_breaks(true);
        Self {
            session,
            rope: Rope::new(),
            assets: Assets::default(),
            appearance: Appearance::default(),
            has_table_embed: false,
            widths: Widths::default(),
            memo: Memo::default(),
            toggled: HashSet::new(),
        }
    }
}

/// 先按连续块比较，仅在首个变更块内逐字节查找。避免为了增量解析长期保留额外的明文副本。
fn prefix(previous: &Rope, source: &str) -> usize {
    let mut start = 0;
    for chunk in previous.chunks() {
        let rest = &source.as_bytes()[start..];
        if !rest.starts_with(chunk.as_bytes()) {
            start += chunk
                .bytes()
                .zip(rest.iter().copied())
                .take_while(|(a, b)| a == b)
                .count();
            break;
        }
        start += chunk.len();
    }
    source.floor_char_boundary(start)
}

/// 连续输入可能在同一帧到达。合并为一次替换，并使旧、新两段的端点均为 UTF-8 边界。
fn change(previous: &Rope, source: &str) -> Option<(Range<usize>, Range<usize>)> {
    let start = prefix(previous, source);
    let old_len = previous.len_bytes();
    if old_len == start && source.len() == start {
        return None;
    }
    let mut tail = 0;
    let limit = old_len.min(source.len()) - start;
    for chunk in previous.chunks_at_byte(old_len).0.reversed() {
        if tail == limit {
            break;
        }
        let n = (limit - tail).min(chunk.len());
        let end = source.len() - tail;
        let left = &chunk.as_bytes()[chunk.len() - n..];
        let right = &source.as_bytes()[end - n..end];
        if left != right {
            tail += left
                .iter()
                .zip(right)
                .rev()
                .take_while(|(a, b)| a == b)
                .count();
            break;
        }
        tail += n;
    }
    tail = source.len() - source.ceil_char_boundary(source.len() - tail);
    Some((start..old_len - tail, start..source.len() - tail))
}

impl Document {
    pub(super) fn matches(&self, source: &str) -> bool {
        self.rope.len_bytes() == source.len() && prefix(&self.rope, source) == source.len()
    }

    /// 先把宿主的改动同步给 Rope，再交由解析器做局部或整篇重排。返回是否更新了解析快照。
    pub(super) fn settle(&mut self, source: &str) -> bool {
        let edit = if self.session.parsed.is_none() {
            self.rope = Rope::from_str(source);
            None
        } else {
            let Some((old, new)) = change(&self.rope, source) else {
                return false;
            };
            let from = self.rope.byte_to_char(old.start);
            let to = self.rope.byte_to_char(old.end);
            self.rope.remove(from..to);
            self.rope.insert(from, &source[new.clone()]);
            Some((ByteOffset::range(old), ByteOffset::range(new)))
        };
        self.has_table_embed = source.contains("![[table:");
        self.session.dispatch(SessionInput::Settle {
            rope: &self.rope,
            edit,
        });
        if let Some(parsed) = self.session.parsed.as_deref() {
            self.widths.settle(source, parsed);
        }
        true
    }

    pub(super) fn toggle(&mut self, id: u64) {
        if !self.toggled.remove(&id) {
            self.toggled.insert(id);
        }
        self.session.unmount_view();
    }

    pub(super) fn layout(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        caret: usize,
        focused: bool,
        preedit: &str,
        scroll: f32,
    ) {
        let Some(parsed) = self.session.parsed.as_deref() else {
            return;
        };
        let serial = self.session.parse_serial;
        let rev = serial as u64;
        let live = if focused {
            SourceBridge::new(&self.rope, parsed, rev, Some(rev)).leaf_at(caret)
        } else {
            None
        };
        let live_key = live.as_ref().map(|leaf| leaf.key(preedit));
        let near = Near {
            rows: (scroll - 2.0 * area.h, scroll + 3.0 * area.h),
            blocks: live
                .iter()
                .map(|leaf| leaf.block.saturating_sub(NEAR_BLOCKS)..leaf.block + NEAR_BLOCKS + 1)
                .collect(),
        };
        let palette = self.appearance.palette;
        let token = |kind| palette.token(kind);
        let key = Key {
            width: area.w.max(1.0),
            base: BASE,
            line_height: LINE_HEIGHT,
            paragraph_gap: STYLE.paragraph_gap,
            first_line_indent: 0,
            text_direction: TextDirection::Auto,
            letter_spacing: 0.0,
            fonts: 1,
            theme_rev: self.appearance.revision,
            text: palette.ink,
            background: palette.bg,
            images: self.assets.revision,
            numbers: false,
            tall: area.h.max(480.0),
            horizontal_scroll: true,
            code_toolbar: true,
            code_word_wrap: true,
            table_horizontal_scroll: true,
            task_strikethrough: true,
            mermaid_enabled: true,
            math_left_align: false,
            hide_front_matter: false,
            hide_syntax: false,
            base_embeds_rev: 0,
        };
        if let Some(laid) = self.session.layout.as_mut().filter(|l| l.key == key) {
            if laid.matches_frame(
                key,
                serial,
                live_key.as_ref(),
                0,
                self.widths.revision,
                &near,
                area.h,
            ) {
                return;
            }
            if laid.can_resume(key, serial, live_key.as_ref(), 0, self.widths.revision) {
                laid.refresh_near(
                    layout_input(
                        &self.rope,
                        &self.assets,
                        &self.widths,
                        &self.toggled,
                        &self.appearance,
                        &token,
                        preedit,
                        &mut self.memo,
                    ),
                    frame,
                    parsed,
                    live.as_ref(),
                    near,
                );
                return;
            }
            if laid
                .patch_edited(
                    layout_input(
                        &self.rope,
                        &self.assets,
                        &self.widths,
                        &self.toggled,
                        &self.appearance,
                        &token,
                        preedit,
                        &mut self.memo,
                    ),
                    frame,
                    parsed,
                    serial,
                    live.as_ref(),
                    near.clone(),
                )
                .is_some()
            {
                return;
            }
        }
        let old = self.session.layout.take();
        let reusable = old
            .as_ref()
            .filter(|l| l.key == key)
            .map(Laid::fresh)
            .unwrap_or_default();
        let (mut laid, _) = Laid::build(
            layout_input(
                &self.rope,
                &self.assets,
                &self.widths,
                &self.toggled,
                &self.appearance,
                &token,
                preedit,
                &mut self.memo,
            ),
            frame,
            parsed,
            key,
            serial,
            live.as_ref(),
            reusable,
            None,
            Some(near),
        );
        laid.restore_hscroll_from(old.as_ref());
        self.session.mount_view(laid);
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_input<'a>(
    rope: &'a Rope,
    assets: &'a Assets,
    widths: &'a Widths,
    toggled: &'a HashSet<u64>,
    appearance: &'a Appearance,
    token: &'a dyn Fn(TokenKind) -> Color,
    preedit: &'a str,
    memo: &'a mut Memo,
) -> LayoutInput<'a> {
    LayoutInput {
        style: &STYLE,
        rope: Some(rope),
        preedit,
        surface: appearance.palette.bg,
        accent: appearance.palette.accent,
        colors: appearance.colors,
        dark: appearance.palette.dark,
        token,
        images: assets,
        image_path: &image_path,
        memo,
        toggled,
        editable: true,
        checked: true,
        properties: None,
        decorations: None,
        table_widths: (!widths.values.is_empty()).then_some(&widths.values),
        table_widths_rev: widths.revision,
        base_embeds: None,
        base_embeds_rev: 0,
        source_drawer: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_never_splits_related_characters_or_emoji() {
        for (a, b) in [
            ("中文", "中斋"),
            ("🕯️", "🕰️"),
            ("早\n安", "晚\n安"),
            ("A心", "A必"),
            ("abc", ""),
            ("", "笔记"),
            ("完", "完"),
        ] {
            let Some((old, new)) = change(&Rope::from_str(a), b) else {
                assert_eq!(a, b);
                continue;
            };
            let mut patched = a.to_owned();
            patched.replace_range(old, &b[new]);
            assert_eq!(patched, b);
        }
    }

    #[test]
    fn replacement_in_different_rope_chunks_keeps_the_common_tail() {
        let prefix = "风雨".repeat(600);
        let ending = "天晴".repeat(1300);
        let old = format!("{prefix}🕯️{ending}");
        let new = format!("{prefix}🕰️等候{ending}");
        let (removed, inserted) = change(&Rope::from_str(&old), &new).expect("replacement");
        let mut patched = old;
        patched.replace_range(removed, &new[inserted]);
        assert_eq!(patched, new);
    }

    #[test]
    fn multiple_edits_between_paints_do_not_leave_a_stale_rope() {
        let mut doc = Document::default();
        for s in [
            "",
            "# 甲\n乙",
            "# 今\n明",
            "晚饭 ￥36.50",
            "晚饭\n￥36.50",
            "",
        ] {
            doc.settle(s);
            assert_eq!(doc.rope.to_string(), s);
            let serial = doc.session.parse_serial;
            doc.settle(s);
            assert_eq!(doc.session.parse_serial, serial);
        }
    }

    #[test]
    fn markdown_cannot_load_arbitrary_paths() {
        for unsafe_url in [
            "file:///tmp/test",
            "https://example.invalid/a.jpg",
            "asset://../test",
            "asset://C:/private",
            "asset://",
            "asset://%2f",
            "/etc/passwd",
        ] {
            assert_eq!(image_path(unsafe_url), None);
        }
        assert_eq!(
            image_path("asset://photo-1"),
            Some(PathBuf::from("photo-1"))
        );
    }
}
