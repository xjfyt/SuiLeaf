//! 仅接收密文和协议探测包，在普通工作线程执行签名 HTTPS 请求。
//! 接口仅允许有大小限制的读取与条件写入，禁止列目录、无条件覆盖和删除。
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, anyhow, bail, ensure};
use aws_credential_types::Credentials;
use aws_sigv4::http_request::{
    PayloadChecksumKind, PercentEncodingMode, SignableBody, SignableRequest, SigningSettings,
    UriPathNormalizationMode, sign,
};
use aws_sigv4::sign::v4;
use reqwest::blocking::{Client, Request, Response};
use reqwest::header::{ETAG, HeaderValue};
use reqwest::{Method, StatusCode, Url};
use serde_json::Value;

use crate::{Issue, Object, Remote};

const ATTEMPTS: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(20);
const NAMESPACE: &str = "suileaf-v1";

pub(crate) struct S3<'a> {
    cancel: &'a AtomicBool,
    client: Client,
    base: Url,
    prefix_bytes: usize,
    region: String,
    credentials: Credentials,
}

fn field<'a>(config: &'a Value, key: &str) -> Result<&'a str> {
    config[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("S3 missing or invalid field {key}"))
}

// Reject unsafe inputs before URL parsing can normalize them into other keys.
fn valid_path(path: &str) -> bool {
    path.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    })
}

fn valid_bucket(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name.parse::<std::net::Ipv4Addr>().is_err()
        && name.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn base_url(config: &Value) -> Result<(Url, usize)> {
    let endpoint = field(config, "endpoint")?;
    let authority = endpoint.strip_prefix("https://").unwrap_or_default();
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    ensure!(
        !authority.is_empty()
            && authority.len() <= 1024
            && authority
                .bytes()
                .all(|b| b.is_ascii_graphic() && !b"/?#@%\\".contains(&b)),
        "S3 endpoint must be an HTTPS origin without path, credentials or query"
    );
    let mut url = Url::parse(endpoint).map_err(|_| anyhow!("S3 invalid endpoint"))?;
    ensure!(
        url.has_host() && url.port() != Some(0),
        "S3 invalid host or port"
    );

    let bucket = field(config, "bucket")?;
    let prefix = field(config, "prefix")?;
    ensure!(valid_bucket(bucket), "S3 invalid bucket");
    ensure!(
        prefix.len() <= 512 && valid_path(prefix),
        "S3 invalid dedicated prefix"
    );
    let path_style = config
        .get("pathStyle")
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| anyhow!("S3 pathStyle must be boolean"))
        })
        .transpose()?
        .unwrap_or(true);
    let path = format!("{prefix}/{NAMESPACE}/");
    if path_style {
        url.set_path(&format!("/{bucket}/{path}"));
    } else {
        let domain = url
            .domain()
            .ok_or_else(|| anyhow!("S3 virtual hosting requires a domain"))?;
        let host = format!("{bucket}.{domain}");
        url.set_host(Some(&host))
            .map_err(|_| anyhow!("S3 invalid virtual host"))?;
        url.set_path(&format!("/{path}"));
    }
    Ok((url, path.len()))
}

// Never turn an untrusted server value into a wildcard or list precondition.
fn valid_etag(tag: &str) -> bool {
    (3..=512).contains(&tag.len())
        && tag.starts_with('"')
        && tag.ends_with('"')
        && tag.as_bytes()[1..tag.len() - 1]
            .iter()
            .all(|b| b.is_ascii_graphic() && *b != b'"')
}

#[derive(Clone, Copy)]
enum Operation<'a> {
    Read,
    Write(&'a [u8], Option<&'a str>),
}

impl<'a> S3<'a> {
    pub(crate) fn namespace(&self) -> &[u8] {
        self.base.as_str().as_bytes()
    }

