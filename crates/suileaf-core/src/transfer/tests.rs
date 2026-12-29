//! 使用单独的临时库和合成导入源验证命令边界。
use super::run;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use suileaf_store::Vault;
use tempfile::tempdir;

fn new_vault(parent: &Path) -> Result<Vault> {
    let (vault, _) = Vault::create(&parent.join("vault"), "synthetic-test-only")?;
    Ok(vault)
}

#[test]
fn changed_source_invalidates_preview_before_any_writes() -> Result<()> {
    let tmp = tempdir()?;
    let mut vault = new_vault(tmp.path())?;
    let root = tmp.path().join("markdown");
    fs::create_dir(&root)?;
    let first = root.join("a.md");
    let last = root.join("z.md");
    fs::write(&first, "# 笔记\n\n第一篇\n")?;
    fs::write(&last, "内容甲")?;
    let preview = json!({"op":"importPreview","path":root,"format":"markdown"});
    let report = run(&mut vault, &preview)?;
    assert_eq!(report["counts"]["notes"], 2);
    let fingerprint = report["fingerprint"].as_str().context("预检缺少指纹")?;
    assert!(!fingerprint.is_empty());
    assert_eq!(run(&mut vault, &preview)?["fingerprint"], fingerprint);
    assert!(!report.to_string().contains("内容甲"));
    assert!(vault.list()?.is_empty());

    // 等长替换最后一篇，在写入第一篇之前就应发现批次发生变化。
    fs::write(&last, "内容乙")?;
    let mut apply =
        json!({"op":"import","path":root,"format":"markdown","fingerprint":fingerprint});
    let pending = vault.pending_count()?;
    assert!(run(&mut vault, &apply).is_err());
    assert!(vault.list()?.is_empty());
    assert_eq!(vault.pending_count()?, pending);

    let updated = run(&mut vault, &preview)?;
    assert_ne!(updated["fingerprint"], fingerprint);
    apply["fingerprint"] = updated["fingerprint"].clone();
    let result = run(&mut vault, &apply)?;
    assert_eq!(result["imported"], 2);
    assert_eq!(result["skipped"], 0);
    assert_eq!(fs::read_to_string(&first)?, "# 笔记\n\n第一篇\n");
    assert_eq!(fs::read_to_string(&last)?, "内容乙");
    Ok(())
}

#[test]
fn replay_preserves_local_changes_and_tombstones() -> Result<()> {
    let tmp = tempdir()?;
    let mut vault = new_vault(tmp.path())?;
    let root = tmp.path().join("markdown");
    fs::create_dir(&root)?;
    fs::write(root.join("first.md"), "相同正文")?;
    fs::write(root.join("second.md"), "相同正文")?;
    let preview = run(
        &mut vault,
        &json!({"op":"importPreview","path":root,"format":"markdown"}),
    )?;
    let request =
        json!({"op":"import","path":root,"format":"markdown","fingerprint":preview["fingerprint"]});
    assert_eq!(run(&mut vault, &request)?["imported"], 2);
    let notes = vault.list()?;
    assert_eq!(notes.len(), 2);
    let id = notes[0]["id"].as_str().context("缺少笔记 ID")?;
    let deleted_id = notes[1]["id"].as_str().context("缺少已删除笔记 ID")?;
    assert_ne!(id, deleted_id);
    let edit = vault.put(
        id,
        "note",
        Some(notes[0]["rev"].as_str().context("缺少修订号")?),
        &json!({"title":"本机编辑","body":"本机改写"}),
        None,
    )?;
    vault.delete(
        deleted_id,
        notes[1]["rev"].as_str().context("缺少修订号")?,
        None,
    )?;
    let pending = vault.pending_count()?;
    let replay = run(&mut vault, &request)?;
    assert_eq!(replay["imported"], 0);
    assert_eq!(replay["skipped"], 2);
    assert_eq!(vault.pending_count()?, pending);
    let current = vault.get(id, None)?;
    assert_eq!(current["rev"], edit["rev"]);
    assert_eq!(current["body"], "本机改写");
    let list = vault.list()?;
    assert_eq!(list.len(), 2);
    assert!(
        list.iter()
            .any(|v| v["id"] == deleted_id && v["deleted"] == true)
    );
    Ok(())
}

