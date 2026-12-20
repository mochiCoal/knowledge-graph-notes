use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};

use super::layout;
use super::webdav::{
    RemoteHttpBody, RemoteHttpError, RemoteHttpRequest, RemoteHttpTransport, RemoteHttpResponse,
    RemoteResponseBody, WebDavRemoteStorage, test_webdav_connection,
    test_webdav_connection_with_transport,
};
use super::{RemoteStorage, SNAPSHOT_NOT_FOUND_ERROR};
use uuid::Uuid;

fn fixed_last_modified() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

struct CursorResponseBody {
    cursor: Cursor<Vec<u8>>,
    max_chunk: usize,
}

impl RemoteResponseBody for CursorResponseBody {
    fn read_chunk(&mut self, buffer: &mut [u8]) -> Result<usize, RemoteHttpError> {
        let limit = buffer.len().min(self.max_chunk.max(1));
        Ok(self.cursor.read(&mut buffer[..limit]).unwrap_or(0))
    }
}

#[derive(Clone)]
struct ScriptedResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    max_chunk: usize,
}

impl ScriptedResponse {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
            max_chunk: 64 * 1024,
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    fn with_max_chunk(mut self, max_chunk: usize) -> Self {
        self.max_chunk = max_chunk.max(1);
        self
    }
}

impl fmt::Debug for ScriptedResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScriptedResponse")
            .field("status", &self.status)
            .field("header_count", &self.headers.len())
            .field("body_len", &self.body.len())
            .finish()
    }
}

#[derive(Clone)]
struct RecordedRemoteRequest {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    timeout_ms: u64,
}

impl RecordedRemoteRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Debug for RecordedRemoteRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(String, String)> = self
            .headers
            .iter()
            .map(|(name, value)| {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
                ) {
                    (name.clone(), "<redacted>".to_string())
                } else {
                    (name.clone(), value.clone())
                }
            })
            .collect();
        formatter
            .debug_struct("RecordedRemoteRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &headers)
            .field("body", &"<redacted>")
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

type ScriptedHandler = Arc<
    dyn Fn(&RecordedRemoteRequest) -> Result<ScriptedResponse, RemoteHttpError> + Send + Sync,
>;

struct ScriptedState {
    queue: VecDeque<Result<ScriptedResponse, RemoteHttpError>>,
    requests: Vec<RecordedRemoteRequest>,
    handler: Option<ScriptedHandler>,
}

struct ScriptedRemoteHttpTransport {
    state: Mutex<ScriptedState>,
}

impl ScriptedRemoteHttpTransport {
    fn new() -> Self {
        Self {
            state: Mutex::new(ScriptedState {
                queue: VecDeque::new(),
                requests: Vec::new(),
                handler: None,
            }),
        }
    }

    fn with_handler(
        handler: impl Fn(&RecordedRemoteRequest) -> Result<ScriptedResponse, RemoteHttpError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            state: Mutex::new(ScriptedState {
                queue: VecDeque::new(),
                requests: Vec::new(),
                handler: Some(Arc::new(handler)),
            }),
        }
    }

    fn push_response(&self, response: ScriptedResponse) {
        self.state
            .lock()
            .unwrap()
            .queue
            .push_back(Ok(response));
    }

    fn push_status(&self, status: u16) {
        self.push_response(ScriptedResponse::new(status, Vec::new()));
    }

    fn push_error(&self, error: RemoteHttpError) {
        self.state.lock().unwrap().queue.push_back(Err(error));
    }

    fn requests(&self) -> Vec<RecordedRemoteRequest> {
        self.state.lock().unwrap().requests.clone()
    }

    fn calls(&self) -> usize {
        self.state.lock().unwrap().requests.len()
    }
}

impl RemoteHttpTransport for ScriptedRemoteHttpTransport {
    fn send(&self, request: RemoteHttpRequest<'_>) -> Result<RemoteHttpResponse, RemoteHttpError> {
        let RemoteHttpRequest {
            method,
            url,
            headers,
            body,
            timeout_ms,
        } = request;
        let body_bytes = match body {
            RemoteHttpBody::Empty => Vec::new(),
            RemoteHttpBody::Bytes(bytes) => bytes.to_vec(),
            RemoteHttpBody::File(file) => {
                let mut cloned = file.try_clone().map_err(|_| RemoteHttpError::Network)?;
                cloned
                    .seek(SeekFrom::Start(0))
                    .map_err(|_| RemoteHttpError::Network)?;
                let mut bytes = Vec::new();
                cloned
                    .read_to_end(&mut bytes)
                    .map_err(|_| RemoteHttpError::Network)?;
                bytes
            }
        };
        let recorded = RecordedRemoteRequest {
            method: method.to_string(),
            url,
            headers,
            body: body_bytes,
            timeout_ms,
        };
        let handler = {
            let mut state = self.state.lock().unwrap();
            state.requests.push(recorded.clone());
            state.handler.clone()
        };
        let scripted = match handler {
            Some(handler) => handler(&recorded)?,
            None => {
                let mut state = self.state.lock().unwrap();
                match state.queue.pop_front() {
                    Some(Ok(response)) => response,
                    Some(Err(error)) => return Err(error),
                    None => return Err(RemoteHttpError::Network),
                }
            }
        };
        Ok(RemoteHttpResponse {
            status: scripted.status,
            headers: scripted.headers,
            body: Box::new(CursorResponseBody {
                cursor: Cursor::new(scripted.body),
                max_chunk: scripted.max_chunk,
            }),
        })
    }
}

fn adapter(transport: Arc<ScriptedRemoteHttpTransport>) -> WebDavRemoteStorage {
    WebDavRemoteStorage::with_transport(
        "https://dav.example.com/dav/",
        Some("alice"),
        "app-password-secret",
        false,
        2_000,
        transport,
    )
    .unwrap()
}

