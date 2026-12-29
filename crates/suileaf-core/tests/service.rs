//! Cross-host workflows. Exercise the same JSON calls used by desktop and mobile.
//! All paths, passwords, documents and attachments are disposable test inputs.

use std::{collections::BTreeSet, fs, path::Path};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use suileaf_core::Service;
use tempfile::{TempDir, tempdir};
use uuid::Uuid;

fn secret() -> String {
    Uuid::new_v4().to_string()
}

/// Drop the service before deleting the directory, including on Windows.
struct Fixture {
    service: Service,
    root: TempDir,
    password: String,
    recovery: String,
}

impl Fixture {
    fn create() -> Result<Self> {
        let root = tempdir()?;
        let password = secret();
        let mut service = Service::new(root.path().join("source"));
        let status = service.call(json!({"op":"status"}))?;
        ensure!(status["exists"] == false && status["unlocked"] == false);
        let created = service.call(json!({"op":"create","password":password}))?;
        let recovery = created["recoveryCode"]
            .as_str()
            .context("missing recovery code")?
            .to_owned();
        ensure!(!recovery.is_empty() && recovery != password);
        Ok(Self {
            service,
            root,
            password,
            recovery,
        })
    }

    fn save(&mut self, kind: &str, data: Value) -> Result<Value> {
        let item = self
            .service
            .call(json!({"op":"save","kind":kind,"data":data}))?;
        ensure!(item["kind"] == kind && item["id"].is_string() && item["rev"].is_string());
        Ok(item)
    }
}

fn records(value: &Value) -> Result<&[Value]> {
    Ok(value.as_array().context("expected records")?.as_slice())
}

fn ids(value: &Value) -> Result<BTreeSet<&str>> {
    records(value)?
        .iter()
        .map(|item| item["id"].as_str().context("missing id"))
        .collect()
}

/// Do not include request arguments or response data in diagnostic output.
fn reject(service: &mut Service, request: Value, forbidden: &[&str]) -> Result<()> {
    let result = service.call(request);
    let error = result.err().context("expected request to be rejected")?;
    let message = format!("{error:#}");
    ensure!(!message.trim().is_empty(), "missing rejection reason");
    ensure!(
        forbidden.iter().all(|needle| !message.contains(needle)),
        "private data in error"
    );
    Ok(())
}

#[test]
fn calendar_preserves_separate_entries_and_short_chinese_search_after_reopen() -> Result<()> {
    let mut app = Fixture::create()?;
    let day = "2030-04-08";
    let body = "# 摘记\r\n\r\n散步看花。🌱\n\n|事项|状态|\n|---|---|\n|播种|完成|\n";
    let start = app.service.call(json!({"op":"today","date":day}))?;
    ensure!(records(&start["entries"])?.is_empty());
    let first = app.save(
        "note",
        json!({"title":"早","body":body,"tags":["户外"],"date":day}),
    )?;
    let second = app.save(
        "note",
        json!({"title":"晚","body":"散步回家","date":day,"tags":["夜"]}),
    )?;
    let last_year = app.save(
        "note",
        json!({"title":"回顾","date":"2029-04-08","body":"散步","tags":["户外"]}),
    )?;
    app.save("note", json!({"title":"普通笔记","body":"无日期"}))?;
    ensure!(first["id"] != second["id"]);

    app.service.call(json!({"op":"lock"}))?;
    app.service = Service::new(app.root.path().join("source"));
    app.service
        .call(json!({"op":"unlock","password":app.password}))?;
    let found = app.service.call(json!({"op":"today","date":day}))?;
    ensure!(records(&found["entries"])?.len() == 2);
    ensure!(ids(&found["entries"])? == ids(&json!([first, second]))?);
    ensure!(ids(&found["anniversaries"])? == ids(&json!([last_year]))?);
    let filtered = app
        .service
        .call(json!({"op":"search","query":"散步","date":day,"tag":"户外"}))?;
    ensure!(ids(&filtered)? == ids(&json!([first]))?);
    let opened = app.service.call(json!({"op":"get","id":first["id"]}))?;
    ensure!(
        opened["body"] == body,
        "source text changed during round trip"
    );
    let all = app.service.call(json!({"op":"list","kind":"note"}))?;
    ensure!(
        records(&all)?.len() == 4,
        "calendar must not create blank entries"
    );
    Ok(())
}

