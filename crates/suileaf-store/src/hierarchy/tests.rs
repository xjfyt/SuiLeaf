use super::*;
use tempfile::tempdir;
use zeroize::Zeroizing;

const PASS: &str = "fixture vault password";

fn rev(item: &Value) -> &str {
    item["rev"].as_str().unwrap()
}

fn copy(source: &Vault, dest: &mut Vault) -> Result<()> {
    dest.apply_batch(source.revisions()?.into_iter().map(|id| {
        let frame = Zeroizing::new(source.export_revision(&id)?);
        Ok((id, frame))
    }))
}

#[test]
fn display_projection_handles_deep_trees_without_recursion() {
    let mut notes: Vec<_> = (0..9000)
        .map(|id| {
            let mut item = json!({"kind":"note","id":id.to_string()});
            if id < 8999 {
                item["parentId"] = (id + 1).to_string().into();
            }
            item
        })
        .collect();
    project_note_tree(&mut notes);
    assert_eq!(notes[0]["parentId"], "1");
    assert_eq!(notes[8998]["parentId"], "8999");
    assert!(notes[8999]["parentId"].is_null());
}

#[test]
fn independent_moves_can_sync_as_a_cycle_without_losing_either_document() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PASS)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PASS, &a.header()?)?;
    let first = a.put("left", "note", None, &json!({"title":"甲"}), None)?;
    let last = a.put("right", "note", None, &json!({"title":"乙"}), None)?;
    copy(&a, &mut b)?;
    a.put_note(
        "left",
        Some(rev(&first)),
        &json!({"title":"甲","parentId":"right"}),
        None,
        Some(rev(&last)),
    )?;
    b.put_note(
        "right",
        Some(rev(&last)),
        &json!({"title":"乙","parentId":"left"}),
        None,
        Some(rev(&first)),
    )?;
    copy(&a, &mut b)?;
    copy(&b, &mut a)?;
    let mut one = a.list_kind("note")?;
    let mut two = b.list_kind("note")?;
    two.reverse();
    project_note_tree(&mut one);
    project_note_tree(&mut two);
    two.reverse();
    assert_eq!(one, two);
    assert!(one[0]["parentId"].is_null());
    assert_eq!(one[1]["parentId"], "left");
    assert_eq!(a.get("left", None)?["parentId"], "right");
    assert!(a.ancestors("left", None)?.is_empty());
    assert!(
        a.put_note(
            "leaf",
            None,
            &json!({"parentId":"left"}),
            None,
            Some(rev(&one[0]))
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn conflicted_parent_cannot_be_used_for_new_children_but_existing_children_survive() -> Result<()> {
    let temp = tempdir()?;
    let (mut a, _) = Vault::create(&temp.path().join("a"), PASS)?;
    let mut b = Vault::bootstrap(&temp.path().join("b"), PASS, &a.header()?)?;
    let initial = a.put("root", "note", None, &json!({"title":"old"}), None)?;
    let child = a.put_note(
        "child",
        None,
        &json!({"parentId":"root","title":"keep"}),
        None,
        Some(rev(&initial)),
    )?;
    copy(&a, &mut b)?;
    let left = a.put(
        "root",
        "note",
        Some(rev(&initial)),
        &json!({"title":"left-hidden"}),
        None,
    )?;
    b.put(
        "root",
        "note",
        Some(rev(&initial)),
        &json!({"title":"right-hidden"}),
        None,
    )?;
    copy(&b, &mut a)?;
    assert!(a.ancestors("root", None)?.is_empty());
    assert!(
        a.put_note(
            "second",
            None,
            &json!({"parentId":"root"}),
            None,
            Some(rev(&left))
        )
        .is_err()
    );
    let mut notes = a.list_kind("note")?;
    project_note_tree(&mut notes);
    assert!(!json!(notes).to_string().contains("hidden"));
    assert!(notes[0]["parentId"].is_null());
    let revised = a.put(
        "child",
        "note",
        Some(rev(&child)),
        &json!({"title":"new"}),
        None,
    )?;
    assert_eq!(revised["parentId"], "root");
    Ok(())
}

#[test]
fn offline_first_diaries_preserve_both_entries_and_rejoin_the_same_month() -> Result<()> {
    let root = tempdir()?;
    let (mut a, _) = Vault::create(&root.path().join("a"), PASS)?;
    let mut b = Vault::bootstrap(&root.path().join("b"), PASS, &a.header()?)?;
    let diary = |body: &str| {
        json!({
            "date":"2032-01-03","title":"3日","body":body,"updatedAt":"2032-01-03T01:00:00Z"
        })
    };
    let first = a.create_diary("a", diary("上午"), None)?;
    let last = b.create_diary("b", diary("傍晚"), None)?;
    assert_eq!(first["parentId"], last["parentId"]);
    copy(&b, &mut a)?;
    let mut notes = a.list_kind("note")?;
    project_note_tree(&mut notes);
    assert_eq!(
        notes.iter().filter(|n| n["date"] == "2032-01-03").count(),
        2
    );
    let conflicts = a.conflicts()?;
    assert_eq!(conflicts.len(), 3);
    for item in conflicts {
        let id = item["id"].as_str().unwrap();
        a.resolve(id, rev(&item), rev(&item["choices"][0]), None)?;
    }
    let third = a.create_diary("c", diary("夜晚"), None)?;
    assert_eq!(third["parentId"], first["parentId"]);
    copy(&a, &mut b)?;
    assert!(b.conflicts()?.is_empty());
    assert_eq!(
        b.ancestors(first["parentId"].as_str().unwrap(), Some("日记"))?
            .len(),
        2
    );
    for (id, body) in [("a", "上午"), ("b", "傍晚"), ("c", "夜晚")] {
        let entry = b.get(id, None)?;
        assert_eq!(entry["body"], body);
        assert_eq!(entry["parentId"], first["parentId"]);
    }
    Ok(())
}
