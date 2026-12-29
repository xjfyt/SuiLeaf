//! Vault-level regressions. Every test owns an isolated directory, including its peers.

use std::fs;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tempfile::tempdir;

use super::{DB, Vault};

const PW: &str = "test vault 🍃";
const PRIVATE: &str = "test entry 🔑";
const SENTINEL: &str = "fixture-不应出现在文件或列表中-73b2";

fn rev(value: &Value) -> &str {
    value["rev"].as_str().expect("revision or conflict token")
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

fn transfer(from: &Vault, to: &mut Vault) -> Result<()> {
    for id in from.revisions()? {
        let change = from.export_revision(&id)?;
        to.apply_revision(&id, &change)?;
    }
    Ok(())
}

#[test]
fn vault_lease_rotation_and_recovery_preserve_encrypted_content() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, recovery) = Vault::create(dir.path(), PW)?;
    assert!(Vault::exists(dir.path()));
    let item = vault.put("demo", "note", None, &json!({"body": SENTINEL}), None)?;
    vault.set_local("settings", &json!({"private":SENTINEL}))?;
    let worker = vault.fork()?;
    let header = vault.header()?;
    assert!(vault.change_password("incorrect", "replacement").is_err());
    assert!(vault.header()? == header);
    vault.change_password(PW, "replacement")?;
    assert!(worker.verify_password(PW).is_err());
    worker.verify_password("replacement")?;
    drop(vault);
    assert!(Vault::open(dir.path(), "replacement").is_err());
    drop(worker);

    let db = fs::read(dir.path().join(DB))?;
    assert!(!db.starts_with(b"SQLite format 3\0"));
    for file in fs::read_dir(dir.path())? {
        let bytes = fs::read(file?.path())?;
        for secret in [PW, recovery.as_str(), SENTINEL, "replacement"] {
            assert!(!contains(&bytes, secret));
        }
    }
    assert!(Vault::open(dir.path(), PW).is_err());
    let old = fs::read(dir.path().join("vault.key"))?;
    assert!(Vault::recover(dir.path(), "not the recovery code", "reset password").is_err());
    assert!(fs::read(dir.path().join("vault.key"))? == old);
    let restored = Vault::recover(dir.path(), &recovery, "reset password")?;
    assert_eq!(rev(&restored.get("demo", None)?), rev(&item));
    drop(restored);
    assert!(Vault::open(dir.path(), "replacement").is_err());
    let reopened = Vault::open(dir.path(), "reset password")?;
    assert_eq!(reopened.get("demo", None)?["body"], SENTINEL);
    assert_eq!(reopened.pending()?.len(), 1);
    assert_eq!(
        reopened.get_local("settings")?.unwrap()["private"],
        SENTINEL
    );
    Ok(())
}

#[test]
fn damaged_database_or_failed_bootstrap_cannot_replace_originals() -> Result<()> {
    let dir = tempdir()?;
    let (vault, code) = Vault::create(dir.path(), PW)?;
    let header = vault.header()?;
    drop(vault);
    let target = dir.path().join("new_device");
    assert!(Vault::bootstrap(&target, "incorrect", &header).is_err());
    assert!(!target.exists());
    let damaged = b"simulated damaged database";
    fs::write(dir.path().join(DB), damaged)?;
    assert!(Vault::recover(dir.path(), &code, "new password").is_err());
    assert!(Vault::bootstrap(dir.path(), PW, &header).is_err());
    assert!(fs::read(dir.path().join("vault.key"))? == header);
    assert_eq!(fs::read(dir.path().join(DB))?, damaged);
    Ok(())
}

