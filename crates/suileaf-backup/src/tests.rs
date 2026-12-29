use super::*;
use std::fs;
use tempfile::tempdir;

const PASSWORD: &str = "fixture backup passphrase";
const LOCK: &str = "fixture private note";
const NEW_PASS: &str = "fixture fresh passphrase";

#[test]
fn round_trip_preserves_private_history_tombstones_and_attachments() -> Result<()> {
    let work = tempdir()?;
    let path = |name: &str| work.path().join(name);
    let (mut original, _) = Vault::create(&path("source"), PASSWORD)?;
    let old = original.put("journal", "note", None, &json!({"body":"旧稿🪴"}), None)?;
    let updated = original.put(
        "journal",
        "note",
        old["rev"].as_str(),
        &json!({"title":"合成标题","body":"合成正文"}),
        None,
    )?;
    original.protect(
        "journal",
        updated["rev"].as_str().context("revision")?,
        None,
        Some(LOCK),
    )?;
    let trash = original.put("deleted", "note", None, &json!({"body":"待找回"}), None)?;
    original.delete("deleted", trash["rev"].as_str().context("revision")?, None)?;
    let contents = "QUJD".repeat(280_000); // 大于一帧
    original.put(
        "photo",
        "asset",
        None,
        &json!({"name":"合成附件.bin","base64": contents}),
        None,
    )?;
    original.set_local("local-only", &json!("local-only-value"))?;
    let ids = original.revisions()?;
    original.ack(&ids)?;
    let file = path("encrypted.suileaf");
    assert!(backup(&mut original, &path("source/vault.sqlite3-wal")).is_err());
    let result = backup(&mut original, &file)?;
    assert_eq!(result["revisions"], ids.len());
    let bytes = fs::read(&file)?;
    assert_eq!(result["bytes"], bytes.len());
    for needle in [
        PASSWORD,
        LOCK,
        "旧稿🪴",
        "合成正文",
        "合成附件.bin",
        "local-only-value",
        &ids[0],
        "QUJDQUJDQUJD",
    ] {
        assert!(!bytes.windows(needle.len()).any(|v| v == needle.as_bytes()));
    }
    assert_eq!(original.pending_count()?, 0);
    let mut copy = restore(&file, &path("copy"), PASSWORD)?;
    assert_eq!(copy.vault_id(), original.vault_id());
    assert_eq!(copy.revisions()?, ids);
    assert_eq!(copy.pending_count()?, ids.len());
    assert_eq!(copy.get_local("local-only")?, None);
    assert!(copy.get("journal", None).is_err());
    assert_eq!(copy.get("journal", Some(LOCK))?["body"], "合成正文");
    assert!(
        copy.history("journal", Some(LOCK))?
            .iter()
            .any(|v| v["body"] == "旧稿🪴")
    );
    assert_eq!(copy.get("photo", None)?["base64"], contents);
    let tombstone = copy
        .list()?
        .into_iter()
        .find(|v| v["id"] == "deleted")
        .context("missing")?;
    assert_eq!(tombstone["deleted"], true);
    let recovered = copy.restore(
        "deleted",
        tombstone["rev"].as_str().context("revision")?,
        "",
        None,
    )?;
    assert_eq!(recovered["body"], "待找回");
    Ok(())
}

#[test]
fn recovery_can_open_empty_snapshot_and_replaces_only_local_password() -> Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("empty.suileaf");
    let dest = dir.path().join("copy");
    let (mut original, code) = Vault::create(&dir.path().join("source"), PASSWORD)?;
    backup(&mut original, &file)?;
    assert!(restore_with_recovery(&file, &dest, "wrong code", NEW_PASS).is_err());
    assert!(!dest.exists());
    let copy = restore_with_recovery(&file, &dest, &code, NEW_PASS)?;
    assert!(copy.revisions()?.is_empty());
    drop(copy);
    assert!(Vault::open(&dest, PASSWORD).is_err());
    assert_eq!(
        Vault::open(&dest, NEW_PASS)?.vault_id(),
        original.vault_id()
    );
    assert!(restore(&file, &dir.path().join("second"), PASSWORD).is_ok());
    Ok(())
}

