//! Discovery and safe ingestion of Blaze Companion Protocol apps from a WatchTransport.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::apps::manifest::{
    validate_and_resolve_stream_path, BlazeAppManifest, StreamKind, MAX_LINES_PER_SYNC,
    MAX_LINE_BYTES, MAX_MANIFEST_BYTES, MAX_SNAPSHOT_BYTES, MAX_STREAM_BYTES,
};
use crate::archive::ArchiveStore;
use crate::error::Result;
use crate::transport::WatchTransport;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppSyncReport {
    pub apps_synced: usize,
    pub snapshots_updated: usize,
    pub records_ingested: usize,
    pub warnings: Vec<String>,
}

/// Derive the rotated `.prev.jsonl` path for a watch stream path.
pub fn rotated_prev_path(abs_path: &str) -> String {
    if let Some(stem) = abs_path.strip_suffix(".jsonl") {
        format!("{stem}.prev.jsonl")
    } else {
        format!("{abs_path}.prev")
    }
}

fn value_as_key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn value_as_ts(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_u64().map(|u| u as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn day_from_ts(ts_utc: i64) -> Option<String> {
    if ts_utc <= 0 {
        return None;
    }
    DateTime::<Utc>::from_timestamp(ts_utc, 0).map(|dt| dt.format("%Y-%m-%d").to_string())
}

fn parse_jsonl_bytes(
    bytes: &[u8],
    key_field: &str,
    day_field: Option<&str>,
    ts_field: Option<&str>,
    source_label: &str,
    warnings: &mut Vec<String>,
) -> Vec<(String, Option<i64>, Option<String>, String)> {
    let mut rows = Vec::new();
    let mut skipped_bad = 0usize;

    for (line_idx, raw_line) in bytes.split(|b| *b == b'\n').enumerate() {
        if line_idx >= MAX_LINES_PER_SYNC {
            warnings.push(format!(
                "{source_label}: reached max {MAX_LINES_PER_SYNC} lines per sync"
            ));
            break;
        }
        // Trim trailing CR and whitespace
        let line = raw_line
            .iter()
            .copied()
            .skip_while(|b| b.is_ascii_whitespace())
            .collect::<Vec<u8>>();
        let mut end = line.len();
        while end > 0 && line[end - 1].is_ascii_whitespace() {
            end -= 1;
        }
        let trimmed = &line[..end];
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() > MAX_LINE_BYTES {
            skipped_bad += 1;
            continue;
        }
        let Ok(val) = serde_json::from_slice::<Value>(trimmed) else {
            skipped_bad += 1;
            continue;
        };
        let Some(obj) = val.as_object() else {
            skipped_bad += 1;
            continue;
        };
        let Some(record_key) = obj.get(key_field).and_then(value_as_key) else {
            skipped_bad += 1;
            continue;
        };
        let ts_utc = ts_field.and_then(|f| obj.get(f)).and_then(value_as_ts);
        let day_iso = day_field
            .and_then(|f| obj.get(f))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| s.len() >= 10)
            .map(|s| s[..10].to_string())
            .or_else(|| ts_utc.and_then(day_from_ts));

        if let Ok(compact) = serde_json::to_string(&val) {
            rows.push((record_key, ts_utc, day_iso, compact));
        }
    }

    if skipped_bad > 0 {
        warnings.push(format!(
            "{source_label}: skipped {skipped_bad} invalid or truncated line(s)"
        ));
    }

    rows
}

/// Scans `/Apps/*/blaze_manifest.json` on the watch, validates each manifest,
/// and ingests snapshot & rotating JSONL streams into the local SQLite archive.
pub fn sync_watch_apps(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
) -> Result<AppSyncReport> {
    let mut report = AppSyncReport::default();
    let entries = transport.list_dir("/Apps").unwrap_or_default();
    let now_rfc3339 = Utc::now().to_rfc3339();

    for entry in entries {
        if !entry.is_dir {
            continue;
        }
        let dir_name = entry.name.clone();
        let manifest_path = format!("/Apps/{dir_name}/blaze_manifest.json");
        let raw_manifest = match transport.read_file(&manifest_path) {
            Ok(bytes) => bytes,
            Err(_) => match crate::apps::builtin_manifest_for_folder(&dir_name) {
                Some(fallback) => {
                    let bytes = fallback.as_bytes().to_vec();
                    let _ = transport.write_file(&manifest_path, &bytes);
                    bytes
                }
                None => continue,
            },
        };
        if raw_manifest.len() > MAX_MANIFEST_BYTES {
            report.warnings.push(format!(
                "{dir_name}: blaze_manifest.json exceeds {MAX_MANIFEST_BYTES} bytes (skipped)"
            ));
            continue;
        }

        let manifest = match BlazeAppManifest::parse_and_validate(&raw_manifest, &dir_name) {
            Ok(m) => m,
            Err(e) => {
                report
                    .warnings
                    .push(format!("{dir_name}: invalid blaze_manifest.json ({e})"));
                continue;
            }
        };

        let manifest_json = match serde_json::to_string(&manifest) {
            Ok(s) => s,
            Err(e) => {
                report
                    .warnings
                    .push(format!("{dir_name}: serialize manifest failed ({e})"));
                continue;
            }
        };

        if let Err(e) = store.upsert_watch_app(
            &manifest.app_id,
            &dir_name,
            &manifest.name,
            &manifest.category,
            &manifest.icon,
            &manifest_json,
            &now_rfc3339,
        ) {
            report
                .warnings
                .push(format!("{}: save app metadata failed ({e})", manifest.name));
            continue;
        }
        report.apps_synced += 1;

        for stream in &manifest.streams {
            let abs_path = match validate_and_resolve_stream_path(&dir_name, &stream.path) {
                Ok(p) => p,
                Err(e) => {
                    report
                        .warnings
                        .push(format!("{} stream '{}': {e}", manifest.name, stream.id));
                    continue;
                }
            };

            match stream.kind {
                StreamKind::Snapshot => {
                    if let Ok((len, crc)) = transport.digest_crc32(&abs_path) {
                        if len > 0
                            && store.get_watch_file_digest(&abs_path).ok().flatten()
                                == Some((len, crc))
                        {
                            continue;
                        }
                    }
                    let Ok(bytes) = transport.read_file(&abs_path) else {
                        continue;
                    };
                    if bytes.len() > MAX_SNAPSHOT_BYTES {
                        report.warnings.push(format!(
                            "{} snapshot '{}' exceeds {MAX_SNAPSHOT_BYTES} bytes (skipped)",
                            manifest.name, stream.id
                        ));
                        continue;
                    }
                    let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                        report.warnings.push(format!(
                            "{} snapshot '{}': invalid JSON",
                            manifest.name, stream.id
                        ));
                        continue;
                    };
                    if !val.is_object() {
                        report.warnings.push(format!(
                            "{} snapshot '{}': expected JSON object",
                            manifest.name, stream.id
                        ));
                        continue;
                    }
                    if let Ok(compact) = serde_json::to_string(&val) {
                        if store
                            .upsert_app_snapshot(
                                &manifest.app_id,
                                &stream.id,
                                &now_rfc3339,
                                &compact,
                            )
                            .is_ok()
                        {
                            report.snapshots_updated += 1;
                            let _ = store.set_watch_file_digest(
                                &abs_path,
                                bytes.len() as u64,
                                crc32fast::hash(&bytes),
                            );
                        }
                    }
                }
                StreamKind::Jsonl => {
                    let Some(key_field) = stream.key_field.as_deref() else {
                        continue;
                    };
                    let prev_path = rotated_prev_path(&abs_path);
                    let mut batch = Vec::new();
                    let mut ingested_digests = Vec::new();

                    // Ingest rotated `.prev.jsonl` first so active file overwrites duplicates.
                    for path in [&prev_path, &abs_path] {
                        if let Ok((len, crc)) = transport.digest_crc32(path) {
                            if len > 0
                                && store.get_watch_file_digest(path).ok().flatten()
                                    == Some((len, crc))
                            {
                                continue;
                            }
                        }
                        let Ok(bytes) = transport.read_file(path) else {
                            continue;
                        };
                        if bytes.len() > MAX_STREAM_BYTES {
                            report.warnings.push(format!(
                                "{} stream '{}' file '{path}' exceeds {MAX_STREAM_BYTES} bytes (skipped)",
                                manifest.name, stream.id
                            ));
                            continue;
                        }
                        let mut parsed = parse_jsonl_bytes(
                            &bytes,
                            key_field,
                            stream.day_field.as_deref(),
                            stream.ts_field.as_deref(),
                            path,
                            &mut report.warnings,
                        );
                        ingested_digests.push((
                            path.as_str(),
                            bytes.len() as u64,
                            crc32fast::hash(&bytes),
                        ));
                        batch.append(&mut parsed);
                    }

                    if !batch.is_empty() {
                        match store.upsert_app_records_batch(&manifest.app_id, &stream.id, &batch) {
                            Ok(n) => {
                                report.records_ingested += n;
                                for (path, len, crc) in ingested_digests {
                                    let _ = store.set_watch_file_digest(path, len, crc);
                                }
                            }
                            Err(e) => report.warnings.push(format!(
                                "{} stream '{}': database write failed ({e})",
                                manifest.name, stream.id
                            )),
                        }
                    }
                }
            }
        }
    }

    Ok(report)
}
