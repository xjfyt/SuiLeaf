//! 由输入事件驱动。只保留几何形状、动作的短指纹和时钟，不缓存文字或上一页画面。
use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;

const SLIDE: f32 = 0.305;
const DOWN: f32 = 0.082;
const RETURN: f32 = 0.28;
const INTERVAL: Duration = Duration::from_millis(16);
const TREE: usize = 3;

#[derive(Default)]
pub(crate) struct Motion {
    press: Option<Press>,
    slides: [Option<Slide>; 4],
    page: Option<Instant>,
    popover: Option<(u64, Instant)>,
    frame: u64,
    #[cfg(test)]
    sample_at: Option<Instant>,
}

impl Motion {
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(time) = self.sample_at {
            return time;
        }
        Instant::now()
    }

    pub(super) fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }
}

#[derive(Clone, Copy)]
struct Slide {
    from: Rect,
    to: Rect,
    start: Instant,
}

impl Slide {
    fn at(self, t: f32) -> Rect {
        if t >= 1. || self.from == self.to {
            return self.to;
        }
        let dx = self.to.x - self.from.x;
        let dy = self.to.y - self.from.y;
        let delta = 1. - spring(t);
        // 加速时沿运动方向拉长。截断过冲距离，防止跨越长列表时飞出侧栏。
        let stretch = (t * std::f32::consts::PI).sin().powi(2);
        let mut r = self.from;
        r.x += dx * delta;
        r.y += dy * delta;
        r.x = r.x.clamp(
            self.from.x.min(self.to.x) - 2.,
            self.from.x.max(self.to.x) + 2.,
        );
        r.y = r.y.clamp(
            self.from.y.min(self.to.y) - 2.,
            self.from.y.max(self.to.y) + 2.,
        );
        r.inset(
            -stretch * (dx.abs() * 0.05).min(5.),
            -stretch * (dy.abs() * 0.07).min(3.),
        )
    }
}

/// 轻微欠阻尼的阶跃响应，零初速度，有限时间精确停在终点。
fn spring(t: f32) -> f32 {
    if t >= 1. {
        return 0.;
    }
    let (sin, cos) = (6. * t).sin_cos();
    (-6. * t).exp() * (cos + sin)
}

fn fingerprint(action: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    action.hash(&mut hash);
    hash.finish()
}

#[derive(Clone, Copy)]
struct Press {
    hit: Rect,
    point: (f32, f32),
    action: u64,
    start: Instant,
    released: Option<Instant>,
    popover: bool,
    field: bool,
    lens: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Light {
    pub rect: Rect,
    pub point: (f32, f32),
    pub strength: f32,
    pub travel: f32,
    pub field: bool,
    pub lens: bool,
}

impl Press {
    // 极快的轻点也保留一次压下过程。仅延长视觉反馈，不延迟操作或下一次输入。
    fn sample(self, now: Instant) -> Option<(f32, f32, f32, bool)> {
        let age = now.saturating_duration_since(self.start).as_secs_f32();
        if age < DOWN {
            let t = age / DOWN;
            return Some((1. - (1. - t).powi(3), 0.55 + 0.45 * t, t * 0.4, true));
        }
        let Some(up) = self.released else {
            return Some((1., 1., 0.4, false));
        };
        let held = up.saturating_duration_since(self.start).as_secs_f32();
        let t = (age - held.max(DOWN)) / RETURN;
        (t < 1.).then(|| (spring(t), (1. - t).powi(2), 0.4 + 0.6 * t, true))
    }

    fn rect(self, amount: f32) -> Rect {
        if self.field {
            return self.hit;
        }
        let r = self.hit;
        let scale = amount * 0.038;
        let mut out = r.inset(scale * r.w.min(115.), scale * r.h.min(68.));
        out.y += amount * 0.6;
        out
    }
}

impl Surface {
    fn moving(&self) -> bool {
        self.interactive && !self.reduced_motion
    }

