//! Only two closed sets of display preferences are readable before unlock.
//! The file sits beside the vault so choosing a theme never creates a vault
//! or blocks a later restore into a new, empty location.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

fn file(dir: &Path) -> Result<PathBuf> {
    let mut name = dir.file_name().context("笔记库路径不可用")?.to_os_string();
    name.push(".appearance.json");
    Ok(dir.with_file_name(name))
}

fn checked(value: &Value) -> Result<Value> {
    let mode = value["mode"].as_str().context("请选择外观模式")?;
    let accent = value["accent"].as_str().context("请选择强调色")?;
    ensure!(
        matches!(mode, "system" | "light" | "abyss"),
        "不支持的外观模式"
    );
    ensure!(
        matches!(accent, "blue" | "teal" | "violet" | "rose"),
        "不支持的强调色"
    );
    Ok(json!({"mode":mode,"accent":accent}))
}

fn load(path: &Path) -> Result<Value> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file() && meta.len() <= 256, "外观文件无效");
    checked(&serde_json::from_slice(&fs::read(path)?)?)
}

pub(super) fn read(dir: &Path) -> Value {
    file(dir)
        .and_then(|path| load(&path))
        .unwrap_or_else(|_| json!({"mode":"system","accent":"blue"}))
}

pub(super) fn save(dir: &Path, req: &Value) -> Result<Value> {
    let value = checked(req)?;
    let path = file(dir)?;
    let parent = path.parent().context("无法确定外观存放位置")?;
    fs::create_dir_all(parent).context("不能建立外观配置目录")?;
    let present = match path.symlink_metadata() {
        Ok(info) => {
            ensure!(info.is_file(), "不支持此外观文件类型");
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => anyhow::bail!("无法核对外观设置"),
    };
    let mut temp = NamedTempFile::new_in(parent).context("无法保存外观设置")?;
    temp.write_all(&serde_json::to_vec(&value)?)?;
    temp.as_file().sync_all()?;
    if present {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    }
    .map_err(|_| anyhow::anyhow!("外观设置未保存"))?;
    Ok(value)
}
