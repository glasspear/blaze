//! Smashrun OAuth 2.0 authentication, full history import (`recordingKeys`/`recordingValues`),
//! and `.fit` activity upload client (`https://api.smashrun.com/v1`).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use reqwest::multipart::{Form, Part};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::archive::{ArchiveStore, IngestOutcome};
use crate::error::{BlazeError, Result};
use crate::fit::activity_reader::{compute_splits, haversine_m};
use crate::fit::model::{ParsedActivity, TrackPoint};
use crate::providers::{ProviderAccount, UploadResult};

pub const SMASHRUN_AUTH_URL: &str = "https://secure.smashrun.com/oauth2/authenticate";
pub const SMASHRUN_TOKEN_URL: &str = "https://secure.smashrun.com/oauth2/token";
pub const SMASHRUN_API_BASE: &str = "https://api.smashrun.com/v1";
pub const SMASHRUN_EXPLORER_URL: &str = "https://api.smashrun.com/v1/explorer";
pub const DEFAULT_REDIRECT_PORT: u16 = 18423;

pub fn open_smashrun_explorer() -> Result<()> {
    open::that(SMASHRUN_EXPLORER_URL).map_err(|e| BlazeError::Provider {
        provider: "smashrun".into(),
        message: format!("Could not open Smashrun API Explorer: {e}"),
    })
}

/// Opens an allowlisted external analysis URL (Smashrun or Intervals.icu) in the default browser.
pub fn open_external_url(url: &str) -> Result<()> {
    if !url.starts_with("https://smashrun.com/") && !url.starts_with("https://intervals.icu/") {
        return Err(BlazeError::Provider {
            provider: "external".into(),
            message: "Refusing to open non-allowlisted URL.".into(),
        });
    }
    open::that(url).map_err(|e| BlazeError::Provider {
        provider: "external".into(),
        message: format!("Could not open browser: {e}"),
    })
}

/// Smashrun only accepts running activities; non-running FIT files (e.g., Training,
/// Cycling, Walking) are rejected by the API with HTTP 400.
pub fn is_smashrun_supported_sport(sport: &str) -> bool {
    let s = sport.trim().to_ascii_lowercase();
    s.contains("run") || matches!(s.as_str(), "treadmill" | "track" | "street")
}

pub fn smashrun_redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}/callback")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmashrunTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_utc: Option<i64>,
}

impl SmashrunTokens {
    /// Creates a token bundle from a user-level access token generated via the
    /// Smashrun API Explorer (valid up to 12 weeks, no refresh token).
    pub fn from_personal_token(access_token: String) -> Self {
        Self {
            access_token: access_token.trim().to_string(),
            refresh_token: None,
            expires_at_utc: None,
        }
    }

    pub fn is_expired(&self) -> bool {
        match self.expires_at_utc {
            Some(exp) => Utc::now().timestamp() + 60 >= exp,
            None => false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SmashrunPullReport {
    pub fetched: usize,
    pub imported: usize,
    pub upgraded: usize,
    pub skipped_existing: usize,
    pub warnings: Vec<String>,
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 12);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
                if let Some(val) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    out.push(val);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn build_authorize_url(client_id: &str, redirect_uri: &str, state: &str) -> String {
    format!(
        "{SMASHRUN_AUTH_URL}?client_id={}&scope=read_activity%20write_activity&response_type=code&redirect_uri={}&state={}",
        percent_encode(client_id.trim()),
        percent_encode(redirect_uri),
        percent_encode(state),
    )
}

/// Parses an HTTP GET callback request from Smashrun OAuth 2.0 and validates the CSRF `state`.
pub fn parse_oauth_callback_request(http_req: &str, expected_state: &str) -> Result<String> {
    let first_line = http_req.lines().next().unwrap_or("");
    let target = first_line.split_whitespace().nth(1).unwrap_or("");
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");

    let mut params = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            params.insert(percent_decode(k), percent_decode(v));
        }
    }

    if let Some(err) = params.get("error") {
        let desc = params
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| err.clone());
        return Err(BlazeError::Provider {
            provider: "smashrun".into(),
            message: format!("OAuth authorization failed: {desc}"),
        });
    }

    let state = params.get("state").map(|s| s.as_str()).unwrap_or("");
    if expected_state.is_empty() || state != expected_state {
        return Err(BlazeError::Provider {
            provider: "smashrun".into(),
            message: "OAuth state mismatch (CSRF check failed)".into(),
        });
    }

    params
        .get("code")
        .filter(|c| !c.trim().is_empty())
        .cloned()
        .ok_or_else(|| BlazeError::Provider {
            provider: "smashrun".into(),
            message: "OAuth callback missing authorization code".into(),
        })
}