#[test]
fn stale_editor_cannot_overwrite_or_delete_and_restores_create_new_revisions() -> Result<()> {
    let mut app = Fixture::create()?;
    let first = app.save("note", json!({"title":"合成稿","body":"第一版"}))?;
    let id = &first["id"];
    let rev = &first["rev"];
    let revised = app.service.call(json!({
        "op":"save","kind":"note","id":id,"rev":rev,
        "data":{"title":"合成稿","body":"第二版","id":"ignored","rev":"ignored"}
    }))?;
    ensure!(revised["id"] == *id && revised["rev"] != *rev && revised["rev"] != "ignored");
    let before = app.service.call(json!({"op":"status"}))?;
    for request in [
        json!({"op":"save","id":id,"kind":"note","data":{"body":"丢修订"}}),
        json!({"op":"save","id":id,"kind":"note","rev":rev,"data":{"body":"迟到的修改"}}),
        json!({"op":"delete","id":id,"rev":rev}),
        json!({"op":"restore","id":id,"rev":rev,"targetRev":rev}),
    ] {
        reject(&mut app.service, request, &["第二版"])?;
    }
    ensure!(app.service.call(json!({"op":"status"}))?["pending"] == before["pending"]);
    let current = app.service.call(json!({"op":"get","id":id}))?;
    ensure!(current["body"] == "第二版" && current["rev"] == revised["rev"]);
    let old = app
        .service
        .call(json!({"op":"getRevision","id":id,"rev":rev}))?;
    ensure!(old["body"] == "第一版");
    let history = app.service.call(json!({"op":"history","id":id}))?;
    ensure!(records(&history)?.iter().any(|entry| entry["rev"] == *rev));

    let reverted = app
        .service
        .call(json!({"op":"restore","id":id,"rev":current["rev"],"targetRev":rev}))?;
    ensure!(reverted["body"] == "第一版" && reverted["rev"] != *rev);
    app.service
        .call(json!({"op":"delete","id":id,"rev":reverted["rev"]}))?;
    let trash = app.service.call(json!({"op":"list","kind":"note"}))?;
    let tombstone = records(&trash)?
        .first()
        .context("missing deletion marker")?;
    ensure!(tombstone["deleted"] == true && tombstone.get("body").is_none());
    ensure!(records(&app.service.call(json!({"op":"search","query":"第一版"}))?)?.is_empty());
    let restored = app
        .service
        .call(json!({"op":"restore","id":id,"rev":tombstone["rev"]}))?;
    ensure!(restored["id"] == *id && restored["body"] == "第一版");
    ensure!(restored["rev"] != tombstone["rev"] && restored["rev"] != reverted["rev"]);
    Ok(())
}

fn charge(amount: &str, currency: &str, category: &str) -> Value {
    json!({
        "tableId":"ledger", "direction":"expense", "date":"2032-02-29",
        "currency":currency, "amount":amount, "category":category, "memo":"合成流水"
    })
}

#[test]
fn ledger_filters_and_exports_only_the_view_without_rounding_or_mixing_currencies() -> Result<()> {
    let mut app = Fixture::create()?;
    for item in [
        charge("0.10", "CNY", "练习"),
        charge("0.20", "CNY", "练习"),
        charge("5.50", "CNY", "其他"),
        charge("0.10", "USD", "练习"),
    ] {
        app.save("row", item)?;
    }
    let mut income = charge("10.00", "CNY", "其他");
    income["direction"] = json!("income");
    app.save("row", income)?;
    for (key, value) in [
        ("amount", "-1"),
        ("date", "2031-02-29"),
        ("currency", "CN"),
        ("direction", "transfer"),
    ] {
        let mut invalid = charge("5.50", "CNY", "其他");
        invalid[key] = json!(value);
        reject(
            &mut app.service,
            json!({"op":"save","kind":"row","data":invalid}),
            &[],
        )?;
    }
    let view = json!({
        "filters":[
            {"column":"category","op":"eq","value":"练习"},
            {"column":"amount","op":"between","value":["0.10","0.20"]},
            {"column":"date","op":"between","value":["2032-02-01","2032-02-29"]}
        ],
        "sort":[{"column":"amount","desc":true}],"groupBy":"month","summaries":{"amount":"sum"}
    });
    let result = app
        .service
        .call(json!({"op":"query","tableId":"ledger","view":view}))?;
    ensure!(result["total"] == 5 && result["visible"] == 3 && result["excludedLocked"] == false);
    ensure!(result["rows"][0]["amount"] == "0.20");
    ensure!(result["groups"][0]["key"] == "2032-02" && result["groups"][0]["count"] == 3);
    ensure!(result["summaries"]["amount"] == json!({"CNY":"0.30","USD":"0.10"}));
    ensure!(result["ledger"]["CNY"]["expense"] == "0.30");
    ensure!(result["ledgerTotals"]["CNY"]["balance"] == "4.20");
    ensure!(result["ledgerTotals"]["USD"]["balance"] == "-0.10");
    let csv = app
        .service
        .call(json!({"op":"csvExport","tableId":"ledger","view":view}))?;
    ensure!(
        csv["count"] == 3
            && !csv["text"]
                .as_str()
                .context("missing CSV")?
                .contains("其他")
    );
    let all = app.service.call(json!({"op":"query","tableId":"ledger"}))?;
    ensure!(all["visible"] == 5 && result["ledgerTotals"] == all["ledger"]);
    Ok(())
}

