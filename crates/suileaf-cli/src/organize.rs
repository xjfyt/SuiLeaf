//! Review and apply a bounded, metadata-only edit list. The CLI holds the
//! vault's exclusive lease and never starts a background sync or a fork.
use crate::notes::{load, visible};
use crate::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use suileaf_core::Service;
use suileaf_store::normalize_notebook_path;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Change {
    id: String,
    rev: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    title: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    path: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    tags: Option<Vec<String>>,
}

// Omission leaves a field unchanged. An explicit null must not silently
// turn an intended replacement into a different plan.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

fn valid_text(text: &str, limit: usize) -> bool {
    !text.is_empty()
        && text.trim() == text
        && !text.chars().any(char::is_control)
        && text.chars().count() <= limit
}

fn invalid() -> Error {
    Error::new(
        "invalidChanges",
        "请检查整理项的数量、唯一标识、版本、标题、路径和标签",
    )
}

fn unsafe_move() -> Error {
    Error::new(
        "unsafeMove",
        "无法确认笔记没有父子关系，请保留路径并仅整理标题或标签",
    )
}

impl Change {
    fn valid(&self) -> bool {
        let valid_id = |s: &str| {
            (1..=128).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        };
        valid_id(&self.id)
            && valid_id(&self.rev)
            && (self.title.is_some() || self.path.is_some() || self.tags.is_some())
            && self.title.as_ref().is_none_or(|s| valid_text(s, 512))
            && self
                .path
                .as_ref()
                .is_none_or(|s| normalize_notebook_path(s).is_ok_and(|p| p == *s))
            && self.tags.as_ref().is_none_or(|tags| {
                let mut seen = HashSet::new();
                tags.len() <= 128 && tags.iter().all(|t| valid_text(t, 128) && seen.insert(t))
            })
    }

    fn moves(&self, note: &Value) -> bool {
        self.path.as_ref().is_some_and(|s| note["path"] != *s)
    }

    // Preserve original SiYuan provenance and all other extension fields.
    // Never reconstitute a document from the projected navigation record.
    fn edit(&self, note: &mut Value) -> bool {
        let mut changed = false;
        if let Some(s) = &self.title
            && note["title"] != *s
        {
            note["title"] = json!(s);
            changed = true;
        }
        if self.moves(note) {
            note["path"] = json!(self.path);
            changed = true;
        }
        if let Some(tags) = &self.tags
            && !(tags.is_empty() && note["tags"].is_null())
        {
            let next = json!(tags);
            changed |= note["tags"] != next;
            note["tags"] = next;
        }
        changed
    }
}

fn fingerprint(vault: &str, changes: &[Change]) -> Result<String> {
    let mut ids = HashSet::new();
    if !(1..=100).contains(&changes.len())
        || !changes.iter().all(|c| c.valid() && ids.insert(&c.id))
    {
        return Err(invalid());
    }
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, &("suileaf/organize/1", vault, changes))
        .map_err(|_| invalid())?;
    Ok(format!("{:x}", hash.finalize()))
}

fn preflight(service: &mut Service, changes: &[Change]) -> Result<usize> {
    let mut changed = 0;
    let mut moves = HashSet::new();
    for (index, change) in changes.iter().enumerate() {
        let mut note = load(service, &change.id, &change.rev).map_err(|e| {
            Error::partial(
                e.code,
                e.message,
                json!({"count":changes.len(),"applied":0,"failedIndex":index}),
            )
        })?;
        if change.moves(&note) {
            if !note["parentId"].is_null() && note["parentId"] != "" {
                return Err(unsafe_move());
            }
            moves.insert(change.id.as_str());
        }
        changed += usize::from(change.edit(&mut note));
    }
    if !moves.is_empty() {
        // Sidebar projection can remove dangling edges. Scan raw heads once
        // per batch. Any opaque head could be a child, including trash.
        let mut blocked = false;
        service
            .visit_note_heads(|note| {
                blocked |=
                    !visible(note) || note["parentId"].as_str().is_some_and(|p| moves.contains(p));
            })
            .map_err(|_| unsafe_move())?;
        if blocked {
            return Err(unsafe_move());
        }
    }
    Ok(changed)
}

