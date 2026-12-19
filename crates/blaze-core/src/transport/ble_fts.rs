//! Wireless UNA Watch transport over BLE File Transfer Service (`0xFEBB`, v4 & v5).

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use btleplug::api::{
    Central, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType,
};
use btleplug::platform::{Adapter, Manager, Peripheral};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{BlazeError, Result};
use crate::transport::ble_protocol::{
    decode_response, encode_delete, encode_digest, encode_listdir, encode_mkdir, encode_read,
    encode_read_pacing, encode_write, encode_write_data, normalize_watch_path, status_name,
    FtsResponse, ReadAssembler, WriteWindowTracker, BATTERY_LEVEL_CHAR_UUID,
    FIRMWARE_REV_CHAR_UUID, STATUS_NO_FILE, STATUS_OK, WRITE_DATA_CHUNK_BYTES,
};
pub use crate::transport::ble_protocol::{
    FTS_RAW_CHAR_UUID, FTS_SERVICE_UUID, FTS_VERSION_CHAR_UUID, RECOMMENDED_READ_WINDOW,
    RECOMMENDED_WRITE_WINDOW,
};
use crate::transport::{TransportKind, WatchEntry, WatchTransport};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BleWatchDevice {
    pub id: String,
    pub name: String,
    pub rssi: Option<i16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BleWatchInfo {
    pub id: String,
    pub name: String,
    pub protocol_version: u32,
    pub battery_pct: Option<u8>,
    pub firmware: Option<String>,
}

fn unix_now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

async fn get_adapter() -> Result<Adapter> {
    let manager = Manager::new()
        .await
        .map_err(|e| BlazeError::Command(format!("Bluetooth unavailable: {e}")))?;
    let adapters = manager
        .adapters()
        .await
        .map_err(|e| BlazeError::Command(format!("Failed to list Bluetooth adapters: {e}")))?;
    adapters
        .into_iter()
        .next()
        .ok_or_else(|| BlazeError::Command("No Bluetooth adapter found.".into()))
}

fn is_una_peripheral(name: Option<&str>, services: &[Uuid]) -> bool {
    let fts_uuid = Uuid::parse_str(FTS_SERVICE_UUID).ok();
    if let Some(u) = fts_uuid {
        if services.contains(&u) {
            return true;
        }
    }
    name.map(|n| n.to_lowercase().contains("una"))
        .unwrap_or(false)
}

async fn scan_peripherals(duration: Duration) -> Result<Vec<(Peripheral, BleWatchDevice)>> {
    let adapter = get_adapter().await?;
    adapter
        .start_scan(ScanFilter::default())
        .await
        .map_err(|e| BlazeError::Command(format!("BLE scan failed: {e}")))?;
    tokio::time::sleep(duration).await;
    let _ = adapter.stop_scan().await;

    let peripherals = adapter
        .peripherals()
        .await
        .map_err(|e| BlazeError::Command(format!("BLE peripheral query failed: {e}")))?;

    let mut found: HashMap<String, (Peripheral, BleWatchDevice)> = HashMap::new();
    for p in peripherals {
        let Ok(Some(props)) = p.properties().await else {
            continue;
        };
        let local_name = props.local_name.as_deref();
        if !is_una_peripheral(local_name, &props.services) {
            continue;
        }
        let id = p.id().to_string();
        let name = local_name
            .filter(|s| !s.is_empty())
            .unwrap_or("UNA Watch")
            .to_string();
        let dev = BleWatchDevice {
            id: id.clone(),
            name,
            rssi: props.rssi,
        };
        found.insert(id, (p, dev));
    }

    let mut list: Vec<(Peripheral, BleWatchDevice)> = found.into_values().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.1.rssi.unwrap_or(-127)));
    Ok(list)
}

/// Scan for nearby UNA Watches advertising BLE FTS (`0xFEBB`) or "UNA" in their name.
pub fn scan_ble_watches(duration: Duration) -> Result<Vec<BleWatchDevice>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| BlazeError::Command(e.to_string()))?;
    let list = rt.block_on(scan_peripherals(duration))?;
    Ok(list.into_iter().map(|(_, dev)| dev).collect())
}

enum WorkerCmd {
    ListDir(String, mpsc::Sender<Result<Vec<WatchEntry>>>),
    ReadFile(String, mpsc::Sender<Result<Vec<u8>>>),
    WriteFile(String, Vec<u8>, mpsc::Sender<Result<()>>),
    DeleteFile(String, mpsc::Sender<Result<()>>),
    MkdirAll(String, mpsc::Sender<Result<()>>),
    Digest(String, mpsc::Sender<Result<(u64, u32)>>),
    Disconnect(mpsc::Sender<Result<()>>),
}

