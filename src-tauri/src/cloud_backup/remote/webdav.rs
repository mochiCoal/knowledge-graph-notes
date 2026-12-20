#![allow(dead_code)]

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use chrono::{DateTime, Utc};
use quick_xml::Reader;
use quick_xml::events::Event;
use uuid::Uuid;

use super::layout;
use super::{
    CLOUD_CONFLICT_ERROR, CLOUD_PATH_INVALID_ERROR, CLOUD_TIMEOUT_ERROR, CLOUD_UNREACHABLE_ERROR,
    ReadSeek, RemoteEntry, RemoteStorage, SNAPSHOT_NOT_FOUND_ERROR, map_http_status,
};
use crate::cloud_backup::config::validate_webdav_endpoint;
use crate::models::cloud_backup::CloudBackupConnectionTestResult;

const PROPFIND_RESPONSE_LIMIT_BYTES: usize = 2 * 1024 * 1024;
const INLINE_UPLOAD_LIMIT_BYTES: usize = 256 * 1024;
const IO_BUFFER_SIZE: usize = 64 * 1024;
const PROPFIND_BODY: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#;

fn validation_error(message: impl AsRef<str>) -> String {
    format!("VALIDATION_FAILED: 参数不合法：{}", message.as_ref())
}

fn redirect_error() -> String {
    "CLOUD_PATH_INVALID: WebDAV 地址发生重定向，请检查配置的完整目录地址".to_string()
}

fn map_remote_status(status: u16) -> String {
    if (300..400).contains(&status) {
        redirect_error()
    } else {
        map_http_status(status)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteHttpError {
    Timeout,
    Dns,
    Tls,
    Network,
    Protocol,
}

impl RemoteHttpError {
    fn map_to_user_error(self) -> String {
        match self {
            RemoteHttpError::Timeout => CLOUD_TIMEOUT_ERROR.to_string(),
            RemoteHttpError::Dns
            | RemoteHttpError::Tls
            | RemoteHttpError::Network
            | RemoteHttpError::Protocol => CLOUD_UNREACHABLE_ERROR.to_string(),
        }
    }
}

fn map_ureq_error(error: ureq::Error) -> RemoteHttpError {
    match error {
        ureq::Error::Timeout(_) => RemoteHttpError::Timeout,
        ureq::Error::HostNotFound => RemoteHttpError::Dns,
        ureq::Error::Tls(_) => RemoteHttpError::Tls,
        ureq::Error::Protocol(_) => RemoteHttpError::Protocol,
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => RemoteHttpError::Network,
        _ => RemoteHttpError::Network,
    }
}

pub(crate) trait RemoteResponseBody {
    fn read_chunk(&mut self, buffer: &mut [u8]) -> Result<usize, RemoteHttpError>;
}

struct UreqResponseBody {
    reader: ureq::BodyReader<'static>,
}

impl RemoteResponseBody for UreqResponseBody {
    fn read_chunk(&mut self, buffer: &mut [u8]) -> Result<usize, RemoteHttpError> {
        match self.reader.read(buffer) {
            Ok(read) => Ok(read),
            Err(error) => match error.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
                    Err(RemoteHttpError::Timeout)
                }
                _ => Err(RemoteHttpError::Network),
            },
        }
    }
}

pub(crate) enum RemoteHttpBody<'a> {
    Empty,
    Bytes(&'a [u8]),
    File(&'a File),
}

impl fmt::Debug for RemoteHttpBody<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RemoteHttpBody::Empty => formatter.write_str("Empty"),
            RemoteHttpBody::Bytes(_) => formatter.write_str("Bytes(<redacted>)"),
            RemoteHttpBody::File(_) => formatter.write_str("File(<redacted>)"),
        }
    }
}

fn is_sensitive_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "destination"
    )
}

fn redacted_url(url: &str) -> String {
    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    let Some((scheme, rest)) = without_query.split_once("://") else {
        return "<redacted>".to_string();
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = authority.rsplit_once('@').map(|(_, host)| host).unwrap_or(authority);
    let path = &rest[authority_end..];
    format!("{scheme}://{host}{path}")
}

pub(crate) struct RemoteHttpRequest<'a> {
    pub method: &'a str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: RemoteHttpBody<'a>,
    pub timeout_ms: u64,
}

