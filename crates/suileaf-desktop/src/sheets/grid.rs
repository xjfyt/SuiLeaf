//! 数据表的可视窗口。只缓存几何与索引，不复制行内容或重算金额。

use std::collections::{HashMap, HashSet};

use plinth_cpui::{ScrollMetrics, ScrollViewport, ScrollbarSpec};

use super::forms::{display, money};
use crate::theme;
use crate::ui::*;

const ROW: f32 = 40.0;
const HEADER: f32 = 42.0;
const SUMMARY: f32 = 39.0;
const FOOTER: f32 = 42.0;
const BAR: ScrollbarSpec = ScrollbarSpec {
    thickness: 4.0,
    inset: 1.0,
    end_margin: 2.0,
    min_thumb: 28.0,
};

#[derive(Default)]
pub(super) struct Grid {
    horizontal: ScrollMetrics,
    vertical: ScrollMetrics,
    widths: HashMap<String, f32>,
    sorting: HashMap<String, bool>,
    folded: HashSet<usize>,
    // 每组在视觉列表中的起点，末尾追加总高度所需的行数。
    offsets: Vec<usize>,
    error_index: usize,
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

struct Column<'a> {
    id: &'a str,
    title: &'a str,
    kind: &'a str,
    left: f32,
    width: f32,
    clip: Rect,
}

impl Column<'_> {
    fn cell(&self, band: Rect) -> Rect {
        Rect::new(self.left, band.y, self.width, band.h)
    }
}

fn default_width(id: &str, kind: &str, ledger: bool) -> f32 {
    // 默认七列共 654 像素，含两侧留白可完整放入 668 像素的窄窗口。
    if ledger {
        match id {
            "date" => return 118.0,
            "direction" => return 80.0,
            "category" => return 82.0,
            "amount" => return 136.0,
            "currency" => return 78.0,
            "memo" => return 82.0,
            "noteId" => return 78.0,
            _ => {}
        }
    }
    match (id, kind) {
        ("direction" | "currency", _) | (_, "checkbox") => 104.0,
        ("memo", _) => 200.0,
        (_, "date" | "month") => 142.0,
        (_, "money" | "formula") => 162.0,
        _ => 144.0,
    }
}

impl Grid {
    /// 表查询结果更换后调用。保留列宽和当前位置，丢弃旧组号。
    pub(super) fn refresh(&mut self) {
        self.folded.clear();
        self.offsets.clear();
        self.error_index = 0;
    }

    /// 排序规则按列 ID 定位，与列显示顺序无关。
    pub(super) fn set_sort(&mut self, rules: &Value) {
        self.sorting.clear();
        for rule in array(rules) {
            if let Some(column) = rule["column"].as_str() {
                self.sorting.insert(column.to_owned(), rule["desc"] == true);
            }
        }
    }

    /// 滚轮与翻页共享同一对滚动边界。
    pub(super) fn scroll(&mut self, dx: f32, dy: f32) {
        self.horizontal.offset = self.horizontal.scroll_by(dx);
        self.vertical.offset = self.vertical.scroll_by(dy);
    }

    pub(super) fn action(&mut self, id: &str) {
        let page = (self.vertical.viewport - ROW).max(ROW);
        let step = (self.horizontal.viewport * 0.7).max(96.0);
        match id {
            "grid:up" => self.scroll(0.0, -page),
            "grid:down" => self.scroll(0.0, page),
            "grid:left" => self.scroll(-step, 0.0),
            "grid:right" => self.scroll(step, 0.0),
            "grid:error" => self.error_index = self.error_index.wrapping_add(1),
            _ => {
                if let Some(i) = id.strip_prefix("grid:group:").and_then(|s| s.parse().ok()) {
                    if !self.folded.insert(i) {
                        self.folded.remove(&i);
                    }
                    self.offsets.clear();
                }
                if let Some(name) = id.strip_prefix("grid:width:") {
                    // 窄、标准、宽三档，初次点击放宽。只改变本地视图。
                    match self.widths.get(name).copied() {
                        Some(w) if w > 200.0 => {
                            self.widths.insert(name.to_owned(), 104.0);
                        }
                        Some(_) => {
                            self.widths.remove(name);
                        }
                        None => {
                            self.widths.insert(name.to_owned(), 272.0);
                        }
                    }
                }
            }
        }
    }

