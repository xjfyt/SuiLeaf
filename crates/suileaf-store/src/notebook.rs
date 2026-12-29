//! Explicit notebooks are normal revisioned records. Membership is a virtual
//! path on notes and tables, never a file name or a filesystem operation.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::{
    Vault,
    access::{Access, Ring},
    domain_key,
    record::{Record, check_revision},
};

#[cfg(test)]
mod tests;

mod icon;
mod moving;
mod selection;
mod trash;

impl Record {
    /// Called for both local writes and authenticated remote replay. A
    /// notebook is only a group label. It cannot own or protect its children.
    pub(crate) fn validate_notebook(&self, vault: &Vault, data: &[u8]) -> Result<()> {
        ensure!(
            data.len() <= 8192 && self.meta.links.is_empty() && !self.access.locked,
            "invalid notebook envelope"
        );
        let ring = self.authenticated(vault, None)?;
        let body = self.decode(&ring, data)?;
        if !self.meta.deleted {
            let path = body["path"].as_str().context("missing notebook path")?;
            ensure!(
                body.as_object().is_some_and(|obj| obj
                    .keys()
                    .all(|key| matches!(key.as_str(), "path" | "icon")))
                    && normalize_notebook_path(path)? == path
                    && body.get("icon").is_none_or(icon::valid_field),
                "invalid notebook record"
            );
        }
        Ok(())
    }
}

/// Canonical paths use slash separators. Case and Unicode spelling are kept
/// exactly as supplied, independent of the host's filesystem.
pub fn normalize_notebook_path(path: &str) -> Result<String> {
    ensure!(
        !path.contains('\\') && !path.chars().any(char::is_control),
        "invalid characters in notebook path"
    );
    let mut canonical = String::new();
    for (depth, part) in path.split('/').enumerate() {
        let part = part.trim();
        ensure!(
            depth < 32 && !matches!(part, "" | "." | "..") && part.chars().count() <= 128,
            "invalid notebook path segment"
        );
        if depth != 0 {
            canonical.push('/');
        }
        canonical.push_str(part);
        ensure!(canonical.len() <= 1024, "notebook path is too long");
    }
    Ok(canonical)
}

/// The boundary check prevents moving "日记本" when renaming "日记".
fn at_or_below(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|part| part.starts_with('/'))
}

#[derive(Default)]
struct MovePlan {
    // Never retain unrelated record contents while traversing a large vault.
    changes: Vec<(String, String, String)>,
    locked: usize,
    conflicts: usize,
    deleted: usize,
}

impl MovePlan {
    fn include(&mut self, item: Value, source: &str, target: &str) -> Result<()> {
        if item["conflict"] == true {
            self.conflicts += 1;
        } else if item["deleted"] == true {
            self.deleted += 1;
        } else if item["locked"] == true {
            self.locked += 1;
        } else if let Some(path) = item["path"].as_str().filter(|p| !p.is_empty()) {
            // Imported records can have legacy display paths. Unrelated ones
            // are left untouched. Never fabricate a truncated replacement.
            let canonical = normalize_notebook_path(path);
            let path = canonical.as_deref().unwrap_or(path);
            if at_or_below(path, source) {
                let dest = normalize_notebook_path(&format!("{target}{}", &path[source.len()..]))?;
                self.changes.push((
                    item["id"]
                        .as_str()
                        .context("missing object id")?
                        .to_string(),
                    item["rev"]
                        .as_str()
                        .context("missing revision")?
                        .to_string(),
                    dest,
                ));
            } else {
                ensure!(
                    !at_or_below(path, target),
                    "destination notebook already exists"
                );
            }
        }
        Ok(())
    }
}

impl Vault {
    pub(crate) fn ensure_notebook_available(
        &self,
        path: &str,
        except_id: Option<&str>,
    ) -> Result<()> {
        let mut exists = false;
        self.visit_kind("notebook", |item| {
            if item["id"].as_str() != except_id && item["path"] == path {
                exists = true;
            }
        })?;
        ensure!(!exists, "notebook already exists");
        Ok(())
    }

    pub fn create_notebook(&mut self, path: &str) -> Result<Value> {
        let path = normalize_notebook_path(path)?;
        let tx = self.write()?;
        let result = self.create_notebook_in_tx(&path)?;
        tx.commit()?;
        Ok(result)
    }

