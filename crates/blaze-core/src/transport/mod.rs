pub mod ble_fts;
pub mod ble_protocol;
pub mod lan_bridge;
pub mod usb_mass;
pub mod usb_serial;

use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    UsbMassStorage,
    BleFts,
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

/// Unified file-transfer interface implemented by USB mass storage (P0) and BLE FTS (P1).
pub trait WatchTransport: Send + Sync {
    fn kind(&self) -> TransportKind;
    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>>;
    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>>;
    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()>;
    fn delete_file(&self, abs_path: &str) -> Result<()>;
    fn mkdir_all(&self, abs_path: &str) -> Result<()>;
    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)>;
}

pub use ble_fts::{scan_ble_watches, BleFtsTransport, BleWatchDevice, BleWatchInfo};
pub use lan_bridge::{validate_bridge_url, BridgeWatchInfo, LanBridgeTransport};
pub use usb_mass::{detect_watch_volume, eject_volume, UsbMassStorageTransport};
pub use usb_serial::{
    InstalledApp, MemorySegment, TaskStackInfo, WatchDevInfo, WatchMemoryReport, WatchSerial,
    UNA_PID, UNA_VID,
};
