//! Explicit, disposable RustFS integration test. No user S3 settings or AWS
//! credentials are read. Only test clients trust the ephemeral loopback CA.
use super::*;
use crate::{exchange, pair, scope, verify_conditions};
use serde::Deserialize;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use suileaf_store::Vault;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Server {
    ca: String,
    port: u16,
    access: String,
    secret: String,
}

struct Fixture(Child);

impl Fixture {
    fn start() -> Result<(Self, Server)> {
        let mut helper = Self(
            Command::new("python3")
                .args(["-I", "-B", "src/s3/rustfs_fixture.py"])
                .current_dir(env!("CARGO_MANIFEST_DIR"))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        helper
            .0
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"suileaf-isolated-test\n")?;
        let mut line = zeroize::Zeroizing::new(String::new());
        BufReader::new(helper.0.stdout.take().unwrap()).read_line(&mut line)?;
        let server =
            serde_json::from_str(&line).map_err(|_| anyhow!("isolated RustFS startup failed"))?;
        Ok((helper, server))
    }

    fn stop(&mut self) -> Result<()> {
        drop(self.0.stdin.take());
        ensure!(self.0.wait()?.success(), "isolated RustFS cleanup failed");
        Ok(())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Server {
    fn client(&self, bucket: &str, secret: &str) -> Result<S3<'static>> {
        let mut remote = S3::new(&json!({
            "endpoint":format!("https://127.0.0.1:{}", self.port),
            "bucket":bucket, "region":"us-east-1", "prefix":"fixture",
            "accessKey": self.access, "secretKey":secret, "pathStyle":true
        }))?;
        remote.client = Client::builder()
            .https_only(true)
            .use_rustls_tls()
            .tls_built_in_root_certs(false)
            .add_root_certificate(reqwest::Certificate::from_pem(self.ca.as_bytes())?)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(TIMEOUT)
            .build()?;
        Ok(remote)
    }

    fn create_bucket(&self, bucket: &str) -> Result<()> {
        // This isolated test administrator may create *only* the empty,
        // randomly named bucket in its own in-memory RustFS instance.
        let mut admin = self.client(bucket, &self.secret)?;
        admin.base.set_path("/");
        ensure!(
            admin.put(bucket, &[], None)?,
            "could not create isolated bucket"
        );
        Ok(())
    }
}

#[test]
#[ignore = "requires local pinned RustFS Docker image, Python 3 and OpenSSL"]
fn isolated_tls_conditional_writes_and_three_devices() -> Result<()> {
    let (mut fixture, server) = Fixture::start()?;
    let unique = u128::from_be_bytes(crate::challenge()?[..16].try_into()?);
    let bucket = format!("suileaf-{unique:032x}");
    server.create_bucket(&bucket)?;
    let first = server.client(&bucket, &server.secret)?;
    let second = server.client(&bucket, &server.secret)?;
    let scope = scope(&first);
    let invalid = server.client(&bucket, "not-the-synthetic-key")?;
    let err = invalid
        .get(crate::ROOT, crate::HEAD_LIMIT)
        .err()
        .ok_or_else(|| anyhow!("invalid credentials accepted"))?;
    ensure!(crate::failure_message(&err).contains("拒绝访问"));
    verify_conditions(&first)?;
    verify_conditions(&second)?;

    let temp = tempfile::tempdir()?;
    let (mut a, _) = Vault::create(&temp.path().join("a"), "synthetic-password")?;
    let ledger = |money: &str| json!({"tableId":"ledger","amount":money,"currency":"CNY"});
    let folder = a.create_notebook("春日")?;
    a.put(
        "daily",
        "note",
        None,
        &json!({"path":"春日/日记","body":"散步"}),
        None,
    )?;
    let row = a.put("entry", "row", None, &ledger("5.00"), None)?;
    exchange(&mut a, &first, &scope)?;
    let mut b = pair(
        &temp.path().join("b"),
        "synthetic-password",
        &second,
        &scope,
    )?;
    exchange(&mut b, &second, &scope)?;
    a.put("entry", "row", row["rev"].as_str(), &ledger("6.00"), None)?;
    b.put("entry", "row", row["rev"].as_str(), &ledger("7.00"), None)?;
    b.rename_notebook("春日", "四季", folder["rev"].as_str().unwrap())?;
    b.create_notebook("空白")?;
    let text = "isolated-content".repeat(15_000);
    a.put(
        "secret-note",
        "note",
        None,
        &json!({"body":text}),
        Some("other-password"),
    )?;
    b.put("new-entry", "row", None, &ledger("2.00"), None)?;
    exchange(&mut a, &first, &scope)?;
    exchange(&mut b, &second, &scope)?;
    exchange(&mut a, &first, &scope)?;

    let third = server.client(&bucket, &server.secret)?;
    let mut c = pair(&temp.path().join("c"), "synthetic-password", &third, &scope)?;
    exchange(&mut c, &third, &scope)?;
    for device in [&a, &b, &c] {
        assert_eq!(device.pending_count()?, 0);
        assert_eq!(device.get("daily", None)?["path"], "四季/日记");
        let notebooks = device.list_kind("notebook")?;
        assert_eq!(notebooks.len(), 2);
        assert!(notebooks.iter().any(|n| n["path"] == "空白"));
        assert!(
            notebooks
                .iter()
                .any(|n| n["path"] == "四季" && n["id"] == folder["id"])
        );
        assert_eq!(device.conflicts()?.len(), 1);
        assert_eq!(device.get("new-entry", None)?["amount"], "2.00");
        ensure!(device.get("secret-note", None).is_err());
        ensure!(device.get("secret-note", Some("other-password"))?["body"] == text);
    }
    fixture.stop()
}
