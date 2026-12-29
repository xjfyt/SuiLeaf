use crate::Vault;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use tempfile::tempdir;
use zeroize::Zeroizing;

const PW: &str = "fixture vault pass";
const ORDER: &str = "tree-order-v1";

fn rev(v: &Value) -> &str {
    v["rev"].as_str().unwrap()
}

fn movement(source: &Value, path: &str, parent: Option<&Value>) -> Value {
    json!({
        "kind":source["kind"], "id":source["id"], "rev":source["rev"],
        "path":source["path"], "newPath":path,
        "parentId":parent.map_or("", |p| p["id"].as_str().unwrap()),
        "parentRev":parent.map_or("", rev)
    })
}

fn branch(vault: &mut Vault) -> Result<Value> {
    let root = vault.put(
        "root",
        "note",
        None,
        &json!({
            "path":"A","title":"日记","date":"2020-01-02","body":"原文\n🌙",
            "sourcePath":"原始/目录","siyuanId":"source-root",
            "createdAt":"2020-01-03T03:00:00Z","updatedAt":"2020-01-05T11:00:00Z"
        }),
        None,
    )?;
    let middle = vault.put_note(
        "middle",
        None,
        &json!({"parentId":"root","title":"中"}),
        None,
        Some(rev(&root)),
    )?;
    vault.put_note(
        "leaf",
        None,
        &json!({"parentId":"middle","body":"末"}),
        None,
        Some(rev(&middle)),
    )?;
    Ok(root)
}

#[test]
fn moving_a_branch_preserves_dates_source_content_and_edges() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let root = branch(&mut vault)?;
    let dest = vault.put("dest", "note", None, &json!({"path":"B"}), None)?;
    let order = json!({"dest":["root"]});
    let done = vault.move_tree(|snapshot| {
        assert!(!snapshot.conn.is_autocommit());
        assert_eq!(snapshot.get("root", None)?, root);
        Ok((movement(&root, "B", Some(&dest)), order.clone()))
    })?;
    assert_eq!(done["updated"], 3);
    assert_eq!(vault.get_local(ORDER)?, Some(order));
    assert_eq!(vault.get("dest", None)?, dest);
    let moved = vault.get("root", None)?;
    for key in [
        "date",
        "body",
        "title",
        "createdAt",
        "updatedAt",
        "siyuanId",
        "sourcePath",
    ] {
        assert_eq!(moved[key], root[key]);
    }
    for (id, parent) in [("root", "dest"), ("middle", "root"), ("leaf", "middle")] {
        let note = vault.get(id, None)?;
        assert_eq!(note["path"], "B");
        assert_eq!(note["parentId"], parent);
    }

    vault.move_tree(|_| Ok((movement(&moved, "", None), json!({}))))?;
    let detached = vault.get("root", None)?;
    for key in ["path", "parentId"] {
        assert!(detached[key].is_null() || detached[key] == "");
    }
    assert_eq!(vault.get("leaf", None)?["parentId"], "middle");
    assert_eq!(vault.get("leaf", None)?["body"], "末");
    Ok(())
}

#[test]
fn reordering_is_local_and_rejected_plans_leave_every_head_unchanged() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let root = branch(&mut vault)?;
    let leaf = vault.get("leaf", None)?;
    let dest = vault.put("other", "note", None, &json!({"path":"B"}), None)?;
    let before = (vault.list()?, vault.pending()?);
    let order = json!({"A":["root"]});
    let done = vault.move_tree(|_| Ok((Value::Null, order.clone())))?;
    assert_eq!(done["updated"], 0);
    assert!(vault.move_tree(|_| bail!("stale snapshot")).is_err());
    let valid = movement(&root, "B", Some(&dest));
    for (key, value) in [
        ("id", "missing"),
        ("rev", "stale"),
        ("path", "C"),
        ("newPath", "C"),
        ("parentRev", "stale"),
    ] {
        let mut invalid = valid.clone();
        invalid[key] = json!(value);
        assert!(vault.move_tree(|_| Ok((invalid, json!({})))).is_err());
    }
    for parent in [&root, &leaf] {
        assert!(
            vault
                .move_tree(|_| Ok((movement(&root, "A", Some(parent)), json!({}))))
                .is_err()
        );
    }

    vault.conn.execute_batch(
        "CREATE TEMP TRIGGER fail_order BEFORE INSERT ON local BEGIN
            SELECT RAISE(ABORT,'synthetic preference failure');
         END;
         CREATE TEMP TRIGGER fail_update BEFORE UPDATE ON local BEGIN
            SELECT RAISE(ABORT,'synthetic preference failure');
         END;",
    )?;
    assert!(vault.move_tree(|_| Ok((valid, json!({})))).is_err());
    assert_eq!((vault.list()?, vault.pending()?), before);
    assert_eq!(vault.get_local(ORDER)?, Some(order));
    Ok(())
}