#[test]
fn csv_reimport_keeps_distinct_duplicate_lines_only_once() -> Result<()> {
    let tmp = tempdir()?;
    let mut vault = new_vault(tmp.path())?;
    let text = "编码,备注\r\n0007,\"甲,乙\"\r\n0007,\"甲,乙\"\r\n";
    let preview = run(&mut vault, &json!({"op":"csvPreview","text":text}))?;
    assert_eq!(preview["rows"][0], json!({"c1":"0007","c2":"甲,乙"}));
    assert_eq!(preview["rows"][0], preview["rows"][1]);
    assert!(vault.list()?.is_empty());

    let request = json!({"op":"csvImport","title":"示例明细","text":text});
    let first = run(&mut vault, &request)?;
    assert_eq!(first["imported"], 2);
    let table_id = first["table"]["id"].as_str().context("缺少新建表 ID")?;
    let pending = vault.pending_count()?;
    let second = run(&mut vault, &request)?;
    assert_eq!(second["imported"], 0);
    assert_eq!(vault.pending_count()?, pending);
    let equivalent = run(
        &mut vault,
        &json!({"op":"csvImport","title":"示例明细","text":"编码\t备注\n0007\t甲,乙\n0007\t甲,乙\n"}),
    )?;
    assert_eq!(equivalent["imported"], 0);
    assert_eq!(equivalent["table"]["id"], table_id);
    assert_eq!(vault.pending_count()?, pending);
    let stored = vault.list()?;
    assert_eq!(stored.len(), 3);
    let rows: Vec<_> = stored.iter().filter(|v| v["kind"] == "row").collect();
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0]["id"], rows[1]["id"]);
    for row in rows {
        assert_eq!(row["tableId"], table_id);
        assert_eq!(row["c1"], "0007");
        assert_eq!(row["c2"], "甲,乙");
    }
    Ok(())
}

#[test]
fn reject_malformed_batches_and_existing_output_destinations() -> Result<()> {
    let tmp = tempdir()?;
    let mut vault = new_vault(tmp.path())?;
    let pending = vault.pending_count()?;
    for op in ["csvPreview", "csvImport"] {
        for text in [
            Value::Null,
            json!("a,a\n1,2"),
            json!("a,b\n1,2\n3"),
            json!("a\n\"未闭合"),
        ] {
            assert!(run(&mut vault, &json!({"op":op,"text":text,"title":"示例"})).is_err());
        }
    }
    for op in ["importPreview", "import"] {
        let missing = tmp.path().join("missing");
        assert!(
            run(
                &mut vault,
                &json!({"op":op,"path":missing,"format":"markdown"})
            )
            .is_err()
        );
    }
    let folder = tmp.path().join("existing");
    fs::create_dir(&folder)?;
    let file = folder.join("test.suileaf");
    fs::write(&file, b"original bytes")?;
    assert!(run(&mut vault, &json!({"op":"backup","path":file})).is_err());
    assert!(run(&mut vault, &json!({"op":"export","path":folder})).is_err());
    assert_eq!(fs::read(&file)?, b"original bytes");
    assert_eq!(fs::read_dir(&folder)?.count(), 1);
    assert!(vault.list()?.is_empty());
    assert_eq!(vault.pending_count()?, pending);
    Ok(())
}

#[test]
fn truncated_encrypted_staging_rolls_back_whole_batch() -> Result<()> {
    use std::io::{Read, Seek};

    let tmp = tempdir()?;
    let mut vault = new_vault(tmp.path())?;
    let mut staging = super::Staging::new(&vault)?;
    let marker = "never persist this fixture in cleartext";
    for id in ["first", "second"] {
        staging.push(
            &vault,
            json!({
                "id": id, "kind": "note", "data": {"title":"示例", "body": marker}
            }),
        )?;
    }
    let mut bytes = Vec::new();
    staging.file.rewind()?;
    staging.file.read_to_end(&mut bytes)?;
    assert!(
        !bytes
            .windows(marker.len())
            .any(|window| window == marker.as_bytes())
    );

    // Loss of the final authentication byte must not admit the first record.
    staging.file.set_len(bytes.len() as u64 - 1)?;
    let pending = vault.pending_count()?;
    assert!(staging.commit(&mut vault).is_err());
    assert!(vault.list()?.is_empty());
    assert_eq!(vault.pending_count()?, pending);
    Ok(())
}
