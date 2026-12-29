//! The protocol tests never create an HTTP connection. The object store
//! simulates stale writes, broken conditional handling and lost responses.
use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const SCOPE: &str = "test-scope";
const PASSWORD: &str = "fixture-password";
const PRIVATE: &str = "fixture-private";

#[derive(Default)]
struct Memory {
    objects: RefCell<HashMap<String, Object>>,
    sequence: Cell<u64>,
    reads: Cell<usize>,
    stale: Cell<bool>,
    ignore_create: Cell<bool>,
    ignore_match: Cell<bool>,
    lose_receipt: Cell<bool>,
    raced_head: RefCell<Option<Object>>,
    cancel_after_page: Cell<bool>,
    cancel: Cell<bool>,
}

impl Remote for Memory {
    fn active(&self) -> Result<()> {
        ensure!(!self.cancel.get(), "fixture canceled");
        Ok(())
    }
    fn get(&self, key: &str, limit: usize) -> Result<Option<Object>> {
        self.reads.set(self.reads.get() + 1);
        self.objects
            .borrow()
            .get(key)
            .map(|object| {
                ensure!(object.bytes.len() <= limit, "test size exceeded");
                Ok(Object {
                    bytes: object.bytes.clone(),
                    etag: object.etag.clone(),
                })
            })
            .transpose()
    }
    fn put(&self, key: &str, bytes: &[u8], etag: Option<&str>) -> Result<bool> {
        let mut all = self.objects.borrow_mut();
        if key == ROOT
            && let Some(other) = self.raced_head.take()
        {
            all.insert(ROOT.to_string(), other);
        }
        let current = all.get(key).map(|o| o.etag.as_str());
        if current != etag {
            let unsafe_write = if etag.is_some() {
                self.ignore_match.get()
            } else {
                self.ignore_create.get()
            };
            if !unsafe_write {
                return Ok(false);
            }
        }
        self.sequence.set(self.sequence.get() + 1);
        let etag = if self.stale.get() {
            current.unwrap_or("\"0\"").to_owned()
        } else {
            format!("\"{}\"", self.sequence.get())
        };
        all.insert(
            key.into(),
            Object {
                bytes: bytes.to_vec(),
                etag,
            },
        );
        if key == ROOT && self.lose_receipt.replace(false) {
            bail!("simulated lost receipt");
        }
        if key.starts_with("pages/") && self.cancel_after_page.replace(false) {
            self.cancel.set(true);
        }
        Ok(true)
    }
}

#[test]
fn incompatible_conditional_stores_are_blocked() -> Result<()> {
    let remote = Memory::default();
    verify_conditions(&remote)?;
    assert_eq!(remote.objects.borrow().len(), 1);
    for switch in [&remote.ignore_create, &remote.ignore_match, &remote.stale] {
        switch.set(true);
        assert!(verify_conditions(&remote).is_err());
        switch.set(false);
    }
    assert!(remote.objects.borrow().keys().all(|key| key == PROBE));
    Ok(())
}

#[test]
fn retry_after_ambiguous_write_is_idempotent_and_incremental() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut vault, recovery) = Vault::create(dir.path(), PASSWORD)?;
    let remote = Memory::default();
    let note = vault.put(
        "synthetic",
        "note",
        None,
        &json!({"body":"fixture__private_text","title":"fixture-title"}),
        None,
    )?;
    remote.ignore_match.set(true);
    assert!(exchange(&mut vault, &remote, SCOPE).is_err());
    assert!(!remote.objects.borrow().contains_key(ROOT));
    remote.ignore_match.set(false);
    remote.lose_receipt.set(true);
    assert!(exchange(&mut vault, &remote, SCOPE).is_err());
    assert_eq!(vault.pending_count()?, 1);
    let published = remote.sequence.get();
    let receipt = exchange(&mut vault, &remote, SCOPE)?;
    assert_eq!(receipt["pending"], 0);
    assert_eq!(receipt["uploaded"], 0);
    assert_eq!(remote.sequence.get(), published);
    remote.reads.set(0);
    exchange(&mut vault, &remote, SCOPE)?;
    assert_eq!(remote.reads.get(), 1);
    assert_eq!(remote.sequence.get(), published);
    for (key, obj) in remote.objects.borrow().iter() {
        for s in [
            "fixture__private_text",
            "synthetic",
            "fixture-title",
            PASSWORD,
            &recovery,
            note["rev"].as_str().unwrap(),
        ] {
            assert!(!key.contains(s));
            assert!(!obj.bytes.windows(s.len()).any(|w| w == s.as_bytes()));
        }
    }
    // A new prefix needs a complete history even when the queue is empty.
    let second = Memory::default();
    assert_eq!(exchange(&mut vault, &second, "second")?["uploaded"], 1);
    Ok(())
}

