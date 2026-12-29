//! SuiLeaf v1. An authenticated, append-only change log on a single S3
//! namespace. Run these blocking APIs on a worker with its own Vault::fork.
//! Only the head is mutable. No user filenames, plaintext records or
//! credentials belong in object keys, return values, logs or error messages.
#![forbid(unsafe_code)]

mod diagnostics;
mod log;
mod s3;
#[cfg(test)]
mod tests;

use diagnostics::Issue;
pub use diagnostics::failure_message;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use suileaf_store::Vault;

const ROOT: &str = "head";
const HEAD_LIMIT: usize = 32 * 1024;
const PROBE: &str = "probe/conditional";
const MAX_ATTEMPTS: usize = 4;

struct Object {
    bytes: Vec<u8>,
    etag: String,
}

static NEVER_CANCELLED: AtomicBool = AtomicBool::new(false);

trait Remote {
    fn active(&self) -> Result<()> {
        Ok(())
    }

    fn get(&self, key: &str, limit: usize) -> Result<Option<Object>>;
    /// None requires a new object. Some requires the exact current ETag.
    /// A false return always requires a fresh read before publication.
    fn put(&self, key: &str, bytes: &[u8], etag: Option<&str>) -> Result<bool>;

    fn require(&self, key: &str, limit: usize) -> Result<Object> {
        self.get(key, limit)?.context("missing S3 object")
    }
}

/// Validate the endpoint, dedicated namespace and credentials locally.
/// No network traffic is generated and no configuration is persisted.
pub fn validate_config(config: &Value) -> Result<()> {
    s3::S3::validate(config)
}

/// Test conditional creation, replacement, stale writes and read-after-write.
/// Uses only a reserved, recyclable random challenge object. Requires S3
/// read/write access to that key. No document data is sent.
pub fn probe(config: &Value) -> Result<Value> {
    probe_cancellable(config, &NEVER_CANCELLED)
}

/// As [probe], checking cancellation between network requests and retries.
pub fn probe_cancellable(config: &Value, cancel: &AtomicBool) -> Result<Value> {
    ensure!(
        !cancel.load(std::sync::atomic::Ordering::Acquire),
        Issue::Cancel
    );
    verify_conditions(&s3::S3::with_cancel(config, cancel)?).context(Issue::Probe)?;
    Ok(json!({"ok":true, "conditionalWrites":true}))
}

fn challenge() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|_| anyhow!("random source unavailable"))?;
    Ok(bytes)
}

fn verify_conditions(remote: &impl Remote) -> Result<()> {
    const UNSAFE: &str = "S3 failed the conditional write safety check";
    for _ in 0..MAX_ATTEMPTS {
        let initial = match remote.get(PROBE, 32)? {
            Some(obj) => obj,
            None => {
                if !remote.put(PROBE, &challenge()?, None)? {
                    continue;
                }
                remote.require(PROBE, 32)?
            }
        };
        ensure!(initial.bytes.len() == 32, UNSAFE);
        ensure!(!remote.put(PROBE, &challenge()?, None)?, UNSAFE);
        let next = challenge()?;
        if !remote.put(PROBE, &next, Some(&initial.etag))? {
            continue;
        }
        let current = remote.require(PROBE, 32)?;
        if current.bytes != next {
            continue;
        }
        ensure!(current.etag != initial.etag, UNSAFE);
        ensure!(
            !remote.put(PROBE, &challenge()?, Some(&initial.etag))?,
            UNSAFE
        );
        ensure!(remote.require(PROBE, 32)?.bytes == next, UNSAFE);
        return Ok(());
    }
    bail!("S3 capability check busy or inconsistent")
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    /// Only the wrapped vault keys and their public metadata.
    header: String,
    sealed: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Head {
    version: u32,
    vault: String,
    tip: log::Tip,
}

impl Envelope {
    fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= HEAD_LIMIT, "oversized cloud header");
        serde_json::from_slice(bytes).map_err(|_| anyhow!("invalid cloud header"))
    }

    fn aad(header: &str) -> Vec<u8> {
        [b"suileaf/head/1/".as_slice(), header.as_bytes()].concat()
    }

    fn open(&self, vault: &Vault) -> Result<log::Tip> {
        let sealed = STANDARD.decode(&self.sealed)?;
        let clear = vault
            .sync_open(&Self::aad(&self.header), &sealed)
            .context("cloud authentication failed or different vault")?;
        let head: Head =
            serde_json::from_slice(&clear).map_err(|_| anyhow!("invalid cloud head"))?;
        ensure!(
            head.version == 1 && head.vault == vault.vault_id(),
            "unexpected cloud identity"
        );
        head.tip.validate()?;
        Ok(head.tip)
    }

    fn encode(vault: &Vault, header: String, tip: log::Tip) -> Result<Vec<u8>> {
        let head = Head {
            version: 1,
            vault: vault.vault_id().to_string(),
            tip,
        };
        let clear = serde_json::to_vec(&head)?;
        let sealed = STANDARD.encode(vault.sync_seal(&Self::aad(&header), &clear)?);
        let encoded = serde_json::to_vec(&Self { header, sealed })?;
        ensure!(encoded.len() <= HEAD_LIMIT, "oversized cloud header");
        Ok(encoded)
    }
}

