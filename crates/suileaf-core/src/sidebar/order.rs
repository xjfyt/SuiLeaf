//! 目录只比较可见的同级文档。排序序号随快照生成，不参与存储、同步或最近列表。
use super::readable;
use chrono::{DateTime, NaiveDate};
use serde_json::Value;
use std::{cmp::Ordering, collections::HashMap};

fn field<'a>(note: &'a Value, key: &str) -> &'a str {
    note[key].as_str().unwrap_or_default()
}

// 按十进制数字段比较，兼容未补零的年、月和编号。超长数字也无需转换为整数。
pub(super) fn natural(left: &str, right: &str) -> Ordering {
    let (mut a, mut b) = (left.as_bytes(), right.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (u, v) = (digits(a), digits(b));
            let trim = |s: &[u8]| s.iter().take_while(|&&c| c == b'0').count();
            let l = &a[trim(&a[..u])..u];
            let r = &b[trim(&b[..v])..v];
            let cmp = l.len().cmp(&r.len()).then_with(|| l.cmp(r));
            if cmp != Ordering::Equal {
                return cmp;
            }
            (a, b) = (&a[u..], &b[v..]);
        } else {
            let cmp = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
            if cmp != Ordering::Equal {
                return cmp;
            }
            (a, b) = (&a[1..], &b[1..]);
        }
    }
    a.len().cmp(&b.len()).then_with(|| left.cmp(right))
}

fn calendar_day(note: &Value, pages: &HashMap<&str, &Value>) -> Option<NaiveDate> {
    if let Some(date) = note["date"].as_str().filter(|s| !s.is_empty()) {
        return crate::records::day(date).ok();
    }
    // 手工建的子文档可能只有“4月3日”这样的标题。只沿已校验的两级父链读取。
    let parent = pages
        .get(field(note, "parentId"))
        .copied()
        .unwrap_or(&Value::Null);
    let year = pages
        .get(field(parent, "parentId"))
        .copied()
        .unwrap_or(&Value::Null);
    suileaf_import::calendar_title(
        field(note, "title"),
        &[field(year, "title"), field(parent, "title")],
    )
}

pub(super) fn annotate(notes: &mut [Value]) {
    for note in notes.iter_mut() {
        if let Some(fields) = note.as_object_mut() {
            fields.remove("treeOrder");
        }
    }
    let visible = notes
        .iter()
        .enumerate()
        .filter(|(_, note)| readable(note) && note["kind"] == "note");
    let pages = visible
        .clone()
        .filter_map(|(_, n)| Some((n["id"].as_str()?, n)))
        .collect();
    let mut order = visible
        .map(|(index, note)| {
            let title = field(note, "title").trim();
            let day = calendar_day(note, &pages);
            let created =
                day.and_then(|_| DateTime::parse_from_rfc3339(field(note, "createdAt")).ok());
            (
                index,
                (day.is_none(), day, created, title.is_empty()),
                title,
                field(note, "id"),
            )
        })
        .collect::<Vec<_>>();
    // 有日期的笔记按日升序。同日多篇按创建时刻区分，补写旧日记不改变其他日期的位置。
    order.sort_unstable_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| natural(a.2, b.2))
            .then_with(|| a.3.cmp(b.3))
    });
    let indices: Vec<_> = order.into_iter().map(|item| item.0).collect();
    for (rank, index) in indices.into_iter().enumerate() {
        notes[index]["treeOrder"] = rank.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_kinds_of_diaries_keep_numeric_and_calendar_order_after_an_edit() {
        let mut notes = vec![
            json!({"id":"late","parentId":"feb","date":"2032-02-02","title":"A","createdAt":"2032-02-02T02:00:00Z"}),
            json!({"id":"first","parentId":"feb","title":"2月1日"}),
            json!({"id":"feb","parentId":"old","title":"2月"}),
            json!({"id":"oct","parentId":"old","title":"10月"}),
            json!({"id":"new","title":"2033年"}),
            json!({"id":"old","title":"2032"}),
            json!({"id":"early","parentId":"feb","title":"Z","date":"2032-02-02","createdAt":"2032-02-02T09:20:00+08:00"}),
            json!({"id":"leap","parentId":"feb","title":"29日"}),
            json!({"id":"private","title":"0","locked":true,"treeOrder":0}),
            json!({"id":"conflict","conflict":true}),
            json!({"id":"gone","deleted":true}),
        ];
        for n in &mut notes {
            n["kind"] = json!("note");
        }
        for _ in 0..2 {
            annotate(&mut notes);
            let rank = |id| notes.iter().find(|n| n["id"] == id).unwrap()["treeOrder"].as_u64();
            assert!(rank("old") < rank("new"));
            assert!(rank("feb") < rank("oct"));
            assert!(
                rank("first") < rank("early")
                    && rank("early") < rank("late")
                    && rank("late") < rank("leap")
            );
            for id in ["private", "gone", "conflict"] {
                assert_eq!(rank(id), None);
            }
            notes[0]["updatedAt"] = json!("2040-01-01T00:00:00Z");
            notes.reverse();
        }
        assert_eq!(notes[0]["id"], "late");
    }

    #[test]
    fn ordinary_numbers_are_not_sorted_lexicographically_or_parsed_as_integers() {
        let mut titles = [
            "项目10",
            "项目2",
            "项目000",
            "项目0002",
            "项目",
            "项目999999999999999999999999999",
        ];
        titles.sort_by(|a, b| natural(a, b));
        assert_eq!(
            titles,
            [
                "项目",
                "项目000",
                "项目0002",
                "项目2",
                "项目10",
                "项目999999999999999999999999999"
            ]
        );
    }
}