#[test]
fn two_devices_keep_both_entries_and_one_amount_conflict() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut first, _) = Vault::create(&dir.path().join("a"), PASSWORD)?;
    let remote = Memory::default();
    let ledger = |n: &str| json!({"tableId":"ledger","amount":n,"currency":"CNY"});
    let row = first.put("same", "row", None, &ledger("12.00"), None)?;
    exchange(&mut first, &remote, SCOPE)?;
    let target = dir.path().join("b");
    assert!(pair(&target, "invalid", &remote, SCOPE).is_err());
    assert!(!target.exists());
    let mut second = pair(&target, PASSWORD, &remote, SCOPE)?;
    let head = remote.objects.borrow_mut().remove(ROOT).unwrap();
    assert!(exchange(&mut second, &remote, SCOPE).is_err());
    remote.objects.borrow_mut().insert(ROOT.into(), head);
    assert_eq!(exchange(&mut second, &remote, SCOPE)?["downloaded"], 1);
    for (peer, id, amount) in [
        (&mut first, "first", "18.00"),
        (&mut second, "second", "23.00"),
    ] {
        peer.put(id, "row", None, &ledger("10.00"), None)?;
        peer.put("same", "row", row["rev"].as_str(), &ledger(amount), None)?;
    }
    // Interleave first's completed publication between second's GET and PUT.
    let old = remote.require(ROOT, HEAD_LIMIT)?;
    exchange(&mut first, &remote, SCOPE)?;
    let committed = remote
        .objects
        .borrow_mut()
        .insert(ROOT.into(), old)
        .unwrap();
    remote.raced_head.replace(Some(committed));
    exchange(&mut second, &remote, SCOPE)?;
    assert_eq!(exchange(&mut first, &remote, SCOPE)?["conflicts"], 1);
    for peer in [&mut first, &mut second] {
        assert_eq!(peer.list()?.len(), 3);
        assert_eq!(peer.conflicts()?.len(), 1);
        assert_eq!(peer.get("first", None)?["amount"], "10.00");
        assert_eq!(peer.get("second", None)?["amount"], "10.00");
    }
    Ok(())
}

#[test]
fn cancellation_tampered_parts_locked_note_and_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut first, _) = Vault::create(&dir.path().join("a"), PASSWORD)?;
    let remote = Memory::default();
    exchange(&mut first, &remote, SCOPE)?;
    let original = remote.require(ROOT, HEAD_LIMIT)?;
    let mut second = pair(&dir.path().join("b"), PASSWORD, &remote, SCOPE)?;
    exchange(&mut second, &remote, SCOPE)?;
    first.put(
        "entry",
        "note",
        None,
        &json!({"body":"not-for-list"}),
        Some(PRIVATE),
    )?;
    let text = "🍃笔记".repeat(240_000);
    first.put("long", "note", None, &json!({"body":text}), None)?;
    remote.cancel_after_page.set(true);
    assert!(exchange(&mut first, &remote, SCOPE).is_err());
    assert_eq!(remote.require(ROOT, HEAD_LIMIT)?.bytes, original.bytes);
    assert_eq!(first.pending_count()?, 2);
    remote.cancel.set(false);
    assert_eq!(exchange(&mut first, &remote, SCOPE)?["uploaded"], 2);
    let part = remote
        .objects
        .borrow()
        .keys()
        .find(|k| k.starts_with("parts/"))
        .unwrap()
        .clone();
    let damage = || {
        remote.objects.borrow_mut().get_mut(&part).unwrap().bytes[10] ^= 1;
    };
    damage();
    assert!(exchange(&mut second, &remote, SCOPE).is_err());
    assert!(second.list()?.is_empty());
    damage();
    exchange(&mut second, &remote, SCOPE)?;
    assert!(second.get("entry", None).is_err());
    assert_eq!(second.get("entry", Some(PRIVATE))?["body"], "not-for-list");
    assert_eq!(second.get("long", None)?["body"], text);
    remote.objects.borrow_mut().insert(ROOT.into(), original);
    assert!(exchange(&mut second, &remote, SCOPE).is_err());
    assert_eq!(second.get("long", None)?["body"], text);
    Ok(())
}

