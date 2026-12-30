//! SuiLeaf's private vault. A handle owns a live session and a workspace lease.
//! Dropping all handles releases the lease and zeroizes the session key.
mod access;
mod conflict;
mod header;
mod hierarchy;
mod keys;
mod listing;
mod local;
pub use local::AccessMode;
mod merge;
mod notebook;
mod protect;
mod record;
mod replication;
#[cfg(test)]
mod tests;

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde_json::Value;
use zeroize::Zeroizing;

use header::Header;
pub use hierarchy::project_note_tree;
use keys::Key;
pub use notebook::normalize_notebook_path;

const DB: &str = "vault.sqlite3";
const SCHEMA: &str = "
    BEGIN IMMEDIATE;
    CREATE TABLE identity (vault_id TEXT PRIMARY KEY NOT NULL);
    CREATE TABLE changes (
        seq INTEGER PRIMARY KEY,
        rev TEXT UNIQUE NOT NULL,
        id TEXT NOT NULL,
        kind TEXT NOT NULL,
        meta TEXT NOT NULL,
        access TEXT NOT NULL,
        payload BLOB NOT NULL,
        head INTEGER NOT NULL,
        locked INTEGER NOT NULL,
        deleted INTEGER NOT NULL,
        pending INTEGER NOT NULL
    );
    CREATE INDEX object_history ON changes(id,seq);
    CREATE INDEX active_kind ON changes(kind,id,seq) WHERE head=1;
    CREATE INDEX active ON changes(id,seq) WHERE head=1;
    CREATE INDEX tombstones ON changes(id) WHERE head=1 AND deleted=1;
    CREATE INDEX private_heads ON changes(id) WHERE head=1 AND locked=1;
    CREATE INDEX outbox ON changes(seq) WHERE pending=1;
    CREATE TABLE edges (
        rev TEXT NOT NULL REFERENCES changes(rev),
        parent TEXT NOT NULL REFERENCES changes(rev),
        PRIMARY KEY(rev, parent)
    ) WITHOUT ROWID;
    CREATE TABLE links (rev TEXT NOT NULL REFERENCES changes(rev), owner TEXT NOT NULL, child TEXT NOT NULL, target_kind TEXT NOT NULL, PRIMARY KEY(rev,owner,child)) WITHOUT ROWID;
    CREATE INDEX owned ON links(owner,child);
    CREATE INDEX owners ON links(child,owner);
    CREATE VIEW ownership AS SELECT l.owner, l.child FROM links l WHERE EXISTS
        (SELECT 1 FROM changes c WHERE c.id=l.child AND c.kind=l.target_kind AND c.head=1);
    CREATE TABLE local (name TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
    PRAGMA user_version=1;
";

/// A non-cloneable SQLite connection. Use `fork` for a background worker.
pub struct Vault {
    conn: Connection,
    dir: PathBuf,
    master: Key,
    identity: String,
    lease: Arc<File>,
    local_initial: bool,
}

impl Vault {
    pub fn exists(dir: &Path) -> bool {
        // Include interrupted creations so the UI offers recovery, not reinitialization.
        ["vault.key", DB]
            .iter()
            .any(|item| dir.join(item).symlink_metadata().is_ok())
    }

    pub fn create(dir: &Path, password: &str) -> Result<(Self, String)> {
        let (header, master, code) = Header::create(password)?;
        Ok((Self::initialize(dir, header, master)?, code))
    }

    /// The password and header must authenticate before creating anything.
    pub fn bootstrap(dir: &Path, password: &str, bytes: &[u8]) -> Result<Self> {
        let header = Header::decode(bytes)?;
        let master = header.unlock(password)?;
        Self::initialize(dir, header, master)
    }

    pub fn bootstrap_recovery(
        dir: &Path,
        code: &str,
        new_password: &str,
        bytes: &[u8],
    ) -> Result<Self> {
        let mut header = Header::decode(bytes)?;
        let master = header.recover(code, new_password)?;
        Self::initialize(dir, header, master)
    }

    fn initialize(dir: &Path, header: Header, master: Key) -> Result<Self> {
        Self::initialize_mode(dir, header, master, None)
    }

    fn initialize_mode(
        dir: &Path,
        header: Header,
        master: Key,
        local: Option<&[u8]>,
    ) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
        let (dir, lease) = lock(dir)?;
        ensure!(!Self::exists(&dir), "vault already exists");
        for suffix in ["-wal", "-shm", "-journal"] {
            ensure!(
                !dir.join(format!("{DB}{suffix}")).try_exists()?,
                "existing database sidecar"
            );
        }
        // The only credential for a fresh local vault must be durable before
        // the authenticated header is published. Never replace an orphan.
        if let Some(token) = local {
            local::create_grant(&dir, token)?;
        }
        header.save(&dir, false)?;
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(dir.join(DB))?.sync_all()?;
        let vault = Self::connect(dir, lease, master, header.id, true)?;
        #[cfg(unix)]
        File::open(&vault.dir)?.sync_all()?;
        Ok(vault)
    }

    pub fn open(dir: &Path, password: &str) -> Result<Self> {
        let (dir, lease) = lock(dir)?;
        let header = Header::read(&dir)?;
        let master = header.unlock(password)?;
        Self::connect(dir, lease, master, header.id, false)
    }

    pub fn recover(dir: &Path, code: &str, new_password: &str) -> Result<Self> {
        let (dir, lease) = lock(dir)?;
        let mut header = Header::read(&dir)?;
        let master = header.recover(code, new_password)?;
        let vault = Self::connect(dir, lease, master, header.id.clone(), false)?;
        vault.revoke_before_rotation()?;
        header.save(&vault.dir, true)?;
        Ok(vault)
    }

    pub fn verify_password(&self, password: &str) -> Result<()> {
        self.current_header()?.unlock(password)?;
        Ok(())
    }
    pub fn change_password(&mut self, old: &str, new: &str) -> Result<()> {
        let tx = self.write()?;
        let mut header = self.current_header()?;
        header.change_password(old, new)?;
        self.revoke_before_rotation()?;
        header.save(&self.dir, true)?;
        tx.commit()?;
        Ok(())
    }

    pub fn vault_id(&self) -> &str {
        &self.identity
    }

    pub fn directory(&self) -> &Path {
        &self.dir
    }

    fn current_header(&self) -> Result<Header> {
        let header = Header::read(&self.dir)?;
        ensure!(header.id == self.identity, "vault identity changed");
        header.verify(&self.master)?;
        Ok(header)
    }

    /// Only portable headers can be used for an encrypted backup or a new device.
    pub fn header(&self) -> Result<Vec<u8>> {
        ensure!(
            self.has_password(),
            "set a password before exporting a vault"
        );
        self.current_header()?.encode()
    }

    /// All snapshot consumers are synchronous. The write reservation blocks
    /// protection changes until the reader has finished publishing its output.
    pub fn snapshot<T>(&mut self, f: impl FnOnce(&Vault) -> Result<T>) -> Result<T> {
        let tx = self.write()?;
        let result = f(self)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn fork(&self) -> Result<Self> {
        let _header = self.current_header()?;
        let mut fork = Self::connect(
            self.dir.clone(),
            Arc::clone(&self.lease),
            self.master.clone(),
            self.identity.clone(),
            false,
        )?;
        fork.local_initial = self.local_initial;
        Ok(fork)
    }

    fn write(&self) -> Result<Transaction<'_>> {
        Ok(Transaction::new_unchecked(
            &self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    fn connect(
        dir: PathBuf,
        lease: Arc<File>,
        master: Key,
        identity: String,
        fresh: bool,
    ) -> Result<Self> {
        let file = dir.join(DB);
        ensure!(file.symlink_metadata()?.is_file(), "invalid database file");
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(file, flags)?;
        conn.busy_timeout(Duration::from_secs(8))?;
        // Use raw high-entropy bytes. Never interpolate untrusted input into a pragma.
        let db_key = domain_key(&master, b"suileaf/sqlcipher/1");
        let encoded = Zeroizing::new(hex::encode(&db_key[..]));
        let pragma = Zeroizing::new(format!("PRAGMA key=\"x'{}'\";", encoded.as_str()));
        conn.execute_batch(&pragma)
            .map_err(|_| anyhow!("SQLCipher initialization failed"))?;
        let cipher: String = conn
            .query_row("PRAGMA cipher_version", [], |r| r.get(0))
            .context("SQLCipher is required")?;
        ensure!(!cipher.is_empty(), "SQLCipher is required");
        conn.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA trusted_schema=OFF;
                            PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON; PRAGMA synchronous=FULL;")?;
        if fresh {
            conn.execute_batch(SCHEMA)?;
            conn.execute("INSERT INTO identity VALUES (?1)", [&identity])?;
            conn.execute_batch("COMMIT")?;
        }
        let format: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(format == 1, "unsupported database version");
        let id: String = conn.query_row("SELECT vault_id FROM identity", [], |row| row.get(0))?;
        ensure!(identity == id, "database does not belong to this vault");
        Ok(Self {
            conn,
            dir,
            master,
            identity,
            lease,
            local_initial: false,
        })
    }

    pub fn set_local(&mut self, key: &str, value: &Value) -> Result<()> {
        self.set_local_batch(&[(key, value)])
    }

    /// Publish related device preferences and their receipt in one transaction.
    pub fn set_local_batch(&mut self, changes: &[(&str, &Value)]) -> Result<()> {
        let tx = self.write()?;
        for (key, input) in changes {
            self.set_local_in_tx(key, input)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn set_local_in_tx(&self, key: &str, input: &Value) -> Result<()> {
        let value = Zeroizing::new(serde_json::to_string(input)?);
        self.conn.execute(
            "INSERT INTO local(name,value) VALUES (?1,?2)
                ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            params![format!("setting/{key}"), &*value],
        )?;
        Ok(())
    }

    pub fn get_local(&self, key: &str) -> Result<Option<Value>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM local WHERE name=?1",
                [format!("setting/{key}")],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        value
            .map(|v| serde_json::from_str(&Zeroizing::new(v)))
            .transpose()
            .map_err(Into::into)
    }
}

// Windows cannot rename a directory while its lock file is open. During
// parking a short-lived sibling lock bridges closing SQLite and that file.
#[cfg(windows)]
fn move_lock_path(dir: &Path) -> Result<PathBuf> {
    let mut name = std::ffi::OsString::from(".");
    name.push(dir.file_name().context("missing vault name")?);
    name.push(".move-lock");
    Ok(dir.with_file_name(name))
}

#[cfg(windows)]
fn lock_move(dir: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    // Never adopt or remove a pre-existing sibling. The OS closes our own
    // handle and removes only our new marker, including after process exit.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(move_lock_path(dir)?)
        .context("vault move is blocked")
}

fn lock(dir: &Path) -> Result<(PathBuf, Arc<File>)> {
    ensure!(dir.symlink_metadata()?.is_dir(), "invalid vault directory");
    let dir = dir.canonicalize()?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(dir.join(".vault.lock"))?;
    ensure!(file.metadata()?.is_file(), "invalid vault lock");
    file.try_lock().map_err(|_| anyhow!("vault is in use"))?;
    // Check after acquiring the inner lock. A concurrent mover must hold
    // this same lock until it has created the sibling marker.
    #[cfg(windows)]
    match move_lock_path(&dir)?.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => anyhow::bail!("vault is in use"),
    }
    Ok((dir, Arc::new(file)))
}

fn domain_key(master: &Key, purpose: &[u8]) -> Key {
    use hmac::{Hmac, Mac};
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(&master[..]).expect("HMAC accepts all key sizes");
    mac.update(purpose);
    Zeroizing::new(mac.finalize().into_bytes().into())
}
