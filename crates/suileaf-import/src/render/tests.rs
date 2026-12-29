use super::{Rendered, link_target, render};
use serde_json::{Value, json};

fn document(children: Value) -> Rendered {
    render(&json!({"Type":"NodeDocument", "Children":children}))
}

#[test]
fn table_keeps_blank_cells_alignment_and_literal_pipes() {
    let output = document(json!([{
        "Type":"NodeTable", "TableAligns":[1,2,3], "Children":[
            {"Type":"NodeTableHead", "Children":[{"Type":"NodeTableRow", "Children":[
                {"Type":"NodeTableCell", "Data":"th", "Children":[{"Type":"NodeText","Data":"分类"}]},
                {"Type":"NodeTableCell", "Data":"th", "Children":[{"Type":"NodeText","Data":"备注"}]},
                {"Type":"NodeTableCell", "Data":"th", "Children":[{"Type":"NodeText","Data":"金额"}]}
            ]}]},
            {"Type":"NodeTableRow", "Children":[
                {"Type":"NodeTableCell", "Data":"td", "Children":[{"Type":"NodeText","Data":"甲|乙"}]},
                {"Type":"NodeTableCell", "Data":"td"},
                {"Type":"NodeTableCell", "Data":"td", "Children":[{"Type":"NodeText","Data":"0.00"}]}
            ]}
        ]
    }]));
    assert_eq!(output.ordinary_tables, 1);
    let mut lines = output.body.trim().lines();
    let header = lines.next().unwrap();
    assert!(header.contains("分类") && header.contains("备注") && header.contains("金额"));
    let separators: Vec<_> = lines
        .next()
        .unwrap()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .map(|part| (part.starts_with(':'), part.ends_with(':')))
        .collect();
    assert_eq!(separators, [(true, false), (true, true), (false, true)]);
    let cells = lines.next().unwrap().replace(' ', "");
    assert!(cells.contains(r"甲\|乙||0.00"));
}

#[test]
fn compound_marks_and_inline_math_keep_their_distinct_sources() {
    let output = document(json!([{"Type":"NodeParagraph","Children":[
        {"Type":"NodeTextMark","TextMarkType":"strong code","TextMarkTextContent":"count"},
        {"Type":"NodeText","Data":" 与 "},
        {"Type":"NodeTextMark","TextMarkType":"inline-math","TextMarkInlineMathContent":"a^2+b^2"}
    ]}]));
    let body = output.body;
    assert!(body.contains("count") && body.contains("**") && body.contains('`'));
    assert!(body.contains(" 与 ") && body.contains("$a^2+b^2$"));
}

#[test]
fn task_checkboxes_and_numbered_children_survive_nesting() {
    let output = document(json!([{"Type":"NodeList","ListData":{"Typ":3},"Children":[
        {"Type":"NodeListItem","ListData":{"Typ":3},"Children":[
            {"Type":"NodeTaskListItemMarker","TaskListItemChecked":true},
            {"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":"已整理"}]},
            {"Type":"NodeList","ListData":{"Typ":1},"Children":[
                {"Type":"NodeListItem","ListData":{"Typ":1,"Num":1},"Children":[
                    {"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":"附表"}]}
                ]}
            ]}
        ]},
        {"Type":"NodeListItem","ListData":{"Typ":3},"Children":[
            {"Type":"NodeTaskListItemMarker"},
            {"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":"待复核"}]}
        ]}
    ]}]));
    assert!(output.body.contains("[x] 已整理"));
    assert!(output.body.contains("[ ] 待复核"));
    let child = output.body.lines().find(|s| s.contains("附表")).unwrap();
    assert!(child.starts_with(' ') && child.trim_start().starts_with("1."));
}

#[test]
fn references_use_mapped_ids_in_markdown_and_source_ids_for_reconciliation() {
    let block = "20240101000000-aaaaaaa";
    let table = "20240101000000-bbbbbbb";
    let output = document(json!([
        {"Type":"NodeParagraph","Children":[
            {"Type":"NodeTextMark","TextMarkType":"block-ref","TextMarkBlockRefID":block,
             "TextMarkBlockRefSubtype":"s","TextMarkTextContent":"原文"}
        ]},
        {"Type":"NodeAttributeView","AttributeViewID":table,"AttributeViewType":"table"}
    ]));
    assert!(output.references.contains(block));
    assert!(output.tables.contains(table));
    assert_eq!(output.ordinary_tables, 0);
    let block_id = crate::object_id("block", block);
    let table_id = crate::object_id("table", table);
    assert!(output.body.contains(&format!("[[block:{block_id}|原文]]")));
    assert!(output.body.contains(&format!("![[table:{table_id}]]")));
}

