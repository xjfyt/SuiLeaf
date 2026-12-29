//! A change in protection creates a new random object key. Only the newest
//! envelope is retained on revisions. It authenticates the complete collection
//! of earlier keys, so old ciphertext remains readable after a rotation.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use uuid::{Uuid, Variant};
use zeroize::Zeroizing;

use crate::keys::{self, Key};

const HISTORY_VERSION: &[u8; 4] = b"SLR1";
const ENTRY_BYTES: usize = 16 + 32;
const MAX_EPOCHS: usize = 2_000;
// SLE1 overhead is 44 bytes. A first generation with an empty history is
// still authenticated. 48 bytes per entry gives 64 base64 characters.
const FRAME_BYTES: usize = 44 + HISTORY_VERSION.len();
const MAX_HISTORY: usize = MAX_EPOCHS * 64;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Access {
    pub(crate) locked: bool,
    pub(crate) epoch: String,
    wrapped_key: String,
    history: String,
}

// Each key wipes itself on drop. Never serialize the map or include it in Debug.
pub(crate) struct Ring {
    owner: String,
    keys: BTreeMap<String, Key>,
}

fn check_id(id: &str) -> Result<()> {
    ensure!(
        (1..=128).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
        "invalid record identifier"
    );
    Ok(())
}

fn check_uuid(uuid: Uuid) -> Result<Uuid> {
    ensure!(
        uuid.get_version_num() == 4 && uuid.get_variant() == Variant::RFC4122,
        "invalid key generation"
    );
    Ok(uuid)
}

fn parse_epoch(epoch: &str) -> Result<Uuid> {
    ensure!(epoch.len() == 36, "invalid key generation");
    let uuid = check_uuid(Uuid::parse_str(epoch).context("invalid key generation")?)?;
    ensure!(uuid.to_string() == epoch, "noncanonical key generation");
    Ok(uuid)
}

impl Ring {
    pub(crate) fn key(&self, epoch: &str) -> Result<&Key> {
        self.keys.get(epoch).context("missing key generation")
    }

    fn merge(id: &str, prior: &[&Self]) -> Result<Self> {
        let mut keys = BTreeMap::<String, Key>::new();
        for ring in prior {
            ensure!(ring.owner == id, "different record key history");
            for (epoch, key) in &ring.keys {
                if let Some(existing) = keys.get(epoch) {
                    ensure!(existing == key, "conflicting key generation");
                    continue;
                }
                ensure!(keys.len() < MAX_EPOCHS - 1, "key history limit reached");
                keys.insert(epoch.clone(), key.clone());
            }
        }
        Ok(Self {
            owner: id.to_owned(),
            keys,
        })
    }

    fn encode_history(&self) -> Result<Zeroizing<Vec<u8>>> {
        let size = HISTORY_VERSION.len() + self.keys.len() * ENTRY_BYTES;
        let mut bytes = Zeroizing::new(Vec::with_capacity(size));
        bytes.extend_from_slice(HISTORY_VERSION);
        for (epoch, key) in &self.keys {
            bytes.extend_from_slice(parse_epoch(epoch)?.as_bytes());
            bytes.extend_from_slice(&key[..]);
        }
        Ok(bytes)
    }

    fn decode_history(id: &str, epoch: &str, current: Key, bytes: &[u8]) -> Result<Self> {
        let records = bytes
            .strip_prefix(HISTORY_VERSION)
            .context("unsupported key history version")?;
        let (records, remainder) = records.as_chunks::<ENTRY_BYTES>();
        ensure!(
            remainder.is_empty() && records.len() < MAX_EPOCHS,
            "invalid key history length"
        );
        let mut keys = BTreeMap::from([(epoch.to_owned(), current)]);
        for record in records {
            let uuid = check_uuid(Uuid::from_slice(&record[..16])?)?.to_string();
            ensure!(!keys.contains_key(&uuid), "duplicate key generation");
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(&record[16..]);
            keys.insert(uuid, key);
        }
        Ok(Self {
            owner: id.to_owned(),
            keys,
        })
    }
}

impl Access {
    fn scope(&self, id: &str) -> Vec<u8> {
        format!("suileaf/object/v1/{id}/{}/{}", self.epoch, self.locked).into_bytes()
    }

    fn history_scope(&self, id: &str) -> Vec<u8> {
        let mut aad = self.scope(id);
        aad.extend_from_slice(b"/history/");
        aad.extend_from_slice(self.wrapped_key.as_bytes());
        aad
    }

    /// Merge related branches, keeping a single copy of shared ancestors.
    /// On failure the previous rings and all their ciphertext remain untouched.
    pub(crate) fn create(
        master: &Key,
        id: &str,
        password: Option<&str>,
        prior: &[&Ring],
    ) -> Result<(Self, Ring)> {
        check_id(id)?;
        let mut ring = Ring::merge(id, prior)?;
        let mut access = Self {
            locked: password.is_some(),
            epoch: Uuid::new_v4().to_string(),
            wrapped_key: String::new(),
            history: String::new(),
        };
        ensure!(
            !ring.keys.contains_key(&access.epoch),
            "duplicate key generation"
        );
        let current = keys::random_key()?;
        let scope = access.scope(id);
        let envelope = match password {
            Some(password) => keys::wrap(password, &scope, &current)?,
            None => keys::seal(master, &scope, &current[..])?,
        };
        access.wrapped_key = URL_SAFE_NO_PAD.encode(envelope);
        let history = ring.encode_history()?;
        access.history =
            URL_SAFE_NO_PAD.encode(keys::seal(&current, &access.history_scope(id), &history)?);
        ring.keys.insert(access.epoch.clone(), current);
        Ok((access, ring))
    }

