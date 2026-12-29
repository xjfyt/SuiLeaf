use super::*;
use serde_json::json;

fn classify(title: &str, path: &[&str], attrs: Value) -> (Value, bool) {
    let mut note = json!({"title":title,"id":"stable","body":"正文"});
    let parents: Vec<_> = path.iter().map(|part| part.to_string()).collect();
    let review = apply(&mut note, &attrs, "", &parents);
    (note, review)
}

#[test]
fn date_from_folder_and_full_title_agree() {
    for (title, parent) in [
        ("  2月29日   ", vec!["日志", "2024", "2月"]),
        ("02月29号", vec!["2024年"]),
        ("29日", vec!["2024-02"]),
        ("29", vec!["2024", "02"]),
        ("02-29", vec!["2024"]),
        ("2024-02-29", vec![]),
        ("2024年2月29日", vec![]),
        ("20240229", vec![]),
        ("2024.2.29", vec![]),
    ] {
        let (data, review) = classify(title, &parent, Value::Null);
        assert!(!review);
        assert_eq!(data["date"], "2024-02-29");
        assert_eq!(data["id"], "stable");
        assert_eq!(data["title"], title);
    }
}

#[test]
fn bad_or_divergent_signals_do_not_replace_original_data() {
    let daily = json!({"custom-dailynote-20240229":"20240229"});
    for (title, dirs, attrs) in [
        ("2月29日", vec!["2023", "02"], Value::Null),
        ("2月29日", vec!["2024", "01"], Value::Null),
        ("2月29日", vec![], Value::Null),
        ("2024-00-10", vec![], Value::Null),
        ("2024-02-29", vec!["2025"], Value::Null),
        ("2月28日", vec!["2024年", "2月"], daily.clone()),
        (
            "正文",
            vec![],
            json!({"custom-dailynote-20230229":"20230229"}),
        ),
        (
            "正文",
            vec![],
            json!({"custom-dailynote-20240229":"20240228"}),
        ),
        (
            "正文",
            vec![],
            json!({"custom-dailynote-20240229":"20240229","custom-dailynote-20240228":"20240228"}),
        ),
    ] {
        let (data, review) = classify(title, &dirs, attrs);
        assert!(review);
        assert!(data.get("date").is_none());
        assert_eq!(data["body"], "正文");
    }
    let (data, review) = classify("没有日标题的日记", &[], daily);
    assert!(!review);
    assert_eq!(data["date"], "2024-02-29");
}

#[test]
fn monthly_and_undated_notes_remain_undated() {
    for (title, dirs) in [
        ("12月", vec!["生活", "2024"]),
        ("12", vec!["2024"]),
        ("2024", vec!["日记"]),
        ("2024-12", vec!["表格"]),
        ("按月统计", vec!["2024", "12月"]),
    ] {
        let (data, review) = classify(title, &dirs, Value::Null);
        assert!(!review);
        assert!(data.get("date").is_none());
        assert!(data.get("createdAt").is_none());
    }
}

#[test]
fn metadata_preserves_tag_order_without_turning_timestamps_into_days() {
    let attrs = json!({"tags":" #日常#, 旅行/交通,日常，，#  #, Rust ","bookmark":"收藏","icon":" 1f4da ","updated":"20241213111112"});
    let mut data = json!({"title":"普通笔记"});
    assert!(!apply(&mut data, &attrs, "20241212111112-example", &[]));
    assert_eq!(data["tags"], json!(["日常", "旅行/交通", "Rust"]));
    assert_eq!(data["favorite"], true);
    assert_eq!(data["icon"], "📚");
    assert_eq!(data["sourceIcon"], " 1f4da ");
    assert!(
        data["createdAt"]
            .as_str()
            .is_some_and(|t| t.starts_with("2024-12-12T11:11:12"))
    );
    assert!(
        data["updatedAt"]
            .as_str()
            .is_some_and(|t| t.starts_with("2024-12-13T11:11:12"))
    );
    assert!(data.get("date").is_none());
}
