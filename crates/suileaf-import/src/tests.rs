//! Only synthesized inputs in isolated temporary directories.
use super::*;
use std::fs;
use tempfile::tempdir;

fn write(root: &Path, file: &str, value: Value) {
    let file = root.join(file);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, serde_json::to_vec(&value).unwrap()).unwrap();
}

fn doc(id: &str, title: &str, children: Value) -> Value {
    json!({"Type":"NodeDocument","ID":id,"Properties":{"title":title,"icon":"1f331","tags":"合成,迁移"},"Children":children})
}

fn records<'a>(result: &'a Value, kind: &str) -> Vec<&'a Value> {
    result["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["kind"] == kind)
        .map(|o| &o["data"])
        .collect()
}

fn codes(result: &Value) -> BTreeSet<&str> {
    result["report"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["code"].as_str().unwrap())
        .collect()
}

#[test]
fn workspace_tree_duplicate_dates_assets_and_stable_identities() -> Result<()> {
    let work = tempdir()?;
    let dir = work.path();
    write(
        dir,
        "data/b/.siyuan/conf.json",
        json!({"name":"笔记本","icon":"1f334","secret":"excluded"}),
    );
    write(dir, "data/b/year.sy", doc("year", "2000", json!([])));
    write(dir, "data/b/year/month.sy", doc("month", "2月", json!([])));
    write(
        dir,
        "data/b/year/month/d1.sy",
        doc(
            "d1",
            "2月29日",
            json!([
                {"Type":"NodeParagraph","ID":"p1","Children":[
                    {"Type":"NodeImage","Children":[{"Type":"NodeLinkDest","Data":"assets/一 二.png"}]},
                    {"Type":"NodeImage","Children":[{"Type":"NodeLinkDest","Data":"assets/一%20二.png"}]}
                ]},{"Type":"NodeAttributeView","AttributeViewID":"series"}
            ]),
        ),
    );
    write(
        dir,
        "data/b/year/month/d2.sy",
        doc(
            "d2",
            " 2月29号 ",
            json!([
                {"Type":"NodeParagraph","Children":[{"Type":"NodeTextMark","TextMarkType":"block-ref","TextMarkBlockRefID":"p1","TextMarkTextContent":"上一条"}]}
            ]),
        ),
    );
    write(
        dir,
        "data/storage/av/table.json",
        json!({
            "id":"series","name":"月份","keyValues":[
                {"key":{"id":"name","type":"block","name":"月份"},"values":[
                    {"blockID":"first","block":{"content":"2000-02"}},
                    {"blockID":"second","block":{"content":"2000-02"}}]}],
            "views":[{"type":"table","id":"v","itemIds":["first"],"table":{"columns":[{"id":"name"}]}}]
        }),
    );
    fs::create_dir(dir.join("data/assets"))?;
    fs::write(dir.join("data/assets/一 二.png"), [0u8, 1, 2, 255])?;
    let before = fs::read(dir.join("data/b/year/month/d2.sy"))?;
    let result = scan(dir, "siyuan")?;
    assert_eq!(result, scan(dir, "siyuan")?);
    assert_eq!(result["report"], scan_with(dir, "siyuan", |_| Ok(()))?);
    assert!(!result.to_string().contains("excluded"));
    assert!(!result["report"].to_string().contains("笔记本"));
    assert!(codes(&result).contains("sameDay"));
    assert_eq!(result["report"]["counts"]["diaries"], 2);
    assert_eq!(result["report"]["counts"]["dates"], 1);
    assert_eq!(result["report"]["counts"]["notes"], 4);
    let first = records(&result, "note")
        .into_iter()
        .find(|n| n["siyuanId"] == "d1")
        .unwrap();
    let second = records(&result, "note")
        .into_iter()
        .find(|n| n["siyuanId"] == "d2")
        .unwrap();
    assert_ne!(first["id"], second["id"]);
    assert_eq!(first["date"], "2000-02-29");
    assert_eq!(first["path"], "笔记本");
    assert_eq!(first["sourcePath"], "笔记本/2000/2月");
    let notes = records(&result, "note");
    let year = notes.iter().find(|n| n["siyuanId"] == "year").unwrap();
    let month = notes.iter().find(|n| n["siyuanId"] == "month").unwrap();
    assert_eq!(month["parentId"], year["id"]);
    assert_eq!(month["path"], first["path"]);
    assert_eq!(year["path"], first["path"]);
    assert!(year["parentId"].is_null());
    assert_eq!(first["notebook"]["icon"], "🌴");
    assert_eq!(first["parentId"], object_id("note", "month"));
    assert_eq!(first["icon"], "🌱");
    assert_eq!(first["sourceIcon"], "1f331");
    assert_eq!(
        first["body"].as_str().unwrap().matches("asset://").count(),
        2
    );
    assert!(
        second["body"]
            .as_str()
            .unwrap()
            .contains(first["id"].as_str().unwrap())
    );
    let a = records(&result, "asset");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0]["base64"], "AAEC/w==");
    let table = records(&result, "table");
    assert_eq!(table.len(), 1);
    assert!(
        first["body"]
            .as_str()
            .unwrap()
            .contains(table[0]["id"].as_str().unwrap())
    );
    assert_eq!(records(&result, "row").len(), 2);
    assert_eq!(fs::read(dir.join("data/b/year/month/d2.sy"))?, before);
    let data_only = scan(&dir.join("data"), "siyuan")?;
    assert_eq!(records(&data_only, "asset")[0]["id"], a[0]["id"]);
    Ok(())
}

