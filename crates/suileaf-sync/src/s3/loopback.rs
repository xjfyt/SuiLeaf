//! Local-only wire fixture. Production configuration cannot select HTTP,
//! custom clients or fixture credentials. No environment proxies or DNS.
use super::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

fn accept(listener: &TcpListener) -> Result<TcpStream> {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        match listener.accept() {
            Ok((stream, peer)) => {
                ensure!(peer.ip().is_loopback(), "unexpected peer");
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                stream.set_write_timeout(Some(Duration::from_secs(3)))?;
                return Ok(stream);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(err) => return Err(err.into()),
        }
    }
    bail!("fixture did not receive request")
}

fn respond(listener: &TcpListener, method: &str, condition: &str, response: &str) -> Result<()> {
    let mut stream = accept(listener)?;
    let mut request = BufReader::new((&mut stream).take(16384));
    let mut line = String::new();
    request.read_line(&mut line)?;
    ensure!(line == format!("{method} /test-bucket/protocol/suileaf-v1/head HTTP/1.1\r\n"));
    let mut headers = std::collections::BTreeMap::new();
    loop {
        line.clear();
        ensure!(request.read_line(&mut line)? > 0);
        if line == "\r\n" {
            break;
        }
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| anyhow!("invalid wire header"))?;
        ensure!(
            headers
                .insert(key.to_ascii_lowercase(), value.trim().to_owned())
                .is_none()
        );
    }
    ensure!(headers["authorization"].starts_with("AWS4-HMAC-SHA256 "));
    let size = headers
        .get("content-length")
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(0);
    ensure!(size <= 32);
    let mut body = vec![0; size];
    request.read_exact(&mut body)?;
    ensure!(headers["x-amz-content-sha256"] == format!("{:x}", Sha256::digest(&body)));
    if method == "PUT" {
        let header = if condition == "*" {
            "if-none-match"
        } else {
            "if-match"
        };
        ensure!(headers[header] == condition && headers["authorization"].contains(header));
        ensure!(body == b"opaque-frame");
    } else {
        ensure!(body.is_empty());
    }
    write!(stream, "HTTP/1.1 {response}")?;
    stream.flush()?;
    Ok(())
}

#[test]
fn signed_transport_retries_with_the_original_precondition_and_classifies_errors() -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let mut transport = S3::new(&json!({
        "endpoint":"https://fixture.invalid",
        "bucket":"test-bucket",
        "prefix":"protocol",
        "accessKey":"fixture-access",
        "secretKey":"fixture-secret"
    }))?;
    transport
        .base
        .set_host(Some("127.0.0.1"))
        .map_err(|_| anyhow!("fixture host"))?;
    transport
        .base
        .set_scheme("http")
        .map_err(|_| anyhow!("fixture scheme"))?;
    transport
        .base
        .set_port(Some(address.port()))
        .map_err(|_| anyhow!("fixture port"))?;
    transport.client = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(3))
        .build()?;
    let server = thread::spawn(move || -> Result<()> {
        for (method, condition, response) in [
            (
                "PUT",
                "*",
                "503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
            (
                "PUT",
                "*",
                "200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
            (
                "GET",
                "",
                "200 OK\r\nETag: \"generation-a\"\r\nContent-Length: 12\r\nConnection: close\r\n\r\nopaque-frame",
            ),
            (
                "PUT",
                "\"generation-a\"",
                "412 Stale\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
            (
                "GET",
                "",
                "404 Missing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
            (
                "GET",
                "",
                "403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ),
        ] {
            respond(&listener, method, condition, response)?;
        }
        Ok(())
    });
    assert!(transport.put("head", b"opaque-frame", None)?);
    let got = transport.require("head", 12)?;
    assert_eq!(got.bytes, b"opaque-frame");
    assert_eq!(got.etag, "\"generation-a\"");
    assert!(!transport.put("head", b"opaque-frame", Some(&got.etag))?);
    assert!(transport.get("head", 12)?.is_none());
    let denied = transport
        .get("head", 12)
        .err()
        .ok_or_else(|| anyhow!("expected access failure"))?;
    assert!(crate::failure_message(&denied).contains("拒绝访问"));
    server.join().map_err(|_| anyhow!("fixture stopped"))??;
    Ok(())
}