#[test]
fn stale_writes_batch_ack_and_trash_use_revision_identity() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let mut other = vault.fork()?;
    let body =
        json!({"body":"a","id":"fake","kind":"row","rev":"old","locked":true,"deleted":true});
    for bad in ["", "../bad", "/a", "d.e", &"x".repeat(129)] {
        assert!(vault.put(bad, "note", None, &body, None).is_err());
    }
    let a = vault.put("doc", "note", None, &body, None)?;
    assert_eq!(a["id"], "doc");
    assert_eq!(a["kind"], "note");
    assert_ne!(rev(&a), "old");
    assert_eq!(a["locked"], false);
    assert_eq!(a["deleted"], false);
    let sending = vault.pending()?;
    let b = other.put("doc", "note", Some(rev(&a)), &json!({"body":"b"}), None)?;
    assert!(
        vault
            .put("doc", "note", Some(rev(&a)), &body, None)
            .is_err()
    );
    assert!(vault.put("doc", "note", None, &body, None).is_err());
    assert!(vault.put("doc", "row", Some(rev(&b)), &body, None).is_err());
    assert!(vault.delete("doc", rev(&a), None).is_err());
    let invalid = [sending[0].clone(), "absent".to_owned()];
    assert!(
        vault
            .ack_with_checkpoint(&invalid, "cloud", "broken")
            .is_err()
    );
    assert_eq!(other.pending_count()?, 2);
    assert_eq!(other.checkpoint("cloud")?, None);
    vault.ack_with_checkpoint(&sending, "cloud", "first")?;
    assert_eq!(other.checkpoint("cloud")?.as_deref(), Some("first"));
    vault.ack(&sending)?;
    assert_eq!(vault.pending()?, [rev(&b)]);
    vault.delete("doc", rev(&b), None)?;
    let tombstone = vault.list()?.pop().unwrap();
    assert_eq!(tombstone["deleted"], true);
    assert!(tombstone.get("body").is_none());
    assert!(vault.restore("doc", rev(&b), "", None).is_err());
    let undeleted = vault.restore("doc", rev(&tombstone), "", None)?;
    assert_eq!(undeleted["body"], "b");
    assert_ne!(rev(&undeleted), rev(&b));
    let past = vault.restore("doc", rev(&undeleted), rev(&a), None)?;
    assert_eq!(past["body"], "a");
    assert_ne!(rev(&past), rev(&a));
    assert_eq!(other.get("doc", None)?["body"], "a");
    assert_eq!(other.pending_count()?, 4);
    Ok(())
}

#[test]
fn failed_import_rolls_back_data_and_outbox_together() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let entry = |id: &str| json!({"id":id, "kind":"note","data":{"body":"sample"}});
    let items = [Ok(entry("first")), Err(anyhow!("synthetic I/O failure"))];
    assert!(vault.import_new(items.into_iter()).is_err());
    assert!(vault.list()?.is_empty());
    assert!(vault.pending()?.is_empty());
    let items = [Ok(entry("first")), Ok(entry("second"))];
    assert!(vault.import_new(items.into_iter())?.is_empty());
    let changed = json!({"id":"first","kind":"note","data":{"body":"do not overwrite"}});
    let repeat = [Ok(changed), Ok(entry("second"))];
    assert_eq!(vault.import_new(repeat.into_iter())?, ["first", "second"]);
    assert_eq!(vault.get("first", None)?["body"], "sample");
    assert_eq!(vault.pending_count()?, 2);
    assert_eq!(vault.list()?.len(), 2);
    Ok(())
}

