//! On-demand HTTP/JSON WatchTransport talking to the Blaze Bridge Android app
//! over local Wi-Fi, mDNS `.local`, or Tailscale. Zero cloud servers involved.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};

use crate::archive::WellnessDay;
use crate::error::{BlazeError, Result};
use crate::transport::{normalize_watch_path, TransportKind, WatchEntry, WatchTransport};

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
    pub health_connect_available: Option<bool>,
    #[serde(default)]
    pub health_connect_granted: Option<usize>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BridgeWellnessResponse {
    pub days: Vec<WellnessDay>,
    #[serde(default)]
    pub sources: BTreeMap<String, usize>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub granted_count: usize,
    #[serde(default)]
    pub total_count: usize,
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

struct BridgeRequest {
    method: Method,
    route: String,
    path_param: Option<String>,
    query_pairs: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    timeout_secs: u64,
    reply: mpsc::Sender<Result<Vec<u8>>>,
}

pub struct LanBridgeTransport {
    tx: Mutex<mpsc::Sender<BridgeRequest>>,
    base_url: String,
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

fn spawn_bridge_worker(base_url: String, token: String) -> Result<mpsc::Sender<BridgeRequest>> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<BridgeRequest>();
    let (init_tx, init_rx) = mpsc::channel::<Result<()>>();

    std::thread::Builder::new()
        .name("blaze-bridge-http".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = init_tx.send(Err(BlazeError::Command(format!(
                        "Failed to start bridge runtime: {e}"
                    ))));
                    return;
                }
            };

            let client = match Client::builder()
                .timeout(Duration::from_secs(25))
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = init_tx.send(Err(BlazeError::Command(format!(
                        "Failed to build HTTP client: {e}"
                    ))));
                    return;
                }
            };

            let _ = init_tx.send(Ok(()));

            while let Ok(req_cmd) = cmd_rx.recv() {
                let res = rt.block_on(async {
                    let url = format!("{base_url}{}", req_cmd.route);
                    let mut req = client
                        .request(req_cmd.method, &url)
                        .bearer_auth(&token)
                        .timeout(Duration::from_secs(req_cmd.timeout_secs));
                    if let Some(p) = req_cmd.path_param {
                        req = req.query(&[("path", p)]);
                    }
                    if !req_cmd.query_pairs.is_empty() {
                        req = req.query(&req_cmd.query_pairs);
                    }
                    if let Some(data) = req_cmd.body {
                        req = req
                            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                            .body(data);
                    }
                    let resp = req.send().await.map_err(|e| {
                        BlazeError::Command(format!(
                            "Bridge unreachable: {}",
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
                });
                let _ = req_cmd.reply.send(res);
            }
        })
        .map_err(|e| BlazeError::Command(format!("Failed to spawn bridge worker: {e}")))?;

    init_rx
        .recv()
        .map_err(|_| BlazeError::Command("Bridge worker exited during startup.".into()))??;

    Ok(cmd_tx)
}

impl LanBridgeTransport {
    pub fn connect(base_url: &str, token: &str) -> Result<Self> {
        let clean_url = validate_bridge_url(base_url)?;
        let clean_token = token.trim().to_string();
        if clean_token.is_empty() {
            return Err(BlazeError::Command("Pairing token cannot be empty.".into()));
        }

        let cmd_tx = spawn_bridge_worker(clean_url.clone(), clean_token)?;
        let mut transport = Self {
            tx: Mutex::new(cmd_tx),
            base_url: clean_url,
            info: BridgeWatchInfo {
                connected: false,
                watch_name: None,
                watch_address: None,
                protocol_version: None,
                battery_pct: None,
                firmware: None,
                bridge_version: None,
                health_connect_available: None,
                health_connect_granted: None,
                error: None,
            },
        };

        let bytes =
            transport.send_request(Method::GET, "/v1/status", None, Vec::new(), None, 25)?;
        let info: BridgeWatchInfo = serde_json::from_slice(&bytes)
            .map_err(|e| BlazeError::Command(format!("Invalid bridge status JSON: {e}")))?;
        transport.info = info;
        Ok(transport)
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn info(&self) -> &BridgeWatchInfo {
        &self.info
    }

    pub fn fetch_health_connect_wellness(&self, days_back: u32) -> Result<BridgeWellnessResponse> {
        let clamped = days_back.clamp(1, 365);
        let bytes = self.send_request(
            Method::GET,
            "/v1/health/wellness",
            None,
            vec![("days".into(), clamped.to_string())],
            None,
            60,
        )?;
        serde_json::from_slice(&bytes)
            .map_err(|e| BlazeError::Command(format!("Invalid wellness JSON: {e}")))
    }

    fn send_request(
        &self,
        method: Method,
        route: &str,
        path_param: Option<&str>,
        query_pairs: Vec<(String, String)>,
        body: Option<Vec<u8>>,
        timeout_secs: u64,
    ) -> Result<Vec<u8>> {
        let norm_path = match path_param {
            Some(p) => Some(normalize_watch_path(p)?),
            None => None,
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        let req = BridgeRequest {
            method,
            route: route.to_string(),
            path_param: norm_path,
            query_pairs,
            body,
            timeout_secs,
            reply: reply_tx,
        };
        let tx = self
            .tx
            .lock()
            .map_err(|_| BlazeError::Command("Bridge transport lock poisoned.".into()))?;
        tx.send(req)
            .map_err(|_| BlazeError::WatchNotConnected("Bridge worker closed.".into()))?;
        drop(tx);
        reply_rx
            .recv()
            .map_err(|_| BlazeError::WatchNotConnected("Bridge worker disconnected.".into()))?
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
        let bytes = self.send_request(
            Method::GET,
            "/v1/fs/list",
            Some(abs_path),
            Vec::new(),
            None,
            25,
        )?;
        let parsed: BridgeListResponse = serde_json::from_slice(&bytes)
            .map_err(|e| BlazeError::Command(format!("Invalid list_dir JSON: {e}")))?;
        Ok(parsed.entries)
    }

    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        self.send_request(
            Method::GET,
            "/v1/fs/read",
            Some(abs_path),
            Vec::new(),
            None,
            45,
        )
    }

    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        let _ = self.send_request(
            Method::PUT,
            "/v1/fs/write",
            Some(abs_path),
            Vec::new(),
            Some(data.to_vec()),
            45,
        )?;
        Ok(())
    }

    fn delete_file(&self, abs_path: &str) -> Result<()> {
        let _ = self.send_request(
            Method::DELETE,
            "/v1/fs/delete",
            Some(abs_path),
            Vec::new(),
            None,
            25,
        )?;
        Ok(())
    }

    fn mkdir_all(&self, abs_path: &str) -> Result<()> {
        let _ = self.send_request(
            Method::POST,
            "/v1/fs/mkdir",
            Some(abs_path),
            Vec::new(),
            None,
            25,
        )?;
        Ok(())
    }

    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let bytes = self.send_request(
            Method::GET,
            "/v1/fs/digest",
            Some(abs_path),
            Vec::new(),
            None,
            25,
        )?;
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

    fn spawn_mock_bridge(
        expected_token: &'static str,
        requests: usize,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock bridge");
        let addr = listener.local_addr().expect("local addr");
        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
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
                        br#"{"connected":true,"watch_name":"UNA WATCH","protocol_version":5,"battery_pct":82,"firmware":"1.2.3","bridge_version":"0.1.0","health_connect_available":true,"health_connect_granted":10}"#.to_vec(),
                    )
                } else if first_line.starts_with("GET /v1/health/wellness") {
                    (
                        "200 OK",
                        "application/json",
                        br#"{"days":[{"day_iso":"2027-01-01","weight_kg":73.4,"sleep_secs":25200,"steps":8123,"resting_hr":54.0,"source":"health_connect_bridge"}],"sources":{"com.withings.wiscale2":3},"warnings":[],"granted_count":10,"total_count":10}"#.to_vec(),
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
    fn rejects_wrong_token_and_supports_all_fs_and_wellness_ops() {
        let (url, handle) = spawn_mock_bridge("secret123", 9);

        let err = LanBridgeTransport::connect(&url, "wrong");
        assert!(err.is_err());

        let tx = LanBridgeTransport::connect(&url, "secret123").expect("connect");
        assert_eq!(tx.kind(), TransportKind::LanBridge);
        assert_eq!(tx.info().protocol_version, Some(5));
        assert_eq!(tx.info().battery_pct, Some(82));
        assert_eq!(tx.info().health_connect_granted, Some(10));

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

        let wellness = tx.fetch_health_connect_wellness(30).expect("wellness");
        assert_eq!(wellness.days.len(), 1);
        assert_eq!(wellness.days[0].day_iso, "2027-01-01");
        assert_eq!(wellness.days[0].weight_kg, Some(73.4));
        assert_eq!(wellness.days[0].steps, Some(8123));
        assert_eq!(wellness.sources.get("com.withings.wiscale2"), Some(&3));

        handle.join().expect("mock server thread");
    }

    #[tokio::test]
    async fn works_when_called_from_inside_tokio_runtime() {
        let (url, handle) = spawn_mock_bridge("tok", 3);
        let tx = LanBridgeTransport::connect(&url, "tok").expect("connect in tokio");
        let entries = tx.list_dir("/Activity").expect("list in tokio");
        assert_eq!(entries.len(), 1);
        let wellness = tx
            .fetch_health_connect_wellness(7)
            .expect("wellness in tokio");
        assert_eq!(wellness.days.len(), 1);
        handle.join().expect("mock server thread");
    }
}