#[test]
fn saved_view_recalculates_formulas_and_reports_only_invalid_cells() -> Result<()> {
    let mut app = Fixture::create()?;
    let table = app.save("table", json!({
        "title":"合成月表",
        "columns":[
            {"id":"period","name":"月份","kind":"month"},
            {"id":"gross","name":"本期","kind":"number","summary":"max"},
            {"id":"units","name":"数量","kind":"number","summary":"empty"},
            {"id":"fee","name":"扣减","kind":"number","summary":"empty"},
            {"id":"net","name":"净额","kind":"formula","summary":"sum","formula":"[本期] - COALESCE(fee,0)"},
            {"id":"each","name":"单价","kind":"formula","formula":"ROUND(net / units,2)"}
        ],
        "views":[{"id":"monthly","name":"本月","groupBy":"period","sort":[{"column":"gross","desc":true}]}]
    }))?;
    let id = &table["id"];
    let first = app.save(
        "row",
        json!({"tableId":id,"period":"2030-11","gross":"12","units":"2","fee":"2"}),
    )?;
    let second = app.save(
        "row",
        json!({"tableId":id,"period":"2030-11","gross":"5","units":"0"}),
    )?;
    let request = json!({"op":"query","tableId":id,"view":"monthly"});
    let result = app.service.call(request.clone())?;
    ensure!(result["groups"][0]["count"] == 2 && result["summaries"]["net"] == "15");
    ensure!(result["summaries"]["gross"] == "12");
    ensure!(result["summaries"]["units"] == 0 && result["summaries"]["fee"] == 1);
    ensure!(result["rows"][0]["id"] == first["id"] && result["rows"][1]["each"].is_null());
    ensure!(records(&result["errors"])?.len() == 1);
    ensure!(
        result["errors"][0]["rowId"] == second["id"] && result["errors"][0]["column"] == "each"
    );
    app.service.call(json!({
        "op":"save","kind":"row","id":second["id"],"rev":second["rev"],
        "data":{"tableId":id,"period":"2030-11","gross":"7","units":"2","fee":"0"}
    }))?;
    let fixed = app.service.call(request)?;
    ensure!(fixed["summaries"]["net"] == "17" && fixed["summaries"]["fee"] == 0);
    ensure!(fixed["rows"][1]["each"].is_string() && records(&fixed["errors"])?.is_empty());
    Ok(())
}

/// Search raw bytes and generated filenames in this test's temporary directory.
/// This guards against obvious plaintext leaks, not against implementation flaws
/// that require a security review or forensic testing of an actual device.
fn tree_contains(root: &Path, text: &str) -> Result<bool> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if entry.file_name().to_string_lossy().contains(text)
            || (kind.is_dir() && tree_contains(&entry.path(), text)?)
            || (kind.is_file()
                && fs::read(entry.path())?
                    .windows(text.len())
                    .any(|b| b == text.as_bytes()))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[test]
