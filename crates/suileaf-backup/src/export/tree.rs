//! 明文清单只保存当前快照能证明可见的文档关系，不用旧标题路径推断权限。
use super::{BTreeMap, BTreeSet, Edits, Report, Value, json};

#[derive(Clone, Copy, Default)]
struct Branch {
    parent: Option<usize>,
    complete: bool,
}

// 从全部可见根或断开的子树根迭代。未被访问的循环分量按独立文档处理。
// 路径断开后仍能保留下面每一条有效的父子边，但不能导出原始标题链。
fn branches(notes: &[(Value, Edits)]) -> Vec<Branch> {
    let indices: BTreeMap<_, _> = notes
        .iter()
        .enumerate()
        .filter_map(|(i, (note, _))| Some((note["id"].as_str()?, i)))
        .collect();
    let mut tree = vec![Branch::default(); notes.len()];
    let mut children = vec![Vec::new(); notes.len()];
    let mut pending = Vec::new();
    for (i, (note, _)) in notes.iter().enumerate() {
        let parent = &note["parentId"];
        if let Some(&p) = parent.as_str().and_then(|id| indices.get(id)) {
            children[p].push(i);
        } else {
            // 缺失父文档的旧导入可能连 parentId 都没有，只剩祖先路径。
            let orphaned = note["sourcePath"].as_str().is_some_and(|s| s.contains('/'))
                || (note["siyuanId"].is_string()
                    && note["sourcePath"].is_null()
                    && note["path"].as_str().is_some_and(|p| p.contains('/')));
            tree[i].complete = !orphaned && (parent.is_null() || parent == "");
            pending.push(i);
        }
    }
    while let Some(p) = pending.pop() {
        for &child in &children[p] {
            tree[child] = Branch {
                parent: Some(p),
                complete: tree[p].complete,
            };
            pending.push(child);
        }
    }
    tree
}

// 移动、改名或来源目录不完整后，旧标签可能已属于不可见的另一篇笔记。
// 逐段与当前链比对，不能仅凭直接父项可见就放行全部上级标题。
fn verified_source(
    notes: &[(Value, Edits)],
    tree: &[Branch],
    mut i: usize,
    book: &str,
    source: &str,
) -> bool {
    if !tree[i].complete {
        return false;
    }
    let mut parts = source.rsplit('/');
    while let Some(parent) = tree[i].parent {
        let Some(title) = notes[parent].0["title"].as_str() else {
            return false;
        };
        let label = title.chars().map(|c| if c == '/' { '／' } else { c });
        if parts.next().is_none_or(|part| !part.chars().eq(label)) {
            return false;
        }
        i = parent;
    }
    parts.next() == Some(book) && parts.next().is_none()
}

fn portable_icon(value: &str) -> bool {
    // 系统表情、旧版十六进制编号及文本符号。拒绝 API、路径和网络地址。
    value.len() <= 128
        && value.chars().all(|c| {
            !c.is_control()
                && (!c.is_ascii()
                    || c.is_ascii_alphanumeric()
                    || matches!(c, '-' | '_' | '*' | '#' | ' '))
        })
}

pub(super) fn project(
    notes: &[(Value, Edits)],
    notebooks: &[Value],
    stats: &mut Report,
) -> Vec<Value> {
    let tree = branches(notes);
    let known: BTreeSet<_> = notebooks
        .iter()
        .filter_map(|n| n["path"].as_str())
        .collect();
    let mut result = Vec::with_capacity(notes.len());
    for (i, (note, _)) in notes.iter().enumerate() {
        let mut entry = json!({});
        if let Some(p) = tree[i].parent {
            entry["parentId"] = notes[p].0["id"].clone();
        }
        let mut reduced = !tree[i].complete;
        let book = note["notebook"]["name"]
            .as_str()
            .map(|s| s.replace('/', "／"));
        let path = note["path"].as_str();
        let imported = note["siyuanId"].is_string() || book.is_some();
        let mut source = note["sourcePath"].as_str();
        if let Some(path) = path {
            if known.contains(path)
                || book.as_deref() == Some(path)
                || (!imported && tree[i].complete)
            {
                entry["path"] = path.into();
            } else {
                if let Some(name) = &book {
                    entry["path"] = name.as_str().into();
                }
                if imported && source.is_none() {
                    // 早期导入以 path 存放整个标题链。
                    source = Some(path);
                } else {
                    reduced = true;
                }
            }
        }
        if let Some(source) = source {
            let base = book.as_deref().or_else(|| entry["path"].as_str());
            if base.is_some_and(|name| verified_source(notes, &tree, i, name, source)) {
                entry["sourcePath"] = source.into();
            } else {
                reduced = true;
            }
        }
        stats.reduced_hierarchy += usize::from(reduced);
        let mut omitted = false;
        for key in ["icon", "sourceIcon"] {
            if note[key].is_null() {
                continue;
            }
            // 导入时未得到静态图标的来源值可能是任意外部资源名。
            let mapped =
                key == "icon" || entry["icon"].as_str().is_some_and(|v| !v.trim().is_empty());
            if let Some(text) = note[key].as_str().filter(|s| mapped && portable_icon(s)) {
                entry[key] = text.into();
            } else {
                omitted = true;
            }
        }
        stats.omitted_icons += usize::from(omitted);
        result.push(entry);
    }
    result
}
