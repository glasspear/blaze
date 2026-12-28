//! Blaze Wellness Hub plugin (#53 + #54).
//!
//! Blaze is the local source of truth for daily wellness metrics:
//! - Android Health Connect scheduled `.zip` export (`health_connect_export.db` SQLite)
//! - Google Takeout / Google Health folder or `.zip` (CSV exports)
//! - Cronometer CSV (`dailysummary.csv` / `biometrics.csv`)
//! - Optional pluggable outbound push (Intervals.icu `PUT /api/v1/athlete/{id}/wellness/{date}`)
//! - Optional inbound pull from Intervals.icu (`GET /api/v1/athlete/{id}/wellness`)

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use zip::ZipArchive;

use crate::archive::{WellnessDay, WellnessImportReport};
use crate::error::{BlazeError, Result};
use crate::plugins::{PluginManifest, PluginSettingField};
use crate::providers::intervals::DEFAULT_INTERVALS_BASE_URL;

pub const HEALTH_CONNECT_PLUGIN_ID: &str = "health-connect";
const MAX_ZIP_ENTRY_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_CSV_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

pub fn health_connect_manifest() -> PluginManifest {
    PluginManifest {
        schema_version: 1,
        id: HEALTH_CONNECT_PLUGIN_ID.into(),
        name: "Wellness & Health Connect".into(),
        version: "0.1.0".into(),
        description:
            "Local wellness hub for Android Health Connect exports, Google Takeout, Cronometer CSVs, and optional Intervals.icu two-way wellness sync."
                .into(),
        runtime: "builtin".into(),
        entrypoint: vec![],
        capabilities: vec!["importer".into(), "dashboard".into()],
        file_extensions: vec!["zip".into(), "db".into(), "csv".into()],
        settings: vec![
            PluginSettingField {
                id: "watched_folder".into(),
                label: "Watched Export Folder".into(),
                field_type: "string".into(),
                default: Some(Value::String(String::new())),
                secret: false,
            },
            PluginSettingField {
                id: "push_provider".into(),
                label: "Outbound Push Provider".into(),
                field_type: "string".into(),
                default: Some(Value::String("none".into())),
                secret: false,
            },
        ],
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WellnessSyncConfig {
    #[serde(default)]
    pub watched_folder: String,
    #[serde(default)]
    pub auto_scan_on_sync: bool,
    #[serde(default)]
    pub last_imported_marker: String,
    #[serde(default = "default_push_provider")]
    pub push_provider: String,
    #[serde(default)]
    pub auto_push_on_import: bool,
    #[serde(default = "default_true")]
    pub push_weight: bool,
    #[serde(default = "default_true")]
    pub push_sleep: bool,
    #[serde(default = "default_true")]
    pub push_hr_hrv: bool,
    #[serde(default = "default_true")]
    pub push_steps: bool,
    #[serde(default = "default_true")]
    pub push_nutrition: bool,
}

fn default_push_provider() -> String {
    "none".into()
}

fn default_true() -> bool {
    true
}

impl Default for WellnessSyncConfig {
    fn default() -> Self {
        Self {
            watched_folder: String::new(),
            auto_scan_on_sync: false,
            last_imported_marker: String::new(),
            push_provider: default_push_provider(),
            auto_push_on_import: false,
            push_weight: true,
            push_sleep: true,
            push_hr_hrv: true,
            push_steps: true,
            push_nutrition: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WellnessPushReport {
    pub provider: String,
    pub days_pushed: usize,
    pub days_skipped: usize,
    pub errors: Vec<String>,
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Import daily wellness data from a Health Connect `.zip`, Google Takeout folder/`.zip`, or Cronometer `.csv`.
pub fn import_wellness_path(path: &Path) -> Result<(Vec<WellnessDay>, WellnessImportReport)> {
    if !path.exists() {
        return Err(BlazeError::InvalidPath(format!(
            "Wellness import path does not exist: {}",
            path.display()
        )));
    }
    if path.is_dir() {
        return import_takeout_folder(path);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zip" => import_wellness_zip(path),
        "db" => import_health_connect_sqlite(path),
        "csv" => {
            let text = fs::read_to_string(path)?;
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let mut acc = WellnessAccumulator::default();
            let mut warnings = Vec::new();
            let kind = parse_csv_into(&name, &text, &mut acc, &mut warnings);
            let days = acc.into_days();
            let summary = summarize_metrics(&days);
            Ok((
                days,
                WellnessImportReport {
                    format: kind,
                    days_imported: 0,
                    days_updated: 0,
                    metrics_summary: summary,
                    warnings,
                },
            ))
        }
        other => Err(BlazeError::InvalidPath(format!(
            "Unsupported wellness import format '.{other}'. Expected .zip, .db, .csv, or folder."
        ))),
    }
}

/// Scan a watched folder for the newest `.zip` or `.csv` file that differs from `last_marker`.
pub fn scan_watched_folder(folder: &Path, last_marker: &str) -> Option<(PathBuf, String)> {
    let entries = fs::read_dir(folder).ok()?;
    let mut best: Option<(SystemTime, PathBuf, String)> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "zip" && ext != "db" && ext != "csv" {
            continue;
        }
        let meta = entry.metadata().ok()?;
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        let secs = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let fname = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let marker = format!("{fname}:{secs}:{}", meta.len());
        if let Some((best_mtime, _, _)) = &best {
            if mtime <= *best_mtime {
                continue;
            }
        }
        best = Some((mtime, p, marker));
    }
    let (_, path, marker) = best?;
    if marker == last_marker {
        return None;
    }
    Some((path, marker))
}

#[derive(Default)]
struct WellnessAccumulator {
    days: BTreeMap<String, WellnessDay>,
    /// `(day_iso, source) -> total_steps` to avoid double-counting across overlapping devices.
    steps_by_source: HashMap<(String, String), i64>,
    sources_by_day: HashMap<String, Vec<String>>,
}

impl WellnessAccumulator {
    fn entry(&mut self, day_iso: &str) -> &mut WellnessDay {
        self.days
            .entry(day_iso.to_string())
            .or_insert_with(|| WellnessDay {
                day_iso: day_iso.to_string(),
                ..WellnessDay::default()
            })
    }

    fn note_source(&mut self, day_iso: &str, src: &str) {
        let s = src.trim();
        if s.is_empty() {
            return;
        }
        let list = self.sources_by_day.entry(day_iso.to_string()).or_default();
        if !list.iter().any(|existing| existing == s) {
            list.push(s.to_string());
        }
    }

    fn add_steps(&mut self, day_iso: &str, source: &str, count: i64) {
        if count <= 0 {
            return;
        }
        let src_key = if source.trim().is_empty() {
            "unknown".to_string()
        } else {
            source.trim().to_string()
        };
        *self
            .steps_by_source
            .entry((day_iso.to_string(), src_key.clone()))
            .or_insert(0) += count;
        self.entry(day_iso);
        self.note_source(day_iso, &src_key);
    }

    fn into_days(mut self) -> Vec<WellnessDay> {
        // Deduplicate steps per day by taking the maximum single-source daily sum.
        let steps_by_source = std::mem::take(&mut self.steps_by_source);
        for ((day_iso, _src), total) in steps_by_source {
            let d = self.entry(&day_iso);
            d.steps = Some(d.steps.map_or(total, |prev| prev.max(total)));
        }
        for (day_iso, srcs) in self.sources_by_day {
            if let Some(d) = self.days.get_mut(&day_iso) {
                d.source = srcs.join(", ");
            }
        }
        self.days.into_values().filter(has_any_metric).collect()
    }
}

fn has_any_metric(d: &WellnessDay) -> bool {
    d.weight_kg.is_some()
        || d.body_fat_pct.is_some()
        || d.resting_hr.is_some()
        || d.hrv_rmssd.is_some()
        || d.sleep_secs.is_some()
        || d.steps.is_some()
        || d.spo2_pct.is_some()
        || d.respiratory_rate.is_some()
        || d.kcal_consumed.is_some()
        || d.protein_g.is_some()
        || d.carbs_g.is_some()
        || d.fat_g.is_some()
        || d.hydration_ml.is_some()
}

fn summarize_metrics(days: &[WellnessDay]) -> String {
    let mut parts = Vec::new();
    let w = days.iter().filter(|d| d.weight_kg.is_some()).count();
    let bf = days.iter().filter(|d| d.body_fat_pct.is_some()).count();
    let rhr = days.iter().filter(|d| d.resting_hr.is_some()).count();
    let hrv = days.iter().filter(|d| d.hrv_rmssd.is_some()).count();
    let sl = days.iter().filter(|d| d.sleep_secs.is_some()).count();
    let st = days.iter().filter(|d| d.steps.is_some()).count();
    let nut = days.iter().filter(|d| d.kcal_consumed.is_some()).count();
    if w > 0 {
        parts.push(format!("{w} weight"));
    }
    if bf > 0 {
        parts.push(format!("{bf} body fat"));
    }
    if rhr > 0 {
        parts.push(format!("{rhr} RHR"));
    }
    if hrv > 0 {
        parts.push(format!("{hrv} HRV"));
    }
    if sl > 0 {
        parts.push(format!("{sl} sleep"));
    }
    if st > 0 {
        parts.push(format!("{st} steps"));
    }
    if nut > 0 {
        parts.push(format!("{nut} nutrition"));
    }
    if parts.is_empty() {
        "no recognized wellness metrics".into()
    } else {
        parts.join(", ")
    }
}

fn import_wellness_zip(path: &Path) -> Result<(Vec<WellnessDay>, WellnessImportReport)> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| BlazeError::InvalidPath(format!("Invalid ZIP archive: {e}")))?;

    // Prefer Health Connect SQLite DB if present.
    let db_index = (0..archive.len()).find(|&i| {
        archive.by_index(i).ok().is_some_and(|e| {
            let Ok(name_cow) = e.name() else {
                return false;
            };
            let name = name_cow.to_ascii_lowercase();
            !e.is_dir()
                && !name.contains("..")
                && (name.ends_with("health_connect_export.db") || name.ends_with(".db"))
        })
    });

    if let Some(idx) = db_index {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| BlazeError::InvalidPath(format!("Failed to read ZIP entry: {e}")))?;
        if entry.size() > MAX_ZIP_ENTRY_BYTES {
            return Err(BlazeError::InvalidPath(
                "Health Connect SQLite DB exceeds 4 GB safety limit".into(),
            ));
        }
        let tmp_path = std::env::temp_dir().join(format!("blaze_hc_{}.db", uuid::Uuid::new_v4()));
        let guard = TempFileGuard(tmp_path.clone());
        let mut out = File::create(&guard.0)?;
        io::copy(&mut (&mut entry).take(MAX_ZIP_ENTRY_BYTES + 1), &mut out)?;
        drop(out);
        if fs::metadata(&guard.0)?.len() > MAX_ZIP_ENTRY_BYTES {
            return Err(BlazeError::InvalidPath(
                "Health Connect SQLite DB exceeded 4 GB safety limit".into(),
            ));
        }
        return import_health_connect_sqlite(&guard.0);
    }

    // Otherwise treat as a Google Takeout / CSV zip bundle.
    let mut acc = WellnessAccumulator::default();
    let mut warnings = Vec::new();
    let mut matched = 0usize;
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let Ok(name_cow) = entry.name() else {
            continue;
        };
        let entry_name = name_cow.into_owned();
        if entry_name.contains("..") || !entry_name.to_ascii_lowercase().ends_with(".csv") {
            continue;
        }
        if !is_candidate_wellness_csv(&entry_name) {
            continue;
        }
        if entry.size() > MAX_CSV_ENTRY_BYTES {
            warnings.push(format!("Skipped oversized CSV: {entry_name}"));
            continue;
        }
        let mut buf = String::new();
        if entry
            .by_ref()
            .take(MAX_CSV_ENTRY_BYTES)
            .read_to_string(&mut buf)
            .is_ok()
        {
            parse_csv_into(&entry_name, &buf, &mut acc, &mut warnings);
            matched += 1;
        }
    }
    if matched == 0 {
        warnings.push("No Health Connect DB or recognized wellness CSV files found in ZIP.".into());
    }
    let days = acc.into_days();
    let summary = summarize_metrics(&days);
    Ok((
        days,
        WellnessImportReport {
            format: "google_takeout_zip".into(),
            days_imported: 0,
            days_updated: 0,
            metrics_summary: summary,
            warnings,
        },
    ))
}

fn import_takeout_folder(root: &Path) -> Result<(Vec<WellnessDay>, WellnessImportReport)> {
    let mut files = Vec::new();
    collect_csvs(root, 0, &mut files);
    files.sort();
    let mut acc = WellnessAccumulator::default();
    let mut warnings = Vec::new();
    let mut matched = 0usize;
    for path in files {
        let rel = path.to_string_lossy().to_string();
        if !is_candidate_wellness_csv(&rel) {
            continue;
        }
        let meta = match fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_CSV_ENTRY_BYTES {
            warnings.push(format!(
                "Skipped oversized CSV: {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
            continue;
        }
        match fs::read_to_string(&path) {
            Ok(text) => {
                parse_csv_into(&rel, &text, &mut acc, &mut warnings);
                matched += 1;
            }
            Err(e) => {
                warnings.push(format!(
                    "Could not read {}: {e}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ));
            }
        }
    }
    if matched == 0 {
        warnings
            .push("No recognized Google Health / Takeout or Cronometer CSV files found.".into());
    }
    let days = acc.into_days();
    let summary = summarize_metrics(&days);
    Ok((
        days,
        WellnessImportReport {
            format: "google_takeout_folder".into(),
            days_imported: 0,
            days_updated: 0,
            metrics_summary: summary,
            warnings,
        },
    ))
}

fn collect_csvs(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_csvs(&p, depth + 1, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
        {
            out.push(p);
        }
    }
}

fn is_candidate_wellness_csv(path_lower_src: &str) -> bool {
    let p = path_lower_src.to_ascii_lowercase();
    p.contains("weight")
        || p.contains("body fat")
        || p.contains("body_fat")
        || p.contains("resting heart rate")
        || p.contains("resting_heart_rate")
        || p.contains("usersleeps")
        || p.contains("daily oxygen saturation")
        || p.contains("daily respiratory rate")
        || p.contains("/steps/")
        || p.contains("steps_")
        || p.contains("dailysummary")
        || p.contains("daily_summary")
        || p.contains("biometrics")
        || p.contains("cronometer")
}

fn parse_csv_into(
    path_hint: &str,
    content: &str,
    acc: &mut WellnessAccumulator,
    _warnings: &mut Vec<String>,
) -> String {
    let mut lines = content.lines();
    let Some(header_line) = lines.next() else {
        return "empty_csv".into();
    };
    let header_line = header_line.trim_start_matches('\u{feff}');
    let headers: Vec<String> = parse_csv_row(header_line)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let path_l = path_hint.to_ascii_lowercase();

    // 1. Cronometer Daily Summary
    if headers.iter().any(|h| h == "energy (kcal)") && headers.iter().any(|h| h == "date") {
        let idx_date = col_idx(&headers, &["date"]);
        let idx_kcal = col_idx(&headers, &["energy (kcal)"]);
        let idx_pro = col_idx(&headers, &["protein (g)"]);
        let idx_carb = col_idx(&headers, &["carbs (g)", "carbohydrate (g)"]);
        let idx_fat = col_idx(&headers, &["fat (g)"]);
        let idx_water = col_idx(&headers, &["water (g)", "water (ml)"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_date
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let d = acc.entry(&day);
            if let Some(v) = idx_kcal.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) {
                d.kcal_consumed = Some(v);
            }
            if let Some(v) = idx_pro.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) {
                d.protein_g = Some(v);
            }
            if let Some(v) = idx_carb.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) {
                d.carbs_g = Some(v);
            }
            if let Some(v) = idx_fat.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) {
                d.fat_g = Some(v);
            }
            if let Some(v) = idx_water
                .and_then(|i| row.get(i))
                .and_then(|s| parse_num(s))
            {
                d.hydration_ml = Some(v);
            }
            acc.note_source(&day, "Cronometer");
        }
        return "cronometer_daily_summary".into();
    }

    // 2. Cronometer Biometrics
    if headers.iter().any(|h| h == "metric") && headers.iter().any(|h| h == "amount") {
        let idx_day = col_idx(&headers, &["day", "date"]);
        let idx_metric = col_idx(&headers, &["metric"]);
        let idx_amount = col_idx(&headers, &["amount"]);
        let idx_unit = col_idx(&headers, &["unit"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_day
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let metric = idx_metric
                .and_then(|i| row.get(i))
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let Some(val) = idx_amount
                .and_then(|i| row.get(i))
                .and_then(|s| parse_num(s))
            else {
                continue;
            };
            let unit = idx_unit
                .and_then(|i| row.get(i))
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let d = acc.entry(&day);
            if metric.contains("weight") {
                let kg = if unit.contains("lb") {
                    val * 0.45359237
                } else {
                    val
                };
                if kg > 20.0 && kg < 350.0 {
                    d.weight_kg = Some(kg);
                }
            } else if metric.contains("body fat") {
                if val > 1.0 && val < 75.0 {
                    d.body_fat_pct = Some(val);
                }
            } else if metric.contains("resting heart") {
                if val > 25.0 && val < 150.0 {
                    d.resting_hr = Some(val);
                }
            } else if metric.contains("hrv") {
                if val > 0.0 && val < 300.0 {
                    d.hrv_rmssd = Some(val);
                }
            } else if metric.contains("sleep") {
                let secs = if unit.contains("hour") || unit == "h" {
                    (val * 3600.0).round() as i64
                } else {
                    (val * 60.0).round() as i64
                };
                if secs > 0 {
                    d.sleep_secs = Some(secs);
                }
            }
            acc.note_source(&day, "Cronometer");
        }
        return "cronometer_biometrics".into();
    }

    // 3. Google Takeout: Weight
    if headers.iter().any(|h| h == "weight grams")
        || (path_l.contains("weight") && headers.iter().any(|h| h.contains("weight")))
    {
        let idx_ts = col_idx(&headers, &["timestamp", "date"]);
        let idx_w = col_idx(&headers, &["weight grams", "weight kg", "weight"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        let is_grams = headers.iter().any(|h| h.contains("gram"));
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(raw) = idx_w.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) else {
                continue;
            };
            let kg = if is_grams || raw > 350.0 {
                raw / 1000.0
            } else {
                raw
            };
            if kg > 20.0 && kg < 350.0 {
                acc.entry(&day).weight_kg = Some(kg);
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_weight".into();
    }

    // 4. Google Takeout: Body Fat
    if headers.iter().any(|h| h == "body fat percentage") {
        let idx_ts = col_idx(&headers, &["timestamp"]);
        let idx_bf = col_idx(&headers, &["body fat percentage"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(val) = idx_bf.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) else {
                continue;
            };
            if val > 1.0 && val < 75.0 {
                acc.entry(&day).body_fat_pct = Some(val);
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_body_fat".into();
    }

    // 5. Google Takeout: Resting Heart Rate
    if headers.iter().any(|h| h == "beats per minute")
        && (path_l.contains("resting") || path_l.contains("heart rate"))
    {
        let idx_ts = col_idx(&headers, &["timestamp"]);
        let idx_bpm = col_idx(&headers, &["beats per minute"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(val) = idx_bpm.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) else {
                continue;
            };
            if val > 25.0 && val < 150.0 {
                acc.entry(&day).resting_hr = Some(val);
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_resting_hr".into();
    }

    // 6. Google Takeout: UserSleeps
    if headers.iter().any(|h| h == "sleep_end")
        && headers
            .iter()
            .any(|h| h == "minutes_asleep" || h == "minutes_in_sleep_period")
    {
        let idx_end = col_idx(&headers, &["sleep_end"]);
        let idx_asleep = col_idx(&headers, &["minutes_asleep"]);
        let idx_period = col_idx(&headers, &["minutes_in_sleep_period"]);
        let idx_src = col_idx(&headers, &["data_source", "data source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_end
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let mins = idx_asleep
                .and_then(|i| row.get(i))
                .and_then(|s| parse_num(s))
                .filter(|v| *v > 0.0)
                .or_else(|| {
                    idx_period
                        .and_then(|i| row.get(i))
                        .and_then(|s| parse_num(s))
                });
            let Some(m) = mins else {
                continue;
            };
            let secs = (m * 60.0).round() as i64;
            if (600..=86400).contains(&secs) {
                let d = acc.entry(&day);
                d.sleep_secs = Some(d.sleep_secs.map_or(secs, |prev| prev.max(secs)));
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_sleep".into();
    }

    // 7. Google Takeout: Daily Oxygen Saturation
    if headers.iter().any(|h| h == "average percentage") && path_l.contains("oxygen") {
        let idx_ts = col_idx(&headers, &["timestamp"]);
        let idx_avg = col_idx(&headers, &["average percentage"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(val) = idx_avg.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) else {
                continue;
            };
            if val > 50.0 && val <= 100.0 {
                acc.entry(&day).spo2_pct = Some(val);
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_spo2".into();
    }

    // 8. Google Takeout: Daily Respiratory Rate
    if headers.iter().any(|h| h == "breaths per minute") {
        let idx_ts = col_idx(&headers, &["timestamp"]);
        let idx_rr = col_idx(&headers, &["breaths per minute"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(val) = idx_rr.and_then(|i| row.get(i)).and_then(|s| parse_num(s)) else {
                continue;
            };
            if val > 4.0 && val < 60.0 {
                acc.entry(&day).respiratory_rate = Some(val);
                let src = idx_src
                    .and_then(|i| row.get(i))
                    .map(String::as_str)
                    .unwrap_or("Takeout");
                acc.note_source(&day, src);
            }
        }
        return "takeout_respiratory_rate".into();
    }

    // 9. Google Takeout: Steps (sum per source, max across sources per day)
    if headers.iter().any(|h| h == "steps") && headers.iter().any(|h| h == "timestamp") {
        let idx_ts = col_idx(&headers, &["timestamp"]);
        let idx_steps = col_idx(&headers, &["steps"]);
        let idx_src = col_idx(&headers, &["data source", "data_source"]);
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_csv_row(line);
            let Some(day) = idx_ts
                .and_then(|i| row.get(i))
                .and_then(|s| parse_day_iso(s))
            else {
                continue;
            };
            let Some(val) = idx_steps
                .and_then(|i| row.get(i))
                .and_then(|s| parse_num(s))
            else {
                continue;
            };
            let src = idx_src
                .and_then(|i| row.get(i))
                .map(String::as_str)
                .unwrap_or("Takeout");
            acc.add_steps(&day, src, val.round() as i64);
        }
        return "takeout_steps".into();
    }

    "unrecognized_csv".into()
}

fn import_health_connect_sqlite(
    db_path: &Path,
) -> Result<(Vec<WellnessDay>, WellnessImportReport)> {
    let conn = Connection::open_with_flags(
        db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut tables = HashSet::new();
    {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for r in rows.flatten() {
            tables.insert(r);
        }
    }

    let mut acc = WellnessAccumulator::default();
    let mut warnings = Vec::new();

    if tables.contains("weight_record_table") {
        if let Ok(mut stmt) = conn.prepare("SELECT time, weight FROM weight_record_table") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for row in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(row.0) {
                        let kg = if row.1 > 350.0 { row.1 / 1000.0 } else { row.1 };
                        if kg > 20.0 && kg < 350.0 {
                            acc.entry(&day).weight_kg = Some(kg);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("body_fat_record_table") {
        if let Ok(mut stmt) = conn.prepare("SELECT time, percentage FROM body_fat_record_table") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for row in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(row.0) {
                        if row.1 > 1.0 && row.1 < 75.0 {
                            acc.entry(&day).body_fat_pct = Some(row.1);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("resting_heart_rate_record_table") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT time, beats_per_minute FROM resting_heart_rate_record_table")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for row in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(row.0) {
                        if row.1 > 25.0 && row.1 < 150.0 {
                            acc.entry(&day).resting_hr = Some(row.1);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("heart_rate_variability_rmssd_record_table") {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT time, heart_rate_variability_millis FROM heart_rate_variability_rmssd_record_table",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))) {
                for row in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(row.0) {
                        if row.1 > 0.0 && row.1 < 300.0 {
                            acc.entry(&day).hrv_rmssd = Some(row.1);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("sleep_session_record_table") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT start_time, end_time FROM sleep_session_record_table")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            {
                for (start_t, end_t) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(end_t) {
                        let start_s = normalize_epoch_secs(start_t);
                        let end_s = normalize_epoch_secs(end_t);
                        let dur = end_s - start_s;
                        if (600..=86400).contains(&dur) {
                            let d = acc.entry(&day);
                            d.sleep_secs = Some(d.sleep_secs.map_or(dur, |prev| prev.max(dur)));
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("steps_record_table") {
        let with_app = conn
            .prepare("SELECT start_time, count, app_info_id FROM steps_record_table")
            .ok();
        if let Some(mut stmt) = with_app {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2).unwrap_or(0),
                ))
            }) {
                for (t, count, app_id) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        acc.add_steps(&day, &format!("Health Connect #{app_id}"), count);
                    }
                }
            }
        } else if let Ok(mut stmt) =
            conn.prepare("SELECT start_time, count FROM steps_record_table")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
            {
                for (t, count) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        acc.add_steps(&day, "Health Connect", count);
                    }
                }
            }
        }
    }

    if tables.contains("oxygen_saturation_record_table") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT time, percentage FROM oxygen_saturation_record_table")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for (t, pct) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        if pct > 50.0 && pct <= 100.0 {
                            acc.entry(&day).spo2_pct = Some(pct);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("respiratory_rate_record_table") {
        if let Ok(mut stmt) = conn.prepare("SELECT time, rate FROM respiratory_rate_record_table") {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for (t, rate) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        if rate > 4.0 && rate < 60.0 {
                            acc.entry(&day).respiratory_rate = Some(rate);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    if tables.contains("nutrition_record_table") {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT start_time, energy, protein, total_carbohydrate, total_fat FROM nutrition_record_table",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<f64>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<f64>>(4)?,
                ))
            }) {
                for (t, energy, pro, carb, fat) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        let d = acc.entry(&day);
                        if let Some(e) = energy.filter(|v| *v > 0.0) {
                            let kcal = if e > 20_000.0 { e / 1000.0 } else { e };
                            d.kcal_consumed = Some(d.kcal_consumed.unwrap_or(0.0) + kcal);
                        }
                        if let Some(p) = pro.filter(|v| *v >= 0.0) {
                            d.protein_g = Some(d.protein_g.unwrap_or(0.0) + p);
                        }
                        if let Some(c) = carb.filter(|v| *v >= 0.0) {
                            d.carbs_g = Some(d.carbs_g.unwrap_or(0.0) + c);
                        }
                        if let Some(f) = fat.filter(|v| *v >= 0.0) {
                            d.fat_g = Some(d.fat_g.unwrap_or(0.0) + f);
                        }
                        acc.note_source(&day, "Health Connect");
                    }
                }
            }
        }
    }

    if tables.contains("hydration_record_table") {
        if let Ok(mut stmt) = conn.prepare("SELECT start_time, volume FROM hydration_record_table")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))
            {
                for (t, vol) in rows.flatten() {
                    if let Some(day) = epoch_to_day_iso(t) {
                        if vol > 0.0 {
                            let ml = if vol < 20.0 { vol * 1000.0 } else { vol };
                            let d = acc.entry(&day);
                            d.hydration_ml = Some(d.hydration_ml.unwrap_or(0.0) + ml);
                            acc.note_source(&day, "Health Connect");
                        }
                    }
                }
            }
        }
    }

    let days = acc.into_days();
    if days.is_empty() {
        warnings.push(
            "Health Connect database opened, but no supported wellness rows were found.".into(),
        );
    }
    let summary = summarize_metrics(&days);
    Ok((
        days,
        WellnessImportReport {
            format: "health_connect_sqlite".into(),
            days_imported: 0,
            days_updated: 0,
            metrics_summary: summary,
            warnings,
        },
    ))
}

/// Pluggable outbound wellness push target.
#[async_trait]
pub trait WellnessPushTarget: Send + Sync {
    fn provider_id(&self) -> &'static str;
    async fn push_day(&self, day: &WellnessDay, cfg: &WellnessSyncConfig) -> Result<bool>;
}

/// Build the Intervals.icu wellness JSON payload containing only enabled non-null metrics.
pub fn build_intervals_wellness_payload(day: &WellnessDay, cfg: &WellnessSyncConfig) -> Value {
    let mut map = Map::new();
    if cfg.push_weight {
        if let Some(w) = day.weight_kg {
            map.insert("weight".into(), json!((w * 100.0).round() / 100.0));
        }
        if let Some(bf) = day.body_fat_pct {
            map.insert("bodyFat".into(), json!((bf * 10.0).round() / 10.0));
        }
    }
    if cfg.push_sleep {
        if let Some(s) = day.sleep_secs {
            map.insert("sleepSecs".into(), json!(s));
        }
    }
    if cfg.push_hr_hrv {
        if let Some(rhr) = day.resting_hr {
            map.insert("restingHR".into(), json!(rhr.round() as i64));
        }
        if let Some(hrv) = day.hrv_rmssd {
            map.insert("hrv".into(), json!((hrv * 10.0).round() / 10.0));
        }
        if let Some(spo2) = day.spo2_pct {
            map.insert("spO2".into(), json!((spo2 * 10.0).round() / 10.0));
        }
        if let Some(rr) = day.respiratory_rate {
            map.insert("respiration".into(), json!((rr * 10.0).round() / 10.0));
        }
    }
    if cfg.push_steps {
        if let Some(steps) = day.steps {
            map.insert("steps".into(), json!(steps));
        }
    }
    if cfg.push_nutrition {
        if let Some(kcal) = day.kcal_consumed {
            map.insert("kcalConsumed".into(), json!(kcal.round() as i64));
        }
        if let Some(p) = day.protein_g {
            map.insert("protein".into(), json!(p.round() as i64));
        }
        if let Some(c) = day.carbs_g {
            map.insert("carbs".into(), json!(c.round() as i64));
        }
        if let Some(f) = day.fat_g {
            map.insert("fatTotal".into(), json!(f.round() as i64));
        }
        if let Some(h) = day.hydration_ml {
            map.insert("hydration".into(), json!(h.round() as i64));
        }
    }
    Value::Object(map)
}

pub struct IntervalsWellnessPusher {
    client: reqwest::Client,
    base_url: String,
    athlete_id: String,
    api_key: String,
}

impl IntervalsWellnessPusher {
    pub fn new(athlete_id: String, api_key: String) -> Self {
        Self::with_base_url(DEFAULT_INTERVALS_BASE_URL.into(), athlete_id, api_key)
    }

    pub fn with_base_url(base_url: String, athlete_id: String, api_key: String) -> Self {
        let athlete_id = if athlete_id.trim().is_empty() {
            "0".into()
        } else {
            athlete_id.trim().into()
        };
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            base_url: base_url.trim_end_matches('/').into(),
            athlete_id,
            api_key,
        }
    }
}

#[async_trait]
impl WellnessPushTarget for IntervalsWellnessPusher {
    fn provider_id(&self) -> &'static str {
        "intervals_icu"
    }

    async fn push_day(&self, day: &WellnessDay, cfg: &WellnessSyncConfig) -> Result<bool> {
        let payload = build_intervals_wellness_payload(day, cfg);
        if payload.as_object().is_none_or(|o| o.is_empty()) {
            return Ok(false);
        }
        let url = format!(
            "{}/athlete/{}/wellness/{}",
            self.base_url, self.athlete_id, day.day_iso
        );
        let resp = self
            .client
            .put(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .json(&payload)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(BlazeError::Provider {
                provider: "intervals_icu".into(),
                message: format!(
                    "Wellness PUT {} failed (HTTP {status}): {body}",
                    day.day_iso
                ),
            });
        }
        Ok(true)
    }
}

/// Pull daily wellness records from Intervals.icu into Blaze.
pub async fn pull_intervals_wellness(
    athlete_id: &str,
    api_key: &str,
    days_back: u32,
) -> Result<Vec<WellnessDay>> {
    let id = if athlete_id.trim().is_empty() {
        "0"
    } else {
        athlete_id.trim()
    };
    let newest = Utc::now().date_naive();
    let oldest = newest - chrono::Duration::days(i64::from(days_back.max(1)));
    let url = format!(
        "{DEFAULT_INTERVALS_BASE_URL}/athlete/{id}/wellness?oldest={oldest}&newest={newest}"
    );
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let resp = client
        .get(&url)
        .basic_auth("API_KEY", Some(api_key))
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(BlazeError::Provider {
            provider: "intervals_icu".into(),
            message: format!("Wellness GET failed (HTTP {status}): {body}"),
        });
    }
    let items: Vec<Value> = resp.json().await?;
    let mut out = Vec::new();
    for v in items {
        let Some(day_iso) = v.get("id").and_then(Value::as_str) else {
            continue;
        };
        if parse_day_iso(day_iso).is_none() {
            continue;
        }
        let d = WellnessDay {
            day_iso: day_iso.to_string(),
            weight_kg: v.get("weight").and_then(Value::as_f64),
            body_fat_pct: v.get("bodyFat").and_then(Value::as_f64),
            resting_hr: v.get("restingHR").and_then(Value::as_f64),
            hrv_rmssd: v.get("hrv").and_then(Value::as_f64),
            sleep_secs: v.get("sleepSecs").and_then(Value::as_i64),
            steps: v.get("steps").and_then(Value::as_i64),
            spo2_pct: v.get("spO2").and_then(Value::as_f64),
            respiratory_rate: v.get("respiration").and_then(Value::as_f64),
            kcal_consumed: v.get("kcalConsumed").and_then(Value::as_f64),
            protein_g: v.get("protein").and_then(Value::as_f64),
            carbs_g: v.get("carbs").and_then(Value::as_f64),
            fat_g: v.get("fatTotal").and_then(Value::as_f64),
            hydration_ml: v.get("hydration").and_then(Value::as_f64),
            source: "Intervals.icu".into(),
            ..WellnessDay::default()
        };
        if has_any_metric(&d) {
            out.push(d);
        }
    }
    Ok(out)
}

fn col_idx(headers: &[String], candidates: &[&str]) -> Option<usize> {
    candidates
        .iter()
        .find_map(|c| headers.iter().position(|h| h == c))
}

fn parse_num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn parse_day_iso(s: &str) -> Option<String> {
    let t = s.trim();
    if t.len() >= 10 {
        let prefix = &t[..10];
        if NaiveDate::parse_from_str(prefix, "%Y-%m-%d").is_ok() {
            return Some(prefix.to_string());
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.date_naive().format("%Y-%m-%d").to_string());
    }
    None
}

fn normalize_epoch_secs(raw: i64) -> i64 {
    if raw.abs() > 10_000_000_000 {
        raw / 1000
    } else {
        raw
    }
}

fn epoch_to_day_iso(raw: i64) -> Option<String> {
    let secs = normalize_epoch_secs(raw);
    DateTime::<Utc>::from_timestamp(secs, 0)
        .map(|dt| dt.date_naive().format("%Y-%m-%d").to_string())
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == ',' && !in_quotes {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn parses_takeout_folder_and_deduplicates_steps() {
        let tmp = tempfile::TempDir::new().unwrap();
        let w_dir = tmp.path().join("Physical Activity_GoogleData/Weight");
        let s_dir = tmp.path().join("Physical Activity_GoogleData/Steps");
        let sl_dir = tmp.path().join("Health Fitness Data_GoogleData");
        fs::create_dir_all(&w_dir).unwrap();
        fs::create_dir_all(&s_dir).unwrap();
        fs::create_dir_all(&sl_dir).unwrap();

        fs::write(
            w_dir.join("weight.csv"),
            "timestamp,weight grams,data source\n2025-10-01T12:00:00Z,68200,eufy Life Health Connect\n",
        )
        .unwrap();
        fs::write(
            s_dir.join("steps_2025.csv"),
            "timestamp,steps,data source\n\
             2025-10-01T09:00:00Z,4000,Phone Health Connect\n\
             2025-10-01T15:00:00Z,5500,Phone Health Connect\n\
             2025-10-01T09:00:00Z,3000,MobileTrack\n",
        )
        .unwrap();
        fs::write(
            sl_dir.join("UserSleeps_2025.csv"),
            "sleep_id,sleep_type,minutes_in_sleep_period,minutes_asleep,sleep_start,sleep_end,data_source\n\
             1,MAIN,480,435,2025-09-30T22:30:00Z,2025-10-01T06:30:00Z,RingConn Health Connect\n",
        )
        .unwrap();

        let (days, report) = import_wellness_path(tmp.path()).unwrap();
        assert_eq!(report.format, "google_takeout_folder");
        assert_eq!(days.len(), 1);
        let d = &days[0];
        assert_eq!(d.day_iso, "2025-10-01");
        assert!((d.weight_kg.unwrap() - 68.2).abs() < 1e-4);
        assert_eq!(d.steps, Some(9500));
        assert_eq!(d.sleep_secs, Some(435 * 60));
    }

    #[test]
    fn parses_health_connect_sqlite_zip() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db_path = tmp.path().join("health_connect_export.db");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE weight_record_table (time INTEGER, weight REAL);
             CREATE TABLE resting_heart_rate_record_table (time INTEGER, beats_per_minute REAL);
             INSERT INTO weight_record_table VALUES (1759320000000, 67500.0);
             INSERT INTO resting_heart_rate_record_table VALUES (1759320000000, 56.0);",
        )
        .unwrap();
        drop(conn);

        let zip_path = tmp.path().join("Health Connect.zip");
        let zfile = File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(zfile);
        zw.start_file("health_connect_export.db", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(&fs::read(&db_path).unwrap()).unwrap();
        zw.finish().unwrap();

        let (days, report) = import_wellness_path(&zip_path).unwrap();
        assert_eq!(report.format, "health_connect_sqlite");
        assert_eq!(days.len(), 1);
        assert!((days[0].weight_kg.unwrap() - 67.5).abs() < 1e-4);
        assert!((days[0].resting_hr.unwrap() - 56.0).abs() < 1e-4);
    }

    #[test]
    fn parses_cronometer_daily_summary_csv() {
        let tmp = tempfile::TempDir::new().unwrap();
        let csv_path = tmp.path().join("dailysummary.csv");
        fs::write(
            &csv_path,
            "Date,Energy (kcal),Protein (g),Carbs (g),Fat (g),Water (g)\n\
             2025-10-01,2450,130.5,290,78,2200\n",
        )
        .unwrap();
        let (days, report) = import_wellness_path(&csv_path).unwrap();
        assert_eq!(report.format, "cronometer_daily_summary");
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].kcal_consumed, Some(2450.0));
        assert_eq!(days[0].protein_g, Some(130.5));
        assert_eq!(days[0].hydration_ml, Some(2200.0));
    }

    #[test]
    fn builds_intervals_payload_respecting_category_toggles() {
        let d = WellnessDay {
            day_iso: "2025-10-01".into(),
            weight_kg: Some(68.2),
            body_fat_pct: Some(19.5),
            resting_hr: Some(55.0),
            sleep_secs: Some(26100),
            steps: Some(9200),
            kcal_consumed: Some(2400.0),
            ..WellnessDay::default()
        };
        let cfg = WellnessSyncConfig {
            push_weight: true,
            push_sleep: false,
            push_hr_hrv: true,
            push_steps: false,
            push_nutrition: true,
            ..WellnessSyncConfig::default()
        };
        let p = build_intervals_wellness_payload(&d, &cfg);
        assert_eq!(p["weight"], json!(68.2));
        assert_eq!(p["restingHR"], json!(55));
        assert_eq!(p["kcalConsumed"], json!(2400));
        assert!(p.get("sleepSecs").is_none());
        assert!(p.get("steps").is_none());
    }

    #[test]
    #[ignore]
    fn smoke_import_from_env() {
        let dir = std::env::var("BLAZE_SMOKE_TAKEOUT").expect("BLAZE_SMOKE_TAKEOUT not set");
        let (days, report) = import_wellness_path(Path::new(&dir)).expect("import failed");
        assert!(!days.is_empty(), "expected non-empty wellness days");
        let first = days.first().map(|d| d.day_iso.as_str()).unwrap_or("");
        let last = days.last().map(|d| d.day_iso.as_str()).unwrap_or("");
        println!(
            "format={} days={} range={}..={} summary={}",
            report.format,
            days.len(),
            first,
            last,
            report.metrics_summary
        );
        if !report.warnings.is_empty() {
            println!("warnings={:?}", report.warnings);
        }
    }
}
