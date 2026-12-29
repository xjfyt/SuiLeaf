//! 桌面端附件边界。路径只能由本次文件选择或拖放操作提供。
//! 正文只产生库内对象 ID。即使附件声明了 MIME，也按实际字节决定能否预览。

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Cursor, ErrorKind, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
};
use pulldown_cmark::{Event, Parser, Tag};
use serde_json::{Value, json};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_RGBA: usize = 64 * 1024 * 1024;
const MAX_SIDE: u32 = 16_384;

fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// 只收集 Markdown 实际链接和图片中的本地对象，忽略代码示例与外链。
pub(super) fn references(body: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for event in Parser::new_ext(body, plinth_markdown::options()) {
        if let Event::Start(Tag::Image { dest_url, .. } | Tag::Link { dest_url, .. }) = event
            && let Some(id) = dest_url.strip_prefix("asset://")
            && valid_id(id)
            && seen.insert(id.to_owned())
        {
            ids.push(id.to_owned());
        }
    }
    ids
}

fn safe_name(input: &str) -> String {
    let name: String = input
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
        })
        .map(|c| if "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let mut name = name.trim_matches(['.', ' ']);
    name = &name[..name.floor_char_boundary(240)];
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return "附件".to_owned();
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(*prefix)
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
    }) {
        return format!("_{name}");
    }
    name.to_owned()
}

/// 仅作另存对话框文件名建议，不能作为目标路径自动写入。
pub(super) fn suggested_name(asset: &Value) -> String {
    safe_name(asset["name"].as_str().unwrap_or_default())
}

fn check_kind(asset: &Value) -> Result<()> {
    ensure!(
        asset.get("kind").is_none_or(|k| k == "asset") && asset["deleted"] != true,
        "此附件已删除或类型不正确"
    );
    Ok(())
}

/// 对保存后的对象构造可粘贴的 Markdown，文件名不能引入新链接。
pub(super) fn markdown(asset: &Value) -> Result<String> {
    check_kind(asset)?;
    let id = asset["id"]
        .as_str()
        .filter(|id| valid_id(id))
        .context("附件标识无效")?;
    let mut label = String::new();
    for c in suggested_name(asset).chars() {
        if c.is_ascii_punctuation() && !matches!(c, '.' | '-') {
            label.push('\\');
        }
        label.push(c);
    }
    let prefix = match asset["mime"].as_str() {
        Some("image/png" | "image/jpeg" | "image/webp" | "image/gif") => "!",
        _ => "",
    };
    Ok(format!("{prefix}[{label}](asset://{id})"))
}

fn image_format(data: &[u8]) -> Option<ImageFormat> {
    image::guess_format(data).ok().filter(|fmt| {
        matches!(
            fmt,
            ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
        )
    })
}

fn payload(name: &str, data: &[u8]) -> Result<Value> {
    ensure!(data.len() <= MAX_BYTES, "单个附件不能超过 16 MiB");
    let mime = image_format(data)
        .map(|fmt| fmt.to_mime_type())
        .unwrap_or("application/octet-stream");
    let mut object = json!({"name": safe_name(name), "mime": mime});
    object["base64"] = Value::String(STANDARD.encode(data));
    Ok(object)
}

fn bytes(asset: &Value) -> Result<Zeroizing<Vec<u8>>> {
    check_kind(asset)?;
    let encoded = asset["base64"]
        .as_str()
        .context("缺少附件内容，请先解锁或完成同步")?;
    ensure!(
        encoded.len() <= MAX_BYTES.div_ceil(3) * 4,
        "附件超过 16 MiB"
    );
    let raw = Zeroizing::new(
        STANDARD
            .decode(encoded)
            .map_err(|_| anyhow!("附件内容不完整"))?,
    );
    ensure!(raw.len() <= MAX_BYTES, "附件超过 16 MiB");
    Ok(raw)
}