#[test]
fn protection_covers_history_attachments_and_linked_rows() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let asset = vault.put(
        "photo",
        "asset",
        None,
        &json!({"name":"image.png","base64":"YWJj"}),
        None,
    )?;
    assert!(vault.list()?[0].get("base64").is_none());
    let note = vault.put(
        "n",
        "note",
        None,
        &json!({"title":SENTINEL,"body":"![图](asset://photo)"}),
        None,
    )?;
    let row = vault.put(
        "row1",
        "row",
        None,
        &json!({"noteId":"n","tableId":"ledger","amount":"1.20"}),
        None,
    )?;
    let protected = vault.protect("n", rev(&note), None, Some(PRIVATE))?;
    assert_eq!(protected["locked"], true);
    let visible = vault.list()?;
    assert_eq!(visible.len(), 3);
    for value in visible {
        assert_eq!(value["locked"], true);
        for field in ["body", "title", "name", "base64", "amount", "noteId"] {
            assert!(!value.as_object().unwrap().contains_key(field));
        }
    }
    for (id, original) in [("n", note), ("photo", asset), ("row1", row)] {
        assert!(vault.get(id, None).is_err());
        assert!(vault.get_revision(id, rev(&original), None).is_err());
        assert!(vault.history(id, None).is_err());
        assert_eq!(vault.get(id, Some(PRIVATE))?["locked"], true);
    }
    let before = vault.pending()?;
    assert!(
        vault
            .protect("n", rev(&protected), Some("wrong"), None)
            .is_err()
    );
    assert_eq!(vault.pending()?, before);
    assert_eq!(vault.get("photo", Some(PRIVATE))?["base64"], "YWJj");
    assert_eq!(vault.get("row1", Some(PRIVATE))?["amount"], "1.20");
    Ok(())
}

#[test]
fn relock_after_sync_cannot_be_undone_by_replaying_old_changes() -> Result<()> {
    let root = tempdir()?;
    let (mut vault, recovery) = Vault::create(&root.path().join("primary"), PW)?;
    let mut peer = Vault::bootstrap_recovery(
        &root.path().join("peer"),
        &recovery,
        "new password",
        &vault.header()?,
    )?;
    let original = vault.put("n", "note", None, &json!({"body":SENTINEL}), None)?;
    let old = vault.export_revision(rev(&original))?;
    transfer(&vault, &mut peer)?;
    assert_eq!(peer.get("n", None)?["body"], SENTINEL);

    let locked = vault.protect("n", rev(&original), None, Some(PRIVATE))?;
    peer.apply_revision(rev(&locked), &vault.export_revision(rev(&locked))?)?;
    assert!(peer.get_revision("n", rev(&original), None).is_err());
    let rotated = vault.protect("n", rev(&locked), Some(PRIVATE), Some("changed password"))?;
    peer.apply_revision(rev(&rotated), &vault.export_revision(rev(&rotated))?)?;
    peer.apply_revision(rev(&original), &old)?;
    assert!(peer.history("n", None).is_err());
    assert!(
        peer.get_revision("n", rev(&original), Some(PRIVATE))
            .is_err()
    );
    assert!(peer.get("n", Some("new password")).is_err());
    assert_eq!(
        peer.get_revision("n", rev(&original), Some("changed password"))?["body"],
        SENTINEL
    );
    let plain = peer.protect("n", rev(&rotated), Some("changed password"), None)?;
    assert_eq!(plain["locked"], false);
    assert_eq!(peer.get("n", None)?["body"], SENTINEL);
    Ok(())
}

#[test]
fn concurrent_changes_merge_once_and_do_not_sync_local_preferences() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    a.set_local("s3", &json!({"secret":SENTINEL}))?;
    let base = a.put("n", "note", None, &json!({"body":"春\n夏\n秋\n"}), None)?;
    let left = a.put(
        "n",
        "note",
        Some(rev(&base)),
        &json!({"body":"春日\n夏\n秋\n"}),
        None,
    )?;
    let bytes = a.export_revision(rev(&left))?;
    assert!(b.apply_revision(rev(&left), &bytes).is_err());
    assert!(b.revisions()?.is_empty());
    let mut sync = a.sync_seal(b"revision/a", SENTINEL.as_bytes())?;
    assert!(!contains(&sync, SENTINEL));
    assert_eq!(&b.sync_open(b"revision/a", &sync)?[..], SENTINEL.as_bytes());
    assert!(b.sync_open(b"revision/b", &sync).is_err());
    *sync.last_mut().unwrap() ^= 1;
    assert!(b.sync_open(b"revision/a", &sync).is_err());
    let root_change = a.export_revision(rev(&base))?;
    b.apply_revision(rev(&base), &root_change)?;
    assert!(b.get_local("s3")?.is_none());
    assert_eq!(b.pending_count()?, 0);
    b.put(
        "n",
        "note",
        Some(rev(&base)),
        &json!({"body":"春\n夏\n秋夜\n"}),
        None,
    )?;
    b.apply_revision(rev(&left), &bytes)?;
    assert_eq!(b.reconcile()?, 1);
    assert_eq!(b.get("n", None)?["body"], "春日\n夏\n秋夜\n");
    b.apply_revision(rev(&left), &bytes)?;
    assert_eq!(b.reconcile()?, 0);
    transfer(&b, &mut a)?;
    assert_eq!(a.reconcile()?, 0);
    assert!(a.conflicts()?.is_empty());
    assert_eq!(rev(&a.get("n", None)?), rev(&b.get("n", None)?));
    Ok(())
}

