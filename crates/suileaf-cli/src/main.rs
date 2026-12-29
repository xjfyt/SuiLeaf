//! One JSON request per process. Only typed, allowlisted operations may reach
//! the core. No default directory, network, synchronization or implicit login.
#![forbid(unsafe_code)]

mod import;
mod notes;
mod organize;
mod protocol;

use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use protocol::{Access, Action, Options};
use serde::Serialize;
use serde_json::{Value, json};
use suileaf_core::Service;

const VERSION: u8 = 1;
type Result<T> = std::result::Result<T, Error>;

/// Keep lower-level errors, paths, note content and input out of diagnostics.
#[derive(Debug, Serialize)]
struct Error {
    code: &'static str,
    message: &'static str,
    #[serde(skip_serializing_if = "Value::is_null")]
    details: Value,
}

impl Error {
    fn new(code: &'static str, message: &'static str) -> Self {
        Self::partial(code, message, Value::Null)
    }

    fn partial(code: &'static str, message: &'static str, details: Value) -> Self {
        Self {
            code,
            message,
            details,
        }
    }
}

fn directory(path: &Path) -> Result<PathBuf> {
    let invalid = || {
        Error::new(
            "invalidDirectory",
            "请指定现有目录的绝对路径，避免根目录、上级跳转和符号链接",
        )
    };
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(invalid());
    }
    // lstat on a directory symlink followed by "/" or "/." inspects the
    // target. Strip those suffixes before checking the selected root.
    let path = path.components().collect::<PathBuf>();
    if !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
        || !path.symlink_metadata().is_ok_and(|m| m.is_dir())
    {
        return Err(invalid());
    }
    let path = path.canonicalize().map_err(|_| invalid())?;
    if path.parent().is_none() {
        return Err(invalid());
    }
    Ok(path)
}

fn run(options: Options) -> Result<Value> {
    let (request, password) = protocol::read(&options)?;
    let dir = directory(&options.vault)?;
    let mut service = Service::new(dir.clone());
    let unavailable = || Error::new("vaultUnavailable", "无法识别现有笔记库，请检查所选目录");
    // Locked status uses only unverified header hints. Admission authenticates
    // the selected header and DB identity under the store's exclusive lease.
    let hints = service
        .call(json!({"op":"status"}))
        .map_err(|_| unavailable())?;
    let vault_id = hints["vaultId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(unavailable)?;
    if options.access == Access::None {
        return Ok(json!({"exists":true, "vaultId":vault_id,
            "autoOpen":hints["autoOpen"], "hasPassword":hints["hasPassword"]}));
    }
    if request.vault_id != vault_id {
        return Err(Error::new(
            "vaultChanged",
            "所选库与预期标识不一致，请重新核对",
        ));
    }
    service
        .open_existing(vault_id, password.as_ref().map(|p| p.as_str()))
        .map_err(|_| {
            Error::new(
                "accessDenied",
                "无法打开笔记库，请检查授权、库文件并关闭占用它的应用",
            )
        })?;
    drop(password);

    match request.action {
        Action::Status {} => Err(protocol::invalid()),
        Action::List { offset, limit } => notes::page(&service, None, offset, limit),
        Action::Search {
            query,
            offset,
            limit,
        } => notes::page(&service, Some(&query), offset, limit),
        Action::Read { id, rev } => notes::read(&mut service, &id, &rev),
        Action::ImportPreview { format, path } => {
            import::run(&mut service, vault_id, &dir, format, &path, None)
        }
        Action::ImportApply {
            format,
            path,
            fingerprint,
        } => import::run(
            &mut service,
            vault_id,
            &dir,
            format,
            &path,
            Some(&fingerprint),
        ),
        Action::OrganizePreview { changes } => organize::run(&mut service, vault_id, changes, None),
        Action::OrganizeApply {
            changes,
            fingerprint,
        } => organize::run(&mut service, vault_id, changes, Some(&fingerprint)),
    }
}

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h") {
        println!("{}", protocol::HELP);
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && args[0] == "--version" {
        println!(
            "suileaf-cli {} (protocol {VERSION})",
            env!("CARGO_PKG_VERSION")
        );
        return ExitCode::SUCCESS;
    }
    let (response, exit) = match Options::parse(args).and_then(run) {
        Ok(data) => (
            json!({"version":VERSION,"ok":true,"data":data}),
            ExitCode::SUCCESS,
        ),
        Err(error) => (
            json!({"version":VERSION,"ok":false,"error":error}),
            ExitCode::FAILURE,
        ),
    };
    let mut output = io::stdout().lock();
    if serde_json::to_writer(&mut output, &response).is_err() || output.write_all(b"\n").is_err() {
        return ExitCode::FAILURE;
    }
    exit
}