fn check_path(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.file_name().is_some(),
        "请在本机重新选择文件"
    );
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        ensure!(
            matches!(
                path.components().next(),
                Some(Component::Prefix(prefix))
                    if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            ) && path.components().all(|part| match part {
                Component::Normal(s) => !s.to_string_lossy().contains(':'),
                _ => true,
            }),
            "请使用本机磁盘上的普通文件"
        );
    }
    Ok(())
}

/// 限制普通文件与实际读取量，并在读取前后检查当前文件的一致性。
pub(super) fn from_path(path: &Path) -> Result<Value> {
    check_path(path)?;
    let before = fs::symlink_metadata(path).context("无法读取文件信息")?;
    ensure!(before.is_file(), "仅可添加普通文件，请勿选择目录或符号链接");
    ensure!(before.len() <= MAX_BYTES as u64, "单个附件不能超过 16 MiB");
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT
        options.custom_flags(0x0020_0000);
    }
    let mut file = options.open(path).context("无法打开附件")?;
    let opened = file.metadata().context("无法检查附件")?;
    ensure!(opened.is_file(), "仅可添加普通文件");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(opened.file_attributes() & 0x400 == 0, "不支持重解析点");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            opened.dev() == before.dev() && opened.ino() == before.ino(),
            "文件已被替换，请重新选择"
        );
    }
    let mut data = Zeroizing::new(Vec::with_capacity(before.len() as usize));
    Read::by_ref(&mut file)
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut data)
        .context("附件读取失败")?;
    let after = file.metadata().context("无法复核附件")?;
    ensure!(
        before.len() == data.len() as u64
            && after.len() == before.len()
            && before.modified().ok() == after.modified().ok(),
        "文件在读取期间发生变化，请重新选择"
    );
    let name = path.file_name().context("文件名无效")?.to_string_lossy();
    payload(&name, &data)
}

fn rgba_len(width: usize, height: usize) -> Result<usize> {
    ensure!(
        (1..=MAX_SIDE as usize).contains(&width)
            && (1..=MAX_SIDE as usize).contains(&height)
            && width * height <= MAX_RGBA / 4,
        "图片尺寸超过预览限制"
    );
    Ok(width * height * 4)
}

/// 将系统剪贴板提供的已解码 RGBA8 像素转换为可直接保存的 PNG 附件。
pub(super) fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Value> {
    ensure!(
        rgba_len(width, height)? == rgba.len(),
        "剪贴板图片数据与尺寸不符"
    );
    let mut png = Zeroizing::new(Vec::new());
    image::codecs::png::PngEncoder::new(&mut *png)
        .write_image(rgba, width as u32, height as u32, ExtendedColorType::Rgba8)
        .context("剪贴板图片编码失败")?;
    payload("粘贴的图片.png", &png)
}

/// 返回带方向校正的 RGBA8 像素，普通文件返回 None。损坏或超限的图片仍可另存原件。
pub(super) fn decode(asset: &Value) -> Result<Option<(u32, u32, Vec<u8>)>> {
    let data = bytes(asset)?;
    let Some(format) = image_format(&data) else {
        return Ok(None);
    };
    let mut reader = ImageReader::with_format(Cursor::new(data.as_slice()), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_RGBA as u64);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法识别图片内容")?;
    let (w, h) = decoder.dimensions();
    rgba_len(w as usize, h as usize)?;
    ensure!(decoder.total_bytes() <= MAX_RGBA as u64, "图片超过解码限制");
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).context("图片解码失败")?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(Some((
        image.width(),
        image.height(),
        image.into_rgba8().into_raw(),
    )))
}