fn protecting_a_diary_hides_old_revisions_attachments_charges_and_export() -> Result<()> {
    let mut app = Fixture::create()?;
    let marker = secret();
    let password = secret();
    let attachment = app.save(
        "asset",
        json!({
            "name": format!("{marker}.txt"), "mime":"text/plain","base64":"c2VlZA=="
        }),
    )?;
    let body = format!(
        "私密附注 {marker}\n![附件](asset://{})",
        attachment["id"].as_str().context("asset id")?
    );
    let note = app.save(
        "note",
        json!({
            "date":"2032-02-29","title":marker,"path":marker,"tags":[marker],"body":body
        }),
    )?;
    let id = &note["id"];
    let mut expense = charge("73.49", "CNY", "合成");
    expense["noteId"] = id.clone();
    expense["memo"] = json!(marker);
    let linked = app.save("row", expense)?;
    app.save("row", charge("1.00", "CNY", "公开"))?;
    app.save("note", json!({"title":"公开笔记","body":"公开摘要"}))?;
    let locked = app.service.call(json!({
        "op":"protect","id":id,"rev":note["rev"],"newPassword":password
    }))?;
    ensure!(locked["locked"] == true);

    let forbidden = [&marker[..], &password[..], &app.password[..]];
    for request in [
        json!({"op":"get","id":id,"password":app.password}),
        json!({"op":"getRevision","id":id,"rev":note["rev"]}),
        json!({"op":"history","id":id}),
        json!({"op":"get","id":attachment["id"]}),
        json!({"op":"get","id":linked["id"]}),
        json!({"op":"save","kind":"note","id":id,"rev":locked["rev"],"data":{"body":"替换"}}),
        json!({"op":"delete","id":id,"rev":locked["rev"]}),
    ] {
        reject(&mut app.service, request, &forbidden)?;
    }
    let list = app.service.call(json!({"op":"list"}))?;
    ensure!(!list.to_string().contains(&marker));
    for item in [&note, &attachment, &linked] {
        let stub = records(&list)?
            .iter()
            .find(|row| row["id"] == item["id"])
            .context("missing locked placeholder")?;
        ensure!(
            stub["locked"] == true && stub.get("body").is_none() && stub.get("base64").is_none()
        );
    }
    let query = app.service.call(json!({"op":"query","tableId":"ledger"}))?;
    ensure!(query["excludedLocked"] == true && query["ledger"]["CNY"]["expense"] == "1.00");
    ensure!(query["visible"] == 1 && !query.to_string().contains(&marker));
    let search = app.service.call(json!({"op":"search","query":marker}))?;
    ensure!(records(&search)?.is_empty());
    let calendar = app
        .service
        .call(json!({"op":"today","date":"2032-02-29"}))?;
    ensure!(!calendar.to_string().contains(&marker));
    let csv = app
        .service
        .call(json!({"op":"csvExport","tableId":"ledger"}))?;
    ensure!(csv["count"] == 1 && !csv.to_string().contains(&marker));

    let out = app.root.path().join("visible");
    let export = app.service.call(json!({"op":"export","path":out}))?;
    ensure!(export["notes"] == 1 && export["rows"] == 1 && export["assets"] == 0);
    ensure!(tree_contains(&out, "公开摘要")? && !tree_contains(&out, &marker)?);
    reject(
        &mut app.service,
        json!({"op":"export","path":out}),
        &forbidden,
    )?;
    ensure!(tree_contains(&out, "公开摘要")?);
    let decoded = app
        .service
        .call(json!({"op":"get","id":id,"password":password}))?;
    ensure!(decoded["body"] == body);
    let asset = app
        .service
        .call(json!({"op":"get","id":attachment["id"],"password":password}))?;
    ensure!(asset["base64"] == "c2VlZA==");
    // Reading one revision must not leave a global unlocked capability behind.
    reject(&mut app.service, json!({"op":"get","id":id}), &forbidden)?;
    let replacement = secret();
    app.service.call(json!({
        "op":"protect","id":id,"rev":locked["rev"],"oldPassword":password,"newPassword":replacement
    }))?;
    reject(
        &mut app.service,
        json!({"op":"getRevision","id":id,"rev":note["rev"],"password":password}),
        &forbidden,
    )?;
    let old = app
        .service
        .call(json!({"op":"getRevision","id":id,"rev":note["rev"],"password":replacement}))?;
    ensure!(old["body"] == body);
    Ok(())
}

