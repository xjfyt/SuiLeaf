//! File transfer boundary shared by all hosts. A migration may take minutes;
//! finish reading the selected tree and authenticate the snapshot *before*
//! opening the destination write transaction.
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use suileaf_store::Vault;
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

fn path(request: &Value) -> Result<&Path> {
    let value = request["path"].as_str().context("请先选择文件或目录")?;
    ensure!(!value.is_empty() && !value.contains('\0'), "路径无效");
    Ok(Path::new(value))
}

/// Dispatch the six file-related operations on an already unlocked vault.
/// Existing destination objects (including tombstones) are immutable here.
pub(super) fn run(vault: &mut Vault, request: &Value) -> Result<Value> {
    match request["op"].as_str() {
        Some("backup") => suileaf_backup::backup(vault, path(request)?),
        Some("export") => suileaf_backup::export(vault, path(request)?),
        Some("importPreview") => scan(request, |_| Ok(())),
        Some("import") => import(vault, request),
        Some("csvPreview") => parse_csv(request),
        Some("csvImport") => import_csv(vault, request),
        _ => bail!("未知的导入或导出命令"),
    }
}

fn scan(request: &Value, emit: impl FnMut(Value) -> Result<()>) -> Result<Value> {
    let format = request["format"].as_str().context("请选择导入格式")?;
    ensure!(matches!(format, "markdown" | "siyuan"), "不支持该导入格式");
    let mut report = suileaf_import::scan_with(path(request)?, format, emit)
        .context("预检或加密暂存失败，未写入笔记库，请核对来源和剩余空间")?;
    report["fingerprint"] = report["snapshot"].clone();
    Ok(report)
}

/// Lengths and record count come exclusively from in-process state. An
/// anonymous file cannot be swapped by replacing its pathname. The nonce and
/// ordinal bind every encrypted record to one slot in this migration only.
struct Staging {
    file: File,
    lengths: Vec<usize>,
    nonce: Uuid,
}

impl Staging {
    fn new(vault: &Vault) -> Result<Self> {
        Ok(Self {
            file: tempfile::tempfile_in(vault.directory())
                .context("无法在笔记库目录创建导入暂存文件")?,
            lengths: vec![],
            nonce: Uuid::new_v4(),
        })
    }

    fn aad(&self, index: usize) -> String {
        format!("suileaf/migration/v1/{}/{index}", self.nonce)
    }

    fn push(&mut self, vault: &Vault, mut item: Value) -> Result<()> {
        let plain = Zeroizing::new(serde_json::to_vec(&item)?);
        super::wipe(&mut item);
        drop(item);
        let sealed = vault.sync_seal(self.aad(self.lengths.len()).as_bytes(), &plain)?;
        self.file.write_all(&sealed)?;
        self.lengths.push(sealed.len());
        Ok(())
    }

    fn read(&mut self, vault: &Vault, index: usize) -> Result<Value> {
        let mut sealed = vec![0; self.lengths[index]];
        self.file.read_exact(&mut sealed)?;
        let plain = Zeroizing::new(vault.sync_open(self.aad(index).as_bytes(), &sealed)?);
        Ok(serde_json::from_slice(&plain)?)
    }

    fn commit(mut self, vault: &mut Vault) -> Result<Vec<String>> {
        self.file.rewind()?;
        let opener = vault.fork()?;
        let items = (0..self.lengths.len()).map(|i| self.read(&opener, i));
        vault.import_new(items)
    }
}

