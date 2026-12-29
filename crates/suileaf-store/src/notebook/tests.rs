use crate::Vault;
use anyhow::Result;
use serde_json::{Value, json};
use tempfile::tempdir;
use zeroize::Zeroizing;

const PW: &str = "fixture vault pass";
const PRIVATE: &str = "fixture note pass";
const SENTINEL: &str = "hidden-fixture-title-7839";

fn rev(item: &Value) -> &str {
    item["rev"].as_str().expect("revision or conflict token")
}

fn transfer(from: &Vault, to: &mut Vault) -> Result<()> {
    to.apply_batch(from.revisions()?.into_iter().map(|id| {
        let frame = Zeroizing::new(from.export_revision(&id)?);
        Ok((id, frame))
    }))
}

#[test]
fn notebook_creation_pins_an_implicit_group_and_rejects_ambiguous_paths() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    for path in ["", "..", "a/../b", "a//b", "a\nb", "a\u{0000}b", "a\\b"] {
        assert!(vault.create_notebook(path).is_err());
    }
    assert!(vault.pending()?.is_empty());
    let note = vault.put(
        "entry",
        "note",
        None,
        &json!({"path":"日记/春","body":"文"}),
        None,
    )?;
    let book = vault.create_notebook("日记/春")?;
    assert_eq!(book["kind"], "notebook");
    assert_eq!(book["path"], "日记/春");
    assert_ne!(book["id"], note["id"]);
    assert_eq!(vault.get("entry", None)?, note);
    assert!(vault.create_notebook("日记/春").is_err());
    assert_eq!(vault.pending()?, [rev(&note), rev(&book)]);
    assert_eq!(vault.list_kind("notebook")?.len(), 1);
    Ok(())
}

#[test]
fn stale_notebook_moves_and_destination_collisions_cannot_change_any_record() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let book = vault.create_notebook("src")?;
    vault.create_notebook("dst")?;
    vault.put("child", "note", None, &json!({"path":"src/nested"}), None)?;
    vault.put("note", "note", None, &json!({"path":"notes"}), None)?;
    vault.put("table", "table", None, &json!({"path":"tables"}), None)?;
    let before = (vault.list()?, vault.pending()?);
    for dest in ["src", "src/inside", "dst", "notes", "tables"] {
        assert!(vault.rename_notebook("src", dest, rev(&book)).is_err());
    }
    assert!(vault.rename_notebook("src", "next", "stale").is_err());
    assert_eq!((vault.list()?, vault.pending()?), before);

    // Fail the second write after a successful insert inside the same transaction.
    vault.conn.execute_batch(
        "CREATE TEMP TABLE attempts(n INTEGER);
         CREATE TEMP TRIGGER fail_notebook_batch BEFORE INSERT ON changes BEGIN
           INSERT INTO attempts VALUES (1);
           SELECT CASE WHEN (SELECT count(*) FROM attempts) > 1
             THEN RAISE(ABORT, 'synthetic write failure') END;
         END;",
    )?;
    assert!(vault.rename_notebook("src", "next", rev(&book)).is_err());
    assert_eq!((vault.list()?, vault.pending()?), before);
    vault
        .conn
        .execute_batch("DROP TRIGGER fail_notebook_batch; DROP TABLE attempts;")?;
    vault.rename_notebook("src", "next", rev(&book))?;
    assert_eq!(vault.get("child", None)?["path"], "next/nested");
    Ok(())
}