#[test]
fn recovering_a_vault_never_grants_the_note_password() -> Result<()> {
    let mut app = Fixture::create()?;
    let note_key = secret();
    let new_password = secret();
    let private_text = secret();
    let locked = app.service.call(json!({
        "op":"save","kind":"note","password":note_key,"data":{"title":"独立保护","body":private_text}
    }))?;
    let forbidden = [
        &note_key[..],
        &app.password[..],
        &app.recovery[..],
        &private_text[..],
    ];
    app.service
        .call(json!({"op":"verifyPassword","password":app.password}))?;
    reject(
        &mut app.service,
        json!({"op":"verifyPassword","password":note_key}),
        &forbidden,
    )?;
    let state = app.service.call(json!({"op":"lock"}))?;
    ensure!(state["unlocked"] == false);
    for request in [
        json!({"op":"list"}),
        json!({"op":"get","id":locked["id"],"password":note_key}),
        json!({"op":"unlock","password":note_key}),
        json!({"op":"recover","code":secret(),"newPassword":new_password}),
    ] {
        reject(&mut app.service, request, &forbidden)?;
    }
    ensure!(app.service.call(json!({"op":"status"}))?["unlocked"] == false);
    let recovered = app
        .service
        .call(json!({"op":"recover","code":app.recovery,"newPassword":new_password}))?;
    ensure!(recovered["unlocked"] == true);
    app.service.call(json!({"op":"lock"}))?;
    reject(
        &mut app.service,
        json!({"op":"unlock","password":app.password}),
        &forbidden,
    )?;
    app.service
        .call(json!({"op":"unlock","password":new_password}))?;
    reject(
        &mut app.service,
        json!({"op":"get","id":locked["id"],"password":new_password}),
        &forbidden,
    )?;
    ensure!(
        app.service
            .call(json!({"op":"get","id":locked["id"],"password":note_key}))?["body"]
            == private_text
    );
    Ok(())
}

#[test]
fn offline_backup_validates_content_and_restores_without_device_credentials() -> Result<()> {
    let mut app = Fixture::create()?;
    let marker = secret();
    let visible = app.save("note", json!({"title":"备份用例","body":marker}))?;
    let password = secret();
    let private = app.service.call(json!({
        "op":"save","kind":"note","password":password,"data":{"title":"仅凭密码访问","body":"加锁正文"}
    }))?;
    let access = secret();
    let signing = secret();
    let mut config = json!({
        "endpoint":"https://example.invalid","prefix":"synthetic","bucket":"synthetic",
        "region":"us-east-1","pathStyle":true,"autoSync":false
    });
    // Configuration only. This test never calls bootstrap, probe, tick or sync.
    let mut configured = config.clone();
    configured["accessKey"] = json!(access);
    configured["secretKey"] = json!(signing);
    let status = app
        .service
        .call(json!({"op":"configure","config":configured}))?;
    ensure!(status["configured"] == true && status["autoSync"] == false);
    let shown = app.service.call(json!({"op":"syncConfig"}))?;
    ensure!(shown.get("secretKey").is_none() && shown.get("accessKey").is_none());
    app.service
        .call(json!({"op":"configure","config":config}))?;
    config["endpoint"] = json!("https://different.invalid");
    reject(
        &mut app.service,
        json!({"op":"configure","config":config}),
        &[&access, &signing],
    )?;
    ensure!(app.service.call(json!({"op":"syncConfig"}))?["endpoint"] == shown["endpoint"]);

    let archive = app.root.path().join("handover.suileaf");
    let backup = app.service.call(json!({"op":"backup","path":archive}))?;
    let bytes = fs::read(&archive)?;
    ensure!(!bytes.is_empty() && backup["bytes"] == bytes.len());
    reject(&mut app.service, json!({"op":"backup","path":archive}), &[])?;
    ensure!(fs::read(&archive)? == bytes);
    app.service.call(json!({"op":"lock"}))?;
    for needle in [
        &marker,
        &access,
        &signing,
        &app.password,
        &app.recovery,
        &password,
    ] {
        ensure!(
            !tree_contains(app.root.path(), needle)?,
            "plaintext in vault or archive"
        );
    }

    let truncated = app.root.path().join("partial.suileaf");
    fs::write(&truncated, &bytes[..bytes.len() - 1])?;
    let mut other = Service::new(app.root.path().join("replacement"));
    for (path, pass) in [(&archive, &password), (&truncated, &app.password)] {
        reject(
            &mut other,
            json!({"op":"restoreBackup","path":path,"password":pass}),
            &[&marker, pass],
        )?;
        ensure!(other.call(json!({"op":"status"}))?["exists"] == false);
    }
    let restore = json!({"op":"restoreBackup","path":archive,"password":app.password});
    let state = other.call(restore.clone())?;
    ensure!(state["configured"] == false && state["unlocked"] == true);
    reject(&mut other, restore, &[&app.password])?;
    ensure!(other.call(json!({"op":"get","id":visible["id"]}))?["body"] == marker);
    reject(
        &mut other,
        json!({"op":"get","id":private["id"]}),
        &[&password],
    )?;
    ensure!(
        other.call(json!({"op":"get","id":private["id"],"password":password}))?["body"]
            == "加锁正文"
    );
    ensure!(fs::read(&archive)? == bytes);
    Ok(())
}