struct BleSession {
    peripheral: Peripheral,
    raw_char: Characteristic,
    protocol_version: u32,
    notifs: std::pin::Pin<Box<dyn futures::Stream<Item = btleplug::api::ValueNotification> + Send>>,
}

impl BleSession {
    async fn send_cmd(&self, payload: &[u8]) -> Result<()> {
        self.peripheral
            .write(&self.raw_char, payload, WriteType::WithoutResponse)
            .await
            .map_err(|e| BlazeError::Command(format!("BLE write failed: {e}")))
    }

    async fn next_response(&mut self, timeout: Duration) -> Result<Option<FtsResponse>> {
        match tokio::time::timeout(timeout, self.notifs.next()).await {
            Ok(Some(n)) => Ok(Some(decode_response(&n.value)?)),
            Ok(None) => Err(BlazeError::WatchNotConnected(
                "BLE notification stream closed".into(),
            )),
            Err(_) => Ok(None),
        }
    }

    async fn drain_notifications(&mut self) {
        while let Ok(Some(_)) =
            tokio::time::timeout(Duration::from_millis(50), self.notifs.next()).await
        {}
    }

    async fn list_dir(&mut self, abs_path: &str) -> Result<Vec<WatchEntry>> {
        let path = normalize_watch_path(abs_path)?;
        self.drain_notifications().await;
        self.send_cmd(&encode_listdir(&path)).await?;

        let prefix = if path == "/" { "" } else { path.as_str() };
        let mut entries = Vec::new();
        loop {
            let Some(resp) = self.next_response(Duration::from_secs(6)).await? else {
                return Err(BlazeError::Command(format!(
                    "BLE LISTDIR timed out for '{path}'"
                )));
            };
            match resp {
                FtsResponse::ListDirEntry {
                    status,
                    entry_number,
                    total_entries,
                    is_dir,
                    modified_ns,
                    file_size,
                    name,
                } => {
                    if status == STATUS_NO_FILE {
                        return Ok(Vec::new());
                    }
                    if status != STATUS_OK {
                        return Err(BlazeError::Command(format!(
                            "BLE LISTDIR '{path}' failed: {}",
                            status_name(status)
                        )));
                    }
                    if entry_number == total_entries && name.is_empty() {
                        break;
                    }
                    if name.is_empty()
                        || name.starts_with("._")
                        || name == ".DS_Store"
                        || name == ".Spotlight-V100"
                    {
                        continue;
                    }
                    entries.push(WatchEntry {
                        path: format!("{prefix}/{name}"),
                        name,
                        is_dir,
                        size: if is_dir { 0 } else { file_size as u64 },
                        modified_ns: Some(modified_ns),
                    });
                }
                _ => continue,
            }
        }
        entries.sort_by_key(|a| a.name.to_lowercase());
        Ok(entries)
    }

    async fn read_file(&mut self, abs_path: &str) -> Result<Vec<u8>> {
        let path = normalize_watch_path(abs_path)?;
        self.drain_notifications().await;
        self.send_cmd(&encode_read(&path, 0, RECOMMENDED_READ_WINDOW))
            .await?;

        let mut assembler = ReadAssembler::new();
        let mut stalls = 0u8;
        let mut received_since_pace = 0u32;

        loop {
            match self.next_response(Duration::from_millis(1200)).await? {
                Some(FtsResponse::ReadData {
                    status,
                    chunk_offset,
                    total_length,
                    data,
                }) => {
                    if status != STATUS_OK {
                        return Err(BlazeError::Command(format!(
                            "BLE READ '{path}' failed: {}",
                            status_name(status)
                        )));
                    }
                    stalls = 0;
                    received_since_pace += data.len() as u32;
                    assembler.push(chunk_offset, total_length, data);
                    if assembler.is_complete() {
                        return Ok(assembler.into_bytes());
                    }
                    if self.protocol_version < 5 || received_since_pace >= RECOMMENDED_READ_WINDOW {
                        received_since_pace = 0;
                        let next_off = assembler.contiguous_end();
                        self.send_cmd(&encode_read_pacing(next_off, RECOMMENDED_READ_WINDOW))
                            .await?;
                    }
                }
                Some(_) => continue,
                None => {
                    stalls += 1;
                    if stalls > 4 {
                        return Err(BlazeError::Command(format!(
                            "BLE READ timed out for '{path}' at byte {}",
                            assembler.contiguous_end()
                        )));
                    }
                    received_since_pace = 0;
                    let next_off = assembler.contiguous_end();
                    self.send_cmd(&encode_read_pacing(next_off, RECOMMENDED_READ_WINDOW))
                        .await?;
                }
            }
        }
    }

