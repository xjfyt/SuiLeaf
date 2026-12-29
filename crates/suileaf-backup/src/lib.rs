//! 岁笺离线备份、独立库恢复与显式明文导出。
//! 目标必须位于已获授权、已经存在的目录中，且尚未被任何文件或目录占用。
//! 任何操作均保留来源。错误若提示目标已生成，先核对，再以新名称重试。
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use suileaf_store::Vault;

mod archive;
mod export;
mod target;

use target::{Target, open_archive};

// 用户可选任意已授权目录。新文件也不能占据数据库尚未生成的日志或边车文件名。
fn output_target(vault: &Vault, path: &Path) -> Result<Target> {
    let target = Target::new(path)?;
    if target.final_path().parent() == Some(vault.directory())
        && let Some(name) = path.file_name().and_then(|n| n.to_str())
    {
        ensure!(
            !name.to_ascii_lowercase().starts_with("vault.sqlite3"),
            "目标名称会占用数据库文件"
        );
    }
    Ok(target)
}

/// 将所有修订（含空笔记本、独立锁、冲突、回收站和附件）按一致快照写入新文件。
/// 返回写入的修订数和总字节数。不读取本机凭据或上传数据。
pub fn backup(vault: &mut Vault, path: &Path) -> Result<Value> {
    let target = output_target(vault, path)?;
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = BufWriter::new(options.open(target.staged()).context("无法建立临时备份")?);
    vault.snapshot(move |v| {
        let revisions = archive::write(v, &mut output).context("无法写入加密备份")?;
        output.flush()?;
        output.get_ref().sync_all().context("备份尚未完整落盘")?;
        let bytes = output.get_ref().metadata()?.len();
        drop(output);
        target.publish()?;
        Ok(json!({"revisions": revisions, "bytes": bytes}))
    })
}

/// 用备份时的库密码还原到新目录并重新打开。任何帧损坏、中断、密码
/// 错误或目标已存在均不会改动旧库。单篇密码仍须单独输入。
pub fn restore(path: &Path, dir: &Path, password: &str) -> Result<Vault> {
    recover(path, dir, password, |stage, header| {
        Vault::bootstrap(stage, password, header)
    })
}

/// 用与备份对应的离线恢复码恢复，并为新库设置密码。保留单篇保护。
pub fn restore_with_recovery(
    path: &Path,
    dir: &Path,
    code: &str,
    new_password: &str,
) -> Result<Vault> {
    recover(path, dir, new_password, |stage, header| {
        Vault::bootstrap_recovery(stage, code, new_password, header)
    })
}

fn recover(
    path: &Path,
    dir: &Path,
    password: &str,
    start: impl FnOnce(&Path, &[u8]) -> Result<Vault>,
) -> Result<Vault> {
    let mut input = BufReader::new(open_archive(path)?);
    let target = Target::new(dir)?;
    target.make_dir()?;
    let (identity, count) = archive::read(&mut input, |header| start(&target.staged(), header))?;
    #[cfg(unix)]
    File::open(target.staged())?.sync_all()?;
    target.publish()?;
    let restored = Vault::open(target.final_path(), password)
        .context("新库已生成，但重新打开失败，请保留备份并核对新库")?;
    ensure!(
        restored.vault_id() == identity && restored.pending_count()? as u64 == count,
        "新库已生成，但身份或修订数与备份不符，请保留备份并核对新库"
    );
    Ok(restored)
}

/// 仅在用户明确选择明文导出后调用。新目录包括可见笔记本、笔记、附件、
/// 表格及清单。返回计数与 incomplete，跳过项须在宿主中告知。
pub fn export(vault: &mut Vault, dir: &Path) -> Result<Value> {
    let target = output_target(vault, dir)?;
    target.make_dir()?;
    vault.snapshot(|v| {
        let report = export::write_export(v, &target.staged())?;
        #[cfg(unix)]
        File::open(target.staged())?.sync_all()?;
        // 在快照保护下完成发布，避免另一连接在权限核对后、导出可见前加锁。
        target.publish()?;
        Ok(report)
    })
}

#[cfg(test)]
mod tests;
