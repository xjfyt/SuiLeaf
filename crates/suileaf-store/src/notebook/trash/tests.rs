use crate::Vault;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use tempfile::tempdir;
use zeroize::Zeroizing;

const PW: &str = "fixture vault pass";

fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

fn rev(v: &Value) -> &str {
    v["rev"].as_str().unwrap()
}

fn token(v: &Value) -> &str {
    v["token"].as_str().unwrap()
}

fn ids(v: &Value) -> BTreeSet<&str> {
    v["ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect()
}

fn child(vault: &mut Vault, child_id: &str, parent: &Value) -> Result<Value> {
    vault.put_note(
        child_id,
        None,
        &json!({"parentId":id(parent), "body":"保留\n🎨"}),
        None,
        Some(rev(parent)),
    )
}

#[test]
fn note_scope_follows_the_visible_branch_and_rechecks_descendant_revisions() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let root = vault.put("root", "note", None, &json!({"path":"work"}), None)?;
    let branch = child(&mut vault, "branch", &root)?;
    let sibling = child(&mut vault, "sibling", &root)?;
    let parent = child(&mut vault, "middle", &branch)?;
    let leaf = child(&mut vault, "leaf", &parent)?;
    let revision = rev(&branch);
    assert!(
        vault
            .trash_plan("note", "branch", revision, "elsewhere")
            .is_err()
    );
    assert!(
        vault
            .trash_plan("note", "branch", rev(&root), "work")
            .is_err()
    );
    let plan = vault.trash_plan("note", "branch", revision, "work")?;
    assert_eq!(ids(&plan), BTreeSet::from(["branch", "middle", "leaf"]));
    assert_eq!(plan["notes"], 3);
    vault.put(
        "leaf",
        "note",
        Some(rev(&leaf)),
        &json!({"body":"更正"}),
        None,
    )?;
    let before = (vault.list()?, vault.pending()?);
    assert!(
        vault
            .trash_tree("note", "branch", revision, "work", token(&plan))
            .is_err()
    );
    assert_eq!((vault.list()?, vault.pending()?), before);

    let plan = vault.trash_plan("note", "branch", revision, "work")?;
    let done = vault.trash_tree("note", "branch", revision, "work", token(&plan))?;
    assert_eq!(vault.get("root", None)?, root);
    assert_eq!(vault.get("sibling", None)?, sibling);
    assert_eq!(vault.deleted()?.len(), 3);
    assert_eq!(done["undo"].as_array().unwrap().len(), 3);
    vault.undo_trash(&done["undo"])?;
    assert_eq!(vault.get("leaf", None)?["body"], "更正");
    let restored = vault.get("middle", None)?;
    assert_eq!(restored["body"], parent["body"]);
    assert_eq!(restored["parentId"], branch["id"]);
    assert_ne!(rev(&restored), rev(&parent));
    assert!(vault.undo_trash(&done["undo"]).is_err());
    Ok(())
}

#[test]
fn implicit_book_requires_live_members_and_never_matches_a_new_explicit_book() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    assert!(vault.trash_plan("notebook", "", "", "").is_err());
    assert!(vault.trash_plan("notebook", "", "", "A").is_err());
    let original = vault.put("one", "note", None, &json!({"path":"A/sub"}), None)?;
    let plan = vault.trash_plan("notebook", "", "", "A")?;
    let adjacent = vault.put("two", "note", None, &json!({"path":"A/sub"}), None)?;
    assert!(
        vault
            .trash_tree("notebook", "", "", "A", token(&plan))
            .is_err()
    );
    let revised = vault.trash_plan("notebook", "", "", "A")?;
    let book = vault.create_notebook("A")?;
    assert!(
        vault
            .trash_tree("notebook", "", "", "A", token(&revised))
            .is_err()
    );
    assert!(vault.trash_plan("notebook", "", "", "A").is_err());
    assert!(vault.trash_plan("notebook", id(&book), "", "A").is_err());
    assert_eq!(vault.get("one", None)?, original);
    assert_eq!(vault.get("two", None)?, adjacent);

    let plan = vault.trash_plan("notebook", "", "", "A/sub")?;
    let done = vault.trash_tree("notebook", "", "", "A/sub", token(&plan))?;
    assert_eq!(ids(&done), BTreeSet::from(["one", "two"]));
    assert_eq!(vault.get(id(&book), None)?, book);
    // Each tombstone also remains restorable through the regular recycle bin.
    vault.restore("two", rev(&vault.metadata("two")?), "", None)?;
    let before = (vault.list()?, vault.pending()?);
    assert!(vault.undo_trash(&done["undo"]).is_err());
    assert_eq!((vault.list()?, vault.pending()?), before);
    Ok(())
}

fn transfer(from: &Vault, to: &mut Vault) -> Result<()> {
    to.apply_batch(from.revisions()?.into_iter().map(|rev| {
        let frame = Zeroizing::new(from.export_revision(&rev)?);
        Ok((rev, frame))
    }))
}