    /// 只验证参数，不发出请求。错误中不返回配置值。
    fn parameters(config: &Value) -> Result<(Url, usize, String, Credentials)> {
        let (base, prefix_bytes) = base_url(config)?;
        let region = match config.get("region") {
            Some(_) => field(config, "region")?,
            None => "us-east-1",
        };
        ensure!(
            region.len() <= 128
                && region
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "S3 invalid region"
        );
        let access = field(config, "accessKey")?;
        let secret = field(config, "secretKey")?;
        ensure!(
            access.len() <= 256
                && access
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && secret.len() <= 4096
                && secret.bytes().all(|b| b.is_ascii_graphic()),
            "S3 invalid credentials"
        );
        let credentials = Credentials::new(access, secret, None, None, "SuiLeaf");
        Ok((base, prefix_bytes, region.to_string(), credentials))
    }

    pub(crate) fn validate(config: &Value) -> Result<()> {
        Self::parameters(config).map(|_| ())
    }

    pub(crate) fn new(config: &Value) -> Result<Self> {
        Self::with_cancel(config, &crate::NEVER_CANCELLED)
    }

    pub(crate) fn with_cancel(config: &Value, cancel: &'a AtomicBool) -> Result<Self> {
        let (base, prefix_bytes, region, credentials) = Self::parameters(config)?;
        let client = Client::builder()
            .https_only(true)
            .use_rustls_tls()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| anyhow!("S3 TLS initialization failed"))?;
        Ok(Self {
            client,
            base,
            prefix_bytes,
            region,
            cancel,
            credentials,
        })
    }

    fn signed(&self, key: &str, operation: Operation<'_>, now: SystemTime) -> Result<Request> {
        ensure!(
            key.len() <= 1024 - self.prefix_bytes && valid_path(key),
            "S3 invalid object key"
        );
        let url = self
            .base
            .join(key)
            .map_err(|_| anyhow!("S3 invalid object URL"))?;
        ensure!(
            url.as_str().starts_with(self.base.as_str()),
            "S3 object outside prefix"
        );
        let (method, data, condition) = match operation {
            Operation::Read => (Method::GET, &[][..], None),
            Operation::Write(data, None) => (Method::PUT, data, Some(("if-none-match", "*"))),
            Operation::Write(data, Some(tag)) => {
                ensure!(valid_etag(tag), "S3 invalid ETag");
                (Method::PUT, data, Some(("if-match", tag)))
            }
        };
        let identity = self.credentials.clone().into();
        let mut settings = SigningSettings::default();
        settings.percent_encoding_mode = PercentEncodingMode::Single;
        settings.uri_path_normalization_mode = UriPathNormalizationMode::Disabled;
        settings.payload_checksum_kind = PayloadChecksumKind::XAmzSha256;
        let params = v4::SigningParams::builder()
            .identity(&identity)
            .region(&self.region)
            .name("s3")
            .time(now)
            .settings(settings)
            .build()
            .map_err(|_| anyhow!("S3 invalid signing parameters"))?
            .into();
        let message = SignableRequest::new(
            method.as_str(),
            url.as_str(),
            condition.into_iter(),
            SignableBody::Bytes(data),
        )
        .map_err(|_| anyhow!("S3 invalid signing input"))?;
        let (instructions, _) = sign(message, &params)
            .map_err(|_| anyhow!("S3 signing failed"))?
            .into_parts();

        let mut builder = self.client.request(method, url);
        if let Some((header, value)) = condition {
            builder = builder.header(header, value).body(data.to_vec());
        }
        let (headers, query) = instructions.into_parts();
        ensure!(query.is_empty(), "S3 expected header signing");
        for header in headers {
            let mut value = HeaderValue::from_str(header.value())
                .map_err(|_| anyhow!("S3 invalid signature header"))?;
            value.set_sensitive(true);
            builder = builder.header(header.name(), value);
        }
        builder
            .build()
            .map_err(|_| anyhow!("S3 request preparation failed"))
    }

    // 超时发生时服务端可能已经提交。本层重试沿用原条件，冲突后由协议层重读校验。
    fn execute<T>(
        &self,
        key: &str,
        operation: Operation<'_>,
        accept: impl Fn(Response, Instant) -> Result<T>,
    ) -> Result<T> {
        for attempt in 0..ATTEMPTS {
            self.active()?;
            let request = self.signed(key, operation, SystemTime::now())?;
            let start = Instant::now();
            let response = self.client.execute(request);
            self.active()?;
            let error = match response {
                Ok(response)
                    if matches!(
                        response.status(),
                        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
                    ) =>
                {
                    bail!(Issue::Access)
                }
                Ok(response) if retryable(response.status()) => {
                    anyhow!("S3 temporary HTTP error {}", response.status().as_u16())
                }
                Ok(response) => match accept(response, start) {
                    Err(error) if error.is::<io::Error>() => error,
                    result => return result,
                },
                Err(e) if e.is_timeout() => anyhow!(Issue::Timeout),
                Err(_) => anyhow!("S3 secure network request failed"),
            };
            if attempt + 1 == ATTEMPTS {
                return Err(error);
            }
            thread::sleep(Duration::from_millis(200 << attempt));
        }
        unreachable!("positive fixed attempts")
    }
}

