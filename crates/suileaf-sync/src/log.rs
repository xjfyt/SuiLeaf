//! Encrypted journal pages form a linked history. A page contains small
//! revisions inline, larger ones point to authenticated 2 MiB parts. HMAC
//! addresses let a failed upload reuse previously written immutable objects.
//! The mutable head is published only after the full chain is present.
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use suileaf_store::Vault;
use zeroize::{Zeroize, Zeroizing};

use crate::{Issue, Remote};

const REV_LIMIT: usize = 64 << 20;
const CHUNK: usize = 2 << 20;
const INLINE: usize = 128 << 10;
const PAGE_TARGET: usize = 1 << 20;
const PAGE_ENTRIES: usize = 512;
const PAGE_LIMIT: usize = 3 << 20;
const MAX_PAGES: usize = 1_000_000;
const MAX_CHANGES: usize = 1_000_000;
const FRAME_OVERHEAD: usize = 1024;
const MAX_STAGE: u64 = 16 << 30;

/// Authenticated totals for the entire reachable chain. A publisher must
/// never extend the journal past what a new device can recover. Count each
/// referenced part even if it would be fetched only once during a replay.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tip {
    pub(super) address: String,
    pages: usize,
    changes: usize,
    bytes: u64,
}

impl Tip {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            valid_address(&self.address)
                && (1..=MAX_PAGES).contains(&self.pages)
                && self.changes <= MAX_CHANGES
                && (1..=MAX_STAGE).contains(&self.bytes),
            "invalid cloud revision pointer or totals"
        );
        Ok(())
    }

    fn charge(&mut self, len: usize) -> Result<()> {
        ensure!(len as u64 <= MAX_STAGE - self.bytes, Issue::Capacity);
        self.bytes += len as u64;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    parent: Option<String>,
    changes: Vec<Change>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    rev: String,
    content: Content,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Content {
    Inline(String),
    Parts { length: usize, ids: Vec<String> },
}

impl Drop for Content {
    fn drop(&mut self) {
        if let Self::Inline(data) = self {
            data.zeroize();
        }
    }
}

fn valid_address(addr: &str) -> bool {
    addr.len() == 64
        && addr
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn open(vault: &Vault, key: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let data = Zeroizing::new(vault.sync_open(key.as_bytes(), sealed)?);
    ensure!(
        key.rsplit('/').next() == Some(vault.sync_address(&data)?.as_str()),
        "immutable object identity mismatch"
    );
    Ok(data)
}

fn store(
    vault: &Vault,
    remote: &impl Remote,
    folder: &str,
    clear: &[u8],
    tip: &mut Tip,
) -> Result<String> {
    remote.active()?;
    let id = vault.sync_address(clear)?;
    ensure!(valid_address(&id), "unsupported object address format");
    let key = format!("{folder}/{id}");
    let sealed = vault.sync_seal(key.as_bytes(), clear)?;
    tip.charge(sealed.len())?;
    // A 412 or 409 may indicate a previous write whose response was lost.
    // Only reuse the existing bytes if *this* vault can authenticate them.
    if !remote.put(&key, &sealed, None)? {
        let existing = remote.require(&key, sealed.len())?;
        ensure!(
            open(vault, &key, &existing.bytes)?.as_slice() == clear,
            "immutable S3 object collision"
        );
    }
    Ok(id)
}

fn store_page(vault: &Vault, remote: &impl Remote, page: &Page, tip: &mut Tip) -> Result<String> {
    ensure!(tip.pages < MAX_PAGES, Issue::Capacity);
    tip.pages += 1;
    let raw = Zeroizing::new(serde_json::to_vec(page)?);
    ensure!(raw.len() <= PAGE_LIMIT, "cloud page exceeds size limit");
    store(vault, remote, "pages", &raw, tip)
}

pub(super) fn push(
    vault: &Vault,
    remote: &impl Remote,
    parent: Option<Tip>,
    changes: &[&String],
) -> Result<Tip> {
    let mut tip = parent.unwrap_or_default();
    ensure!(changes.len() <= MAX_CHANGES - tip.changes, Issue::Capacity);
    tip.changes += changes.len();
    let mut page = Page {
        parent: (!tip.address.is_empty()).then(|| std::mem::take(&mut tip.address)),
        changes: Vec::new(),
    };
    let mut size = 0;
    for &rev in changes {
        remote.active()?;
        let clear = Zeroizing::new(vault.export_revision(rev)?);
        ensure!(
            !clear.is_empty() && clear.len() <= REV_LIMIT,
            "revision exceeds cloud limit"
        );
        if !page.changes.is_empty() && (page.changes.len() == PAGE_ENTRIES || size >= PAGE_TARGET) {
            let id = store_page(vault, remote, &page, &mut tip)?;
            page = Page {
                parent: Some(id),
                changes: Vec::new(),
            };
            size = 0;
        }
        let content = if clear.len() <= INLINE {
            let encoded = STANDARD.encode(&clear);
            size += encoded.len();
            Content::Inline(encoded)
        } else {
            let mut ids = Vec::new();
            for data in clear.chunks(CHUNK) {
                ids.push(store(vault, remote, "parts", data, &mut tip)?);
            }
            size += ids.len() * 68;
            Content::Parts {
                length: clear.len(),
                ids,
            }
        };
        page.changes.push(Change {
            rev: rev.clone(),
            content,
        });
    }
    tip.address = store_page(vault, remote, &page, &mut tip)?;
    tip.validate()?;
    Ok(tip)
}

fn read_page(data: &[u8]) -> Result<Page> {
    ensure!(data.len() <= PAGE_LIMIT, "oversized journal page");
    let page: Page = serde_json::from_slice(data).map_err(|_| anyhow!("invalid journal page"))?;
    ensure!(
        page.changes.len() <= PAGE_ENTRIES,
        "too many cloud operations"
    );
    ensure!(
        page.parent.is_none() || !page.changes.is_empty(),
        "empty incremental journal page"
    );
    for change in &page.changes {
        ensure!(
            !change.rev.is_empty() && change.rev.len() <= 128,
            "invalid journal operation ID"
        );
        match &change.content {
            Content::Inline(encoded) => {
                ensure!(
                    encoded.len() <= INLINE.div_ceil(3) * 4,
                    "oversized inline revision"
                );
            }
            Content::Parts { length, ids } => {
                ensure!(
                    *length > INLINE
                        && *length <= REV_LIMIT
                        && ids.len() == length.div_ceil(CHUNK)
                        && ids.iter().all(|id| valid_address(id)),
                    "invalid part index"
                );
            }
        }
    }
    Ok(page)
}

/// Never hold a SQLite writer while doing I/O against S3. Cache only
/// authenticated ciphertext in a private local temp file, then replay it
/// oldest-first in a single transaction. No filenames come from the server.
struct Stage {
    file: File,
    frames: HashMap<String, (u64, usize)>,
    length: u64,
}

impl Stage {
    fn new(vault: &Vault) -> Result<Self> {
        Ok(Self {
            file: tempfile::tempfile_in(vault.directory())?,
            frames: HashMap::new(),
            length: 0,
        })
    }

    fn fetch(
        &mut self,
        vault: &Vault,
        remote: &impl Remote,
        key: &str,
        max: usize,
    ) -> Result<Zeroizing<Vec<u8>>> {
        remote.active()?;
        if self.frames.contains_key(key) {
            return self.read(vault, key);
        }
        let obj = remote.require(key, max + FRAME_OVERHEAD)?;
        remote.active()?;
        let clear = open(vault, key, &obj.bytes)?;
        ensure!(clear.len() <= max, "oversized cloud object");
        let end = self.length + obj.bytes.len() as u64;
        ensure!(
            end <= MAX_STAGE,
            "incremental download exceeds staging limit"
        );
        self.file.seek(SeekFrom::Start(self.length))?;
        self.file.write_all(&obj.bytes)?;
        self.frames
            .insert(key.to_owned(), (self.length, obj.bytes.len()));
        self.length = end;
        Ok(clear)
    }

    fn read(&mut self, vault: &Vault, key: &str) -> Result<Zeroizing<Vec<u8>>> {
        let &(offset, len) = self.frames.get(key).context("incomplete staged revision")?;
        let mut sealed = vec![0; len];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut sealed)?;
        open(vault, key, &sealed)
    }

    fn record(&mut self, vault: &Vault, content: &Content) -> Result<Zeroizing<Vec<u8>>> {
        match content {
            Content::Inline(text) => {
                let bytes = Zeroizing::new(STANDARD.decode(text)?);
                ensure!(
                    !bytes.is_empty() && bytes.len() <= INLINE,
                    "invalid inline revision"
                );
                Ok(bytes)
            }
            Content::Parts { length, ids } => {
                let mut bytes = Zeroizing::new(Vec::new());
                bytes.try_reserve_exact(*length)?;
                for id in ids {
                    let part = self.read(vault, &format!("parts/{id}"))?;
                    ensure!(
                        part.len() == CHUNK.min(length - bytes.len()),
                        "invalid revision part length"
                    );
                    bytes.extend_from_slice(&part);
                }
                ensure!(bytes.len() == *length, "missing cloud revision bytes");
                Ok(bytes)
            }
        }
    }
}

pub(super) struct Incoming {
    pub inserted: usize,
    pub seen: HashSet<String>,
}

pub(super) fn pull(
    vault: &mut Vault,
    remote: &impl Remote,
    tip: Option<&str>,
    stop: Option<&str>,
    origin: Option<&str>,
    previous: &[String],
) -> Result<Incoming> {
    let mut incoming = Incoming {
        inserted: 0,
        seen: HashSet::new(),
    };
    if tip == stop {
        ensure!(origin.is_none(), "cloud origin missing");
        return Ok(incoming);
    }
    let known: HashSet<_> = previous.iter().map(String::as_str).collect();
    let mut stage = Stage::new(vault)?;
    let mut pages = Vec::new();
    let mut pointer = tip.map(str::to_owned);
    while pointer.as_deref() != stop {
        let Some(id) = pointer else {
            bail!("cloud history was rolled back or replaced")
        };
        ensure!(
            valid_address(&id) && pages.len() < MAX_PAGES,
            "invalid or oversized journal"
        );
        let key = format!("pages/{id}");
        ensure!(!stage.frames.contains_key(&key), "cycle in cloud journal");
        let bytes = stage.fetch(vault, remote, &key, PAGE_LIMIT)?;
        let page = read_page(&bytes)?;
        for change in &page.changes {
            ensure!(
                incoming.seen.insert(change.rev.clone()),
                "duplicate cloud operation"
            );
            ensure!(
                incoming.seen.len() <= MAX_CHANGES,
                "too many incoming operations"
            );
            if !known.contains(change.rev.as_str()) {
                incoming.inserted += 1;
            }
            // Replays must compare their immutable content too. Reusing an ID
            // cannot acknowledge an unrelated local edit with different bytes.
            if let Content::Parts { ids, .. } = &change.content {
                for id in ids {
                    stage.fetch(vault, remote, &format!("parts/{id}"), CHUNK)?;
                }
            }
        }
        pages.push(key);
        pointer = page.parent;
    }

    if let Some(required) = origin {
        ensure!(
            stage.frames.contains_key(&format!("pages/{required}")),
            "cloud origin missing"
        );
    }
    if !incoming.seen.is_empty() {
        remote.active()?;
        let reader = vault.fork()?;
        let mut changes = Vec::new().into_iter();
        let records = std::iter::from_fn(|| {
            loop {
                if let Err(error) = remote.active() {
                    return Some(Err(error));
                }
                if let Some(Change { rev, content }) = changes.next() {
                    return Some(stage.record(&reader, &content).map(|bytes| (rev, bytes)));
                }
                let key = pages.pop()?;
                match stage.read(&reader, &key).and_then(|data| read_page(&data)) {
                    Ok(page) => changes = page.changes.into_iter(),
                    Err(error) => return Some(Err(error)),
                }
            }
        });
        vault.apply_batch(records)?;
    }
    Ok(incoming)
}
