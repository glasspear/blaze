//! Pure, I/O-free wire protocol encoder/decoder and windowed transfer helpers
//! for the UNA Watch BLE File Transfer Service (`0xFEBB`, protocol v4 & v5).

use std::collections::BTreeMap;

use crate::error::{BlazeError, Result};

pub const FTS_SERVICE_UUID: &str = "0000febb-0000-1000-8000-00805f9b34fb";
pub const FTS_VERSION_CHAR_UUID: &str = "adaf0001-4669-6c65-5472-616e73666572";
pub const FTS_RAW_CHAR_UUID: &str = "adaf0002-4669-6c65-5472-616e73666572";

pub const BATTERY_SERVICE_UUID: &str = "0000180f-0000-1000-8000-00805f9b34fb";
pub const BATTERY_LEVEL_CHAR_UUID: &str = "00002a19-0000-1000-8000-00805f9b34fb";

pub const DEVICE_INFO_SERVICE_UUID: &str = "0000180a-0000-1000-8000-00805f9b34fb";
pub const FIRMWARE_REV_CHAR_UUID: &str = "00002a26-0000-1000-8000-00805f9b34fb";

pub const CMD_READ: u8 = 0x10;
pub const CMD_READ_DATA: u8 = 0x11;
pub const CMD_READ_PACING: u8 = 0x12;
pub const CMD_WRITE: u8 = 0x20;
pub const CMD_WRITE_PACING: u8 = 0x21;
pub const CMD_WRITE_DATA: u8 = 0x22;
pub const CMD_DELETE: u8 = 0x30;
pub const CMD_DELETE_STATUS: u8 = 0x31;
pub const CMD_MKDIR: u8 = 0x40;
pub const CMD_MKDIR_STATUS: u8 = 0x41;
pub const CMD_LISTDIR: u8 = 0x50;
pub const CMD_LISTDIR_ENTRY: u8 = 0x51;
pub const CMD_MOVE: u8 = 0x60;
pub const CMD_MOVE_STATUS: u8 = 0x61;
pub const CMD_DIGEST: u8 = 0x70;
pub const CMD_DIGEST_STATUS: u8 = 0x71;

pub const STATUS_OK: u8 = 0x01;
pub const STATUS_ERROR: u8 = 0x02;
pub const STATUS_NO_FILE: u8 = 0x03;
pub const STATUS_PROTOCOL: u8 = 0x04;
pub const STATUS_READ_ONLY: u8 = 0x05;

pub const RECOMMENDED_READ_WINDOW: u32 = 4096;
pub const RECOMMENDED_WRITE_WINDOW: usize = 2048;
/// Safe default payload bytes per `WRITE_DATA` packet (fits MTU >= 195 after 3B ATT + 12B header).
pub const WRITE_DATA_CHUNK_BYTES: usize = 180;

pub fn status_name(status: u8) -> &'static str {
    match status {
        STATUS_OK => "OK",
        STATUS_ERROR => "ERROR",
        STATUS_NO_FILE => "ERROR_NO_FILE",
        STATUS_PROTOCOL => "ERROR_PROTOCOL",
        STATUS_READ_ONLY => "ERROR_READ_ONLY",
        _ => "UNKNOWN",
    }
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

// --- Command encoders -------------------------------------------------------

pub fn encode_read(path: &str, chunk_offset: u32, chunk_size: u32) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(12 + p.len());
    buf.push(CMD_READ);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(&chunk_offset.to_le_bytes());
    buf.extend_from_slice(&chunk_size.to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

pub fn encode_read_pacing(chunk_offset: u32, chunk_size: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(12);
    buf.push(CMD_READ_PACING);
    buf.push(STATUS_OK);
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&chunk_offset.to_le_bytes());
    buf.extend_from_slice(&chunk_size.to_le_bytes());
    buf
}

pub fn encode_write(path: &str, offset: u32, current_time_ns: u64, total_size: u32) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(20 + p.len());
    buf.push(CMD_WRITE);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(&offset.to_le_bytes());
    buf.extend_from_slice(&current_time_ns.to_le_bytes());
    buf.extend_from_slice(&total_size.to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

pub fn encode_write_data(offset: u32, data: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(12 + data.len());
    buf.push(CMD_WRITE_DATA);
    buf.push(STATUS_OK);
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&offset.to_le_bytes());
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
    buf.extend_from_slice(data);
    buf
}

pub fn encode_delete(path: &str) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(4 + p.len());
    buf.push(CMD_DELETE);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

pub fn encode_mkdir(path: &str, current_time_ns: u64) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(16 + p.len());
    buf.push(CMD_MKDIR);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&current_time_ns.to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