const FAKE_MODIFIED: &str = "Wed, 01 Jan 2025 00:00:00 GMT";

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn push_xml_response(
    xml: &mut String,
    href: &str,
    is_dir: bool,
    file_size: Option<u64>,
) -> Result<(), RemoteHttpError> {
    xml.push_str("<D:response><D:href>");
    xml.push_str(&xml_escape(href));
    xml.push_str("</D:href><D:propstat><D:prop>");
    if is_dir {
        xml.push_str("<D:resourcetype><D:collection/></D:resourcetype>");
    } else {
        xml.push_str("<D:resourcetype/>");
        if let Some(size) = file_size {
            xml.push_str(&format!("<D:getcontentlength>{size}</D:getcontentlength>"));
        }
        xml.push_str(&format!("<D:getlastmodified>{FAKE_MODIFIED}</D:getlastmodified>"));
    }
    xml.push_str("</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>");
    Ok(())
}

fn key_from_url(raw_url: &str) -> String {
    let after_scheme = raw_url.split_once("://").map(|(_, rest)| rest).unwrap_or(raw_url);
    let path = match after_scheme.find('/') {
        Some(index) => &after_scheme[index..],
        None => "/",
    };
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let path = path.strip_prefix("/dav").unwrap_or(path);
    path.trim_matches('/').to_string()
}

struct FakeWebDavState {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    unsupported_move: bool,
    force_status: Option<(String, u16)>,
}

impl Default for FakeWebDavState {
    fn default() -> Self {
        Self {
            dirs: BTreeSet::new(),
            files: BTreeMap::new(),
            unsupported_move: false,
            force_status: None,
        }
    }
}

impl FakeWebDavState {
    fn handle(
        &mut self,
        request: &RecordedRemoteRequest,
    ) -> Result<ScriptedResponse, RemoteHttpError> {
        if let Some((method, status)) = &self.force_status
            && method == &request.method
        {
            return Ok(ScriptedResponse::new(*status, Vec::new()));
        }
        match request.method.as_str() {
            "MKCOL" => {
                let key = key_from_url(&request.url);
                if key.is_empty()
                    || self.dirs.contains(&key)
                    || self.files.contains_key(&key)
                {
                    return Ok(ScriptedResponse::new(405, Vec::new()));
                }
                self.dirs.insert(key);
                Ok(ScriptedResponse::new(201, Vec::new()))
            }
            "PUT" => {
                let key = key_from_url(&request.url);
                if key.is_empty() {
                    return Ok(ScriptedResponse::new(400, Vec::new()));
                }
                self.files.insert(key, request.body.clone());
                Ok(ScriptedResponse::new(201, Vec::new()))
            }
            "GET" => {
                let key = key_from_url(&request.url);
                match self.files.get(&key) {
                    Some(bytes) => Ok(ScriptedResponse::new(200, bytes.clone())),
                    None => Ok(ScriptedResponse::new(404, Vec::new())),
                }
            }
            "DELETE" => {
                let key = key_from_url(&request.url);
                if self.files.remove(&key).is_some() {
                    Ok(ScriptedResponse::new(204, Vec::new()))
                } else if self.dirs.remove(&key) {
                    Ok(ScriptedResponse::new(204, Vec::new()))
                } else {
                    Ok(ScriptedResponse::new(404, Vec::new()))
                }
            }
            "MOVE" => {
                if self.unsupported_move {
                    return Ok(ScriptedResponse::new(405, Vec::new()));
                }
                let from = key_from_url(&request.url);
                let Some(destination) = request.header("Destination") else {
                    return Ok(ScriptedResponse::new(400, Vec::new()));
                };
                let to = key_from_url(destination);
                let Some(body) = self.files.remove(&from) else {
                    return Ok(ScriptedResponse::new(404, Vec::new()));
                };
                self.files.insert(to, body);
                Ok(ScriptedResponse::new(201, Vec::new()))
            }
            "PROPFIND" => {
                let prefix = key_from_url(&request.url);
                if !prefix.is_empty()
                    && !self.dirs.contains(&prefix)
                    && !self.files.contains_key(&prefix)
                {
                    return Ok(ScriptedResponse::new(404, Vec::new()));
                }
                let depth = request.header("Depth").unwrap_or("1");
                let mut xml = String::from(
                    r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">"#,
                );
                let root = prefix.is_empty();
                let is_dir = root || self.dirs.contains(&prefix);
                let self_href = if root {
                    "/dav/".to_string()
                } else if is_dir {
                    format!("/dav/{prefix}/")
                } else {
                    format!("/dav/{prefix}")
                };
                let self_size = self.files.get(&prefix).map(|bytes| bytes.len() as u64);
                push_xml_response(&mut xml, &self_href, is_dir, self_size)?;
                if depth != "0" {
                    let child_prefix = if prefix.is_empty() {
                        String::new()
                    } else {
                        format!("{prefix}/")
                    };
                    for dir in &self.dirs {
                        if let Some(rest) = dir.strip_prefix(&child_prefix)
                            && !rest.is_empty()
                            && !rest.contains('/')
                        {
                            push_xml_response(
                                &mut xml,
                                &format!("/dav/{dir}/"),
                                true,
                                None,
                            )?;
                        }
                    }
                    for (file, bytes) in &self.files {
                        if let Some(rest) = file.strip_prefix(&child_prefix)
                            && !rest.is_empty()
                            && !rest.contains('/')
                        {
                            push_xml_response(
                                &mut xml,
                                &format!("/dav/{file}"),
                                false,
                                Some(bytes.len() as u64),
                            )?;
                        }
                    }
                }
                xml.push_str("</D:multistatus>");
                Ok(ScriptedResponse::new(207, xml.into_bytes()))
            }
            _ => Ok(ScriptedResponse::new(405, Vec::new())),
        }
    }
}