/// 只能另存到用户选择的新路径。直到完整字节已写入并同步后才发布，发布时原子拒绝同名目标。
pub(super) fn save_as(asset: &Value, path: &Path) -> Result<()> {
    check_path(path)?;
    let data = bytes(asset)?;
    let parent = path.parent().context("请重新选择保存位置")?;
    let mut pending = NamedTempFile::new_in(parent).context("无法在所选目录创建临时文件")?;
    pending.write_all(&data).context("写入附件失败")?;
    pending.as_file().sync_all().context("保存附件失败")?;
    if let Err(error) = pending.persist_noclobber(path) {
        if error.error.kind() == ErrorKind::AlreadyExists {
            bail!("文件已存在，请选择新文件名");
        }
        bail!("无法完成附件另存，请检查目标目录和文件名");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_collect_actual_local_markdown_targets() {
        let body = r#"[正文](asset://file_01)
![图](asset://day-2)
[同一个](asset://file_01)
[另一个][ref]

[ref]: asset://third

[过界](asset://../secret)
[路径](asset://a/b)
[远程](https://example.invalid/asset://skip)
![查询](asset://id?foo=23)
`[代码](asset://literal)`
~~~
![示例](asset://example)
~~~"#;
        assert_eq!(references(body), ["file_01", "day-2", "third"]);
    }

    #[test]
    fn untrusted_names_cannot_inject_destinations_or_escape_a_directory() -> Result<()> {
        let mut asset = json!({"id":"a-b_2", "name":"../[x](broken)\n[!].doc"});
        let link = markdown(&asset)?;
        assert_eq!(references(&link), ["a-b_2"]);
        assert!(!link.contains('\n'));
        asset["id"] = json!("a)[click](file:///secret");
        assert!(markdown(&asset).is_err());
        assert_eq!(safe_name("../folder/..\\AUX.txt"), "_AUX.txt");
        assert_eq!(safe_name(".."), "附件");
        assert_eq!(safe_name("ab\u{202e}cd.txt"), "abcd.txt");
        assert!(safe_name(&"我".repeat(200)).len() <= 240);
        Ok(())
    }

    #[test]
    fn paste_rgba_and_preview_without_trusting_extensions() -> Result<()> {
        let rgba = [255, 127, 0, 255, 1, 2, 3, 0];
        let mut data = from_rgba(2, 1, &rgba)?;
        data["id"] = json!("image01");
        assert!(markdown(&data)?.starts_with("!["));
        assert_eq!(decode(&data)?, Some((2, 1, rgba.to_vec())));
        assert!(from_rgba(2, 1, &rgba[1..]).is_err());
        assert!(from_rgba(usize::MAX, 1, &[]).is_err());
        assert!(from_rgba(0, 0, &[]).is_err());
        assert!(decode(&payload("unsafe.png", b"plain")?)?.is_none());
        assert!(decode(&json!({"base64":"%%%"})).is_err());
        assert!(decode(&json!({"base64":"", "kind":"note"})).is_err());
        Ok(())
    }

    #[test]
    fn save_publishes_only_complete_new_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("测试.bin");
        let target = temp.path().join("export.bin");
        let original = b"\xff\0 synthetic asset";
        fs::write(&source, original)?;
        let attachment = from_path(&source)?;
        assert_eq!(suggested_name(&attachment), "测试.bin");
        save_as(&attachment, &target)?;
        assert_eq!(fs::read(&target)?, original);
        fs::write(&target, b"new destination")?;
        assert!(save_as(&attachment, &target).is_err());
        assert_eq!(fs::read(target)?, b"new destination");
        assert_eq!(fs::read(source)?, original);
        let missing = temp.path().join("bad.bin");
        assert!(save_as(&json!({"base64":"%%%%"}), &missing).is_err());
        assert!(!missing.exists());
        assert_eq!(temp.path().read_dir()?.count(), 2);
        Ok(())
    }

    #[test]
    fn oversize_file_is_rejected_before_reading() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("large.bin");
        fs::File::create(&path)?.set_len(MAX_BYTES as u64 + 1)?;
        assert!(from_path(&path).is_err());
        assert!(from_path(temp.path()).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_neither_a_source_nor_a_destination() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        let link = temp.path().join("link");
        fs::write(&source, b"keep")?;
        std::os::unix::fs::symlink(&source, &link)?;
        assert!(from_path(&link).is_err());
        assert!(save_as(&payload("item", b"new")?, &link).is_err());
        assert_eq!(fs::read(source)?, b"keep");
        Ok(())
    }
}