#[test]
fn notebook_move_updates_descendants_and_counts_inaccessible_records_without_disclosing_paths()
-> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let book = a.create_notebook("日记")?;
    let nested = a.create_notebook("日记/春")?;
    a.put(
        "note",
        "note",
        None,
        &json!({"path":"日记","body":"雾"}),
        None,
    )?;
    a.put(
        "table",
        "table",
        None,
        &json!({"path":"日记/春/月表","title":"收支"}),
        None,
    )?;
    let adjacent = a.put(
        "same_prefix",
        "note",
        None,
        &json!({"path":"日记本/春"}),
        None,
    )?;
    let locked = a.put(
        "private",
        "note",
        None,
        &json!({"path":"日记/春","title":SENTINEL}),
        Some(PRIVATE),
    )?;
    a.put(
        "other",
        "note",
        None,
        &json!({"path":"别处"}),
        Some(PRIVATE),
    )?;
    let deleted = a.put("gone", "note", None, &json!({"path":"日记"}), None)?;
    a.delete("gone", rev(&deleted), None)?;
    let tombstone = a.metadata("gone")?;
    let fork = a.put(
        "fork",
        "note",
        None,
        &json!({"path":"日记","body":"中"}),
        None,
    )?;
    transfer(&a, &mut b)?;
    a.put(
        "fork",
        "note",
        Some(rev(&fork)),
        &json!({"path":"日记","body":"左"}),
        None,
    )?;
    b.put(
        "fork",
        "note",
        Some(rev(&fork)),
        &json!({"path":"日记","body":"右"}),
        None,
    )?;
    transfer(&b, &mut a)?;
    let conflicts = a.conflicts()?;
    let pending = a.pending_count()?;
    let moved = a.rename_notebook("日记", "归档/日记", rev(&book))?;
    assert_eq!(moved["id"], book["id"]);
    assert_eq!(moved["kind"], "notebook");
    assert_eq!(moved["path"], "归档/日记");
    assert_ne!(rev(&moved), rev(&book));
    assert_eq!(moved["skippedLocked"], 2);
    assert_eq!(moved["skippedConflicts"], 1);
    assert_eq!(moved["skippedDeleted"], 1);
    assert!(!moved.to_string().contains(SENTINEL));
    assert_eq!(a.pending_count()?, pending + 4);
    let child = a.get(nested["id"].as_str().unwrap(), None)?;
    assert_eq!(child["path"], "归档/日记/春");
    assert_ne!(rev(&child), rev(&nested));
    assert_eq!(a.get("note", None)?["path"], "归档/日记");
    assert_eq!(a.get("note", None)?["body"], "雾");
    assert_eq!(a.get("table", None)?["path"], "归档/日记/春/月表");
    assert_eq!(a.get("same_prefix", None)?, adjacent);
    assert_eq!(a.get("private", Some(PRIVATE))?, locked);
    assert_eq!(a.metadata("gone")?, tombstone);
    assert_eq!(a.conflicts()?, conflicts);
    Ok(())
}

#[test]
fn divergent_notebook_renames_keep_both_candidate_paths_on_each_device() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let book = a.create_notebook("before")?;
    let id = book["id"].as_str().unwrap();
    transfer(&a, &mut b)?;
    let left = a.rename_notebook("before", "left", rev(&book))?;
    let right = b.rename_notebook("before", "right", rev(&book))?;
    transfer(&a, &mut b)?;
    transfer(&b, &mut a)?;
    for peer in [&mut a, &mut b] {
        assert_eq!(peer.reconcile()?, 0);
        let conflicts = peer.conflicts()?;
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0]["id"], id);
        let choices = conflicts[0]["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 2);
        for candidate in [&left, &right] {
            assert!(choices.iter().any(|entry| rev(entry) == rev(candidate)));
            assert_eq!(
                peer.get_revision(id, rev(candidate), None)?["path"],
                candidate["path"]
            );
        }
    }
    Ok(())
}

#[test]
fn offline_creation_of_same_path_converges_without_reusing_an_old_identity() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let left = a.create_notebook(" 工作 / 随笔 ")?;
    let right = b.create_notebook("工作/随笔")?;
    let id = left["id"].as_str().unwrap();
    assert_eq!(left["id"], right["id"]);
    assert_ne!(rev(&left), rev(&right));
    assert_eq!(left["path"], "工作/随笔");
    transfer(&b, &mut a)?;
    let conflict = a.conflicts()?.pop().unwrap();
    assert_eq!(conflict["choices"].as_array().unwrap().len(), 2);
    assert!(a.create_notebook("工作/随笔").is_err());
    let kept = a.resolve(id, rev(&conflict), rev(&left), None)?;
    let moved = a.rename_notebook("工作/随笔", "随笔", rev(&kept))?;
    let replacement = a.create_notebook("工作/随笔")?;
    assert_ne!(replacement["id"], moved["id"]);
    assert!(a.restore(id, rev(&moved), rev(&kept), None).is_err());
    transfer(&a, &mut b)?;
    assert_eq!(b.list_kind("notebook")?, a.list_kind("notebook")?);
    assert!(b.conflicts()?.is_empty());
    assert_eq!(b.history(id, None)?.len(), 4);
    Ok(())
}