    // Caller has validated the path and holds the write reservation.
    pub(crate) fn create_notebook_in_tx(&self, path: &str) -> Result<Value> {
        self.insert_notebook(path, None)
    }

    fn insert_notebook(&self, path: &str, icon: Option<&str>) -> Result<Value> {
        self.ensure_notebook_available(path, None)?;
        // Two offline devices creating the same path should produce two
        // candidates for the same object. A rename never changes that ID.
        // Reusing a former name allocates the next free incarnation.
        let mut generation = 0_u64;
        let id = loop {
            let purpose = format!("suileaf/notebook-id/1/{generation}/{path}");
            let digest = domain_key(&self.master, purpose.as_bytes());
            let id = format!("nb_{}", hex::encode(&digest[..]));
            let heads = self.heads(&id)?;
            if heads.is_empty() {
                break id;
            }
            ensure!(
                heads.len() == 1 && !heads[0].access.locked,
                "resolve or unlock the existing notebook first"
            );
            generation = generation
                .checked_add(1)
                .context("notebook limit reached")?;
        };
        let (access, ring) = Access::create(&self.master, &id, None, &[])?;
        self.append(
            &id,
            "notebook",
            &[],
            &access,
            &ring,
            &icon::body(path, icon),
            false,
            false,
        )
    }

    fn editable_notebook(&self, path: &str, rev: &str) -> Result<(Record, Ring, Value)> {
        let root = self.revision(rev)?;
        ensure!(
            root.meta.kind == "notebook" && !root.meta.deleted && !root.access.locked,
            "not an editable notebook"
        );
        let id = &root.meta.id;
        check_revision(&self.heads(id)?, rev)?;
        ensure!(!self.inherited(id)?, "inaccessible notebook");
        let key = root.authenticated(self, None)?;
        let body = root.body(self, &key)?;
        ensure!(body["path"] == path, "notebook path changed");
        self.ensure_notebook_available(path, Some(id))?;
        Ok((root, key, body))
    }

    /// Reserve the writer before examining the source, checking for destination
    /// collisions, or calculating moves. No record is changed during the scan.
    pub fn rename_notebook(&mut self, path: &str, new_path: &str, rev: &str) -> Result<Value> {
        let tx = self.write()?;
        let result = self.rename_notebook_in_tx(path, new_path, rev)?;
        tx.commit()?;
        Ok(result)
    }

    fn rename_notebook_in_tx(&self, path: &str, new_path: &str, rev: &str) -> Result<Value> {
        let source = normalize_notebook_path(path)?;
        let target = normalize_notebook_path(new_path)?;
        ensure!(
            !at_or_below(&target, &source),
            "cannot move a notebook into itself"
        );
        let (root, _, _) = self.editable_notebook(&source, rev)?;
        let root_id = &root.meta.id;
        let mut plan = MovePlan::default();
        for kind in ["notebook", "note", "table"] {
            let mut status = Ok(());
            self.visit_kind(kind, |item| {
                if status.is_ok() {
                    status = plan.include(item, &source, &target);
                }
            })?;
            status?;
        }
        let mut result = None;
        for (id, expected, next_path) in &plan.changes {
            let heads = self.heads(id)?;
            check_revision(&heads, expected)?;
            let item = &heads[0];
            ensure!(
                !item.meta.deleted && !item.access.locked && !self.inherited(id)?,
                "notebook membership changed"
            );
            let ring = item.authenticated(self, None)?;
            let mut body = item.body(self, &ring)?;
            body["path"] = json!(next_path);
            self.check_links(id, &item.meta.kind, &body, false, None)?;
            let saved = self.append(
                id,
                &item.meta.kind,
                &heads,
                &item.access,
                &ring,
                &body,
                false,
                false,
            )?;
            if id == root_id {
                result = Some(saved);
            }
        }
        let mut result = result.context("missing source notebook")?;
        result["updated"] = json!(plan.changes.len());
        // These are vault-wide counts. A lock deliberately hides the path.
        result["skippedLocked"] = json!(plan.locked);
        result["skippedDeleted"] = json!(plan.deleted);
        result["skippedConflicts"] = json!(plan.conflicts);
        Ok(result)
    }
}
