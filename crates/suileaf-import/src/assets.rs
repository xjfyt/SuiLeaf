//! Resolve references by catalog lookup; the URL is never passed to a file opener.
use super::{
    ASSET_LIMIT, Output, Source,
    catalog::{Catalog, join, nfc, parent},
    object_id,
};
use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use percent_encoding::percent_decode_str;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) struct Files<'a> {
    source: &'a Source,
    catalog: &'a Catalog,
    emitted: BTreeMap<String, String>,
}

fn clean(url: &str) -> Option<String> {
    let plain = url.split(['#', '?']).next()?;
    let plain = percent_decode_str(plain).decode_utf8().ok()?;
    if plain.is_empty()
        || plain.starts_with('/')
        || plain.contains([':', '\\'])
        || plain.contains(char::is_control)
    {
        return None;
    }
    Some(nfc(&plain))
}

fn within(base: &str, path: &str) -> Option<String> {
    let mut parts = base
        .split('/')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>();
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                parts.pop()?;
            }
            p if p.starts_with('.') => return None,
            p => parts.push(p),
        }
    }
    Some(nfc(&parts.join("/")))
}

// A Markdown document may link to other notes or usual local media. Do not
// implicitly collect secrets, source trees or arbitrary files outside assets/.
fn media(path: &str) -> bool {
    let ext = path
        .rsplit_once('.')
        .map(|p| p.1.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "avif"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "svg"
            | "webp"
            | "heic"
            | "bmp"
            | "pdf"
            | "mp3"
            | "m4a"
            | "wav"
            | "ogg"
            | "mp4"
            | "mov"
            | "mkv"
            | "webm"
            | "flac"
            | "csv"
            | "tsv"
            | "xls"
            | "xlsx"
            | "doc"
            | "docx"
            | "ppt"
            | "pptx"
            | "odt"
            | "ods"
            | "rtf"
    )
}

impl<'a> Files<'a> {
    pub fn new(source: &'a Source, catalog: &'a Catalog) -> Self {
        Self {
            source,
            catalog,
            emitted: BTreeMap::new(),
        }
    }