fn fake_storage(
    endpoint: &str,
    username: Option<&str>,
    password: &str,
    allow_insecure_http: bool,
) -> (
    WebDavRemoteStorage,
    Arc<Mutex<FakeWebDavState>>,
    Arc<ScriptedRemoteHttpTransport>,
) {
    let state = Arc::new(Mutex::new(FakeWebDavState::default()));
    let handler_state = state.clone();
    let transport = Arc::new(ScriptedRemoteHttpTransport::with_handler(move |request| {
        handler_state.lock().unwrap().handle(request)
    }));
    let storage = WebDavRemoteStorage::with_transport(
        endpoint,
        username,
        password,
        allow_insecure_http,
        2_000,
        transport.clone(),
    )
    .unwrap();
    (storage, state, transport)
}

#[test]
fn webdav_validation_enforces_transport_security_and_redacts_debug() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    let secret_password = "P@ssw0rd-should-not-leak";
    let secret_username = "sensitive-user";

    let rejected = [
        ("ftp://dav.example.com/dav", false),
        ("https://user:pass@dav.example.com/dav", false),
        ("https://dav.example.com/dav?token=abc", false),
        ("http://192.168.1.20/dav", false),
        ("", false),
    ];
    for (endpoint, allow_insecure) in rejected {
        let result = WebDavRemoteStorage::with_transport(
            endpoint,
            Some(secret_username),
            secret_password,
            allow_insecure,
            2_000,
            transport.clone(),
        );
        assert!(result.is_err(), "endpoint should be rejected: {endpoint}");
        let error = result.err().unwrap();
        assert!(error.starts_with("VALIDATION_FAILED:"));
        assert!(!error.contains(secret_password));
        assert!(!error.contains(secret_username));
        assert!(!error.contains("Basic"));
    }
    assert_eq!(transport.calls(), 0);

    assert!(
        WebDavRemoteStorage::with_transport(
            "http://localhost:8080/dav",
            Some(secret_username),
            secret_password,
            false,
            2_000,
            transport.clone(),
        )
        .is_ok()
    );
    assert!(
        WebDavRemoteStorage::with_transport(
            "http://127.0.0.1:8080/dav",
            Some(secret_username),
            secret_password,
            false,
            2_000,
            transport.clone(),
        )
        .is_ok()
    );
    assert!(
        WebDavRemoteStorage::with_transport(
            "http://[::1]:8080/dav",
            Some(secret_username),
            secret_password,
            false,
            2_000,
            transport.clone(),
        )
        .is_ok()
    );
    assert!(
        WebDavRemoteStorage::with_transport(
            "http://192.168.1.20/dav",
            Some(secret_username),
            secret_password,
            true,
            2_000,
            transport.clone(),
        )
        .is_ok()
    );

    for (username, password) in [
        (None, secret_password),
        (Some(""), secret_password),
        (Some("user\nname"), secret_password),
        (Some(secret_username), ""),
        (Some(secret_username), "pass\r\nword"),
    ] {
        let result = WebDavRemoteStorage::with_transport(
            "https://dav.example.com/dav",
            username,
            password,
            false,
            2_000,
            transport.clone(),
        );
        assert!(result.is_err());
        let error = result.err().unwrap();
        assert!(!error.contains(secret_password));
        assert!(!error.contains("pass\r\nword"));
    }

    let storage = WebDavRemoteStorage::with_transport(
        "https://dav.example.com/dav",
        Some(secret_username),
        secret_password,
        false,
        2_000,
        transport.clone(),
    )
    .unwrap();
    let debug = format!("{storage:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains(secret_username));
    assert!(!debug.contains(secret_password));
    assert!(!debug.contains("Basic"));
    assert!(!debug.contains("dav.example.com"));

    let request = RemoteHttpRequest {
        method: "GET",
        url: format!("https://user:{secret_password}@dav.example.com/dav?token=abc"),
        headers: vec![
            (
                "Authorization".to_string(),
                format!("Basic {secret_password}"),
            ),
            ("Depth".to_string(), "1".to_string()),
        ],
        body: RemoteHttpBody::Bytes(b"sensitive-body".as_slice()),
        timeout_ms: 2_000,
    };
    let request_debug = format!("{request:?}");
    assert!(request_debug.contains("<redacted>"));
    assert!(request_debug.contains("Depth"));
    assert!(!request_debug.contains(secret_password));
    assert!(!request_debug.contains("token=abc"));
    assert!(!request_debug.contains("sensitive-body"));
}

