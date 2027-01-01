//! On-demand HTTP/JSON WatchTransport talking to the Blaze Bridge Android app
//! over local Wi-Fi, mDNS `.local`, or Tailscale. Zero cloud servers involved.

use std::net::IpAddr;
use std::time::Duration;

use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};

use crate::error::{BlazeError, Result};
use crate::transport::normalize_watch_path;
use crate::transport::{TransportKind, WatchEntry, WatchTransport};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeWatchInfo {
    pub connected: bool,
    pub watch_name: Option<String>,
    pub watch_address: Option<String>,
    pub protocol_version: Option<u32>,
    pub battery_pct: Option<u8>,
    pub firmware: Option<String>,
    pub bridge_version: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BridgeListResponse {
    entries: Vec<WatchEntry>,
}

#[derive(Debug, Deserialize)]
struct BridgeDigestResponse {
    size: u64,
    crc32: u32,
}

#[derive(Debug, Deserialize)]
struct BridgeErrorBody {
    error: String,
}

pub struct LanBridgeTransport {
    rt: tokio::runtime::Runtime,
    client: Client,
    base_url: String,
    token: String,
    info: BridgeWatchInfo,
}

/// Validate that a bridge URL points strictly to a local LAN, loopback,
/// Tailscale CGNAT (`100.64.0.0/10`), or `.local` mDNS host.
pub fn validate_bridge_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(BlazeError::Command("Bridge URL cannot be empty.".into()));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| BlazeError::Command(format!("Invalid bridge URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(BlazeError::Command(format!(
                "Unsupported bridge URL scheme '{other}'. Use http:// or https://."
            )));
        }
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| BlazeError::Command("Bridge URL is missing a host.".into()))?;
    if !is_allowed_bridge_host(host) {
        return Err(BlazeError::Command(format!(
            "Bridge host '{host}' must be a local LAN IP, Tailscale IP, loopback, or .local name."
        )));
    }
    Ok(trimmed.to_string())
}

fn is_allowed_bridge_host(host: &str) -> bool {
    let clean = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if clean == "localhost" || clean.ends_with(".local") {
        return true;
    }
    let Ok(ip) = clean.parse::<IpAddr>() else {
        return false;
    };
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || (o[0] == 100 && (64..=127).contains(&o[1]))
        }
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

impl LanBridgeTransport {
    pub fn connect(base_url: &str, token: &str) -> Result<Self> {
        let clean_url = validate_bridge_url(base_url)?;
        let clean_token = token.trim().to_string();
        if clean_token.is_empty() {
            return Err(BlazeError::Command("Pairing token cannot be empty.".into()));
        }

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| BlazeError::Command(format!("Failed to start bridge runtime: {e}")))?;