#[test]
fn three_payment_edits_require_a_current_token_and_an_explicit_choice() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let mut c = Vault::bootstrap(&root.path().join("c"), PW, &a.header()?)?;
    let data = |amount: &str| json!({"amount":amount, "tableId":"ledger", "memo":SENTINEL});
    let base = a.put("r", "row", None, &data("3.00"), None)?;
    transfer(&a, &mut b)?;
    transfer(&a, &mut c)?;
    a.put("r", "row", Some(rev(&base)), &data("4.00"), None)?;
    let chosen = b.put("r", "row", Some(rev(&base)), &data("5.00"), None)?;
    c.put("r", "row", Some(rev(&base)), &data("6.00"), None)?;
    transfer(&b, &mut a)?;
    assert_eq!(a.reconcile()?, 0);
    let first = a.conflicts()?.pop().unwrap();
    assert_eq!(first["choices"].as_array().unwrap().len(), 2);
    transfer(&c, &mut a)?;
    let conflict = a.conflicts()?.pop().unwrap();
    assert!(!conflict.to_string().contains(SENTINEL));
    assert_eq!(conflict["choices"].as_array().unwrap().len(), 3);
    assert_ne!(rev(&conflict), rev(&first));
    assert!(a.resolve("r", rev(&first), rev(&chosen), None).is_err());
    assert!(a.resolve("r", rev(&conflict), rev(&base), None).is_err());
    let resolution = a.resolve("r", rev(&conflict), rev(&chosen), None)?;
    assert_eq!(resolution["amount"], "5.00");
    assert_ne!(rev(&resolution), rev(&chosen));
    assert!(a.conflicts()?.is_empty());
    assert_eq!(a.list()?.len(), 1);
    transfer(&a, &mut b)?;
    assert!(b.conflicts()?.is_empty());
    assert_eq!(b.get("r", None)?["amount"], "5.00");
    Ok(())
}

#[test]
fn concurrent_trash_and_edit_keep_both_candidates_and_reject_cross_object_restore() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let note = a.put("n", "note", None, &json!({"body":"old"}), None)?;
    let unrelated = a.put("other", "note", None, &json!({"body":"unrelated"}), None)?;
    transfer(&a, &mut b)?;
    a.delete("n", rev(&note), None)?;
    let tombstone = a.metadata("n")?;
    assert!(
        a.restore("n", rev(&tombstone), rev(&unrelated), None)
            .is_err()
    );
    assert!(a.get_revision("n", rev(&unrelated), None).is_err());
    let b_edit = b.put(
        "n",
        "note",
        Some(rev(&note)),
        &json!({"body":"changed"}),
        None,
    )?;
    transfer(&b, &mut a)?;
    assert_eq!(a.reconcile()?, 0);
    let conflict = a.conflicts()?.pop().unwrap();
    assert!(
        conflict["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["deleted"] == true)
    );
    assert_eq!(a.get_revision("n", rev(&b_edit), None)?["body"], "changed");
    assert!(
        a.put(
            "n",
            "note",
            Some(rev(&b_edit)),
            &json!({"body":"stale"}),
            None
        )
        .is_err()
    );
    transfer(&a, &mut b)?;
    let deleted = b.resolve("n", rev(&conflict), rev(&tombstone), None)?;
    assert_eq!(deleted["deleted"], true);
    assert_eq!(b.restore("n", rev(&deleted), "", None)?["body"], "old");
    let kept = a.resolve("n", rev(&conflict), rev(&b_edit), None)?;
    assert_eq!(kept["body"], "changed");
    assert!(a.get_revision("n", rev(&tombstone), None)?["deleted"] == true);
    Ok(())
}