    fn row_count(&mut self, groups: &[Value], rows: &[Value]) -> usize {
        if groups.is_empty() {
            return rows.len();
        }
        if self.offsets.len() != groups.len() + 1 {
            self.offsets.clear();
            let mut position = 0;
            for (i, group) in groups.iter().enumerate() {
                self.offsets.push(position);
                position += 1;
                if !self.folded.contains(&i) {
                    position += array(&group["rows"]).len();
                }
            }
            self.offsets.push(position);
        }
        self.offsets[groups.len()]
    }

    // 跨过屏幕外的各组和组内不可见行，滚动时不逐组、逐行重扫。
    fn group_position(&self, row: usize) -> (usize, usize) {
        let group = self.offsets.partition_point(|&start| start <= row) - 1;
        (group, row - self.offsets[group])
    }

    fn columns<'a>(&mut self, table: &'a Value, result: &Value, area: Rect) -> Vec<Column<'a>> {
        let fields = array(&table["columns"]);
        let shown = array(&result["columns"]);
        let order: Vec<&Value> = if shown.first().is_some_and(Value::is_string) {
            let lookup: HashMap<_, _> = fields
                .iter()
                .filter_map(|field| Some((field["id"].as_str()?, field)))
                .collect();
            shown
                .iter()
                .filter_map(|id| lookup.get(id.as_str()?).copied())
                .collect()
        } else {
            fields.iter().collect()
        };
        let mut cols: Vec<_> = order
            .into_iter()
            .filter_map(|field| {
                let id = field["id"].as_str()?;
                let kind = field["kind"].as_str().unwrap_or("text");
                let title = field["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(id);
                let width = self
                    .widths
                    .get(id)
                    .copied()
                    .unwrap_or_else(|| default_width(id, kind, table["id"] == "ledger"));
                Some(Column {
                    id,
                    title,
                    kind,
                    left: area.x,
                    width,
                    clip: area,
                })
            })
            .collect();

        let content: f32 = cols.iter().map(|col| col.width).sum();
        let slack = (area.w - content).max(0.0) / cols.len().max(1) as f32;
        let frozen = cols
            .first()
            .map_or(0.0, |col| col.width + slack)
            .min(area.w);
        let pane = Rect::new(area.x + frozen, area.y, area.w - frozen, area.h);
        self.horizontal =
            ScrollMetrics::new(pane.w, (content - frozen).max(0.0), self.horizontal.offset);
        self.horizontal.offset = self.horizontal.scroll_by(0.0);
        let mut x = area.x;
        for (i, col) in cols.iter_mut().enumerate() {
            col.width += slack;
            if i == 1 {
                x -= self.horizontal.offset.round();
            }
            col.left = x;
            col.clip = col.cell(area).intersect(if i == 0 { area } else { pane });
            x += col.width;
        }
        cols.retain(|col| col.clip.w > 0.0);
        cols
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_, '_>,
        area: Rect,
        table: &Value,
        result: &Value,
        currency: Option<&str>,
    ) {
        if area.w < 100.0 || area.h < HEADER + SUMMARY + FOOTER {
            return;
        }
        let content = area.inset(7.0, 5.0);
        let head = Rect::new(content.x, content.y, content.w, HEADER);
        let foot = Rect::new(content.x, content.bottom() - FOOTER, content.w, FOOTER);
        let sum = Rect::new(content.x, foot.y - SUMMARY, content.w, SUMMARY);
        let body = Rect::new(content.x, head.bottom(), content.w, sum.y - head.bottom());
        let rows = array(&result["rows"]);
        let groups = array(&result["groups"]);
        let count = self.row_count(groups, rows);
        let height = count as f32 * ROW;
        let viewport = ScrollViewport::new(body, height, self.vertical.offset);
        self.vertical = viewport.metrics();
        let cols = self.columns(table, result, content);

        ui.glass(area, 20.0);
        let header_fill = if theme::dark() {
            theme::panel().alpha(0.76)
        } else {
            WHITE.alpha(0.42)
        };
        ui.fill(head, header_fill, 14.0);
        ui.fill(sum, theme::accent().alpha(0.055), 10.0);
        ui.fill(
            Rect::new(head.x + 8., head.bottom() - 1., head.w - 16., 1.),
            theme::ink().alpha(0.075),
            0.,
        );
        for col in &cols {
            draw_header(ui, head, col, self.sorting.get(col.id).copied());
            draw_summary(
                ui,
                sum,
                col,
                &result["summaries"][col.id],
                &result["summaryOps"][col.id],
                currency.is_some() && col.id == "amount",
            );
        }

        if count == 0 {
            draw_empty(
                ui,
                body,
                result["total"].as_u64().unwrap_or(0) > 0,
                currency.is_some(),
            );
        }
        for index in viewport.visible_rows(ROW, count) {
            let band = viewport.row(index, ROW);
            let clip = band.intersect(body);
            if groups.is_empty() {
                if let Some(row) = rows.get(index) {
                    draw_row(ui, band, clip, &cols, row);
                }
            } else {
                let (i, position) = self.group_position(index);
                let group = &groups[i];
                if position == 0 {
                    let stats = group_stats(group, &cols, currency);
                    draw_group(ui, band, clip, group, i, self.folded.contains(&i), &stats);
                } else if let Some(row) = array(&group["rows"]).get(position - 1) {
                    draw_row(ui, band, clip, &cols, row);
                }
            }
            let line = Rect::new(band.x + 8.0, band.bottom() - 1.0, band.w - 16.0, 1.0);
            ui.fill(line.intersect(body), theme::ink().alpha(0.065), 0.0);
        }
        if let Some(thumb) = viewport.thumb(BAR) {
            ui.fill(thumb, theme::muted().alpha(0.45), 2.0);
        }
        if let Some(col) = cols.first().filter(|_| self.horizontal.can_scroll()) {
            let right = col.clip.right();
            if self.horizontal.offset > 0.0 {
                let h = sum.bottom() - head.y - 16.0;
                for (offset, opacity) in [(0., 0.12), (1., 0.04), (2., 0.02)] {
                    ui.fill(
                        Rect::new(right + offset, head.y + 8., 1., h),
                        theme::ink().alpha(opacity),
                        0.,
                    );
                }
            }
            let track = Rect::new(right, body.y, self.horizontal.viewport, body.h);
            if let Some(thumb) =
                BAR.horizontal_thumb(track, self.horizontal.offset, self.horizontal.content)
            {
                ui.fill(thumb, theme::muted().alpha(0.38), 2.0);
            }
        }
        self.draw_footer(ui, foot, result);
    }

    fn draw_footer(&self, ui: &mut Ui<'_, '_>, area: Rect, result: &Value) {
        let mut end = area.right() - 8.0;
        for (metrics, back, next) in [
            (
                self.horizontal,
                ("grid:left", "chevron-left", "向左翻列"),
                ("grid:right", "chevron-right", "向右翻列"),
            ),
            (
                self.vertical,
                ("grid:up", "chevron-up", "上一页"),
                ("grid:down", "chevron-down", "下一页"),
            ),
        ] {
            if !metrics.can_scroll() {
                continue;
            }
            let pill = Rect::new(end - 60.0, area.y + 7.0, 60.0, 28.0);
            let (face, edge) = if theme::dark() {
                (theme::panel(), theme::line())
            } else {
                (WHITE.alpha(0.56), WHITE.alpha(0.72))
            };
            ui.fill(pill, face, 14.0);
            ui.border(pill, edge, 14.0);
            for (enabled, (id, icon, tip)) in [
                (metrics.offset < metrics.max_offset(), next),
                (metrics.offset > 0.0, back),
            ] {
                end -= 30.0;
                let r = Rect::new(end + 1.0, pill.y, 28.0, 28.0);
                if enabled {
                    ui.icon_button(r, id, icon, tip);
                } else {
                    ui.icon(r.inset(6.5, 6.5), icon, theme::muted().alpha(0.45));
                }
            }
            end -= 8.0;
        }
        let visible = result["visible"].as_u64().unwrap_or(0);
        let total = result["total"].as_u64().unwrap_or(0);
        let mut label = if visible == total {
            format!("共 {total} 条记录")
        } else {
            format!("已筛选 {visible} / {total} 条")
        };
        if result["excludedLocked"] == true {
            label.push_str("  ·  已排除锁定项");
        }
        let conflicts = result["excludedConflicts"].as_u64().unwrap_or(0);
        if conflicts != 0 {
            label.push_str(&format!("  ·  排除 {conflicts} 条冲突"));
        }
        ui.icon(
            Rect::new(area.x + 9.0, area.y + 14.0, 14.0, 14.0),
            "table",
            theme::muted(),
        );
        let left = area.x + 31.0;
        let width = ui.width(&label, 12.0).min((end - left).max(0.0));
        ui.label(
            Rect::new(left, area.y, width + 1.0, area.h),
            &label,
            12.0,
            theme::muted(),
        );

        let errors = array(&result["errors"]);
        if !errors.is_empty() {
            let x = left + width + 14.0;
            let rect = Rect::new(x, area.y, (end - x).max(0.0), area.h);
            let index = self.error_index % errors.len();
            let message = errors[index]["message"].as_str().unwrap_or("计算失败");
            ui.label(
                rect,
                &format!("异常未计入 {}/{} · {}", index + 1, errors.len(), message),
                12.0,
                theme::red(),
            );
            ui.hit(rect, "grid:error");
        }
    }
}

