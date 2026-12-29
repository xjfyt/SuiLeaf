//! 所有操作锚定打开的父目录，避免检查与写入之间重新解析路径。
use super::*;
use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, RenameFlags, Stat, fstat, open, openat, renameat_with, statat,
    unlinkat,
};
use rustix::io::Errno;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};

const OPEN: OFlags = OFlags::CLOEXEC
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

fn location(path: &Path) -> Result<(File, &OsStr)> {
    let root = path.parent().context("missing local access directory")?;
    let root = if root.as_os_str().is_empty() {
        Path::new(".")
    } else {
        root
    };
    let parent = open(
        root,
        OPEN | OFlags::RDONLY | OFlags::DIRECTORY,
        Mode::empty(),
    )?;
    Ok((
        parent.into(),
        path.file_name().context("invalid local access path")?,
    ))
}

fn private(stat: &Stat) -> Result<()> {
    // SAFETY: geteuid 无参数，不保留指针，也不改变进程凭据。
    let owner = unsafe { libc::geteuid() };
    ensure!(
        FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile
            && stat.st_uid == owner
            && stat.st_nlink == 1
            && matches!(stat.st_mode & 0o7777, 0o400 | 0o600),
        "local access file is not private"
    );
    Ok(())
}

fn same(a: &Stat, b: &Stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}

fn matches_file(parent: &File, name: &OsStr, file: &File) -> Result<()> {
    let entry = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    private(&entry)?;
    ensure!(same(&entry, &fstat(file)?), "local access file changed");
    Ok(())
}

type Snapshot = (File, Zeroizing<Vec<u8>>);

fn load(parent: &File, name: &OsStr) -> Result<Option<Snapshot>> {
    let entry = match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(Errno::NOENT) => return Ok(None),
        other => other?,
    };
    private(&entry)?;
    let mut file = File::from(openat(
        parent,
        name,
        OPEN | OFlags::RDONLY | OFlags::NOCTTY,
        Mode::empty(),
    )?);
    let info = fstat(&file)?;
    private(&info)?;
    ensure!(same(&entry, &info), "local access file changed");
    let len = usize::try_from(info.st_size)?;
    ensure!((1..=MAX).contains(&len), "invalid local access size");
    let mut bytes = Zeroizing::new(vec![0; len]);
    file.read_exact(&mut bytes)?;
    ensure!(
        file.metadata()?.len() == len as u64,
        "local access size changed"
    );
    matches_file(parent, name, &file)?;
    Ok(Some((file, bytes)))
}

pub(super) fn read(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let (parent, name) = location(path)?;
    Ok(load(&parent, name)?.map(|(_, bytes)| bytes))
}

fn temporary_name() -> OsString {
    format!(".local-access-{}", uuid::Uuid::new_v4()).into()
}

pub(super) fn publish(path: &Path, data: &[u8]) -> Result<()> {
    let (parent, name) = location(path)?;
    let temp = temporary_name();
    let mut file = File::from(openat(
        &parent,
        &temp,
        OPEN | OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
        Mode::RUSR | Mode::WUSR,
    )?);
    let result = (|| -> Result<()> {
        private(&fstat(&file)?)?;
        file.write_all(data)?;
        file.sync_all()?;
        matches_file(&parent, &temp, &file)?;
        renameat_with(&parent, &temp, &parent, name, RenameFlags::NOREPLACE)?;
        Ok(())
    })();
    if let Err(error) = result {
        if matches_file(&parent, &temp, &file).is_ok() {
            unlinkat(&parent, &temp, AtFlags::empty())?;
        }
        return Err(error);
    }
    matches_file(&parent, name, &file)?;
    parent
        .sync_all()
        .context("cannot sync published local access file")
}

pub(super) fn revoke(path: &Path, expected: &[u8]) -> Result<()> {
    let (parent, name) = location(path)?;
    let (original, bytes) = load(&parent, name)?.context("missing local access file")?;
    ensure!(bytes.as_slice() == expected, "local access file changed");
    // 先移到同一目录的随机空位。若并发替换了目标，绝不能按旧路径删除新文件。
    let temp = temporary_name();
    renameat_with(&parent, name, &parent, &temp, RenameFlags::NOREPLACE)?;
    let remove = (|| -> Result<()> {
        matches_file(&parent, &temp, &original)?;
        let (_, current) = load(&parent, &temp)?.context("missing local access file")?;
        ensure!(current.as_slice() == expected, "local access file changed");
        matches_file(&parent, &temp, &original)?;
        unlinkat(&parent, &temp, AtFlags::empty())?;
        Ok(())
    })();
    if let Err(error) = remove {
        renameat_with(&parent, &temp, &parent, name, RenameFlags::NOREPLACE)
            .context("local access changed, original retained separately")?;
        return Err(error);
    }
    parent
        .sync_all()
        .context("cannot sync local access revocation")
}

pub(super) fn move_empty(dir: &Path, target: &Path) -> Result<()> {
    let (from, name) = location(dir)?;
    let (to, dest) = location(target)?;
    let original = openat(
        &from,
        name,
        OPEN | OFlags::DIRECTORY | OFlags::RDONLY,
        Mode::empty(),
    )?;
    renameat_with(&from, name, &to, dest, RenameFlags::NOREPLACE)?;
    ensure!(
        same(
            &fstat(&original)?,
            &statat(&to, dest, AtFlags::SYMLINK_NOFOLLOW)?
        ),
        "vault changed during move"
    );
    to.sync_all()?;
    from.sync_all()?;
    Ok(())
}
