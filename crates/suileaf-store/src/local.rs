//! Device-only admission. Backup, sync and export only serialize the portable
//! header and revisions. Automatic admission is deliberately outside both.
mod files;
#[cfg(test)]
mod tests;

use rusqlite::OptionalExtension;
use std::{fs, path::Path, sync::Arc};

use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{Header, Vault, keys, lock};

const INITIAL: &[u8; 4] = b"SLI1";
const ALLOW: &[u8; 4] = b"SLA1";
const PREFIX: usize = 36;
const LEN: usize = PREFIX + 32;
const PERMIT: &str = "access/permit";

/// Locked hints are for choosing an entry screen only. Every admission path
/// verifies the actual header, content key, session and database identity.
#[derive(Default)]
pub struct AccessMode {
    pub vault_id: Option<String>,
    pub auto_open: bool,
    pub has_password: bool,
    pub can_restore: bool,
}

fn grant(header: &Header, tag: &[u8; 4], secret: &keys::Key) -> Result<Zeroizing<Vec<u8>>> {
    let mut token = Zeroizing::new(Vec::with_capacity(LEN));
    token.extend_from_slice(tag);
    token.extend_from_slice(&Sha256::digest(header.encode()?));
    token.extend_from_slice(&secret[..]);
    Ok(token)
}

fn bound(header: &Header, token: &[u8]) -> Result<()> {
    ensure!(
        token.len() == LEN
            && (token.starts_with(INITIAL) || token.starts_with(ALLOW))
            && token[4..PREFIX] == Sha256::digest(header.encode()?)[..],
        "local authorization does not match this vault"
    );
    Ok(())
}

fn open_secret(dir: &Path, header: &Header, token: &[u8]) -> Result<keys::Key> {
    bound(header, token)?;
    let mut secret = Zeroizing::new([0; 32]);
    secret.copy_from_slice(&token[PREFIX..]);
    if token.starts_with(INITIAL) {
        return header.unlock(&Zeroizing::new(hex::encode(&secret[..])));
    }
    let slot = files::read(&dir.join("device"))?.context("missing device access envelope")?;
    let opened = keys::open(&secret, &token[..PREFIX], &slot)?;
    ensure!(opened.len() == 32, "invalid access envelope");
    let mut key = Zeroizing::new([0; 32]);
    key.copy_from_slice(&opened);
    header.verify(&key)?;
    Ok(key)
}

pub(super) fn create_grant(dir: &Path, token: &[u8]) -> Result<()> {
    for item in fs::read_dir(dir)? {
        ensure!(
            item?.file_name() == ".vault.lock",
            "unrecognized local vault"
        );
    }
    files::publish(dir, token)
}