#[test]
fn invalid_password_and_corruption_do_not_publish_or_replace_any_prior_files() -> Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("safe.suileaf");
    let copy = dir.path().join("copy");
    let (mut vault, _) = Vault::create(&dir.path().join("source"), PASSWORD)?;
    vault.put("entry", "note", None, &json!({"body":"Fixture"}), None)?;
    backup(&mut vault, &file)?;
    let bytes = fs::read(&file)?;
    assert!(backup(&mut vault, &file).is_err());
    assert!(restore(&file, &copy, "wrong password").is_err());
    assert!(!copy.exists());
    let malformed = dir.path().join("malformed.suileaf");
    let mut corruptions = vec![bytes[..bytes.len() - 1].to_vec(), vec![0; 7]];
    let mut modified = bytes.clone();
    *modified.last_mut().context("empty")? ^= 1;
    corruptions.push(modified);
    let mut extra = bytes.clone();
    extra.push(0);
    corruptions.push(extra);
    let mut oversized = bytes.clone();
    oversized[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    corruptions.push(oversized);
    let mut second = Vec::new();
    archive::write(&vault, &mut second)?;
    assert_ne!(second, bytes);
    let start = second.len() - 64;
    second[start..].copy_from_slice(&bytes[start..]);
    corruptions.push(second);
    for invalid in corruptions {
        fs::write(&malformed, &invalid)?;
        assert!(restore(&malformed, &copy, PASSWORD).is_err());
        assert_eq!(fs::read(&malformed)?, invalid);
        assert!(!copy.exists());
    }
    assert_eq!(fs::read(file)?, bytes);
    assert_eq!(vault.get("entry", None)?["body"], "Fixture");
    assert!(
        !fs::read_dir(dir.path())?
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".suileaf-"))
    );
    Ok(())
}

#[test]
fn late_files_and_even_empty_directories_win_the_publish_race() -> Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("late.suileaf");
    let target = Target::new(&file)?;
    fs::write(target.staged(), b"staged")?;
    fs::write(&file, b"existing")?;
    assert!(target.publish().is_err());
    assert_eq!(fs::read(&file)?, b"existing");
    let dest = dir.path().join("late-dir");
    let target = Target::new(&dest)?;
    target.make_dir()?;
    fs::write(target.staged().join("marker"), b"staged")?;
    fs::create_dir(&dest)?;
    assert!(target.publish().is_err());
    assert!(!dest.join("marker").exists());
    assert!(Target::new(&dir.path().join("late-dir/../new")).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_at_destination_or_source_is_never_followed() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempdir()?;
    let file = dir.path().join("first");
    let link = dir.path().join("alias");
    symlink(&file, &link)?;
    assert!(Target::new(&link).is_err());
    fs::write(&file, b"existing")?;
    assert!(open_archive(&link).is_err());
    assert_eq!(fs::read(&file)?, b"existing");
    Ok(())
}

#[test]
fn backup_and_restore_preserve_both_candidates_of_a_row_conflict() -> Result<()> {
    let dir = tempdir()?;
    let (mut first, _) = Vault::create(&dir.path().join("first"), PASSWORD)?;
    let mut second = Vault::bootstrap(&dir.path().join("second"), PASSWORD, &first.header()?)?;
    let row = |amount: &str| json!({"tableId":"ledger","amount":amount,"direction":"expense","currency":"CNY","date":"2020-01-02"});
    let base = first.put("row01", "row", None, &row("1.00"), None)?;
    let parent = base["rev"].as_str().context("revision")?;
    second.apply_revision(parent, &first.export_revision(parent)?)?;
    first.put("row01", "row", Some(parent), &row("2.00"), None)?;
    let changed = second.put("row01", "row", Some(parent), &row("3.00"), None)?;
    let rev = changed["rev"].as_str().context("revision")?;
    first.apply_revision(rev, &second.export_revision(rev)?)?;
    let conflicts = first.conflicts()?;
    assert_eq!(conflicts.len(), 1);
    let file = dir.path().join("with-conflicts.suileaf");
    backup(&mut first, &file)?;
    let restored = restore(&file, &dir.path().join("restored"), PASSWORD)?;
    assert_eq!(restored.conflicts()?, conflicts);
    assert_eq!(restored.get_revision("row01", rev, None)?["amount"], "3.00");
    let report = export(&mut first, &dir.path().join("visible"))?;
    assert_eq!(report["conflicts"], 1);
    assert_eq!(report["rows"], 0);
    Ok(())
}

