//! 以日记归属日期为准。索引保存本次列表的下标，换库或刷新时一并重建。
use std::collections::BTreeMap;

use chrono::{Datelike, Days, Local, NaiveDate};
use plinth_render::{ColorStop, GradientShape};
use winit::keyboard::{Key, NamedKey};

use super::{
    Entry,
    browser::{fit, summary},
};
use crate::theme;
use crate::ui::*;

const WEEK: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
const MIN_YEAR: i32 = 1;
const MAX_YEAR: i32 = 9999;

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Days,
    Months,
    Years,
}

pub(super) struct Calendar {
    pub(super) selected: NaiveDate,
    // 连续翻月时记住 31 日、闰日等短月容不下的目标日期。
    wanted: Option<(NaiveDate, u32)>,
    today: NaiveDate,
    scope: Scope,
    dates: BTreeMap<NaiveDate, Vec<usize>>,
    page: usize,
    per_page: usize,
    wheel: f32,
}

impl Default for Calendar {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            selected: today,
            today,
            wanted: None,
            scope: Scope::Days,
            dates: BTreeMap::new(),
            page: 0,
            per_page: 1,
            wheel: 0.0,
        }
    }
}

impl Calendar {
    /// 用本次获准展示的条目重建索引。列表或顺序变化后必须重调。
    pub(super) fn update(&mut self, entries: &[Entry]) {
        self.dates.clear();
        for (i, entry) in entries.iter().enumerate() {
            if let Some(date) = entry.date
                && !entry.locked
                && (MIN_YEAR..=MAX_YEAR).contains(&date.year())
            {
                self.dates.entry(date).or_default().push(i);
            }
        }
        self.today = Local::now().date_naive();
        self.scope = Scope::Days;
        self.wheel = 0.0;
    }

    fn select(&mut self, date: NaiveDate) {
        if !(MIN_YEAR..=MAX_YEAR).contains(&date.year()) {
            return;
        }
        self.selected = date;
        self.wanted = None;
        self.page = 0;
        self.wheel = 0.0;
        self.scope = Scope::Days;
    }

