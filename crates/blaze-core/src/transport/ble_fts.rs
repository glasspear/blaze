//! UNA Watch BLE File Transfer Service (0xFEBB) constants & P1 transport stub.

use crate::error::{BlazeError, Result};
use crate::transport::{TransportKind, WatchEntry, WatchTransport};

pub const FTS_SERVICE_UUID: &str = "0000febb-0000-1000-8000-00805f9b34fb";
pub const FTS_VERSION_CHAR_UUID: &str = "adaf0001-4669-6c65-5472-616e73666572";
pub const FTS_RAW_CHAR_UUID: &str = "adaf0002-4669-6c65-5472-616e73666572";

pub const CMD_READ: u8 = 0x10;
pub const CMD_READ_DATA: u8 = 0x11;
pub const CMD_READ_PACING: u8 = 0x12;
pub const CMD_WRITE: u8 = 0x20;
pub const CMD_WRITE_PACING: u8 = 0x21;
pub const CMD_WRITE_DATA: u8 = 0x22;
pub const CMD_DELETE: u8 = 0x30;
pub const CMD_MKDIR: u8 = 0x40;
pub const CMD_LISTDIR: u8 = 0x50;
pub const CMD_MOVE: u8 = 0x60;
pub const CMD_DIGEST: u8 = 0x70;

pub const RECOMMENDED_READ_WINDOW: usize = 4096;
pub const RECOMMENDED_WRITE_WINDOW: usize = 2048;

pub struct BleFtsTransport;

impl BleFtsTransport {
    pub fn new() -> Self {
        Self
    }
}

impl Default for BleFtsTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchTransport for BleFtsTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::BleFts
    }

    fn list_dir(&self, _abs_path: &str) -> Result<Vec<WatchEntry>> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }

    fn read_file(&self, _abs_path: &str) -> Result<Vec<u8>> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }

    fn write_file(&self, _abs_path: &str, _data: &[u8]) -> Result<()> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }

    fn delete_file(&self, _abs_path: &str) -> Result<()> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }

    fn mkdir_all(&self, _abs_path: &str) -> Result<()> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }

    fn digest_crc32(&self, _abs_path: &str) -> Result<(u64, u32)> {
        Err(BlazeError::NotImplemented("BLE FTS (0xFEBB) is scheduled for P1".into()))
    }
}
