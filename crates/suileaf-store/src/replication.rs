//! Ordered local outbox and authenticated revision frames. A revision is
//! encrypted under its object key. Its metadata and the grant must also be
//! encrypted by the sync/backup transport before leaving the device.
use anyhow::{Context, Result, anyhow, ensure};
use hmac::{Hmac, Mac};
use rusqlite::{OptionalExtension, params};
use sha2::Sha256;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    Vault, domain_key, keys,
    record::{MAX_DATA, MAX_WIRE, Record, valid_id, valid_kind},
};

const MAX_SYNC: usize = 128 * 1024 * 1024;
const WIRE: &[u8] = b"SLV1";

impl Vault {
    pub fn sync_seal(&self, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
        ensure!(plain.len() <= MAX_SYNC, "sync payload too large");
        keys::seal(
            &domain_key(&self.master, b"suileaf/transport/1"),
            aad,
            plain,
        )
    }

    pub fn sync_open(&self, aad: &[u8], cipher: &[u8]) -> Result<Vec<u8>> {
        ensure!(cipher.len() <= MAX_SYNC + 44, "sync payload too large");
        let mut plain = keys::open(
            &domain_key(&self.master, b"suileaf/transport/1"),
            aad,
            cipher,
        )?;
        Ok(std::mem::take(&mut *plain))
    }

    fn tag(&self, scope: &[u8], message: &[u8]) -> Result<Hmac<Sha256>> {
        let key = domain_key(&self.master, scope);
        let mut mac = Hmac::<Sha256>::new_from_slice(&key[..])
            .map_err(|_| anyhow!("MAC initialization failed"))?;
        mac.update(message);
        Ok(mac)
    }

    pub fn sync_address(&self, plain: &[u8]) -> Result<String> {
        Ok(hex::encode(
            self.tag(b"suileaf/address/1", plain)?
                .finalize()
                .into_bytes(),
        ))
    }

    pub fn checkpoint(&self, scope: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM local WHERE name=?1",
                [format!("cursor/{scope}")],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_checkpoint(&mut self, scope: &str, id: &str) -> Result<()> {
        self.write_checkpoint(scope, id)
    }

    fn write_checkpoint(&self, scope: &str, id: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO local(name,value) VALUES(?1,?2)
             ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            params![format!("cursor/{scope}"), id],
        )?;
        Ok(())
    }

    /// Sequence numbers never have gaps. Changes are appended and never
    /// physically deleted, even for trashed records.
    pub fn revision_tail(&self) -> Result<(usize, Option<String>)> {
        Ok(self
            .conn
            .query_row(
                "SELECT seq,rev FROM changes ORDER BY seq DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, Some(r.get(1)?))),
            )
            .optional()?
            .unwrap_or_default())
    }

