//! A lock transition rewraps historical revisions and owned content in one
//! transaction. Ownership is intentionally narrower than arbitrary hyperlinks.
use std::collections::{BTreeSet, HashMap};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    Vault,
    access::Access,
    record::{check_revision, valid_id},
};

pub(crate) fn links(id: &str, kind: &str, body: &Value) -> Result<Vec<(String, String)>> {
    let mut links = BTreeSet::new();
    if kind == "row" {
        for field in ["tableId", "noteId"] {
            if let Some(owner) = body[field].as_str().filter(|owner| !owner.is_empty()) {
                ensure!(valid_id(owner) && owner != id, "invalid record owner");
                links.insert((owner.to_owned(), id.to_owned()));
            }
        }
    }
    if matches!(kind, "note" | "row" | "table") {
        fn assets(value: &Value, id: &str, output: &mut BTreeSet<(String, String)>) {
            match value {
                Value::Object(map) => {
                    for v in map.values() {
                        assets(v, id, output);
                    }
                }
                Value::Array(list) => {
                    for v in list {
                        assets(v, id, output);
                    }
                }
                Value::String(text) => {
                    for rest in text.split("asset://").skip(1) {
                        let end = rest
                            .bytes()
                            .take_while(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'-'))
                            .count();
                        let child = &rest[..end];
                        if valid_id(child) && child != id {
                            output.insert((id.to_string(), child.to_owned()));
                        }
                    }
                }
                _ => {}
            }
        }
        assets(body, id, &mut links);
    }
    ensure!(links.len() <= 1024, "too many linked objects");
    Ok(links.into_iter().collect())
}