#[test]
fn shared_attachment_blocks_protection_even_if_only_historical_reference_remains() -> Result<()> {
    let root = tempdir()?;
    let (mut vault, _) = Vault::create(root.path(), PW)?;
    vault.put(
        "z",
        "asset",
        None,
        &json!({"name":"fixture.txt","base64":"YWJj"}),
        None,
    )?;
    let data = json!({"body":"[附件](asset://z)"});
    let a = vault.put("a", "note", None, &data, None)?;
    vault.put("b", "note", None, &data, None)?;
    let next = vault.put(
        "a",
        "note",
        Some(rev(&a)),
        &json!({"body":"已移除引用"}),
        None,
    )?;
    let before = vault.revisions()?;
    assert!(vault.protect("a", rev(&next), None, Some(PRIVATE)).is_err());
    assert_eq!(vault.revisions()?, before);
    assert_eq!(vault.pending()?, before);
    assert_eq!(vault.get("a", None)?["locked"], false);
    assert_eq!(
        vault.get_revision("a", rev(&a), None)?["body"],
        data["body"]
    );
    assert_eq!(vault.get("z", None)?["base64"], "YWJj");
    Ok(())
}

#[test]
fn offline_child_of_a_newly_locked_owner_is_hidden_across_all_read_paths() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let note = a.put("n", "note", None, &json!({"body":"fixture"}), None)?;
    transfer(&a, &mut b)?;
    let locked = a.protect("n", rev(&note), None, Some(PRIVATE))?;
    let row = b.put(
        "r",
        "row",
        None,
        &json!({"noteId":"n","tableId":"ledger","memo":SENTINEL}),
        None,
    )?;
    transfer(&b, &mut a)?;
    for items in [a.list()?, a.list_kind("row")?, a.overview()?] {
        let r = items.iter().find(|r| r["id"] == "r").unwrap();
        assert_eq!(r["locked"], true);
        assert!(r.get("memo").is_none());
    }
    assert!(a.history("r", None).is_err());
    assert!(a.get("r", None).is_err());
    assert!(a.get_revision("r", rev(&row), None).is_err());
    assert!(a.delete("r", rev(&row), None).is_err());
    assert_eq!(a.get("r", Some(PRIVATE))?["memo"], SENTINEL);
    a.protect("n", rev(&locked), Some(PRIVATE), Some("rotated"))?;
    assert!(a.get("r", Some(PRIVATE)).is_err());
    assert_eq!(a.get("r", Some("rotated"))?["memo"], SENTINEL);
    Ok(())
}

#[test]
fn canceled_or_tampered_sync_page_rolls_back_all_records() -> Result<()> {
    use zeroize::Zeroizing;
    let root = tempdir()?;
    let (mut source, _) = Vault::create(&root.path().join("source"), PW)?;
    let mut copy = Vault::bootstrap(&root.path().join("copy"), PW, &source.header()?)?;
    let a = source.put("a", "note", None, &json!({"body":"a"}), None)?;
    let b = source.put("b", "note", None, &json!({"body":"b"}), None)?;
    let frame = |item: &Value| -> Result<(String, Zeroizing<Vec<u8>>)> {
        Ok((
            rev(item).to_string(),
            Zeroizing::new(source.export_revision(rev(item))?),
        ))
    };
    assert!(
        copy.apply_batch([frame(&a), Err(anyhow!("canceled"))].into_iter())
            .is_err()
    );
    assert!(copy.list()?.is_empty());
    let mut tampered = frame(&b)?;
    tampered.1[8] ^= 1;
    assert!(
        copy.apply_batch([frame(&a), Ok(tampered)].into_iter())
            .is_err()
    );
    assert_eq!(copy.revision_tail()?, (0, None));
    copy.apply_batch([frame(&a), frame(&b)].into_iter())?;
    assert_eq!(copy.revision_tail()?, (2, Some(rev(&b).to_string())));
    assert_eq!(copy.pending_count()?, 0);
    Ok(())
}

