//! 对已解锁、同一对象、同一祖先的业务字段做三方合并。版本和权限由调用方校验。

use std::collections::{BTreeSet, HashMap};

use chrono::DateTime;
use serde_json::{Map, Value};

/// 返回无歧义的合并结果。字段删改、重叠编辑或成本超限时返回 None，交给冲突视图。
pub(crate) fn merge(kind: &str, base: &Value, left: &Value, right: &Value) -> Option<Value> {
    let (base, left, right) = (base.as_object()?, left.as_object()?, right.as_object()?);
    let keys: BTreeSet<_> = base.keys().chain(left.keys()).chain(right.keys()).collect();
    let mut merged = Map::new();

    for key in keys {
        // get 保留“缺少字段”和“显式 null”的区别，尤其是表格中的空值。
        let (old, a, b) = (base.get(key), left.get(key), right.get(key));
        let value = if a == b || b == old {
            a.cloned()
        } else if a == old {
            b.cloned()
        } else {
            let (a, b) = (a?, b?);
            Some(match (kind, key.as_str()) {
                ("note", "body") => {
                    let text = merge_lines(old?.as_str()?, a.as_str()?, b.as_str()?)?;
                    Value::String(text)
                }
                // updatedAt 为所有记录共用的系统时间，不能影响独立业务字段的合并。
                (_, "updatedAt") => latest(a, b)?.clone(),
                _ => return None,
            })
        };
        if let Some(value) = value {
            merged.insert(key.clone(), value);
        }
    }

    Some(Value::Object(merged))
}

fn latest<'a>(a: &'a Value, b: &'a Value) -> Option<&'a Value> {
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return Some(if x >= y { a } else { b });
    }
    let (x, y) = (a.as_str()?, b.as_str()?);
    let tx = DateTime::parse_from_rfc3339(x).ok()?;
    let ty = DateTime::parse_from_rfc3339(y).ok()?;
    // 同一时刻的不同格式也要使两端选出相同的原始字符串。
    Some(if (tx, x) >= (ty, y) { a } else { b })
}

const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINES: usize = 4096;
const MAX_CELLS: usize = 2_000_000;

#[derive(PartialEq, Eq)]
struct Edit<'a> {
    start: usize,
    end: usize,
    lines: &'a [&'a str],
}

fn split(text: &str) -> Option<Vec<&str>> {
    if text.len() > MAX_TEXT_BYTES {
        return None;
    }
    let lines: Vec<_> = text.split_inclusive('\n').take(MAX_LINES + 1).collect();
    (lines.len() <= MAX_LINES).then_some(lines)
}

fn merge_lines(base: &str, left: &str, right: &str) -> Option<String> {
    let (base, left, right) = (split(base)?, split(left)?, split(right)?);
    let mut changes = edits(&base, &left)?;
    changes.extend(edits(&base, &right)?);
    changes.sort_by_key(|edit| (edit.start, edit.end));
    changes.dedup();

    let mut out = String::new();
    let mut cursor = 0;
    let mut insertion = None;
    for edit in changes {
        if edit.start < cursor {
            return None;
        }
        if edit.start == edit.end {
            if insertion == Some(edit.start) {
                // 两端在同一位置插入不同内容，不能随意决定先后。
                return None;
            }
            insertion = Some(edit.start);
        }
        append(&mut out, &base[cursor..edit.start])?;
        append(&mut out, edit.lines)?;
        cursor = edit.end;
    }
    append(&mut out, &base[cursor..])?;
    Some(out)
}

fn append(out: &mut String, lines: &[&str]) -> Option<()> {
    if !lines.is_empty() && !out.is_empty() && !out.ends_with('\n') {
        // 一侧去掉了末尾换行，另一侧新增行。拼接会悄悄把两行粘在一起。
        return None;
    }
    for line in lines {
        out.push_str(line);
    }
    Some(())
}

