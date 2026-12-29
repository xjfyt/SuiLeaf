//! Read each head once, in index order. At most one record's ciphertext
//! and its siblings are buffered, even when searching through a large vault.
use std::collections::BTreeSet;

use anyhow::{Context, Result};
use rusqlite::params_from_iter;
use serde_json::Value;

use crate::{
    Vault,
    record::{Record, summary},
};

fn visible(item: &Record, guarded: &BTreeSet<String>) -> bool {
    !item.meta.deleted
        && !item.access.locked
        && !matches!(item.meta.kind.as_str(), "asset" | "archive")
        && !guarded.contains(&item.meta.id)
}

impl Vault {
    /// Hold a consistent view across related reads, including the schema
    /// and rows of a table, while a separate sync connection may be active.
    pub fn read_snapshot<T>(&self, read: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        self.read(|| read(self))
    }

    /// Status badges don't need to load the protected conflict candidates.
    pub fn conflict_count(&self) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM (SELECT id FROM changes WHERE head=1 GROUP BY id HAVING COUNT(*)>1)",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn list(&self) -> Result<Vec<Value>> {
        self.list_records(None)
    }

    pub fn list_kind(&self, kind: &str) -> Result<Vec<Value>> {
        self.list_records(Some(kind))
    }

    fn list_records(&self, kind: Option<&str>) -> Result<Vec<Value>> {
        let mut result = vec![];
        self.scan(kind, |item| result.push(item))?;
        Ok(result)
    }

    /// Consume one item at a time without retaining unrelated plaintext.
    /// The visitor is called inside a read snapshot. It must not write.
    pub fn visit_kind(&self, kind: &str, visit: impl FnMut(Value)) -> Result<()> {
        self.scan(Some(kind), visit)
    }

    fn scan(&self, kind: Option<&str>, mut visit: impl FnMut(Value)) -> Result<()> {
        self.read(|| {
            let guarded = self.guarded()?;
            let sql = if kind.is_some() {
                "SELECT meta,access,
                 CASE WHEN locked=0 AND deleted=0 AND kind NOT IN ('asset','archive')
                      THEN payload END
                 FROM changes WHERE head=1 AND kind=?1 ORDER BY id,seq"
            } else {
                "SELECT meta,access,
                 CASE WHEN locked=0 AND deleted=0 AND kind NOT IN ('asset','archive')
                      THEN payload END
                 FROM changes WHERE head=1 ORDER BY id,seq"
            };
            let mut stmt = self.conn.prepare_cached(sql)?;
            let mut rows = stmt.query(params_from_iter(kind))?;
            let mut heads: Vec<Record> = Vec::new();
            let mut data = Vec::new();
            let mut emit = |heads: &[Record], payload: &[u8]| -> Result<()> {
                let first = heads.first().context("missing revision")?;
                // Only the last sibling establishes whether the item is
                // readable. Never open even an unlocked side of a conflict.
                if heads.len() == 1 && visible(first, &guarded) {
                    let key = first.authenticated(self, None)?;
                    visit(first.display(first.decode(&key, payload)?)?);
                } else {
                    let mut item = summary(heads)?;
                    if guarded.contains(&first.meta.id) {
                        item["locked"] = Value::Bool(true);
                    }
                    visit(item);
                }
                Ok(())
            };
            while let Some(row) = rows.next()? {
                let record = Record {
                    meta: serde_json::from_str(row.get_ref(0)?.as_str()?)?,
                    access: serde_json::from_str(row.get_ref(1)?.as_str()?)?,
                };
                if heads.first().is_some_and(|r| r.meta.id != record.meta.id) {
                    emit(&heads, &data)?;
                    heads.clear();
                    data.clear();
                }
                if heads.is_empty() && visible(&record, &guarded) {
                    data.extend_from_slice(row.get_ref(2)?.as_blob()?);
                }
                heads.push(record);
            }
            if !heads.is_empty() {
                emit(&heads, &data)?;
            }
            Ok(())
        })
    }
}
