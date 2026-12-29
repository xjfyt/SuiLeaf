//! 笔记列表只保留导航需要的元数据和短摘，整篇正文由编辑器按 ID 重新读取。

use super::*;
use chrono::{DateTime, Datelike, Local};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Entry {
    pub id: String,
    pub title: String,
    pub sort_title: Option<String>,
    pub date: Option<NaiveDate>,
    pub date_as_title: bool,
    pub summary: String,
    pub favorite: bool,
    pub rev: String,
    pub locked: bool,
    pub path: String,
    pub updated: Option<DateTime<Local>>,
    pub tags: String,
}

fn single_line(value: &str, max: usize) -> String {
    let mut text = String::new();
    let mut spaces = false;
    for (index, part) in value.trim().graphemes(true).enumerate() {
        if index >= max {
            text.push('…');
            break;
        }
        if part.chars().all(|ch| ch.is_control() || ch.is_whitespace()) {
            spaces = true;
        } else {
            if spaces && !text.is_empty() {
                text.push(' ');
            }
            text.push_str(part);
            spaces = false;
        }
    }
    text
}

/// 列表仅解析开头一小段。保留链接标签与代码正文，避免把完整语法和附件定位符挤进预览。
fn preview(value: &str) -> String {
    let source = &value[..value.floor_char_boundary(value.len().min(2048))];
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut text = String::new();
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableCell
                | TagEnd::CodeBlock,
            ) => text.push(' '),
            Event::TaskListMarker(checked) => text.push_str(if checked { "✓ " } else { "□ " }),
            _ => {}
        }
        if text.len() >= 768 {
            break;
        }
    }
    single_line(&text, 140)
}

/// 仅在首个区块确为标题且完整落在预览范围时，把它从短摘提到日期卡片的标题栏。
fn leading_heading(value: &str) -> Option<(String, &str)> {
    let source = &value[..value.floor_char_boundary(value.len().min(2048))];
    let (Event::Start(Tag::Heading { .. }), span) =
        Parser::new(source).into_offset_iter().next()?
    else {
        return None;
    };
    if span.end == source.len() && source.len() < value.len() {
        return None;
    }
    let title = preview(&source[span.clone()]);
    (!title.is_empty()).then(|| (title, &value[span.end..]))
}

impl Entry {
    #[cfg(test)]
    fn read(row: &Value, show_locked: bool) -> Option<Self> {
        Self::for_search(row, show_locked, "")
    }