impl fmt::Debug for RemoteHttpRequest<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if is_sensitive_header(name) {
                    (name.clone(), "<redacted>".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        formatter
            .debug_struct("RemoteHttpRequest")
            .field("method", &self.method)
            .field("url", &redacted_url(&self.url))
            .field("headers", &headers)
            .field("body", &self.body)
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

pub(crate) struct RemoteHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn RemoteResponseBody>,
}

impl fmt::Debug for RemoteHttpResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteHttpResponse")
            .field("status", &self.status)
            .field("header_count", &self.headers.len())
            .field("body", &"<stream>")
            .finish()
    }
}

pub(crate) trait RemoteHttpTransport: Send + Sync {
    fn send(&self, request: RemoteHttpRequest<'_>) -> Result<RemoteHttpResponse, RemoteHttpError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct UreqRemoteHttpTransport;

impl UreqRemoteHttpTransport {
    pub(crate) fn new() -> Self {
        Self
    }

    fn build_agent(timeout_ms: u64) -> ureq::Agent {
        let tls_config = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .timeout_global(Some(Duration::from_millis(timeout_ms.max(1))))
            .tls_config(tls_config)
            .build();
        ureq::Agent::new_with_config(config)
    }
}

impl RemoteHttpTransport for UreqRemoteHttpTransport {
    fn send(&self, request: RemoteHttpRequest<'_>) -> Result<RemoteHttpResponse, RemoteHttpError> {
        let RemoteHttpRequest {
            method,
            url,
            headers,
            body,
            timeout_ms,
        } = request;
        let agent = Self::build_agent(timeout_ms);
        let method = ureq::http::Method::from_bytes(method.as_bytes())
            .map_err(|_| RemoteHttpError::Protocol)?;
        let mut builder = ureq::http::Request::builder().method(method).uri(url.as_str());
        for (name, value) in &headers {
            let header_name = ureq::http::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| RemoteHttpError::Protocol)?;
            let header_value = ureq::http::header::HeaderValue::from_str(value)
                .map_err(|_| RemoteHttpError::Protocol)?;
            builder = builder.header(header_name, header_value);
        }
        let response = match body {
            RemoteHttpBody::Empty => {
                let request = builder
                    .body(())
                    .map_err(|_| RemoteHttpError::Protocol)?;
                agent.run(request)
            }
            RemoteHttpBody::Bytes(bytes) => {
                let request = builder
                    .body(bytes.to_vec())
                    .map_err(|_| RemoteHttpError::Protocol)?;
                agent.run(request)
            }
            RemoteHttpBody::File(file) => {
                let request = builder
                    .body(file)
                    .map_err(|_| RemoteHttpError::Protocol)?;
                agent.run(request)
            }
        }
        .map_err(map_ureq_error)?;
        let status = response.status().as_u16();
        let response_headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    value.to_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        let reader = response.into_body().into_reader();
        Ok(RemoteHttpResponse {
            status,
            headers: response_headers,
            body: Box::new(UreqResponseBody { reader }),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveOutcome {
    Moved,
    Unsupported,
    DestinationExists,
}

pub(crate) struct WebDavRemoteStorage {
    base_url: String,
    query_suffix: String,
    username: String,
    password: String,
    allow_insecure_http: bool,
    timeout_ms: u64,
    transport: Arc<dyn RemoteHttpTransport>,
    move_supported: AtomicBool,
}

impl fmt::Debug for WebDavRemoteStorage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebDavRemoteStorage")
            .field("endpoint", &"<redacted>")
            .field("username", &"<redacted>")
            .field("password", &"<redacted>")
            .field("allow_insecure_http", &self.allow_insecure_http)
            .field("timeout_ms", &self.timeout_ms)
            .field("move_supported", &self.move_supported.load(Ordering::SeqCst))
            .finish()
    }
}

fn validate_credentials(username: Option<&str>, password: &str) -> Result<String, String> {
    let username = username
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| validation_error("WebDAV 用户名不能为空"))?;
    if username
        .chars()
        .any(|ch| ch.is_control() || ch == ':')
    {
        return Err(validation_error("WebDAV 用户名包含非法字符"));
    }
    if password.is_empty() {
        return Err(validation_error("WebDAV 密码不能为空"));
    }
    if password.chars().any(char::is_control) {
        return Err(validation_error("WebDAV 密码包含非法字符"));
    }
    Ok(username.to_string())
}

fn normalize_webdav_endpoint(endpoint: &str) -> (String, String) {
    let without_fragment = endpoint.split('#').next().unwrap_or(endpoint);
    let (base, query_suffix) = match without_fragment.split_once('?') {
        Some((base, query)) => (base, format!("?{query}")),
        None => (without_fragment, String::new()),
    };
    (base.trim_end_matches('/').to_string(), query_suffix)
}

impl WebDavRemoteStorage {
    pub(crate) fn new(
        endpoint: &str,
        username: Option<&str>,
        password: &str,
        allow_insecure_http: bool,
        timeout_ms: u64,
    ) -> Result<Self, String> {
        Self::with_transport(
            endpoint,
            username,
            password,
            allow_insecure_http,
            timeout_ms,
            Arc::new(UreqRemoteHttpTransport::new()),
        )
    }

    pub(crate) fn with_transport(
        endpoint: &str,
        username: Option<&str>,
        password: &str,
        allow_insecure_http: bool,
        timeout_ms: u64,
        transport: Arc<dyn RemoteHttpTransport>,
    ) -> Result<Self, String> {
        let endpoint = validate_webdav_endpoint(endpoint, allow_insecure_http)?;
        let username = validate_credentials(username, password)?;
        if timeout_ms == 0 {
            return Err(validation_error("WebDAV 请求超时时间无效"));
        }
        let (base_url, query_suffix) = normalize_webdav_endpoint(&endpoint);
        Ok(Self {
            base_url,
            query_suffix,
            username,
            password: password.to_string(),
            allow_insecure_http,
            timeout_ms,
            transport,
            move_supported: AtomicBool::new(true),
        })
    }

    fn authorization_header(&self) -> String {
        let raw = format!("{}:{}", self.username, self.password);
        format!("Basic {}", BASE64_STANDARD.encode(raw.as_bytes()))
    }

    fn endpoint_authority(&self) -> &str {
        let Some((_, rest)) = self.base_url.split_once("://") else {
            return "";
        };
        let end = rest.find('/').unwrap_or(rest.len());
        &rest[..end]
    }

    fn endpoint_path(&self) -> &str {
        let Some((_, rest)) = self.base_url.split_once("://") else {
            return "";
        };
        match rest.find('/') {
            Some(index) => &rest[index..],
            None => "",
        }
    }

    fn url_for(&self, key: &str, trailing_slash: bool) -> Result<String, String> {
        if !key.is_empty() {
            layout::validate_remote_key(key)?;
        }
        let mut url = String::with_capacity(self.base_url.len() + key.len() + 8);
        url.push_str(&self.base_url);
        url.push('/');
        if !key.is_empty() {
            url.push_str(key);
            if trailing_slash {
                url.push('/');
            }
        }
        url.push_str(&self.query_suffix);
        Ok(url)
    }

    fn send(
        &self,
        method: &str,
        url: String,
        mut headers: Vec<(String, String)>,
        body: RemoteHttpBody<'_>,
    ) -> Result<RemoteHttpResponse, String> {
        headers.insert(0, ("Authorization".to_string(), self.authorization_header()));
        let request = RemoteHttpRequest {
            method,
            url,
            headers,
            body,
            timeout_ms: self.timeout_ms,
        };
        self.transport
            .send(request)
            .map_err(RemoteHttpError::map_to_user_error)
    }

    fn ensure_prefix(&self, prefix: &str) -> Result<(), String> {
        if prefix.is_empty() {
            return Ok(());
        }
        layout::validate_remote_key(prefix)?;
        let mut current = String::new();
        for segment in prefix.split('/') {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            let url = self.url_for(&current, false)?;
            let response = self.send("MKCOL", url, Vec::new(), RemoteHttpBody::Empty)?;
            match response.status {
                200..=299 | 405 => {}
                status if (300..400).contains(&status) => return Err(redirect_error()),
                status => return Err(map_http_status(status)),
            }
        }
        Ok(())
    }

    fn ensure_parent(&self, key: &str) -> Result<(), String> {
        match key.rsplit_once('/') {
            Some((parent, _)) if !parent.is_empty() => self.ensure_prefix(parent),
            _ => Ok(()),
        }
    }

    fn put_bytes_direct(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let url = self.url_for(key, false)?;
        let headers = vec![(
            "Content-Type".to_string(),
            "application/octet-stream".to_string(),
        )];
        let response = self.send(
            "PUT",
            url,
            headers,
            RemoteHttpBody::Bytes(bytes),
        )?;
        if (200..300).contains(&response.status) {
            Ok(())
        } else if (300..400).contains(&response.status) {
            Err(redirect_error())
        } else {
            Err(map_http_status(response.status))
        }
    }

    fn put_prepared(&self, key: &str, upload: &mut PreparedUpload) -> Result<(), String> {
        let url = self.url_for(key, false)?;
        let headers = vec![(
            "Content-Type".to_string(),
            "application/octet-stream".to_string(),
        )];
        let body = upload.as_body()?;
        let response = self.send("PUT", url, headers, body)?;
        if (200..300).contains(&response.status) {
            Ok(())
        } else if (300..400).contains(&response.status) {
            Err(redirect_error())
        } else {
            Err(map_http_status(response.status))
        }
    }

    fn move_key(&self, from_key: &str, to_key: &str) -> Result<MoveOutcome, String> {
        let from_url = self.url_for(from_key, false)?;
        let to_url = self.url_for(to_key, false)?;
        let headers = vec![
            ("Destination".to_string(), to_url),
            ("Overwrite".to_string(), "T".to_string()),
        ];
        let response = self.send("MOVE", from_url, headers, RemoteHttpBody::Empty)?;
        match response.status {
            200..=299 => Ok(MoveOutcome::Moved),
            404 => Err(SNAPSHOT_NOT_FOUND_ERROR.to_string()),
            405 | 501 => Ok(MoveOutcome::Unsupported),
            409 | 412 => Ok(MoveOutcome::DestinationExists),
            status if (300..400).contains(&status) => Err(redirect_error()),
            status => Err(map_http_status(status)),
        }
    }

    fn parse_href_to_key(&self, href: &str) -> Option<String> {
        let href = href.trim();
        if href.is_empty() {
            return None;
        }
        let path = if let Some(rest) = href
            .strip_prefix("http://")
            .or_else(|| href.strip_prefix("https://"))
        {
            let authority_end = rest.find('/').unwrap_or(rest.len());
            let authority = &rest[..authority_end];
            if !authority.eq_ignore_ascii_case(self.endpoint_authority()) {
                return None;
            }
            if authority_end == rest.len() {
                "/"
            } else {
                &rest[authority_end..]
            }
        } else if href.starts_with('/') {
            href
        } else {
            return None;
        };
        let path = path.split(['?', '#']).next().unwrap_or(path);
        let base_path = self.endpoint_path();
        let remainder = if base_path.is_empty() {
            path
        } else if path == base_path {
            return Some(String::new());
        } else {
            let Some(rest) = path.strip_prefix(base_path) else {
                return None;
            };
            if !rest.starts_with('/') {
                return None;
            }
            rest
        };
        let trimmed = remainder.trim_matches('/');
        if trimmed.is_empty() {
            return Some(String::new());
        }
        let mut encoded_segments = Vec::new();
        for raw_segment in trimmed.split('/') {
            if raw_segment.is_empty() {
                return None;
            }
            let decoded = percent_decode_strict(raw_segment)?;
            let encoded = layout::encode_segment(&decoded).ok()?;
            encoded_segments.push(encoded);
        }
        Some(encoded_segments.join("/"))
    }

    fn propfind_entries(
        &self,
        prefix: &str,
        depth: &str,
        missing_as_empty: bool,
    ) -> Result<Vec<RemoteEntry>, String> {
        let url = self.url_for(prefix, true)?;
        let headers = vec![
            ("Depth".to_string(), depth.to_string()),
            (
                "Content-Type".to_string(),
                "application/xml; charset=utf-8".to_string(),
            ),
        ];
        let mut response = self.send(
            "PROPFIND",
            url,
            headers,
            RemoteHttpBody::Bytes(PROPFIND_BODY),
        )?;
        if response.status == 404 && missing_as_empty {
            return Ok(Vec::new());
        }
        if response.status != 207 {
            if (300..400).contains(&response.status) {
                return Err(redirect_error());
            }
            return Err(map_http_status(response.status));
        }
        let xml_bytes = read_limited_response_body(&mut response, PROPFIND_RESPONSE_LIMIT_BYTES)?;
        let xml = String::from_utf8(xml_bytes)
            .map_err(|_| CLOUD_UNREACHABLE_ERROR.to_string())?;
        let parsed = parse_propfind_responses(&xml)?;
        let mut entries = Vec::new();
        for item in parsed {
            let Some(key) = self.parse_href_to_key(&item.href) else {
                continue;
            };
            if key.is_empty() || key == prefix {
                continue;
            }
            let child_key = if prefix.is_empty() {
                if key.contains('/') {
                    continue;
                }
                key.clone()
            } else {
                let Some(rest) = key
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_prefix('/'))
                else {
                    continue;
                };
                if rest.is_empty() || rest.contains('/') {
                    continue;
                }
                key.clone()
            };
            entries.push(RemoteEntry {
                key: child_key,
                is_dir: item.collection,
                size_bytes: if item.collection {
                    0
                } else {
                    item.content_length.unwrap_or(0)
                },
                modified_at: item.modified_at,
            });
        }
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        entries.dedup_by(|left, right| left.key == right.key);
        Ok(entries)
    }

    fn probe_root(&self) -> Result<(), String> {
        let _ = self.propfind_entries("", "1", false)?;
        Ok(())
    }

    fn run_connection_test(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<CloudBackupConnectionTestResult, String> {
        let started = Instant::now();
        if app_prefix.is_empty() {
            return Err(validation_error("WebDAV 应用目录不能为空"));
        }
        layout::validate_remote_key(app_prefix)?;
        if device_prefix.is_empty() {
            return Err(validation_error("WebDAV 设备目录不能为空"));
        }
        layout::validate_remote_key(device_prefix)?;

        self.probe_root()?;
        self.ensure_prefix(app_prefix)?;

        let test_key = format!(
            "{}/connection-test-{}.tmp",
            app_prefix.trim_end_matches('/'),
            Uuid::new_v4().simple()
        );
        layout::validate_remote_key(&test_key)?;
        let payload = Uuid::new_v4().as_bytes().to_vec();
        self.put_bytes_direct(&test_key, &payload)?;
        let verify_result = (|| -> Result<(), String> {
            let mut downloaded = Vec::new();
            self.read_to_writer(&test_key, &mut downloaded)?;
            if downloaded != payload {
                return Err("CLOUD_CONFLICT: 远端写入校验失败，请稍后重试".to_string());
            }
            Ok(())
        })();
        let cleanup_result = self.delete(&test_key);
        verify_result?;
        cleanup_result?;
        let latency_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        Ok(CloudBackupConnectionTestResult {
            ok: true,
            latency_ms,
            message: "连接正常".to_string(),
        })
    }
}

impl RemoteStorage for WebDavRemoteStorage {
    fn create_dir_all(&self, prefix: &str) -> Result<(), String> {
        self.ensure_prefix(prefix)
    }

    fn write_file(&self, key: &str, reader: &mut dyn Read) -> Result<(), String> {
        layout::validate_remote_key(key)?;
        self.ensure_parent(key)?;
        let mut upload = PreparedUpload::from_reader(reader)?;
        self.put_prepared(key, &mut upload)
    }

    fn write_bytes(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        layout::validate_remote_key(key)?;
        self.ensure_parent(key)?;
        self.put_bytes_direct(key, bytes)
    }

    fn write_atomic(&self, key: &str, reader: &mut dyn ReadSeek) -> Result<(), String> {
        layout::validate_remote_key(key)?;
        self.ensure_parent(key)?;
        let mut upload = PreparedUpload::from_reader(reader)?;
        if !self.move_supported.load(Ordering::SeqCst) {
            return self.put_prepared(key, &mut upload);
        }
        let tmp_key = format!("{key}.tmp");
        self.put_prepared(&tmp_key, &mut upload)?;
        match self.move_key(&tmp_key, key) {
            Ok(MoveOutcome::Moved) => Ok(()),
            Ok(MoveOutcome::Unsupported) => {
                self.move_supported.store(false, Ordering::SeqCst);
                let _ = self.delete(&tmp_key);
                self.put_prepared(key, &mut upload)
            }
            Ok(MoveOutcome::DestinationExists) => {
                // 坚果云忽略 Overwrite: T 并以 409 拒绝覆盖，退化为直接 PUT 覆盖
                let _ = self.delete(&tmp_key);
                self.put_prepared(key, &mut upload)
            }
            Err(error) => {
                let _ = self.delete(&tmp_key);
                Err(error)
            }
        }
    }

    fn read_to_writer(&self, key: &str, writer: &mut dyn Write) -> Result<u64, String> {
        layout::validate_remote_key(key)?;
        let url = self.url_for(key, false)?;
        let mut response = self.send("GET", url, Vec::new(), RemoteHttpBody::Empty)?;
        match response.status {
            200..=299 => {}
            404 => return Err(SNAPSHOT_NOT_FOUND_ERROR.to_string()),
            status if (300..400).contains(&status) => return Err(redirect_error()),
            status => return Err(map_http_status(status)),
        }
        let mut buffer = [0_u8; IO_BUFFER_SIZE];
        let mut total = 0_u64;
        loop {
            let read = response
                .body
                .read_chunk(&mut buffer)
                .map_err(RemoteHttpError::map_to_user_error)?;
            if read == 0 {
                break;
            }
            writer
                .write_all(&buffer[..read])
                .map_err(|_| CLOUD_PATH_INVALID_ERROR.to_string())?;
            total = total.saturating_add(read as u64);
        }
        Ok(total)
    }

    fn list(&self, prefix: &str) -> Result<Vec<RemoteEntry>, String> {
        self.propfind_entries(prefix, "1", true)
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        layout::validate_remote_key(key)?;
        let url = self.url_for(key, false)?;
        let response = self.send("DELETE", url, Vec::new(), RemoteHttpBody::Empty)?;
        match response.status {
            200..=299 | 404 => Ok(()),
            status if (300..400).contains(&status) => Err(redirect_error()),
            status => Err(map_http_status(status)),
        }
    }

    fn rename(&self, from_key: &str, to_key: &str) -> Result<(), String> {
        layout::validate_remote_key(from_key)?;
        layout::validate_remote_key(to_key)?;
        if from_key == to_key {
            return Ok(());
        }
        match self.move_key(from_key, to_key)? {
            MoveOutcome::Moved => Ok(()),
            MoveOutcome::Unsupported => Err(map_http_status(405)),
            MoveOutcome::DestinationExists => Err(CLOUD_CONFLICT_ERROR.to_string()),
        }
    }

    fn supports_atomic_move(&self) -> Result<bool, String> {
        Ok(self.move_supported.load(Ordering::SeqCst))
    }

    fn test_connection(
        &self,
        app_prefix: &str,
        device_prefix: &str,
    ) -> Result<CloudBackupConnectionTestResult, String> {
        self.run_connection_test(app_prefix, device_prefix)
    }
}

pub(crate) fn test_webdav_connection(
    endpoint: &str,
    username: Option<&str>,
    password: &str,
    allow_insecure_http: bool,
    timeout_ms: u64,
    remote_path: &str,
    device_id: &str,
) -> Result<CloudBackupConnectionTestResult, String> {
    let storage = WebDavRemoteStorage::new(
        endpoint,
        username,
        password,
        allow_insecure_http,
        timeout_ms,
    )?;
    test_webdav_connection_with_storage(&storage, remote_path, device_id)
}

pub(crate) fn test_webdav_connection_with_transport(
    endpoint: &str,
    username: Option<&str>,
    password: &str,
    allow_insecure_http: bool,
    timeout_ms: u64,
    remote_path: &str,
    device_id: &str,
    transport: Arc<dyn RemoteHttpTransport>,
) -> Result<CloudBackupConnectionTestResult, String> {
    let storage = WebDavRemoteStorage::with_transport(
        endpoint,
        username,
        password,
        allow_insecure_http,
        timeout_ms,
        transport,
    )?;
    test_webdav_connection_with_storage(&storage, remote_path, device_id)
}

fn test_webdav_connection_with_storage(
    storage: &WebDavRemoteStorage,
    remote_path: &str,
    device_id: &str,
) -> Result<CloudBackupConnectionTestResult, String> {
    let app_prefix = layout::remote_app_prefix(remote_path)?;
    let device_prefix = layout::device_prefix(remote_path, device_id)?;
    storage.run_connection_test(&app_prefix, &device_prefix)
}

fn read_limited_response_body(
    response: &mut RemoteHttpResponse,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; IO_BUFFER_SIZE];
    loop {
        let read = response
            .body
            .read_chunk(&mut buffer)
            .map_err(RemoteHttpError::map_to_user_error)?;
        if read == 0 {
            break;
        }
        if bytes.len().saturating_add(read) > limit {
            return Err(CLOUD_UNREACHABLE_ERROR.to_string());
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    Ok(bytes)
}

enum UploadPayload {
    Bytes(Vec<u8>),
    TempFile { file: File, path: PathBuf },
}

struct PreparedUpload {
    payload: UploadPayload,
}

impl PreparedUpload {
    fn from_reader(reader: &mut dyn Read) -> Result<Self, String> {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; IO_BUFFER_SIZE];
        loop {
            let read = reader
                .read(&mut chunk)
                .map_err(|_| validation_error("读取上传数据失败"))?;
            if read == 0 {
                return Ok(Self {
                    payload: UploadPayload::Bytes(buffer),
                });
            }
            if buffer.len().saturating_add(read) <= INLINE_UPLOAD_LIMIT_BYTES {
                buffer.extend_from_slice(&chunk[..read]);
                continue;
            }
            let (mut file, path) = create_temp_upload_file()?;
            let temp_result = (|| -> io::Result<()> {
                file.write_all(&buffer)?;
                file.write_all(&chunk[..read])?;
                loop {
                    let read = reader.read(&mut chunk)?;
                    if read == 0 {
                        break;
                    }
                    file.write_all(&chunk[..read])?;
                }
                file.flush()?;
                file.seek(SeekFrom::Start(0))?;
                Ok(())
            })();
            if let Err(error) = temp_result {
                let _ = fs::remove_file(&path);
                return Err(validation_error(format!(
                    "读取上传数据失败（{}）",
                    error.kind()
                )));
            }
            return Ok(Self {
                payload: UploadPayload::TempFile { file, path },
            });
        }
    }

    fn as_body(&mut self) -> Result<RemoteHttpBody<'_>, String> {
        match &mut self.payload {
            UploadPayload::Bytes(bytes) => Ok(RemoteHttpBody::Bytes(bytes.as_slice())),
            UploadPayload::TempFile { file, .. } => {
                file.seek(SeekFrom::Start(0))
                    .map_err(|_| validation_error("读取上传数据失败"))?;
                Ok(RemoteHttpBody::File(file))
            }
        }
    }
}

impl Drop for PreparedUpload {
    fn drop(&mut self) {
        if let UploadPayload::TempFile { path, .. } = &self.payload {
            let _ = fs::remove_file(path);
        }
    }
}

fn create_temp_upload_file() -> Result<(File, PathBuf), String> {
    let path = std::env::temp_dir().join(format!(
        "kgn-webdav-upload-{}.tmp",
        Uuid::new_v4().simple()
    ));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|_| validation_error("无法创建上传临时文件"))?;
    Ok((file, path))
}

