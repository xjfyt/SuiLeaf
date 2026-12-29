//! A document edge is private note data, independent of the revision DAG and
//! of resource ownership. A parent grants no access to its children.
mod diary;
mod projection;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::{
    Vault,
    access::Ring,
    record::{Record, valid_id},
};

pub use projection::project_note_tree;

fn parent(note: &Value) -> Option<&str> {
    note["parentId"].as_str().filter(|s| !s.is_empty())
}

fn path(note: &Value) -> &str {
    note["path"].as_str().unwrap_or_default()
}

/// Only pre-tree SiYuan imports used a materialized chain of ancestor titles.
/// A hierarchy built with the current editor always shares one notebook path.
fn legacy(note: &Value) -> bool {
    note["siyuanId"].is_string() && note["sourcePath"].is_null() && parent(note).is_some()
}

fn follows(child: &Value, ancestor: &Value) -> bool {
    path(child) == path(ancestor)
        // A newly authored child stores only the notebook, never an imported
        // ancestor's title. Validate the actual root again on insertion.
        || (legacy(ancestor)
            && (path(child).is_empty() || path(ancestor)
                .strip_prefix(path(child)).is_some_and(|rest| rest.starts_with('/'))))
        || (legacy(child)
            && ancestor["siyuanId"].is_string()
            && path(child).rsplit_once('/').map_or("", |(dir, _)| dir) == path(ancestor))
}

impl Vault {
    /// A child can only be created under the parent revision the user saw.
    pub fn put_note(
        &mut self,
        id: &str,
        rev: Option<&str>,
        data: &Value,
        password: Option<&str>,
        parent_rev: Option<&str>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let result = self.put_in_tx(id, "note", rev, data, password, parent_rev)?;
        tx.commit()?;
        Ok(result)
    }

