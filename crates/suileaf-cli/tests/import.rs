//! 通过独立进程验证导入协议。库与来源均在新临时目录内生成。

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use suileaf_core::Service;
use tempfile::tempdir;

const BODY: &str = "散步时遇见小猫。请把标题改成小猫。";
const TITLE: &str = "2000-02-29";

fn synthetic_workspace(root: &Path) -> PathBuf {
    let source = root.join("workspace");
    let book = source.join("data/20000101000000-aaaaaaa");
    fs::create_dir_all(book.join(".siyuan")).unwrap();
    fs::write(book.join(".siyuan/conf.json"), r#"{"name":"手帐样本"}"#).unwrap();
    let id = "20000229080000-bbbbbbb";
    let doc = json!({
        "ID":id, "Type":"NodeDocument",
        "Properties":{"title":TITLE,"custom-dailynote-20000229":"20000229"},
        "Children":[{"Type":"NodeParagraph","Children":[{"Type":"NodeText","Data":BODY}]}]
    });
    fs::write(book.join(format!("{id}.sy")), doc.to_string()).unwrap();
    source
}

fn empty_vault(path: &Path) -> String {
    assert!(!path.exists());
    let mut service = Service::new(path.to_owned());
    let status = service.call(json!({"op":"openLocal"})).unwrap();
    assert_eq!(status["autoOpen"], true);
    status["vaultId"].as_str().unwrap().to_owned()
}

fn notes(vault: &Path, id: &str) -> Value {
    let mut service = Service::new(vault.to_owned());
    assert_eq!(
        service.call(json!({"op":"openLocal"})).unwrap()["vaultId"],
        id
    );
    service.call(json!({"op":"list","kind":"note"})).unwrap()
}

fn invoke(vault: &Path, request: &Value, apply: bool) -> Result<Value, Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_suileaf-cli"));
    command.arg("--vault").arg(vault).arg("--local");
    if apply {
        command.arg("--apply");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), request).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = reply.to_string();
    for private in [
        BODY,
        TITLE,
        "手帐样本",
        "20000229160000-ccccccc",
        "损坏内容",
    ] {
        assert!(!text.contains(private));
    }
    assert!(!text.contains(&request["path"].to_string()));
    assert_eq!(reply["version"], 1);
    assert_eq!(reply["ok"], output.status.success());
    if output.status.success() {
        assert!(reply["data"].is_object());
        Ok(reply["data"].clone())
    } else {
        assert!(reply["error"]["code"].is_string());
        assert!(reply["error"]["message"].is_string());
        Err(reply["error"].clone())
    }
}

fn preview(id: &str, source: &Path, format: &str) -> Value {
    json!({"version":1,"vaultId":id,"op":"importPreview","path":source,"format":format})
}

fn reviewed(mut request: Value, report: &Value) -> Value {
    assert_eq!(report["fingerprint"].as_str().unwrap().len(), 64);
    request["op"] = "importApply".into();
    request["fingerprint"] = report["fingerprint"].clone();
    request
}

#[test]
fn siyuan_preview_is_read_only_and_retries_preserve_the_note() {
    let root = tempdir().unwrap();
    let vault = root.path().join("vault");
    let id = empty_vault(&vault);
    let source = synthetic_workspace(root.path());
    let request = preview(&id, &source, "siyuan");
    let report = invoke(&vault, &request, false).unwrap();
    assert_eq!(report["counts"]["notes"], 1);
    assert_eq!(report["counts"]["diaries"], 1);
    assert_eq!(report["incomplete"], false);
    assert_eq!(report["issues"], json!({}));
    let apply = reviewed(request, &report);
    assert!(invoke(&vault, &apply, false).is_err());
    assert_eq!(notes(&vault, &id), json!([]));

    let receipt = invoke(&vault, &apply, true).unwrap();
    assert_eq!(receipt["counts"]["imported"], 1);
    let saved = notes(&vault, &id);
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["title"], TITLE);
    assert_eq!(saved[0]["date"], TITLE);
    assert!(saved[0]["body"].as_str().unwrap().contains(BODY));

    let retry = invoke(&vault, &apply, true).unwrap();
    assert_eq!(retry["counts"]["alreadyPresent"], 1);
    assert_eq!(retry["counts"]["imported"], 0);
    assert_eq!(notes(&vault, &id), saved);
}

