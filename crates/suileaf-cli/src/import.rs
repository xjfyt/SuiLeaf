//! The CLI binds a core snapshot to the reviewed vault and the canonical
//! source directory. The core checks the exact snapshot again before commit.
use crate::{Error, Result, directory};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use suileaf_core::Service;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Format {
    Siyuan,
    Markdown,
}

fn summary(report: &Value) -> Value {
    let mut issues = BTreeMap::<&str, u64>::new();
    for issue in report["issues"].as_array().into_iter().flatten() {
        if let (Some(code), Some(count)) = (issue["code"].as_str(), issue["count"].as_u64()) {
            *issues.entry(code).or_default() += count;
        }
    }
    // Counts are a fixed numeric schema from suileaf-import. Omit individual
    // issue sources, file names, source snapshots and existing object IDs.
    json!({"counts":report["counts"], "incomplete":report["incomplete"], "issues":issues})
}

pub(super) fn run(
    service: &mut Service,
    vault: &str,
    dir: &Path,
    format: Format,
    source: &Path,
    reviewed: Option<&str>,
) -> Result<Value> {
    let invalid = || Error::new("invalidSource", "请选择独立于笔记库的本地来源目录");
    let path = directory(source)?;
    if dir.starts_with(&path) || path.starts_with(dir) {
        return Err(invalid());
    }
    let source = path.to_str().ok_or_else(invalid)?;
    let preview = service
        .call(json!({"op":"importPreview","format":format,"path":source}))
        .map_err(|_| Error::new("previewFailed", "无法预检，请核对来源目录和格式"))?;
    let snapshot = preview["fingerprint"].as_str().ok_or_else(invalid)?;
    let mut hash = Sha256::new();
    serde_json::to_writer(
        &mut hash,
        &("suileaf/import/1", vault, source, &format, snapshot),
    )
    .map_err(|_| invalid())?;
    let fingerprint = format!("{:x}", hash.finalize());
    let Some(reviewed) = reviewed else {
        let mut data = summary(&preview);
        data["fingerprint"] = fingerprint.into();
        return Ok(data);
    };
    if fingerprint != reviewed {
        return Err(Error::new(
            "reviewMismatch",
            "来源、目标或预检内容已变化，请重新预览",
        ));
    }
    service
        .check_open_vault(vault)
        .map_err(|_| Error::new("vaultChanged", "请核对当前笔记库"))?;
    let response = service
        .call(json!({"op":"import","format":format,"path":source,"fingerprint":snapshot}))
        .map_err(|_| Error::new("importFailed", "导入未完成，请核对来源和存储空间后重新预检"))?;
    let mut data = summary(&response["report"]);
    data["imported"] = response["imported"].clone();
    data["skipped"] = response["skipped"].clone();
    Ok(data)
}
