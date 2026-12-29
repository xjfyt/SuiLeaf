//! A sidebar selection is a snapshot of visible records, never permission to
//! delete whatever happens to be under a path when the user confirms.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    Vault, check_revision,
    selection::{Tree, field, in_book},
};

#[cfg(test)]
mod tests;

struct Plan {
    targets: Vec<(String, String)>,
    report: Value,
}

fn digest(data: impl serde::Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&data)?)))
}

impl Plan {
    fn read(vault: &Vault, kind: &str, id: &str, rev: &str, path: &str) -> Result<Self> {
        let tree = Tree::read(vault)?;
        let rows = match kind {
            "notebook" => tree.book(id, rev, path)?,
            "note" => tree.branch(id, rev, path)?,
            _ => bail!("invalid trash selection"),
        };
        let count = |k: &str| rows.iter().filter(|r| r["kind"] == k).count();
        let targets: Vec<_> = rows
            .iter()
            .map(|r| (field(r, "id").to_owned(), field(r, "rev").to_owned()))
            .collect();
        let token = digest((
            vault.vault_id(),
            kind,
            id,
            rev,
            path,
            &targets,
            tree.locked,
            tree.conflicts,
        ))?;
        let report = json!({
            "token":token, "ids":targets.iter().map(|t| &t.0).collect::<Vec<_>>(),
            "notes":count("note"), "notebooks":count("notebook"), "tables":count("table"),
            // Only report vault-wide totals. Hidden membership is never inferred.
            "skippedLocked":tree.locked, "skippedConflicts":tree.conflicts,
        });
        Ok(Self { targets, report })
    }
}

impl Vault {
    /// Preview the visible subtree and return counts, IDs and a revision token.
    /// An implicit notebook has empty id and rev. Supply the displayed path
    /// for both kinds. A changed or unavailable root requires a fresh snapshot.
    pub fn trash_plan(&self, kind: &str, id: &str, rev: &str, path: &str) -> Result<Value> {
        self.read(|| Ok(Plan::read(self, kind, id, rev, path)?.report))
    }

    /// Recompute the entire plan under a writer reservation before appending
    /// soft deletions. On error, no member changes. Refresh before retrying.
    /// Keep the returned undo list intact for a single atomic undo.
    pub fn trash_tree(
        &mut self,
        kind: &str,
        id: &str,
        rev: &str,
        path: &str,
        token: &str,
    ) -> Result<Value> {
        let tx = self.write()?;
        let Plan {
            targets,
            mut report,
        } = Plan::read(self, kind, id, rev, path)?;
        ensure!(report["token"] == token, "trash selection changed");
        // Bind each encrypted marker to the complete set of live revisions.
        // Individual recovery still follows each tombstone's single parent.
        let marker = json!({
            "trashBatch":digest(&targets)?,
            "trashRoot":(kind == "notebook").then_some(path),
        });
        let mut undo = Vec::with_capacity(targets.len());
        for (id, rev) in targets {
            let saved = self.delete_in_tx(&id, &rev, None, &marker)?;
            undo.push(json!({"id":id,"rev":saved["rev"]}));
        }
        report["undo"] = Value::Array(undo);
        tx.commit()?;
        Ok(report)
    }

    /// Restore exactly one complete batch. Changed heads, reused notebook
    /// paths, permission changes and invalid lists leave all records untouched.
    pub fn undo_trash(&mut self, items: &Value) -> Result<()> {
        let items = items
            .as_array()
            .filter(|a| !a.is_empty())
            .context("missing trash batch")?;
        let tx = self.write()?;
        let mut targets = Vec::with_capacity(items.len());
        let mut batch = None;
        for item in items {
            let id = field(item, "id");
            let heads = self.heads(id)?;
            check_revision(&heads, field(item, "rev"))?;
            let current = &heads[0];
            ensure!(
                current.meta.deleted
                    && !current.access.locked
                    && matches!(current.meta.kind.as_str(), "note" | "notebook" | "table")
                    && !self.inherited(id)?,
                "trash item unavailable"
            );
            let [parent] = current.meta.parents.as_slice() else {
                bail!("invalid trash marker")
            };
            let key = current.authenticated(self, None)?;
            let marker = current.body(self, &key)?;
            ensure!(
                batch.get_or_insert_with(|| marker.clone()) == &marker,
                "mixed trash batches"
            );
            targets.push((id, parent.to_owned()));
        }
        let batch = batch.context("missing trash marker")?;
        ensure!(
            batch["trashBatch"] == digest(&targets)?,
            "incomplete trash batch"
        );
        if let Some(root) = batch["trashRoot"].as_str() {
            // An implicit notebook has no notebook record to collide with.
            // Do not merge it into a new group created after confirmation.
            ensure!(
                !Tree::read(self)?.rows.iter().any(|r| in_book(r, root)),
                "notebook path reused"
            );
        }
        for item in items {
            self.restore_in_tx(field(item, "id"), field(item, "rev"), "", None)?;
        }
        tx.commit()?;
        Ok(())
    }
}