    fn begin_press(&mut self, action: &str, hit: Rect, point: (f32, f32), key: bool) {
        self.motion.press = None;
        if !self.interactive || hit.w < 6. || hit.h < 6. || hit.w > 820. || hit.h > 300. {
            return;
        }
        let field = action.starts_with("$field:");
        if (field && !key) || matches!(action, "emoji.dismiss" | "emoji.panel" | "editTitle") {
            return;
        }
        let start = self.motion.now();
        self.motion.press = Some(Press {
            hit,
            point,
            action: fingerprint(action),
            start,
            released: key.then_some(start),
            popover: action.starts_with("emoji."),
            field,
            // 仅在无用户文本的固定工具按钮上折射当帧内容。
            lens: matches!(
                action,
                "$new" | "$search" | "insert" | "date" | "more" | "prefs.close"
            ) || action.starts_with("prefs.")
                || action.starts_with("appearance.accent.")
                || action.starts_with("emoji.group:"),
        });
    }

    pub fn press_feedback(&mut self, x: f32, y: f32) {
        self.motion.press = None;
        if let Some(rect) = self.hits.hit_rect_at(x, y)
            && let Some(id) = self.hits.at(x, y).cloned()
        {
            self.begin_press(&id, rect, (x, y), false);
        }
    }

    pub fn release_feedback(&mut self) {
        let now = self.motion.now();
        if self.reduced_motion {
            self.motion.press = None;
        } else if let Some(press) = &mut self.motion.press {
            press.released.get_or_insert(now);
        }
    }

    pub fn clear_feedback(&mut self) {
        self.motion = Motion::default();
        self.hover_since = None;
        self.next_frame = None;
    }

    fn key_pulse(&mut self, id: &str) {
        if self.moving()
            && let Some(rect) = self.hits.rect_of(&id.to_owned())
        {
            self.begin_press(
                id,
                rect,
                (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5),
                true,
            );
        }
    }

    pub fn key_feedback(&mut self, key: &str) {
        match key {
            "[" => self.key_pulse("$back"),
            "]" => self.key_pulse("$forward"),
            "n" => self.key_pulse("$new"),
            "p" => self.key_pulse("$search"),
            "," => self.key_pulse("$settings"),
            _ => {}
        }
    }

    pub fn submit_feedback(&mut self, field: &str) {
        self.key_pulse(&format!("$field:{field}"));
    }

    pub fn page_feedback(&mut self) {
        self.motion.page = self.moving().then(|| self.motion.now());
        self.motion.popover = None;
        self.motion.slides[..TREE].fill(None);
    }

    pub(super) fn page_alpha(&mut self, tree: bool) -> f32 {
        if !tree {
            self.motion.slides[TREE] = None;
        }
        let Some(start) = self.motion.page else {
            return 0.;
        };
        let t = self
            .motion
            .now()
            .saturating_duration_since(start)
            .as_secs_f32()
            / 0.18;
        if !self.moving() || t >= 1. {
            self.motion.page = None;
            return 0.;
        }
        self.schedule(self.motion.now() + INTERVAL);
        (1. - t).powi(2)
    }

    pub(super) fn popover_alpha(&mut self) -> f32 {
        if !self.moving() {
            return 0.;
        }
        let seq = self.motion.frame;
        let start = self
            .motion
            .popover
            .filter(|(prior, _)| seq.wrapping_sub(*prior) == 1)
            .map_or_else(|| self.motion.now(), |(_, start)| start);
        self.motion.popover = Some((seq, start));
        let t = self
            .motion
            .now()
            .saturating_duration_since(start)
            .as_secs_f32()
            / 0.2;
        if t >= 1. {
            return 0.;
        }
        self.schedule(self.motion.now() + INTERVAL);
        (1. - t).powi(2)
    }

    pub(super) fn light(&mut self, popover: bool) -> Option<Light> {
        let press = self.motion.press?;
        if press.popover != popover {
            return None;
        }
        let now = self.motion.now();
        let sample = if self.moving() {
            press.sample(now)
        } else {
            press.released.is_none().then_some((0., 1., 0., false))
        };
        let (x, y) = press.point;
        let valid = self
            .hits
            .at(x, y)
            .is_some_and(|id| fingerprint(id) == press.action)
            && self.hits.hit_rect_at(x, y) == Some(press.hit);
        let Some((amount, strength, travel, active)) = sample.filter(|_| valid) else {
            self.motion.press = None;
            return None;
        };
        if active {
            self.schedule(now + INTERVAL);
        }
        Some(Light {
            rect: press.rect(amount),
            point: press.point,
            strength,
            travel,
            field: press.field,
            lens: press.lens && self.moving(),
        })
    }