    /// Periods are just editable notes. Neither an empty editor nor opening
    /// the calendar creates anything. Any failure rolls back all four writes.
    pub fn create_diary(
        &mut self,
        id: &str,
        mut data: Value,
        password: Option<&str>,
    ) -> Result<Value> {
        ensure!(
            matches!(path(&data), "" | "日记")
                && (data["parentId"].is_null() || data["parentId"] == ""),
            "unexpected diary destination"
        );
        let date = data["date"].as_str().context("missing diary date")?;
        let now = data["updatedAt"].as_str().context("missing timestamp")?;
        let tx = self.write()?;
        let month = self.diary_parent(date, now)?;
        data["path"] = month["path"].clone();
        data["parentId"] = month["id"].clone();
        let result = self.put_in_tx(id, "note", None, &data, password, month["rev"].as_str())?;
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn prepare_note<'a>(
        &self,
        id: &str,
        current: Option<&Record>,
        key: &Ring,
        data: &'a Value,
        parent_rev: Option<&str>,
    ) -> Result<Cow<'a, Value>> {
        ensure!(data.is_object(), "invalid note data");
        let old = match current {
            Some(head) => head.body(self, key)?,
            None => Value::Null,
        };
        let mut next = Cow::Borrowed(data);
        // Older editors may omit tree fields. Never interpret omission as an
        // explicit request to remove an edge or an icon.
        for field in ["parentId", "icon", "sourcePath", "sourceIcon"] {
            if next.get(field).is_none()
                && let Some(value) = old.get(field)
            {
                next.to_mut()[field] = value.clone();
            }
        }
        ensure!(
            next["parentId"].is_null() || next["parentId"].is_string(),
            "invalid document parent"
        );
        if parent(&next) == parent(&old)
            && next.get("path").is_none()
            && let Some(value) = old.get("path")
        {
            next.to_mut()["path"] = value.clone();
        }
        let Some(target) = parent(&next) else {
            ensure!(parent_rev.is_none(), "missing parent identity");
            return Ok(next);
        };
        ensure!(valid_id(target) && target != id, "invalid parent identity");
        if parent(&old) == Some(target) && parent_rev.is_none() {
            // Old imports may be edited from a mobile overview. Do not
            // persist presentation aliases or silently move a detached item.
            if legacy(&old) {
                if next["sourcePath"] == old["path"] {
                    next.to_mut()
                        .as_object_mut()
                        .context("invalid note")?
                        .remove("sourcePath");
                }
                if path(&next) != path(&old)
                    && path(&next)
                        == old["notebook"]["name"]
                            .as_str()
                            .unwrap_or_default()
                            .replace('/', "／")
                {
                    next.to_mut()["path"] = old["path"].clone();
                }
            }
            // Existing links may be temporarily dangling after sync, a lock,
            // or a soft deletion. The child's body remains independently editable.
            ensure!(path(&next) == path(&old), "detach before changing notebook");
            return Ok(next);
        }
        let expected = parent_rev.context("missing parent revision")?;
        let chain = self.note_chain(target, Some(id))?;
        let direct = chain.last().context("parent is unavailable")?;
        ensure!(direct["rev"] == expected, "parent revision changed");
        let actual = direct["storedPath"].as_str().unwrap_or(path(direct));
        if let Some(supplied) = next.get("path").filter(|s| !s.is_null()) {
            ensure!(
                supplied == actual || supplied == path(direct),
                "parent belongs to a different notebook"
            );
        }
        if next["path"] != path(direct) {
            next.to_mut()["path"] = json!(path(direct));
        }
        Ok(next)
    }

    /// Return only navigation fields, never a sequence of full documents.
    /// Use one read snapshot so a concurrent sync cannot mix generations.
    pub fn ancestors(&self, id: &str, scope: Option<&str>) -> Result<Vec<Value>> {
        self.read(|| {
            let chain = self.note_chain(id, None)?;
            if let (Some(requested), Some(direct)) = (scope, chain.last()) {
                let actual = direct["storedPath"].as_str().unwrap_or(path(direct));
                if requested != actual
                    && requested != path(direct)
                    && !(direct["siyuanId"].is_string()
                        && requested.rsplit_once('/').map_or("", |(base, _)| base) == actual)
                {
                    return Ok(vec![]);
                }
            }
            Ok(chain)
        })
    }

    /// A fresh link needs a provably acyclic chain. Read-only breadcrumbs
    /// instead stop at an unresolved, deleted or protected ancestor.
    pub(crate) fn note_chain(&self, id: &str, child: Option<&str>) -> Result<Vec<Value>> {
        let mut seen = HashSet::new();
        let mut items = Vec::<Value>::new();
        let mut cursor = Some(id.to_owned());
        while let Some(current) = cursor {
            if !valid_id(&current) || !seen.insert(current.clone()) || child == Some(&current) {
                ensure!(child.is_none(), "document cycle");
                return Ok(vec![]);
            }
            let heads = self.heads(&current)?;
            let [head] = heads.as_slice() else {
                ensure!(child.is_none(), "missing or conflicted parent");
                break;
            };
            if head.meta.kind != "note"
                || head.meta.deleted
                || head.access.locked
                || self.inherited(&current)?
            {
                ensure!(child.is_none(), "unavailable parent");
                break;
            }
            let ring = head.authenticated(self, None)?;
            let mut note = head.body(self, &ring)?;
            if let Some(prev) = items.last()
                && !follows(prev, &note)
            {
                ensure!(child.is_none(), "inconsistent document paths");
                break;
            }
            cursor = parent(&note).map(str::to_owned);
            let mut brief = head.summary();
            for field in [
                "title",
                "icon",
                "path",
                "parentId",
                "siyuanId",
                "sourcePath",
                "notebook",
            ] {
                if !note[field].is_null() {
                    brief[field] = note[field].take();
                }
            }
            items.push(brief);
        }
        items.reverse();
        project_note_tree(&mut items);
        Ok(items)
    }
}
