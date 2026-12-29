//! 附件来自明确的本地操作。打开文档只尝试读取本库内的有限数量图片。
use super::*;
use anyhow::ensure;
use std::path::Path;

const PREVIEW_LIMIT: usize = 64 * 1024 * 1024;
const PREVIEW_COUNT: usize = 12;

impl Notes {
    fn attach_data(&mut self, ctx: &mut Ctx, data: Value) -> Result<()> {
        let req = self.auth(json!({"op":"save","kind":"asset","data":data}));
        let saved = ctx.call(req).context("附件未能写入，原始文件未改变")?;
        ensure!(
            (saved["locked"] == true) == self.locked(),
            "附件保护范围异常，请核对"
        );
        let link = assets::markdown(&saved)?;
        self.editor.insert(&link);
        self.changed = Some(Instant::now());
        if self.preview(&saved).is_err() {
            self.skipped_previews += 1;
            ctx.toast("附件已保存，预览受限，可从附件列表另存");
        }
        self.save(ctx, false)
    }

    pub(super) fn attach_file(&mut self, ctx: &mut Ctx, path: &Path) -> Result<()> {
        self.attach_data(ctx, assets::from_path(path)?)
    }

    pub(super) fn paste_clipboard(&mut self, ctx: &mut Ctx) -> Result<()> {
        if let Ok(text) = ctx.paste()
            && !text.is_empty()
        {
            self.editor.paste(&text);
            return Ok(());
        }
        let image = arboard::Clipboard::new()
            .and_then(|mut c| c.get_image())
            .context("剪贴板中没有可用的文字或图片")?;
        let data = assets::from_rgba(image.width, image.height, &image.bytes)?;
        self.attach_data(ctx, data)
    }

    fn preview(&mut self, asset: &Value) -> Result<()> {
        ensure!(self.preview_bytes < PREVIEW_LIMIT, "预览已达内存上限");
        if let Some((w, h, rgba)) = assets::decode(asset)? {
            ensure!(
                rgba.len() <= PREVIEW_LIMIT - self.preview_bytes,
                "图片预览超过限额"
            );
            self.preview_bytes += rgba.len();
            self.editor.set_image(s(asset, "id"), w, h, rgba);
        }
        Ok(())
    }

    fn get_asset(&self, ctx: &mut Ctx, id: &str) -> Result<Value> {
        let req = self.auth(json!({"op":"get","id":id}));
        let asset = ctx.call(req)?;
        ensure!(
            s(&asset, "id") == id
                && asset["kind"] == "asset"
                && asset["deleted"] != true
                && asset["conflict"] != true
                && (self.locked() || asset["locked"] != true),
            "附件不可用，请检查同步和保护状态"
        );
        Ok(asset)
    }

    pub(super) fn load_previews(&mut self, ctx: &mut Ctx) {
        if !self.editor.text().contains("asset://") {
            return;
        }
        let ids = assets::references(self.editor.text());
        for (index, id) in ids.iter().enumerate() {
            if index >= PREVIEW_COUNT || self.preview_bytes >= PREVIEW_LIMIT {
                self.skipped_previews += ids.len() - index;
                break;
            }
            match self.get_asset(ctx, id) {
                Ok(asset) if self.preview(&asset).is_ok() => {}
                _ => self.skipped_previews += 1,
            }
        }
    }

    pub(super) fn list_assets(&mut self, ctx: &mut Ctx) -> Result<()> {
        for id in assets::references(self.editor.text()) {
            let name = match self.get_asset(ctx, &id) {
                Ok(asset) => assets::suggested_name(&asset),
                Err(_) => "暂不可用".to_owned(),
            };
            self.items.push(json!({"id":id,"name":name}));
        }
        Ok(())
    }

    pub(super) fn export_asset(&self, ctx: &mut Ctx, id: &str) -> Result<()> {
        ensure!(
            assets::references(self.editor.text())
                .iter()
                .any(|found| found == id),
            "当前笔记未引用此附件"
        );
        let initial = self.get_asset(ctx, id)?;
        let Some(path) = rfd::FileDialog::new()
            .set_title("另存为明文文件")
            .set_file_name(assets::suggested_name(&initial))
            .save_file()
        else {
            return Ok(());
        };
        let current = self.get_asset(ctx, id)?;
        ensure!(current["rev"] == initial["rev"], "附件已经更改，请重试另存");
        assets::save_as(&current, &path)?;
        ctx.toast("已另存明文附件");
        Ok(())
    }
}
