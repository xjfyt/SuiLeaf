//! 显式明文导出。只处理当前快照中的可见内容，文件名由本模块生成。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};
use base64::{engine::general_purpose::STANDARD, read::DecoderReader};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use suileaf_store::{Vault, normalize_notebook_path};
use suileaf_tables::{export_csv, ledger_table, query};

mod tree;

const MAX_ASSET_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
struct Report {
    locked: usize,
    conflicts: usize,
    deleted: usize,
    unsupported: usize,
    excluded: usize,
    orphan_assets: usize,
    too_large: usize,
    missing: usize,
    csv_skipped: usize,
    formula_errors: usize,
    reduced_hierarchy: usize,
    omitted_icons: usize,
    rows: usize,
}

impl Report {
    fn include(&mut self, obj: &Value) -> bool {
        if obj["deleted"] == true {
            self.deleted += 1;
        } else if obj["locked"] == true {
            self.locked += 1;
        } else if obj["conflict"] == true {
            self.conflicts += 1;
        } else if obj["locked"] != false
            || obj["deleted"] != false
            || !matches!(obj.get("conflict"), None | Some(Value::Bool(false)))
        {
            // 无法判断是否有权解密时，拒绝导出。
            self.excluded += 1;
        } else {
            return true;
        }
        false
    }

    fn finish(self, notebooks: usize, notes: usize, tables: usize, assets: usize) -> Value {
        let skipped = self.locked
            + self.conflicts
            + self.unsupported
            + self.excluded
            + self.orphan_assets
            + self.too_large;
        json!({
            "notebooks": notebooks, "notes": notes, "tables": tables, "rows": self.rows, "assets": assets,
            "excludedLocked": self.locked, "conflicts": self.conflicts, "deleted": self.deleted,
            "unsupported": self.unsupported, "excludedRelated": self.excluded,
            "orphanAssets": self.orphan_assets, "oversizedAssets": self.too_large,
            "missingAssets": self.missing, "csvSkipped": self.csv_skipped,
            "formulaErrors": self.formula_errors, "skipped": skipped,
            "reducedHierarchy": self.reduced_hierarchy, "omittedIcons": self.omitted_icons,
            "incomplete": skipped + self.missing + self.csv_skipped + self.formula_errors
                + self.reduced_hierarchy + self.omitted_icons > 0
        })
    }
}

fn id(v: &Value) -> Result<&str> {
    v["id"]
        .as_str()
        .filter(|s| valid_id(s))
        .context("导出记录标识无效")
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

// 明文标题只保留一小段安全字符。摘要后缀区分同名、大小写和规范化后重名的对象。
fn stem(title: &str, id: &str) -> String {
    let name: String = title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '一'..='龥' | '-' | '_'))
        .take(24)
        .collect();
    let digest = format!("{:x}", Sha256::digest(id.as_bytes()));
    format!(
        "{}-{}",
        if name.is_empty() { "item" } else { &name },
        &digest[..24]
    )
}

fn subdir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    Ok(())
}