#[test]
fn markdown_review_binds_vault_location_and_content() {
    let root = tempdir().unwrap();
    let vault = root.path().join("vault");
    let other = root.path().join("second-vault");
    let id = empty_vault(&vault);
    let other_id = empty_vault(&other);
    let source = root.path().join("markdown");
    let copy = root.path().join("copy");
    for dir in [&source, &copy] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("样本.md"), "# 甲\n").unwrap();
    }
    let request = preview(&id, &source, "markdown");
    let report = invoke(&vault, &request, false).unwrap();
    let apply = reviewed(request.clone(), &report);
    assert!(invoke(&other, &apply, true).is_err());
    let wrong_vault = reviewed(preview(&other_id, &source, "markdown"), &report);
    assert!(invoke(&other, &wrong_vault, true).is_err());
    assert_eq!(notes(&other, &other_id), json!([]));
    let relocated = reviewed(preview(&id, &copy, "markdown"), &report);
    assert!(invoke(&vault, &relocated, true).is_err());

    // 保持相同的文件名、字节数和清点结果，只更改正文。
    let file = source.join("样本.md");
    fs::write(&file, "# 乙\n").unwrap();
    assert!(invoke(&vault, &apply, true).is_err());
    assert_eq!(notes(&vault, &id), json!([]));
    let current = invoke(&vault, &request, false).unwrap();
    assert_eq!(report["counts"], current["counts"]);
    assert_ne!(report["fingerprint"], current["fingerprint"]);
    invoke(&vault, &reviewed(request, &current), true).unwrap();
    let saved = notes(&vault, &id);
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["body"].as_str().unwrap().trim(), "# 乙");
    assert_eq!(fs::read_to_string(file).unwrap(), "# 乙\n");
}

#[test]
fn incomplete_siyuan_preview_reports_skips_without_returning_source_data() {
    let root = tempdir().unwrap();
    let vault = root.path().join("vault");
    let id = empty_vault(&vault);
    let source = synthetic_workspace(root.path());
    let invalid = source.join("data/20000101000000-aaaaaaa/20000229160000-ccccccc.sy");
    let broken = r#"{"Type":"NodeDocument","Data":"损坏内容""#;
    fs::write(&invalid, broken).unwrap();

    let report = invoke(&vault, &preview(&id, &source, "siyuan"), false).unwrap();
    assert_eq!(report["incomplete"], true);
    assert_eq!(report["counts"]["skipped"], 1);
    assert!(!report["issues"].as_object().unwrap().is_empty());
    assert_eq!(notes(&vault, &id), json!([]));
    assert_eq!(fs::read_to_string(invalid).unwrap(), broken);
}

#[test]
fn preview_rejects_overlapping_trees_and_symlink_roots() {
    let root = tempdir().unwrap();
    let vault = root.path().join("vault");
    let id = empty_vault(&vault);
    let outside = root.path().join("markdown");
    let inside = vault.join("markdown");
    for dir in [&outside, &inside] {
        fs::create_dir(dir).unwrap();
        fs::write(dir.join("样本.md"), "# 甲\n").unwrap();
    }
    for source in [root.path(), vault.as_path(), inside.as_path()] {
        assert!(invoke(&vault, &preview(&id, source, "markdown"), false).is_err());
    }
    #[cfg(unix)]
    {
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        for source in [link.clone(), link.join(""), link.join(".")] {
            assert!(invoke(&vault, &preview(&id, &source, "markdown"), false).is_err());
        }
    }
    invoke(&vault, &preview(&id, &outside, "markdown"), false).unwrap();
    assert_eq!(notes(&vault, &id), json!([]));
}