fn transfer(from: &Vault, to: &mut Vault) -> Result<()> {
    to.apply_batch(from.revisions()?.into_iter().map(|rev| {
        let frame = Zeroizing::new(from.export_revision(&rev)?);
        Ok((rev, frame))
    }))
}

#[test]
fn notebook_move_checks_identity_and_collisions_and_skips_unreadable_members() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(&dir.path().join("a"), PW)?;
    let mut peer = Vault::bootstrap(&dir.path().join("b"), PW, &vault.header()?)?;
    let book = vault.create_notebook("A")?;
    vault.create_notebook("B")?;
    vault.create_notebook("A/sub")?;
    vault.create_notebook("C/A")?;
    vault.put("page", "note", None, &json!({"path":"A"}), None)?;
    vault.put("sheet", "table", None, &json!({"path":"A/sub"}), None)?;
    let locked = vault.put(
        "private",
        "note",
        None,
        &json!({"path":"A/secret"}),
        Some("fixture note pass"),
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
    let before = (vault.list()?, vault.pending()?);
    let mut wrong = movement(&book, "B/A", None);
    wrong["id"] = json!("other");
    for plan in [
        wrong,
        movement(&book, "C/A", None),
        movement(&book, "A/sub/A", None),
    ] {
        assert!(vault.move_tree(|_| Ok((plan, json!({})))).is_err());
    }
    assert_eq!((vault.list()?, vault.pending()?), before);
    assert_eq!(vault.get_local(ORDER)?, None);

    let order = json!({"B":["B/A"]});
    let done = vault.move_tree(|_| Ok((movement(&book, "B/A", None), order.clone())))?;
    assert_eq!(done["updated"], 4);
    assert_eq!(done["skippedLocked"], 1);
    assert_eq!(done["skippedConflicts"], 1);
    assert_eq!(vault.get("page", None)?["path"], "B/A");
    assert_eq!(vault.get("sheet", None)?["path"], "B/A/sub");
    assert_eq!(vault.get("private", Some("fixture note pass"))?, locked);
    assert_eq!(vault.conflicts()?, conflicts);
    assert_eq!(vault.get_local(ORDER)?, Some(order));
    Ok(())
}

#[test]
fn moving_within_a_book_keeps_the_projected_descendants_of_old_imports() -> Result<()> {
    let dir = tempdir()?;
    let (mut vault, _) = Vault::create(dir.path(), PW)?;
    let dest = vault.put("dest", "note", None, &json!({"path":"A"}), None)?;
    vault.import_new([
        json!({"id":"top","kind":"note","data":{"path":"A","siyuanId":"t"}}),
        json!({"id":"parent","kind":"note","data":{"path":"A/Top","siyuanId":"p","parentId":"top"}}),
        json!({"id":"child","kind":"note","data":{"path":"A/Top/Parent","siyuanId":"c","parentId":"parent"}}),
    ].into_iter().map(Ok))?;
    let mut parent = vault.get("parent", None)?;
    parent["path"] = json!("A");
    vault.move_tree(|_| Ok((movement(&parent, "A", Some(&dest)), json!({}))))?;
    let chain = vault.ancestors("child", Some("A"))?;
    assert_eq!(
        chain
            .iter()
            .map(|n| n["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["dest", "parent", "child"]
    );
    assert_eq!(vault.get("child", None)?["sourcePath"], "A/Top/Parent");
    Ok(())
}
