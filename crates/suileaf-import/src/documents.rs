//! Second pass over classified content. Keep non-executable source metadata attached to
//! the record that owns it, so independent protection can cover the original as well.
use super::{
    AV_LIMIT, DOCUMENT_LIMIT, Output, Source,
    assets::Files,
    av,
    catalog::{Catalog, Page, json_bytes, parent, stem},
    dates, object_id, render,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Tables = BTreeMap<String, String>;

pub(super) fn tables(
    source: &Source,
    idx: &Catalog,
    files: &mut Files<'_>,
    out: &mut Output<'_>,
) -> Result<Tables> {
    let mut known = Tables::new();
    for path in &idx.av {
        let raw = match source.read(path, AV_LIMIT).and_then(|raw| json_bytes(&raw)) {
            Ok(input) => input,
            Err(code) => {
                out.report.skip(path, code);
                continue;
            }
        };
        let Ok(av::Converted {
            table,
            mut rows,
            warnings,
            assets,
        }) = av::convert(&raw)
        else {
            out.report.skip(path, "invalidTable");
            continue;
        };
        let original = raw["id"].as_str().context("missing source table id")?;
        if known.contains_key(original) {
            out.report.skip(path, "duplicateId");
            continue;
        }
        known.insert(original.to_owned(), path.clone());
        for (code, n) in warnings {
            out.report.issue(path, &code, n);
        }
        let mut targets = BTreeMap::new();
        for url in assets {
            if let Some(target) = files.reference(path, "", &url, out)? {
                targets.insert(url, target);
            }
        }
        let media = table["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["kind"] == "attachment")
            .filter_map(|c| c["id"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        out.object(path, "table", table)?;
        out.report.counts.tables += 1;
        for mut row in rows.drain(..) {
            for col in &media {
                let Some(items) = row.get_mut(col.as_str()).and_then(Value::as_array_mut) else {
                    continue;
                };
                for item in items {
                    if let Some(target) = item.as_str().and_then(|s| targets.get(s)) {
                        *item = target.clone().into();
                    }
                }
            }
            out.object(path, "row", row)?;
            out.report.counts.rows += 1;
        }
    }
    Ok(known)
}

fn hierarchy(
    idx: &Catalog,
    path: &str,
    page: &Page,
    data: &mut Value,
    out: &mut Output<'_>,
) -> Vec<String> {
    let mut labels = vec![];
    let mut dir = parent(path);
    if idx.markdown {
        return dir
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    while !dir.is_empty() && dir != page.book {
        // 同一路径下的 .sy 排在 /子文档.sy 前面。二次读取中被跳过的
        // 父文档不能作为当前条目的挂载目标，仍需保留来源层级供核对。
        if let Some(ancestor) = idx.docs.get(&format!("{dir}.sy"))
            && out.emitted.contains(&ancestor.id)
        {
            if labels.is_empty() {
                data["parentId"] = ancestor.id.clone().into();
            }
            labels.push(ancestor.title.replace('/', "／"));
        } else {
            labels.push(dir.rsplit('/').next().unwrap_or_default().to_owned());
            out.report.issue(path, "missingParent", 1);
        }
        dir = parent(dir);
    }
    if let Some(meta) = idx.books.get(&page.book) {
        data["notebook"] = meta.clone();
        labels.push(meta["name"].as_str().unwrap_or_default().replace('/', "／"));
    }
    labels.reverse();
    labels
}

pub(super) fn notes(
    source: &Source,
    idx: &Catalog,
    tables: &Tables,
    files: &mut Files<'_>,
    out: &mut Output<'_>,
) -> Result<BTreeSet<String>> {
    let mut used = BTreeSet::new();
    for (path, page) in &idx.docs {
        let bytes = match source.read(path, DOCUMENT_LIMIT) {
            Ok(b) => b,
            Err(code) => {
                out.report.skip(path, code);
                continue;
            }
        };
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != page.hash {
            out.report.skip(path, "changedFile");
            continue;
        }
        let mut data = json!({"id":page.id,"title":page.title});
        let parents = hierarchy(idx, path, page, &mut data, out);
        let ambiguous = if idx.markdown {
            data["path"] = parents.join("/").into();
            let text =
                String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("source encoding changed"))?;
            data["body"] = files.markdown(path, text, out)?.into();
            dates::apply(&mut data, &Value::Null, "", &parents)
        } else {
            let doc = json_bytes(&bytes).map_err(|_| anyhow::anyhow!("source document changed"))?;
            // 所有层级共用笔记本路径，父子关系仅使用稳定标识。保留
            // 原始标题链用于日期推断与迁移核对，不生成同名虚拟目录。
            data["sourcePath"] = parents.join("/").into();
            data["path"] = parents
                .first()
                .context("missing notebook path")?
                .clone()
                .into();
            let raw_id = doc["ID"]
                .as_str()
                .or_else(|| doc["Properties"]["id"].as_str())
                .unwrap_or_else(|| stem(path));
            let mut rendered = render::render(&doc);
            out.report.counts.ordinary_tables += rendered.ordinary_tables;
            for (code, count) in &rendered.warnings {
                out.report.issue(path, code, *count);
            }
            let mut targets = BTreeMap::new();
            for raw in rendered.references {
                if let Some(owner) = idx.blocks.get(&raw).filter(|s| !s.is_empty()) {
                    let id = object_id("block", &raw);
                    targets.insert(id, owner.clone());
                } else {
                    out.report.issue(path, "missingReference", 1);
                }
            }
            if !targets.is_empty() {
                data["blockTargets"] = json!(targets);
            }
            for id in rendered.tables {
                if !tables.contains_key(&id) {
                    out.report.issue(path, "missingTable", 1);
                }
                used.insert(id);
            }
            let mut local_attachments = BTreeMap::new();
            for raw in rendered.assets {
                if let Some(target) = files.reference(path, &page.book, &raw, out)? {
                    local_attachments.insert(raw, target);
                }
            }
            if !targets.is_empty() || !local_attachments.is_empty() {
                rendered.body = render::render_bound(&doc, targets, local_attachments).body;
            }
            data["body"] = rendered.body.into();
            let mismatch = dates::apply(&mut data, &doc["Properties"], raw_id, &parents);
            if data["sourceIcon"].is_string() && !data["icon"].is_string() {
                out.report.issue(path, "unsupportedNode", 1);
            }
            data["siyuanId"] = raw_id.into();
            if !rendered.warnings.is_empty() {
                data["siyuanSource"] = doc;
            } else {
                data["siyuanProperties"] = doc["Properties"].clone();
            }
            mismatch
        };
        if ambiguous {
            out.report.issue(path, "ambiguousDate", 1);
        }
        if let Some(date) = data["date"].as_str() {
            out.report.counts.diaries += 1;
            if !out.report.dates.insert(date.to_owned()) {
                out.report.issue(path, "sameDay", 1);
            }
        }
        out.object(path, "note", data)?;
        out.report.counts.notes += 1;
    }
    Ok(used)
}