fn fingerprint(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn receipt(token: &[u8], slot: &[u8]) -> String {
    format!("{}/{}", fingerprint(token), fingerprint(slot))
}

impl Vault {
    pub fn locked_mode(dir: &Path) -> AccessMode {
        let mut mode = AccessMode {
            has_password: Self::exists(dir),
            ..AccessMode::default()
        };
        if let Ok(header) = Header::read(dir) {
            mode.vault_id = Some(header.id.clone());
            if let Ok(Some(token)) = files::read(dir)
                && bound(&header, &token).is_ok()
            {
                mode.has_password = !token.starts_with(INITIAL);
                mode.auto_open =
                    !mode.has_password || matches!(files::read(&dir.join("device")), Ok(Some(_)));
            }
        }
        mode
    }

    /// Existing password vaults without an explicit grant are left closed.
    pub fn open_local(path: &Path) -> Result<Option<Self>> {
        if !Self::exists(path) {
            let secret = keys::random_key()?;
            let pass = Zeroizing::new(hex::encode(&secret[..]));
            let (header, master, code) = Header::create(&pass)?;
            drop(Zeroizing::new(code));
            let token = grant(&header, INITIAL, &secret)?;
            let mut vault = Self::initialize_mode(path, header, master, Some(&token))?;
            vault.local_initial = true;
            return Ok(Some(vault));
        }
        Self::open_existing_local(path)
    }

    /// Never initialize a missing vault, including after a failed move.
    /// Missing device authorization leaves an existing vault closed.
    pub fn open_existing_local(path: &Path) -> Result<Option<Self>> {
        let (dir, lease) = lock(path)?;
        let header = Header::read(&dir)?;
        let Some(token) = files::read(&dir)? else {
            return Ok(None);
        };
        let master = open_secret(&dir, &header, &token)?;
        let mut vault = Self::connect(dir, lease, master, header.id, false)?;
        ensure!(
            files::read(&vault.dir)?.as_deref() == Some(&*token),
            "device access changed while opening"
        );
        vault.check_permit(&token)?;
        vault.local_initial = token.starts_with(INITIAL);
        Ok(Some(vault))
    }

    fn check_permit(&self, token: &[u8]) -> Result<()> {
        if token.starts_with(ALLOW) {
            let slot =
                files::read(&self.dir.join("device"))?.context("missing device access envelope")?;
            let accepted: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM local WHERE name=? AND value=?)",
                (PERMIT, receipt(token, &slot)),
                |row| row.get(0),
            )?;
            ensure!(accepted, "revoked local access");
        }
        Ok(())
    }

    pub fn has_password(&self) -> bool {
        !self.local_initial
    }

    pub fn access_mode(&self) -> Result<AccessMode> {
        let auto_open = files::read(&self.dir).ok().flatten().is_some_and(|token| {
            token.starts_with(INITIAL) == self.local_initial
                && self
                    .current_header()
                    .and_then(|header| bound(&header, &token))
                    .is_ok()
                && self.check_permit(&token).is_ok()
        });
        Ok(AccessMode {
            vault_id: Some(self.identity.clone()),
            has_password: self.has_password(),
            auto_open,
            can_restore: auto_open && self.pristine()?,
        })
    }

    /// Validate the same local capability again before uncovering a session
    /// which could not be closed because it contains an unsaved draft.
    pub fn verify_local(&self) -> Result<()> {
        let token = files::read(&self.dir)?.context("device access is disabled")?;
        ensure!(
            token.starts_with(INITIAL) == self.local_initial,
            "local mode changed"
        );
        self.check_permit(&token)?;
        let header = self.current_header()?;
        let key = open_secret(&self.dir, &header, &token)?;
        header.verify(&key)
    }

    pub fn enroll_password(&mut self, new: &str) -> Result<Zeroizing<String>> {
        ensure!(self.local_initial, "password already configured");
        let tx = self.write()?;
        self.verify_local()?;
        let token = files::read(&self.dir)?.context("missing device access")?;
        let mut header = self.current_header()?;
        bound(&header, &token)?;
        ensure!(token.starts_with(INITIAL), "local mode changed");
        let code = header.enroll(new, &self.master)?;
        // Do not remove the sole working credential before a durable password
        // header exists. The old token cannot authenticate the new header.
        header.save(&self.dir, true)?;
        tx.commit()?;
        self.local_initial = false;
        files::revoke(&self.dir, &token)?;
        Ok(code)
    }

    pub fn allow_local(&mut self, password: &str) -> Result<()> {
        ensure!(self.has_password(), "password required");
        let tx = self.write()?;
        let header = self.current_header()?;
        let _verified = header.unlock(password)?;
        if files::read(&self.dir)?.is_some() {
            self.verify_local()?;
            return Ok(());
        }
        let secret = keys::random_key()?;
        let token = grant(&header, ALLOW, &secret)?;
        let slot = keys::seal(&secret, &token[..PREFIX], &self.master[..])?;
        let device = self.dir.join("device");
        // No reuse after revocation, even if a stale pair of files is replayed.
        tx.execute(
            "INSERT OR REPLACE INTO local(name,value) VALUES(?,?)",
            (PERMIT, receipt(&token, &slot)),
        )?;
        files::publish(&device, &slot)?;
        if let Err(e) = files::publish(&self.dir, &token) {
            files::revoke(&device, &slot)?;
            return Err(e);
        }
        if let Err(e) = tx.commit() {
            files::revoke(&self.dir, &token)?;
            files::revoke(&device, &slot)?;
            return Err(e.into());
        }
        Ok(())
    }

    pub fn require_password(&mut self, password: &str) -> Result<()> {
        ensure!(self.has_password(), "password required");
        self.verify_password(password)?;
        self.revoke_before_rotation()
    }

    /// Remove only this vault's grant. A damaged or foreign file is preserved.
    pub(super) fn revoke_before_rotation(&self) -> Result<()> {
        let previous: Option<String> = self
            .conn
            .query_row("SELECT value FROM local WHERE name=?", [PERMIT], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(receipt) = previous else {
            return Ok(());
        };
        // Revoke the database receipt even if one or both files went missing.
        // An old copy reappearing later must never re-enable admission.
        self.conn
            .execute("DELETE FROM local WHERE name=?", [PERMIT])?;
        let (outside, inside) = receipt.split_once('/').context("invalid permit receipt")?;
        let device = self.dir.join("device");
        for (key, digest) in [(&self.dir, outside), (&device, inside)] {
            if let Some(bytes) = files::read(key)? {
                ensure!(
                    fingerprint(&bytes) == digest,
                    "unrecognized local access file"
                );
                files::revoke(key, &bytes)?;
            }
        }
        Ok(())
    }

    fn pristine(&self) -> Result<bool> {
        if !self.local_initial {
            return Ok(false);
        }
        let empty: bool = self.conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM changes) AND NOT EXISTS(SELECT 1 FROM local)",
            [],
            |row| row.get(0),
        )?;
        Ok(empty)
    }

    /// Called only by explicit empty-vault restoration. Keep the complete
    /// original, with its credential, even if the subsequent restore fails.
    pub fn park_empty(session: &mut Option<Self>) -> Result<()> {
        Self::park_with(session, files::move_empty)
    }

    fn park_with(
        session: &mut Option<Self>,
        move_dir: impl FnOnce(&Path, &Path) -> Result<()>,
    ) -> Result<()> {
        let vault = session.as_ref().context("missing session")?;
        ensure!(Arc::strong_count(&vault.lease) == 1, "vault still in use");
        vault.verify_local()?;
        ensure!(vault.pristine()?, "vault is not empty");
        let token = files::read(&vault.dir)?.context("missing local access")?;
        let dir = vault.dir.clone();
        let root = dir.parent().context("missing parent directory")?;
        // Acquire the Windows handoff before making any additional copies.
        #[cfg(windows)]
        let lease = crate::lock_move(&dir)?;
        let keep = tempfile::Builder::new()
            .prefix(".empty-")
            .tempdir_in(root)?
            // Never recursively erase an unexpected late arrival on failure.
            .keep();
        let target = keep.join(dir.file_name().context("missing directory name")?);
        let identity = vault.current_header()?.encode()?;
        files::publish(&target, &token)?;
        vault.verify_local()?;
        ensure!(
            files::read(&dir)?.as_deref() == Some(&*token),
            "local access changed"
        );
        ensure!(
            vault.current_header()?.encode()? == identity,
            "vault changed"
        );
        // Hold the lease through the move. Only release SQLite once the other
        // writes have succeeded. On failure reauthenticate the same original,
        // or leave the caller closed if the move was already committed.
        #[cfg(not(windows))]
        let lease = Arc::clone(&vault.lease);
        drop(session.take());
        if let Err(err) = move_dir(&dir, &target) {
            drop(lease);
            if Header::read(&dir)
                .and_then(|h| h.encode())
                .is_ok_and(|h| h == identity)
            {
                *session = Self::open_existing_local(&dir).ok().flatten().filter(|v| {
                    v.local_initial
                        && v.current_header()
                            .and_then(|h| h.encode())
                            .is_ok_and(|h| h == identity)
                });
            }
            return Err(err);
        }
        if Header::read(&target)?.encode()? != identity {
            bail!("parked directory changed")
        }
        files::revoke(&dir, &token)?;
        drop(lease);
        Ok(())
    }
}
