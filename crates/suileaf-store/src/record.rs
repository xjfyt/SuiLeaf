//! Append-only revisions and deterministic conflict metadata. Access grants
//! are separate from immutable encrypted bodies so lock changes cover history.
use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, anyhow, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    Vault,
    access::{Access, Ring},
    keys,
    protect::links,
};

const SYSTEM_FIELDS: &[&str] = &[
    "id",
    "kind",
    "rev",
    "locked",
    "deleted",
    "conflict",
    "choices",
    "ownerChoices",
];
pub(crate) const MAX_DATA: usize = 45 * 1024 * 1024;
pub(crate) const MAX_WIRE: usize = 64 * 1024 * 1024;

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(crate) fn valid_kind(kind: &str) -> bool {
    matches!(
        kind,
        "note" | "notebook" | "row" | "table" | "asset" | "archive"
    )
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Meta {
    pub id: String,
    pub kind: String,
    pub rev: String,
    pub parents: Vec<String>,
    pub deleted: bool,
    pub epoch: String,
    // Only opaque ownership identifiers. Text, titles and filenames are sealed.
    pub links: Vec<(String, String)>,
    pub rotate: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub meta: Meta,
    pub access: Access,
}

impl Record {
    pub(crate) fn summary(&self) -> Value {
        let m = &self.meta;
        json!({"id":m.id,"kind":m.kind,"rev":m.rev,"locked":self.access.locked,"deleted":m.deleted})
    }

    pub(crate) fn authenticated(&self, vault: &Vault, password: Option<&str>) -> Result<Ring> {
        self.access.unlock(&vault.master, &self.meta.id, password)
    }

    pub(crate) fn body(&self, vault: &Vault, ring: &Ring) -> Result<Value> {
        let data = vault.ciphertext(&self.meta.rev)?;
        self.decode(ring, &data)
    }

    pub(crate) fn decode(&self, ring: &Ring, data: &[u8]) -> Result<Value> {
        let clear = keys::open(
            ring.key(&self.meta.epoch)?,
            &serde_json::to_vec(&self.meta)?,
            data,
        )?;
        let body: Value =
            serde_json::from_slice(&clear).map_err(|_| anyhow!("malformed record payload"))?;
        ensure!(body.is_object(), "expected record data");
        Ok(body)
    }

    pub(crate) fn display(&self, mut body: Value) -> Result<Value> {
        if self.meta.deleted {
            return Ok(self.summary());
        }
        let obj = body.as_object_mut().context("invalid record")?;
        for field in SYSTEM_FIELDS {
            obj.remove(*field);
        }
        if let Value::Object(meta) = self.summary() {
            obj.extend(meta);
        }
        Ok(body)
    }
}

pub(crate) fn summary(heads: &[Record]) -> Result<Value> {
    let first = heads.first().context("record not found")?;
    let mut view = first.summary();
    if heads.len() > 1 {
        let mut revs: Vec<&str> = heads.iter().map(|r| r.meta.rev.as_str()).collect();
        revs.sort_unstable();
        let token = Sha256::digest(serde_json::to_vec(&(first.meta.id.as_str(), revs))?);
        view["rev"] = json!(format!("conflict-{}", hex::encode(token)));
        view["locked"] = json!(heads.iter().any(|r| r.access.locked));
        view["deleted"] = Value::Bool(false);
        view["conflict"] = Value::Bool(true);
        view["choices"] = Value::Array(heads.iter().map(Record::summary).collect());
    }
    Ok(view)
}

pub(crate) fn check_revision(heads: &[Record], expected: &str) -> Result<()> {
    ensure!(
        heads.len() == 1 && heads[0].meta.rev == expected,
        "revision changed or unresolved conflict"
    );
    Ok(())
}

impl Vault {
    // Reuse an outer snapshot, otherwise hold a read transaction across the
    // metadata, access and payload reads. Never authorize against a stale head.
    pub(crate) fn read<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.conn.is_autocommit() {
            return f();
        }
        let tx = self.conn.unchecked_transaction()?;
        let result = f()?;
        tx.commit()?;
        Ok(result)
    }

    fn select(&self, sql: &str, args: impl rusqlite::Params) -> Result<Vec<Record>> {
        let mut stmt = self.conn.prepare_cached(sql)?;
        let mut rows = stmt.query(args)?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(Record {
                meta: serde_json::from_str(&row.get::<_, String>(0)?)?,
                access: serde_json::from_str(&row.get::<_, String>(1)?)?,
            });
        }
        Ok(result)
    }

    pub(crate) fn heads(&self, id: &str) -> Result<Vec<Record>> {
        self.select(
            "SELECT meta,access FROM changes WHERE id=?1 AND head=1 ORDER BY seq",
            [id],
        )
    }

    pub(crate) fn revision(&self, rev: &str) -> Result<Record> {
        self.select("SELECT meta,access FROM changes WHERE rev=?1", [rev])?
            .pop()
            .context("revision not found")
    }

    pub(crate) fn ciphertext(&self, rev: &str) -> Result<Vec<u8>> {
        Ok(self
            .conn
            .query_row("SELECT payload FROM changes WHERE rev=?1", [rev], |row| {
                row.get(0)
            })?)
    }

    pub fn metadata(&self, id: &str) -> Result<Value> {
        self.metadata_if_present(id)?.context("record not found")
    }

    /// Distinguish an absent ID from a storage failure without opening a payload.
    /// Deleted, locked and conflicted records still have identities.
    pub fn metadata_if_present(&self, id: &str) -> Result<Option<Value>> {
        self.read(|| {
            let heads = self.heads(id)?;
            if heads.is_empty() {
                return Ok(None);
            }
            let mut item = summary(&heads)?;
            if item["locked"] != true && self.inherited(id)? {
                item["locked"] = Value::Bool(true);
            }
            Ok(Some(item))
        })
    }

    pub(crate) fn conflicting_heads(&self) -> Result<BTreeMap<String, Vec<Record>>> {
        let sql = "SELECT meta,access FROM changes WHERE head=1 AND id IN
             (SELECT id FROM changes WHERE head=1 GROUP BY id HAVING count(*)>1) ORDER BY id,seq";
        let mut groups = BTreeMap::<String, Vec<Record>>::new();
        let records = self.select(sql, [])?;
        for revision in records {
            groups
                .entry(revision.meta.id.clone())
                .or_default()
                .push(revision);
        }
        Ok(groups)
    }

    /// Notes plus metadata for trash and protected non-notes, without
    /// decrypting transaction rows, imported archives or attachments.
    pub fn overview(&self) -> Result<Vec<Value>> {
        self.read(|| {
            let mut result = self.list_kind("note")?;
            let mut ids = self.guarded()?;
            let mut stmt = self
                .conn
                .prepare_cached("SELECT id FROM changes WHERE head=1 AND deleted=1")?;
            for id in stmt.query_map([], |r| r.get::<_, String>(0))? {
                ids.insert(id?);
            }
            for id in ids {
                let heads = self.heads(&id)?;
                if heads.first().is_some_and(|item| item.meta.kind != "note") {
                    let mut data = summary(&heads)?;
                    if self.inherited(&id)? {
                        data["locked"] = Value::Bool(true);
                    }
                    if data["deleted"] == true || data["locked"] == true {
                        result.push(data);
                    }
                }
            }
            Ok(result)
        })
    }

    pub fn deleted(&self) -> Result<Vec<Value>> {
        self.read(|| {
            let mut result = Vec::new();
            let mut stmt = self
                .conn
                .prepare_cached("SELECT DISTINCT id FROM changes WHERE head=1 AND deleted=1")?;
            for id in stmt.query_map([], |r| r.get::<_, String>(0))? {
                let item = self.metadata(&id?)?;
                if item["deleted"] == true {
                    result.push(item);
                }
            }
            Ok(result)
        })
    }

    pub fn conflicts(&self) -> Result<Vec<Value>> {
        self.read(|| {
            self.conflicting_heads()?
                .into_iter()
                .map(|(id, heads)| {
                    let mut data = summary(&heads)?;
                    // Only the current encrypted owner revisions need separate
                    // credentials. Never expose their bodies or past versions.
                    let owners = self.protected_owners(&id)?;
                    if !owners.is_empty() {
                        data["locked"] = Value::Bool(true);
                        let choices = owners
                            .iter()
                            .map(|rev| self.revision(rev).map(|r| r.summary()))
                            .collect::<Result<Vec<_>>>()?;
                        data["ownerChoices"] = Value::Array(choices);
                    }
                    Ok(data)
                })
                .collect()
        })
    }

    pub fn get(&self, id: &str, password: Option<&str>) -> Result<Value> {
        self.read(|| {
            self.authorize_owner(id, password)?;
            let records = self.heads(id)?;
            ensure!(records.len() == 1, "missing or conflicted record");
            let item = &records[0];
            let ring = item.authenticated(self, password)?;
            item.display(item.body(self, &ring)?)
        })
    }

    pub fn get_revision(&self, id: &str, rev: &str, password: Option<&str>) -> Result<Value> {
        self.get_revision_with_passwords(id, rev, password, &HashMap::new())
    }

    /// Locked candidates protect all branches, including earlier unlocked
    /// drafts. No candidate body is read until all current grants have opened.
    pub fn get_revision_with_passwords(
        &self,
        id: &str,
        rev: &str,
        password: Option<&str>,
        passwords: &HashMap<String, String>,
    ) -> Result<Value> {
        self.read(|| {
            self.authorize_owner_with_passwords(id, password, passwords, false)?;
            let item = self.revision(rev)?;
            ensure!(item.meta.id == id, "revision belongs to another object");
            let heads = self.heads(id)?;
            let selected = heads
                .iter()
                .find(|h| h.meta.rev == rev)
                .or_else(|| heads.iter().find(|h| h.access.epoch == item.access.epoch))
                .and_then(|h| passwords.get(&h.meta.rev))
                .map(String::as_str)
                .or(password);
            for head in heads {
                if head.access.locked && head.meta.rev != rev {
                    let credential = passwords
                        .get(&head.meta.rev)
                        .map(String::as_str)
                        .or(password);
                    head.authenticated(self, credential)?;
                }
            }
            let ring = item.authenticated(self, selected)?;
            item.display(item.body(self, &ring)?)
        })
    }

    pub fn history(&self, id: &str, password: Option<&str>) -> Result<Vec<Value>> {
        self.read(|| {
            self.authorize_owner(id, password)?;
            let all = self.select(
                "SELECT meta,access FROM changes WHERE id=?1 ORDER BY seq DESC",
                [id],
            )?;
            ensure!(!all.is_empty(), "record not found");
            let mut rings = BTreeMap::new();
            let mut result = Vec::new();
            for item in all {
                use std::collections::btree_map::Entry;
                let ring = match rings.entry(serde_json::to_string(&item.access)?) {
                    Entry::Occupied(e) => e.into_mut(),
                    Entry::Vacant(e) => e.insert(item.authenticated(self, password)?),
                };
                result.push(item.display(item.body(self, ring)?)?);
            }
            Ok(result)
        })
    }

    /// Caller holds the IMMEDIATE transaction. `rotate` also changes how all
    /// ancestors are opened without rewriting attachment bytes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append(
        &self,
        id: &str,
        kind: &str,
        parents: &[Record],
        access: &Access,
        ring: &Ring,
        body: &Value,
        deleted: bool,
        rotate: bool,
    ) -> Result<Value> {
        ensure!(valid_id(id) && valid_kind(kind), "invalid record identity");
        let mut body = body.clone();
        let obj = body.as_object_mut().context("expected object data")?;
        for k in SYSTEM_FIELDS {
            obj.remove(*k);
        }
        let mut parent_ids: Vec<_> = parents.iter().map(|r| r.meta.rev.clone()).collect();
        parent_ids.sort_unstable();
        let meta = Meta {
            id: id.to_owned(),
            kind: kind.to_owned(),
            rev: Uuid::new_v4().to_string(),
            parents: parent_ids,
            epoch: access.epoch.clone(),
            deleted,
            rotate,
            links: links(id, kind, &body)?,
        };
        let clear = Zeroizing::new(serde_json::to_vec(&body)?);
        ensure!(clear.len() <= MAX_DATA, "record exceeds storage limit");
        let data = keys::seal(ring.key(&meta.epoch)?, &serde_json::to_vec(&meta)?, &clear)?;
        let record = Record {
            meta,
            access: access.clone(),
        };
        self.insert(&record, &data, true)?;
        record.display(body)
    }

    pub(crate) fn insert(&self, record: &Record, data: &[u8], pending: bool) -> Result<()> {
        let meta = &record.meta;
        if meta.kind == "notebook" {
            record.validate_notebook(self, data)?;
        }
        let access = serde_json::to_string(&record.access)?;
        let encoded = serde_json::to_string(meta)?;
        ensure!(
            encoded.len() + access.len() <= 512 * 1024,
            "record metadata exceeds limit"
        );
        self.conn.execute(
            "INSERT INTO changes(rev,id,kind,meta,access,payload,head,pending,locked,deleted) VALUES (?1,?2,?3,?4,?5,?6,1,?7,?8,?9)",
            params![meta.rev,meta.id,meta.kind,encoded,access,data,pending,record.access.locked,meta.deleted],
        )?;
        for parent in &meta.parents {
            self.conn
                .execute("INSERT INTO edges VALUES (?1,?2)", [&meta.rev, parent])?;
            self.conn
                .execute("UPDATE changes SET head=0 WHERE rev=?1", [parent])?;
        }
        for (owner, child) in &meta.links {
            self.conn.execute(
                "INSERT INTO links VALUES (?1,?2,?3,?4)",
                params![
                    meta.rev,
                    owner,
                    child,
                    if child == &meta.id { "row" } else { "asset" }
                ],
            )?;
        }
        if meta.rotate {
            // Only touch ancestors. A concurrently edited branch can carry a
            // different password and must not be implicitly rewrapped.
            self.conn.execute(
                "WITH RECURSIVE history(r) AS (
                    SELECT parent FROM edges WHERE rev=?1
                    UNION SELECT parent FROM edges JOIN history ON rev=history.r
                 ) UPDATE changes SET access=?2,locked=?3 WHERE rev IN (SELECT r FROM history)",
                params![meta.rev, access, record.access.locked],
            )?;
        }
        Ok(())
    }

    pub fn put(
        &mut self,
        id: &str,
        kind: &str,
        expected_rev: Option<&str>,
        data: &Value,
        password: Option<&str>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let result = self.put_in_tx(id, kind, expected_rev, data, password, None)?;
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn put_in_tx(
        &self,
        id: &str,
        kind: &str,
        expected_rev: Option<&str>,
        data: &Value,
        password: Option<&str>,
        parent_rev: Option<&str>,
    ) -> Result<Value> {
        ensure!(kind != "notebook", "use the notebook commands");
        let heads = self.heads(id)?;
        let (access, ring) = match expected_rev {
            None => {
                ensure!(heads.is_empty(), "record already exists");
                Access::create(&self.master, id, password, &[])?
            }
            Some(rev) => {
                check_revision(&heads, rev)?;
                let item = &heads[0];
                ensure!(
                    !item.meta.deleted && item.meta.kind == kind,
                    "record is deleted or kind changed"
                );
                (item.access.clone(), item.authenticated(self, password)?)
            }
        };
        let note;
        let data = if kind == "note" {
            note = self.prepare_note(id, heads.first(), &ring, data, parent_rev)?;
            note.as_ref()
        } else {
            data
        };
        self.check_links(id, kind, data, access.locked, password)?;
        self.append(id, kind, &heads, &access, &ring, data, false, false)
    }

    pub fn import_new(
        &mut self,
        items: impl Iterator<Item = Result<Value>>,
    ) -> Result<Vec<String>> {
        let tx = self.write()?;
        let mut skipped = Vec::new();
        for item in items {
            let item = item?;
            let id = item["id"].as_str().context("missing import id")?;
            let kind = item["kind"].as_str().context("missing import kind")?;
            ensure!(kind != "notebook", "use the notebook commands");
            ensure!(valid_id(id) && valid_kind(kind), "invalid import identity");
            let existing = self
                .conn
                .query_row(
                    "SELECT 1 FROM changes WHERE id=?1 LIMIT 1",
                    [id],
                    |_| Ok(()),
                )
                .optional()?;
            if existing.is_some() {
                skipped.push(id.to_owned());
                continue;
            }
            self.check_links(id, kind, &item["data"], false, None)?;
            let (access, ring) = Access::create(&self.master, id, None, &[])?;
            self.append(id, kind, &[], &access, &ring, &item["data"], false, false)?;
        }
        tx.commit()?;
        Ok(skipped)
    }

    pub fn delete(&mut self, id: &str, rev: &str, password: Option<&str>) -> Result<()> {
        let tx = self.write()?;
        self.delete_in_tx(id, rev, password, &json!({}))?;
        tx.commit()?;
        Ok(())
    }

    // The caller owns the write reservation. A group marker lives in the
    // encrypted body and is never part of the displayed trash metadata.
    pub(crate) fn delete_in_tx(
        &self,
        id: &str,
        rev: &str,
        password: Option<&str>,
        marker: &Value,
    ) -> Result<Value> {
        let heads = self.heads(id)?;
        check_revision(&heads, rev)?;
        let item = &heads[0];
        self.authorize_owner(id, password)?;
        ensure!(!item.meta.deleted, "already deleted");
        let ring = item.authenticated(self, password)?;
        self.append(
            id,
            &item.meta.kind,
            &heads,
            &item.access,
            &ring,
            marker,
            true,
            false,
        )
    }

    pub fn restore(
        &mut self,
        id: &str,
        rev: &str,
        target_rev: &str,
        password: Option<&str>,
    ) -> Result<Value> {
        let tx = self.write()?;
        let restored = self.restore_in_tx(id, rev, target_rev, password)?;
        tx.commit()?;
        Ok(restored)
    }

    pub(crate) fn restore_in_tx(
        &self,
        id: &str,
        rev: &str,
        target_rev: &str,
        password: Option<&str>,
    ) -> Result<Value> {
        let heads = self.heads(id)?;
        check_revision(&heads, rev)?;
        let item = &heads[0];
        let ring = item.authenticated(self, password)?;
        self.authorize_owner(id, password)?;
        let target = if target_rev.is_empty() {
            ensure!(item.meta.deleted, "explicit revision required");
            let mut cursor = item.clone();
            while cursor.meta.deleted {
                cursor = match cursor.meta.parents.as_slice() {
                    [] => bail!("no restorable revision"),
                    [parent] => self.revision(parent)?,
                    parents => {
                        let marker = cursor.body(self, &ring)?;
                        let source = marker["restoreFrom"]
                            .as_str()
                            .context("choose an explicit restoration target")?;
                        ensure!(
                            parents.iter().any(|parent| parent == source),
                            "invalid deletion marker"
                        );
                        self.revision(source)?
                    }
                };
            }
            cursor
        } else {
            self.revision(target_rev)?
        };
        ensure!(
            target.meta.id == id && !target.meta.deleted,
            "invalid restoration target"
        );
        let body = target.body(self, &ring)?;
        if item.meta.kind == "notebook" {
            self.ensure_notebook_available(
                body["path"].as_str().context("missing notebook path")?,
                Some(id),
            )?;
        }
        self.check_links(id, &item.meta.kind, &body, item.access.locked, password)?;
        self.append(
            id,
            &item.meta.kind,
            &heads,
            &item.access,
            &ring,
            &body,
            false,
            false,
        )
    }
}
