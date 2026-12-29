//! 年与月是可写、可改名的普通文档。只在首篇日记落盘的同一事务里补齐父项。
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use serde_json::{Value, json};

use crate::{Vault, domain_key};

const PATH: &str = "日记";

fn belongs(note: &Value, parent: Option<&str>) -> bool {
    let root = |v: &Value| v.is_null() || v == "";
    note["kind"] == "note"
        && note["path"] == PATH
        && root(&note["date"])
        && note["importSource"].is_null()
        && match parent {
            None => root(&note["parentId"]),
            Some(id) => note["parentId"] == id,
        }
}

impl Vault {
    pub(super) fn diary_parent(&self, date: &str, now: &str) -> Result<Value> {
        let day = NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
        ensure!(
            date.len() == 10 && day.to_string() == date,
            "invalid diary date"
        );
        let mut books = self
            .list_kind("notebook")?
            .into_iter()
            .filter(|v| v["path"] == PATH);
        let book = match books.next() {
            Some(book) => {
                ensure!(books.next().is_none(), "ambiguous diary notebook");
                book
            }
            None => self.create_notebook_in_tx(PATH)?,
        };
        let year = self.period(&book, &date[..4], &format!("{:04}年", day.year()), now)?;
        self.period(&year, &date[..7], &format!("{}月", day.month()), now)
    }

    fn period(&self, owner: &Value, key: &str, title: &str, now: &str) -> Result<Value> {
        let scope = owner["id"].as_str().context("missing diary scope")?;
        let parent = (owner["kind"] == "note").then_some(scope);
        // 同库离线创建可得到相同身份。用户改过标题时仍按 ID 找回，
        // 删除、移动或改用为普通日期笔记后为新位置分配另一代身份。
        let mut generation = 0_u64;
        let id = loop {
            let purpose = format!("suileaf/diary-parent/1/{scope}/{key}/{generation}");
            let digest = domain_key(&self.master, purpose.as_bytes());
            let id = format!("diary_{}", hex::encode(&digest[..]));
            let heads = self.heads(&id)?;
            if heads.is_empty() {
                break id;
            }
            ensure!(
                heads.len() == 1 && !heads[0].access.locked && heads[0].meta.kind == "note",
                "diary parent unavailable"
            );
            if !heads[0].meta.deleted {
                let note = self.get(&id, None)?;
                if belongs(&note, parent) {
                    return Ok(note);
                }
            }
            generation = generation
                .checked_add(1)
                .context("diary identity overflow")?;
        };

        // 只在缺少自动父项时查找手建文档。重名时不能按扫描顺序任选一篇。
        let mut manual = None;
        let mut ambiguous = false;
        self.visit_kind("note", |note| {
            if note["title"] == title
                && belongs(&note, parent)
                && !note["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("diary_"))
            {
                if manual.is_some() {
                    ambiguous = true;
                } else {
                    manual = Some(note);
                }
            }
        })?;
        ensure!(!ambiguous, "ambiguous diary parent");
        if let Some(note) = manual {
            return Ok(note);
        }

        let mut data = json!({
            "title": title, "body": "", "path": PATH,
            "icon": if parent.is_some() { "🗓️" } else { "📅" },
            "createdAt": now, "updatedAt": now,
        });
        let mut parent_rev = None;
        if let Some(parent_id) = parent {
            data["parentId"] = json!(parent_id);
            parent_rev = Some(
                owner["rev"]
                    .as_str()
                    .context("missing diary year revision")?,
            );
        }
        self.put_in_tx(&id, "note", None, &data, None, parent_rev)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const NOW: &str = "2032-03-25T11:27:42Z";

    fn month(vault: &mut Vault) -> Result<Value> {
        vault.snapshot(|v| v.diary_parent("2032-03-25", NOW))
    }

    #[test]
    fn manual_year_is_preserved_and_renaming_month_keeps_its_identity() -> Result<()> {
        let dir = tempdir()?;
        let (mut vault, _) = Vault::create(dir.path(), "fixture vault password")?;
        for (id, extra) in [
            ("year", json!({})),
            ("entry", json!({"date":"2032-03-25"})),
            ("import", json!({"importSource":"fixture"})),
        ] {
            let mut note = json!({"title":"2032年","path":PATH,"body":"待办"});
            note.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            vault.put(id, "note", None, &note, None)?;
        }
        let first = month(&mut vault)?;
        assert_eq!(first["title"], "3月");
        assert_eq!(first["icon"], "🗓️");
        assert_eq!(first["parentId"], "year");
        assert_eq!(vault.get("year", None)?["body"], "待办");
        let mut edited = first.clone();
        edited["title"] = json!("4月");
        let next = vault.put(
            first["id"].as_str().unwrap(),
            "note",
            first["rev"].as_str(),
            &edited,
            None,
        )?;
        let pending = vault.pending()?;
        assert_eq!(month(&mut vault)?, next);
        assert_eq!(vault.pending()?, pending);
        let april = vault.snapshot(|v| v.diary_parent("2032-04-02", NOW))?;
        assert_ne!(april["id"], first["id"]);
        Ok(())
    }

    #[test]
    fn unavailable_month_cannot_be_replaced_until_explicitly_removed() -> Result<()> {
        let dir = tempdir()?;
        let (mut vault, _) = Vault::create(dir.path(), "fixture vault password")?;
        let first = month(&mut vault)?;
        let id = first["id"].as_str().unwrap();
        let pass = "fixture note password";
        let locked = vault.protect(id, first["rev"].as_str().unwrap(), None, Some(pass))?;
        let pending = vault.pending()?;
        assert!(month(&mut vault).is_err());
        assert_eq!(vault.pending()?, pending);
        let unlocked = vault.protect(id, locked["rev"].as_str().unwrap(), Some(pass), None)?;
        vault.delete(id, unlocked["rev"].as_str().unwrap(), None)?;
        let replacement = month(&mut vault)?;
        assert_ne!(replacement["id"], first["id"]);
        assert_eq!(replacement["parentId"], first["parentId"]);
        assert_eq!(vault.metadata(id)?["deleted"], true);
        Ok(())
    }
}
