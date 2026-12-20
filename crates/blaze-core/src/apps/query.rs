//! Query and formula-safe export helpers for archived watch app data.

use std::collections::{BTreeMap, HashSet};

use chrono::{Duration, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::apps::manifest::{BlazeAppManifest, StreamKind, WidgetSpec};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarAppBadge {
    pub app_id: String,
    pub app_name: String,
    pub accent: String,
    pub day_iso: String,
    pub label: String,
    pub value: f64,
    pub formatted: String,
}

struct DailyBadgeSpec {
    stream_id: String,
    field: String,
    label: String,
    unit: Option<String>,
    format: Option<String>,
}

/// Generically pick the primary daily numeric metric for a Watch App from its manifest.
fn resolve_daily_badge_spec(manifest: &BlazeAppManifest) -> Option<DailyBadgeSpec> {
    let daily_streams: HashSet<&str> = manifest
        .streams
        .iter()
        .filter(|s| s.kind == StreamKind::Jsonl && s.day_field.is_some())
        .map(|s| s.id.as_str())
        .collect();
    if daily_streams.is_empty() {
        return None;
    }

    // 1. Explicit calendar heatmap on a daily stream
    for w in &manifest.widgets {
        if let WidgetSpec::CalendarHeatmap {
            title,
            stream,
            value_field,
            ..
        } = w
        {
            if daily_streams.contains(stream.as_str()) {
                return Some(DailyBadgeSpec {
                    stream_id: stream.clone(),
                    field: value_field.clone(),
                    label: title.clone(),
                    unit: None,
                    format: None,
                });
            }
        }
    }

    // 2. Primary series of a line_chart or bar_chart backed by a daily stream
    for w in &manifest.widgets {
        match w {
            WidgetSpec::LineChart {
                stream,
                series,
                y_unit,
                ..
            }
            | WidgetSpec::BarChart {
                stream,
                series,
                y_unit,
                ..
            } if daily_streams.contains(stream.as_str()) => {
                if let Some(first) = series.first() {
                    return Some(DailyBadgeSpec {
                        stream_id: stream.clone(),
                        field: first.field.clone(),
                        label: first.label.clone(),
                        unit: y_unit.clone(),
                        format: None,
                    });
                }
            }
            _ => {}
        }
    }

    // 3. First KPI item backed by a daily stream
    for w in &manifest.widgets {
        if let WidgetSpec::KpiRow { items, .. } = w {
            for item in items {
                if daily_streams.contains(item.stream.as_str()) {
                    return Some(DailyBadgeSpec {
                        stream_id: item.stream.clone(),
                        field: item.field.clone(),
                        label: item.label.clone(),
                        unit: item.unit.clone(),
                        format: item.format.clone(),
                    });
                }
            }
        }
    }

    // 4. First non-day column of a table backed by a daily stream
    for w in &manifest.widgets {
        if let WidgetSpec::Table {
            stream, columns, ..
        } = w
        {
            if daily_streams.contains(stream.as_str()) {
                let day_field = manifest
                    .streams
                    .iter()
                    .find(|s| s.id == *stream)
                    .and_then(|s| s.day_field.as_deref());
                for col in columns {
                    if Some(col.field.as_str()) != day_field {
                        return Some(DailyBadgeSpec {
                            stream_id: stream.clone(),
                            field: col.field.clone(),
                            label: col.label.clone(),
                            unit: col.unit.clone(),
                            format: col.format.clone(),
                        });
                    }
                }
            }
        }
    }

    None
}

fn format_badge_value(value: f64, unit: Option<&str>, format: Option<&str>) -> String {
    if format == Some("percent") || unit == Some("%") {
        return format!("{}%", value.round() as i64);
    }
    let suffix = match unit {
        Some(u) if !u.trim().is_empty() => format!(" {}", u.trim()),
        _ => String::new(),
    };
    if format == Some("integer") || value.fract().abs() < 1e-6 {
        format!("{}{}", value.round() as i64, suffix)
    } else {
        format!("{:.1}{}", value, suffix)
    }
}

/// Return daily numeric summary badges across all archived Watch Apps for `[oldest_iso, newest_iso]`.
pub fn list_calendar_app_badges(
    store: &ArchiveStore,
    oldest_iso: &str,
    newest_iso: &str,
) -> Result<Vec<CalendarAppBadge>> {
    let apps = store.list_watch_apps()?;
    let mut out = Vec::new();
    for row in apps {
        let Ok(manifest) = serde_json::from_str::<BlazeAppManifest>(&row.manifest_json) else {
            continue;
        };
        let Some(spec) = resolve_daily_badge_spec(&manifest) else {
            continue;
        };
        let records = store.query_app_records_day_range(
            &row.app_id,
            &spec.stream_id,
            oldest_iso,
            newest_iso,
        )?;
        // Deduplicate to the latest record per day_iso for this app
        let mut by_day: BTreeMap<String, f64> = BTreeMap::new();
        for (day_iso, payload_json) in records {
            let Ok(val) = serde_json::from_str::<Value>(&payload_json) else {
                continue;
            };
            if let Some(num) = val.get(&spec.field).and_then(|v| v.as_f64()) {
                if num.is_finite() {
                    by_day.insert(day_iso, num);
                }
            }
        }
        for (day_iso, value) in by_day {
            let formatted = format_badge_value(value, spec.unit.as_deref(), spec.format.as_deref());
            out.push(CalendarAppBadge {
                app_id: row.app_id.clone(),
                app_name: row.name.clone(),
                accent: manifest.accent.clone(),
                day_iso,
                label: spec.label.clone(),
                value,
                formatted,
            });
        }
    }
    Ok(out)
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