#[test]
fn notebook_scope_matches_path_segments_and_never_exposes_skipped_members() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(&dir.path().join("a"), PW)?;
    let mut peer = Vault::bootstrap(&dir.path().join("b"), PW, &vault.header()?)?;
    let book = vault.create_notebook("A")?;
    let nested = vault.create_notebook("A/sub")?;
    let asset = vault.put("image", "asset", None, &json!({"data":"AQID"}), None)?;
    let adjacent = vault.put("adjacent", "note", None, &json!({"path":"AB/sub"}), None)?;
    let ledger = vault.put("ledger", "table", None, &json!({"path":"A"}), None)?;
    vault.put(
        "note",
        "note",
        None,
        &json!({"path":"A","body":"asset://image"}),
        None,
    )?;
    vault.put("sheet", "table", None, &json!({"path":"A/sub"}), None)?;
    let row = vault.put(
        "row",
        "row",
        None,
        &json!({"tableId":"sheet","noteId":"note"}),
        None,
    )?;
    let prior = vault.put("prior", "note", None, &json!({"path":"A"}), None)?;
    vault.delete("prior", rev(&prior), None)?;
    let hidden = vault.put(
        "private",
        "note",
        None,
        &json!({"path":"A/secret"}),
        Some("fixture secret pass"),
    )?;
    vault.put(
        "outside",
        "note",
        None,
        &json!({"path":"B"}),
        Some("fixture secret pass"),
    )?;
    let fork = vault.put("fork", "note", None, &json!({"path":"A"}), None)?;
    transfer(&vault, &mut peer)?;
    for (device, body) in [(&mut vault, "left"), (&mut peer, "right")] {
        device.put(
            "fork",
            "note",
            Some(rev(&fork)),
            &json!({"path":"A","body":body}),
            None,
        )?;
    }
    transfer(&peer, &mut vault)?;
    let conflicts = vault.conflicts()?;
    assert!(
        vault
            .trash_plan("note", "private", rev(&hidden), "A/secret")
            .is_err()
    );
    let plan = vault.trash_plan("notebook", id(&book), rev(&book), "A")?;
    assert_eq!(plan["skippedLocked"], 2);
    assert_eq!(plan["skippedConflicts"], 1);
    assert_eq!(plan["notebooks"], 2);
    assert_eq!(plan["notes"], 1);
    assert_eq!(plan["tables"], 1);
    assert_eq!(
        ids(&plan),
        BTreeSet::from([id(&book), id(&nested), "note", "sheet"])
    );
    let done = vault.trash_tree("notebook", id(&book), rev(&book), "A", token(&plan))?;
    for response in [&plan, &done] {
        for key in ["private", "outside", "secret", "fork", "prior"] {
            assert!(!response.to_string().contains(key));
        }
    }
    assert_eq!(vault.deleted()?.len(), 5);
    assert_eq!(vault.conflicts()?, conflicts);
    assert_eq!(vault.get("private", Some("fixture secret pass"))?, hidden);
    for record in [asset, row, ledger, adjacent] {
        assert_eq!(vault.get(id(&record), None)?, record);
    }
    vault.undo_trash(&done["undo"])?;
    assert_eq!(vault.deleted()?.len(), 1);
    assert_eq!(vault.get("note", None)?["body"], "asset://image");
    assert_eq!(vault.get(id(&nested), None)?["path"], "A/sub");
    Ok(())
}

#[test]
fn trash_and_undo_are_atomic_and_never_replace_a_late_book() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    for page in ["a", "b"] {
        vault.put(page, "note", None, &json!({"path":"group"}), None)?;
    }
    let plan = vault.trash_plan("notebook", "", "", "group")?;
    let fail = "CREATE TEMP TABLE attempts(n INTEGER);
        CREATE TEMP TRIGGER fail_batch BEFORE INSERT ON changes BEGIN
           INSERT INTO attempts VALUES (1);
           SELECT CASE WHEN (SELECT count(*) FROM attempts) > 1
             THEN RAISE(ABORT, 'synthetic write failure') END;
         END;";
    let clear = "DROP TRIGGER fail_batch; DROP TABLE attempts;";
    let before = (vault.list()?, vault.pending()?);
    vault.conn.execute_batch(fail)?;
    assert!(
        vault
            .trash_tree("notebook", "", "", "group", token(&plan))
            .is_err()
    );
    assert_eq!((vault.list()?, vault.pending()?), before);
    vault.conn.execute_batch(clear)?;

    let done = vault.trash_tree("notebook", "", "", "group", token(&plan))?;
    let before = (vault.list()?, vault.pending()?);
    let mut partial = done["undo"].clone();
    partial.as_array_mut().unwrap().pop();
    assert!(vault.undo_trash(&partial).is_err());
    vault.conn.execute_batch(fail)?;
    assert!(vault.undo_trash(&done["undo"]).is_err());
    assert_eq!((vault.list()?, vault.pending()?), before);
    vault.conn.execute_batch(clear)?;

    let late = vault.create_notebook("group")?;
    assert!(vault.undo_trash(&done["undo"]).is_err());
    assert_eq!(vault.get(id(&late), None)?, late);
    assert_eq!(vault.deleted()?.len(), 2);
    Ok(())
}

#[test]
fn old_import_uses_projected_paths_and_cannot_pull_in_cross_book_children() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let root = vault.put(
        "root",
        "note",
        None,
        &json!({"path":"A","siyuanId":"doc"}),
        None,
    )?;
    let legacy =
        json!({"parentId":"root","path":"A/old title","siyuanId":"sub","notebook":{"name":"A"}});
    vault.import_new(
        [
            json!({"id":"child","kind":"note","data":legacy}),
            json!({"id":"other","kind":"note","data":{"parentId":"root","path":"B"}}),
        ]
        .into_iter()
        .map(Ok),
    )?;
    assert!(vault.trash_plan("notebook", "", "", "A/old title").is_err());
    let plan = vault.trash_plan("note", "root", rev(&root), "A")?;
    assert_eq!(ids(&plan), BTreeSet::from(["root", "child"]));
    let done = vault.trash_tree("note", "root", rev(&root), "A", token(&plan))?;
    assert_eq!(vault.get("other", None)?["path"], "B");
    vault.undo_trash(&done["undo"])?;
    assert_eq!(vault.get("child", None)?["path"], legacy["path"]);
    Ok(())
}
