//! 通过与宿主相同的命令导入临时目录内的合成数据。整个流程不依赖外部服务。

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use suileaf_core::Service;
use tempfile::tempdir;

const NOTE_A: &str = "20000229080000-aaaaaaa";
const NOTE_B: &str = "20000229160000-bbbbbbb";
const TABLE: &str = "20000229090000-ccccccc";

fn empty_library(root: &Path) -> Result<Service> {
    let mut service = Service::new(root.join("vault"));
    service.call(json!({"op":"create", "password":uuid::Uuid::new_v4().to_string()}))?;
    Ok(service)
}

fn synthetic_book(workspace: &Path) -> Result<PathBuf> {
    let book = workspace.join("data/20000101000000-ddddddd");
    fs::create_dir_all(book.join(".siyuan"))?;
    fs::write(book.join(".siyuan/conf.json"), r#"{"name":"测试笔记本"}"#)?;
    Ok(book)
}

fn write_diary(book: &Path, id: &str, text: &str, extra: Vec<Value>) -> Result<()> {
    let mut children = vec![json!({"Type":"NodeParagraph","Children":[
        {"Type":"NodeText","Data":text}
    ]})];
    children.extend(extra);
    let doc = json!({"ID":id,"Type":"NodeDocument","Properties":{
        "title":"2000-02-29","custom-dailynote-20000229":"20000229"
    },"Children":children});
    fs::write(book.join(format!("{id}.sy")), serde_json::to_vec(&doc)?)?;
    Ok(())
}

// 首屏列表只含第二行。两行月份相同，且数值列存储顺序与主列不同。
fn monthly_table() -> Value {
    json!({
        "id":TABLE, "name":"月表", "viewID":"monthly",
        "keyValues":[
            {"key":{"type":"block","id":"month","name":"月份"},"values":[
                {"blockID":"a","isDetached":true,"block":{"content":"2000-02"}},
                {"blockID":"b","isDetached":true,"block":{"content":"2000-02"}}
            ]},
            {"key":{"type":"number","id":"cost","name":"费用"},"values":[
                {"blockID":"b","number":{"content":"3.75","isNotEmpty":true}},
                {"blockID":"a","number":{"content":"2.50","isNotEmpty":true}}
            ]},
            {"key":{"type":"number","id":"peak","name":"峰值"},"values":[
                {"blockID":"a","number":{"content":8,"isNotEmpty":true}},
                {"blockID":"b","number":{"content":7,"isNotEmpty":true}}
            ]}
        ],
        "views":[{"id":"monthly","name":"按月","type":"table","itemIds":["b"],
            "pageSize":1,"table":{"columns":[{"id":"month"},
             {"id":"cost","calc":{"operator":"Sum"}},{"id":"peak","calc":{"operator":"Max"}}]}}]
    })
}

fn preview(service: &mut Service, path: &Path, format: &str) -> Result<Value> {
    let report = service.call(json!({"op":"importPreview","path":path,"format":format}))?;
    assert!(
        report["fingerprint"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    Ok(report)
}

fn import(service: &mut Service, path: &Path, report: &Value) -> Result<Value> {
    service.call(json!({"op":"import","path":path,"format":report["format"],
        "fingerprint":report["fingerprint"]}))
}

#[test]
fn siyuan_preserves_same_day_notes_monthly_rows_and_attachment_bytes() -> Result<()> {
    let temp = tempdir()?;
    let mut service = empty_library(temp.path())?;
    let source = temp.path().join("workspace");
    let book = synthetic_book(&source)?;
    let av = source.join(format!("data/storage/av/{TABLE}.json"));
    let asset = source.join("data/assets/sample.bin");
    let bytes = b"\x00\xff\x80\x7f\r\n";
    fs::create_dir_all(av.parent().unwrap())?;
    fs::create_dir_all(asset.parent().unwrap())?;
    let av_bytes = serde_json::to_vec(&monthly_table())?;
    fs::write(&av, &av_bytes)?;
    fs::write(&asset, bytes)?;
    write_diary(
        &book,
        NOTE_A,
        "上午记录",
        vec![
            json!({"Type":"NodeParagraph","Children":[
                {"Type":"NodeImage","Children":[{"Type":"NodeLinkText","Data":"样本"},
                {"Type":"NodeLinkDest","Data":"assets/sample.bin"}]}
            ]}),
            json!({"Type":"NodeAttributeView","AttributeViewID":TABLE,"AttributeViewType":"table"}),
        ],
    )?;
    write_diary(&book, NOTE_B, "下午记录", vec![])?;
    let report = preview(&mut service, &source, "siyuan")?;
    assert_eq!(report["counts"]["diaries"], 2);
    assert_eq!(report["counts"]["dates"], 1);
    assert_eq!(report["counts"]["rows"], 2);
    assert_eq!(report["counts"]["assets"], 1);
    assert_eq!(report["counts"]["tables"], 1);
    assert_eq!(report["incomplete"], false);
    assert_eq!(service.call(json!({"op":"list","kind":"note"}))?, json!([]));
    // 只替换同名同长度的附件，也必须拒绝整个旧预检批次，不能遗留已暂存的表。
    let before = service.call(json!({"op":"list"}))?;
    fs::write(&asset, b"\x00\xff\x80\x7e\r\n")?;
    assert!(import(&mut service, &source, &report).is_err());
    assert_eq!(service.call(json!({"op":"list"}))?, before);
    fs::write(&asset, bytes)?;
    let report = preview(&mut service, &source, "siyuan")?;
    let receipt = import(&mut service, &source, &report)?;
    assert_eq!(receipt["imported"], 6);
    assert_eq!(receipt["skipped"], 0);

    let day = service.call(json!({"op":"today","date":"2000-02-29"}))?;
    let entries = day["entries"].as_array().context("缺少日记数组")?;
    assert_eq!(entries.len(), 2);
    assert_ne!(entries[0]["id"], entries[1]["id"]);
    let body = entries
        .iter()
        .filter_map(|n| n["body"].as_str())
        .find(|s| s.contains("上午记录"))
        .context("第一篇日记缺失")?;
    assert!(
        entries
            .iter()
            .any(|n| n["body"].as_str().is_some_and(|s| s.contains("下午记录")))
    );

    let files = service.call(json!({"op":"list","kind":"asset"}))?;
    let asset_id = files[0]["id"].as_str().context("缺少附件")?;
    assert!(body.contains(&format!("asset://{asset_id}")));
    let attachment = service.call(json!({"op":"get","id":asset_id}))?;
    assert_eq!(
        STANDARD.decode(attachment["base64"].as_str().context("缺少附件内容")?)?,
        bytes.as_slice()
    );

    let tables = service.call(json!({"op":"tables"}))?;
    let table = tables
        .as_array()
        .context("缺少数据表数组")?
        .iter()
        .find(|t| t["title"] == "月表")
        .context("缺少导入的月表")?;
    let table_id = table["id"].as_str().context("缺少数据表标识")?;
    assert!(body.contains(&format!("![[table:{table_id}]]")));
    let cost = table["columns"][1]["id"].as_str().context("数值列丢失")?;
    let peak = table["columns"][2]["id"].as_str().context("统计列丢失")?;
    let result = service.call(json!({"op":"query","tableId":table_id}))?;
    assert_eq!(result["total"], 2);
    assert_ne!(result["rows"][0]["id"], result["rows"][1]["id"]);
    assert_eq!(result["summaries"][cost], "6.25");
    assert_eq!(result["summaries"][peak], "8");
    // 汇总相等并不意味着行内数值仍然匹配。
    let rows = result["rows"].as_array().context("月表行缺失")?;
    assert!(rows.iter().any(|r| r[cost] == "2.50" && r[peak] == "8"));
    assert!(rows.iter().any(|r| r[cost] == "3.75" && r[peak] == "7"));
    assert_eq!(import(&mut service, &source, &report)?["imported"], 0);
    assert_eq!(
        service.call(json!({"op":"query","tableId":table_id}))?["total"],
        2
    );
    assert_eq!(fs::read(av)?, av_bytes);
    assert_eq!(fs::read(asset)?, bytes.as_slice());
    Ok(())
}

#[test]
fn markdown_rechecks_bytes_then_preserves_edits_on_reimport() -> Result<()> {
    let temp = tempdir()?;
    let mut service = empty_library(temp.path())?;
    let source = temp.path().join("markdown");
    fs::create_dir_all(&source)?;
    let file = source.join("样本.md");
    fs::write(&file, "# 甲\n")?;
    let old = preview(&mut service, &source, "markdown")?;
    // 文件数量、名称和字节数都相同，只有内容不同。
    fs::write(&file, "# 乙\n")?;
    let current = preview(&mut service, &source, "markdown")?;
    assert_eq!(old["counts"], current["counts"]);
    assert_ne!(old["fingerprint"], current["fingerprint"]);
    assert!(import(&mut service, &source, &old).is_err());
    assert_eq!(service.call(json!({"op":"list","kind":"note"}))?, json!([]));
    assert_eq!(import(&mut service, &source, &current)?["imported"], 1);
    let notes = service.call(json!({"op":"list","kind":"note"}))?;
    let mut changed = notes[0].clone();
    assert_eq!(changed["body"].as_str().context("缺少正文")?.trim(), "# 乙");
    changed["body"] = json!("库内编辑");
    let saved = service.call(json!({"op":"save","kind":"note","id":changed["id"],
        "rev":changed["rev"],"data":changed}))?;
    let receipt = import(&mut service, &source, &current)?;
    assert_eq!(receipt["imported"], 0);
    assert_eq!(receipt["skipped"], 1);
    let after = service.call(json!({"op":"list","kind":"note"}))?;
    assert_eq!(after.as_array().context("缺少笔记数组")?.len(), 1);
    assert_eq!(after[0]["rev"], saved["rev"]);
    assert_eq!(after[0]["body"], "库内编辑");
    assert_eq!(fs::read(&file)?, "# 乙\n".as_bytes());
    Ok(())
}

#[test]
fn partial_siyuan_read_reports_skips_without_leaking_or_rewriting_source() -> Result<()> {
    let temp = tempdir()?;
    let mut service = empty_library(temp.path())?;
    let source = temp.path().join("workspace");
    let book = synthetic_book(&source)?;
    write_diary(&book, NOTE_A, "可读的合成记录", vec![])?;
    let invalid = book.join(format!("{NOTE_B}.sy"));
    let broken = br#"{"Type":"NodeDocument","Data":"incomplete-content""#;
    fs::write(&invalid, broken)?;
    let report = preview(&mut service, &source, "siyuan")?;
    assert_eq!(report["incomplete"], true);
    assert_eq!(report["counts"]["skipped"], 1);
    assert!(
        !report["issues"]
            .as_array()
            .context("缺少诊断信息")?
            .is_empty()
    );
    let receipt = import(&mut service, &source, &report)?;
    assert_eq!(receipt["imported"], 1);
    assert_eq!(receipt["skipped"], 1);
    assert_eq!(receipt["report"]["incomplete"], true);
    for summary in [report, receipt] {
        let serialized = serde_json::to_string(&summary)?;
        assert!(!serialized.contains("incomplete-content"));
        assert!(!serialized.contains("可读的合成记录"));
        assert!(!serialized.contains(NOTE_B));
    }
    assert_eq!(fs::read(invalid)?, broken.as_slice());
    Ok(())
}

#[test]
fn spreadsheet_paste_retains_duplicates_and_escapes_formula_like_text_on_export() -> Result<()> {
    let root = tempdir()?;
    let mut app = empty_library(root.path())?;
    let source = "编号\t备注\r\n001\t=1+2\r\n001\t=1+2\r\n";
    let before = app.call(json!({"op":"tables"}))?;
    let preview = app.call(json!({"op":"csvPreview","text":source}))?;
    assert_eq!(preview["rows"][0]["c1"], "001");
    assert_eq!(preview["rows"][0]["c2"], "=1+2");
    assert_eq!(app.call(json!({"op":"tables"}))?, before);

    let import = json!({"op":"csvImport","title":"粘贴合成表","text":source});
    let receipt = app.call(import.clone())?;
    assert_eq!(receipt["imported"], 2);
    assert_eq!(app.call(import)?["imported"], 0);

    let table = &receipt["table"]["id"];
    let query = app.call(json!({"op":"query","tableId":table}))?;
    assert_eq!(query["visible"], 2);
    assert_ne!(query["rows"][0]["id"], query["rows"][1]["id"]);
    assert_eq!(query["rows"][0]["c2"], "=1+2");
    let export = app.call(json!({"op":"csvExport","tableId":table}))?;
    let escaped = app.call(json!({"op":"csvPreview","text":export["text"]}))?;
    assert_eq!(escaped["rows"][0]["c1"], "001");
    assert_eq!(escaped["rows"][1]["c2"], "'=1+2");
    Ok(())
}

#[test]
fn imported_tree_can_grow_and_export_while_the_source_stays_unchanged() -> Result<()> {
    let root = tempdir()?;
    let source = root.path().join("source");
    let base = synthetic_book(&source)?;
    let mut service = empty_library(root.path())?;
    let mut folder = base;
    for (id, title, icon) in [
        ("year", "2000年", "1f4c5"),
        ("month", "2月", "1f5d3-fe0f"),
        ("entry", "2月29日", "1f469-200d-1f33e"),
    ] {
        let item = json!({"ID":id, "Type":"NodeDocument",
            "Properties":{"title":title,"icon":icon},"Children":[]});
        fs::write(folder.join(format!("{id}.sy")), serde_json::to_vec(&item)?)?;
        folder = folder.join(id);
        fs::create_dir(&folder)?;
    }
    let report = preview(&mut service, &source, "siyuan")?;
    let receipt = import(&mut service, &source, &report)?;
    assert_eq!(receipt["imported"], 3);
    let tree = service.call(json!({"op":"sidebar"}))?;
    let notes = tree["notes"].as_array().context("missing tree")?;
    assert_eq!(notes.len(), 3);
    assert!(notes.iter().all(|n| n["path"] == "测试笔记本"));
    let leaf = notes
        .iter()
        .find(|n| n["title"] == "2月29日")
        .context("missing leaf")?;
    assert_eq!(leaf["icon"], "👩‍🌾");
    assert_eq!(leaf["sourcePath"], "测试笔记本/2000年/2月");
    let child = service.call(json!({"op":"save","kind":"note","parentRev":leaf["rev"],
        "data":{"title":"早晨","icon":"🌻","body":"果园","parentId":leaf["id"]}}))?;
    assert_eq!(child["path"], "测试笔记本");
    let chain =
        service.call(json!({"op":"ancestors","id":child["parentId"],"path":child["path"]}))?;
    assert_eq!(chain[0]["title"], "2000年");
    assert_eq!(chain[1]["title"], "2月");
    assert_eq!(chain[2]["id"], leaf["id"]);
    assert!(
        chain
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n.get("body").is_none())
    );
    let dest = root.path().join("plain");
    service.call(json!({"op":"export","path":dest}))?;
    let exported: Value = serde_json::from_slice(&fs::read(dest.join("manifest.json"))?)?;
    let rows = exported["notes"].as_array().context("missing index")?;
    assert_eq!(rows.len(), 4);
    for item in notes.iter().chain([&child]) {
        let saved = rows
            .iter()
            .find(|v| v["id"] == item["id"])
            .context("missing exported note")?;
        for key in ["icon", "path", "parentId", "sourcePath"] {
            assert_eq!(saved[key], item[key], "missing {key}");
        }
    }
    assert_eq!(report, preview(&mut service, &source, "siyuan")?);
    Ok(())
}