#[test]
fn offline_edits_merge_text_but_require_an_explicit_choice_for_a_conflicting_amount() -> Result<()>
{
    let mut app = Fixture::create()?;
    let note = app.save(
        "note",
        json!({"title":"分段","body":"原首行\n中间\n原末行\n"}),
    )?;
    let charge_row = app.save("row", charge("1.00", "CNY", "合成"))?;
    let archive = app.root.path().join("common.suileaf");
    let other_path = app.root.path().join("other");
    app.service.call(json!({"op":"backup","path":archive}))?;
    let mut other = Service::new(other_path.clone());
    other.call(json!({"op":"restoreBackup","path":archive,"password":app.password}))?;

    let change = |service: &mut Service, body: &str, amount: &str| -> Result<Value> {
        service.call(json!({
            "op":"save","kind":"note","id":note["id"],"rev":note["rev"],
            "data":{"title":"分段","body":body}
        }))?;
        let version = service.call(json!({
            "op":"save","kind":"row","id":charge_row["id"],"rev":charge_row["rev"],
            "data":charge(amount,"CNY","合成")
        }))?;
        service.call(json!({"op":"lock"}))?;
        Ok(version)
    };
    let ours = change(&mut app.service, "左首行\n中间\n原末行\n", "2.00")?;
    let theirs = change(&mut other, "原首行\n中间\n右末行\n", "3.00")?;
    {
        // Two deliveries of the same revision model an ambiguous acknowledgement.
        // No sockets, S3 credentials or private files are involved.
        let remote = suileaf_store::Vault::open(&other_path, &app.password)?;
        let mut local = suileaf_store::Vault::open(&app.root.path().join("source"), &app.password)?;
        for revision in remote.revisions()? {
            let payload = remote.export_revision(&revision)?;
            local.apply_revision(&revision, &payload)?;
            local.apply_revision(&revision, &payload)?;
        }
        local.reconcile()?;
    }

    let status = app
        .service
        .call(json!({"op":"unlock","password":app.password}))?;
    ensure!(status["conflicts"] == 1);
    let merged = app.service.call(json!({"op":"get","id":note["id"]}))?;
    ensure!(merged["body"] == "左首行\n中间\n右末行\n");
    let cases = app.service.call(json!({"op":"conflicts"}))?;
    let conflict = records(&cases)?
        .first()
        .context("missing amount conflict")?;
    ensure!(conflict["id"] == charge_row["id"]);
    let choices = records(&conflict["choices"])?;
    ensure!(choices.len() == 2);
    for version in [&ours, &theirs] {
        ensure!(choices.iter().any(|choice| choice["rev"] == version["rev"]));
        let choice = app
            .service
            .call(json!({"op":"getRevision","id":charge_row["id"],"rev":version["rev"]}))?;
        ensure!(choice["amount"] == version["amount"]);
    }
    // A conflicted row must not count twice, or pick one of the unconfirmed amounts.
    let pending = app.service.call(json!({"op":"query","tableId":"ledger"}))?;
    ensure!(pending["excludedConflicts"] == 1 && pending["visible"] == 0);
    let resolution = json!({
        "op":"resolve","id":conflict["id"],"rev":conflict["rev"],"chosenRev":theirs["rev"]
    });
    let mut stale = resolution.clone();
    stale["rev"] = charge_row["rev"].clone();
    reject(&mut app.service, stale, &[])?;
    ensure!(app.service.call(json!({"op":"status"}))?["conflicts"] == 1);
    app.service.call(resolution.clone())?;
    reject(&mut app.service, resolution, &[])?;
    ensure!(app.service.call(json!({"op":"status"}))?["conflicts"] == 0);
    let resolved = app.service.call(json!({"op":"query","tableId":"ledger"}))?;
    ensure!(resolved["visible"] == 1 && resolved["ledger"]["CNY"]["expense"] == "3.00");
    Ok(())
}