    async fn mkdir_single(&mut self, path: &str) -> Result<()> {
        self.drain_notifications().await;
        self.send_cmd(&encode_mkdir(path, unix_now_ns())).await?;
        match self.next_response(Duration::from_secs(5)).await? {
            Some(FtsResponse::MkdirStatus { status, .. }) if status == STATUS_OK => Ok(()),
            Some(FtsResponse::MkdirStatus { .. }) => {
                // Watch returns generic ERROR if directory already exists; confirm via LISTDIR.
                let _ = self.list_dir(path).await?;
                Ok(())
            }
            Some(other) => Err(BlazeError::Command(format!(
                "Unexpected BLE MKDIR response: {other:?}"
            ))),
            None => Err(BlazeError::Command(format!(
                "BLE MKDIR timed out for '{path}'"
            ))),
        }
    }

    async fn mkdir_all(&mut self, abs_path: &str) -> Result<()> {
        let path = normalize_watch_path(abs_path)?;
        if path == "/" {
            return Ok(());
        }
        let mut cur = String::new();
        for seg in path.trim_start_matches('/').split('/') {
            if seg.is_empty() {
                continue;
            }
            cur.push('/');
            cur.push_str(seg);
            self.mkdir_single(&cur).await?;
        }
        Ok(())
    }

    async fn digest_crc32(&mut self, abs_path: &str) -> Result<(u64, u32)> {
        let path = normalize_watch_path(abs_path)?;
        if self.protocol_version < 5 {
            let bytes = self.read_file(&path).await?;
            return Ok((bytes.len() as u64, crc32fast::hash(&bytes)));
        }
        self.drain_notifications().await;
        self.send_cmd(&encode_digest(&path)).await?;
        match self.next_response(Duration::from_secs(8)).await? {
            Some(FtsResponse::DigestStatus {
                status,
                file_size,
                crc32,
            }) if status == STATUS_OK => Ok((file_size as u64, crc32)),
            Some(FtsResponse::DigestStatus { status, .. }) => Err(BlazeError::Command(format!(
                "BLE DIGEST '{path}' failed: {}",
                status_name(status)
            ))),
            Some(other) => Err(BlazeError::Command(format!(
                "Unexpected BLE DIGEST response: {other:?}"
            ))),
            None => Err(BlazeError::Command(format!(
                "BLE DIGEST timed out for '{path}'"
            ))),
        }
    }

    async fn write_file(&mut self, abs_path: &str, data: &[u8]) -> Result<()> {
        let path = normalize_watch_path(abs_path)?;
        if let Some(pos) = path.rfind('/') {
            if pos > 0 {
                let _ = self.mkdir_all(&path[..pos]).await;
            }
        }
        self.drain_notifications().await;
        self.send_cmd(&encode_write(&path, 0, unix_now_ns(), data.len() as u32))
            .await?;

        // Initial WRITE_PACING ACK
        match self.next_response(Duration::from_secs(6)).await? {
            Some(FtsResponse::WritePacing { status, .. }) if status == STATUS_OK => {}
            Some(FtsResponse::WritePacing { status, .. }) => {
                return Err(BlazeError::Command(format!(
                    "BLE WRITE '{path}' rejected: {}",
                    status_name(status)
                )));
            }
            _ => {
                return Err(BlazeError::Command(format!(
                    "BLE WRITE '{path}' timed out waiting for initial ACK"
                )));
            }
        }

        let mut tracker = WriteWindowTracker::new(data.len(), self.protocol_version);
        let mut retries = 0u8;

        while !tracker.is_done() {
            while let Some((off, chunk)) = tracker.next_chunk(data, WRITE_DATA_CHUNK_BYTES) {
                self.send_cmd(&encode_write_data(off, chunk)).await?;
            }
            match self.next_response(Duration::from_millis(1500)).await? {
                Some(FtsResponse::WritePacing {
                    status, free_space, ..
                }) => {
                    if status != STATUS_OK {
                        return Err(BlazeError::Command(format!(
                            "BLE WRITE_DATA '{path}' failed: {}",
                            status_name(status)
                        )));
                    }
                    let prev = tracker.bytes_acked();
                    tracker.on_ack(free_space);
                    if tracker.bytes_acked() > prev {
                        retries = 0;
                    }
                }
                Some(_) => continue,
                None => {
                    retries += 1;
                    if retries > 5 {
                        return Err(BlazeError::Command(format!(
                            "BLE WRITE '{path}' stalled at {}/{} bytes",
                            tracker.bytes_acked(),
                            data.len()
                        )));
                    }
                    tracker.rewind();
                }
            }
        }

        self.drain_notifications().await;

        if self.protocol_version >= 5 {
            let expected_crc = crc32fast::hash(data);
            let (remote_size, remote_crc) = self.digest_crc32(&path).await?;
            if remote_size != data.len() as u64 || remote_crc != expected_crc {
                return Err(BlazeError::CrcMismatch {
                    path,
                    expected: expected_crc,
                    actual: remote_crc,
                });
            }
        }
        Ok(())
    }