fn parse_token_response(val: &Value, fallback_refresh: Option<&str>) -> Result<SmashrunTokens> {
    let access_token = val
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| BlazeError::Provider {
            provider: "smashrun".into(),
            message: "Token response missing access_token".into(),
        })?
        .to_string();
    let refresh_token = val
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| fallback_refresh.map(|s| s.to_string()));
    let expires_at_utc = val
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .map(|secs| Utc::now().timestamp() + secs);
    Ok(SmashrunTokens {
        access_token,
        refresh_token,
        expires_at_utc,
    })
}

fn build_http_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(45))
        .build()
        .unwrap_or_else(|_| Client::new())
}

pub async fn exchange_code_for_tokens(
    client_id: &str,
    client_secret: &str,
    code: &str,
    redirect_uri: &str,
) -> Result<SmashrunTokens> {
    let client = build_http_client();
    let resp = client
        .post(SMASHRUN_TOKEN_URL)
        .form(&[
            ("client_id", client_id.trim()),
            ("client_secret", client_secret.trim()),
            ("code", code.trim()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
        ])
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(BlazeError::Provider {
            provider: "smashrun".into(),
            message: format!("Token exchange HTTP {status}: {text}"),
        });
    }
    let val: Value = serde_json::from_str(&text)?;
    parse_token_response(&val, None)
}