#[test]
fn only_local_targets_are_collected_as_assets() {
    let local = "assets/a b.png";
    let remote = "https://example.org/photo.png";
    let output = document(json!([
        {"Type":"NodeParagraph","Children":[
            {"Type":"NodeImage","Children":[
                {"Type":"NodeLinkText","Data":"照片"},{"Type":"NodeLinkDest","Data":local}
            ]},
            {"Type":"NodeImage","Children":[
                {"Type":"NodeLinkText","Data":"在线图片"},{"Type":"NodeLinkDest","Data":remote}
            ]},
            {"Type":"NodeTextMark","TextMarkType":"a","TextMarkTextContent":"参考",
             "TextMarkAHref":"https://example.org/notes"}
        ]},
        {"Type":"NodeAudio","Data":"<audio controls src=\"assets/audio.wav\"></audio>"}
    ]));
    assert_eq!(link_target(local), "<assets/a b.png>");
    assert!(output.body.contains("![照片](<assets/a b.png>)"));
    assert!(output.body.contains(remote) && output.body.contains("https://example.org/notes"));
    assert!(output.assets.contains(local) && output.assets.contains("assets/audio.wav"));
    assert_eq!(output.assets.len(), 2);
    assert_eq!(output.warnings.get("remoteAsset"), Some(&1));
}

#[test]
fn unsafe_link_schemes_never_become_markdown_links() {
    for href in [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(2)",
        "data:text/html,hello",
    ] {
        let output = document(json!([{"Type":"NodeParagraph","Children":[
            {"Type":"NodeTextMark","TextMarkType":"a","TextMarkTextContent":"链接文字","TextMarkAHref":href}
        ]}]));
        assert!(output.body.contains("链接文字"));
        assert!(!output.body.contains("]("));
        assert!(output.assets.is_empty());
    }
}

#[test]
fn base64_language_is_decoded_and_fences_cannot_end_in_the_payload() {
    let source = "fn main() {}\n```\n// 仍是代码\n";
    let output = document(json!([{"Type":"NodeCodeBlock","Children":[
        {"Type":"NodeCodeBlockFenceInfoMarker","CodeBlockInfo":"cnVzdA=="},
        {"Type":"NodeCodeBlockCode","Data":source}
    ]}]));
    assert!(output.body.contains(source));
    let mut lines = output.body.trim().lines();
    let opening = lines.next().unwrap().strip_suffix("rust").unwrap().trim();
    assert!(opening.starts_with("````") || opening.starts_with("~~~"));
    assert_eq!(lines.next_back(), Some(opening));
}

#[test]
fn unsupported_text_survives_and_executable_blocks_are_quoted() {
    let unknown = document(json!([{"Type":"NodeFutureType","Data":"保留原文"}]));
    assert!(unknown.body.contains("保留原文"));
    assert!(!unknown.warnings.is_empty());
    let html = "<script>example()</script>";
    let query = "select * from blocks";
    for (node, payload) in [
        (json!({"Type":"NodeHTMLBlock","Data":html}), html),
        (
            json!({"Type":"NodeBlockQueryEmbed","Children":[
                {"Type":"NodeBlockQueryEmbedScript","Data":query}
            ]}),
            query,
        ),
    ] {
        let output = document(json!([node]));
        let body = output.body.trim();
        assert!(body.contains(payload));
        assert!(body.starts_with("```") && body.ends_with("```"));
    }
}

#[test]
fn literal_text_is_distinct_from_markdown_and_preserves_negative_amounts() {
    let rendered = document(json!([
        {"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":"# 记录\n1. 深夜\n-12.30"}]},
        {"Type":"NodeHeading","HeadingLevel":2,"Children":[{"Type":"NodeText","Data":"小记"}]},
        {"Type":"NodeBlockquote","Children":[{"Type":"NodeBlockquoteMarker","Data":">"},
            {"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":"引文"}]}]},
        {"Type":"NodeMathBlock","Children":[{"Type":"NodeMathBlockContent","Data":"a^{2}"}]}
    ]));
    assert_eq!(
        rendered.body,
        "\\# 记录\n1\\. 深夜\n-12.30\n\n## 小记\n\n> 引文\n\n$$\na^{2}\n$$"
    );
}

#[test]
fn legacy_and_protocol_references_share_the_same_origin_and_can_be_rewritten() {
    let rendered = document(json!([{"Type":"NodeParagraph","Children":[
        {"Type":"NodeBlockRef","Children":[{"Type":"NodeBlockRefID","Data":"fixture"},
            {"Type":"NodeBlockRefDynamicText","Data":"动态标题"}]},
        {"Type":"NodeTextMark","TextMarkType":"a","TextMarkAHref":"siyuan://blocks/fixture?focus=1"}
    ]}]));
    let mapped = crate::object_id("block", "fixture");
    assert_eq!(rendered.references.len(), 1);
    assert!(rendered.references.contains("fixture"));
    assert_eq!(
        rendered.body.matches(&format!("[[block:{mapped}|")).count(),
        2
    );
}

#[test]
fn rejected_paths_and_encoded_protocols_do_not_enter_the_asset_list() {
    let output = document(json!([{"Type":"NodeParagraph","Children":[
        {"Type":"NodeTextMark","TextMarkType":"a","TextMarkAHref":"assets/../other"},
        {"Type":"NodeTextMark","TextMarkType":"a","TextMarkAHref":"javascript&#58;run()"},
        {"Type":"NodeTextMark","TextMarkType":"a","TextMarkAHref":"file:///other"},
        {"Type":"NodeTextMark","TextMarkType":"a","TextMarkAHref":"//example.org/a"}
    ]}]));
    assert!(output.assets.is_empty());
    assert_eq!(output.warnings.get("inactiveLink"), Some(&4));
}
