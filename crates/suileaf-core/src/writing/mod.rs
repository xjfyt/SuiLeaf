//! 日记模板和笔记引用共用服务会话。预览和补全不写入，只有用户选择创建才落盘。
mod dates;
mod links;
mod template;

pub(crate) use links::{Suggestions, suggestions};

use crate::{
    records::{self, day},
    text,
};
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use suileaf_store::Vault;

fn field<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

/// 本机库有独占租约，宿主命令串行。需要先读再写时，排除唯一的后台同步连接，
/// 不在用户等待选择或编辑期间持有数据库事务。
pub(super) fn run(vault: &mut Vault, op: &str, req: &Value, syncing: bool) -> Result<Value> {
    ensure!(
        req["vaultId"] == vault.vault_id(),
        "笔记库已切换，请重新选择"
    );
    match op {
        "dailyTemplate" => return vault.read_snapshot(|db| template::read(db, req)),
        "noteLinks" => return links::related(vault, text(req, "id")?, text(req, "rev")?),
        "resolveNoteLink" => return links::resolve(vault, text(req, "target")?),
        _ => {}
    }
    ensure!(!syncing, "请等待同步结束，再保存日记或更改模板");
    match op {
        "setDailyTemplate" => template::set(vault, req),
        "createDailyLink" => links::create_daily(vault, day(text(req, "date")?)?),
        "save" => {
            template::validate_draft(vault, req)?;
            records::run(vault, op, req)
        }
        _ => bail!("未知的写作操作"),
    }
}