#[test]
fn webdav_maps_status_codes_timeout_and_transport_errors() {
    let cases: &[(u16, &str)] = &[
        (401, "CLOUD_AUTH_FAILED:"),
        (403, "CLOUD_AUTH_FAILED:"),
        (404, "CLOUD_PATH_INVALID:"),
        (409, "CLOUD_CONFLICT:"),
        (423, "CLOUD_LOCKED:"),
        (429, "CLOUD_RATE_LIMITED:"),
        (408, "CLOUD_TIMEOUT:"),
        (507, "CLOUD_QUOTA_EXCEEDED:"),
        (500, "CLOUD_UNREACHABLE:"),
        (503, "CLOUD_UNREACHABLE:"),
        (302, "CLOUD_PATH_INVALID:"),
    ];
    for (status, expected) in cases {
        let transport = Arc::new(ScriptedRemoteHttpTransport::new());
        transport.push_status(*status);
        let storage = adapter(transport.clone());
        let error = storage.create_dir_all("app").unwrap_err();
        assert!(
            error.starts_with(expected),
            "status {status} mapped to {error}, expected {expected}"
        );
        assert_eq!(transport.calls(), 1);
    }

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(405);
    let storage = adapter(transport.clone());
    storage.create_dir_all("app").unwrap();
    assert_eq!(transport.calls(), 1);

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(404);
    let storage = adapter(transport.clone());
    let mut downloaded = Vec::new();
    let error = storage
        .read_to_writer("app/file.db.age", &mut downloaded)
        .unwrap_err();
    assert!(error.starts_with("SNAPSHOT_NOT_FOUND:"));

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(404);
    let storage = adapter(transport.clone());
    storage.delete("app/missing.db.age").unwrap();

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(404);
    let storage = adapter(transport.clone());
    assert!(storage.list("app/missing").unwrap().is_empty());

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(507);
    let storage = adapter(transport.clone());
    let error = storage.write_bytes("app/file.db.age", b"x").unwrap_err();
    assert!(error.starts_with("CLOUD_QUOTA_EXCEEDED:"));
    assert_eq!(transport.calls(), 1);

    for error_kind in [
        RemoteHttpError::Timeout,
        RemoteHttpError::Dns,
        RemoteHttpError::Tls,
        RemoteHttpError::Network,
        RemoteHttpError::Protocol,
    ] {
        let transport = Arc::new(ScriptedRemoteHttpTransport::new());
        transport.push_error(error_kind);
        let storage = adapter(transport.clone());
        let error = storage.create_dir_all("app").unwrap_err();
        if error_kind == RemoteHttpError::Timeout {
            assert!(error.starts_with("CLOUD_TIMEOUT:"));
        } else {
            assert!(error.starts_with("CLOUD_UNREACHABLE:"));
        }
    }

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(401);
    let storage = adapter(transport.clone());
    let error = storage.create_dir_all("app").unwrap_err();
    assert!(error.starts_with("CLOUD_AUTH_FAILED:"));
    assert!(!error.contains("app-password-secret"));
    assert!(!error.contains("alice"));
    assert!(!error.contains("Basic"));
    assert!(!error.contains("dav.example.com"));
    let debug = format!("{:?}", transport.requests()[0]);
    assert!(!debug.contains("app-password-secret"));
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("Basic"));
}

#[test]
fn webdav_rejects_redirects_without_following_or_leaking_auth() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_response(
        ScriptedResponse::new(302, Vec::new()).with_header(
            "Location",
            "https://evil.example/steal",
        ),
    );
    transport.push_status(200);
    let storage = adapter(transport.clone());
    let error = storage.create_dir_all("app").unwrap_err();
    assert!(error.starts_with("CLOUD_PATH_INVALID:"));
    assert!(!error.contains("evil.example"));
    assert!(!error.contains("Location"));
    assert_eq!(transport.calls(), 1);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].header("Authorization").is_some());
    assert!(!requests[0].url.contains("evil.example"));
}

#[test]
fn webdav_atomic_write_uses_tmp_then_move() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(201);
    transport.push_status(201);
    transport.push_status(201);
    let storage = adapter(transport.clone());
    let mut cursor = Cursor::new(b"atomic-payload".as_slice());
    storage.write_atomic("app/file.db.age", &mut cursor).unwrap();
    assert!(storage.supports_atomic_move().unwrap());
    let requests = transport.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].method, "MKCOL");
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(
        requests[1].url,
        "https://dav.example.com/dav/app/file.db.age.tmp"
    );
    assert_eq!(requests[1].body, b"atomic-payload".to_vec());
    assert_eq!(requests[2].method, "MOVE");
    assert_eq!(requests[2].url, requests[1].url);
    assert_eq!(
        requests[2].header("Destination"),
        Some("https://dav.example.com/dav/app/file.db.age")
    );
    assert_eq!(requests[2].header("Overwrite"), Some("T"));
    let expected_auth = format!(
        "Basic {}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            "alice:app-password-secret"
        )
    );
    assert_eq!(requests[0].header("Authorization"), Some(expected_auth.as_str()));
    assert_eq!(requests[1].header("Authorization"), Some(expected_auth.as_str()));
    assert_eq!(requests[2].header("Authorization"), Some(expected_auth.as_str()));
}

#[test]
fn webdav_atomic_write_falls_back_to_direct_put_when_move_unsupported() {
    for unsupported_status in [405_u16, 501_u16] {
        let transport = Arc::new(ScriptedRemoteHttpTransport::new());
        transport.push_status(201);
        transport.push_status(201);
        transport.push_status(unsupported_status);
        transport.push_status(204);
        transport.push_status(201);
        let storage = adapter(transport.clone());
        let mut cursor = Cursor::new(b"fallback-payload".as_slice());
        storage.write_atomic("app/file.db.age", &mut cursor).unwrap();
        assert!(!storage.supports_atomic_move().unwrap());
        let requests = transport.requests();
        assert_eq!(
            requests
                .iter()
                .map(|request| request.method.as_str())
                .collect::<Vec<_>>(),
            vec!["MKCOL", "PUT", "MOVE", "DELETE", "PUT"]
        );
        assert_eq!(
            requests[1].url,
            "https://dav.example.com/dav/app/file.db.age.tmp"
        );
        assert_eq!(requests[2].url, requests[1].url);
        assert_eq!(requests[3].url, requests[1].url);
        assert_eq!(
            requests[4].url,
            "https://dav.example.com/dav/app/file.db.age"
        );
        assert_eq!(requests[1].body, b"fallback-payload".to_vec());
        assert_eq!(requests[4].body, b"fallback-payload".to_vec());

        transport.push_status(201);
        transport.push_status(201);
        let mut second = Cursor::new(b"second-payload".as_slice());
        storage.write_atomic("app/file.db.age", &mut second).unwrap();
        let requests = transport.requests();
        assert_eq!(requests.len(), 7);
        assert_eq!(requests[5].method, "MKCOL");
        assert_eq!(requests[6].method, "PUT");
        assert_eq!(
            requests[6].url,
            "https://dav.example.com/dav/app/file.db.age"
        );
        assert_eq!(requests[6].body, b"second-payload".to_vec());
    }
}

