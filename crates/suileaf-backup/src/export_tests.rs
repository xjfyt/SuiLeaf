use super::*;
use tempfile::tempdir;

#[test]
fn markdown_edits_touch_only_destinations() {
    let source = concat!(
        "![asset://a](asset://a \"asset://a\") [附件][ref] [[doc|回看]] ![[table:ledger]]\n",
        "\n[ref]: asset://a\n\n",
        "`![示例](asset://a)` ![缺失](asset://absent)\n",
        "\n    ![代码](asset://a)\n"
    );
    let files = BTreeMap::from([
        ("doc".into(), "doc.md".into()),
        ("table:ledger".into(), "tables/ledger.csv".into()),
    ]);
    let assets = BTreeMap::from([("a".into(), json!({"file":"assets/picture.png"}))]);
    let actual = render(source, links(source), &assets, &files);
    assert!(actual.contains("![asset://a](assets/picture.png \"asset://a\")"));
    assert!(actual.contains("[附件][ref]"));
    assert!(actual.contains("[ref]: assets/picture.png"));
    assert!(actual.contains("[回看](doc.md)"));
    assert!(actual.contains("[table:ledger](tables/ledger.csv)"));
    assert!(actual.contains("`![示例](asset://a)` ![缺失](asset://absent)"));
    assert!(actual.contains("    ![代码](asset://a)"));
    assert!(links("![x](asset://../../secret) ![x](https://example.invalid)").is_empty());
}