#[test]
fn resolving_a_plain_sibling_requires_both_private_heads_and_a_final_password() -> Result<()> {
    use std::collections::HashMap;

    const OTHER: &str = "second fixture lock";
    const FINAL: &str = "new fixture lock";
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let mut c = Vault::bootstrap(&root.path().join("c"), PW, &a.header()?)?;
    let initial = a.put("n", "note", None, &json!({"body":"first"}), None)?;
    transfer(&a, &mut b)?;
    transfer(&a, &mut c)?;
    let left = a.protect("n", rev(&initial), None, Some(PRIVATE))?;
    let right = b.protect("n", rev(&initial), None, Some(OTHER))?;
    let plain = c.put(
        "n",
        "note",
        Some(rev(&initial)),
        &json!({"body":SENTINEL}),
        None,
    )?;
    transfer(&b, &mut a)?;
    transfer(&c, &mut a)?;
    let conflict = a.metadata("n")?;
    assert_eq!(conflict["choices"].as_array().unwrap().len(), 3);
    let before = (a.revisions()?, a.pending()?);
    let token = rev(&conflict);
    let chosen = rev(&plain);
    assert!(a.get_revision("n", chosen, Some(PRIVATE)).is_err());
    assert!(a.resolve("n", token, chosen, Some(PRIVATE)).is_err());

    // A credential for one candidate can be supplied as the fallback. A wrong
    // explicit entry must still fail even if the fallback would have worked.
    let mut codes = HashMap::from([(rev(&right).to_owned(), OTHER.to_owned())]);
    assert!(
        a.get_revision_with_passwords("n", chosen, None, &codes)
            .is_err()
    );
    assert!(
        a.resolve_with_passwords("n", token, chosen, Some(FINAL), &codes)
            .is_err()
    );
    let preview = a.get_revision_with_passwords("n", chosen, Some(PRIVATE), &codes)?;
    assert_eq!(preview["body"], SENTINEL);
    codes.insert(rev(&left).to_owned(), "incorrect".to_owned());
    assert!(
        a.get_revision_with_passwords("n", chosen, Some(PRIVATE), &codes)
            .is_err()
    );
    assert!(
        a.resolve_with_passwords("n", token, chosen, Some(PRIVATE), &codes)
            .is_err()
    );
    codes.insert(rev(&left).to_owned(), PRIVATE.to_owned());
    assert!(
        a.resolve_with_passwords("n", token, chosen, None, &codes)
            .is_err()
    );
    assert_eq!(a.metadata("n")?, conflict);
    assert_eq!((a.revisions()?, a.pending()?), before);

    let saved = a.resolve_with_passwords("n", token, chosen, Some(FINAL), &codes)?;
    assert_eq!(saved["locked"], true);
    assert_eq!(saved["body"], SENTINEL);
    assert!(a.conflicts()?.is_empty());
    for old in [None, Some(PRIVATE), Some(OTHER)] {
        assert!(a.history("n", old).is_err());
        assert!(a.get_revision("n", chosen, old).is_err());
    }
    let history = a.history("n", Some(FINAL))?;
    assert_eq!(history.len(), 5);
    assert!(history.iter().all(|entry| entry["locked"] == true));
    assert_eq!(
        a.get_revision("n", rev(&initial), Some(FINAL))?["body"],
        "first"
    );
    Ok(())
}