#[test]
fn webdav_atomic_write_falls_back_to_direct_put_when_move_refuses_overwrite() {
    for conflict_status in [409_u16, 412_u16] {
        let transport = Arc::new(ScriptedRemoteHttpTransport::new());
        transport.push_status(201);
        transport.push_status(201);
        transport.push_status(conflict_status);
        transport.push_status(204);
        transport.push_status(204);
        let storage = adapter(transport.clone());
        let mut cursor = Cursor::new(b"overwrite-payload".as_slice());
        storage.write_atomic("app/manifest.json", &mut cursor).unwrap();
        assert!(storage.supports_atomic_move().unwrap());
        let requests = transport.requests();
        assert_eq!(
            requests
                .iter()
                .map(|request| request.method.as_str())
                .collect::<Vec<_>>(),
            vec!["MKCOL", "PUT", "MOVE", "DELETE", "PUT"]
        );
        assert_eq!(
            requests[1].url,
            "https://dav.example.com/dav/app/manifest.json.tmp"
        );
        assert_eq!(
            requests[3].url,
            "https://dav.example.com/dav/app/manifest.json.tmp"
        );
        assert_eq!(
            requests[4].url,
            "https://dav.example.com/dav/app/manifest.json"
        );
        assert_eq!(requests[4].body, b"overwrite-payload".to_vec());
    }
}

#[test]
fn webdav_atomic_write_cleans_tmp_when_move_returns_error() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(201);
    transport.push_status(201);
    transport.push_status(423);
    transport.push_status(204);
    let storage = adapter(transport.clone());
    let mut cursor = Cursor::new(b"locked-payload".as_slice());
    let error = storage
        .write_atomic("app/file.db.age", &mut cursor)
        .unwrap_err();
    assert!(error.starts_with("CLOUD_LOCKED:"));
    let requests = transport.requests();
    assert_eq!(
        requests
            .iter()
            .map(|request| request.method.as_str())
            .collect::<Vec<_>>(),
        vec!["MKCOL", "PUT", "MOVE", "DELETE"]
    );
    assert_eq!(
        requests[3].url,
        "https://dav.example.com/dav/app/file.db.age.tmp"
    );
    assert!(storage.supports_atomic_move().unwrap());
}

#[test]
fn webdav_large_atomic_fallback_rewinds_temp_file_payload() {
    let payload: Vec<u8> = (0..300_000_u32)
        .map(|value| (value % 251) as u8)
        .collect();
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(201);
    transport.push_status(201);
    transport.push_status(405);
    transport.push_status(204);
    transport.push_status(201);
    let storage = adapter(transport.clone());
    let mut cursor = Cursor::new(payload.clone());
    storage.write_atomic("app/large.db.age", &mut cursor).unwrap();
    let requests = transport.requests();
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[0].method, "MKCOL");
    assert_eq!(requests[1].body, payload);
    assert_eq!(requests[4].body, payload);
}

#[test]
fn webdav_parses_propfind_multistatus_namespaces_entities_and_filters() {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
  <D:response>
    <D:href>/dav/app/devices/dev/snapshots/</D:href>
    <D:propstat>
      <D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/app/devices/dev/snapshots/sub/</D:href>
    <D:propstat>
      <D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/app/devices/dev/snapshots/%E4%BA%91%E7%AB%AF%20%E5%A4%87%E4%BB%BD.db.age</D:href>
    <D:propstat>
      <D:prop><D:getcontentlength>999</D:getcontentlength></D:prop>
      <D:status>HTTP/1.1 404 Not Found</D:status>
    </D:propstat>
    <D:propstat>
      <D:prop>
        <D:resourcetype/>
        <D:getcontentlength>12345</D:getcontentlength>
        <D:getlastmodified>Wed, 01 Jan 2025 00:00:00 GMT</D:getlastmodified>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>https://dav.example.com/dav/app/devices/dev/snapshots/a&amp;b.meta.json</D:href>
    <D:propstat>
      <D:prop><D:resourcetype/><D:getcontentlength>7</D:getcontentlength><D:getlastmodified>Wed, 01 Jan 2025 00:00:00 GMT</D:getlastmodified></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>https://evil.example/dav/app/devices/dev/snapshots/evil.db.age</D:href>
    <D:propstat>
      <D:prop><D:resourcetype/><D:getcontentlength>1</D:getcontentlength></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
  <D:response>
    <D:href>/dav/app/devices/dev/snapshots/deep/nested.db.age</D:href>
    <D:propstat>
      <D:prop><D:resourcetype/><D:getcontentlength>1</D:getcontentlength></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_response(ScriptedResponse::new(207, xml.as_bytes().to_vec()));
    let storage = adapter(transport.clone());
    let entries = storage
        .list("app/devices/dev/snapshots")
        .unwrap();
    assert_eq!(entries.len(), 3);
    let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "app/devices/dev/snapshots/%E4%BA%91%E7%AB%AF%20%E5%A4%87%E4%BB%BD.db.age",
            "app/devices/dev/snapshots/a%26b.meta.json",
            "app/devices/dev/snapshots/sub",
        ]
    );
    let request = &transport.requests()[0];
    assert_eq!(request.method, "PROPFIND");
    assert_eq!(
        request.url,
        "https://dav.example.com/dav/app/devices/dev/snapshots/"
    );
    assert_eq!(request.header("Depth"), Some("1"));
    assert_eq!(
        request.header("Content-Type"),
        Some("application/xml; charset=utf-8")
    );
    assert!(String::from_utf8_lossy(&request.body).contains("<d:propfind"));

    // Re-run with assertions split by key for readability.
    let chinese = entries
        .iter()
        .find(|entry| entry.key.contains("%E4%BA%91"))
        .unwrap();
    assert!(!chinese.is_dir);
    assert_eq!(chinese.size_bytes, 12_345);
    assert_eq!(chinese.modified_at, Some(fixed_last_modified()));
    let entity = entries
        .iter()
        .find(|entry| entry.key.ends_with("a%26b.meta.json"))
        .unwrap();
    assert_eq!(entity.size_bytes, 7);
    assert_eq!(entity.modified_at, Some(fixed_last_modified()));
    let directory = entries
        .iter()
        .find(|entry| entry.key.ends_with("/sub"))
        .unwrap();
    assert!(directory.is_dir);
    assert_eq!(directory.size_bytes, 0);
}

