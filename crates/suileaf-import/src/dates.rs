//! 日记归属使用来源日历日。创建和修改时刻只作元数据，不参与日期推断。
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde_json::Value;
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

fn number(s: &str, min: usize, max: usize) -> Option<u32> {
    let s = s.trim();
    ((min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn year(s: &str) -> Option<i32> {
    number(s.trim().trim_end_matches('年'), 4, 4).map(|v| v as i32)
}

fn folder_date(parent: &[impl AsRef<str>]) -> (Option<i32>, Option<u32>) {
    let mut dirs = parent.iter().rev().map(AsRef::as_ref);
    let Some(name) = dirs.next() else {
        return (None, None);
    };
    let name = name.trim();
    if let Some(y) = year(name) {
        return (Some(y), None);
    }
    let last = name.strip_suffix('月').unwrap_or(name);
    if let Some((y, m)) = last.split_once(['年', '-', '.', '/']) {
        if let (Some(y), Some(m)) = (year(y), number(m, 1, 2)) {
            return (Some(y), Some(m));
        }
    } else if let Some(m) = number(last, 1, 2) {
        let y = dirs.next().and_then(year);
        if y.is_some() || name.ends_with('月') {
            return (y, Some(m));
        }
    }
    (None, None)
}

#[derive(Default)]
struct Hints {
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
}

fn agree<T: Eq>(slot: &mut Option<T>, value: T) -> Result<(), ()> {
    if slot.as_ref().is_some_and(|prior| prior != &value) {
        return Err(());
    }
    *slot = Some(value);
    Ok(())
}

impl Hints {
    fn full(&mut self, date: NaiveDate) -> Result<(), ()> {
        agree(&mut self.year, date.year())?;
        agree(&mut self.month, date.month())?;
        agree(&mut self.day, date.day())
    }

    fn title(&mut self, raw: &str) -> Result<(), ()> {
        let title = raw.trim();
        if number(title, 8, 8).is_some() {
            return self.full(NaiveDate::parse_from_str(title, "%Y%m%d").map_err(|_| ())?);
        }
        let text = title.strip_suffix(['日', '号']).unwrap_or(title);
        if let Some((y, rest)) = text.split_once(['年', '-', '.', '/'])
            && let Some(y) = number(y, 4, 4)
            && let Some((m, d)) = rest.split_once(['月', '-', '.', '/'])
            && let (Some(m), Some(d)) = (number(m, 1, 2), number(d, 1, 2))
        {
            agree(&mut self.year, y as i32)?;
            agree(&mut self.month, m)?;
            return agree(&mut self.day, d);
        }
        if let Some((m, d)) = text.split_once(['月', '-', '.', '/'])
            && let (Some(m), Some(d)) = (number(m, 1, 2), number(d, 1, 2))
            && (self.year.is_some() || text.contains('月'))
        {
            agree(&mut self.month, m)?;
            return agree(&mut self.day, d);
        }
        // 在年份下的纯数字子项通常是月份，只有年月已知时才当作日标题。
        if (self.month.is_some() || text != title)
            && let Some(day) = number(text, 1, 2)
        {
            agree(&mut self.day, day)?;
        }
        Ok(())
    }
}

/// 只按标题和可见的父级标题推断展示顺序。日期有冲突或不完整时不猜测。
pub fn calendar_title(title: &str, parents: &[&str]) -> Option<NaiveDate> {
    infer(title, &Value::Null, parents).ok().flatten()
}

fn infer(title: &str, attrs: &Value, parent: &[impl AsRef<str>]) -> Result<Option<NaiveDate>, ()> {
    let (year, month) = folder_date(parent);
    let mut hints = Hints {
        year,
        month,
        day: None,
    };
    if let Some(props) = attrs.as_object() {
        for (key, value) in props {
            if let Some(day) = key.strip_prefix("custom-dailynote-") {
                if number(day, 8, 8).is_none() || value.as_str() != Some(day) {
                    return Err(());
                }
                hints.full(NaiveDate::parse_from_str(day, "%Y%m%d").map_err(|_| ())?)?;
            }
        }
    }
    hints.title(title)?;
    let Some(day) = hints.day else {
        return Ok(None);
    };
    let year = hints.year.filter(|y| *y > 0).ok_or(())?;
    let date = NaiveDate::from_ymd_opt(year, hints.month.ok_or(())?, day).ok_or(())?;
    Ok(Some(date))
}

// 来源时间戳不带时区。夏令时切换时若无法唯一确定本地时刻，保留原始属性即可。
fn timestamp(raw: &str) -> Option<String> {
    if raw.len() != 14 || !raw.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let time = NaiveDateTime::parse_from_str(raw, "%Y%m%d%H%M%S").ok()?;
    Local
        .from_local_datetime(&time)
        .single()
        .map(|t| t.to_rfc3339())
}

fn metadata(data: &mut Value, attrs: &Value, source_id: &str) {
    if let Some(created) = attrs["created"]
        .as_str()
        .and_then(timestamp)
        .or_else(|| timestamp(source_id.split('-').next()?))
    {
        data["createdAt"] = created.into();
    }
    if let Some(updated) = attrs["updated"].as_str().and_then(timestamp) {
        data["updatedAt"] = updated.into();
    }
    super::icons::apply(data, &attrs["icon"]);
    if attrs["bookmark"]
        .as_str()
        .is_some_and(|v| !v.trim().is_empty())
    {
        data["favorite"] = true.into();
    }
    if let Some(raw) = attrs["tags"].as_str() {
        let mut seen = BTreeSet::new();
        let tags = raw
            .split([',', '，'])
            .map(str::trim)
            .map(|s| s.trim_matches('#').trim())
            .filter(|tag| !tag.is_empty() && seen.insert(*tag))
            .map(Value::from)
            .collect();
        data["tags"] = Value::Array(tags);
    }
}

/// 提取属性，若归属日期有冲突或非法，省略 date 并返回 true 供上层生成核对提示。
pub(super) fn apply(data: &mut Value, attrs: &Value, source_id: &str, parent: &[String]) -> bool {
    if let Some(map) = data.as_object_mut() {
        map.remove("date");
    } else {
        return true;
    }
    metadata(data, attrs, source_id);
    match infer(data["title"].as_str().unwrap_or_default(), attrs, parent) {
        Ok(Some(day)) => data["date"] = day.to_string().into(),
        Ok(None) => {}
        Err(()) => return true,
    }
    false
}
