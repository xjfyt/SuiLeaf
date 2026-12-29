//! Order-independent tree projection. An edge may disappear in the UI before
//! a parent revision arrives, but nothing in storage is removed or rewritten.

use super::{follows, legacy, parent, path};
use serde_json::{Value, json};
use std::collections::HashMap;

fn visible(note: &Value) -> bool {
    note["kind"] == "note"
        && note["locked"] != true
        && note["conflict"] != true
        && note["deleted"] != true
}

/// Given all visible notes in a snapshot, project ancestor IDs and notebook
/// paths. This is for presentation only. Open a document by ID before editing.
pub fn project_note_tree(notes: &mut [Value]) {
    let index: HashMap<&str, usize> = notes
        .iter()
        .enumerate()
        .filter(|(_, n)| visible(n))
        .filter_map(|(at, n)| Some((n["id"].as_str()?, at)))
        .collect();
    let mut parents: Vec<Option<usize>> = notes
        .iter()
        .map(|note| {
            let dest = *index.get(parent(note)?)?;
            (visible(note) && follows(note, &notes[dest])).then_some(dest)
        })
        .collect();
    // Two valid offline edits to different notes can form a cycle. Break
    // one deterministic display edge only, even if siblings were reordered.
    // The explicit stack also handles paths deeper than the native call stack.
    let mut roots = vec![None; notes.len()];
    let mut visiting = vec![false; notes.len()];
    let mut stack = Vec::new();
    for start in 0..notes.len() {
        if roots[start].is_some() || !visible(&notes[start]) {
            continue;
        }
        let mut node = start;
        let root = loop {
            if let Some(known) = roots[node] {
                break known;
            }
            if visiting[node] {
                let mut first = node;
                let mut edge = parents[node];
                while let Some(next) = edge {
                    if next == node {
                        break;
                    }
                    if notes[next]["id"].as_str() < notes[first]["id"].as_str() {
                        first = next;
                    }
                    edge = parents[next];
                }
                parents[first] = None;
                break first;
            }
            visiting[node] = true;
            stack.push(node);
            match parents[node] {
                Some(next) => node = next,
                None => break node,
            }
        };
        for i in stack.drain(..) {
            roots[i] = Some(root);
            visiting[i] = false;
        }
    }

    // An old import may have copied a now-locked ancestor title into its
    // descendant's path. Do not recreate that title as a folder in the tree.
    let mut detached = vec![false; notes.len()];
    for i in 0..notes.len() {
        if parents[i].is_none() && parent(&notes[i]).is_some() && visible(&notes[i]) {
            detached[i] = true;
            if legacy(&notes[i]) {
                let book = notes[i]["notebook"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .replace('/', "／");
                notes[i]["path"] = json!(book);
            }
            if let Some(item) = notes[i].as_object_mut() {
                item.remove("parentId");
            }
        }
    }
    for (i, root) in roots.into_iter().enumerate() {
        let Some(root) = root else { continue };
        if let Some(item) = notes[i].as_object_mut() {
            item.remove("storedPath");
            if detached[root] {
                item.remove("sourcePath");
            }
        }
        if path(&notes[i]) != path(&notes[root]) {
            let original = notes[i]["path"].take();
            notes[i]["path"] = json!(path(&notes[root]));
            if !detached[root] {
                notes[i]["storedPath"] = original.clone();
                if notes[i]["sourcePath"].is_null() {
                    notes[i]["sourcePath"] = original;
                }
            }
        }
    }
}
