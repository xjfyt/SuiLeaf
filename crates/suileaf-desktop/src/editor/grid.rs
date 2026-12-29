//! Markdown 管道表的编辑计划。只对解析器识别的表格操作，所有对外坐标均为原文
//! UTF-8 字节偏移。一个动作返回一次替换，确保撤销同时还原内容和选区。

mod width;

use std::ops::Range;
pub(super) use width::{DEFAULT_WIDTH, snap, width_edit, widths};

use plinth_core::Selection;
use plinth_markdown::{
    self as md, Align, ParseOptions,
    cells::{self, Change, Step},
};
use plinth_richtext::{SourceBridge, leaf_at_or_before, plan_table_paste};
use ropey::Rope;
use rust_decimal::Decimal;
use zeroize::Zeroizing;

type Edit = (Range<usize>, String, usize, usize);
const OPTS: ParseOptions = ParseOptions::with_line_breaks(true);

struct Grid<'a> {
    start: usize,
    raw: &'a str,
    head: usize,
    anchor: usize,
}

impl<'a> Grid<'a> {
    fn at(source: &'a str, parsed: &md::Markdown, head: usize, anchor: usize) -> Option<Self> {
        let leaf = leaf_at_or_before(parsed, head)?;
        if !leaf.table {
            return None;
        }
        let start = leaf.range.start;
        // 末行换行属于上下文，插行或排序都不能吞掉下一段的分隔。
        let raw = source
            .get(leaf.range.clone())?
            .trim_end_matches(['\r', '\n']);
        let head = head.checked_sub(start)?;
        let anchor = anchor.checked_sub(start)?;
        raw.get(head.min(anchor)..head.max(anchor))?;
        if !cells::is_delimiter(raw.lines().nth(1)?) {
            return None;
        }
        Some(Self {
            start,
            raw,
            head,
            anchor,
        })
    }