    fn move_to_month(&mut self, year: i32, month: u32) {
        if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
            return;
        }
        let target = self
            .wanted
            .filter(|(d, _)| *d == self.selected)
            .map_or(self.selected.day(), |(_, day)| day);
        if let Some(date) = (1..=target)
            .rev()
            .find_map(|day| NaiveDate::from_ymd_opt(year, month, day))
        {
            self.select(date);
            self.wanted = Some((date, target));
        }
    }

    fn shift_months(&mut self, delta: i32) {
        let n = self.selected.year() * 12 + self.selected.month0() as i32 + delta;
        self.move_to_month(n.div_euclid(12), n.rem_euclid(12) as u32 + 1);
    }

    fn shift_days(&mut self, delta: i32) {
        let diff = Days::new(u64::from(delta.unsigned_abs()));
        let target = if delta < 0 {
            self.selected.checked_sub_days(diff)
        } else {
            self.selected.checked_add_days(diff)
        };
        if let Some(date) = target {
            self.select(date);
        }
    }

    fn browse(&mut self, direction: i32) {
        let scope = self.scope;
        match scope {
            Scope::Days => self.shift_months(direction),
            Scope::Months => self.shift_months(direction * 12),
            Scope::Years => self.move_to_month(
                (self.selected.year() + direction * 12).clamp(MIN_YEAR, MAX_YEAR),
                self.selected.month(),
            ),
        }
        self.scope = scope;
    }

    /// 同日多篇逐条展示。按实际日期匹配闰日，不将缺失的 2 月 29 日映射到月末。
    fn memories(&self) -> Vec<usize> {
        let Some((&oldest, _)) = self.dates.first_key_value() else {
            return Vec::new();
        };
        (oldest.year()..=self.selected.year())
            .rev()
            .filter_map(|year| self.selected.with_year(year))
            .filter_map(|date| self.dates.get(&date))
            .flatten()
            .copied()
            .collect()
    }

    fn month_span(&self) -> (NaiveDate, NaiveDate) {
        let first = self.selected.with_day(1).unwrap_or(self.selected);
        let last = (28..=31)
            .rev()
            .find_map(|day| first.with_day(day))
            .unwrap_or(first);
        (first, last)
    }

    /// 按可用高度分页，只绘制已选日期与往年同日的当前页摘要。
    pub(super) fn draw(&mut self, ui: &mut Ui<'_, '_>, area: Rect, entries: &[Entry]) {
        let margin = (area.w * 0.044).clamp(24.0, 46.0);
        let width = (area.w - 2.0 * margin).clamp(1.0, 1140.0);
        let x = area.x + (area.w - width) * 0.5;
        let y = area.y + 24.0;
        let right = x + width;
        let top = y + 76.0;
        let h = (area.bottom() - top - 52.0).clamp(340.0, 626.0);
        let grid_w = (width * 0.56).floor();
        let gap = (width * 0.035).clamp(22., 40.);
        let grid = Rect::new(x, top, grid_w, h);
        let side = Rect::new(grid.right() + gap, top, width - grid_w - gap, h);

        ui.bold(
            Rect::new(x, y, 155.0, 52.0),
            "按日期查找",
            29.0,
            theme::ink(),
        );
        ui.label(
            Rect::new(x + 160.0, y + 3.0, width - 430.0, 52.0),
            &format!("已记录 {} 天", self.dates.len()),
            13.,
            theme::muted(),
        );
        // 同组操作共享一个轮廓，直接提示翻月、翻年和翻年份区间的不同语义。
        let nav = Rect::new(right - 264., y + 4., 148., 44.);
        let (prev, next) = match self.scope {
            Scope::Days => ("上个月", "下个月"),
            Scope::Months => ("上一年", "下一年"),
            Scope::Years => ("前 12 年", "后 12 年"),
        };
        ui.glass(nav, 22.);
        ui.icon_button(
            Rect::new(nav.x + 4., nav.y + 4., 36., 36.),
            "cal:prev",
            "chevron-left",
            prev,
        );
        ui.icon_button(
            Rect::new(nav.right() - 40., nav.y + 4., 36., 36.),
            "cal:next",
            "chevron-right",
            next,
        );
        ui.pill(nav.inset(41., 4.), "cal:today", "今天", false);
        ui.primary(
            Rect::new(right - 104., y + 7., 104., 38.),
            "cal:new",
            "＋ 写笔记",
        );
        ui.glass(grid, 26.);
        self.draw_month(ui, grid.inset((grid.w * 0.055).clamp(18.0, 32.0), 23.0));
        self.draw_records(ui, side, entries);
        let bottom = Rect::new(x + 4., grid.bottom() + 10., width - 8., 28.);
        ui.label(
            bottom,
            "方向键选日　 Page Up / Down 翻月",
            12.0,
            theme::muted(),
        );
        ui.right(bottom, "仅显示标注了日期的未上锁笔记", 12.0, theme::muted());
    }

    fn date_menu(ui: &mut Ui<'_, '_>, hit: Rect, id: &str, label: &str) {
        if ui.hover(hit) {
            ui.fill(hit, theme::tint(), hit.h / 2.);
        }
        ui.bold(
            Rect::new(hit.x + 8., hit.y, hit.w - 25., hit.h),
            label,
            21.,
            theme::ink(),
        );
        ui.icon(
            Rect::new(hit.right() - 20., hit.y + 11., 14., 14.),
            "chevron-down",
            theme::muted(),
        );
        ui.hit(hit, id);
    }

    fn draw_month(&self, ui: &mut Ui<'_, '_>, r: Rect) {
        let year = self.selected.year();
        let month = self.selected.month();
        let (first, last) = self.month_span();
        let (days, count) = self
            .dates
            .range(first..=last)
            .fold((0, 0), |(d, n), (_, list)| (d + 1, n + list.len()));
        let years_first = ((year - 1) / 12 * 12 + 1).min(MAX_YEAR - 11);
        if self.scope == Scope::Years {
            ui.bold(
                Rect::new(r.x, r.y, r.w - 101., 36.),
                &format!("{} — {} 年", years_first, years_first + 11),
                20.,
                theme::ink(),
            );
        } else {
            let year_text = format!("{year} 年");
            let year_w = ui.width(&year_text, 21.) + 36.;
            let month_text = format!("{month} 月");
            let month_w = ui.width(&month_text, 21.) + 36.;
            Self::date_menu(
                ui,
                Rect::new(r.x - 4., r.y, year_w, 36.),
                "cal:year",
                &year_text,
            );
            Self::date_menu(
                ui,
                Rect::new(r.x + year_w - 3., r.y, month_w, 36.),
                "cal:month",
                &month_text,
            );
        }
        let body = Rect::new(r.x, r.y + 56., r.w, r.h - 118.);
        if self.scope == Scope::Days {
            self.draw_days(ui, body, first, last);
            let footer = Rect::new(r.x + 6., r.bottom() - 43., r.w - 12., 24.);
            ui.label(footer, &format!("本月记录 {days} 天"), 13., theme::accent());
            ui.right(footer, &format!("共 {count} 篇"), 13., theme::muted());
            // 每格代表当天有无记录，与上方月历共同定位选中日。
            let step = footer.w / last.day() as f32;
            for d in 1..=last.day() {
                let Some(date) = first.with_day(d) else {
                    continue;
                };
                let entry = self.dates.contains_key(&date);
                let color = if entry {
                    theme::accent()
                } else {
                    theme::muted().alpha(0.16)
                };
                let segment = Rect::new(
                    footer.x + step * (d - 1) as f32,
                    footer.bottom() + 7.,
                    step - 2.,
                    7.,
                );
                ui.fill(segment, color, 3.);
                if self.selected == date {
                    ui.fill(
                        Rect::new(
                            segment.x + segment.w * 0.5 - 1.5,
                            segment.bottom() + 3.,
                            3.,
                            3.,
                        ),
                        theme::accent(),
                        1.5,
                    );
                }
            }
        } else {
            self.draw_selector(ui, body, years_first);
            ui.pill(
                Rect::new(r.right() - 94., r.y + 1., 94., 34.),
                "cal:close",
                "返回月历",
                false,
            );
        }
    }

    fn active_day(ui: &mut Ui<'_, '_>, badge: Rect) {
        let radius = badge.h * 0.5;
        // 跟随笔记库强调色，深浅主题均保留选中日期与白字的对比度。
        let top = theme::accent().readable(WHITE, 4.6);
        let center = top.readable(WHITE, 5.4);
        let bottom = center.readable(WHITE, 6.8);
        ui.f.shadow(badge, radius, 8., 3., center.alpha(0.20), None);
        ui.f.fill_gradient(
            badge,
            radius,
            GradientShape::Linear(155.),
            &[
                ColorStop::new(top, 0.),
                ColorStop::new(center, 0.68),
                ColorStop::new(bottom, 1.),
            ],
            badge,
        );
        ui.border(badge.inset(1., 1.), WHITE.alpha(0.2), radius - 1.);
    }

    fn draw_days(&self, ui: &mut Ui<'_, '_>, r: Rect, first: NaiveDate, last: NaiveDate) {
        let offset = first.weekday().num_days_from_monday();
        let weeks = (offset + last.day()).div_ceil(7);
        let col_w = r.w / 7.0;
        let row_h = (r.h - 32.0) / weeks as f32;
        for (col, day) in WEEK.iter().enumerate() {
            let head = Rect::new(r.x + col as f32 * col_w, r.y, col_w, 23.0);
            ui.center(
                head,
                day,
                13.0,
                if col >= 5 {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
        }
        for cell in 0..weeks * 7 {
            let offset_days = i64::from(cell) - i64::from(offset);
            let Some(date) = first.checked_add_signed(chrono::TimeDelta::days(offset_days)) else {
                continue;
            };
            if !(MIN_YEAR..=MAX_YEAR).contains(&date.year()) {
                continue;
            }
            let col = cell % 7;
            let hit = Rect::new(
                r.x + col as f32 * col_w,
                r.y + 32.0 + (cell / 7) as f32 * row_h,
                col_w,
                row_h,
            );
            let size = (col_w.min(row_h) - 5.0).clamp(22.0, 50.0);
            let badge = Rect::new(
                hit.x + (hit.w - size) / 2.0,
                hit.y + (hit.h - size) / 2.0,
                size,
                size,
            );
            let selected = self.selected == date;
            let color = if selected {
                Self::active_day(ui, badge);
                WHITE
            } else if ui.hover(hit) {
                ui.fill(badge, theme::tint(), size / 2.0);
                theme::accent()
            } else if date.month() != self.selected.month() {
                if ui.surface.increased_contrast {
                    theme::muted()
                } else {
                    theme::muted().alpha(if theme::dark() { 0.74 } else { 0.66 })
                }
            } else if col >= 5 {
                theme::accent()
            } else {
                theme::ink()
            };
            if !selected && self.today == date {
                ui.border(badge, theme::accent(), size / 2.0);
            }
            let n = self.dates.get(&date).map_or(0, Vec::len);
            ui.center(
                Rect::new(badge.x, badge.y - if n > 0 { 2. } else { 0. }, size, size),
                &date.day().to_string(),
                if size >= 38.0 { 17.0 } else { 14.0 },
                color,
            );
            let dots = n.min(3);
            let start = badge.x + size / 2.0 - dots.saturating_sub(1) as f32 * 3.0;
            for i in 0..dots {
                ui.fill(
                    Rect::new(start - 1.5 + i as f32 * 6.0, badge.bottom() - 8.0, 3.0, 3.0),
                    if selected { WHITE } else { theme::accent() },
                    1.5,
                );
            }
            ui.hit(hit, &format!("cal:day:{date}"));
        }
    }

    fn draw_selector(&self, ui: &mut Ui<'_, '_>, r: Rect, years_first: i32) {
        let w = r.w / 3.0;
        let h = r.h / 4.0;
        for i in 0..12 {
            let (key, label, active) = if self.scope == Scope::Years {
                let year = years_first + i;
                (
                    format!("cal:y:{year}"),
                    year.to_string(),
                    year == self.selected.year(),
                )
            } else {
                let month = (i + 1) as u32;
                (
                    format!("cal:m:{month}"),
                    format!("{month} 月"),
                    month == self.selected.month(),
                )
            };
            let hit = Rect::new(r.x + (i % 3) as f32 * w, r.y + (i / 3) as f32 * h, w, h);
            let badge = hit.inset(5.0, ((h - 40.0) / 2.0).max(4.0));
            ui.pill(badge, &key, &label, active);
        }
    }

    fn draw_records(&mut self, ui: &mut Ui<'_, '_>, r: Rect, entries: &[Entry]) {
        let date = self.selected;
        let day = WEEK[date.weekday().num_days_from_monday() as usize];
        let ids = self.memories();
        let same = self.dates.get(&date).map_or(0, Vec::len);
        let title = format!("{:02}", date.day());
        let size = 50.;
        let day_width = ui.width(&title, size) + 7.;
        let x = r.x + 4.;
        let y = r.y + 7.;
        ui.bold(
            Rect::new(x, y, day_width, 60.),
            &title,
            size,
            theme::accent(),
        );
        let info_x = x + day_width + 10.;
        let weekday = if date == self.today {
            format!("今天 · 星期{day}")
        } else {
            format!("星期{day}")
        };
        ui.bold(
            Rect::new(info_x, y + 6., r.right() - info_x, 25.),
            &weekday,
            16.,
            theme::ink(),
        );
        ui.label(
            Rect::new(info_x, y + 31., r.right() - info_x, 23.),
            &format!("{} 年 {} 月", date.year(), date.month()),
            14.,
            theme::muted(),
        );
        if ids.is_empty() {
            self.page = 0;
            let card = Rect::new(r.x, y + 86., r.w, 190.);
            ui.glass(card, 22.);
            let mid = card.x + card.w / 2.;
            ui.icon(
                Rect::new(mid - 17., card.y + 31., 34., 34.),
                "calendar",
                theme::accent(),
            );
            ui.center(
                Rect::new(card.x, card.y + 78., card.w, 24.),
                "这一天还没有笔记",
                14.,
                theme::muted(),
            );
            ui.pill(
                Rect::new(mid - 65., card.y + 119., 130., 36.),
                "cal:new",
                "为这天写一篇",
                true,
            );
            return;
        }
        ui.label(
            Rect::new(x, y + 76., r.w - 4., 24.),
            &format!(
                "当天 {same} 篇    ·    往年同日 {} 篇",
                ids.len().saturating_sub(same)
            ),
            13.,
            theme::muted(),
        );
        let cards_top = y + 114.;
        let available = r.bottom() - cards_top;
        let row_h = if ids.len() < 3 { 140. } else { 108. };
        let fit_rows = ((available + 12.) / row_h).floor().max(1.) as usize;
        self.per_page = if ids.len() > fit_rows {
            ((available - 37.) / row_h).floor().max(1.) as usize
        } else {
            fit_rows
        };
        let pages = ids.len().div_ceil(self.per_page);
        self.page = self.page.min(pages - 1);
        let start = self.page * self.per_page;
        for (pos, &idx) in ids.iter().skip(start).take(self.per_page).enumerate() {
            let Some(entry) = entries.get(idx) else {
                continue;
            };
            let Some(entry_date) = entry.date.filter(|_| !entry.locked) else {
                continue;
            };
            let card = Rect::new(r.x, cards_top + pos as f32 * row_h, r.w, row_h - 12.);
            ui.glass(card, 21.);
            if ui.hover(card) {
                ui.fill(card.inset(1., 1.), theme::tint().alpha(0.6), 20.);
            }
            let content = card.inset(17., 14.);
            let current = date == entry_date;
            let year = entry_date.year().to_string();
            let marker = Rect::new(content.x, content.y, 45., 22.);
            ui.fill(
                marker,
                if current {
                    theme::tint()
                } else {
                    theme::muted().alpha(0.10)
                },
                11.,
            );
            ui.center(
                marker,
                if current { "当天" } else { &year },
                12.,
                if current {
                    theme::accent()
                } else {
                    theme::muted()
                },
            );
            let title_x = marker.right() + 10.;
            let right = content.right();
            let title_w = right - title_x - if entry.favorite { 24. } else { 0. };
            if entry.favorite {
                ui.icon(
                    Rect::new(right - 17., content.y + 2., 17., 17.),
                    "star-fill",
                    theme::gold(),
                );
            }
            let title = if entry.title.trim().is_empty() {
                "未命名笔记"
            } else {
                &entry.title
            };
            let title = fit(ui, title, title_w - 4., 15.);
            ui.bold(
                Rect::new(title_x, content.y, title_w, 22.),
                &title,
                15.,
                theme::ink(),
            );
            let lines = if row_h > 120. { 3 } else { 2 };
            summary(
                ui,
                Rect::new(content.x, content.y + 29., content.w, 21.),
                &entry.summary,
                lines,
                "",
            );
            ui.hit(card, &format!("cal:open:{}", entry.id));
        }
        if pages > 1 {
            let controls = Rect::new(r.x + (r.w - 154.) / 2., r.bottom() - 42., 154., 42.);
            ui.glass(controls, 21.);
            ui.center(
                controls,
                &format!("{} / {pages}", self.page + 1),
                13.,
                theme::muted(),
            );
            if self.page > 0 {
                ui.icon_button(
                    Rect::new(controls.x + 3., controls.y + 3., 36., 36.),
                    "cal:back",
                    "chevron-left",
                    "上一页",
                );
            }
            if self.page + 1 < pages {
                ui.icon_button(
                    Rect::new(controls.right() - 39., controls.y + 3., 36., 36.),
                    "cal:more",
                    "chevron-right",
                    "下一页",
                );
            }
        }
    }

    fn turn_page(&mut self, next: bool) {
        let last = self.memories().len().saturating_sub(1) / self.per_page;
        self.page = if next {
            (self.page + 1).min(last)
        } else {
            self.page.saturating_sub(1)
        };
    }

    /// 响应日历内导航。进入写作页才创建草稿，选日和翻月都不落盘。
    pub(super) fn event(&mut self, ctx: &mut Ctx, input: Input, entries: &[Entry]) -> Result<()> {
        match input {
            Input::Action(id) => match id.as_str() {
                "cal:today" => self.select(Local::now().date_naive()),
                "cal:prev" => self.browse(-1),
                "cal:next" => self.browse(1),
                "cal:year" => self.scope = Scope::Years,
                "cal:month" => {
                    self.scope = if self.scope == Scope::Months {
                        Scope::Days
                    } else {
                        Scope::Months
                    }
                }
                "cal:close" => self.scope = Scope::Days,
                "cal:back" => self.turn_page(false),
                "cal:more" => self.turn_page(true),
                "cal:new" => ctx.go(Route::New(Some(self.selected.to_string()))),
                _ => {
                    if let Some(day) = id.strip_prefix("cal:day:") {
                        self.select(day.parse::<NaiveDate>()?);
                    } else if let Some(year) = id.strip_prefix("cal:y:") {
                        self.move_to_month(year.parse()?, self.selected.month());
                        self.scope = Scope::Months;
                    } else if let Some(month) = id.strip_prefix("cal:m:") {
                        self.move_to_month(self.selected.year(), month.parse()?);
                    } else if let Some(note) = id.strip_prefix("cal:open:")
                        && self
                            .memories()
                            .iter()
                            .filter_map(|&idx| entries.get(idx))
                            .any(|entry| !entry.locked && entry.id == note)
                    {
                        ctx.go(Route::Note(note.to_owned()));
                    }
                }
            },
            Input::Key(Key::Named(key), mods) if mods.is_empty() => match key {
                NamedKey::ArrowLeft => self.shift_days(-1),
                NamedKey::ArrowRight => self.shift_days(1),
                NamedKey::ArrowUp => self.shift_days(-7),
                NamedKey::ArrowDown => self.shift_days(7),
                NamedKey::PageUp => self.browse(-1),
                NamedKey::PageDown => self.browse(1),
                NamedKey::Home => self.select(Local::now().date_naive()),
                NamedKey::Escape => self.scope = Scope::Days,
                _ => {}
            },
            Input::Scroll(_, _, _, dy) => {
                self.wheel += dy;
                if self.wheel.abs() >= 50.0 {
                    self.turn_page(self.wheel > 0.0);
                    self.wheel = 0.0;
                }
            }
            Input::Tick => {
                let today = Local::now().date_naive();
                if today != self.today {
                    self.today = today;
                    ctx.redraw();
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("valid sample day")
    }

    #[test]
    fn days_reappear_after_short_months_and_leap_years() {
        let mut c = Calendar::default();
        c.select(day(2024, 1, 31));
        c.shift_months(1);
        assert_eq!(c.selected, day(2024, 2, 29));
        c.shift_months(1);
        assert_eq!(c.selected, day(2024, 3, 31));
        c.select(day(2024, 2, 29));
        c.shift_months(-12);
        assert_eq!(c.selected, day(2023, 2, 28));
        c.shift_months(12);
        assert_eq!(c.selected, day(2024, 2, 29));
    }

    #[test]
    fn memories_preserve_multiple_entries_and_skip_future_years() {
        let mut c = Calendar::default();
        c.select(day(2024, 2, 29));
        c.dates.insert(c.selected, vec![1, 2]);
        c.dates.insert(day(2020, 2, 29), vec![3, 4]);
        c.dates.insert(day(2028, 2, 29), vec![5]);
        c.dates.insert(day(2023, 2, 28), vec![6]);
        assert_eq!(c.memories(), vec![1, 2, 3, 4]);
        c.per_page = 2;
        c.turn_page(true);
        c.turn_page(true);
        assert_eq!(c.page, 1);
        c.shift_days(-1);
        assert_eq!(c.page, 0);
    }

    #[test]
    fn refresh_drops_stale_locked_and_undated_entries() {
        let mut c = Calendar::default();
        c.select(day(2026, 12, 1));
        let plain = Entry {
            date: Some(c.selected),
            ..Entry::default()
        };
        c.update(&[plain, Entry::default()]);
        assert_eq!(c.memories(), vec![0]);
        let hidden = Entry {
            locked: true,
            date: Some(c.selected),
            ..Entry::default()
        };
        c.update(&[hidden]);
        assert!(c.dates.is_empty());
    }

    #[test]
    fn month_grid_does_not_drop_the_sixth_week() {
        let mut c = Calendar::default();
        c.select(day(2024, 12, 1));
        let (start, end) = c.month_span();
        assert_eq!(start.weekday().num_days_from_monday(), 6);
        assert_eq!(end, day(2024, 12, 31));
        c.shift_days(-1);
        assert_eq!(c.selected, day(2024, 11, 30));
    }
}