#[test]
fn webdav_propfind_rejects_malformed_and_oversized_xml() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_response(ScriptedResponse::new(207, "<D:multistatus>".as_bytes().to_vec()));
    let storage = adapter(transport.clone());
    let error = storage.list("app").unwrap_err();
    assert!(error.starts_with("CLOUD_UNREACHABLE:"));

    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    let oversized = vec![b'x'; 2 * 1024 * 1024 + 1];
    transport.push_response(
        ScriptedResponse::new(207, oversized).with_max_chunk(64 * 1024),
    );
    let storage = adapter(transport.clone());
    let error = storage.list("app").unwrap_err();
    assert!(error.starts_with("CLOUD_UNREACHABLE:"));
}

#[test]
fn webdav_full_lifecycle_with_chinese_path_and_mock_server() {
    let (storage, state, transport) = fake_storage(
        "http://127.0.0.1:8080/dav/",
        Some("alice"),
        "app-password-secret",
        false,
    );
    let remote_path = "我的 备份/知识 笔记";
    let device_id = "设备-01";
    let app_prefix = layout::remote_app_prefix(remote_path).unwrap();
    let device_prefix = layout::device_prefix(remote_path, device_id).unwrap();
    assert!(app_prefix.contains("%E6%88%91"));
    assert!(!app_prefix.contains("%25"));

    storage.create_dir_all(&device_prefix).unwrap();
    storage.create_dir_all(&format!("{device_prefix}/snapshots")).unwrap();

    let file_key = format!("{device_prefix}/snapshots/kgn-20261217T103000Z-ab12cd34.db.age");
    let meta_key = format!("{device_prefix}/snapshots/kgn-20261217T103000Z-ab12cd34.meta.json");
    let file_payload = b"ciphertext-payload".to_vec();
    let meta_payload = br#"{"format":1}"#.to_vec();
    let mut cursor = Cursor::new(file_payload.as_slice());
    storage.write_atomic(&file_key, &mut cursor).unwrap();
    storage.write_bytes(&meta_key, &meta_payload).unwrap();

    let snapshot_entries = storage
        .list(&format!("{device_prefix}/snapshots"))
        .unwrap();
    assert_eq!(snapshot_entries.len(), 2);
    let file_entry = snapshot_entries
        .iter()
        .find(|entry| entry.key == file_key)
        .unwrap();
    assert!(!file_entry.is_dir);
    assert_eq!(file_entry.size_bytes, file_payload.len() as u64);
    assert_eq!(file_entry.modified_at, Some(fixed_last_modified()));

    let mut downloaded = Vec::new();
    let read_bytes = storage.read_to_writer(&file_key, &mut downloaded).unwrap();
    assert_eq!(read_bytes, file_payload.len() as u64);
    assert_eq!(downloaded, file_payload);

    let device_entries = storage.list(&device_prefix).unwrap();
    assert!(
        device_entries
            .iter()
            .any(|entry| entry.key == format!("{device_prefix}/snapshots") && entry.is_dir)
    );

    storage.delete(&file_key).unwrap();
    storage.delete(&file_key).unwrap();
    let mut missing = Vec::new();
    let error = storage.read_to_writer(&file_key, &mut missing).unwrap_err();
    assert!(error.starts_with("SNAPSHOT_NOT_FOUND:"));
    assert!(
        !state
            .lock()
            .unwrap()
            .files
            .contains_key(&file_key)
    );

    let requests = transport.requests();
    assert!(requests.iter().all(|request| request
        .header("Authorization")
        .is_some_and(|value| value.starts_with("Basic "))));
    for request in &requests {
        assert!(request.url.starts_with("http://127.0.0.1:8080/dav/"));
        assert!(!request.url.contains("我的"));
        assert!(!request.url.contains(' '));
        assert!(!request.url.contains("%25"));
        assert!(request
            .url
            .char_indices()
            .all(|(_, ch)| ch.is_ascii()));
        assert_eq!(request.timeout_ms, 2_000);
    }
    assert!(requests
        .iter()
        .any(|request| request.method == "MOVE"));
    assert!(requests
        .iter()
        .any(|request| request.method == "DELETE"));
    assert!(requests
        .iter()
        .any(|request| request.method == "PROPFIND"));
    assert!(requests
        .iter()
        .any(|request| request.method == "GET"));
    assert!(requests
        .iter()
        .any(|request| request.method == "PUT"));
    assert!(requests
        .iter()
        .any(|request| request.method == "MKCOL"));
    assert_eq!(storage.supports_atomic_move().unwrap(), true);
}

#[test]
fn webdav_read_streams_chunked_response_body() {
    let payload: Vec<u8> = (0..150_000_u32)
        .map(|value| (value % 239) as u8)
        .collect();
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_response(
        ScriptedResponse::new(200, payload.clone()).with_max_chunk(1024),
    );
    let storage = adapter(transport.clone());
    let mut writer = Vec::new();
    let written = storage
        .read_to_writer("app/stream.bin", &mut writer)
        .unwrap();
    assert_eq!(written, payload.len() as u64);
    assert_eq!(writer, payload);
}

