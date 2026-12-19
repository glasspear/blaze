//! Schema v1 manifest types and strict security validation for Blaze Companion Protocol apps.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::{BlazeError, Result};

pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024;
pub const MAX_STREAM_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = 4 * 1024;
pub const MAX_LINES_PER_SYNC: usize = 50_000;
pub const MAX_STREAMS: usize = 8;
pub const MAX_WIDGETS: usize = 24;

const ALLOWED_CATEGORIES: &[&str] = &["recovery", "habits", "sport", "health", "utility"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Jsonl,
    Snapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamSpec {
    pub id: String,
    pub kind: StreamKind,
    pub path: String,
    #[serde(default)]
    pub key_field: Option<String>,
    #[serde(default)]
    pub day_field: Option<String>,
    #[serde(default)]
    pub ts_field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KpiItemSpec {
    pub label: String,
    pub stream: String,
    pub field: String,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesSpec {
    pub field: String,
    pub label: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub dashed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateStyleSpec {
    pub value: i64,
    pub label: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableColumnSpec {
    pub field: String,
    pub label: String,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuadrantLabelsSpec {
    pub top_right: String,
    pub top_left: String,
    pub bottom_right: String,
    pub bottom_left: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WidgetSpec {
    KpiRow {
        #[serde(default)]
        title: Option<String>,
        items: Vec<KpiItemSpec>,
    },
    LineChart {
        title: String,
        stream: String,
        x_field: String,
        series: Vec<SeriesSpec>,
        #[serde(default)]
        y_unit: Option<String>,
    },
    BarChart {
        title: String,
        stream: String,
        x_field: String,
        series: Vec<SeriesSpec>,
        #[serde(default)]
        stacked: bool,
        #[serde(default)]
        y_unit: Option<String>,
    },
    StateStrip {
        title: String,
        stream: String,
        ts_field: String,
        value_field: String,
        state_field: String,
        #[serde(default)]
        value_label: Option<String>,
        #[serde(default)]
        states: Vec<StateStyleSpec>,
    },
    Quadrant {
        title: String,
        stream: String,
        x_field: String,
        y_field: String,
        x_label: String,
        y_label: String,
        #[serde(default = "default_mid")]
        x_mid: f64,
        #[serde(default = "default_mid")]
        y_mid: f64,
        #[serde(default)]
        labels: Option<QuadrantLabelsSpec>,
    },
    CalendarHeatmap {
        title: String,
        stream: String,
        day_field: String,
        value_field: String,
        #[serde(default)]
        color: Option<String>,
    },
    Table {
        title: String,
        stream: String,
        columns: Vec<TableColumnSpec>,
    },
}

fn default_mid() -> f64 {
    50.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlazeAppManifest {
    pub schema_version: u32,
    pub app_id: String,
    pub name: String,
    pub category: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    pub streams: Vec<StreamSpec>,
    pub widgets: Vec<WidgetSpec>,
}

fn default_icon() -> String {
    "layout-grid".into()
}

fn default_accent() -> String {
    "accent".into()
}

fn is_safe_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

fn is_valid_stream_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_valid_app_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Strictly validates a stream path declared in `blaze_manifest.json` and resolves it
/// to a watch-absolute path under `/Apps/<app_dir>/` (or `/Apps/SharedData/<file>.json`).
pub fn validate_and_resolve_stream_path(app_dir: &str, rel_path: &str) -> Result<String> {
    if !is_safe_segment(app_dir) {
        return Err(BlazeError::InvalidPath(format!(
            "Unsafe app directory name: {app_dir}"
        )));
    }
    if rel_path.is_empty()
        || rel_path.contains('\0')
        || rel_path.contains('\\')
        || rel_path.starts_with('/')
    {
        return Err(BlazeError::InvalidPath(format!(
            "Forbidden stream path: {rel_path}"
        )));
    }

    if let Some(tail) = rel_path.strip_prefix("../SharedData/") {
        if tail.contains('/') || !tail.ends_with(".json") || !is_safe_segment(tail) {
            return Err(BlazeError::InvalidPath(format!(
                "Invalid SharedData stream path: {rel_path}"
            )));
        }
        return Ok(format!("/Apps/SharedData/{tail}"));
    }

    for seg in rel_path.split('/') {
        if !is_safe_segment(seg) {
            return Err(BlazeError::InvalidPath(format!(
                "Unsafe segment '{seg}' in stream path: {rel_path}"
            )));
        }
    }

    Ok(format!("/Apps/{app_dir}/{rel_path}"))
}

impl BlazeAppManifest {
    pub fn parse_and_validate(raw: &[u8], app_dir: &str) -> Result<Self> {
        if raw.len() > MAX_MANIFEST_BYTES {
            return Err(BlazeError::InvalidPath(format!(
                "blaze_manifest.json exceeds {MAX_MANIFEST_BYTES} bytes"
            )));
        }
        if !raw.iter().all(|b| *b < 0x80) {
            return Err(BlazeError::InvalidPath(
                "blaze_manifest.json must be pure ASCII".into(),
            ));
        }

        let mut manifest: Self = serde_json::from_slice(raw)?;
        if manifest.schema_version != 1 {
            return Err(BlazeError::InvalidPath(format!(
                "Unsupported Blaze app schema_version: {}",
                manifest.schema_version
            )));
        }
        if !is_valid_app_id(&manifest.app_id) {
            return Err(BlazeError::InvalidPath(format!(
                "Invalid 16-hex app_id: {}",
                manifest.app_id
            )));
        }
        manifest.app_id = manifest.app_id.to_ascii_uppercase();

        if manifest.name.trim().is_empty() {
            return Err(BlazeError::InvalidPath(
                "Manifest name must not be empty".into(),
            ));
        }
        if !ALLOWED_CATEGORIES.contains(&manifest.category.as_str()) {
            return Err(BlazeError::InvalidPath(format!(
                "Unsupported app category: {}",
                manifest.category
            )));
        }
        if manifest.streams.is_empty() || manifest.streams.len() > MAX_STREAMS {
            return Err(BlazeError::InvalidPath(format!(
                "Manifest streams must contain 1..={MAX_STREAMS} entries"
            )));
        }
        if manifest.widgets.is_empty() || manifest.widgets.len() > MAX_WIDGETS {
            return Err(BlazeError::InvalidPath(format!(
                "Manifest widgets must contain 1..={MAX_WIDGETS} entries"
            )));
        }

        let mut stream_ids = HashSet::new();
        for st in &manifest.streams {
            if !is_valid_stream_id(&st.id) {
                return Err(BlazeError::InvalidPath(format!(
                    "Invalid stream id: {}",
                    st.id
                )));
            }
            if !stream_ids.insert(st.id.clone()) {
                return Err(BlazeError::InvalidPath(format!(
                    "Duplicate stream id: {}",
                    st.id
                )));
            }
            validate_and_resolve_stream_path(app_dir, &st.path)?;
            if st.kind == StreamKind::Jsonl
                && st
                    .key_field
                    .as_deref()
                    .map(|k| k.trim().is_empty())
                    .unwrap_or(true)
            {
                return Err(BlazeError::InvalidPath(format!(
                    "jsonl stream '{}' requires key_field",
                    st.id
                )));
            }
        }

        for w in &manifest.widgets {
            match w {
                WidgetSpec::KpiRow { items, .. } => {
                    for item in items {
                        if !stream_ids.contains(&item.stream) {
                            return Err(BlazeError::InvalidPath(format!(
                                "KPI item references unknown stream '{}'",
                                item.stream
                            )));
                        }
                    }
                }
                WidgetSpec::LineChart { stream, .. }
                | WidgetSpec::BarChart { stream, .. }
                | WidgetSpec::StateStrip { stream, .. }
                | WidgetSpec::Quadrant { stream, .. }
                | WidgetSpec::CalendarHeatmap { stream, .. }
                | WidgetSpec::Table { stream, .. } => {
                    if !stream_ids.contains(stream) {
                        return Err(BlazeError::InvalidPath(format!(
                            "Widget references unknown stream '{stream}'"
                        )));
                    }
                }
            }
        }

        Ok(manifest)
    }
}