pub fn encode_listdir(path: &str) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(4 + p.len());
    buf.push(CMD_LISTDIR);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

pub fn encode_move(old_path: &str, new_path: &str) -> Vec<u8> {
    let old_b = old_path.as_bytes();
    let new_b = new_path.as_bytes();
    let mut buf = Vec::with_capacity(6 + old_b.len() + 1 + new_b.len());
    buf.push(CMD_MOVE);
    buf.push(0);
    buf.extend_from_slice(&(old_b.len() as u16).to_le_bytes());
    buf.extend_from_slice(&(new_b.len() as u16).to_le_bytes());
    buf.extend_from_slice(old_b);
    buf.push(0); // separator byte
    buf.extend_from_slice(new_b);
    buf
}

pub fn encode_digest(path: &str) -> Vec<u8> {
    let p = path.as_bytes();
    let mut buf = Vec::with_capacity(4 + p.len());
    buf.push(CMD_DIGEST);
    buf.push(0);
    buf.extend_from_slice(&(p.len() as u16).to_le_bytes());
    buf.extend_from_slice(p);
    buf
}

// --- Response decoder -------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FtsResponse {
    ReadData {
        status: u8,
        chunk_offset: u32,
        total_length: u32,
        data: Vec<u8>,
    },
    WritePacing {
        status: u8,
        offset: u32,
        truncated_time: u64,
        free_space: u32,
    },
    DeleteStatus {
        status: u8,
    },
    MkdirStatus {
        status: u8,
        truncated_time: u64,
    },
    ListDirEntry {
        status: u8,
        entry_number: u32,
        total_entries: u32,
        is_dir: bool,
        modified_ns: u64,
        file_size: u32,
        name: String,
    },
    MoveStatus {
        status: u8,
    },
    DigestStatus {
        status: u8,
        file_size: u32,
        crc32: u32,
    },
}