/// Pair an empty directory using the password from the first cloud publication.
/// The authenticated root is checked in an isolated temporary vault before
/// creating the requested vault. Call [sync] afterwards to fetch the records.
pub fn bootstrap(dir: &Path, password: &str, config: &Value) -> Result<Vault> {
    let remote = s3::S3::new(config)?;
    pair(dir, password, &remote, &scope(&remote))
}

fn pair(dir: &Path, password: &str, remote: &impl Remote, scope: &str) -> Result<Vault> {
    let object = remote.require(ROOT, HEAD_LIMIT)?;
    let envelope = Envelope::decode(&object.bytes).context(Issue::Authenticate)?;
    let header = STANDARD.decode(&envelope.header)?;
    let origin = {
        let parent = dir
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        let temporary = tempfile::tempdir_in(parent)?;
        let scratch = Vault::bootstrap(&temporary.path().join("verify"), password, &header)?;
        envelope.open(&scratch)?
    };
    let mut vault = Vault::bootstrap(dir, password, &header)?;
    let initial = Cursor {
        origin: Some(origin.address),
        ..Default::default()
    };
    vault.set_checkpoint(scope, &serde_json::to_string(&initial)?)?;
    Ok(vault)
}

/// Reconcile the current vault with an isolated S3 prefix. On errors the
/// queue remains durable, including after an ambiguous network acknowledgment.
/// Retries reconcile by revision identity before uploading any changes.
pub fn sync(vault: &mut Vault, config: &Value) -> Result<Value> {
    sync_cancellable(vault, config, &NEVER_CANCELLED)
}

/// As [sync], with a cancellation check at each request and before applying
/// local changes. The caller owns the flag and the worker's Vault::fork.
/// A request already sent may still reach the server. Retry after unlocking
/// to reconcile such a write and verify its acknowledgment.
pub fn sync_cancellable(vault: &mut Vault, config: &Value, cancel: &AtomicBool) -> Result<Value> {
    ensure!(
        !cancel.load(std::sync::atomic::Ordering::Acquire),
        Issue::Cancel
    );
    let remote = s3::S3::with_cancel(config, cancel)?;
    exchange(vault, &remote, &scope(&remote))
}

fn scope(remote: &s3::S3<'_>) -> String {
    format!("s3-v1-{:x}", Sha256::digest(remote.namespace()))
}

#[derive(Default, Deserialize, Serialize, PartialEq)]
struct Cursor {
    // A newly paired device has seen this head but not yet imported its content.
    origin: Option<String>,
    tip: Option<String>,
    count: usize,
    last: Option<String>,
}

impl Cursor {
    fn offset(&self, revisions: &[String]) -> usize {
        if self.count > 0
            && revisions.get(self.count - 1) == self.last.as_ref()
            && self.last.is_some()
        {
            self.count
        } else {
            0
        }
    }
}

