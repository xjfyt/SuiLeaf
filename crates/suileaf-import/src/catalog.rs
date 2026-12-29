//! Build an index of permitted files and document identities before resolving links.
use super::{DOCUMENT_LIMIT, MIB, Report, Source, object_id, source::Kind};
use anyhow::{Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

pub(super) struct Page {
    pub id: String,
    pub title: String,
    pub book: String,
    pub hash: [u8; 32],
}

#[derive(Default)]
pub(super) struct Catalog {
    pub base: String,
    pub docs: BTreeMap<String, Page>,
    pub markdown_ids: BTreeMap<String, String>,
    pub av: Vec<String>,
    pub assets: BTreeMap<String, String>,
    pub books: BTreeMap<String, Value>,
    pub blocks: BTreeMap<String, String>,
    pub markdown: bool,
}

pub(super) fn join(parent: &str, part: &str) -> String {
    if parent.is_empty() {
        part.into()
    } else {
        format!("{parent}/{part}")
    }
}

pub(super) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |s| s.0)
}

pub(super) fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').map_or(name, |s| s.0)
}

pub(super) fn nfc(path: &str) -> String {
    path.nfc().collect()
}

pub(super) fn json_bytes(bytes: &[u8]) -> Result<Value, &'static str> {
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
        .map_err(|_| "invalidJson")
}

pub(super) fn collect(source: &Source, format: &str, report: &mut Report) -> Result<Catalog> {
    let mut cat = Catalog {
        markdown: format == "markdown",
        ..Catalog::default()
    };
    let top = source
        .list("")
        .map_err(|_| anyhow::anyhow!("unreadable source directory"))?;
    let mut walker = Walker {
        source,
        report,
        ids: BTreeSet::new(),
        paths: BTreeSet::new(),
    };
    if cat.markdown {
        walker.walk(&mut cat, "", "", "", false)?;
        return Ok(cat);
    }
    if top
        .iter()
        .any(|e| e.name == "data" && e.kind == Kind::Folder)
    {
        cat.base = "data".into();
    }
    let base = cat.base.clone();
    let entries = source
        .list(&base)
        .map_err(|_| anyhow::anyhow!("unreadable data directory"))?;
    for item in entries {
        let dir = join(&base, &item.name);
        if item.kind == Kind::Unsafe {
            walker.report.skip(&dir, "unsafePath");
            continue;
        }
        if item.kind != Kind::Folder || item.name.starts_with('.') {
            continue;
        }
        if item.name == "assets" {
            walker.walk(&mut cat, &dir, "", "", true)?;
            continue;
        }
        if item.name == "storage" {
            walker.av(&mut cat, &dir);
            continue;
        }
        let Ok(children) = source.list(&dir) else {
            walker.report.skip(&dir, "unreadableFolder");
            continue;
        };
        // Also accept a portable copy without conf.json, if it actually has .sy roots.
        let conf = children.iter().find(|c| c.name == ".siyuan");
        if conf.is_none() && !children.iter().any(|c| c.name.ends_with(".sy")) {
            continue;
        }
        let meta = if let Some(c) = conf {
            if c.kind != Kind::Folder {
                walker.report.skip(&dir, "unsafePath");
                continue;
            }
            let file = join(&dir, ".siyuan/conf.json");
            match source.read(&file, MIB).and_then(|raw| json_bytes(&raw)) {
                Ok(v) if v["encrypted"].as_bool() == Some(true) || !v["boxCrypt"].is_null() => {
                    walker.report.skip(&dir, "encryptedNotebook");
                    continue;
                }
                Ok(v) if v.is_object() => v,
                Ok(_) => {
                    walker.report.skip(&dir, "invalidJson");
                    continue;
                }
                Err(code) => {
                    walker.report.skip(&dir, code);
                    continue;
                }
            }
        } else {
            walker.report.issue(&dir, "missingNotebookInfo", 1);
            Value::Null
        };
        let mut book = serde_json::json!({
            "name":meta["name"].as_str().filter(|s|!s.is_empty()).unwrap_or(&item.name),
            "sort":meta["sort"],"id":object_id("notebook",&item.name)
        });
        if !super::icons::apply(&mut book, &meta["icon"]) {
            walker.report.issue(&dir, "unsupportedNode", 1);
        }
        cat.books.insert(dir.clone(), book);
        walker.walk(&mut cat, &dir, &dir, "", false)?;
    }
    if cat.docs.is_empty() && cat.av.is_empty() && walker.report.counts.skipped == 0 {
        walker.report.issue("", "invalidWorkspace", 1);
    }
    Ok(cat)
}

struct Walker<'a> {
    source: &'a Source,
    report: &'a mut Report,
    ids: BTreeSet<String>,
    paths: BTreeSet<String>,
}