#[test]
fn webdav_connection_test_runs_six_steps_and_cleans_up_without_saving() {
    let state = Arc::new(Mutex::new(FakeWebDavState::default()));
    let handler_state = state.clone();
    let transport = Arc::new(ScriptedRemoteHttpTransport::with_handler(move |request| {
        handler_state.lock().unwrap().handle(request)
    }));
    let remote_path = "云端 备份";
    let device_id = "dev-01";
    let app_prefix = layout::remote_app_prefix(remote_path).unwrap();
    let device_prefix = layout::device_prefix(remote_path, device_id).unwrap();
    let result = test_webdav_connection_with_transport(
        "http://127.0.0.1:8080/dav/",
        Some("alice"),
        "app-password-secret",
        false,
        2_000,
        remote_path,
        device_id,
        transport.clone(),
    )
    .unwrap();
    assert!(result.ok);
    assert!(result.latency_ms >= 0);
    assert_eq!(result.message, "连接正常");

    let requests = transport.requests();
    assert_eq!(requests[0].method, "PROPFIND");
    assert_eq!(requests[0].url, "http://127.0.0.1:8080/dav/");
    assert_eq!(requests[0].header("Depth"), Some("1"));
    let methods: Vec<&str> = requests
        .iter()
        .map(|request| request.method.as_str())
        .collect();
    assert_eq!(methods.first(), Some(&"PROPFIND"));
    assert_eq!(methods.last(), Some(&"DELETE"));
    assert!(methods.contains(&"MKCOL"));
    assert!(methods.contains(&"PUT"));
    assert!(methods.contains(&"GET"));
    let put_request = requests
        .iter()
        .find(|request| request.method == "PUT")
        .unwrap();
    let get_request = requests
        .iter()
        .find(|request| request.method == "GET")
        .unwrap();
    let delete_request = requests
        .iter()
        .find(|request| request.method == "DELETE")
        .unwrap();
    assert_eq!(put_request.url, get_request.url);
    assert_eq!(get_request.url, delete_request.url);
    assert!(put_request.url.contains(&app_prefix));
    assert!(!put_request.url.contains(&device_prefix));
    assert!(put_request.url.contains("connection-test-"));
    assert!(put_request.url.ends_with(".tmp"));
    assert!(!put_request.url.contains("%25"));
    assert!(!put_request.url.contains("云端"));
    assert_eq!(put_request.body.len(), 16);
    assert!(requests.iter().all(|request| request
        .header("Authorization")
        .is_some_and(|value| value.starts_with("Basic "))));
    assert!(requests.iter().any(|request| {
        request.method == "MKCOL"
            && request.url
                == format!("http://127.0.0.1:8080/dav/{app_prefix}")
    }));
    assert!(state.lock().unwrap().files.is_empty());
    assert!(!state.lock().unwrap().dirs.contains(&device_prefix));

    // Validation failures happen before any network request.
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    let error = test_webdav_connection_with_transport(
        "http://127.0.0.1:8080/dav/",
        Some("alice"),
        "",
        false,
        2_000,
        remote_path,
        device_id,
        transport.clone(),
    )
    .unwrap_err();
    assert!(error.starts_with("VALIDATION_FAILED:"));
    assert_eq!(transport.calls(), 0);

    let error = test_webdav_connection_with_transport(
        "http://127.0.0.1:8080/dav/",
        Some("alice"),
        "app-password-secret",
        false,
        2_000,
        "../bad",
        device_id,
        transport.clone(),
    )
    .unwrap_err();
    assert!(error.starts_with("VALIDATION_FAILED:"));
    assert_eq!(transport.calls(), 0);
}

#[test]
fn webdav_connection_test_propagates_auth_failure_and_propfind_errors() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    transport.push_status(401);
    let error = test_webdav_connection_with_transport(
        "https://dav.example.com/dav/",
        Some("alice"),
        "app-password-secret",
        false,
        2_000,
        "knowledge-graph-notes",
        "dev-01",
        transport.clone(),
    )
    .unwrap_err();
    assert!(error.starts_with("CLOUD_AUTH_FAILED:"));
    assert_eq!(transport.calls(), 1);
    assert_eq!(transport.requests()[0].method, "PROPFIND");
    assert!(!error.contains("app-password-secret"));

    let state = Arc::new(Mutex::new(FakeWebDavState::default()));
    state.lock().unwrap().unsupported_move = true;
    let handler_state = state.clone();
    let transport = Arc::new(ScriptedRemoteHttpTransport::with_handler(move |request| {
        handler_state.lock().unwrap().handle(request)
    }));
    let storage = WebDavRemoteStorage::with_transport(
        "http://127.0.0.1:8080/dav/",
        Some("alice"),
        "app-password-secret",
        false,
        2_000,
        transport.clone(),
    )
    .unwrap();
    // MOVE unsupported does not break the plain PUT-based connection test.
    let result = storage
        .test_connection(
            &layout::remote_app_prefix("knowledge-graph-notes").unwrap(),
            &layout::device_prefix("knowledge-graph-notes", "dev-01").unwrap(),
        )
        .unwrap();
    assert!(result.ok);
    assert!(state.lock().unwrap().files.is_empty());
}

#[test]
fn webdav_connection_test_validates_application_and_device_prefixes() {
    let transport = Arc::new(ScriptedRemoteHttpTransport::new());
    let storage = adapter(transport.clone());
    assert!(storage.test_connection("", "app/devices/dev").is_err());
    assert!(storage.test_connection("app", "").is_err());
    assert!(storage.test_connection("../bad", "app/devices/dev").is_err());
    assert_eq!(transport.calls(), 0);
    transport.push_status(404);
    let error = storage
        .read_to_writer("missing", &mut Vec::new())
        .err()
        .unwrap();
    assert!(error.starts_with("SNAPSHOT_NOT_FOUND:"));
    assert_eq!(SNAPSHOT_NOT_FOUND_ERROR, error);
}

fn required_env_trimmed(name: &str) -> String {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            panic!("缺少环境变量 {name}；真实坚果云 WebDAV 冒烟需要设置 KGN_NUTSTORE_USERNAME 与 KGN_NUTSTORE_PASSWORD")
        })
}

fn required_env_raw(name: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            panic!("缺少环境变量 {name}；真实坚果云 WebDAV 冒烟需要设置 KGN_NUTSTORE_USERNAME 与 KGN_NUTSTORE_PASSWORD")
        })
}