    fn selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let (r1, c1) = cells::cell_at(OPTS, self.raw, self.head)?;
        let (r2, c2) = cells::cell_at(OPTS, self.raw, self.anchor)?;
        Some(((r1.min(r2), c1.min(c2)), (r1.max(r2), c1.max(c2))))
    }

    fn step(&self, step: Step) -> Option<Edit> {
        let target = cells::step(OPTS, self.raw, self.head, step)?;
        if let Some((at, row)) = target.insert {
            let row = row.replace('\n', line_ending(self.raw));
            let at = self.start + at;
            let caret = self.start + target.select.start + line_ending(self.raw).len() - 1;
            return Some((at..at, row, caret, caret));
        }
        if let Some(col) = target.missing_col {
            // 短行可能省略末尾多格，使用真实空格和分隔符让下一次输入仍落在目标列。
            let row = self.raw[..target.select.start]
                .matches('\n')
                .count()
                .checked_sub(1)?;
            let (next, at, ..) = cells::paste_tsv(OPTS, self.raw, row..=row, col..=col, " ")?;
            return self.replace(next, at);
        }
        Some((
            0..0,
            String::new(),
            self.start + target.select.end,
            self.start + target.select.start,
        ))
    }

    fn replace(&self, mut next: String, at: usize) -> Option<Edit> {
        next.get(..at)?;
        let mut cursor = at;
        // Folio 的结构命令生成 LF，新插入的行需要与 CRLF 文档一致。
        if self.raw.contains("\r\n") {
            let prefix = next[..at].replace("\r\n", "\n");
            cursor = prefix.len() + prefix.matches('\n').count();
            next = next.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        let caret = self.start + cursor;
        if next == self.raw {
            return Some((0..0, String::new(), caret, caret));
        }
        let rope = Rope::from_str(self.raw);
        let plan =
            plinth_richtext::commands::diff_replace_plan(&rope, 0, self.raw, &next, cursor, false);
        let begin = self.start + rope.char_to_byte(plan.replace.start);
        let end = self.start + rope.char_to_byte(plan.replace.end);
        Some((begin..end, plan.insert, caret, caret))
    }

    fn change(&self, command: &str) -> Option<Edit> {
        let op = match command {
            "rowAbove" => Change::RowAbove,
            "row" => Change::RowBelow,
            "columnLeft" => Change::ColumnLeft,
            "column" => Change::ColumnRight,
            "deleteRow" => Change::DeleteRow,
            "deleteColumn" => Change::DeleteColumn,
            "moveRowUp" => Change::MoveRowUp,
            "moveRowDown" => Change::MoveRowDown,
            "moveColumnLeft" => Change::MoveColumnLeft,
            "moveColumnRight" => Change::MoveColumnRight,
            "alignLeft" => Change::Align(Align::Left),
            "alignCenter" => Change::Align(Align::Center),
            "alignRight" => Change::Align(Align::Right),
            _ => return None,
        };
        // 统一成 LF 后再改行序，防止 CR 跟着原行被挪到末尾。
        let head = self.head - self.raw[..self.head].matches("\r\n").count();
        let (next, at) = cells::change(OPTS, &self.raw.replace("\r\n", "\n"), head, op)?;
        if matches!(op, Change::ColumnLeft | Change::ColumnRight)
            && let Some(mut saved) = widths(self.raw)
        {
            let (_, col) = cells::cell_at(OPTS, self.raw, self.head)?;
            let index = col + usize::from(op == Change::ColumnRight);
            let (next, at) = width::extend(next, at, &mut saved, index)?;
            return self.replace(next, at);
        }
        self.replace(next, at)
    }

    fn sort(&self, descending: bool) -> Option<Edit> {
        let (row, col) = cells::cell_at(OPTS, self.raw, self.head)?;
        let mut lines = self.raw.lines();
        let header = lines.next()?;
        let delimiter = lines.next()?;
        let rows: Vec<_> = lines.collect();
        let keys = rows.iter().map(|line| {
            cells::cells(OPTS, line)
                .get(col)
                .map_or("", |cell| &line[cell.content.clone()])
        });
        let order = order(keys, "", Some(!descending));
        let mut next = format!("{header}\n{delimiter}");
        let mut sorted_row = 0;
        for (index, original) in order.into_iter().enumerate() {
            if original + 1 == row {
                sorted_row = index + 1;
            }
            next.push('\n');
            next.push_str(rows[original]);
        }
        let at = cells::cell_caret(OPTS, &next, sorted_row, col)
            .or_else(|| cells::cell_caret(OPTS, &next, 0, col))?;
        self.replace(next, at)
    }

    fn paste_cells(&self, text: &str) -> Option<Edit> {
        let ((r, c), (last_r, last_c)) = self.selection()?;
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let rows = normalized.lines().count();
        let cols = normalized
            .lines()
            .map(|line| line.split('\t').count())
            .max()?;
        let mut raw = self.raw.to_owned();
        let old_columns = cells::cells(OPTS, raw.lines().nth(1)?).len();
        let old_rows = raw.lines().count().checked_sub(1)?;
        let width = old_columns.max(c.checked_add(cols)?);
        let height = old_rows.max(r.checked_add(rows)?);
        // 不允许把异常稀疏的剪贴板展开成巨型矩形。调用方可回退为单格文本。
        if width.checked_mul(height)? > 500_000 {
            return None;
        }
        // 先批量补齐新行和分隔行的列数，避免对大块 TSV 的每一行重新解析整张表。
        if width > old_columns {
            let mut expanded = Vec::with_capacity(old_rows + 1);
            let delimiter = if widths(self.raw).is_some() {
                " ---------------- |"
            } else {
                " --- |"
            };
            for (n, line) in raw.lines().enumerate() {
                let mut out = line.to_owned();
                let fields = cells::cells(OPTS, line);
                if fields.len() < width {
                    if !line[fields.last()?.segment.end..].starts_with('|') {
                        out.push_str(" |");
                    }
                    let pad = if n == 1 { delimiter } else { "  |" };
                    out.push_str(&pad.repeat(width - fields.len()));
                }
                expanded.push(out);
            }
            raw = expanded.join("\n");
        }
        if height > old_rows {
            let extra = format!("\n|{}", "  |".repeat(width));
            raw.push_str(&extra.repeat(height - old_rows));
        }
        let (next, at, ..) = cells::paste_tsv(OPTS, &raw, r..=last_r, c..=last_c, &normalized)?;
        self.replace(next, at)
    }
}