    pub(super) fn for_search(row: &Value, show_locked: bool, query: &str) -> Option<Self> {
        if row["kind"] != "note" || row["deleted"] == true || row["conflict"] == true {
            return None;
        }
        let id = row["id"].as_str()?.to_owned();
        let rev = row["rev"].as_str()?.to_owned();
        // 即使上游附带过期字段，也不可沿用上锁前的日期、标题、路径、标签或收藏标记。
        if row["locked"] == true {
            if !show_locked {
                return None;
            }
            return Some(Self {
                title: "已上锁的笔记".to_owned(),
                id,
                rev,
                locked: true,
                ..Self::default()
            });
        }
        let field = |k: &str| row[k].as_str().unwrap_or_default();
        let date = NaiveDate::parse_from_str(field("date"), "%Y-%m-%d").ok();
        let path = field("path")
            .split('/')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        // 默认日期标题下的首个 Markdown 标题可帮助区分同日多篇日记，保持原始排序。
        let name = field("title").trim();
        let icon = single_line(field("icon"), 4);
        let titled = |title: String| {
            if icon.is_empty() {
                title
            } else {
                format!("{icon}  {title}")
            }
        };
        let mut body = field("body");
        let mut sort_title = None;
        let mut date_as_title = false;
        let title = match date {
            Some(day) if name.is_empty() || name == field("date") => {
                sort_title = Some(titled(if name.is_empty() {
                    format!("{} 月 {} 日", day.month(), day.day())
                } else {
                    name.to_owned()
                }));
                let date_label = format!("{} 年 {} 月 {} 日", day.year(), day.month(), day.day());
                if let Some((heading, tail)) = leading_heading(body)
                    && heading != name
                    && heading != date_label
                {
                    body = tail;
                    heading
                } else {
                    date_as_title = true;
                    date_label
                }
            }
            _ if name.is_empty() => "无标题笔记".to_owned(),
            _ => single_line(name, 100),
        };
        let title = titled(title);
        // 优先显示命中附近的短摘，避免长笔记始终只有第一段。
        let hit = if query.is_empty() {
            None
        } else {
            body.find(query)
        };
        let summary = match hit.and_then(|n| body[..n].grapheme_indices(true).rev().nth(9)) {
            Some((start, _)) if start > 0 => format!("…{}", single_line(&body[start..], 140)),
            _ if hit.is_some() => single_line(body, 140),
            _ => preview(body),
        };
        let tags = row["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .take(4)
            .map(|s| format!("#{}", single_line(s, 16)))
            .collect::<Vec<_>>()
            .join("  ");
        Some(Self {
            id,
            rev,
            title,
            sort_title,
            date,
            date_as_title,
            path,
            summary,
            tags,
            locked: false,
            favorite: row["favorite"] == true,
            updated: ["updatedAt", "createdAt"].iter().find_map(|key| {
                DateTime::parse_from_rfc3339(field(key))
                    .ok()
                    .map(|time| time.with_timezone(&Local))
            }),
        })
    }

    pub(super) fn stamp(&self) -> String {
        if let Some(day) = self.date {
            // 卡片左侧已显示月日，右下角补充年份与星期。
            let weekdays = ["一", "二", "三", "四", "五", "六", "日"];
            let weekday = weekdays[day.weekday().num_days_from_monday() as usize];
            return if self.date_as_title {
                format!("星期{weekday}")
            } else {
                format!("{} 年  ·  星期{weekday}", day.year())
            };
        }
        if let Some(time) = self.updated {
            return time.format("%Y.%m.%d").to_string();
        }
        String::new()
    }

    pub(super) fn sort_key(&self) -> &str {
        self.sort_title.as_deref().unwrap_or(&self.title)
    }

    /// 重新核对列表修订，防止后台同步刚刚改写或加锁的笔记被旧列表覆盖。
    pub(super) fn toggle_request(&self, mut record: Value) -> Result<Value> {
        if self.locked
            || record["locked"] == true
            || record["deleted"] == true
            || record["conflict"] == true
            || record["id"] != self.id
            || record["kind"] != "note"
            || record["rev"] != self.rev
        {
            bail!("笔记状态已变化，请刷新列表后重试。");
        }
        let data = record.as_object_mut().context("笔记数据不完整")?;
        for key in [
            "id", "rev", "kind", "locked", "deleted", "conflict", "choices",
        ] {
            data.remove(key);
        }
        data.insert("favorite".into(), json!(!self.favorite));
        Ok(json!({"op":"save","id":self.id,"rev":self.rev,"kind":"note","data":data}))
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) enum Scope {
    #[default]
    All,
    Favorite,
    Journal,
    Locked,
    Folder(String),
}

impl Scope {
    pub(super) fn matches(&self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Favorite => entry.favorite,
            Self::Journal => entry.date.is_some(),
            Self::Locked => entry.locked,
            Self::Folder(folder) => {
                !entry.locked
                    && (entry.path == *folder
                        || entry
                            .path
                            .strip_prefix(folder.as_str())
                            .is_some_and(|tail| tail.starts_with('/')))
            }
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::All => "全部笔记",
            Self::Favorite => "我的收藏",
            Self::Journal => "日记",
            Self::Locked => "已上锁",
            Self::Folder(folder) => folder
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("未归档"),
        }
    }
}

#[derive(Default)]
pub(super) struct Folder {
    pub path: String,
    pub depth: usize,
    pub count: usize,
    pub branch: bool,
}

#[derive(Default)]
pub(super) struct Tree {
    pub folders: Vec<Folder>,
    pub visible: Vec<usize>,
    pub expanded: HashSet<String>,
}

impl Tree {
    pub(super) fn build(&mut self, list: &[Entry]) {
        let mut groups = BTreeMap::<String, Folder>::new();
        for entry in list.iter().filter(|entry| !entry.locked) {
            // 限制外来路径的分层展开量。更深的路径仍可在最后一级内浏览。
            let mut prefix = String::new();
            let mut parts = entry.path.splitn(32, '/').peekable();
            while let Some(part) = parts.next() {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(part);
                let folder = groups.entry(prefix.clone()).or_default();
                folder.count += 1;
                folder.branch |= parts.peek().is_some();
            }
        }
        self.folders = groups
            .into_iter()
            .map(|(path, mut node)| {
                node.depth = path.matches('/').count().min(31);
                node.path = path;
                node
            })
            .collect();
        // 对路径片段排序，保证“收支/本月”紧随“收支”，不被“收支-其他”拆开。
        self.folders
            .sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
        self.reveal();
    }