fn percent_decode_strict(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let high = hex_value(bytes[index + 1])?;
            let low = hex_value(bytes[index + 2])?;
            output.push(high * 16 + low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Default)]
struct ParsedPropStat {
    collection: bool,
    content_length: Option<u64>,
    modified_at: Option<DateTime<Utc>>,
    status_code: Option<u16>,
}

#[derive(Default)]
struct ResponseBuilder {
    href: String,
    propstats: Vec<ParsedPropStat>,
}

struct ParsedPropfindResponse {
    href: String,
    collection: bool,
    content_length: Option<u64>,
    modified_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Href,
    ContentLength,
    LastModified,
    PropStatus,
}

struct Capture {
    kind: CaptureKind,
    element: String,
    text: String,
}

fn local_name(raw: &str) -> String {
    raw.to_ascii_lowercase()
}

fn resolve_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ if name.starts_with('#') => {
            if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else {
                name.strip_prefix('#')
                    .and_then(|dec| dec.parse::<u32>().ok())
                    .and_then(char::from_u32)
            }
        }
        _ => None,
    }
}

fn parse_status_code(raw: &str) -> Option<u16> {
    raw.split_whitespace()
        .find_map(|token| token.parse::<u16>().ok())
}

fn parse_webdav_date(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    let normalized = match trimmed.strip_suffix(" GMT") {
        Some(base) => format!("{base} +0000"),
        None => trimmed.to_string(),
    };
    DateTime::parse_from_rfc2822(&normalized)
        .ok()
        .or_else(|| DateTime::parse_from_rfc3339(trimmed).ok())
        .map(|value| value.with_timezone(&Utc))
}

