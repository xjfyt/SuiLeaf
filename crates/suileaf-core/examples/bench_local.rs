//! 离线合成基准。运行方式和口径见 docs/05-maintenance/03-performance.md。

use std::{env, time::Instant};

use anyhow::{Context, Result, bail, ensure};
use chrono::{Days, NaiveDate};
use serde_json::{Value, json};
use suileaf_core::Service;
use suileaf_store::Vault;
use tempfile::tempdir;
use uuid::Uuid;
use zeroize::Zeroizing;

struct Scale {
    notes: usize,
    rows: usize,
    samples: usize,
}

impl Scale {
    fn parse() -> Result<Self> {
        let mut size = Self {
            notes: 1_100,
            rows: 10_000,
            samples: 20,
        };
        let mut args = env::args().skip(1);
        while let Some(flag) = args.next() {
            if flag == "--large" {
                size.notes = 10_000;
                size.rows = 100_000;
                continue;
            }
            let value = args.next().context("需要参数值")?.parse::<usize>()?;
            match flag.as_str() {
                "--notes" => size.notes = value,
                "--rows" => size.rows = value,
                "--samples" => size.samples = value,
                _ => bail!("仅支持 --notes、--rows、--samples 和 --large"),
            }
        }
        ensure!(
            (1..=10_000).contains(&size.notes),
            "笔记数范围为 1 至 10000"
        );
        ensure!(
            (1..=100_000).contains(&size.rows),
            "流水数范围为 1 至 100000"
        );
        ensure!((1..=200).contains(&size.samples), "样本数范围为 1 至 200");
        Ok(size)
    }
}

fn money(cents: usize) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

fn seed(vault: &mut Vault, size: &Scale, day: NaiveDate) -> Result<String> {
    let notes = (0..size.notes).map(|i| {
        let date = day - Days::new(i as u64);
        let topic = if i % 31 == 0 { "春游" } else { "天气" };
        let body = format!(
            "## {topic}\n\n{}",
            "云层散开，雨后的石桥旁长出了一排新叶。\n".repeat(4 + i % 64)
        );
        Ok(json!({"kind":"note","id":format!("note-{i}"),"data":{
            "title":format!("合成日记 {i}"),"date":date.to_string(),"body":body
        }}))
    });
    let mut cents = 0;
    let rows = (0..size.rows).map(|i| {
        let amount = 1 + i % 999;
        let category = if i % 10 == 0 {
            cents += amount;
            "文具"
        } else {
            "其他"
        };
        let date = day - Days::new((i % 365) as u64);
        Ok(json!({"kind":"row","id":format!("row-{i}"),"data":{
            "tableId":"ledger","date":date.to_string(),"category":category,
            "direction":"expense","currency":"CNY","amount":money(amount),"memo":"合成流水"
        }}))
    });
    ensure!(
        vault.import_new(notes.chain(rows))?.is_empty(),
        "合成对象重复"
    );
    Ok(money(cents))
}

#[derive(Default)]
struct Times(Vec<u64>);

impl Times {
    fn call(&mut self, service: &mut Service, request: Value) -> Result<Value> {
        let start = Instant::now();
        let result = service.call(request)?;
        self.0.push(start.elapsed().as_micros().try_into()?);
        Ok(result)
    }

    fn report(self) -> Value {
        let mut sorted = self.0.clone();
        sorted.sort_unstable();
        let n = sorted.len();
        let percentile = |p: usize| sorted[(n * p).div_ceil(100) - 1];
        json!({"count":n,"p50_us":percentile(50),"p95_us":percentile(95),"samples_us":self.0})
    }
}

fn main() -> Result<()> {
    let size = Scale::parse()?;
    let temp = tempdir()?;
    let path = temp.path().join("synthetic");
    let password = Zeroizing::new(Uuid::new_v4().to_string());
    let day = NaiveDate::from_ymd_opt(2040, 8, 1).context("合成日期无效")?;
    let expected = {
        let (mut vault, code) = Vault::create(&path, &password)?;
        drop(Zeroizing::new(code));
        seed(&mut vault, &size, day)?
    };
    let mut unlock = Times::default();
    let mut today = Times::default();
    let mut search = Times::default();
    let mut subtotal = Times::default();
    let mut save = Times::default();
    for round in 0..size.samples {
        let mut service = Service::new(path.clone());
        let state = unlock.call(
            &mut service,
            json!({"op":"unlock","password":password.as_str()}),
        )?;
        ensure!(state["unlocked"] == true, "未能打开临时库");
        let result = today.call(&mut service, json!({"op":"today","date":day.to_string()}))?;
        let note = &result["entries"][0];
        ensure!(
            note["id"] == "note-0" && note["rev"].is_string(),
            "今日数据缺失"
        );
        let matches = search.call(&mut service, json!({"op":"search","query":"春游"}))?;
        ensure!(
            matches.as_array().map(Vec::len) == Some(size.notes.div_ceil(31)),
            "搜索数量不符"
        );
        let table = subtotal.call(
            &mut service,
            json!({
                "op":"query","tableId":"ledger","view":{
                    "filters":[{"column":"category","op":"eq","value":"文具"}],
                    "summaries":{"amount":"sum"}
                }
            }),
        )?;
        ensure!(
            table["total"] == size.rows
                && table["visible"] == size.rows.div_ceil(10)
                && table["summaries"]["amount"]["CNY"] == expected,
            "流水笔数或小计不符"
        );
        let mut data = note.clone();
        let mut body = note["body"].as_str().context("缺少正文")?.to_owned();
        body.push(if round % 2 == 0 { '甲' } else { '乙' });
        data["body"] = Value::String(body);
        let saved = save.call(
            &mut service,
            json!({
                "op":"save","kind":"note","id":note["id"],"rev":note["rev"],"data":data
            }),
        )?;
        ensure!(
            saved["rev"] != note["rev"] && saved["body"] == data["body"],
            "修订未保存"
        );
    }
    temp.close()?;
    println!(
        "{}",
        json!({
            "notes":size.notes,"rows":size.rows,"unlock":unlock.report(),"first_today":today.report(),
            "search":search.report(),"filtered_subtotal":subtotal.report(),"save":save.report()
        })
    );
    Ok(())
}