    fn ids(&self, sql: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn revisions(&self) -> Result<Vec<String>> {
        self.ids("SELECT rev FROM changes ORDER BY seq")
    }

    pub fn pending(&self) -> Result<Vec<String>> {
        self.ids("SELECT rev FROM changes WHERE pending=1 ORDER BY seq")
    }

    pub fn pending_count(&self) -> Result<usize> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM changes WHERE pending=1", [], |row| {
                row.get(0)
            })?)
    }

    pub fn queue_all(&mut self) -> Result<()> {
        let tx = self.write()?;
        tx.execute("UPDATE changes SET pending=1 WHERE pending=0", [])?;
        tx.execute("DELETE FROM local WHERE name GLOB 'cursor/*'", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Clearing an already acknowledged ID is safe. Unknown IDs abort the batch.
    pub fn ack(&mut self, revs: &[String]) -> Result<()> {
        self.acknowledge(revs, None)
    }

    /// Acknowledgements and the replay checkpoint must survive a crash together.
    pub fn ack_with_checkpoint(
        &mut self,
        revs: &[String],
        scope: &str,
        cursor: &str,
    ) -> Result<()> {
        self.acknowledge(revs, Some((scope, cursor)))
    }

    fn acknowledge(&self, revs: &[String], checkpoint: Option<(&str, &str)>) -> Result<()> {
        let tx = self.write()?;
        {
            let mut stmt = tx.prepare_cached("UPDATE changes SET pending=0 WHERE rev=?1")?;
            for rev in revs {
                ensure!(stmt.execute([rev])? == 1, "no such revision to acknowledge");
            }
        }
        if let Some((scope, cursor)) = checkpoint {
            self.write_checkpoint(scope, cursor)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn export_revision(&self, rev: &str) -> Result<Vec<u8>> {
        self.read(|| {
            let metadata = serde_json::to_vec(&self.revision(rev)?)?;
            let payload = self.ciphertext(rev)?;
            ensure!(
                metadata.len() + payload.len() + 40 <= MAX_WIRE,
                "revision too large"
            );
            let mut out = Vec::with_capacity(metadata.len() + payload.len() + 40);
            out.extend_from_slice(WIRE);
            out.extend_from_slice(&u32::try_from(metadata.len())?.to_be_bytes());
            out.extend_from_slice(&metadata);
            out.extend_from_slice(&payload);
            let tag = self
                .tag(b"suileaf/revision/1", &out)?
                .finalize()
                .into_bytes();
            out.extend_from_slice(&tag);
            Ok(out)
        })
    }

    fn replay(&self, rev: &str, frame: &[u8]) -> Result<()> {
        ensure!(
            (84..=MAX_WIRE).contains(&frame.len()) && frame.starts_with(WIRE),
            "invalid revision frame"
        );
        let (bytes, mac) = frame.split_at(frame.len() - 32);
        self.tag(b"suileaf/revision/1", bytes)?
            .verify_slice(mac)
            .map_err(|_| anyhow!("revision authentication failed"))?;
        let size = u32::from_be_bytes(bytes[4..8].try_into()?) as usize;
        ensure!(
            size <= 513 * 1024 && size <= bytes.len() - 8,
            "invalid revision metadata size"
        );
        let (metadata, payload) = bytes[8..].split_at(size);
        ensure!(
            (44..=MAX_DATA + 44).contains(&payload.len()),
            "invalid revision data size"
        );
        let record: Record =
            serde_json::from_slice(metadata).map_err(|_| anyhow!("invalid revision metadata"))?;
        let meta = &record.meta;
        ensure!(
            valid_id(&meta.id)
                && valid_kind(&meta.kind)
                && meta.rev == rev
                && Uuid::parse_str(rev)?.to_string() == rev,
            "invalid revision identity"
        );
        if let Some(existing) = self
            .conn
            .query_row("SELECT meta FROM changes WHERE rev=?1", [rev], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        {
            // Superseded key envelopes must never overwrite the current access
            // policy. Only the immutable body and identity can be compared.
            ensure!(
                meta == &serde_json::from_str::<crate::record::Meta>(&existing)?
                    && self.ciphertext(rev)? == payload,
                "conflicting duplicate revision"
            );
            return Ok(());
        }
        let known: Option<String> = self
            .conn
            .query_row(
                "SELECT kind FROM changes WHERE id=?1 LIMIT 1",
                [&meta.id],
                |r| r.get(0),
            )
            .optional()?;
        ensure!(
            known.as_ref().is_none_or(|kind| kind == &meta.kind),
            "inconsistent record kind"
        );
        ensure!(
            meta.parents.windows(2).all(|w| w[0] < w[1]),
            "invalid revision parents"
        );
        for parent in &meta.parents {
            let root = self.revision(parent).context("missing revision ancestor")?;
            ensure!(
                root.meta.id == meta.id && root.meta.kind == meta.kind,
                "invalid revision parent"
            );
        }
        ensure!(
            meta.links.iter().all(|(owner, child)| valid_id(owner)
                && valid_id(child)
                && (owner == &meta.id || child == &meta.id)
                && owner != child),
            "invalid ownership links"
        );
        self.insert(&record, payload, false)
    }

    /// Import an isolated revision after its parents. For cross-device sync,
    /// prefer apply_batch so a partially applied lock chain is never visible.
    pub fn apply_revision(&mut self, rev: &str, bytes: &[u8]) -> Result<()> {
        let tx = self.write()?;
        self.replay(rev, bytes)?;
        tx.commit()?;
        Ok(())
    }

    /// All I/O of this iterator must use staged local bytes. No network waits.
    pub fn apply_batch(
        &mut self,
        items: impl Iterator<Item = Result<(String, Zeroizing<Vec<u8>>)>>,
    ) -> Result<()> {
        let tx = self.write()?;
        for item in items {
            let (rev, data) = item?;
            self.replay(&rev, &data)?;
        }
        tx.commit()?;
        Ok(())
    }
}
