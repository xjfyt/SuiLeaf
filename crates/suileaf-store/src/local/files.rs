//! 本机自动打开凭据只写入调用者选定的私有目录。调用者持有该库的写租约。
//! 使用路径最后一段派生名称，支持建库前的占位路径。文件内容不进入错误信息。
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    path::{Component, Path, PathBuf},
};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

const MAX: usize = 1024;

fn path(dir: &Path) -> Result<PathBuf> {
    ensure!(
        !dir.components().any(|c| c == Component::ParentDir),
        "invalid local access directory"
    );
    let mut name = OsString::from(".");
    name.push(dir.file_name().context("missing local access scope")?);
    name.push(".local-access");
    Ok(dir.with_file_name(name))
}

fn check_size(data: &[u8]) -> Result<()> {
    ensure!((1..=MAX).contains(&data.len()), "invalid local access size");
    Ok(())
}

pub(super) fn read(dir: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    platform::read(&path(dir)?)
}

pub(super) fn publish(dir: &Path, data: &[u8]) -> Result<()> {
    check_size(data)?;
    platform::publish(&path(dir)?, data)
}

pub(super) fn revoke(dir: &Path, expected: &[u8]) -> Result<()> {
    check_size(expected)?;
    platform::revoke(&path(dir)?, expected)
}

/// 调用者确认库为空后，连同锁、日志和其他元数据一并保留。绝不覆盖后来出现的目标。
pub(super) fn move_empty(dir: &Path, target: &Path) -> Result<()> {
    for item in [dir, target] {
        ensure!(
            item.file_name().is_some() && !item.components().any(|c| c == Component::ParentDir),
            "invalid local access directory"
        );
    }
    platform::move_empty(dir, target)
}