    pub(super) fn reveal(&mut self) {
        self.visible.clear();
        let mut limit = usize::MAX;
        for (index, folder) in self.folders.iter().enumerate() {
            if folder.depth > limit {
                continue;
            }
            self.visible.push(index);
            limit = if folder.branch && !self.expanded.contains(&folder.path) {
                folder.depth
            } else {
                usize::MAX
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, path: &str) -> Value {
        json!({"kind":"note","id":id,"rev":"r1","date":"2024-02-29","path":path,
        "title":"标题","body":"多字节 \n  日记","favorite":true,"tags":["标签"],"extra":{"a":3}})
    }

    #[test]
    fn never_project_locked_metadata_into_browsers() {
        let mut value = record("n1", "旧目录");
        value["locked"] = json!(true);
        assert!(Entry::read(&value, false).is_none());
        let hidden = Entry::read(&value, true).unwrap();
        assert_eq!(hidden.title, "已上锁的笔记");
        assert!(hidden.summary.is_empty() && hidden.path.is_empty() && hidden.tags.is_empty());
        assert!(hidden.date.is_none() && !hidden.favorite);
        assert!(!Scope::Folder(String::new()).matches(&hidden));
        assert!(hidden.toggle_request(value).is_err());
    }

    #[test]
    fn date_headings_do_not_repeat_calendar_tiles_or_stamps() {
        let mut row = record("d1", "");
        row["title"] = json!("2024-02-29");
        let automatic = Entry::read(&row, true).unwrap();
        assert_eq!(automatic.title, "2024 年 2 月 29 日");
        assert!(automatic.date_as_title);
        assert_eq!(automatic.stamp(), "星期四");
        row["body"] = json!("## 窗台上的**新叶**\n\n嫩芽舒展开了。");
        let with_heading = Entry::read(&row, true).unwrap();
        assert_eq!(with_heading.title, "窗台上的新叶");
        assert!(!with_heading.date_as_title);
        assert_eq!(with_heading.summary, "嫩芽舒展开了。");
        assert_eq!(with_heading.sort_key(), "2024-02-29");
        row["title"] = json!("散步");
        let custom = Entry::read(&row, true).unwrap();
        assert_eq!(custom.title, "散步");
        assert_eq!(custom.summary, "窗台上的新叶 嫩芽舒展开了。");
        assert!(!custom.date_as_title);
        assert_eq!(custom.stamp(), "2024 年  ·  星期四");
    }

    #[test]
    fn distinguish_path_components_and_preserve_same_day_entries() {
        let rows = ["册/日", "册/日/页", "册/日记", "册-另", "册/日", ""]
            .into_iter()
            .enumerate()
            .map(|(i, p)| Entry::read(&record(&format!("n{i}"), p), true).unwrap())
            .collect::<Vec<_>>();
        let mut tree = Tree::default();
        tree.build(&rows);
        let visible = |t: &Tree| {
            t.visible
                .iter()
                .map(|&i| t.folders[i].path.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(visible(&tree), ["", "册", "册-另"]);
        tree.expanded.insert("册".into());
        tree.reveal();
        assert_eq!(visible(&tree), ["", "册", "册/日", "册/日记", "册-另"]);
        assert_eq!(tree.folders[2].count, 3);
        assert_eq!(
            rows.iter()
                .filter(|row| Scope::Folder("册/日".into()).matches(row))
                .count(),
            3
        );
        assert_eq!(
            rows.iter()
                .filter(|row| Scope::Journal.matches(row))
                .count(),
            6
        );
    }

    #[test]
    fn preserving_extensions_while_rejecting_stale_changes() {
        let mut obj = record("n1", "目录");
        let entry = Entry::read(&obj, true).unwrap();
        let command = entry.toggle_request(obj.clone()).unwrap();
        assert_eq!(command["data"]["extra"]["a"], 3);
        assert_eq!(command["data"]["favorite"], false);
        assert_eq!(entry.summary, "多字节 日记");
        assert!(command["data"].get("rev").is_none());
        obj["rev"] = json!("r2");
        assert!(entry.toggle_request(obj).is_err());
    }

    #[test]
    fn search_shows_context_of_matches_late_in_chinese_text() {
        let mut note = record("n1", "目录");
        note["body"] = json!(format!("{}命中附近的几个字", "日记段落".repeat(90)));
        let hit = Entry::for_search(&note, false, "命中").unwrap();
        assert!(hit.summary.starts_with('…'));
        assert!(hit.summary.contains("命中附近"));
        assert!(hit.summary.chars().count() < 30);
    }

    #[test]
    fn previews_show_readable_markdown_without_attachment_locations() {
        let markdown = "## 阳台

记录**新叶**。![插图](asset://synthetic)

- [x] 浇水";
        assert_eq!(preview(markdown), "阳台 记录新叶。插图 ✓ 浇水");
        let large = "🌱".repeat(900);
        assert_eq!(preview(&large), format!("{}…", "🌱".repeat(140)));
    }

    #[test]
    fn do_not_split_combining_sequences() {
        assert_eq!(single_line("e\u{301} 人", 1), "e\u{301}…");
    }
}
