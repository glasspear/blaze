pub mod lan_bridge;
pub mod usb_mass;
pub mod usb_serial;

use serde::{Deserialize, Serialize};

use crate::error::{BlazeError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    UsbMassStorage,
    LanBridge,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchEntry {
    pub name: String,
    /// Watch-absolute path using forward slashes (e.g. `/Workouts/Schedule/2026-12-19.fit`).
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_ns: Option<u64>,
}

/// Unified file-transfer interface implemented by USB mass storage and Phone Bridge.
pub trait WatchTransport: Send + Sync {
    fn kind(&self) -> TransportKind;
    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>>;
    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>>;
    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()>;
    fn delete_file(&self, abs_path: &str) -> Result<()>;
    fn mkdir_all(&self, abs_path: &str) -> Result<()>;
    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)>;
}

pub fn normalize_watch_path(abs_path: &str) -> Result<String> {
    let stripped = abs_path.trim().trim_start_matches(':');
    let with_slash = if stripped.starts_with('/') {
        stripped.to_string()
    } else {
        format!("/{stripped}")
    };
    if with_slash.split('/').any(|seg| seg == "..") {
        return Err(BlazeError::InvalidPath(format!(
            "Path traversal not allowed: {abs_path}"
        )));
    }
    let clean = if with_slash.len() > 1 {
        with_slash.trim_end_matches('/').to_string()
    } else {
        with_slash
    };
    Ok(clean)
}

pub use lan_bridge::{validate_bridge_url, BridgeWatchInfo, LanBridgeTransport};
pub use usb_mass::{detect_watch_volume, eject_volume, UsbMassStorageTransport};
pub use usb_serial::{
    InstalledApp, MemorySegment, TaskStackInfo, WatchDevInfo, WatchMemoryReport, WatchSerial,
    UNA_PID, UNA_VID,
};

#[cfg(test)]
mod tests {
    use super::normalize_watch_path;

    #[test]
    fn normalizes_and_rejects_traversal() {
        assert_eq!(normalize_watch_path(":/Activity/").unwrap(), "/Activity");
        assert_eq!(
            normalize_watch_path("Workouts/a.fit").unwrap(),
            "/Workouts/a.fit"
        );
        assert_eq!(normalize_watch_path("/").unwrap(), "/");
        assert!(normalize_watch_path("/a/../b").is_err());
    }
}
