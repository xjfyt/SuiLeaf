//! 岁笺封面。仅缓存原始山水及其在玻璃区域的折射，文字、表单和密钥始终在缓存之后绘制。
use super::landscape;
use crate::theme;
use crate::ui::*;
use chrono::{Datelike, Local};
use plinth_render::{ColorStop, GradientShape, Snapshot};

const RADIUS: f32 = 34.;
const MAX_PIXELS: f32 = 5. * 1024. * 1024.;

#[derive(Default)]
pub(super) struct Background {
    picture: Snapshot,
    panel: Rect,
    opaque: bool,
    dark: bool,
}

pub(super) fn glass_bounds(area: Rect, form: Rect) -> Rect {
    let padding = ((area.h - form.h) * 0.5 - 8.).clamp(0., 34.);
    form.inset(-42., -padding).intersect(area)
}

impl Background {
    pub(super) fn paint(&mut self, ui: &mut Ui<'_, '_>, area: Rect, art: Rect, form: Rect) {
        let panel = glass_bounds(area, form);
        let opaque = ui.surface.reduced_transparency;
        let dark = theme::dark();
        self.scenery(ui.f, area, panel, opaque, dark);
        if art.w > 0. {
            let margin = (area.w * 0.065).clamp(42., 100.);
            brand(ui, art.x + margin, art.y + (area.h * 0.10).max(60.));
            date(ui, art.x + margin, art.bottom() - area.h * 0.105);
        }
        ui.glass(panel, RADIUS);
    }

    fn scenery(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        panel: Rect,
        opaque: bool,
        dark: bool,
    ) {
        let scale = frame.scale();
        let pixels = (area.w * scale).ceil() * (area.h * scale).ceil();
        if self.panel == panel
            && self.opaque == opaque
            && self.dark == dark
            && self.picture.covers(area, scale)
        {
            frame.restore_tinted(&self.picture, WHITE.alpha(0.));
        } else {
            landscape::draw(frame, area, dark);
            // 只有本帧重绘了整个视口才读屏，局部重绘不可采样上帧中尚未覆盖的表单。
            let full = frame.damage_rect().intersect(area) == area;
            if full && pixels <= MAX_PIXELS {
                if !opaque {
                    lens(frame, panel);
                }
                self.panel = panel;
                self.opaque = opaque;
                self.dark = dark;
                frame.snapshot_into(area, &mut self.picture);
            } else {
                *self = Self::default();
            }
        }
    }
}

// 模拟曲面玻璃边缘的折射。只取当前画幅内侧，不采样其它窗口或原始桌面图像。
fn lens(f: &mut Frame<'_>, panel: Rect) {
    let zoom = 1.065;
    let delta = 0.5 - 0.5 / zoom;
    let sample = panel.inset(panel.w * delta, panel.h * delta);
    let picture = f.snapshot(sample);
    let center = (panel.x + panel.w * 0.5, panel.y + panel.h * 0.5);
    f.blend_snapshot_transformed(&picture, center, (0., 0.), zoom, RADIUS / zoom, 1., panel);
}

// 品牌叶片与密码标志使用同一组蓝色高光。
fn enamel(ui: &mut Ui<'_, '_>, rect: Rect, radius: f32) {
    ui.f.shadow(rect, radius, 10., 4., theme::accent().alpha(0.17), None);
    ui.f.fill_gradient(
        rect,
        radius,
        GradientShape::Linear(152.),
        &[
            ColorStop::new(Color::hex(0x6fbafe), 0.),
            ColorStop::new(Color::hex(0x2585f3), 0.5),
            ColorStop::new(theme::accent(), 1.),
        ],
        rect,
    );
    ui.border(rect, WHITE.alpha(0.68), radius);
}

pub(super) fn badge(ui: &mut Ui<'_, '_>, rect: Rect, icon: &str) {
    enamel(ui, rect, rect.w / 2.);
    ui.icon(rect.inset(13., 13.), icon, WHITE);
}

fn brand(ui: &mut Ui<'_, '_>, x: f32, y: f32) {
    let icon = Rect::new(x, y, 54., 54.);
    enamel(ui, icon, 15.);
    ui.logo(icon.inset(9., 9.), WHITE);
    ui.bold(
        Rect::new(x + 70., y, 76., 54.),
        "岁笺",
        31.,
        if theme::dark() {
            WHITE
        } else {
            Color::hex(0x123b6d)
        },
    );
    ui.label(
        Rect::new(x + 148., y + 3., 100., 54.),
        "SuiLeaf",
        22.,
        if theme::dark() {
            Color::hex(0xdcefff)
        } else {
            Color::hex(0x285382)
        },
    );
}

fn date(ui: &mut Ui<'_, '_>, x: f32, cy: f32) {
    let today = Local::now().date_naive();
    let day = format!("{:02}", today.day());
    let weekday =
        ["一", "二", "三", "四", "五", "六", "日"][today.weekday().num_days_from_monday() as usize];
    let month = format!("{} 年 {} 月", today.year(), today.month());
    let width = ui.width(&day, 56.) + 5.;
    ui.label(Rect::new(x, cy - 36., width, 72.), &day, 56., WHITE);
    let divider = x + width + 12.;
    ui.fill(Rect::new(divider, cy - 19., 1., 38.), WHITE.alpha(0.42), 0.);
    ui.bold(
        Rect::new(divider + 18., cy - 23., 156., 22.),
        &format!("星期{weekday}"),
        15.,
        WHITE,
    );
    ui.label(
        Rect::new(divider + 18., cy + 2., 156., 22.),
        &month,
        14.,
        Color::hex(0xdcefff),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_tracks_day_and_night_without_replaying_overlays() -> Result<()> {
        let mut renderer = plinth_render::Renderer::offscreen(320., 220., 1., WHITE, None, None)
            .map_err(|err| anyhow!(err))?;
        let mut background = Background::default();
        let panel = Rect::new(172., 43., 124., 134.);
        let mut render = |dark, overlay| -> Result<Vec<u32>> {
            renderer.invalidate();
            assert!(renderer.draw(|f| {
                let area = f.bounds();
                f.rect(area, WHITE);
                background.scenery(f, area, panel, false, dark);
                // 用纯色标记模拟随后绘制的文字层，下一次命中缓存不得再显示。
                if overlay {
                    f.rect(panel, Color::hex(0xff0055));
                }
            }));
            Ok(renderer.image().context("缺少离屏图像")?.pixels.clone())
        };
        let day = render(false, false)?;
        assert!(day != render(false, true)?);
        assert!(day == render(false, false)?);
        assert!(day != render(true, false)?);
        assert!(day == render(false, false)?);
        Ok(())
    }
}