    /// Reject unknown formats, malformed sizes and unbounded input before any
    /// password work. A protected object has no master-key fallback.
    pub(crate) fn unlock(&self, master: &Key, id: &str, password: Option<&str>) -> Result<Ring> {
        check_id(id)?;
        parse_epoch(&self.epoch)?;
        let wrapped_len: usize = if self.locked { 92 } else { 76 };
        ensure!(
            self.wrapped_key.len() == (wrapped_len * 4).div_ceil(3)
                && (64..=MAX_HISTORY).contains(&self.history.len())
                && self.history.len().is_multiple_of(64),
            "invalid access envelope length"
        );
        let envelope = URL_SAFE_NO_PAD
            .decode(&self.wrapped_key)
            .map_err(|_| anyhow!("invalid wrapped object key"))?;
        let history = URL_SAFE_NO_PAD
            .decode(&self.history)
            .map_err(|_| anyhow!("invalid encrypted key history"))?;
        ensure!(
            envelope.len() == wrapped_len
                && history.starts_with(b"SLE1")
                && history.len() >= FRAME_BYTES,
            "invalid access envelope"
        );
        let scope = self.scope(id);
        let current = if self.locked {
            keys::unwrap(
                password.context("record password required")?,
                &scope,
                &envelope,
            )?
        } else {
            let recovered = keys::open(master, &scope, &envelope)?;
            ensure!(recovered.len() == 32, "invalid object key size");
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(&recovered);
            key
        };
        let bytes = keys::open(&current, &self.history_scope(id), &history)?;
        Ring::decode_history(id, &self.epoch, current, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_of_protection_preserve_old_revisions() -> Result<()> {
        let master = keys::random_key()?;
        let id = "note_1";
        let (first, original) = Access::create(&master, id, None, &[])?;
        let (locked, _) = Access::create(&master, id, Some("first"), &[&original])?;
        assert!(locked.unlock(&master, id, None).is_err());
        let unlocked = locked.unlock(&master, id, Some("first"))?;
        let (new, _) = Access::create(&master, id, Some("second"), &[&unlocked])?;
        assert!(new.unlock(&master, id, Some("first")).is_err());
        let recovered = new.unlock(&master, id, Some("second"))?;
        let (plain, _) = Access::create(&master, id, None, &[&recovered])?;
        let decoded: Access = serde_json::from_slice(&serde_json::to_vec(&plain)?)?;
        let all = decoded.unlock(&master, id, None)?;
        assert!(all.key(&first.epoch)? == original.key(&first.epoch)?);
        assert!(all.key(&locked.epoch)? == unlocked.key(&locked.epoch)?);
        assert!(all.key(&new.epoch)? == recovered.key(&new.epoch)?);
        assert!(original.key(&new.epoch).is_err());
        Ok(())
    }

    #[test]
    fn branch_history_rejects_conflicts_and_foreign_records() -> Result<()> {
        let master = keys::random_key()?;
        let (root, ring) = Access::create(&master, "a", None, &[])?;
        let (_, left) = Access::create(&master, "a", None, &[&ring])?;
        let (mut access, mut right) = Access::create(&master, "a", None, &[&ring])?;
        let (_, merged) = Access::create(&master, "a", None, &[&left, &right])?;
        assert_eq!(merged.keys.len(), 4);
        assert!(Access::create(&master, "b", None, &[&left]).is_err());
        assert!(access.unlock(&master, "b", None).is_err());
        assert!(access.unlock(&keys::random_key()?, "a", None).is_err());
        right.keys.insert(root.epoch.clone(), keys::random_key()?);
        assert!(Access::create(&master, "a", None, &[&left, &right]).is_err());
        access.history = root.history;
        assert!(access.unlock(&master, "a", None).is_err());
        access.history = "a".repeat(MAX_HISTORY + 1);
        assert!(access.unlock(&master, "a", None).is_err());
        Ok(())
    }

    #[test]
    fn maximum_history_is_bounded_and_round_trips() -> Result<()> {
        let master = keys::random_key()?;
        let mut ring = Ring::merge("note", &[])?;
        for _ in 1..MAX_EPOCHS {
            ring.keys
                .insert(Uuid::new_v4().to_string(), keys::random_key()?);
        }
        let (last, _) = Access::create(&master, "note", None, &[&ring])?;
        assert!(serde_json::to_vec(&last)?.len() < 128 * 1024);
        let recovered = last.unlock(&master, "note", None)?;
        assert_eq!(recovered.keys.len(), MAX_EPOCHS);
        assert!(Access::create(&master, "note", None, &[&recovered]).is_err());
        Ok(())
    }
}
