//! Bounded projections. Never render first-line fallbacks, snippets, archived
//! files, credentials or arbitrary extension fields in metadata responses.
use crate::{Error, Result, protocol};
use serde_json::{Value, json};
use suileaf_core::Service;

pub(super) fn visible(note: &Value) -> bool {
    note["kind"] == "note"
        && note["deleted"] == false
        && note["locked"] == false
        && note["conflict"] != true
}

// Check identity, type and readability before requesting any payload and
// again after loading it. Neither command accepts a per-note credential.
pub(super) fn load(service: &mut Service, id: &str, rev: &str) -> Result<Value> {
    let stale = || Error::new("staleNote", "笔记不可用或版本已变化，请重新核对");
    let mut note = Value::Null;
    for op in ["metadata", "get"] {
        note = service
            .call(json!({"op":op, "id":id}))
            .map_err(|_| stale())?;
        if !visible(&note) || note["id"] != id || note["rev"] != rev {
            return Err(stale());
        }
    }
    Ok(note)
}

fn tags(note: &Value) -> impl Iterator<Item = &str> {
    note["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

// Older SiYuan imports could embed a now-protected parent's title in a
// descendant's stored path. Expose only its notebook, even when searching.
fn path(note: &Value) -> std::borrow::Cow<'_, str> {
    if note["siyuanId"].is_string()
        && note["sourcePath"].is_null()
        && note["parentId"].as_str().is_some_and(|s| !s.is_empty())
    {
        return note["notebook"]["name"]
            .as_str()
            .unwrap_or_default()
            .replace('/', "／")
            .into();
    }
    note["path"].as_str().unwrap_or_default().into()
}

fn project(note: &Value) -> Value {
    json!({"id":note["id"], "rev":note["rev"], "title":note["title"].as_str().unwrap_or_default(),
        "path":path(note), "date":note["date"].as_str(),
        "tags":tags(note).collect::<Vec<_>>()})
}

pub(super) fn read(service: &mut Service, id: &str, rev: &str) -> Result<Value> {
    let note = load(service, id, rev)?;
    let mut data = project(&note);
    data["body"] = json!(note["body"].as_str().unwrap_or_default());
    Ok(data)
}

pub(super) fn page(
    service: &Service,
    query: Option<&str>,
    offset: usize,
    limit: usize,
) -> Result<Value> {
    let query = query.map(|q| q.trim().to_lowercase());
    if !(1..=100).contains(&limit)
        || query
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 4096)
    {
        return Err(protocol::invalid());
    }
    let mut items = Vec::new();
    let mut total = 0;
    service
        .visit_note_heads(|note| {
            if !visible(note) {
                return;
            }
            if let Some(needle) = &query
                && !path(note).to_lowercase().contains(needle)
                && !["title", "date", "body"]
                    .iter()
                    .filter_map(|key| note[*key].as_str())
                    .chain(tags(note))
                    .any(|s| s.to_lowercase().contains(needle))
            {
                return;
            }
            if total >= offset && items.len() < limit {
                items.push(project(note));
            }
            total += 1;
        })
        .map_err(|_| Error::new("scanFailed", "未能完整读取笔记，请核对笔记库"))?;
    Ok(json!({"items":items,"offset":offset,"limit":limit,"total":total}))
}
