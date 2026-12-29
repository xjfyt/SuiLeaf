//! 按排版顺序合成块内的字形、装饰、矢量图和已解锁的内存图片。

use std::{collections::HashMap, path::PathBuf};

use plinth_render::{Color, FontKind, Frame, Rect, Stroke, StrokeStyle};
use plinth_typeset::{CODE_FOOTER, Item};

use super::{Image, Palette};

/// 以屏幕坐标 (x, y) 为块原点，在 clip 中绘制单个排版项。
/// 图片缺失或字节数与尺寸不符时用占位图标代替。
pub(super) fn draw(
    frame: &mut Frame<'_>,
    item: &Item,
    x: f32,
    y: f32,
    clip: Rect,
    images: &HashMap<PathBuf, Image>,
    palette: &Palette,
) {
    if clip.w <= 0.0 || clip.h <= 0.0 {
        return;
    }
    let place = |r: &Rect| Rect::new(r.x + x, r.y + y, r.w, r.h);
    match item {
        Item::Text {
            x: offset,
            baseline,
            text,
            font,
            faux,
            size,
            color,
            span,
        } => {
            let left = x + offset;
            let base = y + baseline;
            let Some(run) = span else {
                frame.text_faux(*font, *faux, *size, left, base, text, *color, clip);
                return;
            };
            // 沿用排版阶段的字宽，中文标点挤压和双向文字都与点击、选区共用几何。
            if run.rtl {
                frame.directional_text(
                    *font,
                    *faux,
                    *size,
                    (left, base),
                    text,
                    &run.advances,
                    true,
                    *color,
                    clip,
                );
            } else {
                frame.text_faux_advances(
                    *font,
                    *faux,
                    *size,
                    left,
                    base,
                    text,
                    &run.advances,
                    run.lead_shift,
                    *color,
                    clip,
                );
            }
            if run.preedit {
                let line = Rect::new(left, base + size * 0.18, run.advances.iter().sum(), 1.25);
                frame.rect_clipped(line, palette.accent, 0.5, clip);
            }
        }
        Item::Fill {
            rect,
            color,
            radius,
        } => frame.rect_clipped(place(rect), *color, *radius, clip),
        Item::Corners { rect, color, radii } => {
            frame.rect_corners(place(rect), *color, *radii, clip)
        }
        Item::Link {
            underline: Some((rule, ink)),
            ..
        } => {
            frame.rect_clipped(place(rule), ink.alpha(ink.a * 0.58), 0.0, clip);
        }
        Item::Check { rect, checked, .. } => checkbox(frame, place(rect), *checked, clip, palette),
        Item::Code {
            rect,
            toolbar: true,
            lang,
            ..
        } => code_label(frame, place(rect), lang, clip, palette),
        Item::Image { path, rect, .. } => {
            // path 只做缓存键。笔记中的 URL 不会触发本机文件读取或网络请求。
            let rect = place(rect);
            if let Some(image) = images.get(path).filter(|image| valid_image(image)) {
                frame.pixels_scaled(rect, image.width, image.height, &image.rgba, clip);
            } else {
                missing_image(frame, rect, clip, palette);
            }
        }
        Item::Path {
            strokes,
            width,
            color,
            rect,
        } => {
            let pad = width + 2.0;
            if !frame.intersects_damage(place(rect).inset(-pad, -pad)) {
                return;
            }
            // 公式中的分数线、根号和表格分隔线通常只有一两笔。
            let mut buffer = [Stroke::Line(0.0, 0.0, 0.0, 0.0); 16];
            let shifted = strokes.iter().map(|s| plinth_typeset::shift(*s, x, y));
            if strokes.len() <= buffer.len() {
                for (target, line) in buffer.iter_mut().zip(shifted) {
                    *target = line;
                }
                frame.stroke(&buffer[..strokes.len()], *width, *color, clip);
            } else {
                frame.stroke(&shifted.collect::<Vec<_>>(), *width, *color, clip);
            }
        }
        Item::Polygon {
            rect,
            points,
            color,
        } => {
            if frame.intersects_damage(place(rect).inset(-1.0, -1.0)) {
                let vertices: Vec<_> = points.iter().map(|&(a, b)| (x + a, y + b)).collect();
                frame.polygon(&vertices, *color, clip);
            }
        }
        // 表格、属性和公式的内容及描边由排版器输出成独立项，这里只剩命中区。
        Item::Control { .. }
        | Item::Table { .. }
        | Item::Spot { .. }
        | Item::Link {
            underline: None, ..
        }
        | Item::Code { toolbar: false, .. } => {}
    }
}

