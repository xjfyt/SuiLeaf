//! 单独改图标只追加笔记本修订，不重写该目录下的笔记或表格。
use super::{Vault, normalize_notebook_path};
use crate::project_note_tree;
use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub(super) fn body(path: &str, icon: Option<&str>) -> Value {
    let mut data = json!({"path":path});
    if let Some(icon) = icon {
        data["icon"] = json!(icon);
    }
    data
}

// 存储协议只允许短小的静态 Unicode 字段。宿主命令还会核对单个表情的完整序列。
// 同步时不依赖某个设备的表情目录版本，旧设备缺少对应字形也不会改写原文。
pub(super) fn valid_field(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        s.len() <= 128 && !s.is_ascii() && s.chars().all(|c| {
            !c.is_whitespace() && !c.is_control()
                && (!c.is_ascii() || matches!(c, '#' | '*' | '0'..='9'))
                && !matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    })
}

fn belongs(item: &Value, path: &str) -> bool {
    item["path"].as_str().is_some_and(|raw| {
        // 桌面目录把旧路径中的连续斜线与分段空白折叠为同一分组。
        let mut parts = raw.split('/').map(str::trim).filter(|p| !p.is_empty());
        path.split('/').all(|segment| parts.next() == Some(segment))
    })
}

impl Vault {
    /// 授权依据必须来自写事务内仍可见的分组。旧导入文档的真实存储路径
    /// 有时包含祖先标题，须使用与侧栏一致的投影，避免用它重建私密目录。
    fn visible_group(&self, path: &str) -> Result<bool> {
        for kind in ["notebook", "table"] {
            let mut found = false;
            self.visit_kind(kind, |v| {
                if v["id"] != "ledger" && belongs(&v, path) {
                    found = true;
                }
            })?;
            if found {
                return Ok(true);
            }
        }
        let mut notes = Vec::new();
        self.visit_kind("note", |mut item| {
            if let Some(fields) = item.as_object_mut()
                && !["deleted", "locked", "conflict"]
                    .iter()
                    .any(|k| fields.get(*k).is_some_and(|v| v == true))
            {
                fields.retain(|key, _| {
                    matches!(
                        key.as_str(),
                        "id" | "kind"
                            | "path"
                            | "parentId"
                            | "notebook"
                            | "siyuanId"
                            | "sourcePath"
                    )
                });
                notes.push(item);
            }
        })?;
        project_note_tree(&mut notes);
        Ok(notes.iter().any(|note| belongs(note, path)))
    }

    /// A missing revision represents a visible directory without its own record.
    /// Pin it and its icon together in a single revision, or refuse a stale edit.
    pub fn set_notebook_icon(
        &mut self,
        path: &str,
        rev: Option<&str>,
        icon: Option<&str>,
    ) -> Result<Value> {
        let path = normalize_notebook_path(path)?;
        let tx = self.write()?;
        let result = if let Some(rev) = rev {
            let (item, ring, previous) = self.editable_notebook(&path, rev)?;
            let next = body(&path, icon);
            if previous == next {
                item.display(previous)?
            } else {
                self.append(
                    &item.meta.id,
                    "notebook",
                    std::slice::from_ref(&item),
                    &item.access,
                    &ring,
                    &next,
                    false,
                    false,
                )?
            }
        } else {
            ensure!(self.visible_group(&path)?, "directory unavailable");
            if icon.is_some() {
                self.insert_notebook(&path, icon)?
            } else {
                self.ensure_notebook_available(&path, None)?;
                json!({"kind":"notebook", "path":path, "rev":null})
            }
        };
        tx.commit()?;
        Ok(result)
    }
}