fn import(vault: &mut Vault, request: &Value) -> Result<Value> {
    let baseline = match request.get("fingerprint") {
        Some(value) => {
            let digest = value.as_str().context("预检指纹无效")?;
            ensure!(
                digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()),
                "预检指纹无效"
            );
            value.clone()
        }
        None => scan(request, |_| Ok(()))?["fingerprint"].take(),
    };
    let mut staged = Staging::new(vault)?;
    let mut report = scan(request, |item| staged.push(vault, item))?;
    ensure!(
        report["fingerprint"] == baseline,
        "来源已变化，未导入任何记录。请重新预检"
    );

    let total = staged.lengths.len();
    let skipped_source = report["counts"]["skipped"].as_u64().unwrap_or(0);
    let existing = staged
        .commit(vault)
        .context("导入事务失败，未提交本次改动")?;
    let imported = total - existing.len();
    let skipped = skipped_source + existing.len() as u64;
    report["counts"]["alreadyPresent"] = existing.len().into();
    report["counts"]["imported"] = imported.into();
    // Separate "already present" from source errors so a retry does not
    // masquerade as either a fresh import or an incomplete scan.
    report["alreadyPresent"] = Value::Array(existing.into_iter().map(Value::String).collect());
    let mut result = json!({"imported":imported, "skipped":skipped});
    result["report"] = report;
    Ok(result)
}

fn parse_csv(request: &Value) -> Result<Value> {
    suileaf_tables::parse_csv(request["text"].as_str().context("缺少表格文本")?)
}

// Iterate columns in schema order. serde_json map order can differ between
// standalone and mobile builds depending on Cargo feature unification.
fn csv_id(title: &str, parsed: &Value) -> Result<String> {
    fn feed(hasher: &mut Sha256, text: &str) {
        hasher.update((text.len() as u64).to_le_bytes());
        hasher.update(text);
    }
    let mut digest = Sha256::new();
    digest.update(b"suileaf/csv/v1\0");
    feed(&mut digest, title);
    let headers = parsed["columns"].as_array().context("缺少表头")?;
    digest.update((headers.len() as u64).to_le_bytes());
    let mut keys = Vec::with_capacity(headers.len());
    for header in headers {
        feed(&mut digest, header["name"].as_str().context("缺少列名")?);
        keys.push(header["id"].as_str().context("缺少列标识")?);
    }
    for row in parsed["rows"].as_array().context("缺少表格数据行")? {
        for key in &keys {
            feed(&mut digest, row[*key].as_str().context("单元格无效")?);
        }
    }
    Ok(format!("csv-{:x}", digest.finalize()))
}

fn import_csv(vault: &mut Vault, request: &Value) -> Result<Value> {
    let title = request["title"].as_str().unwrap_or("").trim();
    let title = if title.is_empty() {
        "导入的表格"
    } else {
        title
    };
    ensure!(
        title.len() <= 2048 && !title.contains(char::is_control),
        "表格标题无效"
    );
    let mut parsed = parse_csv(request)?;
    // Hash unambiguous length-prefixed title and parsed CSV. BOM differences,
    // quoted fields and platform line endings can represent the same table.
    let id = csv_id(title, &parsed)?;
    let rows = parsed["rows"].as_array_mut().context("缺少表格数据行")?;
    let rows = std::mem::take(rows);
    let count = rows.len();
    let table = json!({
        "id":id, "kind":"table", "data":{
            "title":title, "columns":parsed["columns"].take(), "views":[]
        }
    });
    // Ordinals preserve rows whose cell values legitimately coincide. They
    // also let retries retain local edits instead of inserting extra rows.
    let entries = rows.into_iter().enumerate().map(|(i, mut row)| {
        row["tableId"] = Value::String(id.clone());
        let mut item = json!({"id":format!("{id}-{i:06}"), "kind":"row"});
        item["data"] = row;
        Ok(item)
    });
    let skipped = vault
        .import_new(std::iter::once(Ok(table)).chain(entries))
        .context("表格导入失败，未提交本次改动")?;
    let skipped_rows = skipped.iter().filter(|item| **item != id).count();
    let saved = vault
        .get(&id, None)
        .context("同名同内容的表格已受保护或移入回收站")?;
    ensure!(
        saved["kind"] == "table" && saved["deleted"] == false,
        "原表不可用，请先从回收站恢复，或改用其他表名"
    );
    Ok(json!({"table":saved,"imported":count - skipped_rows,"skipped":skipped_rows}))
}
