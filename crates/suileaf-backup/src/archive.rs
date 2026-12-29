//! SLBACK01。文件头后依次是带长度的库密钥封装、加密计数、加密修订。
//! 计数帧认证整个库头；每个记录绑定本次计数帧的摘要、序号和分块号。
//! 只有已认证的长度才能决定循环次数。读完声明记录后必须立即遇到 EOF。
use std::io::{Read, Write};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use suileaf_store::Vault;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"SLBACK01";
const MAX_HEADER: usize = 64 * 1024;
const MAX_REVISION: usize = 64 * 1024 * 1024;
const CHUNK: usize = 1024 * 1024;
const MAX_OVERHEAD: usize = 128;
const REV_LEN: usize = 36; // UUID 文本
const META_DOMAIN: &[u8] = b"suileaf/backup/v1/manifest/";
const DATA_DOMAIN: &[u8] = b"suileaf/backup/v1/frame/";

fn put_frame(writer: &mut impl Write, data: &[u8], limit: usize) -> Result<()> {
    ensure!(
        !data.is_empty() && data.len() <= limit,
        "备份帧长度超出限制"
    );
    writer.write_all(&u32::try_from(data.len())?.to_be_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

fn get_frame(reader: &mut impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut len = [0; 4];
    reader.read_exact(&mut len).context("备份长度字段不完整")?;
    let len = u32::from_be_bytes(len) as usize;
    ensure!(len > 0 && len <= limit, "备份帧长度无效");
    let mut data = vec![0; len];
    reader.read_exact(&mut data).context("备份内容不完整")?;
    Ok(data)
}

fn meta_aad(header: &[u8]) -> Vec<u8> {
    [META_DOMAIN, &Sha256::digest(header)[..]].concat()
}

struct Frames<'v> {
    vault: &'v Vault,
    // 每次加密计数时由存储层生成随机 nonce，防止跨备份拼接同一位置的密文。
    snapshot: [u8; 32],
    revision: u64,
}

impl Frames<'_> {
    fn aad(&self, part: u32) -> Vec<u8> {
        [
            DATA_DOMAIN,
            &self.snapshot,
            &self.revision.to_be_bytes(),
            &part.to_be_bytes(),
        ]
        .concat()
    }

    fn write(&self, out: &mut impl Write, part: u32, bytes: &[u8]) -> Result<()> {
        let cipher = self.vault.sync_seal(&self.aad(part), bytes)?;
        put_frame(out, &cipher, bytes.len() + MAX_OVERHEAD)
    }

    fn read(&self, input: &mut impl Read, part: u32, len: usize) -> Result<Zeroizing<Vec<u8>>> {
        let cipher = get_frame(input, len + MAX_OVERHEAD)?;
        let decoded = Zeroizing::new(
            self.vault
                .sync_open(&self.aad(part), &cipher)
                .context("备份记录校验失败")?,
        );
        ensure!(decoded.len() == len, "备份记录长度不匹配");
        Ok(decoded)
    }
}

pub(super) fn write(vault: &Vault, out: &mut impl Write) -> Result<usize> {
    let header = vault.header()?;
    let ids = vault.revisions()?;
    out.write_all(MAGIC)?;
    put_frame(out, &header, MAX_HEADER)?;
    let manifest = vault.sync_seal(&meta_aad(&header), &(ids.len() as u64).to_be_bytes())?;
    put_frame(out, &manifest, 8 + MAX_OVERHEAD)?;
    let snapshot = Sha256::digest(manifest).into();
    for (idx, rev) in ids.iter().enumerate() {
        let frames = Frames {
            vault,
            snapshot,
            revision: idx as u64,
        };
        let data = Zeroizing::new(vault.export_revision(rev)?);
        ensure!(
            rev.len() == REV_LEN && (1..=MAX_REVISION).contains(&data.len()),
            "修订格式不支持备份"
        );
        let meta = [rev.as_bytes(), &(data.len() as u32).to_be_bytes()].concat();
        frames.write(out, 0, &meta)?;
        for (n, bytes) in data.chunks(CHUNK).enumerate() {
            frames.write(out, 1 + n as u32, bytes)?;
        }
    }
    Ok(ids.len())
}

pub(super) fn read(
    input: &mut impl Read,
    start: impl FnOnce(&[u8]) -> Result<Vault>,
) -> Result<(String, u64)> {
    let mut magic = [0; 8];
    input.read_exact(&mut magic).context("备份文件头不完整")?;
    ensure!(&magic == MAGIC, "不支持该备份格式或版本");
    let header = get_frame(input, MAX_HEADER)?;
    let manifest = get_frame(input, 8 + MAX_OVERHEAD)?;
    let mut vault = start(&header)?;
    let count = vault
        .sync_open(&meta_aad(&header), &manifest)
        .context("备份头校验失败")?;
    let count = u64::from_be_bytes(count.as_slice().try_into().context("备份计数无效")?);
    let snapshot = Sha256::digest(manifest).into();
    let reader = vault.fork()?;
    let records = (0..count).map(|revision| {
        let frames = Frames {
            vault: &reader,
            snapshot,
            revision,
        };
        let meta = frames.read(input, 0, REV_LEN + 4)?;
        let (id, size) = meta.split_at(REV_LEN);
        let rev = std::str::from_utf8(id).context("备份修订号无效")?;
        let size = u32::from_be_bytes(size.try_into()?) as usize;
        ensure!((1..=MAX_REVISION).contains(&size), "备份修订长度超出限制");
        let mut data = Zeroizing::new(Vec::new());
        data.try_reserve_exact(size).context("恢复内存不足")?;
        for part in 0..size.div_ceil(CHUNK) {
            let block = frames.read(input, 1 + part as u32, (size - data.len()).min(CHUNK))?;
            data.extend_from_slice(&block);
        }
        Ok((rev.to_owned(), data))
    });
    // 在新库的一次写事务内流式重放。每条修订只保留到存储层读完为止。
    vault.apply_batch(records).context("无法还原备份修订")?;
    drop(reader);
    ensure!(input.read(&mut [0])? == 0, "备份尾部存在额外内容");
    ensure!(
        vault.revision_tail()?.0 as u64 == count,
        "还原的修订数量不匹配"
    );
    // 不复用来源设备的云端确认状态。换机后由同步协议按修订号去重。
    vault.queue_all()?;
    Ok((vault.vault_id().to_owned(), count))
}
