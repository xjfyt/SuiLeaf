//! 写在目标同一文件系统中的私有临时目录，最后用原子排他重命名发布。
//! 路径均由已授权的宿主选择。拒绝晚到的重名目标，文件系统无法保证时返回错误。
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tempfile::TempDir;

pub(super) struct Target {
    stage: TempDir,
    path: PathBuf,
    #[cfg(unix)]
    parent: File,
    #[cfg(unix)]
    staging_dir: File,
}

const PAYLOAD: &str = "content";

impl Target {
    pub(super) fn new(path: &Path) -> Result<Self> {
        ensure!(
            !path.components().any(|c| c == Component::ParentDir),
            "目标路径不能含上级目录"
        );
        let name = path.file_name().context("需要指定新的目标名称")?;
        let parent = path.parent().context("请选择目标的上级目录")?;
        let root = fs::canonicalize(if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        })
        .context("目标的上级目录不存在或不可读")?;
        let path = root.join(name);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(_) => bail!("无法确认目标是否存在"),
            Ok(_) => bail!("目标已存在，请选择新的名称"),
        }
        #[cfg(unix)]
        let parent = File::open(&root).context("无法打开目标目录")?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".suileaf-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let stage = builder
            .tempdir_in(&root)
            .map_err(|_| anyhow::anyhow!("无法创建临时目录"))?;
        #[cfg(unix)]
        let staging_dir = File::open(stage.path()).context("无法打开临时目录")?;
        Ok(Self {
            stage,
            path,
            #[cfg(unix)]
            parent,
            #[cfg(unix)]
            staging_dir,
        })
    }

    pub(super) fn final_path(&self) -> &Path {
        &self.path
    }

    pub(super) fn staged(&self) -> PathBuf {
        self.stage.path().join(PAYLOAD)
    }

    pub(super) fn make_dir(&self) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(self.staged())
            .context("无法建立临时数据目录")
    }

    #[cfg(unix)]
    pub(super) fn publish(&self) -> Result<()> {
        use rustix::fs::{RenameFlags, renameat_with};
        use std::os::unix::fs::MetadataExt;
        let path = self.path.parent().context("目标目录无效")?;
        let before = self.parent.metadata()?;
        let now = fs::symlink_metadata(path)?;
        ensure!(
            (before.dev(), before.ino()) == (now.dev(), now.ino()),
            "目标目录已改变"
        );
        // 两侧都使用创建临时目录时保存的目录句柄，以免路径被换成符号链接。
        renameat_with(
            &self.staging_dir,
            PAYLOAD,
            &self.parent,
            self.path.file_name().context("目标无效")?,
            RenameFlags::NOREPLACE,
        )
        .context("无法排他写入目标，可能已存在同名项目或磁盘不支持安全发布")?;
        self.parent
            .sync_all()
            .context("已生成目标，但目录同步失败，请先核对再重试")
    }

    #[cfg(windows)]
    pub(super) fn publish(&self) -> Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        fn wide(path: &Path) -> Result<Vec<u16>> {
            let mut result: Vec<_> = path.as_os_str().encode_wide().collect();
            ensure!(!result.contains(&0), "目标路径含无效字符");
            result.push(0);
            Ok(result)
        }
        let src = wide(&self.staged())?;
        let dst = wide(&self.path)?;
        // SAFETY: 两个缓冲区均为有效且以 NUL 结尾的 UTF-16 路径，生命周期覆盖调用。
        // 保持同卷移动且不设置 MOVEFILE_REPLACE_EXISTING。
        let moved = unsafe { MoveFileExW(src.as_ptr(), dst.as_ptr(), MOVEFILE_WRITE_THROUGH) };
        if moved == 0 {
            return Err(std::io::Error::last_os_error()).context("无法排他写入目标");
        }
        Ok(())
    }
}

pub(super) fn open_archive(path: &Path) -> Result<File> {
    ensure!(
        fs::symlink_metadata(path)
            .context("无法检查备份文件")?
            .is_file(),
        "备份必须是普通文件"
    );
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags, open};
        File::from(
            open(
                path,
                OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
                Mode::empty(),
            )
            .context("无法读取备份文件")?,
        )
    };
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?
    };
    ensure!(file.metadata()?.is_file(), "请选择普通备份文件");
    Ok(file)
}
