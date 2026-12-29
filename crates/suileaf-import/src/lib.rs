//! Read an offline SiYuan workspace or Markdown directory without executing imported content.
//! No workspace settings, sync credentials or absolute paths are exported.
#![forbid(unsafe_code)]

mod assets;
mod av;
mod catalog;
mod dates;
mod documents;
mod icons;
mod render;
mod source;
#[cfg(test)]
mod tests;

use anyhow::{Result, ensure};
pub use dates::calendar_title;
pub use icons::siyuan_emoji;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use source::Source;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MIB: u64 = 1024 * 1024;
const DOCUMENT_LIMIT: u64 = 16 * MIB;
const AV_LIMIT: u64 = 64 * MIB;
const ASSET_LIMIT: u64 = 16 * MIB;
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;

/// Stable across relocations. Namespace separation prevents row/document/asset collisions.
fn object_id(kind: &str, source: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"suileaf-import-v1\0");
    h.update(kind.as_bytes());
    h.update([0]);
    h.update(source.as_bytes());
    format!("{kind}-{:x}", h.finalize())
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct Counts {
    notes: usize,
    diaries: usize,
    dates: usize,
    ordinary_tables: usize,
    tables: usize,
    rows: usize,
    assets: usize,
    asset_bytes: usize,
    objects: usize,
    skipped: usize,
}

#[derive(Default)]
struct Report {
    counts: Counts,
    issues: BTreeMap<(String, String), usize>,
    incomplete: bool,
    dates: BTreeSet<String>,
}

impl Report {
    fn issue(&mut self, path: &str, code: &str, n: usize) {
        if n == 0 {
            return;
        }
        if !matches!(code, "sameDay" | "unreferencedTable" | "remoteAsset") {
            self.incomplete = true;
        }
        *self
            .issues
            .entry((object_id("source", path), code.to_owned()))
            .or_default() += n;
    }

    fn skip(&mut self, path: &str, code: &'static str) {
        self.counts.skipped += 1;
        self.issue(path, code, 1);
    }

    fn finish(mut self, format: &str, mut digest: Sha256) -> Result<Value> {
        self.counts.dates = self.dates.len();
        let issues: Vec<_> = self
            .issues
            .into_iter()
            .map(|((source, code), count)| json!({"source":source,"code":code,"count":count}))
            .collect();
        let mut result = json!({"format":format,"counts":self.counts,"issues":issues,"incomplete":self.incomplete});
        digest.update(serde_json::to_vec(&result)?);
        result["snapshot"] = format!("{:x}", digest.finalize()).into();
        Ok(result)
    }
}

struct Output<'a> {
    emit: &'a mut dyn FnMut(Value) -> Result<()>,
    report: Report,
    emitted: BTreeSet<String>,
    digest: Sha256,
}

impl Output<'_> {
    fn object(&mut self, path: &str, kind: &str, mut data: Value) -> Result<()> {
        let id = data["id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing import id"))?
            .to_owned();
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "invalid import id"
        );
        if !self.emitted.insert(id.clone()) {
            self.report.skip(path, "duplicateId");
            return Ok(());
        }
        data["importSource"] = object_id("source", path).into();
        let mut object = json!({"id":id,"kind":kind});
        object["data"] = data;
        // Hash bytes incrementally. Serialized attachments are not copied into a second buffer.
        let mut hasher = Sha256::new();
        serde_json::to_writer(&mut hasher, &object)?;
        self.digest.update(hasher.finalize());
        (self.emit)(object)?;
        self.report.counts.objects += 1;
        Ok(())
    }
}

/// Collect a small import in memory. For larger libraries use [`scan_with`].
///
/// # Errors
/// An invalid format, inaccessible root or serialized content over 256 MiB is rejected.
pub fn scan(root: &Path, format: &str) -> Result<Value> {
    let mut objects = vec![];
    let mut size = 0u64;
    let report = scan_with(root, format, |item| {
        let mut counter = ByteCount::default();
        serde_json::to_writer(&mut counter, &item)?;
        size = size.saturating_add(counter.0);
        ensure!(
            size <= MEMORY_LIMIT as u64,
            "import exceeds collection limit, use scan_with"
        );
        objects.push(item);
        Ok(())
    })?;
    let mut response = json!({"report":report});
    response["objects"] = Value::Array(objects);
    Ok(response)
}

#[derive(Default)]
struct ByteCount(u64);
impl std::io::Write for ByteCount {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Stream each `{id,kind,data}` to a caller. Returns the report alone. Pass `|_| Ok(())`
/// for read-only preflight. Callback errors stop immediately, without rolling back previous calls.
///
/// # Errors
/// Reject unknown formats, inaccessible roots, and any errors reported by the sink.
pub fn scan_with(
    root: &Path,
    format: &str,
    mut emit: impl FnMut(Value) -> Result<()>,
) -> Result<Value> {
    ensure!(
        matches!(format, "siyuan" | "markdown"),
        "unsupported import format"
    );
    // A trailing slash must not turn a symlink into an implicit directory traversal.
    let selected = root.components().collect::<std::path::PathBuf>();
    let source =
        Source::new(&selected).map_err(|_| anyhow::anyhow!("cannot open source directory"))?;
    let mut out = Output {
        emit: &mut emit,
        report: Report::default(),
        emitted: BTreeSet::new(),
        digest: Sha256::new(),
    };
    let index = catalog::collect(&source, format, &mut out.report)?;
    let mut files = assets::Files::new(&source, &index);
    let tables = documents::tables(&source, &index, &mut files, &mut out)?;
    let references = documents::notes(&source, &index, &tables, &mut files, &mut out)?;
    for (id, path) in &tables {
        if !references.contains(id) {
            out.report.issue(path, "unreferencedTable", 1);
        }
    }
    out.report.finish(format, out.digest)
}
