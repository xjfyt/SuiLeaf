//! vault.key contains only public format metadata and authenticated envelopes.
//! The vault lock serializes writers, including password changes and recovery.

use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use uuid::Uuid;

use crate::keys::{self, Key};

const FILE_NAME: &str = "vault.key";
const MAX_BYTES: usize = 8192;
const VERSION: u8 = 1;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Header {
    version: u8,
    pub(crate) id: String,
    master: Vec<u8>,
    recovery: Vec<u8>,
    auth: Vec<u8>,
    // Re-read this exact snapshot before replacing a previously opened header.
    #[serde(skip)]
    baseline: RefCell<Option<Vec<u8>>>,
}

fn scope(id: &str, purpose: &str) -> Vec<u8> {
    format!("suileaf/header/{VERSION}/{id}/{purpose}").into_bytes()
}

impl Header {
    pub(crate) fn create(password: &str) -> Result<(Self, Key, String)> {
        let id = Uuid::new_v4().to_string();
        let key = keys::random_key()?;
        let mut code = keys::recovery_code()?;
        let mut header = Self {
            version: VERSION,
            master: keys::wrap(password, &scope(&id, "master"), &key)?,
            recovery: keys::wrap(&code, &scope(&id, "recovery"), &key)?,
            id,
            auth: Vec::new(),
            baseline: RefCell::default(),
        };
        header.auth = keys::seal(&key, &header.binding()?, &[])?;
        Ok((header, key, std::mem::take(&mut *code)))
    }

    fn validate(&self) -> Result<()> {
        ensure!(self.version == VERSION, "unsupported vault header version");
        let uuid = Uuid::parse_str(&self.id).map_err(|_| anyhow!("invalid vault identifier"))?;
        ensure!(
            uuid.get_version_num() == 4
                && uuid.get_variant() == uuid::Variant::RFC4122
                && uuid.to_string() == self.id,
            "invalid vault identifier"
        );
        for envelope in [&self.master, &self.recovery] {
            ensure!(
                envelope.len() == 92 && envelope.starts_with(b"SLP1"),
                "invalid vault key envelope"
            );
        }
        ensure!(
            self.master != self.recovery && self.auth.len() == 44 && self.auth.starts_with(b"SLE1"),
            "invalid vault header binding"
        );
        Ok(())
    }

    // Authenticate both slots even if only one credential is available. A
    // successful password check must not silently accept a swapped recovery key.
    fn binding(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(
            "suileaf/header",
            self.version,
            &self.id,
            &self.master,
            &self.recovery,
        ))?)
    }

    pub(crate) fn verify(&self, key: &Key) -> Result<()> {
        let _authenticated = keys::open(key, &self.binding()?, &self.auth)?;
        Ok(())
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= MAX_BYTES, "vault header is too large");
        let header: Self =
            serde_json::from_slice(bytes).map_err(|_| anyhow!("invalid vault header"))?;
        header.validate()?;
        *header.baseline.borrow_mut() = Some(bytes.to_vec());
        Ok(header)
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let encoded = serde_json::to_vec(self)?;
        ensure!(encoded.len() <= MAX_BYTES, "vault header is too large");
        Ok(encoded)
    }

    pub(crate) fn unlock(&self, password: &str) -> Result<Key> {
        let key = keys::unwrap(password, &scope(&self.id, "master"), &self.master)?;
        self.verify(&key)?;
        Ok(key)
    }

    pub(crate) fn recover(&mut self, code: &str, new_password: &str) -> Result<Key> {
        let key = keys::unwrap(code, &scope(&self.id, "recovery"), &self.recovery)?;
        self.verify(&key)?;
        self.replace_master(new_password, &key)?;
        Ok(key)
    }

    pub(crate) fn change_password(&mut self, old: &str, new: &str) -> Result<()> {
        let key = self.unlock(old)?;
        self.replace_master(new, &key)
    }

    /// A default local vault has never issued a recovery code. Rotate both
    /// envelopes together when it gains its first user-chosen password.
    pub(crate) fn enroll(
        &mut self,
        password: &str,
        key: &Key,
    ) -> Result<zeroize::Zeroizing<String>> {
        self.verify(key)?;
        let code = keys::recovery_code()?;
        self.recovery = keys::wrap(&code, &scope(&self.id, "recovery"), key)?;
        self.replace_master(password, key)?;
        Ok(code)
    }

    fn replace_master(&mut self, password: &str, key: &Key) -> Result<()> {
        let mut next = self.clone();
        next.master = keys::wrap(password, &scope(&self.id, "master"), key)?;
        next.auth = keys::seal(key, &next.binding()?, &[])?;
        *self = next;
        Ok(())
    }

    pub(crate) fn read(dir: &Path) -> Result<Self> {
        Self::decode(&read_header(dir)?)
    }

    /// Requires the exclusive vault lock. Disk sync failure after the rename
    /// leaves a complete new header in place and must be reported to the caller.
    pub(crate) fn save(&self, dir: &Path, replace: bool) -> Result<()> {
        ensure_directory(dir)?;
        let bytes = self.encode()?;
        let mut temp = NamedTempFile::new_in(dir)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        let path = dir.join(FILE_NAME);
        let published = if replace {
            let current = read_header(dir)?;
            ensure!(
                self.baseline.borrow().as_deref() == Some(current.as_slice()),
                "vault header changed, reopen the vault"
            );
            temp.persist(path)
        } else {
            temp.persist_noclobber(path)
        }
        .map_err(|e| e.error)
        .context("cannot publish vault header")?;
        *self.baseline.borrow_mut() = Some(bytes);
        published.sync_all().context("cannot sync vault header")?;
        #[cfg(unix)]
        fs::File::open(dir)?
            .sync_all()
            .context("cannot sync vault directory")?;
        Ok(())
    }
}