pub async fn refresh_smashrun_tokens(
    client_id: &str,
    client_secret: &str,
    refresh_token: &str,
) -> Result<SmashrunTokens> {
    let client = build_http_client();
    let resp = client
        .post(SMASHRUN_TOKEN_URL)
        .form(&[
            ("client_id", client_id.trim()),
            ("client_secret", client_secret.trim()),
            ("refresh_token", refresh_token.trim()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(BlazeError::Provider {
            provider: "smashrun".into(),
            message: format!("Token refresh HTTP {status}: {text}"),
        });
    }
    let val: Value = serde_json::from_str(&text)?;
    parse_token_response(&val, Some(refresh_token))
}

/// Runs the interactive browser OAuth 2.0 flow using a temporary `127.0.0.1:<port>` listener.
pub async fn run_browser_oauth_flow(
    client_id: &str,
    client_secret: &str,
    port: u16,
) -> Result<SmashrunTokens> {
    let redirect_uri = smashrun_redirect_uri(port);
    let state = Uuid::new_v4().to_string();
    let auth_url = build_authorize_url(client_id, &redirect_uri, &state);

    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| BlazeError::Provider {
        provider: "smashrun".into(),
        message: format!("Failed to bind OAuth callback port {port}: {e}"),
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|e| BlazeError::Provider {
            provider: "smashrun".into(),
            message: format!("Failed to configure OAuth callback socket: {e}"),
        })?;

    open::that(&auth_url).map_err(|e| BlazeError::Provider {
        provider: "smashrun".into(),
        message: format!("Could not open browser for Smashrun sign-in: {e}"),
    })?;

    let deadline = Instant::now() + Duration::from_secs(180);
    let code = loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let mut buf = [0u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                // Ignore favicon requests from browsers
                if req.starts_with("GET /favicon") {
                    let _ =
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    continue;
                }
                match parse_oauth_callback_request(&req, &state) {
                    Ok(code) => {
                        let html =
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<!doctype html><html><body style=\"font-family:system-ui;padding:48px;text-align:center\">\
<h2>Smashrun Connected</h2><p>You can close this tab and return to Blaze.</p></body></html>";
                        let _ = stream.write_all(html.as_bytes());
                        let _ = stream.flush();
                        break code;
                    }
                    Err(e) => {
                        let html = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<!doctype html><html><body style=\"font-family:system-ui;padding:48px;text-align:center\">\
<h2>Authorization Failed</h2><p>Return to Blaze and try again.</p></body></html>";
                        let _ = stream.write_all(html.as_bytes());
                        let _ = stream.flush();
                        return Err(e);
                    }
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(BlazeError::Provider {
                        provider: "smashrun".into(),
                        message: "Timed out waiting for Smashrun sign-in (180s).".into(),
                    });
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            Err(e) => {
                return Err(BlazeError::Provider {
                    provider: "smashrun".into(),
                    message: format!("OAuth callback socket error: {e}"),
                });
            }
        }
    };

    exchange_code_for_tokens(client_id, client_secret, &code, &redirect_uri).await
}

pub struct SmashrunProvider {
    client: Client,
    access_token: String,
    base_url: String,
}

impl SmashrunProvider {
    pub fn new(access_token: String) -> Self {
        Self::with_base_url(SMASHRUN_API_BASE.to_string(), access_token)
    }

    pub fn with_base_url(base_url: String, access_token: String) -> Self {
        Self {
            client: build_http_client(),
            access_token: access_token.trim().to_string(),
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    pub async fn test_connection(&self) -> Result<ProviderAccount> {
        let url = format!("{}/my/userinfo", self.base_url);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.access_token)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(BlazeError::Provider {
                provider: "smashrun".into(),
                message: format!("HTTP {status}: {text}"),
            });
        }
        let val: Value = serde_json::from_str(&text)?;
        let id = val
            .get("id")
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(|s| s.to_string()))
            })
            .unwrap_or_else(|| "me".into());
        let name = val
            .get("userName")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                let first = val.get("firstName").and_then(|v| v.as_str()).unwrap_or("");
                let last = val.get("lastName").and_then(|v| v.as_str()).unwrap_or("");
                let full = format!("{first} {last}").trim().to_string();
                if full.is_empty() {
                    None
                } else {
                    Some(full)
                }
            })
            .unwrap_or_else(|| "Smashrun Athlete".into());
        Ok(ProviderAccount { id, name })
    }

    pub async fn list_activity_ids_since(&self, from_utc: i64) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        let count = 100usize;
        for page in 0..200usize {
            let url = format!(
                "{}/my/activities/search/ids?fromDateUTC={from_utc}&count={count}&page={page}",
                self.base_url
            );
            let resp = self
                .client
                .get(&url)
                .bearer_auth(&self.access_token)
                .send()
                .await?;
            let status = resp.status();
            if status == StatusCode::NOT_FOUND {
                // Fallback to full search endpoint returning objects
                return self.list_activity_ids_via_search(from_utc).await;
            }
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(BlazeError::Provider {
                    provider: "smashrun".into(),
                    message: format!("List activity IDs HTTP {status}: {text}"),
                });
            }
            let arr: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
            if arr.is_empty() {
                break;
            }
            let page_len = arr.len();
            for item in arr {
                if let Some(id) = item
                    .as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| item.as_str().map(|s| s.to_string()))
                {
                    ids.push(id);
                }
            }
            if page_len < count {
                break;
            }
        }
        Ok(ids)
    }

    async fn list_activity_ids_via_search(&self, from_utc: i64) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        let count = 100usize;
        for page in 0..200usize {
            let url = format!(
                "{}/my/activities/search?fromDateUTC={from_utc}&count={count}&page={page}",
                self.base_url
            );
            let resp = self
                .client
                .get(&url)
                .bearer_auth(&self.access_token)
                .send()
                .await?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(BlazeError::Provider {
                    provider: "smashrun".into(),
                    message: format!("Search activities HTTP {status}: {text}"),
                });
            }
            let arr: Vec<Value> = serde_json::from_str(&text).unwrap_or_default();
            if arr.is_empty() {
                break;
            }
            let page_len = arr.len();
            for item in arr {
                if let Some(id) = item.get("activityId").and_then(|v| {
                    v.as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| v.as_str().map(|s| s.to_string()))
                }) {
                    ids.push(id);
                }
            }
            if page_len < count {
                break;
            }
        }
        Ok(ids)
    }

    pub async fn fetch_activity_detail(&self, activity_id: &str) -> Result<Value> {
        let url = format!("{}/my/activities/{activity_id}", self.base_url);
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&self.access_token)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(BlazeError::Provider {
                provider: "smashrun".into(),
                message: format!("Fetch activity {activity_id} HTTP {status}: {text}"),
            });
        }
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn upload_activity_fit(
        &self,
        fit_bytes: &[u8],
        filename: &str,
    ) -> Result<UploadResult> {
        let part = Part::bytes(fit_bytes.to_vec())
            .file_name(filename.to_string())
            .mime_str("application/octet-stream")
            .map_err(|e| BlazeError::Provider {
                provider: "smashrun".into(),
                message: e.to_string(),
            })?;
        let form = Form::new().part("file", part);
        let url = format!("{}/my/activities/", self.base_url);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(&self.access_token)
            .multipart(form)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status == StatusCode::CONFLICT {
            return Ok(UploadResult {
                remote_id: filename.to_string(),
                already_existed: true,
            });
        }
        if !status.is_success() {
            return Err(BlazeError::Provider {
                provider: "smashrun".into(),
                message: format!("Upload FIT HTTP {status}: {text}"),
            });
        }
        let val: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let remote_id = val
            .get("activityId")
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(|s| s.to_string()))
            })
            .unwrap_or_else(|| filename.to_string());
        Ok(UploadResult {
            remote_id,
            already_existed: false,
        })
    }
}