fn read_u16(b: &[u8], off: usize) -> Result<u16> {
    let s = b
        .get(off..off + 2)
        .ok_or_else(|| BlazeError::Command("Truncated FTS u16".into()))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Result<u32> {
    let s = b
        .get(off..off + 4)
        .ok_or_else(|| BlazeError::Command("Truncated FTS u32".into()))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(b: &[u8], off: usize) -> Result<u64> {
    let s = b
        .get(off..off + 8)
        .ok_or_else(|| BlazeError::Command("Truncated FTS u64".into()))?;
    Ok(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

pub fn decode_response(bytes: &[u8]) -> Result<FtsResponse> {
    if bytes.len() < 2 {
        return Err(BlazeError::Command("FTS notification too short".into()));
    }
    let cmd = bytes[0];
    let status = bytes[1];
    match cmd {
        CMD_READ_DATA => {
            if bytes.len() < 16 {
                return Err(BlazeError::Command("Truncated READ_DATA header".into()));
            }
            let chunk_offset = read_u32(bytes, 4)?;
            let total_length = read_u32(bytes, 8)?;
            let chunk_length = read_u32(bytes, 12)? as usize;
            let avail = bytes.len() - 16;
            let take = chunk_length.min(avail);
            Ok(FtsResponse::ReadData {
                status,
                chunk_offset,
                total_length,
                data: bytes[16..16 + take].to_vec(),
            })
        }
        CMD_WRITE_PACING => {
            if bytes.len() < 20 {
                return Err(BlazeError::Command("Truncated WRITE_PACING".into()));
            }
            Ok(FtsResponse::WritePacing {
                status,
                offset: read_u32(bytes, 4)?,
                truncated_time: read_u64(bytes, 8)?,
                free_space: read_u32(bytes, 16)?,
            })
        }
        CMD_DELETE_STATUS => Ok(FtsResponse::DeleteStatus { status }),
        CMD_MKDIR_STATUS => {
            let truncated_time = if bytes.len() >= 16 {
                read_u64(bytes, 8)?
            } else {
                0
            };
            Ok(FtsResponse::MkdirStatus {
                status,
                truncated_time,
            })
        }
        CMD_LISTDIR_ENTRY => {
            if bytes.len() < 28 {
                return Err(BlazeError::Command("Truncated LISTDIR_ENTRY".into()));
            }
            let path_len = read_u16(bytes, 2)? as usize;
            let entry_number = read_u32(bytes, 4)?;
            let total_entries = read_u32(bytes, 8)?;
            let flags = read_u32(bytes, 12)?;
            let modified_ns = read_u64(bytes, 16)?;
            let file_size = read_u32(bytes, 24)?;
            let avail = bytes.len() - 28;
            let take = path_len.min(avail);
            let name = String::from_utf8_lossy(&bytes[28..28 + take]).to_string();
            Ok(FtsResponse::ListDirEntry {
                status,
                entry_number,
                total_entries,
                is_dir: (flags & 1) != 0,
                modified_ns,
                file_size,
                name,
            })
        }
        CMD_MOVE_STATUS => Ok(FtsResponse::MoveStatus { status }),
        CMD_DIGEST_STATUS => {
            if bytes.len() < 12 {
                return Err(BlazeError::Command("Truncated DIGEST_STATUS".into()));
            }
            Ok(FtsResponse::DigestStatus {
                status,
                file_size: read_u32(bytes, 4)?,
                crc32: read_u32(bytes, 8)?,
            })
        }
        other => Err(BlazeError::Command(format!(
            "Unknown FTS response opcode: {other:#04x}"
        ))),
    }
}

// --- Read reassembly (handles out-of-order & dropped notifications) ---------

#[derive(Debug, Default)]
pub struct ReadAssembler {
    total_length: Option<u32>,
    chunks: BTreeMap<u32, Vec<u8>>,
}

impl ReadAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk_offset: u32, total_length: u32, data: Vec<u8>) {
        if self.total_length.is_none() {
            self.total_length = Some(total_length);
        }
        if !data.is_empty() {
            self.chunks.insert(chunk_offset, data);
        }
    }

    pub fn total_length(&self) -> Option<u32> {
        self.total_length
    }

    /// Contiguous end byte offset from 0 — the first byte not yet received.
    /// Used as `READ_PACING.chunkOffset` so dropped packets are re-requested.
    pub fn contiguous_end(&self) -> u32 {
        let mut cursor = 0u32;
        for (&off, data) in &self.chunks {
            if off > cursor {
                break;
            }
            let end = off.saturating_add(data.len() as u32);
            if end > cursor {
                cursor = end;
            }
        }
        cursor
    }

    pub fn is_complete(&self) -> bool {
        match self.total_length {
            Some(total) => self.contiguous_end() >= total,
            None => false,
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        let total = self.total_length.unwrap_or(0) as usize;
        let mut out = vec![0u8; total];
        for (off, data) in self.chunks {
            let start = off as usize;
            if start >= total {
                continue;
            }
            let copy_len = data.len().min(total - start);
            out[start..start + copy_len].copy_from_slice(&data[..copy_len]);
        }
        out
    }
}

// --- Write window tracker (v4 stop-and-wait & v5 credit-based + go-back-N) --

#[derive(Debug, Clone)]
pub struct WriteWindowTracker {
    total_size: usize,
    bytes_sent: usize,
    bytes_acked: usize,
    window_size: usize,
}

impl WriteWindowTracker {
    pub fn new(total_size: usize, protocol_version: u32) -> Self {
        let window_size = if protocol_version >= 5 {
            RECOMMENDED_WRITE_WINDOW
        } else {
            WRITE_DATA_CHUNK_BYTES
        };
        Self {
            total_size,
            bytes_sent: 0,
            bytes_acked: 0,
            window_size,
        }
    }

    pub fn bytes_sent(&self) -> usize {
        self.bytes_sent
    }

    pub fn bytes_acked(&self) -> usize {
        self.bytes_acked
    }

    pub fn is_done(&self) -> bool {
        self.bytes_acked >= self.total_size
    }

    pub fn can_send(&self) -> bool {
        self.bytes_sent < self.total_size
            && self.bytes_sent.saturating_sub(self.bytes_acked) < self.window_size
    }

    pub fn next_chunk<'a>(&mut self, data: &'a [u8], chunk_cap: usize) -> Option<(u32, &'a [u8])> {
        if !self.can_send() {
            return None;
        }
        let room_in_window = self
            .window_size
            .saturating_sub(self.bytes_sent - self.bytes_acked);
        let max_len = room_in_window
            .min(chunk_cap)
            .min(self.total_size - self.bytes_sent);
        if max_len == 0 {
            return None;
        }
        let start = self.bytes_sent;
        self.bytes_sent += max_len;
        Some((start as u32, &data[start..start + max_len]))
    }

    pub fn on_ack(&mut self, free_space: u32) {
        let acked = self.total_size.saturating_sub(free_space as usize);
        if acked > self.bytes_acked {
            self.bytes_acked = acked.min(self.total_size);
        }
        if self.bytes_acked > self.bytes_sent {
            self.bytes_sent = self.bytes_acked;
        }
    }

    /// Go-back-N rewind on stall timeout.
    pub fn rewind(&mut self) {
        self.bytes_sent = self.bytes_acked;
    }
}