fn draw_empty(ui: &mut Ui<'_, '_>, body: Rect, filtered: bool, ledger: bool) {
    let mid = body.y + body.h * 0.5;
    let x = body.x + body.w * 0.5;
    let badge = Rect::new(x - 27., mid - 70., 54., 54.);
    ui.fill(badge, theme::accent().alpha(0.09), 19.);
    let edge = if theme::dark() {
        theme::line()
    } else {
        WHITE.alpha(0.92)
    };
    ui.border(badge, edge, 19.);
    ui.icon(
        badge.inset(14., 14.),
        if filtered { "filter" } else { "table" },
        theme::accent(),
    );
    let plus = Rect::new(badge.right() - 16., badge.bottom() - 16., 20., 20.);
    ui.fill(plus, theme::accent(), 10.);
    let on_accent = if theme::dark() { theme::panel() } else { WHITE };
    ui.border(plus, on_accent, 10.);
    ui.icon(plus.inset(4., 4.), "plus", on_accent);
    let message = if filtered {
        "没有符合条件的记录"
    } else if ledger {
        "还没有收支记录"
    } else {
        "这里还没有记录"
    };
    ui.center(
        Rect::new(body.x, mid - 6., body.w, 24.),
        message,
        14.,
        theme::ink(),
    );
    let left = if filtered { x - 106. } else { x - 50. };
    let button = Rect::new(left, mid + 31., 100., 32.);
    ui.pill(
        button,
        "new-row",
        if ledger { "记一笔" } else { "添加记录" },
        true,
    );
    if filtered {
        ui.pill(
            Rect::new(x + 6., button.y, 100., 32.),
            "clear",
            "清除筛选",
            false,
        );
    }
}

