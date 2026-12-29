//! 与用户窗口共用绘制和命中路径。仅在指定空目录导出合成的本机外观页和导入入口。
//! 按固定时刻采样，避免测试主机负载改变按下、松手、回弹、静止的顺序。
use super::*;
use crate::{settings::Settings, theme};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, ImageEncoder};
use plinth_render::Renderer;
use std::{fs::File, path::Path};

#[test]
fn settings_motion_responds_to_real_targets_and_settles() -> Result<()> {
    let out = std::env::var_os("SUILEAF_MOTION_PICTURES");
    let dir = out.as_deref().map(Path::new);
    render("light", dir)?;
    if dir.is_some() {
        render("abyss", dir)?;
    }
    Ok(())
}

fn render(mode: &str, out: Option<&Path>) -> Result<()> {
    let name = if mode == "abyss" { "dark" } else { "light" };
    let root = tempfile::tempdir()?;
    let mut ctx = Ctx::new(root.path().join("synthetic"))?;
    ctx.call(json!({"op":"setAppearance","mode":mode,"accent":"blue"}))?;
    let mut settings = Settings::default();
    settings.enter(&mut ctx, Route::Settings)?;
    let mut renderer =
        Renderer::offscreen(980., 680., 1., theme::bg(), None, None).map_err(|e| anyhow!(e))?;
    let mut surface = Surface {
        interactive: true,
        ..Surface::default()
    };
    let mut gif = if let Some(dir) = out {
        let dest = File::create_new(dir.join(format!("{name}.gif")))?;
        let mut stream = GifEncoder::new_with_speed(std::io::BufWriter::new(dest), 30);
        stream.set_repeat(Repeat::Infinite)?;
        Some(stream)
    } else {
        None
    };

    let start = Instant::now();
    let mut frames = vec![0];
    for base in [650, 1650, 2650] {
        if out.is_some() {
            frames.extend((0..=22).map(|step| base + step * 20));
        } else {
            frames.extend([base, base + 80, base + 120, base + 440]);
        }
    }
    let mut older = None;
    for (index, &ms) in frames.iter().enumerate() {
        let now = start + Duration::from_millis(ms);
        surface.motion.sample_at = Some(now);
        let target = match ms {
            650 => Some("appearance.accent.violet"),
            1650 => Some("prefs.import"),
            2650 => Some("prefs.appearance"),
            _ => None,
        };
        if let Some(id) = target {
            let r = surface
                .hits
                .rect_of(&id.to_owned())
                .context("找不到原始控件")?;
            let (x, y) = (r.x + r.w * 0.58, r.y + r.h * 0.5);
            assert_eq!(surface.hits.at(x, y).map(String::as_str), Some(id));
            surface.pointer = Some((x, y));
            surface.press_feedback(x, y);
            settings.event(&mut ctx, Input::Action(id.into()))?;
        }
        if matches!(ms, 770 | 1770 | 2770) {
            surface.release_feedback();
        }
        if matches!(ms, 1090 | 2090 | 3090) {
            surface.pointer = None;
        }
        surface.reset();
        assert!(renderer.draw(|f| {
            let area = f.bounds();
            let mut ui = Ui {
                ctx: &mut ctx,
                surface: &mut surface,
                f,
            };
            ui.fill(area, theme::bg(), 0.);
            settings.draw(&mut ui, area);
            ui.finish_feedback(area, false);
        }));
        if matches!(ms, 0 | 1090 | 2090 | 3090) {
            assert!(surface.next_frame.is_none(), "静止后仍请求重绘，时刻 {ms}");
        } else if target.is_some() {
            assert!(surface.next_frame.is_some(), "点击后没有动画");
        }
        let picture = renderer.image().context("离屏图像丢失")?;
        let mut pixels = Vec::new();
        picture.write_rgba(&mut pixels);
        if matches!(ms, 730 | 1730 | 2730) {
            assert!(older.as_ref().is_some_and(|image| image != &pixels));
        }
        let Some(dir) = out else {
            older = Some(pixels);
            continue;
        };
        if matches!(ms, 0 | 730 | 830 | 1090 | 1710 | 1750 | 2090 | 2730 | 3090) {
            let path = dir.join(format!("{name}-{ms:04}.png"));
            image::codecs::png::PngEncoder::new(File::create_new(path)?).write_image(
                &pixels,
                picture.width,
                picture.height,
                image::ExtendedColorType::Rgba8,
            )?;
        }
        let delay = frames.get(index + 1).map_or(1100, |next| next - ms);
        let image = image::RgbaImage::from_raw(picture.width, picture.height, pixels.clone())
            .context("像素数量错误")?;
        let frame =
            image::Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(delay as u32, 1));
        gif.as_mut().unwrap().encode_frame(frame)?;
        older = Some(pixels);
    }
    Ok(())
}