fn write_new(path: &Path, write: impl FnOnce(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = BufWriter::new(options.open(path)?);
    write(&mut out)?;
    out.flush()?;
    out.get_ref().sync_all()?;
    Ok(())
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    write_new(path, |out| Ok(out.write_all(text.as_bytes())?))
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    write_new(path, |out| Ok(serde_json::to_writer_pretty(out, value)?))
}

fn visible_owner(record: &Value, notes: &BTreeMap<String, String>) -> bool {
    match record.get("noteId") {
        None | Some(Value::Null) => true,
        Some(Value::String(owner)) => owner.is_empty() || notes.contains_key(owner),
        _ => false,
    }
}

enum Target {
    Asset(String, bool),
    Wiki(String, String),
}
type Edits = BTreeMap<usize, (Range<usize>, Target)>;

// 只改解析器认出的目标区间。相同标识出现在代码、标题或替代文本中时保持原文。
fn links(text: &str) -> Edits {
    let mut result = BTreeMap::new();
    let mut events = Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_WIKILINKS)
        .into_offset_iter();
    while let Some((event, span)) = events.next() {
        let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            },
        ) = event
        else {
            continue;
        };
        let src = &text[span.clone()];
        if matches!(link_type, LinkType::WikiLink { .. }) {
            if let Some(inner) = src
                .trim_start_matches('!')
                .strip_prefix("[[")
                .and_then(|t| t.strip_suffix("]]"))
            {
                let (name, label) = inner.split_once('|').unwrap_or((inner, inner));
                result.insert(span.start, (span, Target::Wiki(name.into(), label.into())));
            }
            continue;
        }
        let Some(asset) = dest_url.strip_prefix("asset://").filter(|s| valid_id(s)) else {
            continue;
        };
        let edit = match link_type {
            LinkType::Autolink => span,
            LinkType::Inline => {
                let Some(start) = src.rfind("](") else {
                    continue;
                };
                destination(text, span.start + start + 2..span.end, &dest_url).unwrap_or_default()
            }
            LinkType::Reference | LinkType::Shortcut | LinkType::Collapsed => {
                let Some(def) = events.reference_definitions().get(&id) else {
                    continue;
                };
                let Some(start) = text[def.span.clone()].find("]:") else {
                    continue;
                };
                destination(text, def.span.start + start + 2..def.span.end, &dest_url)
                    .unwrap_or_default()
            }
            _ => continue,
        };
        if !edit.is_empty() {
            result.insert(
                edit.start,
                (
                    edit,
                    Target::Asset(asset.to_owned(), link_type == LinkType::Autolink),
                ),
            );
        }
    }
    result
}

fn destination(text: &str, span: Range<usize>, url: &str) -> Option<Range<usize>> {
    let tail = text.get(span.clone())?.trim_start();
    let tail = tail.strip_prefix('<').unwrap_or(tail);
    let start = span.end - tail.len();
    tail.starts_with(url).then_some(start..start + url.len())
}

fn render(
    text: &str,
    edits: Edits,
    assets: &BTreeMap<String, Value>,
    files: &BTreeMap<String, String>,
) -> String {
    let mut body = String::new();
    let mut offset = 0;
    for (_, (span, target)) in edits {
        if span.start < offset {
            continue;
        }
        let replacement = match target {
            Target::Asset(id, auto) => {
                let Some(path) = assets.get(&id).and_then(|v| v["file"].as_str()) else {
                    continue;
                };
                if auto {
                    format!("[附件]({path})")
                } else {
                    path.to_owned()
                }
            }
            Target::Wiki(target, label) => {
                let Some(path) = files.get(&target) else {
                    continue;
                };
                let escaped = label
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                format!("[{escaped}]({path})")
            }
        };
        body.push_str(&text[offset..span.start]);
        body.push_str(&replacement);
        offset = span.end;
    }
    body.push_str(&text[offset..]);
    body
}

// 表格仅从附件类型列收集引用。普通文本、公式或设置中出现的 ID 不构成导出附件的依据。
fn collect_attachments(table: &Value, rows: &[Value], ids: &mut BTreeSet<String>) {
    for col in table["columns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["kind"] == "attachment")
    {
        let Some(key) = col["id"].as_str() else {
            continue;
        };
        for row in rows {
            let cell = &row[key];
            let entries = cell
                .as_array()
                .map_or(std::slice::from_ref(cell), Vec::as_slice);
            for value in entries {
                if let Some(id) = value
                    .as_str()
                    .and_then(|s| s.strip_prefix("asset://"))
                    .filter(|s| valid_id(s))
                {
                    ids.insert(id.into());
                }
            }
        }
    }
}

fn write_asset(dir: &Path, obj: &Value, stats: &mut Report) -> Result<Option<Value>> {
    let name = obj["name"].as_str().unwrap_or_default();
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let suffix = match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "heic" | "pdf" | "mp3" | "mp4"
        | "m4a" | "wav" | "txt" | "docx" | "xlsx" | "pptx" | "zip" => ext.as_str(),
        _ => "bin",
    };
    let path = format!("assets/{}.{suffix}", stem("asset", id(obj)?));
    let data = obj["base64"].as_str().context("附件缺少编码数据")?;
    let expected = (data.len() / 4 * 3)
        .saturating_sub(data.ends_with('=') as usize + data.ends_with("==") as usize);
    if expected > MAX_ASSET_BYTES {
        stats.too_large += 1;
        return Ok(None);
    }
    let mut hash = Sha256::new();
    write_new(&dir.join(&path), |out| {
        let mut input = DecoderReader::new(data.as_bytes(), &STANDARD);
        let mut count = 0;
        let mut chunk = [0u8; 8192];
        loop {
            let n = input
                .read(&mut chunk)
                .map_err(|_| anyhow!("附件解码失败"))?;
            if n == 0 {
                break;
            }
            count += n;
            ensure!(count <= expected, "附件超出预期大小");
            hash.update(&chunk[..n]);
            out.write_all(&chunk[..n])?;
        }
        ensure!(count == expected, "附件大小校验失败");
        Ok(())
    })?;
    let digest = format!("{:x}", hash.finalize());
    if let Some(saved) = obj.get("sha256").filter(|v| !v.is_null()) {
        ensure!(
            saved
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(&digest)),
            "附件内容校验失败"
        );
    }
    Ok(Some(
        json!({"id":id(obj)?, "file":path, "name":name, "mime":obj["mime"], "bytes":expected, "sha256":digest}),
    ))
}