/// 滚动时沿用未裁切单元格的基线，冻结列两侧的命中与绘制共用裁切框。
fn text(ui: &mut Ui<'_, '_>, r: Rect, clip: Rect, label: &str, color: Color, right: bool) {
    let crop = r.intersect(clip);
    if crop.w < 1.0 || crop.h < 1.0 {
        return;
    }
    // 金额被水平截断会让数量级变得含混，裁切前先在可见宽度内显式省略。
    let r = if right {
        Rect::new(crop.x, r.y, crop.w, r.h)
    } else {
        r
    };
    let prefix = &label[..label.floor_char_boundary(480)];
    let value = prefix.lines().next().unwrap_or_default();
    let font = if right { FontKind::Mono } else { FontKind::Ui };
    let mut n = ui.f.measure(font, 13.0, value);
    let mut short = String::new();
    let overflow = n > crop.w || value.len() < label.len();
    if overflow && ui.hover(crop) && !value.is_empty() {
        ui.surface.tooltip = Some((crop, value.to_owned()));
    }
    let visible = if n > r.w || value.len() < label.len() {
        let room = (r.w - ui.f.measure(font, 13.0, "…")).max(0.0);
        let mut low = 0;
        let mut high = value.len();
        while low < high {
            let mid = value.ceil_char_boundary((low + high).div_ceil(2));
            if ui.f.measure(font, 13.0, &value[..mid]) <= room {
                low = mid;
            } else {
                high = value.floor_char_boundary(mid - 1);
            }
        }
        short.push_str(&value[..low]);
        short.push('…');
        n = ui.f.measure(font, 13.0, &short);
        short.as_str()
    } else {
        value
    };
    let metrics = ui.f.metrics(font, 13.0);
    let baseline = r.y + (r.h + metrics.ascent - metrics.descent) * 0.5;
    let x = if right { (r.right() - n).max(r.x) } else { r.x };
    ui.f.text(font, 13.0, x, baseline, visible, color, crop);
}

