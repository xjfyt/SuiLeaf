//! 自动打开的本机材料由当前 Windows 登录用户的 DPAPI 保护。
//! 读写期间保留上级目录句柄，撤销时只删除已核对内容的同一文件句柄。
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path};
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo, GetFileInformationByHandle,
        MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileInformationByHandle,
    },
};
use zeroize::{Zeroize, Zeroizing};

use super::MAX;

const SEALED_MAX: usize = MAX + 4096;
const PURPOSE: &[u8] = b"suileaf/windows/local-access/1";

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    }
}

fn dpapi(bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let (input_limit, output_limit) = if protect {
        (MAX, SEALED_MAX)
    } else {
        (SEALED_MAX, MAX)
    };
    ensure!(
        (1..=input_limit).contains(&bytes.len()),
        "本机授权材料长度无效"
    );
    let src = blob(bytes);
    let purpose = blob(PURPOSE);
    let mut dst = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: 输入与用途是调用期间有效的只读字节。系统分配输出，不请求提示框或跨用户解密。
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &src,
                null(),
                &purpose,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                &purpose,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        }
    };
    ensure!(
        ok != 0 && !dst.pbData.is_null(),
        "本机授权材料无法在当前账户使用"
    );
    // SAFETY: 成功返回的非空系统缓冲按 cbData 访问。清空后用 LocalFree 释放且没有引用逸出。
    let result = unsafe {
        let raw = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
        let copy = (1..=output_limit)
            .contains(&raw.len())
            .then(|| Zeroizing::new(raw.to_vec()));
        raw.zeroize();
        LocalFree(dst.pbData.cast());
        copy
    };
    result.context("本机授权材料长度异常")
}

fn parent_guard(path: &Path) -> Result<File> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
        "本机授权路径无效"
    );
    let name = path.file_name().context("缺少本机授权文件名")?;
    ensure!(
        !name.encode_wide().any(|c| c == b':' as u16),
        "不支持备用数据流"
    );
    let dir = path.parent().context("本机授权路径缺少上级目录")?;
    let handle = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    let meta = handle.metadata()?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "本机授权目录无效"
    );
    Ok(handle)
}

type Snapshot = (File, Zeroizing<Vec<u8>>);

fn validated_file(path: &Path, remove: bool) -> Result<Option<Snapshot>> {
    let mut file = match File::options()
        .access_mode(if remove {
            GENERIC_READ | DELETE
        } else {
            GENERIC_READ
        })
        .share_mode(if remove { 0 } else { FILE_SHARE_READ })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: 句柄由上面的 File 持有，输出结构仅在调用成功后读取。
    let info = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) == 0 {
            return Err(io::Error::last_os_error()).context("无法核对本机授权材料");
        }
        info.assume_init()
    };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file()
            && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && info.nNumberOfLinks == 1
            && (1..=SEALED_MAX as u64).contains(&meta.len()),
        "本机授权文件无效"
    );
    let mut sealed = Vec::with_capacity(meta.len() as usize);
    Read::by_ref(&mut file)
        .take(SEALED_MAX as u64 + 1)
        .read_to_end(&mut sealed)?;
    ensure!(sealed.len() as u64 == meta.len(), "本机授权文件大小已变化");
    Ok(Some((file, dpapi(&sealed, false)?)))
}

pub(super) fn read(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>> {
    let _parent = parent_guard(path)?;
    Ok(validated_file(path, false)?.map(|(_, data)| data))
}

pub(super) fn publish(path: &Path, data: &[u8]) -> Result<()> {
    let _parent = parent_guard(path)?;
    let sealed = dpapi(data, true)?;
    let mut file = NamedTempFile::new_in(path.parent().context("缺少授权目录")?)?;
    file.write_all(&sealed)?;
    file.as_file().sync_all()?;
    let published = file.persist_noclobber(path).map_err(|e| e.error)?;
    published.sync_all()?;
    drop(published);
    let (_, opened) = validated_file(path, false)?.context("未找到新写入的本机授权文件")?;
    ensure!(opened.as_slice() == data, "本机授权文件已变化");
    Ok(())
}

pub(super) fn revoke(path: &Path, expected: &[u8]) -> Result<()> {
    let _parent = parent_guard(path)?;
    let (file, current) = validated_file(path, true)?.context("本机授权文件已移除")?;
    ensure!(current.as_slice() == expected, "本机授权文件已变化");
    let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    // SAFETY: 独占句柄具有 DELETE 权限，输入结构与 FileDispositionInfo 匹配。
    let result = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error()).context("无法撤销本机授权");
    }
    Ok(())
}

pub(super) fn move_empty(dir: &Path, target: &Path) -> Result<()> {
    let _source = parent_guard(dir)?;
    let _destination = parent_guard(target)?;
    let meta = dir.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "原库目录无效"
    );
    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!name.contains(&0), "库目录路径无效");
        name.push(0);
        Ok(name)
    }
    let from = wide(dir)?;
    let to = wide(target)?;
    // SAFETY: 两路径均为以 NUL 结尾的有效 UTF-16 缓冲区，不允许覆盖或跨卷复制。
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error()).context("无法保留原库，请检查目标目录");
    }
    Ok(())
}