fn write_table(
    dir: &Path,
    mut table: Value,
    mut rows: Vec<Value>,
    stats: &mut Report,
) -> Result<Value> {
    // 源应用的缓存可能含未能匹配到现有行的旧值，不能随明文表定义一起带出。
    table
        .as_object_mut()
        .context("表格定义无效")?
        .retain(|key, value| {
            (key == "path" && value.is_string())
                || matches!(
                    key.as_str(),
                    "id" | "kind" | "title" | "columns" | "views" | "viewId"
                )
        });
    // 只保留当前列及归属信息，隐藏的导入原件和删列残值仍可从加密备份恢复。
    let fields = table["columns"]
        .as_array()
        .context("无法确定可导出的列")?
        .iter()
        .filter_map(|col| col["id"].as_str())
        .collect::<BTreeSet<_>>();
    for row in &mut rows {
        row.as_object_mut().context("表格行无效")?.retain(|key, _| {
            fields.contains(key.as_str())
                || matches!(
                    key.as_str(),
                    "id" | "kind" | "tableId" | "noteId" | "currency"
                )
        });
    }
    let key = id(&table)?.to_owned();
    let base = format!(
        "tables/{}",
        stem(table["title"].as_str().unwrap_or("table"), &key)
    );
    let filename = format!("{base}.json");
    // CSV 不可表示的列、超出限制或公式异常的表，仍能由 JSON 取出全部原始行。
    let csv = query(&table, &rows, &json!({})).ok().and_then(|values| {
        stats.formula_errors += values["errors"].as_array().map_or(0, Vec::len);
        let computed = values["rows"].as_array()?;
        (computed.len() == rows.len())
            .then(|| export_csv(&table, computed).ok())
            .flatten()
    });
    let csv_path = if let Some(csv) = csv {
        let path = format!("{base}.csv");
        write_text(&dir.join(&path), &csv)?;
        Some(path)
    } else {
        stats.csv_skipped += 1;
        None
    };
    stats.rows += rows.len();
    let mut snapshot = json!({});
    snapshot["table"] = table;
    snapshot["rows"] = Value::Array(rows);
    write_json(&dir.join(&filename), &snapshot)?;
    Ok(json!({"id":key, "file":filename, "csv":csv_path}))
}

