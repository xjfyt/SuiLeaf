//! Three-way merge only with one unambiguous common ancestor. On failure
//! both branches are retained, with a single summary for the entire conflict.
use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    Vault,
    access::Access,
    merge,
    record::{Record, summary},
};

impl Vault {
    fn common_ancestor(&self, a: &str, b: &str) -> Result<Option<Record>> {
        // There can be multiple maximal common ancestors in a criss-cross
        // history. Picking the locally most recent one loses information.
        let mut stmt = self.conn.prepare_cached(
            "WITH RECURSIVE
                l(r) AS (SELECT ?1 UNION SELECT parent FROM edges JOIN l ON rev=l.r),
                r(r) AS (SELECT ?2 UNION SELECT parent FROM edges JOIN r ON rev=r.r),
                common(c) AS (SELECT r FROM l INTERSECT SELECT r FROM r)
             SELECT c FROM common WHERE c NOT IN
                (SELECT parent FROM edges JOIN common ON rev=c)
             LIMIT 2",
        )?;
        let found = stmt
            .query_map([a, b], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        match found.as_slice() {
            [rev] => Ok(Some(self.revision(rev)?)),
            _ => Ok(None),
        }
    }

    /// Call after a complete incoming batch. Locked, deleted, incompatible
    /// and non-text records are deliberately left for explicit review.
    pub fn reconcile(&mut self) -> Result<usize> {
        let tx = self.write()?;
        let mut merged = 0;
        for (id, mut heads) in self.conflicting_heads()? {
            heads.sort_by(|a, b| a.meta.rev.cmp(&b.meta.rev));
            let [left, right] = heads.as_slice() else {
                continue;
            };
            let kind = &left.meta.kind;
            if !matches!(kind.as_str(), "note" | "row" | "table")
                || heads.iter().any(|item| {
                    item.meta.deleted
                        || item.access.locked
                        || item.access.epoch != left.access.epoch
                })
            {
                continue;
            }
            let Some(base) = self.common_ancestor(&left.meta.rev, &right.meta.rev)? else {
                continue;
            };
            if base.meta.deleted || base.access.locked || base.access.epoch != left.access.epoch {
                continue;
            }
            let ring = left.authenticated(self, None)?;
            let Some(data) = merge::merge(
                kind,
                &base.body(self, &ring)?,
                &left.body(self, &ring)?,
                &right.body(self, &ring)?,
            ) else {
                continue;
            };
            if self.check_links(&id, kind, &data, false, None).is_err() {
                continue;
            }
            self.append(&id, kind, &heads, &left.access, &ring, &data, false, false)?;
            merged += 1;
        }
        tx.commit()?;
        Ok(merged)
    }

    /// The caller must send the token derived from *all* heads. Never discard
    /// a newly arrived branch based on a stale selection or an unlocked peer.
    pub fn resolve(
        &mut self,
        id: &str,
        rev: &str,
        chosen_rev: &str,
        password: Option<&str>,
    ) -> Result<Value> {
        self.resolve_with_passwords(id, rev, chosen_rev, password, &HashMap::new())
    }

    /// Per-head credentials authorize existing branches. A protected result
    /// always needs its own final password, even if the chosen branch was open.
    pub fn resolve_with_passwords(
        &mut self,
        id: &str,
        rev: &str,
        chosen_rev: &str,
        password: Option<&str>,
        passwords: &HashMap<String, String>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let heads = self.heads(id)?;
        ensure!(
            heads.len() > 1 && summary(&heads)?["rev"] == rev,
            "conflict changed, refresh before resolving"
        );
        let index = heads
            .iter()
            .position(|r| r.meta.rev == chosen_rev)
            .context("not a current conflict candidate")?;
        let selected = &heads[index];
        let rings = heads
            .iter()
            .map(|r| {
                let credential = passwords.get(&r.meta.rev).map(String::as_str).or(password);
                r.authenticated(self, credential)
            })
            .collect::<Result<Vec<_>>>()?;
        let data = selected.body(self, &rings[index])?;
        // Parents are sorted by revision ID, so the first one is not
        // necessarily the deletion that the user explicitly retained.
        let data = if selected.meta.deleted {
            serde_json::json!({"restoreFrom": chosen_rev})
        } else {
            data
        };
        let protect = heads.iter().any(|r| r.access.locked) || self.inherited(id)?;
        if selected.meta.kind == "notebook" && !selected.meta.deleted {
            self.ensure_notebook_available(
                data["path"].as_str().context("missing notebook path")?,
                Some(id),
            )?;
        }
        self.check_links_with_passwords(
            id,
            &selected.meta.kind,
            &data,
            protect,
            password,
            passwords,
        )?;
        let grant = if protect {
            Some(password.context("record password required")?)
        } else {
            None
        };
        let prior = rings.iter().collect::<Vec<_>>();
        let (access, ring) = Access::create(&self.master, id, grant, &prior)?;
        let result = self.append(
            id,
            &selected.meta.kind,
            &heads,
            &access,
            &ring,
            &data,
            selected.meta.deleted,
            true,
        )?;
        tx.commit()?;
        Ok(result)
    }
}