    fn find(&self, document: &str, book: &str, url: &str) -> Result<&str, &'static str> {
        let raw = clean(url).ok_or("blockedAsset")?;
        let cat = self.catalog;
        let possible = if cat.markdown {
            let path = within(parent(document), &raw).ok_or("blockedAsset")?;
            if !media(&path) && !path.split('/').any(|s| s == "assets") {
                return Err("blockedAsset");
            }
            vec![path]
        } else {
            let mut path = raw.as_str();
            while let Some(next) = path.strip_prefix("./") {
                path = next;
            }
            if !path.starts_with("assets/") || path.split('/').any(|p| p.starts_with('.')) {
                return Err("blockedAsset");
            }
            let mut options = vec![];
            if !book.is_empty() {
                options.push(join(parent(document), path));
                options.push(join(book, path));
            }
            options.push(join(&cat.base, path));
            options
        };
        possible
            .iter()
            .find_map(|s| cat.assets.get(&nfc(s)).map(String::as_str))
            .ok_or("missingAsset")
    }

    pub fn reference(
        &mut self,
        doc: &str,
        book: &str,
        url: &str,
        out: &mut Output<'_>,
    ) -> Result<Option<String>> {
        let lower = url.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
        {
            out.report.issue(doc, "remoteAsset", 1);
            return Ok(None);
        }
        let path = match self.find(doc, book, url) {
            Ok(path) => path.to_owned(),
            Err(code) => {
                out.report.skip(doc, code);
                return Ok(None);
            }
        };
        if let Some(id) = self.emitted.get(&path) {
            return Ok(Some(format!("asset://{id}")));
        }
        let bytes = match self.source.read(&path, ASSET_LIMIT) {
            Ok(bytes) => bytes,
            Err(code) => {
                out.report.skip(&path, code);
                return Ok(None);
            }
        };
        let name = path.rsplit('/').next().unwrap_or_default();
        let mime = mime_guess::from_path(name).first_or_octet_stream();
        let logical = path
            .strip_prefix("data/")
            .filter(|_| self.catalog.base == "data")
            .unwrap_or(&path);
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let id = object_id("asset", &format!("{}\0{hash}", nfc(logical)));
        let mut data = json!({"id":id,"name":name,"mime":mime.essence_str(),"sha256":hash});
        data["base64"] = STANDARD.encode(&bytes).into();
        out.object(&path, "asset", data)?;
        out.report.counts.assets += 1;
        out.report.counts.asset_bytes += bytes.len();
        self.emitted.insert(path, id.clone());
        Ok(Some(format!("asset://{id}")))
    }

    pub fn markdown(&mut self, path: &str, text: String, out: &mut Output<'_>) -> Result<String> {
        use markdown::mdast::Node;
        let Ok(root) = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()) else {
            out.report.issue(path, "unsupportedNode", 1);
            return Ok(text);
        };
        let mut nodes = vec![&root];
        let mut edits = vec![];
        while let Some(node) = nodes.pop() {
            if let Some(c) = node.children() {
                nodes.extend(c);
            }
            let raw = match node {
                Node::Image(i) => &i.url,
                Node::Link(l) => &l.url,
                Node::Definition(d) => &d.url,
                Node::Table(_) => {
                    out.report.counts.ordinary_tables += 1;
                    continue;
                }
                _ => continue,
            };
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            if matches!(node, Node::Link(_)) && (raw.contains(':') || raw.starts_with("//")) {
                continue;
            }
            let Some(pos) = node.position() else {
                continue;
            };
            let (start, end) = (pos.start.offset, pos.end.offset);
            let Some(snippet) = text.get(start..end) else {
                out.report.issue(path, "unsupportedNode", 1);
                continue;
            };
            let local = clean(raw).and_then(|dest| within(parent(path), &dest));
            if let Some(key) = local.as_ref().filter(|s| is_markdown(s)) {
                if let Some(id) = self.catalog.markdown_ids.get(key) {
                    if let Node::Link(link) = node {
                        let label = link
                            .children
                            .iter()
                            .map(ToString::to_string)
                            .collect::<String>();
                        let label = label.replace(['|', ']', '[', '\n', '\r'], " ");
                        edits.push((start, end, format!("[[{id}|{label}]]")));
                    }
                } else {
                    out.report.issue(path, "missingReference", 1);
                }
                continue;
            }
            let Some(dest) = self.reference(path, "", raw, out)? else {
                continue;
            };
            // Restrict edits to parsed link destinations, preserving title, alt text and code.
            let prefix = if matches!(node, Node::Definition(_)) {
                "]:"
            } else {
                "]("
            };
            let found = snippet.match_indices(prefix).find_map(|(idx, _)| {
                let rest = snippet[idx + prefix.len()..].trim_start();
                let dest = rest.strip_prefix('<').unwrap_or(rest);
                dest.starts_with(raw.as_str())
                    .then_some(start + snippet.len() - dest.len())
            });
            if let Some(offset) = found {
                edits.push((offset, offset + raw.len(), dest));
            } else {
                out.report.issue(path, "unsupportedLinkSyntax", 1);
            }
        }
        edits.sort_by_key(|(a, b, _)| (*a, std::cmp::Reverse(*b)));
        if edits.is_empty() {
            return Ok(text);
        }
        let mut rendered = String::with_capacity(text.len());
        let mut cursor = 0;
        for (a, b, v) in edits {
            if a >= cursor {
                rendered.push_str(&text[cursor..a]);
                rendered.push_str(&v);
                cursor = b;
            }
        }
        rendered.push_str(&text[cursor..]);
        Ok(rendered)
    }
}

fn is_markdown(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|p| {
        matches!(
            p.1.to_ascii_lowercase().as_str(),
            "md" | "markdown" | "mdown" | "mkd"
        )
    })
}
