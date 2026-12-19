//! Pure Rust client for UNA Watch's USB serial `dev` console protocol.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serialport::{SerialPort, SerialPortType};

use crate::error::{BlazeError, Result};
use crate::transport::usb_mass::{detect_watch_volume, UsbMassStorageTransport};
use crate::transport::WatchTransport;

pub const UNA_VID: u16 = 0x0483;
pub const UNA_PID: u16 = 0x52A4;
pub const LOG_START: u8 = 0x1E;
pub const LOG_END: u8 = 0x1F;
pub const MIN_DEV_PROTOCOL: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchDevInfo {
    pub protocol: u32,
    pub developer_on: bool,
    pub firmware: Option<String>,
    pub port_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub pid: String,
    pub app_type: String,
    pub app_id: String,
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemorySegment {
    pub free: u64,
    pub total: u64,
    pub min_ever: u64,
    pub peak_used: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStackInfo {
    pub name: String,
    pub stack_free_min: u64,
    pub priority: i32,
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WatchMemoryReport {
    pub sys_heap: Option<MemorySegment>,
    pub os_heap: Option<MemorySegment>,
    pub isr_used: Option<u64>,
    pub isr_usable: Option<u64>,
    pub tasks: Vec<TaskStackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallResult {
    pub dest_path: String,
    pub size_bytes: u64,
    pub crc32: u32,
    pub restarted: bool,
    pub message: String,
}

fn strip_ansi(bytes: &[u8]) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
    let s = String::from_utf8_lossy(bytes);
    re.replace_all(&s, "").replace('\r', "")
}

/// Stateful stream parser separating console text lines from `0x1E..0x1F` framed logs.
#[derive(Default)]
pub struct DevStreamParser {
    raw: Vec<u8>,
    text_buf: Vec<u8>,
    log_open: bool,
}

impl DevStreamParser {
    pub fn push(&mut self, bytes: &[u8], mut on_log: impl FnMut(&[u8])) {
        self.raw.extend_from_slice(bytes);
        while !self.raw.is_empty() {
            if self.log_open {
                if let Some(pos) = self.raw.iter().position(|&b| b == LOG_END) {
                    if pos > 0 {
                        on_log(&self.raw[..pos]);
                    }
                    self.raw.drain(..=pos);
                    self.log_open = false;
                } else {
                    on_log(&self.raw);
                    self.raw.clear();
                }
            } else if self.raw[0] == LOG_START {
                self.log_open = true;
                self.raw.remove(0);
            } else if let Some(pos) = self.raw.iter().position(|&b| b == LOG_START) {
                self.text_buf.extend_from_slice(&self.raw[..pos]);
                self.raw.drain(..pos);
            } else {
                self.text_buf.extend_from_slice(&self.raw);
                self.raw.clear();
            }
        }
    }

    pub fn next_line(&mut self) -> Option<String> {
        let pos = self.text_buf.iter().position(|&b| b == b'\n')?;
        let line: Vec<u8> = self.text_buf.drain(..=pos).collect();
        Some(strip_ansi(&line[..line.len() - 1]).trim().to_string())
    }

    pub fn drain_text(&mut self) -> String {
        let s = strip_ansi(&self.text_buf);
        self.text_buf.clear();
        s
    }

    pub fn clear_text(&mut self) {
        self.text_buf.clear();
    }
}

pub fn find_watch_serial_ports() -> Vec<String> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };
    ports
        .into_iter()
        .filter_map(|p| match p.port_type {
            SerialPortType::UsbPort(info) if info.vid == UNA_VID && info.pid == UNA_PID => {
                Some(p.port_name)
            }
            _ => None,
        })
        .collect()
}

pub struct WatchSerial {
    port: Box<dyn SerialPort>,
    port_name: String,
    parser: DevStreamParser,
}

impl WatchSerial {
    pub fn open_default(timeout: Duration) -> Result<Self> {
        let deadline = Instant::now() + timeout;
        loop {
            let ports = find_watch_serial_ports();
            if let Some(name) = ports.first() {
                if let Ok(mut serial) = Self::open_port(name) {
                    serial.leave_test_mode(timeout)?;
                    return Ok(serial);
                }
            }
            if Instant::now() >= deadline {
                return Err(BlazeError::WatchNotConnected(
                    "No UNA Watch found on USB serial (VID 0483, PID 52A4)".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    pub fn open_port(port_name: &str) -> Result<Self> {
        let mut port = serialport::new(port_name, 115_200)
            .timeout(Duration::from_millis(50))
            .open()
            .map_err(|e| BlazeError::Serial(format!("Failed to open {port_name}: {e}")))?;
        let _ = port.write_data_terminal_ready(true);
        let _ = port.write_request_to_send(true);
        std::thread::sleep(Duration::from_millis(200));
        let mut s = Self {
            port,
            port_name: port_name.to_string(),
            parser: DevStreamParser::default(),
        };
        s.pump(Duration::from_millis(150), |_| {})?;
        s.parser.clear_text();
        Ok(s)
    }

    pub fn port_name(&self) -> &str {
        &self.port_name
    }

    pub fn pump(&mut self, duration: Duration, mut on_log: impl FnMut(&[u8])) -> Result<()> {
        let end = Instant::now() + duration;
        let mut buf = [0u8; 4096];
        loop {
            match self.port.read(&mut buf) {
                Ok(n) if n > 0 => self.parser.push(&buf[..n], &mut on_log),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => return Err(BlazeError::Serial(format!("Serial read error: {e}"))),
            }
            if Instant::now() >= end {
                return Ok(());
            }
        }
    }

    fn send_line(&mut self, line: &str) -> Result<()> {
        self.pump(Duration::ZERO, |_| {})?;
        self.parser.clear_text();
        self.port
            .write_all(line.as_bytes())
            .and_then(|_| self.port.write_all(b"\n"))
            .and_then(|_| self.port.flush())
            .map_err(|e| BlazeError::Serial(format!("Serial write error: {e}")))
    }

    fn leave_test_mode(&mut self, timeout: Duration) -> Result<()> {
        let _ = self.send_line("dev");
        let _ = self.pump(Duration::from_millis(600), |_| {});
        let text = self.parser.drain_text();
        if !text.contains("una-test") {
            return Ok(());
        }
        let _ = self.send_line("boot");
        let _ = self.pump(Duration::from_millis(500), |_| {});
        // Re-open after test-mode reboot
        std::thread::sleep(Duration::from_millis(1200));
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(name) = find_watch_serial_ports().first() {
                if let Ok(new_s) = Self::open_port(name) {
                    *self = new_s;
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(BlazeError::Serial(
            "Watch did not return after leaving test mode".into(),
        ))
    }

    pub fn cmd(&mut self, line: &str, timeout: Duration) -> Result<(String, Vec<String>)> {
        self.send_line(line)?;
        let deadline = Instant::now() + timeout;
        let mut lines = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            while let Some(text) = self.parser.next_line() {
                if let Some(rest) = text.strip_prefix("#OK") {
                    return Ok((rest.trim().to_string(), lines));
                }
                if let Some(rest) = text.strip_prefix("#ERR") {
                    return Err(BlazeError::Command(rest.trim().to_string()));
                }
                if !text.is_empty() && text != line && !text.contains("una>") {
                    lines.push(text);
                }
            }
            if Instant::now() >= deadline {
                return Err(BlazeError::Serial(format!(
                    "Timed out waiting for '{line}'"
                )));
            }
            match self.port.read(&mut buf) {
                Ok(n) if n > 0 => self.parser.push(&buf[..n], |_| {}),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => return Err(BlazeError::Serial(format!("Serial read error: {e}"))),
            }
        }
    }

    pub fn dev_info(&mut self) -> Result<WatchDevInfo> {
        let (payload, _) = self.cmd("dev", Duration::from_secs(5))?;
        parse_dev_info(&payload, &self.port_name)
    }

    pub fn require_developer_mode(&mut self) -> Result<WatchDevInfo> {
        let info = self.dev_info()?;
        if !info.developer_on {
            return Err(BlazeError::Command(
                "Developer mode is off. On the watch, open Settings > Device and turn Developer On."
                    .into(),
            ));
        }
        if info.protocol < MIN_DEV_PROTOCOL {
            return Err(BlazeError::Command(format!(
                "Watch dev protocol is {}; Blaze requires >= {MIN_DEV_PROTOCOL}",
                info.protocol
            )));
        }
        Ok(info)
    }

    pub fn dev_apps(&mut self) -> Result<Vec<InstalledApp>> {
        let (_, lines) = self.cmd("dev apps", Duration::from_secs(10))?;
        Ok(parse_dev_apps(&lines))
    }

    pub fn dev_launch(&mut self, pid: &str) -> Result<()> {
        self.cmd(&format!("dev launch {pid}"), Duration::from_secs(10))?;
        Ok(())
    }

    pub fn dev_stop(&mut self, pid: &str) -> Result<()> {
        self.cmd(&format!("dev stop {pid}"), Duration::from_secs(10))?;
        Ok(())
    }

    pub fn dev_mem(&mut self) -> Result<WatchMemoryReport> {
        let (_, lines) = self.cmd("dev mem", Duration::from_secs(10))?;
        Ok(parse_dev_mem(&lines))
    }

    pub fn dev_crc(&mut self, watch_path: &str) -> Result<(u64, u32)> {
        let (payload, _) = self.cmd(&format!("dev crc {watch_path}"), Duration::from_secs(10))?;
        let parts: Vec<&str> = payload.split_whitespace().collect();
        if parts.len() < 2 {
            return Err(BlazeError::Serial(format!(
                "Unexpected dev crc reply: {payload}"
            )));
        }
        let size = parts[0]
            .parse::<u64>()
            .map_err(|_| BlazeError::Serial(format!("Invalid size in dev crc: {payload}")))?;
        let crc = u32::from_str_radix(parts[1].trim_start_matches("0x"), 16)
            .map_err(|_| BlazeError::Serial(format!("Invalid crc in dev crc: {payload}")))?;
        Ok((size, crc))
    }

    pub fn dev_log(&mut self, enable: bool) -> Result<()> {
        let flag = if enable { "on" } else { "off" };
        self.cmd(&format!("dev log {flag}"), Duration::from_secs(5))?;
        Ok(())
    }

    pub fn reset(&mut self) {
        let _ = self.send_line("reset");
    }
}

pub fn parse_dev_info(payload: &str, port_name: &str) -> Result<WatchDevInfo> {
    let parts: Vec<&str> = payload.split_whitespace().collect();
    if parts.len() < 2 {
        return Err(BlazeError::Serial(format!("Invalid dev reply: {payload}")));
    }
    let protocol = parts[0]
        .parse::<u32>()
        .map_err(|_| BlazeError::Serial(format!("Invalid dev protocol: {payload}")))?;
    let developer_on = parts[1].eq_ignore_ascii_case("on");
    let firmware = parts.get(2).map(|s| s.to_string());
    Ok(WatchDevInfo {
        protocol,
        developer_on,
        firmware,
        port_name: port_name.to_string(),
    })
}

pub fn parse_dev_apps(lines: &[String]) -> Vec<InstalledApp> {
    lines
        .iter()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() == 5 {
                Some(InstalledApp {
                    pid: parts[0].to_string(),
                    app_type: parts[1].to_string(),
                    app_id: parts[2].to_string(),
                    path: parts[3].to_string(),
                    name: parts[4].to_string(),
                })
            } else {
                None
            }
        })
        .collect()
}

fn parse_kv(line: &str) -> HashMap<&str, &str> {
    let mut map = HashMap::new();
    for token in line.split_whitespace() {
        if let Some((k, v)) = token.split_once('=') {
            map.insert(k, v);
        }
    }
    map
}

pub fn parse_dev_mem(lines: &[String]) -> WatchMemoryReport {
    let mut report = WatchMemoryReport::default();
    for line in lines {
        if let Some(rest) = line.strip_prefix("sys_heap ") {
            let kv = parse_kv(rest);
            report.sys_heap = Some(MemorySegment {
                free: kv.get("free").and_then(|v| v.parse().ok()).unwrap_or(0),
                total: kv.get("total").and_then(|v| v.parse().ok()).unwrap_or(0),
                min_ever: kv.get("min_ever").and_then(|v| v.parse().ok()).unwrap_or(0),
                peak_used: kv.get("peak_used").and_then(|v| v.parse().ok()),
            });
        } else if let Some(rest) = line.strip_prefix("os_heap ") {
            let kv = parse_kv(rest);
            report.os_heap = Some(MemorySegment {
                free: kv.get("free").and_then(|v| v.parse().ok()).unwrap_or(0),
                total: kv.get("total").and_then(|v| v.parse().ok()).unwrap_or(0),
                min_ever: kv.get("min_ever").and_then(|v| v.parse().ok()).unwrap_or(0),
                peak_used: None,
            });
        } else if let Some(rest) = line.strip_prefix("isr_stack ") {
            let kv = parse_kv(rest);
            report.isr_used = kv.get("used").and_then(|v| v.parse().ok());
            report.isr_usable = kv.get("usable").and_then(|v| v.parse().ok());
        } else if let Some(rest) = line.strip_prefix("task ") {
            let mut free_min = 0u64;
            let mut prio = 0i32;
            let mut state = String::new();
            let mut name_parts = Vec::new();
            for tok in rest.split_whitespace() {
                if let Some(v) = tok.strip_prefix("stack_free_min=") {
                    free_min = v.parse().unwrap_or(0);
                } else if let Some(v) = tok.strip_prefix("priority=") {
                    prio = v.parse().unwrap_or(0);
                } else if let Some(v) = tok.strip_prefix("state=") {
                    state = v.to_string();
                } else {
                    name_parts.push(tok);
                }
            }
            if !name_parts.is_empty() {
                report.tasks.push(TaskStackInfo {
                    name: name_parts.join(" "),
                    stack_free_min: free_min,
                    priority: prio,
                    state,
                });
            }
        }
    }
    report
}

/// Validate a `.uapp` file's trailing 4-byte IEEE CRC32 against its payload.
pub fn validate_uapp_crc(bytes: &[u8]) -> Result<u32> {
    if bytes.len() < 8 {
        return Err(BlazeError::Command("Invalid .uapp file (too small)".into()));
    }
    let payload = &bytes[..bytes.len() - 4];
    let tail = &bytes[bytes.len() - 4..];
    let expected = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let actual = crc32fast::hash(payload);
    if expected != actual {
        return Err(BlazeError::CrcMismatch {
            path: ".uapp".into(),
            expected,
            actual,
        });
    }
    Ok(actual)
}

/// Safely install a `.uapp` file onto the mounted watch drive with CRC32 verification.
pub fn install_uapp_to_drive(
    local_uapp: &Path,
    drive_root: Option<&Path>,
    folder_override: Option<&str>,
) -> Result<InstallResult> {
    let bytes = std::fs::read(local_uapp)?;
    let payload_crc = validate_uapp_crc(&bytes)?;
    let file_name = local_uapp
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| BlazeError::InvalidPath("Invalid .uapp filename".into()))?;

    let root = match drive_root {
        Some(r) => r.to_path_buf(),
        None => detect_watch_volume().ok_or_else(|| {
            BlazeError::WatchNotConnected("UNA Watch USB drive is not mounted".into())
        })?,
    };

    let stem = file_name
        .trim_end_matches(".uapp")
        .split('_')
        .next()
        .unwrap_or("App");
    let folder = folder_override.unwrap_or(stem);
    let dest_rel = format!("/Apps/{folder}/{file_name}");

    let transport = UsbMassStorageTransport::new(root.clone());
    transport.mkdir_all(&format!("/Apps/{folder}"))?;
    transport.write_file(&dest_rel, &bytes)?;

    let mut restarted = false;
    let message = if let Ok(mut serial) = WatchSerial::open_default(Duration::from_secs(2)) {
        if serial.require_developer_mode().is_ok() {
            let _ = crate::transport::usb_mass::eject_volume(&root);
            serial.reset();
            restarted = true;
            format!("Installed {file_name} and restarted watch.")
        } else {
            format!("Installed {file_name} (CRC OK). Eject and power-cycle the watch to load.")
        }
    } else {
        format!("Installed {file_name} (CRC OK). Eject and power-cycle the watch to load.")
    };

    Ok(InstallResult {
        dest_path: dest_rel,
        size_bytes: bytes.len() as u64,
        crc32: payload_crc,
        restarted,
        message,
    })
}