#[test]
fn markdown_preserves_code_and_only_reads_known_media() -> Result<()> {
    let work = tempdir()?;
    let dir = work.path();
    fs::create_dir(dir.join("assets"))?;
    fs::create_dir(dir.join("年份"))?;
    fs::write(dir.join("assets/demo file.png"), "abc")?;
    fs::write(dir.join("assets/not-mentioned.png"), "unused")?;
    fs::write(dir.join("private.json"), "never publish")?;
    fs::write(dir.join("标题.MD"), "甲\r\n乙\r\n")?;
    fs::write(
        dir.join("年份/2000-02-29.md"),
        "中文 ![照片](../assets/demo%20file.png \"标题\")\r\n[关联](../标题.MD)\n\n`![照片](../assets/demo%20file.png)`\n\n[敏感](../private.json)\n\n![外部](https://example.invalid/x.png)",
    )?;
    let scan = scan(dir, "markdown")?;
    assert_eq!(records(&scan, "asset").len(), 1);
    assert_eq!(records(&scan, "asset")[0]["base64"], "YWJj");
    let notes = records(&scan, "note");
    let plain = notes.iter().find(|n| n["title"] == "标题").unwrap();
    assert_eq!(plain["body"], "甲\r\n乙\r\n");
    let note = notes.iter().find(|n| n["title"] == "2000-02-29").unwrap();
    assert_eq!(note["path"], "年份");
    assert!(note["sourcePath"].is_null());
    let body = note["body"].as_str().unwrap();
    assert!(body.contains("![照片](asset://"));
    assert!(body.contains("`![照片](../assets/demo%20file.png)`"));
    assert!(body.contains(plain["id"].as_str().unwrap()));
    assert!(body.contains("https://example.invalid/x.png"));
    assert!(codes(&scan).contains("blockedAsset"));
    assert!(codes(&scan).contains("remoteAsset"));
    Ok(())
}