    /// 四条固定轨道对应设置侧栏、强调色、模式和文档树，不按文档增加状态。
    pub(crate) fn glide(&mut self, slot: usize, target: Rect) -> Rect {
        let now = self.motion.now();
        let at_rest = Slide {
            from: target,
            to: target,
            start: now,
        };
        let previous = self.motion.slides[slot].unwrap_or(at_rest);
        if !self.moving() || previous.to.w != target.w || previous.to.h != target.h {
            self.motion.slides[slot] = Some(at_rest);
            return target;
        }
        let t = now.saturating_duration_since(previous.start).as_secs_f32() / SLIDE;
        let current = previous.at(t);
        if previous.to != target {
            // 快速连点从当前可见位置转向，不退回到上一个目标。
            let from = Rect::new(
                current.x + (current.w - target.w) * 0.5,
                current.y + (current.h - target.h) * 0.5,
                target.w,
                target.h,
            );
            self.motion.slides[slot] = Some(Slide {
                from,
                to: target,
                start: now,
            });
            if slot == 0 {
                self.motion.page = Some(now);
            }
            self.schedule(now + INTERVAL);
        } else if t < 1. && previous.from != target {
            self.schedule(now + INTERVAL);
        } else {
            self.motion.slides[slot] = Some(at_rest);
        }
        current
    }

    pub(crate) fn forget_row(&mut self) {
        self.motion.slides[TREE] = None;
    }

