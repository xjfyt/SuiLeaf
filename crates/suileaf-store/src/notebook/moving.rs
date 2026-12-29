//! Dragging an existing branch changes only its membership. A pure reorder
//! writes a device-local preference and never creates a document revision.
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Vault, check_revision, normalize_notebook_path,
    selection::{Tree, field},
};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Move {
    kind: String,
    id: String,
    rev: String,
    path: String,
    new_path: String,
    #[serde(default)]
    parent_id: String,
    #[serde(default)]
    parent_rev: String,
}

fn counts(updated: usize, locked: usize, conflicts: usize) -> Value {
    json!({"updated":updated, "skippedLocked":locked, "skippedConflicts":conflicts})
}

impl Vault {
    /// Run a synchronous planner against the write snapshot. The caller
    /// rechecks the displayed order and destination there, returning either a
    /// move descriptor or null, followed by the new local order. All writes
    /// roll back on failure. Refresh before retrying a changed selection.
    pub fn move_tree(
        &mut self,
        plan: impl FnOnce(&Vault) -> Result<(Value, Value)>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let (movement, order) = plan(self)?;
        let report = match serde_json::from_value::<Option<Move>>(movement)? {
            None => counts(0, 0, 0),
            Some(m) => match m.kind.as_str() {
                "note" => self.move_note_in_tx(&m)?,
                "notebook" => {
                    ensure!(
                        m.parent_id.is_empty()
                            && m.parent_rev.is_empty()
                            && self.revision(&m.rev)?.meta.id == m.id,
                        "notebook changed"
                    );
                    let result = self.rename_notebook_in_tx(&m.path, &m.new_path, &m.rev)?;
                    json!({"updated":result["updated"], "skippedLocked":result["skippedLocked"],
                        "skippedConflicts":result["skippedConflicts"]})
                }
                _ => bail!("unsupported move"),
            },
        };
        self.set_local_in_tx("tree-order-v1", &order)?;
        tx.commit()?;
        Ok(report)
    }

    fn move_note_in_tx(&self, m: &Move) -> Result<Value> {
        ensure!(
            m.new_path.is_empty() || m.new_path == normalize_notebook_path(&m.new_path)?,
            "invalid destination path"
        );
        ensure!(
            m.parent_id.is_empty() == m.parent_rev.is_empty(),
            "incomplete destination"
        );
        if !m.parent_id.is_empty() {
            // Unlike projection this walk rejects broken or cyclic ancestry.
            let chain = self.note_chain(&m.parent_id, Some(&m.id))?;
            let parent = chain.last().context("parent unavailable")?;
            ensure!(
                parent["rev"] == m.parent_rev && field(parent, "path") == m.new_path,
                "destination changed"
            );
        }
        let tree = Tree::read(self)?;
        let branch = tree.branch(&m.id, &m.rev, &m.path)?;
        let mut updated = 0;
        for row in branch {
            let id = field(row, "id");
            let heads = self.heads(id)?;
            check_revision(&heads, field(row, "rev"))?;
            let head = &heads[0];
            ensure!(
                head.meta.kind == "note"
                    && !head.meta.deleted
                    && !head.access.locked
                    && !self.inherited(id)?,
                "note unavailable"
            );
            let key = head.authenticated(self, None)?;
            let mut data = head.body(self, &key)?;
            // A legacy import may still store its previous ancestor chain.
            // Check the stored path even when both notebooks appear identical.
            if field(&data, "path") == m.new_path
                && (id != m.id || field(&data, "parentId") == m.parent_id)
            {
                continue;
            }
            // Preserve an old import's historical title chain without copying
            // a hidden ancestor back from storage into the displayed path.
            if data["siyuanId"].is_string() && data["sourcePath"].is_null() {
                data["sourcePath"] = json!(row["sourcePath"].as_str().unwrap_or(&m.path));
            }
            data["path"] = json!(m.new_path);
            if id == m.id {
                data["parentId"] = json!((!m.parent_id.is_empty()).then_some(&m.parent_id));
            }
            self.check_links(id, "note", &data, false, None)?;
            self.append(id, "note", &heads, &head.access, &key, &data, false, false)?;
            updated += 1;
        }
        Ok(counts(updated, tree.locked, tree.conflicts))
    }
}
