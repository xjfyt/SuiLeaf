//! 用 GFM 允许的分隔线长度记录列宽，保留原有冒号、空白和行尾。
//! 各端约定每个短横线代表 8 个逻辑像素。只有全部列均为 6..=100 个才启用。

use super::{Edit, OPTS, cells};
use std::ops::Range;

pub(in crate::editor) const DEFAULT_WIDTH: f32 = 128.;
const UNIT: f32 = 8.;
const MIN: usize = 6;
const MAX: usize = 100;

pub(in crate::editor) fn snap(px: f32) -> f32 {
    (px / UNIT).round().clamp(MIN as f32, MAX as f32) * UNIT
}

pub(in crate::editor) fn widths(raw: &str) -> Option<Vec<f32>> {
    let line = raw.lines().nth(1)?;
    if !cells::is_delimiter(line) {
        return None;
    }
    cells::cells(OPTS, line)
        .into_iter()
        .map(|cell| {
            let count = line[cell.content].trim_matches(':').len();
            (MIN..=MAX).contains(&count).then_some(count as f32 * UNIT)
        })
        .collect()
}

// 仅替换列宽对应的短横线，不重新排版整张表。
fn delimiter(raw: &str, widths: Option<&[f32]>) -> Option<(Range<usize>, String)> {
    let start = raw.find('\n')? + 1;
    let line = raw[start..].lines().next()?;
    if !cells::is_delimiter(line) {
        return None;
    }
    let fields = cells::cells(OPTS, line);
    if fields.is_empty() || widths.is_some_and(|w| w.len() != fields.len()) {
        return None;
    }
    let mut next = String::with_capacity(line.len());
    let mut prev = 0;
    for (index, field) in fields.into_iter().enumerate() {
        let part = &line[field.content.clone()];
        let begin = field.content.start + part.find('-')?;
        let end = field.content.start + part.rfind('-')? + 1;
        let count = match widths {
            None => 3,
            Some(w) if w[index].is_finite() => (snap(w[index]) / UNIT) as usize,
            _ => return None,
        };
        next.push_str(&line[prev..begin]);
        next.extend(std::iter::repeat_n('-', count));
        prev = end;
    }
    next.push_str(&line[prev..]);
    Some((start..start + line.len(), next))
}

/// 将列宽变化换算成一次可撤销替换，正文两端的选区随分隔行平移。
pub(in crate::editor) fn width_edit(
    source: &str,
    table_start: usize,
    widths: Option<&[f32]>,
    caret: usize,
    anchor: usize,
) -> Option<Edit> {
    let (line, next) = delimiter(source.get(table_start..)?, widths)?;
    let range = table_start + line.start..table_start + line.end;
    let remap = |at: usize| {
        if at >= range.end {
            at - range.len() + next.len()
        } else {
            at.min(range.start + next.len())
        }
    };
    let (caret, anchor) = (remap(caret), remap(anchor));
    Some((range, next, caret, anchor))
}

pub(super) fn extend(
    mut next: String,
    caret: usize,
    widths: &mut Vec<f32>,
    column: usize,
) -> Option<(String, usize)> {
    if column > widths.len() {
        return None;
    }
    widths.insert(column, DEFAULT_WIDTH);
    let (range, line, caret, _) = width_edit(&next, 0, Some(widths), caret, caret)?;
    next.replace_range(range, &line);
    Some((next, caret))
}
