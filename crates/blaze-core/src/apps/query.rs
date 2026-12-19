//! Query and formula-safe export helpers for archived watch app data.

use std::collections::BTreeMap;

use chrono::{Duration, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::apps::manifest::BlazeAppManifest;
use crate::archive::ArchiveStore;
use crate::error::{BlazeError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchAppSummary {
    pub app_id: String,
    pub name: String,
    pub category: String,
    pub icon: String,
    pub accent: String,
    pub last_synced_at: String,
    pub total_records: usize,
    pub latest_day: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppDashboardData {
    pub summary: WatchAppSummary,
    pub manifest: BlazeAppManifest,
    pub snapshots: BTreeMap<String, Value>,
    pub streams: BTreeMap<String, Vec<Value>>,
    pub stream_counts: BTreeMap<String, usize>,
}

pub fn list_watch_apps(store: &ArchiveStore) -> Result<Vec<WatchAppSummary>> {
    let rows = store.list_watch_apps()?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let accent = serde_json::from_str::<BlazeAppManifest>(&row.manifest_json)
            .map(|m| m.accent)
            .unwrap_or_else(|_| "accent".into());
        let (total_records, latest_day) = store.watch_app_stats(&row.app_id)?;
        out.push(WatchAppSummary {
            app_id: row.app_id,
            name: row.name,
            category: row.category,
            icon: row.icon,
            accent,
            last_synced_at: row.last_synced_at,
            total_records,
            latest_day,
        });
    }
    Ok(out)
}

pub fn get_app_dashboard(
    store: &ArchiveStore,
    app_id: &str,
    days_back: Option<u32>,
) -> Result<AppDashboardData> {
    let id_upper = app_id.trim().to_ascii_uppercase();
    let row = store
        .get_watch_app(&id_upper)?
        .ok_or_else(|| BlazeError::NotFound(format!("Watch app '{id_upper}' not found")))?;
    let manifest: BlazeAppManifest = serde_json::from_str(&row.manifest_json)?;
    let (total_records, latest_day) = store.watch_app_stats(&id_upper)?;
    let summary = WatchAppSummary {
        app_id: row.app_id,
        name: row.name,
        category: row.category,
        icon: row.icon,
        accent: manifest.accent.clone(),
        last_synced_at: row.last_synced_at,
        total_records,
        latest_day,
    };

    let mut snapshots = BTreeMap::new();
    for (stream_id, payload) in store.get_app_snapshots(&id_upper)? {
        if let Ok(val) = serde_json::from_str::<Value>(&payload) {
            snapshots.insert(stream_id, val);
        }
    }

    let cutoff_day = days_back.map(|d| {
        (Local::now().date_naive() - Duration::days(d as i64))
            .format("%Y-%m-%d")
            .to_string()
    });
    let cutoff_ts = days_back.map(|d| (Local::now() - Duration::days(d as i64)).timestamp());

    let mut streams = BTreeMap::new();
    let mut stream_counts = BTreeMap::new();
    for st in &manifest.streams {
        let total = store.count_app_records(&id_upper, &st.id)?;
        stream_counts.insert(st.id.clone(), total);
        let raw_records =
            store.query_app_records(&id_upper, &st.id, cutoff_day.as_deref(), cutoff_ts)?;
        let parsed: Vec<Value> = raw_records
            .into_iter()
            .filter_map(|s| serde_json::from_str::<Value>(&s).ok())
            .collect();
        streams.insert(st.id.clone(), parsed);
    }

    Ok(AppDashboardData {
        summary,
        manifest,
        snapshots,
        streams,
        stream_counts,
    })
}

/// Neutralize CSV spreadsheet formula injection and apply RFC-4180 quoting.
fn sanitize_csv_cell(raw: &str) -> String {
    let trimmed = raw.trim_start();
    let needs_prefix = trimmed
        .chars()
        .next()
        .map(|c| matches!(c, '=' | '+' | '-' | '@' | '\t' | '\r'))
        .unwrap_or(false);
    let safe = if needs_prefix {
        format!("'{raw}")
    } else {
        raw.to_string()
    };
    if safe.contains(',') || safe.contains('"') || safe.contains('\n') || safe.contains('\r') {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

fn json_cell_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

pub fn export_stream_csv(records: &[Value], columns: Option<&[String]>) -> String {
    let keys: Vec<String> = if let Some(cols) = columns {
        cols.to_vec()
    } else {
        let mut seen = Vec::new();
        for rec in records {
            if let Some(obj) = rec.as_object() {
                for k in obj.keys() {
                    if !seen.contains(k) {
                        seen.push(k.clone());
                    }
                }
            }
        }
        seen
    };

    let mut out = String::new();
    let header: Vec<String> = keys.iter().map(|k| sanitize_csv_cell(k)).collect();
    out.push_str(&header.join(","));
    out.push('\n');

    for rec in records {
        let obj = rec.as_object();
        let row: Vec<String> = keys
            .iter()
            .map(|k| {
                let s = json_cell_to_string(obj.and_then(|m| m.get(k)));
                sanitize_csv_cell(&s)
            })
            .collect();
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

pub fn export_stream_json(records: &[Value]) -> Result<String> {
    Ok(serde_json::to_string_pretty(records)?)
}