fn parse_smashrun_dt(val: &Value) -> Option<DateTime<Utc>> {
    let s = val
        .get("startDateTimeUtc")
        .or_else(|| val.get("startDateTimeLocal"))
        .and_then(|v| v.as_str())?;
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
        .ok()
        .map(|ndt| ndt.and_utc())
}

/// Parses a Smashrun `GET /v1/my/activities/{id}` payload into a full `ParsedActivity`.
/// Supports both column-oriented (`recordingValues[key_idx][sample_idx]`) and
/// row-oriented (`recordingValues[sample_idx][key_idx]`) arrays.
pub fn parse_smashrun_activity_detail(detail: &Value) -> Result<ParsedActivity> {
    let started_at = parse_smashrun_dt(detail);
    let sport = detail
        .get("activityType")
        .and_then(|v| v.as_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| "running".into());
    let name = detail
        .get("notes")
        .and_then(|v| v.as_str())
        .map(|s| s.lines().next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match started_at {
            Some(dt) => format!("Smashrun Run ({})", dt.format("%Y-%m-%d")),
            None => "Smashrun Run".into(),
        });

    let top_dist_m = detail
        .get("distance")
        .and_then(|v| v.as_f64())
        .map(|km| km * 1000.0)
        .unwrap_or(0.0);
    let top_dur_s = detail
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let top_avg_hr = detail
        .get("heartRateAverage")
        .and_then(|v| v.as_f64())
        .map(|v| v.round().clamp(0.0, 255.0) as u8);
    let top_max_hr = detail
        .get("heartRateMax")
        .and_then(|v| v.as_f64())
        .map(|v| v.round().clamp(0.0, 255.0) as u8);
    let calories = detail
        .get("calories")
        .and_then(|v| v.as_f64())
        .map(|v| v.round().max(0.0) as u32);
    let top_ascent = detail.get("elevationGain").and_then(|v| v.as_f64());
    let top_descent = detail.get("elevationLoss").and_then(|v| v.as_f64());

    let mut trackpoints = Vec::new();
    let keys: Vec<String> = detail
        .get("recordingKeys")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|k| k.as_str().map(|s| s.to_lowercase()))
                .collect()
        })
        .unwrap_or_default();
    let values = detail.get("recordingValues").and_then(|v| v.as_array());

    if !keys.is_empty() {
        if let Some(outer) = values {
            let key_idx = |names: &[&str]| -> Option<usize> {
                keys.iter().position(|k| names.contains(&k.as_str()))
            };
            let idx_time = key_idx(&["clockduration", "duration", "elapsed"]);
            let idx_lat = key_idx(&["latitude", "lat"]);
            let idx_lon = key_idx(&["longitude", "lng", "lon"]);
            let idx_dist = key_idx(&["distance"]);
            let idx_hr = key_idx(&["heartrate", "hr"]);
            let idx_ele = key_idx(&["elevation", "altitude"]);
            let idx_cad = key_idx(&["cadence"]);
            let idx_spd = key_idx(&["speed"]);

            let first_len = outer
                .first()
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(0);
            // Column-oriented when outer len == keys.len() and inner len > keys.len()
            let column_oriented = outer.len() == keys.len() && first_len != keys.len();

            let sample_count = if column_oriented {
                first_len
            } else {
                outer.len()
            };

            let get_num = |k_idx: Option<usize>, s_idx: usize| -> Option<f64> {
                let ki = k_idx?;
                let inner = if column_oriented {
                    outer.get(ki)?.as_array()?
                } else {
                    outer.get(s_idx)?.as_array()?
                };
                let target = if column_oriented {
                    inner.get(s_idx)?
                } else {
                    inner.get(ki)?
                };
                target.as_f64()
            };

            let mut cum_dist = 0.0f64;
            let mut prev_pos: Option<(f64, f64)> = None;
            for i in 0..sample_count {
                let elapsed_s = get_num(idx_time, i).unwrap_or(i as f64);
                let lat = get_num(idx_lat, i);
                let lon = get_num(idx_lon, i);
                let raw_dist_km = get_num(idx_dist, i);

                let dist_m = if let Some(d_km) = raw_dist_km {
                    let dm = d_km * 1000.0;
                    if dm >= cum_dist {
                        cum_dist = dm;
                    }
                    Some(dm)
                } else if let (Some(la), Some(lo)) = (lat, lon) {
                    if let Some((pla, plo)) = prev_pos {
                        let d = haversine_m(pla, plo, la, lo);
                        if (0.0..5_000.0).contains(&d) {
                            cum_dist += d;
                        }
                    }
                    prev_pos = Some((la, lo));
                    Some(cum_dist)
                } else {
                    None
                };

                let timestamp = started_at.map(|s| {
                    s + chrono::Duration::milliseconds((elapsed_s * 1000.0).round() as i64)
                });

                trackpoints.push(TrackPoint {
                    timestamp,
                    elapsed_s,
                    lat,
                    lon,
                    distance_m: dist_m,
                    speed_mps: get_num(idx_spd, i),
                    altitude_m: get_num(idx_ele, i),
                    hr: get_num(idx_hr, i).map(|v| v.round().clamp(0.0, 255.0) as u8),
                    cadence: get_num(idx_cad, i).map(|v| v.round().clamp(0.0, 255.0) as u8),
                });
            }
        }
    }

    let distance_m = if top_dist_m > 0.0 {
        top_dist_m
    } else {
        trackpoints
            .iter()
            .filter_map(|p| p.distance_m)
            .fold(0.0, f64::max)
    };
    let duration_s = if top_dur_s > 0.0 {
        top_dur_s
    } else {
        trackpoints.last().map(|p| p.elapsed_s).unwrap_or(0.0)
    };
    let duration_ms = (duration_s * 1000.0).round().max(0.0) as u64;
    let hrs: Vec<u64> = trackpoints
        .iter()
        .filter_map(|p| p.hr.map(|h| h as u64))
        .collect();
    let avg_hr = top_avg_hr.or_else(|| {
        if hrs.is_empty() {
            None
        } else {
            Some((hrs.iter().sum::<u64>() / hrs.len() as u64) as u8)
        }
    });
    let max_hr = top_max_hr.or_else(|| hrs.into_iter().max().map(|v| v as u8));
    let avg_speed_mps = if duration_s > 0.0 && distance_m > 0.0 {
        Some(distance_m / duration_s)
    } else {
        None
    };

    let splits_km = compute_splits(&trackpoints, 1000.0);
    let splits_mi = compute_splits(&trackpoints, 1609.344);

    Ok(ParsedActivity {
        started_at,
        name,
        sport,
        subsport: "generic".into(),
        duration_ms,
        elapsed_ms: duration_ms,
        distance_m,
        avg_hr,
        max_hr,
        avg_speed_mps,
        ascent_m: top_ascent,
        descent_m: top_descent,
        calories,
        trackpoints,
        laps: Vec::new(),
        splits_km,
        splits_mi,
        step_compliance: Vec::new(),
        has_workout: false,
    })
}