#[test]
fn filenames_are_single_components_and_creation_is_exclusive() -> Result<()> {
    let a = stem("../../CON:\\bad?#*", "Mixed");
    let b = stem("../../CON:\\bad?#*", "mixed");
    assert_ne!(a.to_lowercase(), b.to_lowercase());
    assert!(a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    assert!(id(&json!({"id":"../file"})).is_err());
    let temp = tempdir()?;
    let target = temp.path().join(a);
    write_text(&target, "before")?;
    assert!(write_text(&target, "after").is_err());
    assert_eq!(fs::read_to_string(&target)?, "before");
    Ok(())
}

#[test]
fn inaccessible_records_are_never_passed_to_writers() {
    let mut stats = Report::default();
    assert!(!stats.include(&json!({"locked":true,"deleted":false})));
    assert!(!stats.include(&json!({"locked":false,"deleted":true})));
    assert!(!stats.include(&json!({"locked":false,"deleted":false,"conflict":true})));
    assert!(!stats.include(&json!({"locked":null})));
    assert!(!visible_owner(
        &json!({"noteId":"hidden"}),
        &BTreeMap::new()
    ));
    let report = stats.finish(0, 0, 0, 0);
    assert_eq!(report["deleted"], 1);
    assert_eq!(report["excludedLocked"], 1);
    assert_eq!(report["conflicts"], 1);
    assert_eq!(report["skipped"], 3);
    assert_eq!(report["incomplete"], true);
}

#[test]
fn explicit_plaintext_preserves_tables_and_only_linked_visible_assets() -> Result<()> {
    let temp = tempdir()?;
    let (mut vault, _) = Vault::create(&temp.path().join("vault"), "example-passphrase-01")?;
    for (kind, key, data) in [
        (
            "asset",
            "img",
            json!({"name":"../danger.png","base64":"AAECAw==","sha256":format!("{:X}",Sha256::digest([0,1,2,3]))}),
        ),
        (
            "asset",
            "unused",
            json!({"name":"orphan.txt","base64":"AQ=="}),
        ),
        (
            "asset",
            "secret_asset",
            json!({"name":"hidden-photo.png","base64":"Ag=="}),
        ),
        (
            "note",
            "doc",
            json!({"title":"../同名","body":"![图](asset://img) ![旧图](asset://missing)"}),
        ),
        (
            "note",
            "other",
            json!({"title":"../同名","path":"../legacy","body":"公开内容"}),
        ),
        (
            "table",
            "custom",
            json!({"title":"../月表", "path":"账本/测试", "siyuan":{"keyValues":["hidden-previous-value"]},"columns":[
            {"id":"unit","kind":"number","name":"单价"},
            {"id":"double","kind":"formula","name":"总额","formula":"unit * 2"}
        ],"views":[{"id":"v","name":"示例"}]}),
        ),
        (
            "row",
            "r",
            json!({"tableId":"custom","unit":"13","siyuanCells":["hidden-previous-value"]}),
        ),
        (
            "row",
            "expense",
            json!({"tableId":"ledger","date":"2026-01-01","amount":"1.23","direction":"expense",
            "category":"样例","currency":"CNY","memo":"=2+2","noteId":"doc"}),
        ),
        (
            "row",
            "detached",
            json!({"tableId":"ledger","noteId":"unavailable","memo":"hidden-memo"}),
        ),
    ] {
        vault.put(key, kind, None, &data, None)?;
    }
    let private = vault.put(
        "secret",
        "note",
        None,
        &json!({"title":"hidden-title","path":"hidden-notebook","body":"hidden-body ![private](asset://secret_asset)"}),
        None,
    )?;
    vault.put(
        "linked",
        "row",
        None,
        &json!({"tableId":"ledger","noteId":"secret","memo":"hidden-memo"}),
        None,
    )?;
    vault.protect(
        "secret",
        private["rev"].as_str().unwrap(),
        None,
        Some("example-private-02"),
    )?;
    let out = temp.path().join("output");
    fs::create_dir(&out)?;
    let report = vault.snapshot(|v| write_export(v, &out))?;
    assert_eq!(report["notebooks"], 0);
    assert_eq!(report["notes"], 2);
    assert_eq!(report["tables"], 2);
    assert_eq!(report["rows"], 2);
    assert_eq!(report["assets"], 1);
    assert_eq!(report["missingAssets"], 1);
    assert_eq!(report["orphanAssets"], 1);
    assert_eq!(report["excludedLocked"], 3);
    assert_eq!(report["excludedRelated"], 1);
    assert_eq!(report["formulaErrors"], 0);
    assert_eq!(report["csvSkipped"], 0);
    assert_eq!(report["incomplete"], true);
    let manifest = fs::read_to_string(out.join("manifest.json"))?;
    assert!(!manifest.contains("hidden-title"));
    assert!(!manifest.contains("hidden-notebook"));
    assert!(!manifest.contains("hidden-photo"));
    assert!(!manifest.contains("orphan.txt"));
    let manifest: Value = serde_json::from_str(&manifest)?;
    assert_eq!(manifest["notebooks"], json!([]));
    let other = manifest["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "other")
        .unwrap();
    assert_eq!(other["path"], "../legacy");
    assert!(!temp.path().join("legacy").exists());
    let picture = manifest["assets"]["img"]["file"].as_str().unwrap();
    assert_eq!(
        manifest["assets"]["img"]["sha256"],
        format!("{:x}", Sha256::digest([0, 1, 2, 3]))
    );
    assert_eq!(fs::read(out.join(picture))?, [0, 1, 2, 3]);
    assert!(!temp.path().join("danger.png").exists());
    let md = fs::read_to_string(out.join(format!("{}.md", stem("../同名", "doc"))))?;
    assert!(md.contains(&format!("![图]({picture})")));
    assert!(md.contains("asset://missing"));
    for table in manifest["tables"].as_array().unwrap() {
        let csv = fs::read_to_string(out.join(table["csv"].as_str().unwrap()))?;
        let schema: Value =
            serde_json::from_slice(&fs::read(out.join(table["file"].as_str().unwrap()))?)?;
        if table["id"] == "ledger" {
            assert!(csv.contains("'=2+2"));
            assert!(!csv.contains("hidden-memo"));
            assert_eq!(schema["rows"].as_array().unwrap().len(), 1);
            assert_eq!(schema["rows"][0]["memo"], "=2+2");
        } else {
            assert!(csv.contains("26"));
            assert!(schema["table"].get("siyuan").is_none());
            assert!(schema["rows"][0].get("siyuanCells").is_none());
            assert_eq!(schema["table"]["path"], "账本/测试");
            assert!(!out.join("账本").exists());
            assert_eq!(schema["table"]["views"][0]["id"], "v");
            assert_eq!(schema["rows"][0]["unit"], "13");
        }
    }
    Ok(())
}

#[test]
fn damaged_attachment_never_publishes_partial_output() -> Result<()> {
    let temp = tempdir()?;
    let (mut vault, _) = Vault::create(&temp.path().join("source"), "fixture passphrase")?;
    let output = temp.path().join("plaintext");
    let asset = vault.put(
        "a",
        "asset",
        None,
        &json!({"name":"private-name.bin","base64":"AA==","sha256":"0".repeat(64)}),
        None,
    )?;
    vault.put(
        "note",
        "note",
        None,
        &json!({"body":"![demo](asset://a)"}),
        None,
    )?;
    let error = crate::export(&mut vault, &output).unwrap_err();
    assert!(!error.to_string().contains("private-name"));
    assert!(!output.exists());
    vault.put(
        "a",
        "asset",
        asset["rev"].as_str(),
        &json!({"name":"private-name.bin","base64":"!!!"}),
        None,
    )?;
    assert!(crate::export(&mut vault, &output).is_err());
    assert!(!output.exists());
    Ok(())
}

#[test]
fn invalid_document_chains_and_dynamic_icons_are_not_exported() {
    let notes = [
        json!({"id":"loop_a", "parentId":"loop_b", "path":"日记/旧标题", "siyuanId":"a"}),
        json!({"id":"loop_b", "parentId":"loop_a", "path":"日记/旧标题", "siyuanId":"b"}),
        json!({"id":"visible", "parentId":"missing", "path":"日记/旧标题", "icon":"👋"}),
        json!({"id":"child", "parentId":"visible", "path":"日记/旧标题"}),
        json!({"id":"book", "sourcePath":"日记/旧标题/缺失", "path":"日记", "icon":"api/icon/getDynamicIcon", "sourceIcon":"https://example.invalid/icon.svg"}),
        json!({"id":"renamed", "parentId":"book", "path":"日记", "sourcePath":"日记/旧标题"}),
    ].map(|obj| (obj, Edits::new()));
    let mut stats = Report::default();
    let projected = tree::project(&notes, &[json!({"path":"日记"})], &mut stats);
    for entry in &projected[..3] {
        assert!(entry.get("parentId").is_none());
    }
    assert_eq!(projected[2]["icon"], "👋");
    assert_eq!(projected[3]["parentId"], "visible");
    assert_eq!(projected[4]["path"], "日记");
    assert_eq!(projected[5]["parentId"], "book");
    let raw = json!(projected).to_string();
    for hidden in ["旧标题", "example.invalid", "getDynamicIcon", "missing"] {
        assert!(!raw.contains(hidden));
    }
    let report = stats.finish(1, notes.len(), 0, 0);
    assert_eq!(report["incomplete"], true);
    assert_eq!(report["reducedHierarchy"], 6);
    assert_eq!(report["omittedIcons"], 1);
    assert_eq!(report["skipped"], 0);
}
