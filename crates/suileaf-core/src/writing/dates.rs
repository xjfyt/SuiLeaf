//! 日记链接中的日期以宿主提供的本地日期为准，各端不另读时钟。

use chrono::{Datelike, NaiveDate, TimeDelta};

/// 仅识别完整的日期表达式。无年份时取当年，每周从周一开始。
/// 不是日期或超出日记支持范围时返回 None，仍可按普通标题搜索。
pub(super) fn parse(query: &str, today: NaiveDate) -> Option<NaiveDate> {
    let query = query.trim();
    let offset = match query {
        "前天" => -2,
        "昨天" => -1,
        "今天" => 0,
        "明天" => 1,
        "后天" => 2,
        _ if query.contains('月') => {
            return month_day(query, today.year());
        }
        _ if query.len() == 10 && query.is_ascii() => {
            let date = NaiveDate::parse_from_str(query, "%Y-%m-%d").ok()?;
            return (date.to_string() == query).then_some(date);
        }
        _ => weekday_offset(query, today)?,
    };
    let date = today.checked_add_signed(TimeDelta::days(offset))?;
    (0..=9999).contains(&date.year()).then_some(date)
}

fn weekday_offset(query: &str, today: NaiveDate) -> Option<i64> {
    let mut chars = query.chars();
    let (start, rest) = match chars.next()? {
        '上' => (-7, chars.as_str()),
        '下' => (7, chars.as_str()),
        '本' | '这' => (0, chars.as_str()),
        _ => (0, query),
    };
    let target = match rest
        .strip_prefix('周')
        .or_else(|| rest.strip_prefix("星期"))?
    {
        "一" => 0,
        "二" => 1,
        "三" => 2,
        "四" => 3,
        "五" => 4,
        "六" => 5,
        "日" | "天" => 6,
        _ => return None,
    };
    Some(start + target - i64::from(today.weekday().num_days_from_monday()))
}

fn month_day(query: &str, year: i32) -> Option<NaiveDate> {
    let (month, day) = query.strip_suffix(['日', '号'])?.split_once('月')?;
    if !(0..=9999).contains(&year)
        || [month, day]
            .iter()
            .any(|s| s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month.parse().ok()?, day.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_dates_use_the_supplied_calendar_week_across_years() {
        let today = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        for (query, expected) in [
            ("前天", "2024-12-30"),
            ("昨天", "2024-12-31"),
            ("今天", "2025-01-01"),
            ("明天", "2025-01-02"),
            ("后天", "2025-01-03"),
            ("上周五", "2024-12-27"),
            ("本周三", "2025-01-01"),
            ("这周一", "2024-12-30"),
            ("下周日", "2025-01-12"),
            ("星期天", "2025-01-05"),
            (" 9月25日 ", "2025-09-25"),
            ("02月03号", "2025-02-03"),
            ("2024-02-29", "2024-02-29"),
        ] {
            assert_eq!(
                parse(query, today).unwrap().to_string(),
                expected,
                "{query}"
            );
        }
        let leap_day = NaiveDate::from_ymd_opt(2024, 2, 29).unwrap();
        assert_eq!(parse("2月29日", leap_day), Some(leap_day));
    }

    #[test]
    fn invalid_or_partial_dates_remain_title_queries() {
        let today = NaiveDate::from_ymd_opt(2025, 3, 2).unwrap();
        for query in [
            "",
            "上周",
            "下周末",
            "昨天的日记",
            "周一计划",
            "周八",
            "2月29日",
            "13月1日",
            "+1月2日",
            "9月25",
            "2025-02-29",
            "2024-2-9",
            "2024-12-21 标题",
        ] {
            assert_eq!(parse(query, today), None, "{query}");
        }
        assert_eq!(
            parse("明天", NaiveDate::from_ymd_opt(9999, 12, 31).unwrap()),
            None
        );
    }
}
