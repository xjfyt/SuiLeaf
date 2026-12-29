//! Read-only access below the directory selected by the user. Never open a path supplied by a link.
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    Regular,
    Unsafe,
}

pub(super) struct Entry {
    pub name: String,
    pub kind: Kind,
}

pub(super) struct Source {
    #[cfg(unix)]
    fd: File,
    #[cfg(windows)]
    base: std::path::PathBuf,
    #[cfg(windows)]
    _guard: File,
}

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid path or file")
}

fn valid(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.contains(char::is_control)
}

impl Source {
    pub fn read(&self, path: &str, limit: u64) -> Result<Vec<u8>, &'static str> {
        let mut file = self.open_file(path).map_err(|_| "unreadableFile")?;
        let meta = file.metadata().map_err(|_| "unreadableFile")?;
        if !meta.is_file() {
            return Err("notRegularFile");
        }
        if meta.len() > limit {
            return Err("fileTooLarge");
        }
        let mut data = Vec::with_capacity(meta.len() as usize);
        (&mut file)
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|_| "unreadableFile")?;
        let after = file.metadata().map_err(|_| "unreadableFile")?;
        if data.len() as u64 != meta.len()
            || after.len() != meta.len()
            || after.modified().ok() != meta.modified().ok()
        {
            return Err("changedFile");
        }
        Ok(data)
    }

    pub fn list(&self, rel: &str) -> io::Result<Vec<Entry>> {
        let mut entries = self.entries(rel)?;
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }
}

fn split(path: &str) -> io::Result<(&str, &str)> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    if !valid(name) || path.starts_with('/') {
        return Err(bad());
    }
    Ok((parent, name))
}

#[cfg(unix)]
mod unix {
    use super::*;
    use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};

    fn flags() -> OFlags {
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK
    }

    impl Source {
        pub fn new(path: &Path) -> io::Result<Self> {
            let fd = fs::open(path, flags() | OFlags::DIRECTORY, Mode::empty())?.into();
            Ok(Self { fd })
        }

        fn dir(&self, rel: &str) -> io::Result<File> {
            let mut current = self.fd.try_clone()?;
            if !rel.is_empty() {
                for part in rel.split('/') {
                    if !valid(part) {
                        return Err(bad());
                    }
                    current =
                        fs::openat(&current, part, flags() | OFlags::DIRECTORY, Mode::empty())?
                            .into();
                }
            }
            Ok(current)
        }

        pub(super) fn open_file(&self, path: &str) -> io::Result<File> {
            let (parent, name) = split(path)?;
            let folder = self.dir(parent)?;
            Ok(fs::openat(&folder, name, flags(), Mode::empty())?.into())
        }

        pub(super) fn entries(&self, rel: &str) -> io::Result<Vec<Entry>> {
            let folder = self.dir(rel)?;
            let mut out = vec![];
            for entry in Dir::read_from(&folder)? {
                let entry = entry?;
                let raw = entry.file_name();
                if matches!(raw.to_bytes(), b"." | b"..") {
                    continue;
                }
                let kind = match fs::statat(&folder, raw, AtFlags::SYMLINK_NOFOLLOW)
                    .map(|s| FileType::from_raw_mode(s.st_mode))
                {
                    Ok(FileType::Directory) => Kind::Folder,
                    Ok(FileType::RegularFile) => Kind::Regular,
                    _ => Kind::Unsafe,
                };
                out.push(Entry {
                    name: raw.to_string_lossy().into_owned(),
                    kind: if raw.to_str().is_ok_and(valid) {
                        kind
                    } else {
                        Kind::Unsafe
                    },
                });
            }
            Ok(out)
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::PathBuf;

    fn kind(meta: &fs::Metadata) -> Kind {
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            Kind::Unsafe
        } else if meta.is_dir() {
            Kind::Folder
        } else if meta.is_file() {
            Kind::Regular
        } else {
            Kind::Unsafe
        }
    }

    // Keep ancestor handles open without FILE_SHARE_DELETE during traversal.
    fn open(path: &Path, expected: Kind) -> io::Result<File> {
        const BACKUP_SEMANTICS: u32 = 0x02000000;
        const OPEN_REPARSE_POINT: u32 = 0x00200000;
        let file = File::options()
            .read(true)
            .share_mode(1)
            .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
            .open(path)?;
        if kind(&file.metadata()?) != expected {
            return Err(bad());
        }
        Ok(file)
    }

    impl Source {
        pub fn new(path: &Path) -> io::Result<Self> {
            let base = std::path::absolute(path)?;
            let _guard = open(&base, Kind::Folder)?;
            Ok(Self { base, _guard })
        }

        fn dir(&self, rel: &str) -> io::Result<(PathBuf, Vec<File>)> {
            let mut path = self.base.clone();
            let mut guards = vec![];
            if !rel.is_empty() {
                for part in rel.split('/') {
                    if !valid(part) {
                        return Err(bad());
                    }
                    path.push(part);
                    guards.push(open(&path, Kind::Folder)?);
                }
            }
            Ok((path, guards))
        }

        pub(super) fn open_file(&self, path: &str) -> io::Result<File> {
            let (parent, name) = split(path)?;
            let (dir, _guards) = self.dir(parent)?;
            open(&dir.join(name), Kind::Regular)
        }

        pub(super) fn entries(&self, rel: &str) -> io::Result<Vec<Entry>> {
            let (dir, _guards) = self.dir(rel)?;
            let mut out = vec![];
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let raw = entry.file_name();
                let entry_kind = if raw.to_str().is_some_and(valid) {
                    entry
                        .metadata()
                        .map(|meta| kind(&meta))
                        .unwrap_or(Kind::Unsafe)
                } else {
                    Kind::Unsafe
                };
                out.push(Entry {
                    name: raw.to_string_lossy().into_owned(),
                    kind: entry_kind,
                });
            }
            Ok(out)
        }
    }
}