#[test]
fn reports_loss_without_contents_or_paths() -> Result<()> {
    let d = tempdir()?;
    let root = d.path();
    write(root, "data/a/.siyuan/conf.json", json!({"encrypted":true}));
    write(root, "data/a/hidden.sy", doc("hidden", "secret", json!([])));
    write(root, "data/b/.siyuan/conf.json", json!({"name":"box"}));
    fs::write(root.join("data/b/broken.sy"), "{bad syntax}")?;
    write(
        root,
        "data/b/other.sy",
        doc(
            "other",
            "title",
            json!([
                {"Type":"NodeImage","Children":[{"Type":"NodeLinkDest","Data":"assets/gone.jpg"}]},
                {"Type":"NodeUnknownNewFormat","Data":"keep-this"},
                {"Type":"NodeAttributeView","AttributeViewID":"gone"}
            ]),
        ),
    );
    let result = scan(root, "siyuan")?;
    let report = result["report"].to_string();
    for marker in ["bad syntax", "broken.sy", "secret", "keep-this", "gone.jpg"] {
        assert!(!report.contains(marker));
    }
    assert!(result["report"]["incomplete"].as_bool().unwrap());
    assert_eq!(records(&result, "note").len(), 1);
    assert_eq!(
        records(&result, "note")[0]["siyuanSource"]["Children"][1]["Data"],
        "keep-this"
    );
    let seen = codes(&result);
    for expected in [
        "encryptedNotebook",
        "invalidJson",
        "missingAsset",
        "missingTable",
    ] {
        assert!(seen.contains(expected));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn rejects_symlinks_inside_tree_and_directory_swap() -> Result<()> {
    use std::os::unix::fs::symlink;
    let d = tempdir()?;
    let root = d.path().join("source");
    let other = d.path().join("elsewhere");
    fs::create_dir(&root)?;
    fs::create_dir(root.join("z"))?;
    fs::create_dir(&other)?;
    fs::write(root.join("a.md"), "first")?;
    fs::write(root.join("z/b.md"), "original")?;
    fs::write(other.join("b.md"), "outside")?;
    symlink(&other, root.join("outside"))?;
    symlink(other.join("b.md"), root.join("link.md"))?;
    let mut emitted = 0;
    let report = scan_with(&root, "markdown", |o| {
        assert_eq!(o["data"]["body"], "first");
        emitted += 1;
        fs::rename(root.join("z"), root.join("old"))?;
        symlink(&other, root.join("z"))?;
        Ok(())
    })?;
    assert_eq!(emitted, 1);
    assert_eq!(report["counts"]["skipped"], 3);
    assert!(scan(&root.join("outside"), "markdown").is_err());
    assert!(scan(&root.join("outside/"), "markdown").is_err());
    Ok(())
}

#[test]
fn changes_affect_fingerprint_and_sink_errors_stop_processing() -> Result<()> {
    let d = tempdir()?;
    let path = d.path().join("a.md");
    fs::write(&path, "aaa")?;
    fs::write(d.path().join("b.md"), "bbb")?;
    let x = scan(d.path(), "markdown")?;
    fs::write(&path, "ccc")?;
    let y = scan(d.path(), "markdown")?;
    assert_ne!(x["report"]["snapshot"], y["report"]["snapshot"]);
    assert_eq!(records(&x, "note")[0]["id"], records(&y, "note")[0]["id"]);
    let mut count = 0;
    let result = scan_with(d.path(), "markdown", |_| {
        count += 1;
        anyhow::bail!("stop")
    });
    assert!(result.is_err());
    assert_eq!(count, 1);
    assert!(scan(d.path(), "unknown").is_err());
    Ok(())
}

#[test]
fn missing_parent_preserves_source_labels_without_inventing_a_link() -> Result<()> {
    let work = tempdir()?;
    let dir = work.path();
    write(dir, "b/.siyuan/conf.json", json!({"name":"甲/乙"}));
    write(dir, "b/year.sy", doc("y", "2000年", json!([])));
    let mut child = doc("d", "29日", json!([]));
    child["Properties"]["icon"] = "https://example.invalid/photo.png".into();
    write(dir, "b/year/2月/day.sy", child);
    let mut detail = doc("detail", "图/文", json!([]));
    detail["Properties"]["icon"] = "1f469-200d-1f33e".into();
    write(dir, "b/year/2月/day/detail.sy", detail);
    let result = scan(dir, "siyuan")?;
    let notes = records(&result, "note");
    let child = notes.iter().find(|n| n["siyuanId"] == "d").unwrap();
    assert_eq!(child["path"], "甲／乙");
    assert_eq!(child["sourcePath"], "甲／乙/2000年/2月");
    assert!(child["parentId"].is_null());
    assert_eq!(child["date"], "2000-02-29");
    assert_eq!(child["sourceIcon"], "https://example.invalid/photo.png");
    assert!(child["icon"].is_null());
    let detail = notes.iter().find(|n| n["siyuanId"] == "detail").unwrap();
    assert_eq!(detail["parentId"], child["id"]);
    assert_eq!(detail["path"], child["path"]);
    assert_eq!(detail["icon"], "👩‍🌾");
    assert!(codes(&result).contains("missingParent"));
    assert!(codes(&result).contains("unsupportedNode"));
    assert!(!result["report"].to_string().contains("example.invalid"));
    Ok(())
}

#[test]
fn parent_changed_after_catalog_does_not_become_a_dangling_link() -> Result<()> {
    let work = tempdir()?;
    let dir = work.path();
    write(dir, "b/.siyuan/conf.json", json!({"name":"手记"}));
    write(dir, "b/a.sy", doc("a", "A", json!([])));
    write(dir, "b/b.sy", doc("b", "B", json!([])));
    write(dir, "b/b/c.sy", doc("c", "C", json!([])));
    let mut notes = vec![];
    let report = scan_with(dir, "siyuan", |item| {
        if item["data"]["siyuanId"] == "a" {
            write(dir, "b/b.sy", doc("b", "B2", json!([])));
        }
        notes.push(item["data"].clone());
        Ok(())
    })?;
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1]["sourcePath"], "手记/b");
    assert_eq!(notes[1]["path"], "手记");
    assert!(notes[1]["parentId"].is_null());
    let issues = report["issues"].as_array().unwrap();
    for code in ["changedFile", "missingParent"] {
        assert!(issues.iter().any(|v| v["code"] == code));
    }
    Ok(())
}