fn apply(service: &mut Service, changes: &[Change]) -> Result<Value> {
    let count = changes.len();
    let mut applied = 0;
    let mut unchanged = 0;
    for (index, change) in changes.iter().enumerate() {
        let failed = || {
            Error::partial(
                "applyFailed",
                "整理中断，请核对已保存项并重新预览剩余笔记",
                json!({"count":count,"applied":applied,"unchanged":unchanged,
                "failedIndex":index,"remaining":count-index-1}),
            )
        };
        let mut note = load(service, &change.id, &change.rev).map_err(|_| failed())?;
        if !change.edit(&mut note) {
            unchanged += 1;
            continue;
        }
        let mut req = json!({"op":"save","kind":"note","id":change.id,"rev":change.rev});
        req["data"] = note;
        service.call(req).map_err(|_| failed())?;
        applied += 1;
    }
    Ok(json!({"count":count,"applied":applied,"unchanged":unchanged}))
}

/// None validates without writing. Some binds a reviewed plan to its vault
/// and revisions. Each successful save persists even if a later row fails.
pub(super) fn run(
    service: &mut Service,
    vault: &str,
    changes: Vec<Change>,
    reviewed: Option<&str>,
) -> Result<Value> {
    let fingerprint = fingerprint(vault, &changes)?;
    if reviewed.is_some_and(|given| given != fingerprint) {
        return Err(Error::new(
            "reviewMismatch",
            "请使用同一笔记库、整理方案和预览指纹",
        ));
    }
    service
        .check_open_vault(vault)
        .map_err(|_| Error::new("vaultChanged", "请重新打开并核对当前笔记库"))?;
    let would_change = preflight(service, &changes)?;
    if reviewed.is_some() {
        return apply(service, &changes);
    }
    let count = changes.len();
    Ok(
        json!({"count":count,"wouldChange":would_change,"unchanged":count-would_change,"fingerprint":fingerprint}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (tempfile::TempDir, Service, String) {
        let root = tempfile::tempdir().unwrap();
        let mut app = Service::new(root.path().join("vault"));
        let opened = app.call(json!({"op":"openLocal"})).unwrap();
        (root, app, opened["vaultId"].as_str().unwrap().to_owned())
    }

    fn note(app: &mut Service, id: &str) -> Value {
        app.call(json!({"op":"save","kind":"note","id":id,"data":{
            "title":"山路","body":"synthetic body","icon":"🏔️","date":"2026-01-01",
            "path":"游记","favorite":true,"sourcePath":"旧路径","extension":{"version":2}
        }}))
        .unwrap()
    }

    fn get(app: &mut Service, id: &str) -> Value {
        app.call(json!({"op":"get","id":id})).unwrap()
    }

    fn changes(value: Value) -> Vec<Change> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn strict_plan_only_accepts_the_three_editable_fields() {
        let change = json!({"id":"a","rev":"r","title":"修改"});
        for extra in [
            json!({"body":"x"}),
            json!({"parentId":"y"}),
            json!({"tags":null}),
        ] {
            let mut item = change.clone();
            item.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(serde_json::from_value::<Change>(item).is_err());
        }
        for item in [
            json!({"id":"a","rev":"r"}),
            json!({"id":"a","rev":"","title":"修改"}),
            json!({"id":"a","rev":"r","tags":["x","x"]}),
            json!({"id":"a","rev":"r","tags":["x\n"]}),
            json!({"id":"a","rev":"r","path":"a/../b"}),
            json!({"id":"a","rev":"r","path":"a/ b"}),
            json!({"id":"a","rev":"r","title":" "}),
        ] {
            assert!(fingerprint("v", &changes(json!([item]))).is_err());
        }
        assert!(fingerprint("v", &[]).is_err());
        assert!(fingerprint("v", &changes(json!([change, change]))).is_err());
        let items = (0..101)
            .map(|id| json!({"id":id.to_string(),"rev":"r","tags":[]}))
            .collect();
        assert!(fingerprint("v", &changes(Value::Array(items))).is_err());
    }

    #[test]
    fn reviewed_edits_round_trip_and_no_op_keeps_its_revision() {
        let (root, mut app, vault) = session();
        let a = note(&mut app, "a");
        let b = note(&mut app, "b");
        let plan = json!([
            {"id":"a","rev":a["rev"],"title":"新标题","path":"旅行/春","tags":["散步"]},
            {"id":"b","rev":b["rev"],"title":"山路","tags":[]}
        ]);
        let preview = run(&mut app, &vault, changes(plan.clone()), None).unwrap();
        assert_eq!(preview["wouldChange"], 1);
        assert_eq!(preview["unchanged"], 1);
        assert!(!preview.to_string().contains("新标题"));
        assert_eq!(get(&mut app, "a"), a);
        let token = preview["fingerprint"].as_str();
        let mut tampered = plan.clone();
        tampered[0]["tags"] = json!([]);
        for other in [tampered, json!([plan[1], plan[0]])] {
            assert_eq!(
                run(&mut app, &vault, changes(other), token)
                    .unwrap_err()
                    .code,
                "reviewMismatch"
            );
        }
        assert!(run(&mut app, "wrong-vault", changes(plan.clone()), token).is_err());
        assert!(run(&mut app, "wrong-vault", changes(plan.clone()), None).is_err());
        assert_eq!(get(&mut app, "a"), a);
        let result = run(&mut app, &vault, changes(plan.clone()), token).unwrap();
        assert_eq!(result, json!({"count":2,"applied":1,"unchanged":1}));
        assert!(run(&mut app, &vault, changes(plan), token).is_err());
        drop(app);
        let mut app = Service::new(root.path().join("vault"));
        app.call(json!({"op":"openLocal"})).unwrap();
        let saved = get(&mut app, "a");
        assert_ne!(saved["rev"], a["rev"]);
        for field in ["title", "path", "tags"] {
            assert_eq!(
                saved[field],
                json!({"title":"新标题","path":"旅行/春","tags":["散步"]})[field]
            );
        }
        for field in [
            "body",
            "favorite",
            "date",
            "icon",
            "createdAt",
            "sourcePath",
            "extension",
        ] {
            assert_eq!(saved[field], a[field]);
        }
        assert_eq!(get(&mut app, "b"), b);
    }

    #[test]
    fn hierarchy_and_opaque_records_block_moves_but_not_relabeling() {
        let (_root, mut app, vault) = session();
        let parent = note(&mut app, "p");
        let moved = || changes(json!([{"id":"p","rev":parent["rev"],"path":"其他"}]));
        let preview = run(&mut app, &vault, moved(), None).unwrap();
        let child = app
            .call(
                json!({"op":"save","kind":"note","id":"c","parentRev":parent["rev"],
            "data":{"title":"子项","parentId":"p"}}),
            )
            .unwrap();
        assert_eq!(
            run(&mut app, &vault, moved(), preview["fingerprint"].as_str())
                .unwrap_err()
                .code,
            "unsafeMove"
        );
        let child_move = changes(json!([{"id":"c","rev":child["rev"],"path":"其他"}]));
        assert!(run(&mut app, &vault, child_move, None).is_err());
        let changed = || changes(json!([{"id":"c","rev":child["rev"],"tags":["旅行"]}]));
        let preview = run(&mut app, &vault, changed(), None).unwrap();
        run(&mut app, &vault, changed(), preview["fingerprint"].as_str()).unwrap();
        assert_eq!(get(&mut app, "c")["parentId"], "p");

        let protected = app
            .call(json!({"op":"save","kind":"note","id":"private",
            "password":"fixture-only","data":{"title":"不可见"}}))
            .unwrap();
        let deleted = note(&mut app, "deleted");
        app.call(json!({"op":"delete","id":"deleted","rev":deleted["rev"]}))
            .unwrap();
        let deleted = app.call(json!({"op":"metadata","id":"deleted"})).unwrap();
        let book = app
            .call(json!({"op":"createNotebook","path":"隔离"}))
            .unwrap();
        for record in [protected, deleted, book] {
            let edits = changes(json!([{"id":record["id"],"rev":record["rev"],"tags":[]}]));
            assert_eq!(
                run(&mut app, &vault, edits, None).unwrap_err().code,
                "staleNote"
            );
        }
        let leaf = note(&mut app, "leaf");
        let edits = changes(json!([{"id":"leaf","rev":leaf["rev"],"path":"其他"}]));
        assert_eq!(
            run(&mut app, &vault, edits, None).unwrap_err().code,
            "unsafeMove"
        );
    }

    #[test]
    fn even_the_current_conflict_token_cannot_authorize_an_edit() {
        use suileaf_store::Vault;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("primary");
        let pass = "synthetic fixture";
        let (mut local, _) = Vault::create(&path, pass).unwrap();
        let mut other =
            Vault::bootstrap(&dir.path().join("other"), pass, &local.header().unwrap()).unwrap();
        let id = "colliding-id";
        local
            .put(id, "note", None, &json!({"body":"A"}), None)
            .unwrap();
        let note = other
            .put(id, "note", None, &json!({"body":"B"}), None)
            .unwrap();
        let rev = note["rev"].as_str().unwrap();
        local
            .apply_revision(rev, &other.export_revision(rev).unwrap())
            .unwrap();
        let conflict = local.metadata(id).unwrap();
        assert_eq!(conflict["conflict"], true);
        let vault = local.vault_id().to_owned();
        drop(local);
        let mut app = Service::new(path);
        app.open_existing(&vault, Some(pass)).unwrap();
        let plan = changes(json!([{"id":id,"rev":conflict["rev"],"title":"new"}]));
        assert_eq!(
            run(&mut app, &vault, plan, None).unwrap_err().code,
            "staleNote"
        );
        assert_eq!(
            app.call(json!({"op":"metadata","id":id})).unwrap(),
            conflict
        );
    }

    #[test]
    fn stale_batch_fails_before_any_edit_and_late_failure_reports_exact_progress() {
        let (_root, mut app, vault) = session();
        let a = note(&mut app, "a");
        let b = note(&mut app, "b");
        let c = note(&mut app, "c");
        let plan = || {
            changes(json!([
                {"id":"a","rev":a["rev"],"title":"先改"},
                {"id":"b","rev":b["rev"],"title":"冲突"},
                {"id":"c","rev":c["rev"],"title":"后改"}
            ]))
        };
        let preview = run(&mut app, &vault, plan(), None).unwrap();
        let newer = app
            .call(json!({"op":"save","kind":"note","id":"b","rev":b["rev"],
            "data":{"title":"其他更改"}}))
            .unwrap();
        let err = run(&mut app, &vault, plan(), preview["fingerprint"].as_str()).unwrap_err();
        assert_eq!(err.code, "staleNote");
        assert_eq!(
            err.details,
            json!({"count":3, "applied":0, "failedIndex":1})
        );
        assert_eq!(get(&mut app, "a"), a);
        // Simulate the same change arriving after preflight to exercise the
        // writer's second revision check without a race-prone test thread.
        let late = apply(&mut app, &plan()).unwrap_err();
        assert_eq!(late.code, "applyFailed");
        assert_eq!(
            late.details,
            json!({"count":3,"applied":1,"unchanged":0,"failedIndex":1,"remaining":1})
        );
        assert_eq!(get(&mut app, "a")["title"], "先改");
        assert_eq!(get(&mut app, "b"), newer);
        assert_eq!(get(&mut app, "c"), c);
    }
}