/// Pull full historical activities from Smashrun, automatically upgrading summary-only
/// Intervals.icu/Strava stubs in place and skipping already-archived higher-fidelity files.
pub async fn pull_smashrun_activities(
    store: &ArchiveStore,
    provider: &SmashrunProvider,
    days_back: u32,
    today: NaiveDate,
) -> Result<SmashrunPullReport> {
    let oldest = today - chrono::Duration::days(days_back.max(1) as i64);
    let from_utc = oldest
        .and_hms_opt(0, 0, 0)
        .map(|d| d.and_utc().timestamp())
        .unwrap_or(0);
    let ids = provider.list_activity_ids_since(from_utc).await?;
    let mut report = SmashrunPullReport {
        fetched: ids.len(),
        ..Default::default()
    };

    for id in ids {
        if store.has_remote_upload("smashrun", &id)?
            && store.find_remote_only_activity("smashrun", &id)?.is_none()
        {
            report.skipped_existing += 1;
            continue;
        }
        let detail = match provider.fetch_activity_detail(&id).await {
            Ok(d) => d,
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("429") {
                    report.warnings.push(
                        "Reached Smashrun hourly rate limit (250 req/hr) — all runs fetched so far were saved. Run Pull History again in an hour to continue.".into(),
                    );
                    break;
                }
                report.warnings.push(format!("Smashrun {id}: {msg}"));
                continue;
            }
        };
        let parsed = match parse_smashrun_activity_detail(&detail) {
            Ok(p) => p,
            Err(e) => {
                report.warnings.push(format!("Parse Smashrun {id}: {e}"));
                continue;
            }
        };
        match store.ingest_or_upgrade_streams_smart("smashrun", &id, &parsed) {
            Ok(IngestOutcome::Added(_)) => report.imported += 1,
            Ok(IngestOutcome::Upgraded(_)) => report.upgraded += 1,
            Ok(IngestOutcome::Duplicate) => report.skipped_existing += 1,
            Err(e) => report.warnings.push(format!("Save Smashrun {id}: {e}")),
        }
    }

    Ok(report)
}