#[test]
fn attachment_resolution_also_checks_every_protected_owner_candidate() -> Result<()> {
    use std::collections::HashMap;

    const OTHER: &str = "peer attachment lock";
    const FINAL: &str = "chosen family lock";
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PW)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PW, &a.header()?)?;
    let pic = a.put(
        "pic",
        "asset",
        None,
        &json!({"name":"fixture.png","base64":"YWJj"}),
        None,
    )?;
    let note = a.put(
        "n",
        "note",
        None,
        &json!({"body":"![图](asset://pic)"}),
        None,
    )?;
    transfer(&a, &mut b)?;
    let owner_a = a.protect("n", rev(&note), None, Some(PRIVATE))?;
    let owner_b = b.protect("n", rev(&note), None, Some(OTHER))?;
    let pic_a = a.metadata("pic")?;
    let pic_b = b.metadata("pic")?;
    transfer(&b, &mut a)?;
    let conflicts = a.conflicts()?;
    assert_eq!(conflicts.len(), 2);
    let note_conflict = conflicts.iter().find(|v| v["id"] == "n").unwrap();
    assert!(note_conflict.get("ownerChoices").is_none());
    let attachment = conflicts.iter().find(|v| v["id"] == "pic").unwrap();
    let owners = attachment["ownerChoices"].as_array().unwrap();
    assert_eq!(owners.len(), 2);
    for owner in [&owner_a, &owner_b] {
        assert!(owners.contains(&json!({
            "id":"n", "kind":"note", "rev":rev(owner), "locked":true, "deleted":false
        })));
    }
    assert!(
        !conflicts
            .iter()
            .any(|v| v.to_string().contains("fixture.png"))
    );
    assert!(!conflicts.iter().any(|v| v.to_string().contains("asset://")));
    let before = (a.revisions()?, a.pending()?);
    let pic_conflict = a.metadata("pic")?;
    let chosen = rev(&pic_b);
    let mut codes = HashMap::from([
        (rev(&pic_a).to_owned(), PRIVATE.to_owned()),
        (rev(&pic_b).to_owned(), OTHER.to_owned()),
        (rev(&owner_a).to_owned(), PRIVATE.to_owned()),
    ]);
    // Both attachment credentials are valid but a protected owner is missing.
    assert!(
        a.get_revision_with_passwords("pic", chosen, Some(FINAL), &codes)
            .is_err()
    );
    assert!(
        a.resolve_with_passwords("pic", rev(&pic_conflict), chosen, Some(FINAL), &codes)
            .is_err()
    );
    assert_eq!(a.conflicts()?, conflicts);
    assert_eq!((a.revisions()?, a.pending()?), before);

    codes.insert(rev(&owner_b).to_owned(), OTHER.to_owned());
    let preview = a.get_revision_with_passwords("pic", chosen, Some(FINAL), &codes)?;
    assert_eq!(preview["base64"], "YWJj");
    let kept = a.resolve_with_passwords("pic", rev(&pic_conflict), chosen, Some(FINAL), &codes)?;
    assert_eq!(kept["locked"], true);
    let remaining = a.conflicts()?;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], "n");
    codes.remove(rev(&pic_a));
    codes.remove(rev(&pic_b));
    // The settled attachment and the final note must agree on the new password.
    assert!(
        a.resolve_with_passwords("n", rev(&remaining[0]), rev(&owner_a), Some(OTHER), &codes)
            .is_err()
    );
    assert_eq!(a.conflicts()?, remaining);
    a.resolve_with_passwords("n", rev(&remaining[0]), rev(&owner_a), Some(FINAL), &codes)?;
    assert!(a.conflicts()?.is_empty());
    for id in ["n", "pic"] {
        assert!(a.history(id, Some(PRIVATE)).is_err());
        assert!(a.history(id, Some(OTHER)).is_err());
        assert_eq!(a.history(id, Some(FINAL))?.len(), 4);
    }
    assert_eq!(
        a.get_revision("pic", rev(&pic), Some(FINAL))?["base64"],
        "YWJj"
    );
    Ok(())
}