fn receipt(vault: &mut Vault, uploaded: usize, downloaded: usize) -> Result<Value> {
    let pending = vault.pending_count()?;
    Ok(json!({
        "uploaded":uploaded,"downloaded":downloaded,"pending":pending,
        "conflicts":vault.conflict_count()?,"confirmed":pending == 0
    }))
}

fn exchange(vault: &mut Vault, remote: &impl Remote, scope: &str) -> Result<Value> {
    remote.active()?;
    let cursor: Cursor = vault
        .checkpoint(scope)?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()?
        .unwrap_or_default();
    let mut downloaded = 0;
    let mut checked = false;
    for _ in 0..MAX_ATTEMPTS {
        let raw = remote.get(ROOT, HEAD_LIMIT).context(Issue::Read)?;
        remote.active()?;
        let (header, old_tip) = if let Some(object) = &raw {
            let envelope = Envelope::decode(&object.bytes).context(Issue::Authenticate)?;
            let tip = envelope.open(vault).context(Issue::Authenticate)?;
            (envelope.header, Some(tip))
        } else {
            ensure!(
                cursor.tip.is_none() && cursor.origin.is_none(),
                Issue::Missing
            );
            (STANDARD.encode(vault.header()?), None)
        };

        // Idle polling reads only the authenticated head and SQLite metadata.
        let old_address = old_tip.as_ref().map(|tip| tip.address.as_str());
        if old_address.is_some()
            && old_address == cursor.tip.as_deref()
            && cursor.origin.is_none()
            && vault.revision_tail()? == (cursor.count, cursor.last.clone())
            && vault.pending_count()? == 0
        {
            return receipt(vault, 0, downloaded);
        }

        let previous = vault.revisions()?;
        let offset = cursor.offset(&previous);
        // If local history was restored or reordered, read the whole remote log.
        let stop = if offset == cursor.count {
            cursor.tip.as_deref()
        } else {
            None
        };
        let origin = if stop.is_none() {
            cursor.origin.as_deref().or(cursor.tip.as_deref())
        } else {
            None
        };
        let incoming = log::pull(vault, remote, old_address, stop, origin, &previous)
            .context(Issue::Download)?;
        remote.active()?;
        downloaded += incoming.inserted;
        let merged = vault.reconcile()?;
        let revisions = if incoming.inserted > 0 || merged > 0 {
            vault.revisions()?
        } else {
            previous
        };
        let missing: Vec<_> = revisions[offset..]
            .iter()
            .filter(|rev| !incoming.seen.contains(*rev))
            .collect();
        let tip = if old_tip.is_none() || !missing.is_empty() {
            if !checked {
                verify_conditions(remote).context(Issue::Probe)?;
                checked = true;
            }
            let tip = log::push(vault, remote, old_tip, &missing).context(Issue::Upload)?;
            // A concurrent edit or lock change invalidates the export snapshot.
            if vault.revision_tail()? != (revisions.len(), revisions.last().cloned()) {
                continue;
            }
            let body = Envelope::encode(vault, header, tip.clone())?;
            let expected = raw.as_ref().map(|obj| obj.etag.as_str());
            remote.active()?;
            let accepted = remote.put(ROOT, &body, expected).context(Issue::Publish)?;
            if !accepted
                || remote
                    .require(ROOT, HEAD_LIMIT)
                    .context(Issue::Confirm)?
                    .bytes
                    != body
            {
                continue;
            }
            tip
        } else {
            old_tip.context("missing cloud head")?
        };
        // Ack only captured operations, never edits racing with the network.
        remote.active()?;
        let next = Cursor {
            origin: None,
            tip: Some(tip.address),
            count: revisions.len(),
            last: revisions.last().cloned(),
        };
        if next != cursor || offset < revisions.len() {
            vault.ack_with_checkpoint(
                &revisions[offset..],
                scope,
                &serde_json::to_string(&next)?,
            )?;
        }
        return receipt(vault, missing.len(), downloaded);
    }
    bail!(Issue::Concurrent)
}