fn draw_header(ui: &mut Ui<'_, '_>, band: Rect, col: &Column<'_>, sort: Option<bool>) {
    let cell = col.cell(band);
    let clip = cell.intersect(col.clip);
    let numeric = matches!(col.kind, "number" | "formula" | "money");
    let hover = ui.hover(clip);
    let mut title = clip;
    ui.hit(clip, &format!("sort:{}", col.id));
    if hover {
        let hint = match sort {
            None => "按此列升序",
            Some(false) => "改为降序",
            Some(true) => "取消此列排序",
        };
        ui.surface.tooltip = Some((clip, format!("{} · {hint}", col.title)));
    }
    if hover && clip.w >= 58.0 {
        ui.fill(clip.inset(1., 4.), theme::accent().alpha(0.06), 11.);
        let start = if numeric {
            clip.x + 2.
        } else {
            clip.right() - 46.
        };
        for (offset, icon, action, hint) in [
            (0., "columns", "grid:width", "切换列宽"),
            (22., "more", "column", "列设置与统计"),
        ] {
            ui.icon_button(
                Rect::new(start + offset, cell.y + 10., 22., 22.),
                &format!("{action}:{}", col.id),
                icon,
                hint,
            );
        }
        if numeric {
            title.x += 44.;
        }
        title.w -= 44.;
    }
    let color = if sort.is_some() || hover {
        theme::accent()
    } else {
        theme::muted()
    };
    let mut name = title.inset(if hover { 5. } else { 10. }, 0.);
    if col.left == band.x && col.id == "date" && col.width >= 118. {
        name.x += 17.;
        name.w -= 17.;
    }
    if let Some(desc) = sort
        && name.w >= 42.
    {
        let marker = if desc { "chevron-down" } else { "chevron-up" };
        let x = if numeric {
            name.x
        } else {
            (name.x + ui.width(col.title, 12.) + 5.).min(name.right() - 13.)
        };
        ui.icon(
            Rect::new(x, name.y + 14.5, 13., 13.),
            marker,
            theme::accent(),
        );
        if numeric {
            name.x += 16.;
        }
        name.w -= 16.;
    }
    let label = if name.w < 48. && col.title == "来源笔记" {
        "笔记"
    } else {
        col.title
    };
    if numeric {
        ui.right(name, label, 12., color);
    } else if name.w >= 24. {
        ui.bold(name, label, 12., color);
    }
}

fn draw_summary(
    ui: &mut Ui<'_, '_>,
    band: Rect,
    col: &Column<'_>,
    value: &Value,
    op: &Value,
    gross: bool,
) {
    let r = col.cell(band);
    let clip = r.intersect(col.clip);
    ui.hit(clip, &format!("column:{}", col.id));
    let label = match op.as_str().unwrap_or_default() {
        "sum" if gross => "流水",
        "sum" => "合计",
        "min" => "最小",
        "max" => "最大",
        "average" => "均值",
        "count" => "计数",
        "empty" => "空白",
        "filled" => "非空",
        "unique" => "去重",
        _ => "统计",
    };
    let value = display(value);
    if !value.is_empty() {
        text(
            ui,
            r.inset(9.0, 0.0),
            clip,
            &format!("{label}  {value}"),
            theme::accent(),
            true,
        );
    } else if ui.hover(clip) {
        ui.center(clip, "设置统计", 12.0, theme::accent());
    } else if r.x == band.x {
        ui.label(clip.inset(9.0, 0.0), "筛选统计", 12.0, theme::muted());
    }
}