fn capture_kind_for_start(
    local: &str,
    stack: &[String],
    in_response: bool,
    in_propstat: bool,
) -> Option<CaptureKind> {
    if local == "href"
        && in_response
        && stack.last().map(String::as_str) == Some("response")
    {
        return Some(CaptureKind::Href);
    }
    if in_propstat && stack.iter().any(|name| name == "prop") {
        return match local {
            "getcontentlength" => Some(CaptureKind::ContentLength),
            "getlastmodified" => Some(CaptureKind::LastModified),
            _ => None,
        };
    }
    if local == "status"
        && in_propstat
        && !stack.iter().any(|name| name == "prop")
    {
        return Some(CaptureKind::PropStatus);
    }
    None
}

fn parse_propfind_responses(xml: &str) -> Result<Vec<ParsedPropfindResponse>, String> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<String> = Vec::new();
    let mut responses = Vec::new();
    let mut current_response: Option<ResponseBuilder> = None;
    let mut current_propstat: Option<ParsedPropStat> = None;
    let mut capture: Option<Capture> = None;

    loop {
        let event = reader
            .read_event()
            .map_err(|_| CLOUD_UNREACHABLE_ERROR.to_string())?;
        match event {
            Event::Start(start) => {
                let local = local_name(start.local_name().as_ref());
                let parent = stack.last().cloned();
                if local == "response" {
                    current_response = Some(ResponseBuilder::default());
                    current_propstat = None;
                    capture = None;
                } else if local == "propstat" {
                    current_propstat = Some(ParsedPropStat::default());
                } else if local == "collection"
                    && parent.as_deref() == Some("resourcetype")
                    && let Some(propstat) = current_propstat.as_mut()
                {
                    propstat.collection = true;
                }
                if let Some(kind) = capture_kind_for_start(
                    &local,
                    &stack,
                    current_response.is_some(),
                    current_propstat.is_some(),
                ) {
                    capture = Some(Capture {
                        kind,
                        element: local.clone(),
                        text: String::new(),
                    });
                }
                stack.push(local);
            }
            Event::Empty(start) => {
                let local = local_name(start.local_name().as_ref());
                let parent = stack.last().cloned();
                if local == "collection"
                    && parent.as_deref() == Some("resourcetype")
                    && let Some(propstat) = current_propstat.as_mut()
                {
                    propstat.collection = true;
                }
            }
            Event::Text(text) => {
                if let Some(capture) = capture.as_mut() {
                    let value: &str = &text;
                    capture.text.push_str(value);
                }
            }
            Event::CData(text) => {
                if let Some(capture) = capture.as_mut() {
                    let value: &str = &text;
                    capture.text.push_str(value);
                }
            }
            Event::GeneralRef(entity) => {
                if let Some(capture) = capture.as_mut() {
                    let name: &str = entity.as_ref();
                    let Some(character) = resolve_entity(name) else {
                        return Err(CLOUD_UNREACHABLE_ERROR.to_string());
                    };
                    capture.text.push(character);
                }
            }
            Event::End(end) => {
                let local = local_name(end.local_name().as_ref());
                stack.pop();
                if capture
                    .as_ref()
                    .is_some_and(|current| current.element == local)
                    && let Some(finished) = capture.take()
                {
                    let value = finished.text.trim().to_string();
                    match finished.kind {
                        CaptureKind::Href => {
                            if let Some(response) = current_response.as_mut() {
                                response.href = value;
                            }
                        }
                        CaptureKind::ContentLength => {
                            if let Some(propstat) = current_propstat.as_mut() {
                                propstat.content_length = value.parse::<u64>().ok();
                            }
                        }
                        CaptureKind::LastModified => {
                            if let Some(propstat) = current_propstat.as_mut() {
                                propstat.modified_at = parse_webdav_date(&value);
                            }
                        }
                        CaptureKind::PropStatus => {
                            if let Some(propstat) = current_propstat.as_mut() {
                                propstat.status_code = parse_status_code(&value);
                            }
                        }
                    }
                }
                if local == "propstat" {
                    if let Some(propstat) = current_propstat.take()
                        && let Some(response) = current_response.as_mut()
                    {
                        response.propstats.push(propstat);
                    }
                } else if local == "response" {
                    let Some(response) = current_response.take() else {
                        return Err(CLOUD_UNREACHABLE_ERROR.to_string());
                    };
                    if response.href.trim().is_empty() {
                        return Err(CLOUD_UNREACHABLE_ERROR.to_string());
                    }
                    let mut collection = false;
                    let mut content_length = None;
                    let mut modified_at = None;
                    for propstat in response.propstats {
                        let acceptable = propstat
                            .status_code
                            .map(|code| (200..300).contains(&code))
                            .unwrap_or(true);
                        if !acceptable {
                            continue;
                        }
                        if propstat.collection {
                            collection = true;
                        }
                        if content_length.is_none() {
                            content_length = propstat.content_length;
                        }
                        if modified_at.is_none() {
                            modified_at = propstat.modified_at;
                        }
                    }
                    responses.push(ParsedPropfindResponse {
                        href: response.href,
                        collection,
                        content_length,
                        modified_at,
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() || current_response.is_some() || current_propstat.is_some() {
        return Err(CLOUD_UNREACHABLE_ERROR.to_string());
    }
    Ok(responses)
}