fn retryable(code: StatusCode) -> bool {
    code.is_server_error()
        || matches!(
            code,
            StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS
        )
}

fn read_bounded(mut reader: impl Read, limit: usize, start: Instant) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        if start.elapsed() >= TIMEOUT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "S3 read timed out").into());
        }
        let n = reader
            .read(&mut buffer)
            .map_err(|_| io::Error::other("S3 response interrupted"))?;
        if n == 0 {
            return Ok(result);
        }
        ensure!(n <= limit - result.len(), "S3 object exceeds size limit");
        result.extend_from_slice(&buffer[..n]);
    }
}

impl Remote for S3<'_> {
    fn active(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire), Issue::Cancel);
        Ok(())
    }

    fn get(&self, key: &str, limit: usize) -> Result<Option<Object>> {
        self.execute(key, Operation::Read, |response, start| {
            match response.status() {
                StatusCode::NOT_FOUND => return Ok(None),
                StatusCode::OK => {}
                code => bail!("S3 GET failed (HTTP {})", code.as_u16()),
            }
            let mut tags = response.headers().get_all(ETAG).iter();
            let etag = tags
                .next()
                .and_then(|h| h.to_str().ok())
                .filter(|s| valid_etag(s))
                .ok_or_else(|| anyhow!("S3 response lacks a strong ETag"))?
                .to_owned();
            ensure!(tags.next().is_none(), "S3 ambiguous ETag");
            let reported = response.content_length();
            ensure!(
                reported.is_none_or(|n| n <= limit as u64),
                "S3 object exceeds size limit"
            );
            let bytes = read_bounded(response, limit, start)?;
            ensure!(
                reported.is_none_or(|n| n == bytes.len() as u64),
                "S3 incomplete object"
            );
            Ok(Some(Object { bytes, etag }))
        })
    }

    fn put(&self, key: &str, bytes: &[u8], etag: Option<&str>) -> Result<bool> {
        self.execute(
            key,
            Operation::Write(bytes, etag),
            |response, _| match response.status() {
                StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT => Ok(true),
                StatusCode::CONFLICT | StatusCode::PRECONDITION_FAILED => Ok(false),
                code => bail!("S3 PUT failed (HTTP {})", code.as_u16()),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{AUTHORIZATION, IF_MATCH, IF_NONE_MATCH};
    use serde_json::json;

    // Build and inspect the final signed request without sending it.
    fn config() -> Value {
        json!({
            "endpoint":"https://storage.invalid:9443/",
            "bucket":"test-vault",
            "prefix":"alpha/v2",
            "region":"auto",
            "accessKey":"fake-access",
            "secretKey":"fake-secret"
        })
    }

    #[test]
    fn validates_origin_and_scope_before_signing() {
        let mut cfg = config();
        for bad in [
            "http://storage.invalid",
            "https://user@storage.invalid",
            "https://storage.invalid:0",
            "https://storage.invalid?x",
            "https://storage.invalid/#x",
            "https://storage.invalid/a/../",
            "https://storage.invalid\\@foreign.invalid",
            "https:///storage.invalid",
        ] {
            cfg["endpoint"] = json!(bad);
            assert!(base_url(&cfg).is_err());
        }
        let mut cfg = config();
        for bad in ["", "X", "a..b", "-bad", "a.b-", "1.2.3.4", "bad/bucket"] {
            cfg["bucket"] = json!(bad);
            assert!(base_url(&cfg).is_err());
        }
        let mut cfg = config();
        for bad in [
            "",
            "/",
            "x/",
            "/x",
            "a/./b",
            "../b",
            "%2e%2e",
            "a//b",
            "x\\z",
            "x?y",
            "x#z",
            "https:test",
        ] {
            cfg["prefix"] = json!(bad);
            assert!(base_url(&cfg).is_err());
            assert!(!valid_path(bad));
        }
    }

    #[test]
    fn read_uses_bucket_host_and_signed_empty_body() -> Result<()> {
        let mut cfg = config();
        cfg["pathStyle"] = json!(false);
        let s3 = S3::new(&cfg)?;
        let req = s3.signed("head", Operation::Read, SystemTime::UNIX_EPOCH)?;
        assert_eq!(
            req.url().as_str(),
            "https://test-vault.storage.invalid:9443/alpha/v2/suileaf-v1/head"
        );
        assert_eq!(req.method(), Method::GET);
        assert_eq!(
            req.headers()["x-amz-content-sha256"],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(req.headers()[AUTHORIZATION].is_sensitive());
        assert!(!req.headers().contains_key(IF_MATCH));
        assert!(!req.headers().contains_key(IF_NONE_MATCH));
        Ok(())
    }

    #[test]
    fn write_conditions_are_signed_and_preserve_strong_etags() -> Result<()> {
        let s3 = S3::new(&config())?;
        let at = SystemTime::UNIX_EPOCH;
        let first = s3.signed("op/a", Operation::Write(b"cipher", None), at)?;
        assert_eq!(
            first.url().as_str(),
            "https://storage.invalid:9443/test-vault/alpha/v2/suileaf-v1/op/a"
        );
        assert_eq!(first.method(), Method::PUT);
        assert_eq!(first.headers()[IF_NONE_MATCH], "*");
        let auth = first.headers()[AUTHORIZATION].to_str()?;
        assert!(auth.contains("if-none-match") && auth.contains("/auto/s3/aws4_request"));
        let tag = r#""multipart-42""#;
        let next = s3.signed("op/a", Operation::Write(b"cipher", Some(tag)), at)?;
        assert_eq!(next.headers()[IF_MATCH], tag);
        assert!(next.headers()[AUTHORIZATION].to_str()?.contains("if-match"));
        assert!(!next.headers().contains_key(IF_NONE_MATCH));
        for unsafe_value in ["*", "bare", r#"W/"weak""#, r#""a","b""#, "\"x\r\n\""] {
            assert!(
                s3.signed("op/a", Operation::Write(&[], Some(unsafe_value)), at)
                    .is_err()
            );
        }
        assert!(s3.signed("../head", Operation::Read, at).is_err());
        assert!(s3.signed(&"x".repeat(1024), Operation::Read, at).is_err());
        Ok(())
    }

    #[test]
    fn limits_unknown_length_bodies_and_backs_off_only_on_transient_status() -> Result<()> {
        assert_eq!(read_bounded(&b"abc"[..], 3, Instant::now())?, b"abc");
        assert!(read_bounded(&b"abc"[..], 2, Instant::now()).is_err());
        for status in [408, 429, 500, 503] {
            assert!(retryable(StatusCode::from_u16(status)?));
        }
        for status in [301, 403, 404, 409, 412] {
            assert!(!retryable(StatusCode::from_u16(status)?));
        }
        Ok(())
    }
}

#[cfg(test)]
mod loopback;

#[cfg(test)]
mod rustfs;