/// 永久排序与临时预览共用比较规则。整列可解析为十进制时才按数值比较，
/// 空值总在尾部，等值行保持相对位置。
fn order<'a>(
    keys: impl Iterator<Item = &'a str>,
    query: &str,
    ascending: Option<bool>,
) -> Vec<usize> {
    let query = Zeroizing::new(query.trim().to_lowercase());
    let Some(ascending) = ascending else {
        if query.is_empty() {
            return (0..keys.count()).collect();
        }
        // 键入搜索词时只缓存行号，避免每个字符都保留整列的大小写转换副本。
        return keys
            .enumerate()
            .filter_map(|(index, key)| {
                Zeroizing::new(key.to_lowercase())
                    .contains(query.as_str())
                    .then_some(index)
            })
            .collect();
    };
    let mut rows = Vec::new();
    let mut numeric = true;
    for (index, key) in keys.enumerate() {
        let number = Decimal::from_str_exact(key).ok();
        numeric &= key.is_empty() || number.is_some();
        let text = Zeroizing::new(key.to_lowercase());
        if text.contains(query.as_str()) {
            rows.push((index, text, number));
        }
    }
    rows.sort_by(|a, b| {
        a.1.is_empty().cmp(&b.1.is_empty()).then_with(|| {
            let order = if numeric {
                a.2.cmp(&b.2)
            } else {
                a.1.as_str().cmp(b.1.as_str())
            };
            if ascending { order } else { order.reverse() }
        })
    });
    rows.into_iter().map(|r| r.0).collect()
}

type Label = Zeroizing<String>;

/// 筛选时只借用一次原文，避免把日记其余段落复制到预览中。
#[derive(Default)]
pub(super) struct Preview {
    pub(super) headers: Vec<Label>,
    pub(super) rows: Vec<Vec<Label>>,
    pub(super) selected: usize,
}

impl Preview {
    /// 光标为原文的 UTF-8 字节偏移。非表格位置不创建预览。
    pub(super) fn open(source: &str, caret: usize) -> Option<Self> {
        let parsed = md::parse_with_options(source, OPTS);
        let grid = Grid::at(source, &parsed, caret, caret)?;
        let mut lines = grid.raw.lines();
        let columns = |line: &str| {
            cells::cells(OPTS, line)
                .into_iter()
                .map(|cell| {
                    Zeroizing::new(line[cell.content].replace("\\|", "|").replace("<br>", " "))
                })
                .collect::<Vec<_>>()
        };
        let mut headers = columns(lines.next()?);
        if headers.is_empty() {
            return None;
        }
        for (i, col) in headers.iter_mut().enumerate() {
            if col.is_empty() {
                **col = format!("第 {} 列", i + 1);
            }
        }
        let selected = cells::cell_at(OPTS, grid.raw, grid.head)
            .map_or(0, |(_, col)| col.min(headers.len() - 1));
        let rows = lines.skip(1).map(columns).collect();
        Some(Self {
            headers,
            rows,
            selected,
        })
    }

    /// 在指定列按子串筛选，返回匹配行的原始索引。排序参数为真时升序。
    pub(super) fn filter(&self, column: usize, query: &str, sort: Option<bool>) -> Vec<usize> {
        let keys = self
            .rows
            .iter()
            .map(|row| row.get(column).map_or("", |cell| cell.as_str()));
        order(keys, query, sort)
    }

    /// 只汇总全为纯数字或留白的列。带单位的文本与多币种混列均不作金额推断。
    pub(super) fn totals(&self, visible: &[usize]) -> Vec<String> {
        let mut sums = vec![Some((Decimal::ZERO, 0usize)); self.headers.len()];
        for &row in visible {
            for (v, sum) in self.rows[row].iter().zip(&mut sums) {
                if !v.is_empty() {
                    *sum = sum.and_then(|(n, count)| {
                        n.checked_add(Decimal::from_str_exact(v).ok()?)
                            .map(|next| (next, count + 1))
                    });
                }
            }
        }
        sums.into_iter()
            .map(|v| match v {
                Some((n, count)) if count > 0 => format!("合计 {}", n.normalize()),
                _ => String::new(),
            })
            .collect()
    }
}