/// 提取相对共同祖先的变动区间。同一行只比较一次原文，矩阵按整数行号计算。
fn edits<'a>(base: &[&str], other: &'a [&'a str]) -> Option<Vec<Edit<'a>>> {
    let width = other.len() + 1;
    let cells = (base.len() + 1).checked_mul(width)?;
    if cells > MAX_CELLS {
        return None;
    }

    let mut ids = HashMap::new();
    let tokens: Vec<_> = base
        .iter()
        .chain(other)
        .map(|line| {
            let next = ids.len();
            *ids.entry(*line).or_insert(next)
        })
        .collect();
    let (a, b) = tokens.split_at(base.len());

    // 最长公共子序列的后缀长度。MAX_LINES 在 u16 范围内，单张矩阵上限约 4 MB。
    let mut table = vec![0u16; cells];
    let at = |i: usize, j: usize| i * width + j;
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[at(i, j)] = if a[i] == b[j] {
                table[at(i + 1, j + 1)] + 1
            } else {
                table[at(i + 1, j)].max(table[at(i, j + 1)])
            };
        }
    }

    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while table[at(i, j)] > 0 {
        let remaining = table[at(i, j)];
        let (mut x, mut y) = (i, j);
        while a[x] != b[y] {
            if table[at(x, y + 1)] == remaining {
                y += 1;
            } else {
                x += 1;
            }
        }
        // 若跳过任一锚点仍可得到同长度的匹配，重复行可能对应不同位置。
        if table[at(x + 1, j)] == remaining || table[at(i, y + 1)] == remaining {
            return None;
        }
        if i != x || j != y {
            changes.push(Edit {
                start: i,
                end: x,
                lines: &other[j..y],
            });
        }
        (i, j) = (x + 1, y + 1);
    }
    if i != a.len() || j != b.len() {
        changes.push(Edit {
            start: i,
            end: a.len(),
            lines: &other[j..],
        });
    }
    Some(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn disjoint_changes_preserve_exact_markdown_and_choose_latest_instant() {
        let base = json!({"body":"开头\r\n\r\n末行","tags":[]});
        let a = json!({"body":"🍃\r\n\r\n末行","tags":["旅行"],"updatedAt":"2026-12-24T09:00:00+08:00"});
        let b = json!({"body":"开头\r\n\r\n末行  ","tags":[],"updatedAt":"2026-12-24T02:00:00Z"});
        let expected =
            json!({"body":"🍃\r\n\r\n末行  ","tags":["旅行"],"updatedAt":"2026-12-24T02:00:00Z"});
        assert_eq!(merge("note", &base, &a, &b), Some(expected.clone()));
        assert_eq!(merge("note", &base, &b, &a), Some(expected));
    }

    #[test]
    fn every_record_kind_uses_the_newer_timestamp_for_independent_edits() {
        let base = json!({"a":0,"b":0,"updatedAt":"2026-12-24T00:00:00Z"});
        let left = json!({"a":1,"b":0,"updatedAt":"2026-12-24T01:00:00.100Z"});
        let right = json!({"a":0,"b":1,"updatedAt":"2026-12-24T01:00:00Z"});
        let expected = json!({"a":1,"b":1,"updatedAt":"2026-12-24T01:00:00.100Z"});
        for kind in ["note", "table", "row", "archive", "asset"] {
            assert_eq!(merge(kind, &base, &left, &right), Some(expected.clone()));
            assert_eq!(merge(kind, &base, &right, &left), Some(expected.clone()));
        }
        let changed = json!({"a":0,"b":1,"updatedAt":"not a timestamp"});
        assert_eq!(merge("row", &base, &left, &changed), None);
    }

    #[test]
    fn preserves_distinct_null_absent_and_money_values() {
        let base = json!({"amount":"1.00","memo":"x","category":"餐饮"});
        let a = json!({"amount":"0.00","category":"餐饮"});
        let b = json!({"amount":"1.00","memo":"x","category":null});
        assert_eq!(
            merge("row", &base, &a, &b),
            Some(json!({"amount":"0.00","category":null}))
        );
        let changed = json!({"amount":"1.01","memo":"x","category":"餐饮"});
        assert_eq!(merge("row", &base, &a, &changed), None);
        let delete_edit = json!({"amount":"1.00","memo":null,"category":"餐饮"});
        assert_eq!(merge("row", &base, &a, &delete_edit), None);
    }

    #[test]
    fn identical_changes_coalesce_but_ambiguous_edits_remain_conflicts() {
        assert_eq!(
            merge_lines("a\nb\nc\n", "a\nx\nb\nc\n", "a\nx\nb\nz\n"),
            Some("a\nx\nb\nz\n".into())
        );
        assert_eq!(merge_lines("a\nb\n", "a\nx\n", "a\ny\n"), None);
        assert_eq!(merge_lines("a\nb\n", "a\n", "a\ny\n"), None);
        assert_eq!(merge_lines("a\n", "a\nx\n", "a\ny\n"), None);
        assert_eq!(merge_lines("a\n", "a", "a\ny\n"), None);
        assert_eq!(merge_lines("a\na\nb\n", "a\nb\n", "a\na\nc\n"), None);
        assert_eq!(merge_lines("", "a", "b"), None);
    }

    #[test]
    fn bounded_diff_does_not_discard_large_one_sided_changes() {
        let text = "行\n".repeat(MAX_LINES + 1);
        let a = json!({"body":text});
        let base = json!({"body":"初始"});
        assert_eq!(merge("note", &base, &a, &base), Some(a.clone()));
        assert_eq!(merge("note", &base, &a, &json!({"body":"新内容"})), None);
        let long = "行\n".repeat(1500);
        assert_eq!(merge_lines(&long, &long, &long), None);
    }
}