    async fn delete_file(&mut self, abs_path: &str) -> Result<()> {
        let path = normalize_watch_path(abs_path)?;
        self.drain_notifications().await;
        self.send_cmd(&encode_delete(&path)).await?;
        match self.next_response(Duration::from_secs(6)).await? {
            Some(FtsResponse::DeleteStatus { status })
                if status == STATUS_OK || status == STATUS_NO_FILE =>
            {
                Ok(())
            }
            Some(FtsResponse::DeleteStatus { status }) => Err(BlazeError::Command(format!(
                "BLE DELETE '{path}' failed: {}",
                status_name(status)
            ))),
            Some(other) => Err(BlazeError::Command(format!(
                "Unexpected BLE DELETE response: {other:?}"
            ))),
            None => Err(BlazeError::Command(format!(
                "BLE DELETE timed out for '{path}'"
            ))),
        }
    }
}

pub struct BleFtsTransport {
    tx: Mutex<mpsc::Sender<WorkerCmd>>,
    info: BleWatchInfo,
}

impl BleFtsTransport {
    /// Scan for a UNA Watch, connect over BLE, negotiate FTS v4/v5, and start the worker thread.
    pub fn connect(device_id: Option<&str>, scan_timeout: Duration) -> Result<Self> {
        let want_id = device_id.map(|s| s.to_string());
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<BleWatchInfo>>();

        thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = ready_tx.send(Err(BlazeError::Command(e.to_string())));
                    return;
                }
            };

            let session_res = rt.block_on(async {
                let devices = scan_peripherals(scan_timeout).await?;
                let (peripheral, dev) = match want_id {
                    Some(ref id) => {
                        devices
                            .into_iter()
                            .find(|(_, d)| d.id == *id)
                            .ok_or_else(|| {
                                BlazeError::WatchNotConnected(format!("BLE watch '{id}' not found"))
                            })?
                    }
                    None => devices.into_iter().next().ok_or_else(|| {
                        BlazeError::WatchNotConnected(
                            "No UNA Watch found over Bluetooth. Ensure it is awake and paired."
                                .into(),
                        )
                    })?,
                };

                peripheral
                    .connect()
                    .await
                    .map_err(|e| BlazeError::Command(format!("BLE connect failed: {e}")))?;
                peripheral.discover_services().await.map_err(|e| {
                    BlazeError::Command(format!("BLE service discovery failed: {e}"))
                })?;

                let chars = peripheral.characteristics();
                let ver_uuid = Uuid::parse_str(FTS_VERSION_CHAR_UUID).unwrap();
                let raw_uuid = Uuid::parse_str(FTS_RAW_CHAR_UUID).unwrap();
                let bat_uuid = Uuid::parse_str(BATTERY_LEVEL_CHAR_UUID).unwrap();
                let fw_uuid = Uuid::parse_str(FIRMWARE_REV_CHAR_UUID).unwrap();

                let raw_char = chars
                    .iter()
                    .find(|c| c.uuid == raw_uuid)
                    .cloned()
                    .ok_or_else(|| {
                        BlazeError::Command(
                            "Watch does not expose BLE FTS Raw Transfer characteristic (ADAF0002)"
                                .into(),
                        )
                    })?;

                let protocol_version =
                    if let Some(ver_char) = chars.iter().find(|c| c.uuid == ver_uuid) {
                        match peripheral.read(ver_char).await {
                            Ok(b) if b.len() >= 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                            _ => 4,
                        }
                    } else {
                        4
                    };

                let battery_pct = if let Some(bat_char) = chars.iter().find(|c| c.uuid == bat_uuid)
                {
                    peripheral
                        .read(bat_char)
                        .await
                        .ok()
                        .and_then(|b| b.first().copied())
                } else {
                    None
                };

                let firmware = if let Some(fw_char) = chars.iter().find(|c| c.uuid == fw_uuid) {
                    peripheral
                        .read(fw_char)
                        .await
                        .ok()
                        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
                        .filter(|s| !s.is_empty())
                } else {
                    None
                };

                peripheral
                    .subscribe(&raw_char)
                    .await
                    .map_err(|e| BlazeError::Command(format!("BLE subscribe failed: {e}")))?;
                let notifs = peripheral
                    .notifications()
                    .await
                    .map_err(|e| BlazeError::Command(format!("BLE notifications failed: {e}")))?;

                let info = BleWatchInfo {
                    id: dev.id,
                    name: dev.name,
                    protocol_version,
                    battery_pct,
                    firmware,
                };
                Ok((
                    BleSession {
                        peripheral,
                        raw_char,
                        protocol_version,
                        notifs,
                    },
                    info,
                ))
            });

            let (mut session, info) = match session_res {
                Ok(pair) => pair,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(info));

            while let Ok(cmd) = cmd_rx.recv() {
                match cmd {
                    WorkerCmd::ListDir(path, reply) => {
                        let _ = reply.send(rt.block_on(session.list_dir(&path)));
                    }
                    WorkerCmd::ReadFile(path, reply) => {
                        let _ = reply.send(rt.block_on(session.read_file(&path)));
                    }
                    WorkerCmd::WriteFile(path, data, reply) => {
                        let _ = reply.send(rt.block_on(session.write_file(&path, &data)));
                    }
                    WorkerCmd::DeleteFile(path, reply) => {
                        let _ = reply.send(rt.block_on(session.delete_file(&path)));
                    }
                    WorkerCmd::MkdirAll(path, reply) => {
                        let _ = reply.send(rt.block_on(session.mkdir_all(&path)));
                    }
                    WorkerCmd::Digest(path, reply) => {
                        let _ = reply.send(rt.block_on(session.digest_crc32(&path)));
                    }
                    WorkerCmd::Disconnect(reply) => {
                        let _ = rt.block_on(session.peripheral.disconnect());
                        let _ = reply.send(Ok(()));
                        break;
                    }
                }
            }
        });

        let info = ready_rx
            .recv()
            .map_err(|_| BlazeError::Command("BLE worker exited unexpectedly".into()))??;

        Ok(Self {
            tx: Mutex::new(cmd_tx),
            info,
        })
    }

    pub fn info(&self) -> &BleWatchInfo {
        &self.info
    }

    pub fn disconnect(&self) {
        let (reply_tx, reply_rx) = mpsc::channel();
        if let Ok(tx) = self.tx.lock() {
            if tx.send(WorkerCmd::Disconnect(reply_tx)).is_ok() {
                let _ = reply_rx.recv_timeout(Duration::from_secs(3));
            }
        }
    }

    fn call<T>(&self, make_cmd: impl FnOnce(mpsc::Sender<Result<T>>) -> WorkerCmd) -> Result<T> {
        let (reply_tx, reply_rx) = mpsc::channel();
        let tx = self
            .tx
            .lock()
            .map_err(|_| BlazeError::Command("BLE transport lock poisoned".into()))?;
        tx.send(make_cmd(reply_tx))
            .map_err(|_| BlazeError::WatchNotConnected("BLE connection closed".into()))?;
        drop(tx);
        reply_rx
            .recv()
            .map_err(|_| BlazeError::WatchNotConnected("BLE worker disconnected".into()))?
    }
}

impl WatchTransport for BleFtsTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::BleFts
    }

    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>> {
        let p = abs_path.to_string();
        self.call(|r| WorkerCmd::ListDir(p, r))
    }

    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        let p = abs_path.to_string();
        self.call(|r| WorkerCmd::ReadFile(p, r))
    }

    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        let p = abs_path.to_string();
        let d = data.to_vec();
        self.call(|r| WorkerCmd::WriteFile(p, d, r))
    }

    fn delete_file(&self, abs_path: &str) -> Result<()> {
        let p = abs_path.to_string();
        self.call(|r| WorkerCmd::DeleteFile(p, r))
    }

    fn mkdir_all(&self, abs_path: &str) -> Result<()> {
        let p = abs_path.to_string();
        self.call(|r| WorkerCmd::MkdirAll(p, r))
    }

    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let p = abs_path.to_string();
        self.call(|r| WorkerCmd::Digest(p, r))
    }
}