#[test]
fn protected_group_labels_and_invalid_remote_paths_are_rejected_atomically() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    a.create_notebook("first")?;
    let book = a.create_notebook("second")?;
    let id = book["id"].as_str().unwrap();
    assert!(a.protect(id, rev(&book), None, Some(PRIVATE)).is_err());
    assert_eq!(a.get(id, None)?, book);

    // Simulate an authenticated but incompatible producer. The invalid path
    // must abort the entire remote batch, including the valid first notebook.
    let item = a.revision(rev(&book))?;
    let ring = item.authenticated(&a, None)?;
    let malformed = crate::keys::seal(
        ring.key(&item.meta.epoch)?,
        &serde_json::to_vec(&item.meta)?,
        br#"{"path":"../../bad"}"#,
    )?;
    a.conn.execute(
        "UPDATE changes SET payload=?1 WHERE rev=?2",
        rusqlite::params![malformed, rev(&book)],
    )?;
    assert!(transfer(&a, &mut b).is_err());
    assert_eq!(b.revision_tail()?, (0, None));
    Ok(())
}

#[test]
fn notebook_icons_sync_and_concurrent_edits_require_resolution() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let nested = a.create_notebook("工作/记录")?;
    let book = a.set_notebook_icon("工作", None, Some("📘"))?;
    assert_eq!(a.pending_count()?, 2);
    transfer(&a, &mut b)?;
    let id = book["id"].as_str().unwrap();
    assert_eq!(b.get(id, None)?, book);
    let left = a.set_notebook_icon("工作", Some(rev(&book)), Some("🧑🏽‍🎨"))?;
    let right = b.set_notebook_icon("工作", Some(rev(&book)), None)?;
    transfer(&b, &mut a)?;
    assert_eq!(a.reconcile()?, 0);
    assert!(a.set_notebook_icon("工作", None, Some("🎨")).is_err());
    assert!(
        a.set_notebook_icon("工作", Some(rev(&right)), None)
            .is_err()
    );
    let conflict = a.conflicts()?.pop().unwrap();
    let kept = a.resolve(id, rev(&conflict), rev(&left), None)?;
    assert_eq!(kept["icon"], "🧑🏽‍🎨");
    transfer(&a, &mut b)?;
    assert_eq!(b.get(id, None)?, kept);
    assert_eq!(b.get(nested["id"].as_str().unwrap(), None)?, nested);
    Ok(())
}

#[test]
fn notebook_icon_failures_leave_no_phantom_directory_or_revision() -> Result<()> {
    let root = tempdir()?;
    let (mut vault, _) = Vault::create(root.path(), PW)?;
    let note = vault.put("n", "note", None, &json!({"path":"日期"}), None)?;
    let pending = vault.pending()?;
    for icon in ["", "../icon.svg", "📖\n", "📙\u{202e}", &"📖".repeat(33)] {
        assert!(vault.set_notebook_icon("日期", None, Some(icon)).is_err());
    }
    vault.conn.execute_batch(
        "CREATE TEMP TRIGGER fail_icon BEFORE INSERT ON changes BEGIN
          SELECT RAISE(ABORT, 'synthetic write failure'); END;",
    )?;
    assert!(vault.set_notebook_icon("日期", None, Some("📖")).is_err());
    assert!(vault.list_kind("notebook")?.is_empty());
    assert_eq!(vault.pending()?, pending);
    vault.conn.execute_batch("DROP TRIGGER fail_icon;")?;
    vault.delete("n", rev(&note), None)?;
    assert!(vault.set_notebook_icon("日期", None, Some("📖")).is_err());
    assert!(vault.list_kind("notebook")?.is_empty());
    Ok(())
}

#[test]
fn implicit_icons_do_not_recreate_hidden_imported_ancestor_paths() -> Result<()> {
    let root = tempdir()?;
    let (mut vault, _) = Vault::create(root.path(), PW)?;
    vault.put(
        "parent",
        "note",
        None,
        &json!({
            "title":SENTINEL, "path":"旧库", "siyuanId":"one"
        }),
        Some(PRIVATE),
    )?;
    vault.import_new(std::iter::once(Ok(
        json!({"id":"child", "kind":"note", "data":{
            "title":"可读条目","path":format!("旧库/{SENTINEL}"), "notebook":{"name":"旧库"},
            "siyuanId":"two", "parentId":"parent"
        }}),
    )))?;
    let stale_path = format!("旧库/{SENTINEL}");
    assert!(
        vault
            .set_notebook_icon(&stale_path, None, Some("🪴"))
            .is_err()
    );
    let book = vault.set_notebook_icon("旧库", None, Some("🪴"))?;
    assert_eq!(book["path"], "旧库");
    Ok(())
}
