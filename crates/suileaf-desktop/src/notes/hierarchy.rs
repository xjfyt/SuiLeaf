//! 文档用 ID 建立从属关系。面包屑仅保存可显示的标题，不能用于授权挂接。
//! 旧版导入有时在 path 里重复了整条祖先链。仅投影其显示，不重写导入数据。
use super::*;
use anyhow::ensure;
use std::borrow::Cow;

impl Notes {
    pub(super) fn display_path(&self) -> &str {
        self.projected_path
            .as_deref()
            .unwrap_or_else(|| s(&self.note, "path"))
    }

    pub(super) fn display_icon(&self) -> Cow<'_, str> {
        let raw = s(&self.note, "icon");
        if self.note["siyuanId"].is_string()
            && self.note["sourceIcon"].is_null()
            && raw.is_ascii()
            && raw.len() > 1
        {
            return Cow::Owned(suileaf_core::siyuan_emoji(raw).unwrap_or_default());
        }
        Cow::Borrowed(raw)
    }

    pub(super) fn read_parents(
        &mut self,
        ctx: &mut Ctx,
        parent: &str,
        path: &str,
        creating: bool,
    ) -> Result<String> {
        ensure!(!parent.is_empty(), "缺少父文档");
        let list = ctx.call(json!({"op":"ancestors","id":parent,"path":path}))?;
        let items = list.as_array().context("无法读取文档路径")?;
        let last = items.last().context("父文档已移动、删除或不可读")?;
        ensure!(
            last["id"] == parent
                && !s(last, "rev").is_empty()
                && (!creating || path == s(last, "path") || last["storedPath"] == path),
            "父文档位置已变化，请重新选择"
        );
        let mut labels = Vec::with_capacity(items.len());
        for row in items {
            let id = s(row, "id");
            ensure!(
                !id.is_empty()
                    && id != self.id()
                    && row["deleted"] != true
                    && row["locked"] != true
                    && row["conflict"] != true,
                "不可用的文档层级"
            );
            let name = match s(row, "title").trim() {
                "" => "未命名笔记",
                title => title,
            };
            labels.push((id.to_owned(), name.to_owned()));
        }
        self.parents = labels;
        self.projected_path = Some(s(last, "path").to_owned());
        Ok(s(last, "rev").to_owned())
    }

    pub(super) fn refresh_parents(&mut self, ctx: &mut Ctx) {
        let showing_path =
            self.drawer == Drawer::Details && ctx.field("path") == self.display_path();
        self.parents.clear();
        self.projected_path = None;
        let parent = s(&self.note, "parentId");
        if !parent.is_empty() {
            let parent = parent.to_owned();
            let path = s(&self.note, "path").to_owned();
            // 祖先不可访问时仍可编辑本篇。旧导入路径可能写有祖先标题，
            // 此时只显示来源笔记本，不能把过期标题再当作目录名展示。
            if self.read_parents(ctx, &parent, &path, false).is_err()
                && self.note["siyuanId"].is_string()
                && self.note["sourcePath"].is_null()
            {
                self.projected_path = Some(s(&self.note["notebook"], "name").replace('/', "／"));
            }
        }
        if showing_path && ctx.field("path") != self.display_path() {
            ctx.set("path", self.display_path());
        }
    }

    pub(super) fn open_parent(&mut self, ctx: &mut Ctx, index: usize) -> Result<()> {
        let (id, _) = self.parents.get(index).context("文档路径已变化")?.clone();
        self.refresh_parents(ctx);
        ensure!(
            self.parents.iter().any(|(current, _)| current == &id),
            "父文档不再可用"
        );
        ctx.go(Route::Note(id));
        Ok(())
    }

    /// 首次保存才创建日记层级。显式新建的子文档以真实父级为准，不拼接标题。
    pub(super) fn prepare_create(&self, req: &mut Value, copy: bool) {
        if copy {
            // 保存失败时原父项可能已经删除或改挂。恢复副本留在笔记本根部，
            // 既不携带已失效的父级修订，也不向该父项静默写入。
            if let Some(data) = req["data"].as_object_mut() {
                data.remove("parentId");
                data.insert("path".into(), json!(self.display_path()));
            }
        } else if !self.draft_parent_rev.is_empty() {
            req["parentRev"] = json!(self.draft_parent_rev);
            if let Some(data) = req["data"].as_object_mut() {
                data.remove("path");
            }
        } else if !self.date().is_empty() && s(&self.note, "path").is_empty() {
            req["diaryTree"] = json!(true);
        }
        self.bind_template(req, copy);
    }
}