#[test]
fn empty_notebooks_preserve_identity_history_and_logical_paths_only() -> Result<()> {
    let work = tempdir()?;
    let path = |name: &str| work.path().join(name);
    let (mut vault, _) = Vault::create(&path("source"), PASSWORD)?;
    let old = vault.create_notebook("空笔记本/原名")?;
    let id = old["id"].as_str().context("notebook id")?;
    let rev = old["rev"].as_str().context("notebook revision")?;
    let icon = "🧑🏽‍🎨";
    let annotated = vault.set_notebook_icon("空笔记本/原名", Some(rev), Some(icon))?;
    let renamed = vault.rename_notebook(
        "空笔记本/原名",
        "试验组/空本",
        annotated["rev"].as_str().context("icon revision")?,
    )?;
    assert_eq!(renamed["icon"], icon);
    // A logical path may shadow an export filename. It must never become a directory.
    let other = vault.create_notebook("manifest.json/空本")?;
    let removed = vault.create_notebook("已删除的笔记本")?;
    vault.delete(
        removed["id"].as_str().unwrap(),
        removed["rev"].as_str().unwrap(),
        None,
    )?;
    let file = path("books.suileaf");
    let report = backup(&mut vault, &file)?;
    assert_eq!(report["revisions"], 6);
    let bytes = fs::read(&file)?;
    for needle in [
        id,
        icon,
        "空笔记本/原名",
        "试验组/空本",
        "manifest.json/空本",
        "已删除的笔记本",
    ] {
        assert!(!bytes.windows(needle.len()).any(|v| v == needle.as_bytes()));
    }
    let mut restored = restore(&file, &path("restored"), PASSWORD)?;
    assert_eq!(
        restored.list_kind("notebook")?,
        vault.list_kind("notebook")?
    );
    assert_eq!(restored.get_revision(id, rev, None)?["path"], old["path"]);
    assert_eq!(restored.get(id, None)?["path"], renamed["path"]);
    assert!(restored.list_kind("note")?.is_empty());
    let output = path("plaintext");
    let report = export(&mut restored, &output)?;
    assert_eq!(report["notebooks"], 2);
    assert_eq!(report["notes"], 0);
    assert_eq!(report["deleted"], 1);
    assert_eq!(report["unsupported"], 0);
    assert_eq!(report["incomplete"], false);
    let raw = fs::read_to_string(output.join("manifest.json"))?;
    assert!(!raw.contains("已删除的笔记本"));
    assert!(!raw.contains("空笔记本/原名"));
    let manifest: Value = serde_json::from_str(&raw)?;
    assert_eq!(manifest["report"], report);
    let books = manifest["notebooks"]
        .as_array()
        .context("manifest notebooks")?;
    assert_eq!(books.len(), 2);
    assert!(books.contains(&json!({"id":id, "path":renamed["path"], "icon":icon})));
    assert!(books.contains(&json!({"id":other["id"], "path":other["path"]})));
    assert!(!output.join("试验组").exists());
    Ok(())
}

#[test]
fn nested_documents_keep_their_icons_and_do_not_publish_hidden_ancestor_names() -> Result<()> {
    let temp = tempdir()?;
    let path = |name: &str| temp.path().join(name);
    let (mut source, _) = Vault::create(&path("source"), PASSWORD)?;
    let root = source.put(
        "year",
        "note",
        None,
        &json!({"title":"隐私示例年","body":"根文档","path":"日记","icon":"📅"}),
        None,
    )?;
    let month = json!({
        "title":"2月","body":"正文","path":"日记/隐私示例年","icon":"🌱",
        "parentId":"year","siyuanId":"old","notebook":{"name":"日记"}
    });
    let day = json!({
        "title":"29日","body":"正文","path":"日记","sourcePath":"日记/隐私示例年/2月",
        "icon":"🧑‍🌾","sourceIcon":"1f9d1-200d-1f33e","parentId":"month","siyuanId":"new",
        "notebook":{"name":"日记"}
    });
    let imported = [("month", month), ("day", day)];
    let skipped = source.import_new(
        imported
            .into_iter()
            .map(|(id, data)| Ok(json!({"id":id, "kind":"note", "data":data}))),
    )?;
    assert!(skipped.is_empty());
    let read = |dir: &str| -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(
            path(dir).join("manifest.json"),
        )?)?)
    };
    let note = |m: &Value, key: &str| -> Value {
        m["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == key)
            .unwrap()
            .clone()
    };
    let report = export(&mut source, &path("visible"))?;
    assert_eq!(report["incomplete"], false);
    let visible = read("visible")?;
    let month = note(&visible, "month");
    assert_eq!(month["parentId"], "year");
    assert_eq!(month["path"], "日记");
    assert_eq!(month["sourcePath"], "日记/隐私示例年");
    let day = note(&visible, "day");
    assert_eq!(day["parentId"], "month");
    assert_eq!(day["sourcePath"], "日记/隐私示例年/2月");
    assert_eq!(day["icon"], "🧑‍🌾");
    assert_eq!(day["sourceIcon"], "1f9d1-200d-1f33e");

    source.protect(
        "year",
        root["rev"].as_str().context("revision")?,
        None,
        Some(LOCK),
    )?;
    let file = path("copy.suileaf");
    backup(&mut source, &file)?;
    let mut restored = restore(&file, &path("restored"), PASSWORD)?;
    for key in ["day", "month"] {
        assert_eq!(restored.get(key, None)?, source.get(key, None)?);
    }
    assert!(restored.get("year", None).is_err());
    assert_eq!(restored.get("year", Some(LOCK))?["icon"], "📅");
    let report = export(&mut restored, &path("redacted"))?;
    assert_eq!(report["notes"], 2);
    assert_eq!(report["excludedLocked"], 1);
    assert_eq!(report["reducedHierarchy"], 2);
    let redacted = read("redacted")?;
    assert!(!redacted.to_string().contains("隐私示例年"));
    let month = note(&redacted, "month");
    assert!(month.get("parentId").is_none());
    assert_eq!(month["path"], "日记");
    let day = note(&redacted, "day");
    assert_eq!(day["parentId"], "month");
    assert_eq!(day["icon"], "🧑‍🌾");
    assert!(day.get("sourcePath").is_none());
    Ok(())
}
