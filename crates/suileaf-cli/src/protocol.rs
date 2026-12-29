//! Strict transport. Authorization choices belong to the invoking process,
//! never to the JSON payload or to a note selected by that payload.
use serde::Deserialize;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read};
use std::path::PathBuf;
use zeroize::Zeroizing;

use crate::{Error, Result, VERSION, import::Format, organize::Change};

pub(super) const HELP: &str = r#"suileaf-cli --vault <绝对目录> [--local | --password-stdin] [--content | --apply]

每次进程从标准输入读取一个 JSON 对象并输出一条 JSON 回执。请先关闭占用该库的应用。
  {"version":1,"op":"status"}  只读所选已有库的标识和准入提示，不解锁
其他请求必须含 version、op、vaultId，并通过 --local 使用已有本机授权，
或由受信程序通过 --password-stdin 在 JSON 前独立一行提供库密码（禁用交互终端）。
  list                 可选 offset 和 limit（默认 25，最多 100）
  search               query，可选 offset 和 limit
  read                 id、rev，必须加 --content
  importPreview        format（markdown 或 siyuan）、path（绝对目录）
  organizePreview      changes（含 id、rev 和待改 title、path 或 tags）
  importApply / organizeApply  原预览参数、fingerprint 和命令行 --apply

写入前由用户核对预览。没有默认库，不建库，不同步，不提供独立锁解锁。
详情见 docs/10-developer-api/03-cli.md。"#;

#[derive(PartialEq)]
pub(super) enum Access {
    None,
    Local,
    Password,
}

pub(super) struct Options {
    pub(super) vault: PathBuf,
    pub(super) access: Access,
    content: bool,
    apply: bool,
}

impl Options {
    pub(super) fn parse(args: Vec<OsString>) -> Result<Self> {
        let mut args = args.into_iter();
        let mut vault = None;
        let mut access = Access::None;
        let (mut content, mut apply) = (false, false);
        let usage = || Error::new("usage", "请核对参数和显式库目录，详见 --help");
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--vault") if vault.is_none() => {
                    vault = Some(PathBuf::from(args.next().ok_or_else(usage)?))
                }
                Some("--local") if access == Access::None => access = Access::Local,
                Some("--password-stdin") if access == Access::None => access = Access::Password,
                Some("--content") if !content && !apply => content = true,
                Some("--apply") if !apply && !content => apply = true,
                _ => return Err(usage()),
            }
        }
        Ok(Self {
            vault: vault.ok_or_else(usage)?,
            access,
            content,
            apply,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Request {
    version: u8,
    #[serde(default)]
    pub(super) vault_id: String,
    #[serde(flatten)]
    pub(super) action: Action,
}

fn default_limit() -> usize {
    25
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Action {
    Status {},
    List {
        #[serde(default)]
        offset: usize,
        #[serde(default = "default_limit")]
        limit: usize,
    },
    Search {
        query: String,
        #[serde(default)]
        offset: usize,
        #[serde(default = "default_limit")]
        limit: usize,
    },
    Read {
        id: String,
        rev: String,
    },
    ImportPreview {
        format: Format,
        path: PathBuf,
    },
    ImportApply {
        format: Format,
        path: PathBuf,
        fingerprint: String,
    },
    OrganizePreview {
        changes: Vec<Change>,
    },
    OrganizeApply {
        changes: Vec<Change>,
        fingerprint: String,
    },
}

pub(super) fn invalid() -> Error {
    Error::new("invalidRequest", "请检查协议版本、操作名和请求字段")
}

impl Request {
    fn check(&self, options: &Options) -> Result<()> {
        if self.version != VERSION {
            return Err(invalid());
        }
        let status = matches!(self.action, Action::Status {});
        if status != self.vault_id.is_empty() || status != (options.access == Access::None) {
            return Err(Error::new(
                "accessRequired",
                "仅 status 可省略库标识和授权，其他请求请同时指定两者",
            ));
        }
        let write = matches!(
            self.action,
            Action::ImportApply { .. } | Action::OrganizeApply { .. }
        );
        if write != options.apply || matches!(self.action, Action::Read { .. }) != options.content {
            return Err(Error::new(
                "scopeMismatch",
                "仅 read 需 --content，仅应用预览需 --apply",
            ));
        }
        Ok(())
    }
}

const MAX_REQUEST: usize = 1024 * 1024;
const MAX_PASSWORD: usize = 16 * 1024;

pub(super) fn read(options: &Options) -> Result<(Request, Option<Zeroizing<String>>)> {
    let password = options.access == Access::Password;
    let stdin = io::stdin();
    let denied = || {
        Error::new(
            "invalidInput",
            "请使用受信任的标准输入，核对密码行和 JSON 长度",
        )
    };
    if password && stdin.is_terminal() {
        return Err(denied());
    }
    // Preallocate to keep the password out of discarded reallocation buffers.
    let cap = MAX_REQUEST + if password { MAX_PASSWORD + 2 } else { 0 };
    let mut input = Zeroizing::new(Vec::with_capacity(cap + 1));
    stdin
        .lock()
        .take((cap + 1) as u64)
        .read_to_end(&mut input)
        .map_err(|_| denied())?;
    if input.len() > cap {
        return Err(denied());
    }
    let mut payload = input.as_slice();
    let secret = if password {
        let newline = payload
            .iter()
            .position(|b| *b == b'\n')
            .ok_or_else(denied)?;
        let line = &payload[..newline];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.len() > MAX_PASSWORD || line.contains(&b'\r') {
            return Err(denied());
        }
        payload = &payload[newline + 1..];
        Some(Zeroizing::new(
            std::str::from_utf8(line).map_err(|_| denied())?.to_owned(),
        ))
    } else {
        None
    };
    if payload.len() > MAX_REQUEST {
        return Err(denied());
    }
    let request: Request = serde_json::from_slice(payload).map_err(|_| invalid())?;
    request.check(options)?;
    Ok((request, secret))
}
