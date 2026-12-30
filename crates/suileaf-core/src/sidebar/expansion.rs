//! 侧栏折叠仅保存在当前库的本机设置中，不参与树排序、记录修订或同步。
use super::{layout::Snapshot, text};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use suileaf_store::Vault;

const KEY: &str = "tree-expansion-v1";

fn preferences(vault: &Vault) -> Result<BTreeMap<String, bool>> {
    Ok(serde_json::from_value(
        vault.get_local(KEY)?.unwrap_or_else(|| json!({})),
    )?)
}

// 旧库的隐式路径可能来自标题，避免在偏好里额外留存路径文本。
fn local_key(key: &str) -> String {
    if key.starts_with("path:") {
        format!("path:{:x}", Sha256::digest(key))
    } else {
        key.to_owned()
    }
}

pub(crate) struct Branches(HashSet<String>);

impl Branches {
    pub(super) fn new(snapshot: &Snapshot) -> Self {
        let mut keys = HashSet::from(["favorites".into(), "recent".into(), "notebooks".into()]);
        for dir in &snapshot.dirs {
            let id = dir["id"].as_str().unwrap_or_default();
            if id.is_empty() {
                if let Some(path) = dir["path"].as_str() {
                    keys.insert(format!("path:{path}"));
                }
            } else {
                keys.insert(format!("book:{id}"));
            }
        }
        // project_note_tree 已剔除不可见父项、断链和循环。
        for parent in snapshot
            .notes
            .iter()
            .filter_map(|row| row["parentId"].as_str())
            .filter(|s| !s.is_empty())
        {
            keys.insert(format!("note:{parent}"));
        }
        Self(keys)
    }

    pub(super) fn read(&self, vault: &Vault) -> Result<Value> {
        let prefs = preferences(vault)?;
        let mut result = json!({});
        if !prefs.is_empty() {
            for key in &self.0 {
                if let Some(&expanded) = prefs.get(&local_key(key)) {
                    result[key] = Value::Bool(expanded);
                }
            }
        }
        Ok(result)
    }
}

pub(super) fn set(
    vault: &mut Vault,
    req: &Value,
    branches: &mut Option<Branches>,
) -> Result<Value> {
    ensure!(
        text(req, "vaultId")? == vault.vault_id(),
        "笔记库已切换，请刷新目录"
    );
    let key = text(req, "key")?;
    let expanded = req["expanded"].as_bool().context("请指定目录展开状态")?;
    let visible = match branches {
        Some(current) => current,
        None => branches
            .insert(vault.read_snapshot(|db| Ok(Branches::new(&Snapshot::load(db, false)?)))?),
    };
    ensure!(visible.0.contains(key), "目录条目已变化，请刷新目录");
    let mut prefs = preferences(vault)?;
    if prefs.insert(local_key(key), expanded) != Some(expanded) {
        vault
            .set_local(KEY, &serde_json::to_value(prefs)?)
            .context("本机目录展开状态未保存")?;
    }
    Ok(json!({}))
}