        let client = Client::builder()
            .timeout(Duration::from_secs(25))
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| BlazeError::Command(format!("Failed to build HTTP client: {e}")))?;

        let info: BridgeWatchInfo = rt.block_on(async {
            let resp = client
                .get(format!("{clean_url}/v1/status"))
                .bearer_auth(&clean_token)
                .send()
                .await
                .map_err(|e| {
                    BlazeError::Command(format!("Bridge unreachable: {}", format_reqwest_error(&e)))
                })?;

            let status = resp.status();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| BlazeError::Command(format!("Failed to read bridge status: {e}")))?;

            if status == StatusCode::UNAUTHORIZED {
                return Err(BlazeError::Command(
                    "Bridge rejected the pairing token (401 Unauthorized).".into(),
                ));
            }
            if !status.is_success() {
                return Err(format_http_error(status, &bytes));
            }

            serde_json::from_slice(&bytes)
                .map_err(|e| BlazeError::Command(format!("Invalid bridge status JSON: {e}")))
        })?;

        Ok(Self {
            rt,
            client,
            base_url: clean_url,
            token: clean_token,
            info,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn info(&self) -> &BridgeWatchInfo {
        &self.info
    }

    fn request_bytes(
        &self,
        method: Method,
        route: &str,
        path_param: Option<&str>,
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>> {
        let mut url = format!("{}{}", self.base_url, route);
        let mut req = self.client.request(method, &url).bearer_auth(&self.token);
        if let Some(p) = path_param {
            let norm = normalize_watch_path(p)?;
            req = req.query(&[("path", norm)]);
        } else {
            let _ = &mut url;
        }
        if let Some(data) = body {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(data);
        }

        self.rt.block_on(async {
            let resp = req.send().await.map_err(|e| {
                BlazeError::Command(format!(
                    "Bridge request failed: {}",
                    format_reqwest_error(&e)
                ))
            })?;
            let status = resp.status();
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| BlazeError::Command(format!("Bridge response failed: {e}")))?;
            if status == StatusCode::UNAUTHORIZED {
                return Err(BlazeError::Command(
                    "Bridge rejected the pairing token (401 Unauthorized).".into(),
                ));
            }
            if !status.is_success() {
                return Err(format_http_error(status, &bytes));
            }
            Ok(bytes.to_vec())
        })
    }
}

fn format_reqwest_error(err: &reqwest::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut source = std::error::Error::source(err);
    while let Some(s) = source {
        parts.push(s.to_string());
        source = s.source();
    }
    let msg = parts.join(": ");
    if msg.contains("os error 65")
        || msg.contains("No route to host")
        || msg.contains("Permission denied")
    {
        format!(
            "{msg} (on macOS, allow Blaze in System Settings > Privacy & Security > Local Network)"
        )
    } else {
        msg
    }
}

fn format_http_error(status: StatusCode, body: &[u8]) -> BlazeError {
    if let Ok(parsed) = serde_json::from_slice::<BridgeErrorBody>(body) {
        return BlazeError::Command(format!("Bridge error ({status}): {}", parsed.error));
    }
    let text = String::from_utf8_lossy(body);
    BlazeError::Command(format!("Bridge error ({status}): {}", text.trim()))
}

impl WatchTransport for LanBridgeTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::LanBridge
    }

    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>> {
        let bytes = self.request_bytes(Method::GET, "/v1/fs/list", Some(abs_path), None)?;
        let parsed: BridgeListResponse = serde_json::from_slice(&bytes)
            .map_err(|e| BlazeError::Command(format!("Invalid list_dir JSON: {e}")))?;
        Ok(parsed.entries)
    }

    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        self.request_bytes(Method::GET, "/v1/fs/read", Some(abs_path), None)
    }

    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        let _ = self.request_bytes(
            Method::PUT,
            "/v1/fs/write",
            Some(abs_path),
            Some(data.to_vec()),
        )?;
        Ok(())
    }

    fn delete_file(&self, abs_path: &str) -> Result<()> {
        let _ = self.request_bytes(Method::DELETE, "/v1/fs/delete", Some(abs_path), None)?;
        Ok(())
    }

    fn mkdir_all(&self, abs_path: &str) -> Result<()> {
        let _ = self.request_bytes(Method::POST, "/v1/fs/mkdir", Some(abs_path), None)?;
        Ok(())
    }

    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let bytes = self.request_bytes(Method::GET, "/v1/fs/digest", Some(abs_path), None)?;
        let parsed: BridgeDigestResponse = serde_json::from_slice(&bytes)
            .map_err(|e| BlazeError::Command(format!("Invalid digest JSON: {e}")))?;
        Ok((parsed.size, parsed.crc32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn validates_local_and_rejects_public_hosts() {
        assert!(validate_bridge_url("http://192.168.1.42:7842").is_ok());
        assert!(validate_bridge_url("http://10.0.0.5:7842/").is_ok());
        assert!(validate_bridge_url("http://172.16.4.9:7842").is_ok());
        assert!(validate_bridge_url("http://100.88.12.3:7842").is_ok());
        assert!(validate_bridge_url("http://127.0.0.1:7842").is_ok());
        assert!(validate_bridge_url("http://pixel.local:7842").is_ok());

        assert!(validate_bridge_url("https://example.com:7842").is_err());
        assert!(validate_bridge_url("http://8.8.8.8:7842").is_err());
        assert!(validate_bridge_url("ftp://192.168.1.42:7842").is_err());
    }

    fn spawn_mock_bridge(expected_token: &'static str) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock bridge");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(8) {
                let mut stream = stream.expect("accept");
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).expect("read");
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let auth_ok = req.lines().any(|l| {
                    l.eq_ignore_ascii_case(&format!("authorization: bearer {expected_token}"))
                });

                let (status, ctype, body): (&str, &str, Vec<u8>) = if !auth_ok {
                    (
                        "401 Unauthorized",
                        "application/json",
                        br#"{"error":"bad token"}"#.to_vec(),
                    )
                } else if first_line.starts_with("GET /v1/status") {
                    (
                        "200 OK",
                        "application/json",
                        br#"{"connected":true,"watch_name":"UNA WATCH","protocol_version":5,"battery_pct":82,"firmware":"1.2.3","bridge_version":"0.1.0"}"#.to_vec(),
                    )
                } else if first_line.starts_with("GET /v1/fs/list") {
                    (
                        "200 OK",
                        "application/json",
                        br#"{"path":"/Activity","entries":[{"name":"run.fit","path":"/Activity/run.fit","is_dir":false,"size":12,"modified_ns":null}]}"#.to_vec(),
                    )
                } else if first_line.starts_with("GET /v1/fs/read") {
                    (
                        "200 OK",
                        "application/octet-stream",
                        b"hello-watch!".to_vec(),
                    )
                } else if first_line.starts_with("PUT /v1/fs/write")
                    || first_line.starts_with("DELETE /v1/fs/delete")
                    || first_line.starts_with("POST /v1/fs/mkdir")
                {
                    ("200 OK", "application/json", br#"{"ok":true}"#.to_vec())
                } else if first_line.starts_with("GET /v1/fs/digest") {
                    (
                        "200 OK",
                        "application/json",
                        br#"{"path":"/Activity/run.fit","size":12,"crc32":305419896}"#.to_vec(),
                    )
                } else {
                    (
                        "404 Not Found",
                        "application/json",
                        br#"{"error":"missing"}"#.to_vec(),
                    )
                };

                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).expect("write header");
                stream.write_all(&body).expect("write body");
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn rejects_wrong_token_and_supports_all_fs_ops() {
        let (url, handle) = spawn_mock_bridge("secret123");

        let err = LanBridgeTransport::connect(&url, "wrong");
        assert!(err.is_err());

        let tx = LanBridgeTransport::connect(&url, "secret123").expect("connect");
        assert_eq!(tx.kind(), TransportKind::LanBridge);
        assert_eq!(tx.info().protocol_version, Some(5));
        assert_eq!(tx.info().battery_pct, Some(82));

        let entries = tx.list_dir("/Activity").expect("list");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "run.fit");

        let data = tx.read_file("/Activity/run.fit").expect("read");
        assert_eq!(data, b"hello-watch!");

        tx.write_file("/Workouts/a.fit", b"abc").expect("write");
        tx.delete_file("/Workouts/a.fit").expect("delete");
        tx.mkdir_all("/Workouts/Schedule").expect("mkdir");
        let (size, crc) = tx.digest_crc32("/Activity/run.fit").expect("digest");
        assert_eq!(size, 12);
        assert_eq!(crc, 305419896);

        handle.join().expect("mock server thread");
    }
}