    pub(crate) fn tree_selection(&mut self, area: Rect, row: Rect, changed: bool) -> Rect {
        if self.motion.slides[TREE].is_some_and(|s| {
            (s.to != row && !changed) || s.from.y < area.y || s.from.bottom() > area.bottom()
        }) {
            self.forget_row();
        }
        self.glide(TREE, row).intersect(area)
    }
}

impl Ui<'_, '_> {
    pub(crate) fn press_transform(&mut self, rect: Rect) -> Rect {
        if self.surface.moving()
            && let Some(press) = self.surface.motion.press
            && press.hit == rect
            && let Some((amount, _, _, _)) = press.sample(self.surface.motion.now())
        {
            return press.rect(amount);
        }
        rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plinth_render::Renderer;

    fn interactive() -> Surface {
        Surface {
            interactive: true,
            ..Surface::default()
        }
    }

    fn control() -> Rect {
        Rect::new(24., 16., 112., 36.)
    }

    #[test]
    fn short_click_reaches_compression_rebounds_and_stops_without_an_idle_timer() {
        let mut s = interactive();
        s.hits.push(control(), "insert".into());
        s.press_feedback(28., 29.);
        let press = s.motion.press.expect("press");
        let at = |ms| press.start + Duration::from_millis(ms);
        let sample = press.sample(at(2500)).unwrap();
        assert_eq!(sample.0, 1.);
        assert!(!sample.3);
        let click = Press {
            released: Some(at(5)),
            ..press
        };
        assert!(click.sample(at(75)).unwrap().0 > 0.96);
        assert!(click.sample(at(229)).unwrap().0 < 0.);
        assert!(click.sample(at(370)).is_none());
        s.motion.press = Some(Press {
            start: at(0) - Duration::from_secs(3),
            released: Some(at(0) - Duration::from_secs(2)),
            ..press
        });
        assert!(s.light(false).is_none());
        assert!(s.next_frame.is_none());
        assert!(s.motion.press.is_none());
    }

    #[test]
    fn keyboard_and_pointer_clear_on_focus_loss_and_new_owners() {
        let mut s = interactive();
        s.hits.push(control(), "$new".into());
        s.key_feedback("n");
        assert!(s.light(false).unwrap().lens);
        assert!(s.next_frame.is_some());
        s.reset();
        s.hits.push(control(), "more".into());
        assert!(s.light(false).is_none());
        s.press_feedback(30., 30.);
        s.page_feedback();
        s.clear_feedback();
        assert!(s.motion.press.is_none());
        assert!(s.motion.page.is_none());
        assert!(s.next_frame.is_none());
        s.hits.push(control(), "$field:password".into());
        s.press_feedback(30., 30.);
        assert!(s.motion.press.is_none());
        s.submit_feedback("password");
        let light = s.light(false).unwrap();
        assert!(light.field && !light.lens);
    }

    #[test]
    fn retargeting_picks_up_the_moving_shape_and_reduced_motion_snaps() {
        let mut s = interactive();
        let a = control();
        let b = Rect { y: 146., ..a };
        let c = Rect { y: 205., ..a };
        assert_eq!(s.glide(0, a), a);
        assert_eq!(s.glide(0, b), a);
        let last = s.motion.slides[0].unwrap();
        let stretched = last.at(0.2);
        assert!(stretched.y > a.y && stretched.y < b.y && stretched.h > a.h);
        assert_eq!(last.at(1.), b);
        s.motion.slides[0].as_mut().unwrap().start -= Duration::from_millis(58);
        let retarget = s.glide(0, c);
        assert!(retarget.y > a.y && retarget.y < c.y);
        s.reset();
        s.reduced_motion = true;
        assert_eq!(s.glide(0, b), b);
        assert_eq!(s.page_alpha(false), 0.);
        s.hits.push(control(), "more".into());
        s.press_feedback(34., 28.);
        let steadied = s.light(false).unwrap();
        assert_eq!(steadied.rect, control());
        assert!(!steadied.lens);
        s.release_feedback();
        assert!(s.light(false).is_none());
        assert!(s.next_frame.is_none());
    }

    #[test]
    fn popover_resets_hits_without_discarding_earlier_deadlines() {
        let mut s = interactive();
        s.reset();
        let deadline = Instant::now();
        s.schedule(deadline);
        s.hits.push(control(), "$settings".into());
        s.reset_hits();
        assert!(s.hits.is_empty());
        assert!(s.popover_alpha() > 0.);
        assert_eq!(s.next_frame, Some(deadline));
        s.motion.popover.as_mut().unwrap().1 -= Duration::from_secs(1);
        s.reset();
        assert_eq!(s.popover_alpha(), 0.);
        assert!(s.next_frame.is_none());
        s.reset();
        s.reset();
        assert!(s.popover_alpha() > 0.);
    }

    #[test]
    fn rendered_feedback_changes_the_current_button_without_shrinking_its_hitbox() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut ctx = Ctx::new(dir.path().join("demo"))?;
        let mut s = interactive();
        let mut renderer =
            Renderer::offscreen(168., 74., 2., WHITE, None, None).map_err(|e| anyhow!(e))?;
        let mut paint = |s: &mut Surface| -> Result<Vec<u8>> {
            s.reset();
            assert!(renderer.draw(|f| {
                let area = f.bounds();
                let mut ui = Ui {
                    ctx: &mut ctx,
                    surface: s,
                    f,
                };
                ui.fill(area, WHITE, 0.);
                ui.button(control(), "insert", "插入");
                ui.finish_feedback(area, true);
            }));
            assert_eq!(s.hits.hit_rect_at(24.5, 16.5), Some(control()));
            let mut pixels = Vec::new();
            renderer
                .image()
                .context("missing frame")?
                .write_rgba(&mut pixels);
            Ok(pixels)
        };
        let rest = paint(&mut s)?;
        s.press_feedback(42., 30.);
        s.motion.press.as_mut().unwrap().start -= Duration::from_secs(1);
        let held = paint(&mut s)?;
        assert!(s.next_frame.is_none());
        assert!(rest.iter().zip(&held).filter(|(a, b)| a != b).count() > 500);
        s.clear_feedback();
        assert!(rest == paint(&mut s)?);
        Ok(())
    }
}

#[cfg(test)]
mod preview;