#[test]
fn cloud_header_tampering_or_different_vault_cannot_replace_local_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut a, _) = Vault::create(&dir.path().join("a"), PASSWORD)?;
    let (mut b, _) = Vault::create(&dir.path().join("b"), PASSWORD)?;
    let remote = Memory::default();
    exchange(&mut a, &remote, SCOPE)?;
    let original = remote.require(ROOT, HEAD_LIMIT)?;
    b.put("other", "note", None, &json!({"body":"original"}), None)?;
    assert!(exchange(&mut b, &remote, SCOPE).is_err());
    assert_eq!(remote.require(ROOT, HEAD_LIMIT)?.bytes, original.bytes);
    let mut bad = Envelope::decode(&original.bytes)?;
    bad.header = STANDARD.encode(b.header()?);
    remote.objects.borrow_mut().get_mut(ROOT).unwrap().bytes = serde_json::to_vec(&bad)?;
    let target = dir.path().join("new");
    assert!(pair(&target, PASSWORD, &remote, SCOPE).is_err());
    assert!(!target.exists());
    assert_eq!(b.get("other", None)?["body"], "original");
    Ok(())
}

#[test]
fn failure_messages_never_display_supplied_values() {
    let outer = anyhow!("fixture-secret").context(Issue::Download);
    assert_eq!(
        failure_message(&outer),
        failure_message(&anyhow!(Issue::Download))
    );
    let timeout = anyhow!(Issue::Timeout).context(Issue::Read);
    assert!(failure_message(&timeout).contains("超时"));
    for error in [outer, timeout, anyhow!("fixture-secret")] {
        assert!(!failure_message(&error).contains("fixture-secret"));
    }
}

#[test]
fn already_locked_sessions_do_not_even_open_a_client() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PASSWORD)?;
    let canceled = AtomicBool::new(true);
    let error = sync_cancellable(&mut vault, &Value::Null, &canceled).unwrap_err();
    assert!(failure_message(&error).contains("取消"));
    let error = probe_cancellable(&Value::Null, &canceled).unwrap_err();
    assert!(failure_message(&error).contains("取消"));
    Ok(())
}

#[test]
fn never_publish_more_than_a_new_device_can_recover() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PASSWORD)?;
    let remote = Memory::default();
    exchange(&mut vault, &remote, SCOPE)?;
    let original = remote.require(ROOT, HEAD_LIMIT)?;
    let envelope = Envelope::decode(&original.bytes)?;
    let tip = serde_json::to_value(envelope.open(&vault)?)?;
    vault.put("local", "note", None, &json!({"body":"queued"}), None)?;
    for (field, limit) in [
        ("bytes", 16u64 << 30),
        ("pages", 1_000_000),
        ("changes", 1_000_000),
    ] {
        let mut full = tip.clone();
        full[field] = json!(limit);
        let body = Envelope::encode(
            &vault,
            envelope.header.clone(),
            serde_json::from_value(full)?,
        )?;
        remote.objects.borrow_mut().get_mut(ROOT).unwrap().bytes = body.clone();
        let error = exchange(&mut vault, &remote, SCOPE).unwrap_err();
        assert!(failure_message(&error).contains("恢复上限"));
        assert_eq!(remote.require(ROOT, HEAD_LIMIT)?.bytes, body);
        assert_eq!(vault.pending_count()?, 1);
    }
    Ok(())
}