#[test]
#[ignore = "真实坚果云 WebDAV 手工冒烟，需设置 KGN_NUTSTORE_USERNAME / KGN_NUTSTORE_PASSWORD 后 --ignored 运行"]
fn real_nutstore_webdav_smoke_manual() {
    let endpoint = std::env::var("KGN_NUTSTORE_ENDPOINT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://dav.jianguoyun.com/dav/".to_string());
    let username = required_env_trimmed("KGN_NUTSTORE_USERNAME");
    let password = required_env_raw("KGN_NUTSTORE_PASSWORD");
    let timeout_ms = 30_000;
    let remote_path = format!(
        "我的坚果云/kgn-手工验收-{}",
        Utc::now().format("%Y%m%dT%H%M%SZ")
    );
    let device_id = format!("设备-中文-{}", &Uuid::new_v4().simple().to_string()[..8]);
    let app_prefix = layout::remote_app_prefix(&remote_path).unwrap();
    let device_prefix = layout::device_prefix(&remote_path, &device_id).unwrap();

    let wrong_password = "kgn-wrong-password-must-not-leak";
    let wrong_storage = WebDavRemoteStorage::new(
        &endpoint,
        Some(username.as_str()),
        wrong_password,
        false,
        timeout_ms,
    )
    .unwrap();
    let auth_error = wrong_storage
        .test_connection(&app_prefix, &device_prefix)
        .unwrap_err();
    assert!(
        auth_error.starts_with("CLOUD_AUTH_FAILED:"),
        "错误密码应映射为 CLOUD_AUTH_FAILED，实际：{auth_error}"
    );
    assert!(!auth_error.contains(wrong_password));
    println!("[ok] 错误密码脱敏与映射：{auth_error}");

    let result = test_webdav_connection(
        &endpoint,
        Some(username.as_str()),
        &password,
        false,
        timeout_ms,
        &remote_path,
        &device_id,
    )
    .expect("真实坚果云连接测试失败");
    assert!(result.ok);
    println!(
        "[ok] 连接测试（中文远端路径/设备目录）：ok={} latencyMs={} message={}",
        result.ok, result.latency_ms, result.message
    );

    let storage = WebDavRemoteStorage::new(
        &endpoint,
        Some(username.as_str()),
        &password,
        false,
        timeout_ms,
    )
    .unwrap();
    let device_entries = storage.list(&device_prefix).unwrap();
    assert!(
        device_entries
            .iter()
            .all(|entry| !entry.key.ends_with(".tmp"))
    );

    let chinese_dir_1 = layout::encode_segment("中文目录").unwrap();
    let chinese_dir_2 = layout::encode_segment("第二层 验收").unwrap();
    let dir_1 = format!("{device_prefix}/{chinese_dir_1}");
    let dir_2 = format!("{dir_1}/{chinese_dir_2}");
    storage.create_dir_all(&dir_2).unwrap();
    println!("[ok] 创建多级中文目录");

    let encoded_name = layout::encode_segment("坚果云-中文快照-验收.db.age").unwrap();
    let key = format!("{dir_2}/{encoded_name}");
    let payload: Vec<u8> = (0..320 * 1024)
        .map(|index| ((index * 31 + 7) % 251) as u8)
        .collect();
    let mut cursor = Cursor::new(payload.clone());
    storage
        .write_atomic(&key, &mut cursor)
        .expect("原子上传失败");
    let entries = storage.list(&dir_2).unwrap();
    assert!(entries.iter().any(|entry| {
        entry.key == key && !entry.is_dir && entry.size_bytes == payload.len() as u64
    }));
    assert!(entries.iter().all(|entry| !entry.key.ends_with(".tmp")));
    assert_eq!(storage.read_bytes(&key).unwrap(), payload);
    println!(
        "[ok] 中文文件名原子上传（PUT .tmp + MOVE）、PROPFIND 列表、GET 下载比对（{} bytes）",
        payload.len()
    );

    let updated = b"kgn nutstore overwrite check".to_vec();
    let mut cursor = Cursor::new(updated.clone());
    storage.write_atomic(&key, &mut cursor).unwrap();
    assert_eq!(storage.read_bytes(&key).unwrap(), updated);
    println!("[ok] 覆盖写入");

    let plain_key = format!(
        "{dir_2}/{}",
        layout::encode_segment("直接写入-test.txt").unwrap()
    );
    storage
        .write_file(&plain_key, &mut Cursor::new(b"plain-put".to_vec()))
        .unwrap();
    assert_eq!(storage.read_bytes(&plain_key).unwrap(), b"plain-put");
    storage.delete(&plain_key).unwrap();
    assert!(
        storage
            .list(&dir_2)
            .unwrap()
            .iter()
            .all(|entry| entry.key != plain_key)
    );
    println!("[ok] 普通 PUT、GET、DELETE");

    storage.delete(&key).unwrap();
    assert!(
        storage
            .list(&dir_2)
            .unwrap()
            .iter()
            .all(|entry| entry.key != key)
    );
    let missing = storage.read_bytes(&key).unwrap_err();
    assert!(missing.starts_with("SNAPSHOT_NOT_FOUND:"), "{missing}");
    println!("[ok] 删除中文快照后 GET 返回 SNAPSHOT_NOT_FOUND");

    let devices_prefix = format!("{app_prefix}/devices");
    let mut cleanup_warnings = Vec::new();
    for (label, dir_key) in [
        ("第二层中文目录", dir_2),
        ("第一层中文目录", dir_1),
        ("设备目录", device_prefix),
        ("devices 目录", devices_prefix),
        ("应用目录", app_prefix),
    ] {
        if let Err(error) = storage.delete(&dir_key) {
            println!("[warn] 清理 {label} 失败（可手工删除）：{error}");
            cleanup_warnings.push(label);
        }
    }
    if cleanup_warnings.is_empty() {
        println!("[ok] 清理验收目录");
    }
}