fn ensure_directory(dir: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(dir)?;
    ensure!(metadata.is_dir(), "invalid vault directory");
    #[cfg(windows)]
    reject_reparse_point(&metadata)?;
    Ok(())
}

#[cfg(windows)]
fn reject_reparse_point(metadata: &fs::Metadata) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    ensure!(
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "vault key path contains a reparse point"
    );
    Ok(())
}

fn read_header(dir: &Path) -> Result<Vec<u8>> {
    ensure_directory(dir)?;
    let path = dir.join(FILE_NAME);
    let before = fs::symlink_metadata(&path)?;
    ensure!(before.is_file(), "expected a regular vault header");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        reject_reparse_point(&before)?;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(&path)?;
    let after = file.metadata()?;
    ensure!(after.is_file(), "expected a regular vault header");
    #[cfg(windows)]
    reject_reparse_point(&after)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            (before.dev(), before.ino()) == (after.dev(), after.ino()),
            "vault header changed while opening"
        );
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "vault header is too large");
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn rotation_and_recovery_preserve_the_vault_key() -> Result<()> {
        let (header, key, code) = Header::create("first")?;
        let dir = tempdir()?;
        header.save(dir.path(), false)?;
        assert!(header.save(dir.path(), false).is_err());
        let mut next = Header::read(dir.path())?;
        next.change_password("first", "second")?;
        next.save(dir.path(), true)?;
        assert!(header.save(dir.path(), true).is_err());
        let mut current = Header::read(dir.path())?;
        assert!(current.unlock("first").is_err());
        assert!(current.unlock("second")?[..] == key[..]);
        assert!(current.recover(&code, "third")?[..] == key[..]);
        current.save(dir.path(), true)?;
        assert!(Header::read(dir.path())?.unlock("third")?[..] == key[..]);
        Ok(())
    }

    #[test]
    fn invalid_or_swapped_header_fields_are_rejected() -> Result<()> {
        let (mut header, _, code) = Header::create("test")?;
        let encoded = header.encode()?;
        assert!(Header::decode(&vec![0; MAX_BYTES + 1]).is_err());
        assert!(Header::decode(&encoded[..encoded.len() - 1]).is_err());
        let mut value: serde_json::Value = serde_json::from_slice(&encoded)?;
        for (field, bad) in [
            ("id", serde_json::json!("../other")),
            ("version", serde_json::json!(2)),
            ("master", serde_json::json!([])),
            ("extra", serde_json::json!(0)),
        ] {
            value[field] = bad;
            assert!(Header::decode(&serde_json::to_vec(&value)?).is_err());
            value = serde_json::from_slice(&encoded)?;
        }
        header.recovery[20] ^= 1;
        assert!(header.unlock("test").is_err());
        header.recovery[20] ^= 1;
        header.master[20] ^= 1;
        assert!(header.recover(&code, "new").is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_header_is_never_followed() -> Result<()> {
        let dir = tempdir()?;
        let target = dir.path().join("external");
        fs::write(&target, b"unrelated")?;
        std::os::unix::fs::symlink(&target, dir.path().join(FILE_NAME))?;
        assert!(read_header(dir.path()).is_err());
        Ok(())
    }
}
