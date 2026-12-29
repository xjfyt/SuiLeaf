//! Project only the same visible membership used by the sidebar. Both
//! drag-and-drop and trash operations expand selections from this snapshot.
use super::{Vault, at_or_below, normalize_notebook_path};
use crate::project_note_tree;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Tree {
    pub(super) rows: Vec<Value>,
    pub(super) locked: usize,
    pub(super) conflicts: usize,
}

pub(super) fn field<'a>(row: &'a Value, name: &str) -> &'a str {
    row[name].as_str().unwrap_or_default()
}

pub(super) fn in_book(row: &Value, root: &str) -> bool {
    // The desktop may have grouped an old import with extra slashes or
    // spaces. Match the same visible segments, including their boundaries.
    let path = field(row, "path")
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    at_or_below(&path, root)
}

impl Tree {
    pub(super) fn read(vault: &Vault) -> Result<Self> {
        let mut tree = Self::default();
        for kind in ["notebook", "note", "table"] {
            vault.visit_kind(kind, |mut row| {
                if row["deleted"] == true || row["id"] == "ledger" {
                    return;
                }
                if row["conflict"] == true {
                    tree.conflicts += 1;
                } else if row["locked"] == true {
                    tree.locked += 1;
                } else {
                    // Match the sidebar projection for older SiYuan imports
                    // and detached children. Do not retain text or assets.
                    let mut brief = json!({});
                    for key in [
                        "id",
                        "kind",
                        "rev",
                        "path",
                        "parentId",
                        "siyuanId",
                        "sourcePath",
                    ] {
                        if row[key].is_string() {
                            brief[key] = row[key].take();
                        }
                    }
                    if brief["siyuanId"].is_string() && row["notebook"]["name"].is_string() {
                        brief["notebook"]["name"] = row["notebook"]["name"].take();
                    }
                    tree.rows.push(brief);
                }
            })?;
        }
        project_note_tree(&mut tree.rows);
        Ok(tree)
    }

    pub(super) fn book(&self, id: &str, rev: &str, path: &str) -> Result<Vec<&Value>> {
        ensure!(
            normalize_notebook_path(path)? == path,
            "invalid notebook path"
        );
        let mut roots = self
            .rows
            .iter()
            .filter(|r| r["kind"] == "notebook" && r["path"] == path);
        let matches = match roots.next() {
            Some(root) => root["id"] == id && root["rev"] == rev && roots.next().is_none(),
            None => id.is_empty() && rev.is_empty(),
        };
        ensure!(matches, "notebook changed");
        let rows: Vec<_> = self.rows.iter().filter(|r| in_book(r, path)).collect();
        ensure!(!rows.is_empty(), "notebook unavailable");
        Ok(rows)
    }

    pub(super) fn branch(&self, id: &str, rev: &str, path: &str) -> Result<Vec<&Value>> {
        let notes = self
            .rows
            .iter()
            .filter(|r| r["kind"] == "note" && field(r, "path") == path);
        ensure!(
            notes.clone().any(|r| r["id"] == id && r["rev"] == rev),
            "note changed"
        );
        let mut children = HashMap::<&str, Vec<&str>>::new();
        for row in notes.clone() {
            if let Some(parent) = row["parentId"].as_str() {
                children.entry(parent).or_default().push(field(row, "id"));
            }
        }
        let mut selected = HashSet::new();
        let mut stack = vec![id];
        while let Some(next) = stack.pop() {
            if selected.insert(next)
                && let Some(group) = children.get(next)
            {
                stack.extend(group.iter().copied());
            }
        }
        // Keep scan order deterministic even if the tree is very deep.
        Ok(notes
            .filter(|r| selected.contains(field(r, "id")))
            .collect())
    }
}