impl Walker<'_> {
    fn av(&mut self, cat: &mut Catalog, storage: &str) {
        let path = join(storage, "av");
        let Ok(entries) = self.source.list(storage) else {
            self.report.skip(storage, "unreadableFolder");
            return;
        };
        let Some(entry) = entries.iter().find(|e| e.name == "av") else {
            return;
        };
        if entry.kind != Kind::Folder {
            self.report.skip(&path, "unsafePath");
            return;
        }
        let Ok(items) = self.source.list(&path) else {
            self.report.skip(&path, "unreadableFolder");
            return;
        };
        for item in items {
            if item.name.starts_with('.') || !item.name.to_lowercase().ends_with(".json") {
                continue;
            }
            let f = join(&path, &item.name);
            if item.kind == Kind::Regular {
                cat.av.push(f);
            } else {
                self.report.skip(&f, "unsafePath");
            }
        }
    }

    fn walk(
        &mut self,
        cat: &mut Catalog,
        dir: &str,
        book: &str,
        rel: &str,
        assets: bool,
    ) -> Result<()> {
        if rel.split('/').count() > 96 {
            self.report.skip(dir, "pathTooDeep");
            return Ok(());
        }
        let Ok(entries) = self.source.list(dir) else {
            self.report.skip(dir, "unreadableFolder");
            return Ok(());
        };
        for item in entries {
            if item.name.starts_with('.') {
                continue;
            }
            let path = join(dir, &item.name);
            ensure!(
                self.paths.len() < 500_000,
                "source file count exceeds scan limit"
            );
            if item.kind == Kind::Unsafe || !self.paths.insert(nfc(&path)) {
                self.report.skip(&path, "unsafePath");
                continue;
            }
            if item.kind == Kind::Folder {
                if !cat.markdown && !assets && item.name == "storage" {
                    continue;
                }
                self.walk(
                    cat,
                    &path,
                    book,
                    &join(rel, &item.name),
                    assets || item.name == "assets",
                )?;
                continue;
            }
            let ext = item
                .name
                .rsplit_once('.')
                .map(|s| s.1.to_ascii_lowercase())
                .unwrap_or_default();
            if !assets
                && ((cat.markdown && matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd"))
                    || (!cat.markdown && ext == "sy"))
            {
                if let Err(code) = self.page(cat, &path, book) {
                    self.report.skip(&path, code);
                }
            } else if assets || cat.markdown {
                // Only paths found under the selected root may be resolved later.
                cat.assets.insert(nfc(&path), path);
            }
        }
        Ok(())
    }

    fn page(&mut self, cat: &mut Catalog, path: &str, book: &str) -> Result<(), &'static str> {
        let bytes = self.source.read(path, DOCUMENT_LIMIT)?;
        let hash = Sha256::digest(&bytes).into();
        let fallback = stem(path);
        let page = if cat.markdown {
            std::str::from_utf8(&bytes).map_err(|_| "invalidUtf8")?;
            Page {
                id: object_id("markdown", &nfc(path)),
                title: fallback.into(),
                book: String::new(),
                hash,
            }
        } else {
            let doc = json_bytes(&bytes)?;
            if doc["Type"] != "NodeDocument"
                || !(doc["Children"].is_null() || doc["Children"].is_array())
            {
                return Err("invalidDocument");
            }
            let raw = doc["ID"]
                .as_str()
                .or_else(|| doc["Properties"]["id"].as_str())
                .filter(|id| !id.is_empty() && id.len() <= 256)
                .ok_or("invalidDocument")?;
            let id = object_id("note", raw);
            if !self.ids.insert(id.clone()) {
                return Err("duplicateId");
            }
            let mut nodes = vec![&doc];
            while let Some(node) = nodes.pop() {
                if let Some(block) = node["ID"]
                    .as_str()
                    .or_else(|| node["Properties"]["id"].as_str())
                    .filter(|s| !s.is_empty())
                {
                    let owner = cat
                        .blocks
                        .entry(block.to_owned())
                        .or_insert_with(|| id.clone());
                    if *owner != id {
                        owner.clear();
                        self.report.issue(path, "duplicateId", 1);
                    }
                }
                if let Some(children) = node["Children"].as_array() {
                    nodes.extend(children);
                }
            }
            let title = doc["Properties"]["title"]
                .as_str()
                .unwrap_or(fallback)
                .to_string();
            Page {
                id,
                title,
                book: book.into(),
                hash,
            }
        };
        if cat.markdown {
            cat.markdown_ids.insert(nfc(path), page.id.clone());
        }
        cat.docs.insert(path.into(), page);
        Ok(())
    }
}