impl Vault {
    // A peer can create a row offline while another peer locks its parent.
    // Derive the effective policy from *all* live heads, not just the child's
    // envelope. UNION also terminates for an invalid cyclic ownership graph.
    pub(crate) fn guarded(&self) -> Result<BTreeSet<String>> {
        let mut stmt = self.conn.prepare_cached(
            "WITH RECURSIVE guard(id) AS (
              SELECT id FROM changes WHERE head=1 AND locked=1
              UNION SELECT ownership.child FROM ownership JOIN guard ON ownership.owner=guard.id
             ) SELECT id FROM guard",
        )?;
        Ok(stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?)
    }

    pub(crate) fn protected_owners(&self, id: &str) -> Result<Vec<String>> {
        self.related(
            "WITH RECURSIVE guard(id) AS (
                SELECT owner FROM ownership WHERE child=?1
                UNION SELECT ownership.owner FROM ownership JOIN guard ON ownership.child=guard.id
              ) SELECT rev FROM changes JOIN guard ON changes.id=guard.id
                WHERE changes.head=1 AND changes.locked=1 AND changes.id!=?1
                ORDER BY changes.id, changes.rev",
            id,
        )
    }

    pub(crate) fn inherited(&self, id: &str) -> Result<bool> {
        Ok(!self.protected_owners(id)?.is_empty())
    }

    pub(crate) fn authorize_owner(&self, id: &str, password: Option<&str>) -> Result<()> {
        self.authorize_owner_with_passwords(id, password, &HashMap::new(), false)?;
        Ok(())
    }

    /// During conflict resolution a child (such as an attachment) may have
    /// multiple locked owner branches. Require each of their credentials. A
    /// settled owner must still agree with the resulting child's password.
    pub(crate) fn authorize_owner_with_passwords(
        &self,
        id: &str,
        password: Option<&str>,
        passwords: &HashMap<String, String>,
        writing: bool,
    ) -> Result<BTreeSet<String>> {
        let mut verified = BTreeSet::new();
        for rev in self.protected_owners(id)? {
            let owner = self.revision(&rev)?;
            let provided = passwords.get(&rev).map(String::as_str);
            let credential =
                if writing && provided.is_some() && self.heads(&owner.meta.id)?.len() == 1 {
                    password
                } else {
                    provided.or(password)
                };
            owner.authenticated(self, credential)?;
            verified.insert(rev);
        }
        Ok(verified)
    }

    pub(crate) fn check_links(
        &self,
        id: &str,
        kind: &str,
        data: &Value,
        locked: bool,
        password: Option<&str>,
    ) -> Result<()> {
        self.check_links_with_passwords(id, kind, data, locked, password, &HashMap::new())
    }

    pub(crate) fn check_links_with_passwords(
        &self,
        id: &str,
        kind: &str,
        data: &Value,
        locked: bool,
        password: Option<&str>,
        passwords: &HashMap<String, String>,
    ) -> Result<()> {
        let verified = self.authorize_owner_with_passwords(id, password, passwords, true)?;
        ensure!(
            locked || verified.is_empty(),
            "protected owner requires a locked record"
        );
        for (owner, child) in links(id, kind, data)? {
            let attaches = owner == id;
            let other = if attaches { &child } else { &owner };
            let heads = self.heads(other)?;
            ensure!(heads.len() < 2, "linked object has conflicting revisions");
            if let Some(related) = heads.first() {
                if attaches {
                    ensure!(related.meta.kind == "asset", "invalid attachment reference");
                    ensure!(
                        related.access.locked || !locked,
                        "protect the attachment before adding it"
                    );
                } else {
                    ensure!(
                        matches!(related.meta.kind.as_str(), "note" | "table"),
                        "invalid record owner"
                    );
                }
                if related.access.locked && !verified.contains(&related.meta.rev) {
                    ensure!(locked, "cannot expose data across a lock");
                    related.authenticated(self, password)?;
                }
            }
        }
        // A missing referenced object may arrive later, e.g. during import.
        // Existing locked owners also govern creation under those identifiers.
        let mut stmt = self
            .conn
            .prepare_cached("SELECT DISTINCT owner FROM links WHERE child=?1 AND target_kind=?2")?;
        for owner in stmt.query_map([id, kind], |r| r.get::<_, String>(0))? {
            let owner = owner?;
            for head in self.heads(&owner)? {
                if head.access.locked && !verified.contains(&head.meta.rev) {
                    ensure!(locked, "linked object requires a password");
                    head.authenticated(self, password)?;
                }
            }
        }
        Ok(())
    }

    fn related(&self, sql: &str, id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        Ok(stmt
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn protect(
        &mut self,
        id: &str,
        rev: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let root = self.heads(id)?;
        check_revision(&root, rev)?;
        ensure!(
            root[0].meta.kind != "notebook",
            "protect individual notes instead"
        );
        ensure!(!root[0].meta.deleted, "restore before changing protection");
        ensure!(
            root[0].access.locked || new.is_some(),
            "no protection change requested"
        );
        let mut result = None;
        let mut group = BTreeSet::from([id.to_owned()]);
        // Include links from historic versions, even if the current text no
        // longer refers to the attachment or the row has entered the trash.
        let mut pending = vec![id.to_owned()];
        while let Some(owner) = pending.pop() {
            for child in self.related(
                "SELECT DISTINCT child FROM ownership WHERE owner=?1",
                &owner,
            )? {
                if group.insert(child.clone()) {
                    pending.push(child);
                }
            }
        }
        for object in &group {
            let heads = self.heads(object)?;
            if heads.is_empty() {
                continue;
            }
            ensure!(
                heads.len() == 1,
                "resolve conflicts before changing protection"
            );
            let item = &heads[0];
            let kind = &item.meta.kind;
            ensure!(
                object == id || matches!(kind.as_str(), "asset" | "row"),
                "unexpected linked record kind"
            );
            for owner in self.related(
                "SELECT DISTINCT owner FROM ownership WHERE child=?1",
                object,
            )? {
                if group.contains(&owner) {
                    continue;
                }
                ensure!(
                    kind != "asset",
                    "shared attachment requires a separate private copy"
                );
                ensure!(
                    self.heads(&owner)?.iter().all(|head| !head.access.locked),
                    "change the owner's protection first"
                );
            }
            let ring = item.authenticated(self, old)?;
            let body = item.body(self, &ring)?;
            let (access, new_ring) = Access::create(&self.master, object, new, &[&ring])?;
            let value = self.append(
                object,
                kind,
                &heads,
                &access,
                &new_ring,
                &body,
                item.meta.deleted,
                true,
            )?;
            if object == id {
                result = Some(value);
            }
        }
        let result = result.context("missing owner")?;
        tx.commit()?;
        Ok(result)
    }
}