/// 在调用方的只读快照和私有空目录中写明文。失败时调用方丢弃临时目录，禁止发布部分结果。
pub(crate) fn write_export(vault: &Vault, dir: &Path) -> Result<Value> {
    ensure!(
        dir.symlink_metadata()?.is_dir() && fs::read_dir(dir)?.next().is_none(),
        "明文导出需要空目录"
    );
    subdir(&dir.join("assets"))?;
    subdir(&dir.join("tables"))?;
    let mut stats = Report::default();
    let mut files = BTreeMap::new();
    let mut notebooks = Vec::new();
    let mut notes = Vec::new();
    let mut row_objects = Vec::new();
    let mut tables = BTreeMap::new();
    let mut available = BTreeMap::new();
    let mut referenced = BTreeSet::new();
    let records = vault.list().map_err(|_| anyhow!("无法读取导出快照"))?;
    if !records.iter().any(|v| v["id"] == "ledger") {
        tables.insert("ledger".to_string(), (ledger_table(), Vec::new()));
    }
    for obj in records {
        if !stats.include(&obj) {
            continue;
        }
        let key = id(&obj)?.to_owned();
        match obj["kind"].as_str() {
            Some("notebook") => {
                // 笔记本是有独立身份的记录，不能只靠笔记反推。逻辑路径从不参与文件系统寻址。
                let path = obj["path"].as_str().context("笔记本缺少逻辑路径")?;
                ensure!(normalize_notebook_path(path)? == path, "笔记本逻辑路径无效");
                let mut book = json!({"id": key, "path": path});
                if let Some(icon) = obj["icon"].as_str() {
                    book["icon"] = json!(icon);
                }
                notebooks.push(book);
            }
            Some("note") => {
                let edits = links(obj["body"].as_str().context("笔记缺少正文")?);
                for (_, target) in edits.values() {
                    if let Target::Asset(id, _) = target {
                        referenced.insert(id.clone());
                    }
                }
                let filename = format!("{}.md", stem(obj["title"].as_str().unwrap_or(""), &key));
                files.insert(key, filename);
                notes.push((obj, edits));
            }
            Some("asset") => {
                available.insert(key, obj);
            }
            Some("table") => {
                tables.insert(key, (obj, Vec::new()));
            }
            Some("row") => row_objects.push(obj),
            _ => stats.unsupported += 1,
        }
    }
    tables.retain(|_, (table, _)| {
        let visible = visible_owner(table, &files);
        if !visible {
            stats.excluded += 1;
        }
        visible
    });
    for row in row_objects {
        let parent = row["tableId"].as_str().and_then(|k| tables.get_mut(k));
        if let Some((_, rows)) = parent
            && visible_owner(&row, &files)
        {
            rows.push(row);
        } else {
            stats.excluded += 1;
        }
    }
    for (table, rows) in tables.values() {
        collect_attachments(table, rows, &mut referenced);
    }
    let mut assets = BTreeMap::new();
    for key in referenced {
        let Some(meta) = available.remove(&key) else {
            stats.missing += 1;
            continue;
        };
        let obj = vault.get(&key, None).map_err(|_| anyhow!("读取附件失败"))?;
        ensure!(
            id(&obj)? == key && obj["rev"] == meta["rev"] && obj["kind"] == "asset",
            "附件状态已变更"
        );
        ensure!(stats.include(&obj), "附件权限已变更");
        if !visible_owner(&obj, &files)
            || obj["tableId"]
                .as_str()
                .is_some_and(|t| !t.is_empty() && !tables.contains_key(t))
        {
            stats.excluded += 1;
        } else if let Some(entry) = write_asset(dir, &obj, &mut stats)? {
            assets.insert(key, entry);
        }
    }
    stats.orphan_assets = available.len();
    let mut table_index = Vec::new();
    for (key, (table, rows)) in tables {
        let entry = write_table(dir, table, rows, &mut stats)?;
        let path = entry["csv"]
            .as_str()
            .or_else(|| entry["file"].as_str())
            .context("缺少导出路径")?;
        files.insert(format!("table:{key}"), path.to_owned());
        table_index.push(entry);
    }
    let mut note_index = tree::project(&notes, &notebooks, &mut stats);
    for ((obj, edits), entry) in notes.into_iter().zip(&mut note_index) {
        let path = files.get(id(&obj)?).context("笔记索引不完整")?;
        let body = render(
            obj["body"].as_str().context("笔记缺少正文")?,
            edits,
            &assets,
            &files,
        );
        write_text(&dir.join(path), &body)?;
        entry["file"] = json!(path);
        for field in [
            "id",
            "title",
            "date",
            "tags",
            "favorite",
            "createdAt",
            "updatedAt",
        ] {
            if let Some(value) = obj.get(field) {
                entry[field] = value.clone();
            }
        }
    }
    let report = stats.finish(
        notebooks.len(),
        note_index.len(),
        table_index.len(),
        assets.len(),
    );
    let manifest = json!({
        "schemaVersion": 1, "report": report, "notebooks": notebooks,
        "notes": note_index, "tables": table_index, "assets": assets,
    });
    write_json(&dir.join("manifest.json"), &manifest)?;
    #[cfg(unix)]
    for subdir in ["assets", "tables"] {
        File::open(dir.join(subdir))?.sync_all()?;
    }
    Ok(report)
}

#[cfg(test)]
#[path = "export_tests.rs"]
mod tests;