fn draw_row(ui: &mut Ui<'_, '_>, band: Rect, clip: Rect, cols: &[Column<'_>], row: &Value) {
    if ui.hover(clip) {
        ui.fill(clip.inset(0., 1.), theme::accent().alpha(0.07), 10.);
    }
    let note = row["noteId"].as_str().filter(|id| {
        !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    });
    let mut row_hit = clip;
    // 日期旁保留跳转，宽表即使滚出了来源列也能返回笔记。
    if let Some(id) = note {
        let link = Rect::new(band.x, band.y, 27.0, band.h);
        let target = link.intersect(clip);
        ui.hit(target, &format!("note:{id}"));
        let glyph = link.inset(6.5, 13.0);
        if glyph.intersect(clip).h >= glyph.h {
            ui.icon(glyph, "arrow-up-right", theme::accent());
        }
        row_hit.x += link.w;
        row_hit.w = (row_hit.w - link.w).max(0.0);
    }
    if let Some(id) = row["id"].as_str() {
        ui.hit(row_hit, &format!("row:{id}"));
    }
    let shows_currency = cols
        .iter()
        .any(|c| c.id == "currency" && c.clip.w >= c.width - 1.);
    for (i, col) in cols.iter().enumerate() {
        let crop = col.clip.intersect(clip);
        let mut cell = col.cell(band).inset(10.0, 0.0);
        // 日期统一保留来源图标的位置，混合手动记录与日记条目时仍然对齐。
        if i == 0 && (note.is_some() || col.id == "date" && col.width >= 118.) {
            cell.x += 17.0;
            cell.w -= 17.0;
        }
        let raw = &row[col.id];
        if col.id == "noteId"
            && let Some(id) = note
        {
            text(ui, cell, crop, "打开笔记", theme::accent(), false);
            ui.hit(crop, &format!("note:{id}"));
            continue;
        }
        let numeric = matches!(col.kind, "number" | "formula" | "money");
        if col.id == "direction" && matches!(raw.as_str(), Some("income" | "expense")) {
            draw_direction(ui, cell, crop, raw == "income");
            continue;
        }
        let (label, color) = match (col.id, raw.as_str()) {
            (_, _) if raw.is_null() => ("—".to_owned(), theme::muted()),
            (_, _) if col.kind == "money" => {
                let code = row["currency"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("CNY");
                let amount = money(&display(raw));
                let value = if shows_currency {
                    amount
                } else {
                    format!("{code} {amount}")
                };
                let color = if col.id == "amount" && row["direction"] == "income" {
                    super::income()
                } else {
                    theme::ink()
                };
                (value, color)
            }
            ("currency", Some(code)) => (code.to_owned(), theme::muted()),
            (_, Some(s)) => {
                text(ui, cell, crop, s, theme::ink(), numeric);
                continue;
            }
            _ => (display(raw), theme::ink()),
        };
        text(ui, cell, crop, &label, color, numeric);
    }
}

fn draw_direction(ui: &mut Ui<'_, '_>, cell: Rect, clip: Rect, income: bool) {
    let (name, arrow, color) = if income {
        ("收入", "arrow-down-left", super::income())
    } else {
        ("支出", "arrow-up-right", super::expense())
    };
    let badge = Rect::new(cell.x - 1., cell.y + 8., 59., 24.);
    if clip.x <= badge.x
        && clip.right() >= badge.right()
        && clip.y <= badge.y
        && clip.bottom() >= badge.bottom()
    {
        ui.fill(badge, color.alpha(0.105), 12.);
        ui.icon(
            Rect::new(badge.x + 6., badge.y + 5.5, 13., 13.),
            arrow,
            color,
        );
        ui.label(
            Rect::new(badge.x + 22., badge.y, 32., badge.h),
            name,
            12.,
            color,
        );
    } else {
        text(ui, cell, clip, name, color, false);
    }
}

fn group_stats(group: &Value, columns: &[Column<'_>], currency: Option<&str>) -> String {
    if let Some(code) = currency {
        let ledger = &group["ledger"];
        if ledger[code].is_null() {
            return format!("本组无 {code} 流水");
        }
        let value = |key| super::home::summary(ledger, code, key);
        return format!(
            "{code}    收入 {}    支出 {}    结余 {}",
            value("income"),
            value("expense"),
            value("balance")
        );
    }
    columns
        .iter()
        .filter_map(|col| {
            let value = display(&group["summaries"][col.id]);
            (!value.is_empty()).then(|| format!("{}  {value}", col.title))
        })
        .collect::<Vec<_>>()
        .join("     ")
}

fn draw_group(
    ui: &mut Ui<'_, '_>,
    band: Rect,
    clip: Rect,
    group: &Value,
    index: usize,
    collapsed: bool,
    stats: &str,
) {
    ui.fill(
        clip.inset(0., 1.),
        theme::accent().alpha(if ui.hover(clip) { 0.12 } else { 0.075 }),
        10.,
    );
    ui.hit(clip, &format!("grid:group:{index}"));
    let arrow = if collapsed {
        "chevron-right"
    } else {
        "chevron-down"
    };
    let icon = Rect::new(band.x + 10., band.y + 13., 14., 14.);
    if icon.intersect(clip).h >= icon.h {
        ui.icon(icon, arrow, theme::accent());
    }
    let key = match group["key"].as_str() {
        Some("income") => "收入".to_owned(),
        Some("expense") => "支出".to_owned(),
        _ if group["key"].is_null() => "空白".to_owned(),
        _ => display(&group["key"]),
    };
    let count = array(&group["rows"]).len();
    let left = Rect::new(band.x + 31.0, band.y, band.w * 0.31, band.h);
    text(
        ui,
        left,
        clip,
        &format!("{key}  ·  {count} 条"),
        theme::accent(),
        false,
    );
    let x = left.right() + 12.0;
    let right = Rect::new(x, band.y, band.right() - x - 12.0, band.h);
    text(ui, right, clip, stats, theme::accent(), true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_hits_distinguish_source_note_header_and_row() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let mut ctx = Ctx::new(scratch.path().join("vault"))?;
        let mut surface = Surface::default();
        let mut renderer = plinth_render::Renderer::offscreen(740., 450., 1., WHITE, None, None)
            .map_err(anyhow::Error::msg)?;
        let table = suileaf_tables::ledger_table();
        let row = json!({"id":"entry_7","date":"2024-02-29","direction":"expense",
                         "category":"交通","amount":"6.70","currency":"CNY","noteId":"note_2"});
        let result = suileaf_tables::query(&table, &[row], &json!({}))?;
        let mut grid = Grid::default();
        let area = Rect::new(20., 25., 700., 400.);
        renderer.draw(|f| {
            surface.reset();
            let mut ui = Ui {
                f,
                ctx: &mut ctx,
                surface: &mut surface,
            };
            grid.draw(&mut ui, area, &table, &result, Some("CNY"));
        });
        let hit = |x, y| surface.hits.at(x, y).map(String::as_str);
        assert_eq!(hit(37., 43.), Some("sort:date"));
        assert_eq!(hit(37., 78.), Some("note:note_2"));
        assert_eq!(hit(82., 78.), Some("row:entry_7"));
        assert_eq!(hit(82., 114.), None);
        assert_eq!(hit(37., 363.), Some("column:date"));
        assert_eq!(hit(3., 78.), None);
        assert_eq!(hit(131., 51.), Some("sort:date"));
        surface.pointer = Some((131., 51.));
        renderer.draw(|f| {
            surface.reset();
            let mut ui = Ui {
                f,
                ctx: &mut ctx,
                surface: &mut surface,
            };
            grid.draw(&mut ui, area, &table, &result, Some("CNY"));
        });
        let hit = |x, y| surface.hits.at(x, y).map(String::as_str);
        assert_eq!(hit(37., 51.), Some("sort:date"));
        assert_eq!(hit(111., 51.), Some("grid:width:date"));
        assert_eq!(hit(131., 51.), Some("column:date"));
        assert_eq!(
            surface.tooltip.as_ref().map(|(_, tip)| tip.as_str()),
            Some("列设置与统计")
        );
        let compact = Rect::new(20., 25., 668., 303.);
        let filtered = json!({"total": 1, "visible": 0, "rows": []});
        surface.pointer = None;
        renderer.draw(|f| {
            surface.reset();
            let mut ui = Ui {
                f,
                ctx: &mut ctx,
                surface: &mut surface,
            };
            grid.draw(&mut ui, compact, &table, &filtered, Some("CNY"));
        });
        let hit = |x, y| surface.hits.at(x, y).map(String::as_str);
        assert_eq!(hit(300., 204.), Some("new-row"));
        assert_eq!(hit(410., 204.), Some("clear"));
        assert_eq!(hit(37., 260.), Some("column:date"));
        assert_eq!(hit(670., 51.), Some("sort:noteId"));
        Ok(())
    }

    #[test]
    fn currency_rendering_preserves_precision_and_sign() {
        assert_eq!(money("-802354.3010"), "-802,354.3010");
        assert_eq!(money("0"), "0.00");
        assert_eq!(money("+32"), "+32.00");
        assert_eq!(money("12.3"), "12.30");
        assert_eq!(money(".04"), "0.04");
        assert_eq!(money(""), "");
        assert_eq!(money("1E5"), "1E5");
        assert_eq!(money("--1.22"), "--1.22");
    }

    #[test]
    fn narrow_ledger_shows_all_default_columns_with_no_horizontal_scroll() {
        let table = suileaf_tables::ledger_table();
        let mut grid = Grid::default();
        for width in [668., 703., 980.] {
            let area = Rect::new(250., 120., width, 303.);
            let cols = grid.columns(&table, &json!({}), area.inset(7., 5.));
            assert_eq!(cols.len(), 7);
            assert!(cols.iter().all(|col| col.clip.w >= col.width - 0.01));
            assert!(!grid.horizontal.can_scroll());
        }
    }

    #[test]
    fn group_overview_distinguishes_cashflow_from_balance() {
        let group = json!({
            "summaries":{"amount":{"CNY":"18.00"}},
            "ledger":{"CNY":{"income":"5.00","expense":"13.00","balance":"-8.00"}}
        });
        let cny = group_stats(&group, &[], Some("CNY"));
        assert!(cny.contains("结余 -8.00"));
        assert!(!cny.contains("18.00"));
        assert_eq!(group_stats(&group, &[], Some("USD")), "本组无 USD 流水");
    }

    #[test]
    fn first_visible_column_is_frozen_across_wide_tables() {
        let table = suileaf_tables::ledger_table();
        let result = json!({"columns":["category","date","direction","amount","memo","currency"]});
        let bounds = Rect::new(224., 140., 500., 385.);
        let mut grid = Grid::default();
        let first = grid.columns(&table, &result, bounds)[0].clip;
        assert!(grid.horizontal.can_scroll());
        grid.scroll(350., 0.);
        let visible = grid.columns(&table, &result, bounds);
        assert_eq!(visible[0].id, "category");
        assert_eq!(visible[0].clip, first);
        assert!(visible[1..].iter().all(|col| col.clip.x >= first.right()));
        assert_eq!(visible.last().map(|col| col.id), Some("currency"));
        grid.action("grid:width:category");
        let wider = grid.columns(&table, &result, bounds);
        assert!(wider[0].clip.w > first.w);
    }

    #[test]
    fn folded_group_does_not_hide_the_following_header() {
        let data = json!([{"rows":[{},{}]}, {"rows":[{}]}]);
        let mut grid = Grid::default();
        let groups = array(&data);
        assert_eq!(grid.row_count(groups, &[]), 5);
        assert_eq!(grid.group_position(3), (1, 0));
        grid.action("grid:group:0");
        assert_eq!(grid.row_count(groups, &[]), 3);
        assert_eq!(grid.group_position(1), (1, 0));
        assert_eq!(grid.group_position(2), (1, 1));
        grid.refresh();
        assert_eq!(grid.row_count(groups, &[]), 5);
        assert_eq!(grid.group_position(2), (0, 2));
    }

    #[test]
    fn ungrouped_rows_use_no_auxiliary_index() {
        let rows = vec![Value::Null; 10_000];
        let mut grid = Grid::default();
        assert_eq!(grid.row_count(&[], &rows), rows.len());
        assert!(grid.offsets.is_empty());
        grid.vertical = ScrollMetrics::new(240.0, ROW * rows.len() as f32, 0.0);
        grid.action("grid:down");
        assert_eq!(grid.vertical.offset, 240.0 - ROW);
        grid.scroll(0.0, 1_000_000.0);
        assert_eq!(grid.vertical.offset, grid.vertical.max_offset());
    }
}