fn line_ending(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn insert_table(source: &str, selection: Range<usize>, table: &str, header: bool) -> Option<Edit> {
    let before = source.get(..selection.start)?;
    let after = source.get(selection.end..)?;
    let eol = line_ending(source);
    let mut insert = String::new();
    if !before.is_empty() {
        if !before.ends_with('\n') {
            insert.push_str(eol);
        }
        if !before.ends_with(&eol.repeat(2)) {
            insert.push_str(eol);
        }
    }
    let start = selection.start + insert.len();
    let table = table
        .trim_end_matches(['\r', '\n'])
        .replace("\r\n", "\n")
        .replace('\n', eol);
    insert.push_str(&table);
    if !after.starts_with(eol) {
        insert.push_str(eol);
    }
    if !after.is_empty() && !after.starts_with(&eol.repeat(2)) {
        insert.push_str(eol);
    }
    let (caret, anchor) = if header {
        let label = cells::cell_content_bounds(OPTS, &table, 0, 0)?;
        (start + label.end, start + label.start)
    } else {
        let end = start + table.len();
        (end, end)
    };
    Some((selection, insert, caret, anchor))
}

pub(super) fn at_table(source: &str, parsed: &md::Markdown, head: usize, anchor: usize) -> bool {
    Grid::at(source, parsed, head, anchor).is_some()
}

/// 菜单只持有几何信息。即使右键点中源码的分隔行，也可删除整表或恢复列宽。
pub(crate) struct TableContext {
    cell: Option<(usize, usize)>,
    data_rows: usize,
    columns: usize,
    width: Option<f32>,
    custom: bool,
}

impl TableContext {
    pub(crate) fn allows(&self, command: &str) -> bool {
        if command == "deleteTable" {
            return true;
        }
        if command == "resetWidths" {
            return self.custom;
        }
        let Some((row, column)) = self.cell else {
            return false;
        };
        match command {
            "deleteRow" | "rowAbove" => row > 0,
            "deleteColumn" => self.columns > 1,
            "moveRowUp" => row > 1,
            "moveRowDown" => row > 0 && row < self.data_rows,
            "moveColumnLeft" => column > 0,
            "moveColumnRight" => column + 1 < self.columns,
            "sortAsc" | "sortDesc" => self.data_rows > 1,
            "narrowColumn" => self.width.is_none_or(|w| snap(w - 32.) < w),
            "widenColumn" => self.width.is_none_or(|w| snap(w + 32.) > w),
            _ => true,
        }
    }
}

pub(super) fn table_context(
    source: &str,
    parsed: &md::Markdown,
    head: usize,
    anchor: usize,
) -> Option<TableContext> {
    let grid = Grid::at(source, parsed, head, anchor)?;
    let cell = cells::cell_at(OPTS, grid.raw, grid.head);
    let sizes = widths(grid.raw);
    Some(TableContext {
        cell,
        data_rows: grid.raw.lines().count().saturating_sub(2),
        columns: cells::cells(OPTS, grid.raw.lines().nth(1)?).len(),
        width: cell.and_then(|(_, c)| sizes.as_ref()?.get(c).copied()),
        custom: sizes.is_some(),
    })
}

/// 在原文模式也允许调整列宽。优先用已记录宽度，其次用当前可见排版。
pub(super) fn menu_width(
    source: &str,
    caret: usize,
    anchor: usize,
    command: &str,
    measured: Option<&[f32]>,
) -> Option<Edit> {
    let parsed = md::parse_with_options(source, OPTS);
    let grid = Grid::at(source, &parsed, caret, anchor)?;
    if command == "resetWidths" {
        return width_edit(source, grid.start, None, caret, anchor);
    }
    let (_, index) = cells::cell_at(OPTS, grid.raw, grid.head)?;
    let count = cells::cells(OPTS, grid.raw.lines().nth(1)?).len();
    let mut values = widths(grid.raw)
        .or_else(|| measured.filter(|w| w.len() == count).map(<[f32]>::to_vec))
        .unwrap_or_else(|| vec![DEFAULT_WIDTH; count]);
    let delta = match command {
        "widenColumn" => 32.,
        "narrowColumn" => -32.,
        _ => return None,
    };
    *values.get_mut(index)? += delta;
    width_edit(source, grid.start, Some(&values), caret, anchor)
}

/// 生成一个普通表格命令。None 表示当前位置不支持此操作，宿主可继续普通编辑。
pub(super) fn apply(
    source: &str,
    caret: usize,
    anchor: usize,
    command: &str,
    paste: &str,
) -> Option<Edit> {
    let selection = caret.min(anchor)..caret.max(anchor);
    let selected = source.get(selection.clone())?;
    let size = command.strip_prefix("table:");
    if size.is_none()
        && command != "table"
        && !source.contains('|')
        && !(command == "paste" && paste.contains('\t'))
    {
        return None;
    }
    let parsed = md::parse_with_options(source, OPTS);
    let grid = Grid::at(source, &parsed, caret, anchor);
    if let Some(size) = size {
        let (rows, cols) = size.split_once('x')?;
        let rows = rows.parse::<usize>().ok()?;
        let cols = cols.parse::<usize>().ok()?;
        if !(1..=20).contains(&rows) || !(1..=12).contains(&cols) {
            return None;
        }
        let at = match grid {
            Some(g) => g.start + g.raw.len(),
            None if selection.is_empty() => selection.start,
            _ => return None,
        };
        let mut table = String::from("|");
        for col in 1..=cols {
            table.push_str(&format!(" 第 {col} 列 |"));
        }
        table.push_str("\n|");
        table.push_str(&" --- |".repeat(cols));
        table.push_str(&format!("\n|{}", "  |".repeat(cols)).repeat(rows));
        return insert_table(source, at..at, &table, true);
    }
    if command == "table" {
        if let Some(grid) = grid {
            let end = grid.start + grid.raw.len();
            return insert_table(source, end..end, EMPTY, true);
        }
        let template = if selected.is_empty() {
            EMPTY.to_owned()
        } else if let Some(tsv) = cells::from_tsv(selected) {
            tsv
        } else {
            let mut body = String::from("| 项目 | 内容 |\n| --- | --- |");
            for line in selected.lines() {
                let mut escaped = false;
                body.push_str("\n| ");
                for ch in line.chars() {
                    if ch == '|' && !escaped {
                        body.push('\\');
                    }
                    body.push(ch);
                    escaped = ch == '\\' && !escaped;
                }
                body.push_str(" |  |");
            }
            body
        };
        return insert_table(source, selection, &template, true);
    }
    let Some(table) = grid else {
        if command != "paste" || !paste.contains('\t') {
            return None;
        }
        // 代码块内的制表符保持原样，不让纯文本变成展示表格。
        if leaf_at_or_before(&parsed, caret)
            .is_some_and(|leaf| !leaf.prose && leaf.range.contains(&caret))
        {
            return None;
        }
        return insert_table(source, selection, &cells::from_tsv(paste)?, false);
    };
    match command {
        "clearCells" => {
            let ((r, c), (last_r, last_c)) = table.selection()?;
            let (next, at) = cells::clear_cells(OPTS, table.raw, r..=last_r, c..=last_c)?;
            table.replace(next, at)
        }
        "deleteTable" => {
            let mut end = table.start + table.raw.len();
            // 只有表格自占一整段时才吸收段末空行，避免粘连前后文。
            let eol = line_ending(table.raw);
            if source[end..].starts_with(eol) {
                end += eol.len();
                if (table.start == 0 || source[..table.start].ends_with(&eol.repeat(2)))
                    && source[end..].starts_with(eol)
                {
                    end += eol.len();
                }
            }
            Some((table.start..end, String::new(), table.start, table.start))
        }
        "tab" => table.step(Step::Next),
        "backtab" => table.step(Step::Previous),
        "enter" => table.step(Step::Down),
        "sortAsc" | "sortDesc" => table.sort(command == "sortDesc"),
        "paste" | "breakCell" => {
            // 选中多格时允许从表格软件粘贴单列、或用一个值填充矩形。
            // 单格粘贴的换行仍保留在同一格，选中整张表则允许直接替换原文。
            if command == "paste"
                && (paste.contains('\t')
                    || (caret != anchor
                        && selected != table.raw
                        && table.selection().is_some_and(|(a, b)| a != b)))
                && let Some(edit) = table.paste_cells(paste)
            {
                return Some(edit);
            }
            let rope = Rope::from_str(source);
            let leaf = SourceBridge::current(&rope, &parsed).leaf_at(caret)?;
            let sel = Selection::new(rope.byte_to_char(anchor), rope.byte_to_char(caret));
            let content = if command == "breakCell" { "\n" } else { paste };
            let encoded = plan_table_paste(&rope, Some(&leaf), sel, content)?;
            let end = selection.start + encoded.len();
            Some((selection, encoded, end, end))
        }
        _ => table.change(command),
    }
}

const EMPTY: &str = "| 项目 | 内容 | 备注 |\n| --- | --- | --- |\n|  |  |  |";

/// 返回选区两端单元格界定的矩形内纯数字统计。空格、表头和带单位的文本不计入。
pub(super) fn summary(source: &str, caret: usize, anchor: usize) -> Option<String> {
    if caret == anchor || !source.contains('|') {
        return None;
    }
    let parsed = md::parse_with_options(source, OPTS);
    let table = Grid::at(source, &parsed, caret, anchor)?;
    let ((r, c), (last_r, last_c)) = table.selection()?;
    let mut sum = Decimal::ZERO;
    let mut count: u64 = 0;
    for (n, line) in table.raw.lines().skip(2).enumerate() {
        if n + 1 < r || n + 1 > last_r {
            continue;
        }
        for cell in cells::cells(OPTS, line)
            .into_iter()
            .skip(c)
            .take(last_c - c + 1)
        {
            let Ok(value) = Decimal::from_str_exact(&line[cell.content]) else {
                continue;
            };
            let Some(total) = sum.checked_add(value) else {
                return Some("所选数值合计超出范围".to_owned());
            };
            sum = total;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let mean = sum.checked_div(Decimal::from(count))?.round_dp(4);
    Some(format!(
        "{} 个数值　合计 {}　平均 {}",
        count,
        sum.normalize(),
        mean.normalize()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(text: &str, needle: &str, op: &str, paste: &str) -> (String, usize, usize) {
        let at = text.find(needle).unwrap();
        let (range, replacement, caret, anchor) = apply(text, at, at, op, paste).unwrap();
        let mut result = text.to_owned();
        result.replace_range(range, &replacement);
        assert!(result.is_char_boundary(caret));
        assert!(result.is_char_boundary(anchor));
        (result, caret, anchor)
    }

    #[test]
    fn travel_preserves_non_table_text_and_skips_the_separator() {
        let doc = "# 📚\n\n| 项目 | 数量 |\n|---|---|\n| 纸 | 99 |\n\n末段";
        let (next, head, anchor) = edit(doc, "数量", "enter", "");
        assert_eq!(next, doc);
        assert_eq!(&next[anchor..head], "99");
        let (next, head, anchor) = edit(doc, "纸", "backtab", "");
        assert_eq!(&next[anchor..head], "数量");
        let (next, head, anchor) = edit(doc, "99", "tab", "");
        assert!(next.ends_with("| 纸 | 99 |\n|  |  |\n\n末段"));
        assert_eq!(head, anchor);
        assert!(next[head..].starts_with(" |  |"));
    }

    #[test]
    fn short_rows_gain_a_writable_slot() {
        let source = "物品 | 数量 | 备注\n--- | --- | ---\n手帐 | 2";
        let (next, head, _) = edit(source, "2", "tab", "");
        assert_eq!(cells::cell_at(OPTS, &next, head), Some((1, 2)));
        assert_eq!(cells::copy_row(OPTS, &next, 1).unwrap(), "手帐\t2\t");
    }

    #[test]
    fn crlf_row_delete_and_growth_keep_a_single_ending() {
        let doc = "| x |\r\n|---|\r\n| 甲 |\r\n| 乙 |\r\n\r\n尾";
        let (next, _, _) = edit(doc, "乙", "deleteRow", "");
        assert_eq!(next, "| x |\r\n|---|\r\n| 甲 |\r\n\r\n尾");
        let (next, head, _) = edit(&next, "甲", "enter", "");
        assert!(next.ends_with("| 甲 |\r\n|  |\r\n\r\n尾"));
        assert!(next[..head].ends_with("| "));
    }

    #[test]
    fn tsv_extends_both_axes_and_escapes_pipes() {
        let doc = "| a | b |\n|---|---|\n| 保留 | 旧 |";
        let (next, head, _) = edit(doc, "旧", "paste", "甲|乙\t1\r\n丙\t2\r\n");
        assert!(next[head..].starts_with("甲\\|乙"));
        assert_eq!(cells::copy_row(OPTS, &next, 1).unwrap(), "保留\t甲\\|乙\t1");
        assert_eq!(cells::copy_row(OPTS, &next, 2).unwrap(), "\t丙\t2");
        let (text, _, _) = edit(doc, "旧", "paste", "行|内\n换行");
        assert!(text.contains("行\\|内<br>换行旧"));
    }

    #[test]
    fn single_column_paste_respects_vertical_selection_and_adjacent_values() {
        let doc = "| 类别 | 金额 |\n|---|---|\n| 甲 | 11 |\n| 乙 | 22 |";
        let from = doc.find("11").unwrap();
        let to = doc.find("22").unwrap() + 2;
        for (paste, amounts) in [("3.45\r\n6\r\n", "金额\n3.45\n6"), ("0", "金额\n0\n0")] {
            let (range, text, ..) = apply(doc, from, to, "paste", paste).unwrap();
            let mut result = doc.to_owned();
            result.replace_range(range, &text);
            assert_eq!(
                cells::copy_column(OPTS, &result, 0).unwrap(),
                "类别\n甲\n乙"
            );
            assert_eq!(cells::copy_column(OPTS, &result, 1).unwrap(), amounts);
        }
    }

    #[test]
    fn insertion_selects_the_first_header_and_preserves_context() {
        let (next, head, anchor) = edit("早晨傍晚", "傍晚", "table", "");
        assert_eq!(&next[anchor..head], "项目");
        assert!(next.starts_with("早晨\n\n|"));
        assert!(next.ends_with("|\n\n傍晚"));
        let (next, _, _) = edit("", "", "paste", "标签\t数量\n笔\t2");
        assert_eq!(cells::copy_row(OPTS, &next, 1).unwrap(), "笔\t2");
    }

    #[test]
    fn do_not_edit_pipes_in_a_code_fence_or_invalid_selection() {
        let source = "```md\n| 项目 |\n| --- |\n| 假表 |\n```";
        let at = source.find("假表").unwrap();
        assert!(apply(source, at, at, "row", "").is_none());
        assert!(apply(source, at, at, "paste", "a\tb\nx\ty").is_none());
        assert!(apply(source, at + 1, at, "table", "").is_none());
        assert!(apply(source, usize::MAX, 0, "sortAsc", "").is_none());
    }

    #[test]
    fn sorted_rows_keep_identity_and_duplicates_and_put_blanks_last() {
        let source = "| 名称 | 个数 |\n|---|---|\n| 甲 | 10 |\n| 乙 | 2 |\n| 丙 |  |\n| 丁 | 2 |";
        let (next, head, _) = edit(source, "10", "sortAsc", "");
        assert_eq!(
            cells::copy_column(OPTS, &next, 0).unwrap(),
            "名称\n乙\n丁\n甲\n丙"
        );
        assert!(next[head..].starts_with("10"));
        let (next, _, _) = edit(source, "个数", "sortDesc", "");
        assert_eq!(
            cells::copy_column(OPTS, &next, 0).unwrap(),
            "名称\n甲\n乙\n丁\n丙"
        );
    }

    #[test]
    fn summary_counts_zero_but_ignores_blank_and_unselected_columns() {
        let doc = "|甲|乙|\n|---|---|\n|9|0.1|\n|8| |\n|7|0|\n|6|0.2|";
        let a = doc.find("0.1").unwrap();
        let b = doc.find("0.2").unwrap() + 3;
        assert_eq!(
            summary(doc, a, b).as_deref(),
            Some("3 个数值　合计 0.3　平均 0.1")
        );
        assert_eq!(summary(doc, a, b), summary(doc, b, a));
        assert!(summary(doc, a, a).is_none());
    }

    #[test]
    fn column_operations_move_alignments_and_leave_the_last_column() {
        let table = "| A | B |\n|:---|---:|\n| 文 | 字 |";
        let (moved, _, _) = edit(table, "字", "moveColumnLeft", "");
        assert!(moved.contains("|---:|:---|"));
        let (single, head, _) = edit(&moved, "字", "deleteColumn", "");
        assert_eq!(cells::copy_column(OPTS, &single, 0).unwrap(), "A\n文");
        assert!(apply(&single, head, head, "deleteColumn", "").is_none());
        let (again, _, _) = edit(&single, "文", "column", "");
        assert_eq!(cells::copy_row(OPTS, &again, 1).unwrap(), "文\t");
    }
}