pub(super) fn valid_image(image: &Image) -> bool {
    image.width != 0
        && image.height != 0
        && (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(image.rgba.len())
}

fn missing_image(frame: &mut Frame<'_>, rect: Rect, clip: Rect, palette: &Palette) {
    frame.rect_clipped(rect, palette.panel, 6.0, clip);
    if rect.w < 24.0 || rect.h < 22.0 {
        return;
    }
    let (x, y) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let border = Rect::new(x - 9.0, y - 7.0, 18.0, 14.0);
    let ink = palette.muted.alpha(0.8);
    frame.stroke_rounded(border, 2.0, StrokeStyle::new(1.1), ink, clip);
    frame.stroke(
        &[
            Stroke::Circle(x - 4.0, y - 2.5, 1.25),
            Stroke::Line(x - 7.0, y + 4.0, x - 3.0, y + 0.5),
            Stroke::Line(x - 3.0, y + 0.5, x - 0.5, y + 2.5),
            Stroke::Line(x - 0.5, y + 2.5, x + 3.5, y - 2.0),
            Stroke::Line(x + 3.5, y - 2.0, x + 7.0, y + 2.5),
        ],
        1.1,
        ink,
        clip,
    );
}

fn checkbox(frame: &mut Frame<'_>, rect: Rect, checked: bool, clip: Rect, palette: &Palette) {
    if !checked {
        frame.stroke_rounded(
            rect.inset(0.65, 0.65),
            3.0,
            StrokeStyle::new(1.3),
            palette.muted,
            clip,
        );
        return;
    }
    frame.rect_clipped(rect, palette.accent, 3.5, clip);
    let x = |fraction: f32| rect.x + fraction * rect.w;
    let y = |fraction: f32| rect.y + fraction * rect.h;
    frame.stroke(
        &[
            Stroke::Line(x(0.22), y(0.51), x(0.41), y(0.7)),
            Stroke::Line(x(0.41), y(0.7), x(0.78), y(0.31)),
        ],
        (rect.w * 0.115).clamp(1.2, 2.5),
        if palette.dark {
            palette.bg
        } else {
            Color::hex(0xffffff)
        },
        clip,
    );
}

fn code_label(frame: &mut Frame<'_>, rect: Rect, lang: &str, clip: Rect, palette: &Palette) {
    let band = Rect::new(rect.x, rect.bottom() - CODE_FOOTER, rect.w, CODE_FOOTER);
    let visible = band.intersect(clip);
    if visible.w <= 0.0 || visible.h <= 0.0 {
        return;
    }
    // 限制长围栏元数据的测量与绘制成本。
    let prefix = lang
        .char_indices()
        .nth(32)
        .map_or(lang, |(end, _)| &lang[..end]);
    let label = prefix.split_whitespace().next().unwrap_or("text");
    let width = frame.measure(FontKind::Mono, 11.5, label);
    let left = (band.right() - width - 4.0).max(band.x);
    frame.text(
        FontKind::Mono,
        11.5,
        left,
        band.y + 17.0,
        label,
        palette.muted,
        visible,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use plinth_render::Renderer;

    #[test]
    fn missing_and_truncated_pixels_are_rejected() {
        for (width, height, bytes) in [(0, 5, 0), (2, 2, 15), (u32::MAX, u32::MAX, 8)] {
            assert!(!valid_image(&Image {
                width,
                height,
                rgba: vec![0; bytes]
            }));
        }
    }

    #[test]
    fn asset_is_translated_and_clipped_in_screen_coordinates() {
        let path = PathBuf::from("asset://example");
        let item = Item::Image {
            path: path.clone(),
            rect: Rect::new(1.0, 2.0, 5.0, 6.0),
            at: None,
        };
        let cache = HashMap::from([(
            path,
            Image {
                width: 1,
                height: 1,
                rgba: vec![20, 40, 60, 255],
            },
        )]);
        let mut canvas = Renderer::offscreen(24.0, 24.0, 1.0, Color::hex(0xffffff), None, None)
            .expect("offscreen renderer");
        canvas.draw(|frame| {
            draw(
                frame,
                &item,
                4.0,
                8.0,
                Rect::new(7.0, 6.0, 16.0, 10.0),
                &cache,
                &super::super::appearance::Appearance::default().palette,
            )
        });
        let image = canvas.image().expect("rendered frame");
        let pixel = |x: usize, y: usize| image.pixels[y * image.width as usize + x] & 0xffffff;
        assert_eq!(pixel(6, 11), 0xffffff);
        assert_eq!(pixel(8, 9), 0xffffff);
        assert_eq!(pixel(8, 12), 0x14283c);
        assert_eq!(pixel(11, 12), 0xffffff);
    }
}
