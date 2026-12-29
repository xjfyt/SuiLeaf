//! 图标改名或增加变体时，检查两种有效像素密度下的覆盖范围与留白。
use super::*;
use anyhow::{Context, Result, anyhow};
use plinth_render::Renderer;

const SYMBOLS: &str = "
    write today calendar bookmark bookmark-fill info history lock more trash
    table search clip list check link undo redo code outline close x plus heading bold italic
    quote sliders filter columns refresh chevron-left chevron-right chevron-down chevron-up
    arrow-up-right arrow-down-left scale settings upload download notes star star-fill folder sort
    cloud cloud-check cloud-off shield archive import export wallet unlock warning eye eye-off key
    copy check-circle device sync backup conflicts alert back arrow-left arrow-right
    display sun moon appearance folder-plus sidebar notebook clock chevron-double pen palette
    text save file-plus
";

#[test]
fn supported_names_never_use_the_question_mark() {
    let mut stroke = Path::new();
    let mut solid = Path::new();
    let mut g = Glyph {
        stroke: &mut stroke,
        solid: &mut solid,
        rect: Rect::new(0., 0., 24., 24.),
    };
    for name in SYMBOLS.split_whitespace() {
        g.stroke.clear();
        g.solid.clear();
        assert!(symbol(&mut g, name), "{name}");
        assert!(!g.stroke.is_empty() || !g.solid.is_empty(), "{name}");
    }
    assert!(!symbol(&mut g, "unknown-icon"));
}

#[test]
fn small_and_retina_icons_stay_inside_their_slots() -> Result<()> {
    let names = SYMBOLS
        .split_whitespace()
        .chain(["unknown-icon"])
        .collect::<Vec<_>>();
    let columns = 10;
    let rows = names.len().div_ceil(columns);
    for (side, scale) in [(16_usize, 1_usize), (24, 2)] {
        let pitch = side + 8;
        let mut renderer = Renderer::offscreen(
            (columns * pitch) as f32,
            (rows * pitch) as f32,
            scale as f32,
            Color::hex(0xffffff),
            None,
            None,
        )
        .map_err(|e| anyhow!(e))?;
        assert!(renderer.draw(|f| {
            for (i, name) in names.iter().enumerate() {
                let x = ((i % columns) * pitch + 4) as f32;
                let y = ((i / columns) * pitch + 4) as f32;
                draw(
                    f,
                    Rect::new(x, y, side as f32, side as f32),
                    name,
                    Color::hex(0x10564f),
                );
            }
        }));
        let image = renderer.image().context("未生成离屏图标")?;
        let background = image.pixels[0];
        let stride = image.width as usize;
        for (i, name) in names.iter().enumerate() {
            let mut count = 0;
            for y in 0..pitch * scale {
                let row = ((i / columns) * pitch * scale + y) * stride;
                for x in 0..pitch * scale {
                    let index = row + (i % columns) * pitch * scale + x;
                    if image.pixels[index] == background {
                        continue;
                    }
                    let bounds = 4 * scale..(side + 4) * scale;
                    assert!(bounds.contains(&x) && bounds.contains(&y), "{name}");
                    count += 1;
                }
            }
            assert!(count > 0, "{name}");
        }
    }
    Ok(())
}
