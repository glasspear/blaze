use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use directories::ProjectDirs;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::Result;
use crate::fit::activity_reader::parse_activity_fit;
use crate::fit::exporters::{import_gpx, import_tcx};
use crate::fit::model::ParsedActivity;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub units: String,
    pub sync_days_ahead: u32,
    pub prune_after_days: u32,
    pub auto_upload_intervals: bool,
    pub intervals_athlete_id: String,
    #[serde(default)]
    pub smashrun_client_id: String,
    #[serde(default)]
    pub smashrun_username: String,
    #[serde(default)]
    pub auto_upload_smashrun: bool,
    #[serde(default = "default_theme_mode")]
    pub theme_mode: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    #[serde(default = "default_auto_sync")]
    pub auto_sync_on_connect: bool,
    #[serde(default = "default_week_starts_on")]
    pub week_starts_on: String,
    #[serde(default = "default_update_channel")]
    pub update_channel: String,
    #[serde(default = "default_sync_trainasone")]
    pub sync_trainasone_workouts: bool,
    #[serde(default)]
    pub zones: crate::archive::zones::TrainingZones,
    #[serde(default)]
    pub athlete: AthleteProfile,
    #[serde(default)]
    pub bridge_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AthleteProfile {
    #[serde(default)]
    pub weight_kg: Option<f64>,
    #[serde(default)]
    pub height_cm: Option<f64>,
    #[serde(default)]
    pub birth_year: Option<u16>,
    #[serde(default = "default_sex")]
    pub sex: String,
    #[serde(default = "default_activity_level")]
    pub activity_level: String,
    #[serde(default = "default_true_flag")]
    pub sync_weight_from_wellness: bool,
}

fn default_sex() -> String {
    "unspecified".into()
}

fn default_activity_level() -> String {
    "lightly_active".into()
}

fn default_true_flag() -> bool {
    true
}

impl Default for AthleteProfile {
    fn default() -> Self {
        Self {
            weight_kg: None,
            height_cm: None,
            birth_year: None,
            sex: default_sex(),
            activity_level: default_activity_level(),
            sync_weight_from_wellness: true,
        }
    }
}

fn default_theme_mode() -> String {
    "system".into()
}

fn default_accent_color() -> String {
    "pine".into()
}

fn default_auto_sync() -> bool {
    true
}

fn default_week_starts_on() -> String {
    "monday".into()
}

fn default_update_channel() -> String {
    "beta".into()
}

fn default_sync_trainasone() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            units: "km".into(),
            sync_days_ahead: 14,
            prune_after_days: 7,
            auto_upload_intervals: true,
            intervals_athlete_id: "0".into(),
            smashrun_client_id: String::new(),
            smashrun_username: String::new(),
            auto_upload_smashrun: false,
            theme_mode: default_theme_mode(),
            accent_color: default_accent_color(),
            auto_sync_on_connect: default_auto_sync(),
            week_starts_on: default_week_starts_on(),
            update_channel: default_update_channel(),
            sync_trainasone_workouts: default_sync_trainasone(),
            zones: crate::archive::zones::TrainingZones::default(),
            athlete: AthleteProfile::default(),
            bridge_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivitySummary {
    pub id: String,
    pub sha256: String,
    pub started_at: Option<String>,
    pub name: String,
    pub sport: String,
    pub subsport: String,
    pub duration_ms: u64,
    pub elapsed_ms: u64,
    pub distance_m: f64,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    pub avg_speed_mps: Option<f64>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    pub calories: Option<u32>,
    pub has_gps: bool,
    pub has_workout: bool,
    pub raw_format: String,
    pub uploaded_intervals: bool,
    #[serde(default)]
    pub uploaded_smashrun: bool,
    #[serde(default)]
    pub gear_id: Option<String>,
    #[serde(default)]
    pub exclude_from_pr: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearItem {
    pub id: String,
    pub kind: String,
    pub brand: String,
    pub model: String,
    pub nickname: String,
    pub initial_distance_m: f64,
    pub max_distance_m: Option<f64>,
    pub default_sport: Option<String>,
    pub retired: bool,
    pub retired_at: Option<String>,
    pub notes: String,
    pub created_at: String,
    pub tracked_distance_m: f64,
    pub total_distance_m: f64,
    pub activity_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearInput {
    pub id: Option<String>,
    pub kind: String,
    pub brand: String,
    pub model: String,
    pub nickname: String,
    pub initial_distance_m: f64,
    pub max_distance_m: Option<f64>,
    pub default_sport: Option<String>,
    pub retired: bool,
    pub notes: String,
}

/// Map an activity's `sport` and `subsport` to a gear default sport bucket.
pub fn classify_gear_sport(sport: &str, subsport: &str) -> &'static str {
    let combined = format!(
        "{} {}",
        sport.trim().to_ascii_lowercase(),
        subsport.trim().to_ascii_lowercase()
    );
    if combined.contains("trail") {
        "trail_run"
    } else if combined.contains("run")
        || combined.contains("treadmill")
        || combined.contains("track")
        || combined.contains("street")
    {
        "road_run"
    } else if combined.contains("cycl")
        || combined.contains("bik")
        || combined.contains("ride")
        || combined.contains("spin")
    {
        "cycling"
    } else if combined.contains("hik") || combined.contains("walk") {
        "hiking"
    } else {
        "other"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IngestOutcome {
    Added(ActivitySummary),
    Upgraded(ActivitySummary),
    Duplicate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeeklyTotal {
    pub week_label: String,
    pub distance_m: f64,
    pub duration_ms: u64,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchAppRow {
    pub app_id: String,
    pub dir_name: String,
    pub name: String,
    pub category: String,
    pub icon: String,
    pub manifest_json: String,
    pub last_synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedWorkoutRecord {
    pub watch_path: String,
    pub provider_id: String,
    pub external_event_id: String,
    pub scheduled_date: Option<String>,
    pub name: String,
    pub sha256: String,
    pub synced_at: String,
}

pub struct ArchiveStore {
    data_dir: PathBuf,
    vault_dir: PathBuf,
    conn: Connection,
}

impl ArchiveStore {
    pub fn open_default() -> Result<Self> {
        let dir = ProjectDirs::from("app", "blaze", "Blaze")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".blaze-data"));
        Self::open_at(dir)
    }

    pub fn open_at(data_dir: PathBuf) -> Result<Self> {
        let vault_dir = data_dir.join("vault").join("activities");
        fs::create_dir_all(&vault_dir)?;
        let db_path = data_dir.join("blaze.db");
        let conn = Connection::open(db_path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let _ = conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;");
        let store = Self {
            data_dir,
            vault_dir,
            conn,
        };
        store.init_schema()?;
        let _ = store.beautify_raw_activity_names();
        Ok(store)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS activities (
                id TEXT PRIMARY KEY,
                sha256 TEXT UNIQUE NOT NULL,
                source_path TEXT,
                started_at TEXT,
                name TEXT NOT NULL,
                sport TEXT NOT NULL,
                subsport TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                elapsed_ms INTEGER NOT NULL,
                distance_m REAL NOT NULL,
                avg_hr INTEGER,
                max_hr INTEGER,
                avg_speed_mps REAL,
                ascent_m REAL,
                descent_m REAL,
                calories INTEGER,
                has_gps INTEGER NOT NULL,
                has_workout INTEGER NOT NULL,
                imported_at TEXT NOT NULL,
                raw_format TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS activity_uploads (
                activity_id TEXT NOT NULL,
                provider_id TEXT NOT NULL,
                remote_id TEXT NOT NULL,
                uploaded_at TEXT NOT NULL,
                PRIMARY KEY (activity_id, provider_id)
            );
            CREATE TABLE IF NOT EXISTS synced_workouts (
                watch_path TEXT PRIMARY KEY,
                provider_id TEXT NOT NULL,
                external_event_id TEXT NOT NULL,
                scheduled_date TEXT,
                name TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                synced_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS watch_apps (
                app_id TEXT PRIMARY KEY,
                dir_name TEXT NOT NULL,
                name TEXT NOT NULL,
                category TEXT NOT NULL,
                icon TEXT NOT NULL,
                manifest_json TEXT NOT NULL,
                last_synced_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS app_snapshots (
                app_id TEXT NOT NULL,
                stream_id TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                PRIMARY KEY (app_id, stream_id)
            );
            CREATE TABLE IF NOT EXISTS app_records (
                app_id TEXT NOT NULL,
                stream_id TEXT NOT NULL,
                record_key TEXT NOT NULL,
                ts_utc INTEGER,
                day_iso TEXT,
                payload_json TEXT NOT NULL,
                PRIMARY KEY (app_id, stream_id, record_key)
            );
            CREATE INDEX IF NOT EXISTS idx_app_records_lookup
                ON app_records(app_id, stream_id, day_iso, ts_utc);
            CREATE TABLE IF NOT EXISTS planned_workouts_cache (
                provider_id TEXT NOT NULL,
                external_event_id TEXT NOT NULL,
                scheduled_date TEXT NOT NULL,
                name TEXT NOT NULL,
                sport TEXT NOT NULL,
                description TEXT NOT NULL,
                program_json TEXT NOT NULL,
                degraded_notes_json TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (provider_id, external_event_id)
            );
            CREATE INDEX IF NOT EXISTS idx_planned_workouts_date
                ON planned_workouts_cache(scheduled_date, provider_id);
            CREATE TABLE IF NOT EXISTS gear (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                brand TEXT NOT NULL,
                model TEXT NOT NULL,
                nickname TEXT NOT NULL,
                initial_distance_m REAL NOT NULL DEFAULT 0,
                max_distance_m REAL,
                default_sport TEXT,
                retired INTEGER NOT NULL DEFAULT 0,
                retired_at TEXT,
                notes TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS activity_zones_cache (
                activity_id TEXT PRIMARY KEY,
                zones_sig TEXT NOT NULL,
                hr_z1_s INTEGER NOT NULL,
                hr_z2_s INTEGER NOT NULL,
                hr_z3_s INTEGER NOT NULL,
                hr_z4_s INTEGER NOT NULL,
                hr_z5_s INTEGER NOT NULL,
                pace_z1_s INTEGER NOT NULL,
                pace_z2_s INTEGER NOT NULL,
                pace_z3_s INTEGER NOT NULL,
                pace_z4_s INTEGER NOT NULL,
                pace_z5_s INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS activity_pr_cache (
                activity_id TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                kind TEXT NOT NULL,
                duration_s REAL NOT NULL,
                start_tp_idx INTEGER NOT NULL,
                end_tp_idx INTEGER NOT NULL,
                PRIMARY KEY (activity_id, kind)
            );
            CREATE TABLE IF NOT EXISTS watch_file_digests (
                watch_path TEXT PRIMARY KEY,
                file_size INTEGER NOT NULL,
                crc32 INTEGER NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS app_routines (
                id TEXT PRIMARY KEY,
                app_id TEXT NOT NULL,
                name TEXT NOT NULL,
                nodes_json TEXT NOT NULL,
                active_on_watch INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_app_routines_app_id
                ON app_routines (app_id, sort_order, updated_at);
            CREATE TABLE IF NOT EXISTS app_learned_exercises (
                app_id TEXT NOT NULL,
                exercise_id TEXT NOT NULL,
                name TEXT NOT NULL,
                default_duration_s INTEGER,
                default_sets INTEGER,
                default_reps INTEGER,
                default_rest_s INTEGER,
                bilateral INTEGER NOT NULL DEFAULT 0,
                hidden INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (app_id, exercise_id)
            );
            CREATE TABLE IF NOT EXISTS scheduled_plan_items (
                id TEXT PRIMARY KEY,
                scheduled_date TEXT NOT NULL,
                kind TEXT NOT NULL,
                ref_id TEXT NOT NULL,
                app_id TEXT,
                title TEXT NOT NULL,
                subtitle TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_scheduled_plan_date
                ON scheduled_plan_items (scheduled_date, kind);
            CREATE TABLE IF NOT EXISTS routes (
                id TEXT PRIMARY KEY,
                slug TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                source_format TEXT NOT NULL,
                distance_m REAL NOT NULL,
                ascent_m REAL NOT NULL,
                descent_m REAL NOT NULL,
                cue_count INTEGER NOT NULL,
                road_segment_count INTEGER NOT NULL,
                has_course_points INTEGER NOT NULL DEFAULT 0,
                osm_status TEXT NOT NULL DEFAULT 'none',
                sync_to_watch INTEGER NOT NULL DEFAULT 1,
                track_json TEXT NOT NULL,
                cues_json TEXT NOT NULL,
                roads_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS plugin_configs (
                plugin_id TEXT PRIMARY KEY,
                enabled INTEGER NOT NULL DEFAULT 1,
                config_json TEXT NOT NULL DEFAULT '{}',
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS wellness_daily (
                day_iso TEXT PRIMARY KEY,
                weight_kg REAL,
                body_fat_pct REAL,
                resting_hr REAL,
                hrv_rmssd REAL,
                sleep_secs INTEGER,
                steps INTEGER,
                spo2_pct REAL,
                respiratory_rate REAL,
                kcal_consumed REAL,
                protein_g REAL,
                carbs_g REAL,
                fat_g REAL,
                hydration_ml REAL,
                source TEXT NOT NULL DEFAULT '',
                pushed_intervals_at TEXT,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS watch_sync_checkpoints (
                kind TEXT NOT NULL,
                target_id TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                label TEXT NOT NULL DEFAULT '',
                synced_at TEXT NOT NULL,
                PRIMARY KEY (kind, target_id)
            );
            CREATE TABLE IF NOT EXISTS queued_watch_workouts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                file_name TEXT NOT NULL,
                scheduled_date TEXT,
                fit_bytes BLOB NOT NULL,
                created_at TEXT NOT NULL
            );
            ",
        )?;
        self.migrate_gear_column()?;
        self.migrate_exclude_pr_column()?;
        let _ = self.conn.execute(
            "ALTER TABLE app_learned_exercises ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self.conn.execute(
            "ALTER TABLE app_learned_exercises ADD COLUMN default_hr_zone INTEGER",
            [],
        );
        Ok(())
    }

    fn migrate_exclude_pr_column(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(activities)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if !cols.iter().any(|c| c == "exclude_from_pr") {
            self.conn.execute(
                "ALTER TABLE activities ADD COLUMN exclude_from_pr INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
            // Flush PR cache once so existing databases re-scan with hardened v2 filters.
            let _ = self.conn.execute("DELETE FROM activity_pr_cache", []);
        }
        Ok(())
    }

    fn migrate_gear_column(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA table_info(activities)")?;
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if !cols.iter().any(|c| c == "gear_id") {
            self.conn
                .execute("ALTER TABLE activities ADD COLUMN gear_id TEXT", [])?;
        }
        self.conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_activities_gear ON activities(gear_id)",
            [],
        )?;
        Ok(())
    }

    pub fn sha256_hex(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        format!("{:x}", h.finalize())
    }

    pub fn vault_path(&self, sha256: &str, format: &str) -> PathBuf {
        self.vault_dir.join(format!("{sha256}.{format}"))
    }

    /// Ingest a raw `.fit` activity file into the vault and SQLite index.
    /// Returns `Ok(Some(summary))` if newly added, or `Ok(None)` if duplicate.
    pub fn ingest_fit_bytes(
        &self,
        bytes: &[u8],
        source_path: &str,
        fallback_name: &str,
    ) -> Result<Option<ActivitySummary>> {
        let sha = Self::sha256_hex(bytes);
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM activities WHERE sha256 = ?1",
                params![sha],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Ok(None);
        }

        let parsed = parse_activity_fit(bytes, fallback_name)?;
        let vpath = self.vault_path(&sha, "fit");
        if !vpath.exists() {
            fs::write(&vpath, bytes)?;
        }
        let summary = self.insert_parsed_activity(&sha, source_path, "fit", &parsed)?;
        Ok(Some(summary))
    }

    pub fn ingest_tcx_bytes(
        &self,
        bytes: &[u8],
        source_path: &str,
        fallback_name: &str,
    ) -> Result<Option<ActivitySummary>> {
        let sha = Self::sha256_hex(bytes);
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM activities WHERE sha256 = ?1",
                params![sha],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Ok(None);
        }
        let xml = String::from_utf8_lossy(bytes);
        let parsed = import_tcx(&xml, fallback_name)?;
        let vpath = self.vault_path(&sha, "tcx");
        if !vpath.exists() {
            fs::write(&vpath, bytes)?;
        }
        let summary = self.insert_parsed_activity(&sha, source_path, "tcx", &parsed)?;
        Ok(Some(summary))
    }

    fn insert_parsed_activity(
        &self,
        sha: &str,
        source_path: &str,
        raw_format: &str,
        parsed: &ParsedActivity,
    ) -> Result<ActivitySummary> {
        let id = uuid::Uuid::new_v4().to_string();
        let started_at = parsed.started_at.map(|d| d.to_rfc3339());
        let has_gps = parsed
            .trackpoints
            .iter()
            .any(|p| p.lat.is_some() && p.lon.is_some());
        let now = Utc::now().to_rfc3339();
        let gear_id = self.find_default_gear_for_sport(&parsed.sport, &parsed.subsport)?;
        let display_name = friendly_activity_name(
            &parsed.name,
            &parsed.sport,
            &parsed.subsport,
            started_at.as_deref(),
        );

        self.conn.execute(
            "INSERT INTO activities (
                id, sha256, source_path, started_at, name, sport, subsport,
                duration_ms, elapsed_ms, distance_m, avg_hr, max_hr, avg_speed_mps,
                ascent_m, descent_m, calories, has_gps, has_workout, imported_at, raw_format, gear_id
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                id,
                sha,
                source_path,
                started_at,
                display_name,
                parsed.sport,
                parsed.subsport,
                parsed.duration_ms as i64,
                parsed.elapsed_ms as i64,
                parsed.distance_m,
                parsed.avg_hr.map(|v| v as i64),
                parsed.max_hr.map(|v| v as i64),
                parsed.avg_speed_mps,
                parsed.ascent_m,
                parsed.descent_m,
                parsed.calories.map(|v| v as i64),
                if has_gps { 1 } else { 0 },
                if parsed.has_workout { 1 } else { 0 },
                now,
                raw_format,
                gear_id,
            ],
        )?;

        Ok(ActivitySummary {
            id,
            sha256: sha.to_string(),
            started_at,
            name: display_name,
            sport: parsed.sport.clone(),
            subsport: parsed.subsport.clone(),
            duration_ms: parsed.duration_ms,
            elapsed_ms: parsed.elapsed_ms,
            distance_m: parsed.distance_m,
            avg_hr: parsed.avg_hr,
            max_hr: parsed.max_hr,
            avg_speed_mps: parsed.avg_speed_mps,
            ascent_m: parsed.ascent_m,
            descent_m: parsed.descent_m,
            calories: parsed.calories,
            has_gps,
            has_workout: parsed.has_workout,
            raw_format: raw_format.to_string(),
            uploaded_intervals: false,
            uploaded_smashrun: false,
            gear_id,
            exclude_from_pr: false,
        })
    }

    pub fn list_activities(&self) -> Result<Vec<ActivitySummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.sha256, a.started_at, a.name, a.sport, a.subsport,
                    a.duration_ms, a.elapsed_ms, a.distance_m, a.avg_hr, a.max_hr,
                    a.avg_speed_mps, a.ascent_m, a.descent_m, a.calories,
                    a.has_gps, a.has_workout, a.raw_format,
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'intervals_icu'),
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'smashrun'),
                    a.gear_id,
                    COALESCE(a.exclude_from_pr, 0)
             FROM activities a
             ORDER BY COALESCE(a.started_at, a.imported_at) DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ActivitySummary {
                id: r.get(0)?,
                sha256: r.get(1)?,
                started_at: r.get(2)?,
                name: r.get(3)?,
                sport: r.get(4)?,
                subsport: r.get(5)?,
                duration_ms: r.get::<_, i64>(6)? as u64,
                elapsed_ms: r.get::<_, i64>(7)? as u64,
                distance_m: r.get(8)?,
                avg_hr: r.get::<_, Option<i64>>(9)?.map(|v| v as u8),
                max_hr: r.get::<_, Option<i64>>(10)?.map(|v| v as u8),
                avg_speed_mps: r.get(11)?,
                ascent_m: r.get(12)?,
                descent_m: r.get(13)?,
                calories: r.get::<_, Option<i64>>(14)?.map(|v| v as u32),
                has_gps: r.get::<_, i64>(15)? != 0,
                has_workout: r.get::<_, i64>(16)? != 0,
                raw_format: r.get(17)?,
                uploaded_intervals: r.get::<_, i64>(18)? != 0,
                uploaded_smashrun: r.get::<_, i64>(19)? != 0,
                gear_id: r.get(20)?,
                exclude_from_pr: r.get::<_, i64>(21)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn has_remote_upload(&self, provider_id: &str, remote_id: &str) -> Result<bool> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT activity_id FROM activity_uploads WHERE provider_id = ?1 AND remote_id = ?2",
                params![provider_id, remote_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// Return `Some(activity_id)` if this remote activity is currently stored only as a summary.
    pub fn find_remote_only_activity(
        &self,
        provider_id: &str,
        remote_id: &str,
    ) -> Result<Option<String>> {
        let found: Option<String> = self
            .conn
            .query_row(
                "SELECT a.id FROM activities a
                 JOIN activity_uploads u ON u.activity_id = a.id
                 WHERE u.provider_id = ?1 AND u.remote_id = ?2 AND a.raw_format = 'remote'",
                params![provider_id, remote_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found)
    }

    /// Upgrade an existing summary-only `remote` row to a full FIT file stored in the vault.
    pub fn upgrade_activity_to_fit(
        &self,
        activity_id: &str,
        bytes: &[u8],
        fallback_name: &str,
    ) -> Result<bool> {
        let parsed = parse_activity_fit(bytes, fallback_name)?;
        let sha = Self::sha256_hex(bytes);
        let vpath = self.vault_path(&sha, "fit");
        if !vpath.exists() {
            fs::write(&vpath, bytes)?;
        }
        let has_gps = parsed
            .trackpoints
            .iter()
            .any(|p| p.lat.is_some() && p.lon.is_some());
        self.conn.execute(
            "UPDATE activities SET
                sha256 = ?2, raw_format = 'fit', has_gps = ?3, has_workout = ?4,
                duration_ms = ?5, elapsed_ms = ?6, distance_m = ?7,
                avg_hr = ?8, max_hr = ?9, avg_speed_mps = ?10,
                ascent_m = ?11, descent_m = ?12, calories = ?13
             WHERE id = ?1",
            params![
                activity_id,
                sha,
                if has_gps { 1 } else { 0 },
                if parsed.has_workout { 1 } else { 0 },
                parsed.duration_ms as i64,
                parsed.elapsed_ms as i64,
                parsed.distance_m,
                parsed.avg_hr.map(|v| v as i64),
                parsed.max_hr.map(|v| v as i64),
                parsed.avg_speed_mps,
                parsed.ascent_m,
                parsed.descent_m,
                parsed.calories.map(|v| v as i64),
            ],
        )?;
        self.invalidate_activity_zones_cache(activity_id);
        self.invalidate_activity_pr_cache(activity_id);
        Ok(true)
    }

    /// Store parsed Intervals.icu `streams.json` activity data, upgrading an existing summary row
    /// if `existing_id` is `Some`.
    pub fn ingest_or_upgrade_streams(
        &self,
        provider_id: &str,
        remote_id: &str,
        existing_id: Option<&str>,
        parsed: &ParsedActivity,
    ) -> Result<bool> {
        let json_bytes = serde_json::to_vec(parsed)?;
        let sha = Self::sha256_hex(format!("streams:{provider_id}:{remote_id}").as_bytes());
        let vpath = self.vault_path(&sha, "streams.json");
        fs::write(&vpath, &json_bytes)?;
        let has_gps = parsed
            .trackpoints
            .iter()
            .any(|p| p.lat.is_some() && p.lon.is_some());

        if let Some(id) = existing_id {
            self.conn.execute(
                "UPDATE activities SET
                    sha256 = ?2, raw_format = 'streams', has_gps = ?3,
                    duration_ms = ?4, elapsed_ms = ?5, distance_m = ?6,
                    avg_hr = ?7, max_hr = ?8, avg_speed_mps = ?9,
                    ascent_m = ?10, calories = ?11
                 WHERE id = ?1",
                params![
                    id,
                    sha,
                    if has_gps { 1 } else { 0 },
                    parsed.duration_ms as i64,
                    parsed.elapsed_ms as i64,
                    parsed.distance_m,
                    parsed.avg_hr.map(|v| v as i64),
                    parsed.max_hr.map(|v| v as i64),
                    parsed.avg_speed_mps,
                    parsed.ascent_m,
                    parsed.calories.map(|v| v as i64),
                ],
            )?;
            self.invalidate_activity_zones_cache(id);
            self.invalidate_activity_pr_cache(id);
            return Ok(true);
        }

        let id = uuid::Uuid::new_v4().to_string();
        let started_at = parsed.started_at.map(|d| d.to_rfc3339());
        let now = Utc::now().to_rfc3339();
        let source_path = format!("{provider_id}://{remote_id}");
        let gear_id = self.find_default_gear_for_sport(&parsed.sport, &parsed.subsport)?;
        self.conn.execute(
            "INSERT OR IGNORE INTO activities (
                id, sha256, source_path, started_at, name, sport, subsport,
                duration_ms, elapsed_ms, distance_m, avg_hr, max_hr, avg_speed_mps,
                ascent_m, descent_m, calories, has_gps, has_workout, imported_at, raw_format, gear_id
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                id,
                sha,
                source_path,
                started_at,
                parsed.name,
                parsed.sport,
                parsed.subsport,
                parsed.duration_ms as i64,
                parsed.elapsed_ms as i64,
                parsed.distance_m,
                parsed.avg_hr.map(|v| v as i64),
                parsed.max_hr.map(|v| v as i64),
                parsed.avg_speed_mps,
                parsed.ascent_m,
                parsed.descent_m,
                parsed.calories.map(|v| v as i64),
                if has_gps { 1 } else { 0 },
                0i64,
                now,
                "streams",
                gear_id,
            ],
        )?;
        self.mark_uploaded(&id, provider_id, remote_id)?;
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ingest_remote_summary(
        &self,
        provider_id: &str,
        remote_id: &str,
        started_at: Option<&str>,
        name: &str,
        sport: &str,
        duration_ms: u64,
        elapsed_ms: u64,
        distance_m: f64,
        avg_hr: Option<u8>,
        max_hr: Option<u8>,
        avg_speed_mps: Option<f64>,
        ascent_m: Option<f64>,
        calories: Option<u32>,
    ) -> Result<Option<ActivitySummary>> {
        if self.has_remote_upload(provider_id, remote_id)? {
            return Ok(None);
        }
        let sha = Self::sha256_hex(format!("remote:{provider_id}:{remote_id}").as_bytes());
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM activities WHERE sha256 = ?1",
                params![sha],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Ok(None);
        }

        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let source_path = format!("{provider_id}://{remote_id}");
        let gear_id = self.find_default_gear_for_sport(sport, "generic")?;
        let display_name = friendly_activity_name(name, sport, "generic", started_at);
        self.conn.execute(
            "INSERT INTO activities (
                id, sha256, source_path, started_at, name, sport, subsport,
                duration_ms, elapsed_ms, distance_m, avg_hr, max_hr, avg_speed_mps,
                ascent_m, descent_m, calories, has_gps, has_workout, imported_at, raw_format, gear_id
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
            params![
                id,
                sha,
                source_path,
                started_at,
                display_name,
                sport,
                "generic",
                duration_ms as i64,
                elapsed_ms as i64,
                distance_m,
                avg_hr.map(|v| v as i64),
                max_hr.map(|v| v as i64),
                avg_speed_mps,
                ascent_m,
                Option::<f64>::None,
                calories.map(|v| v as i64),
                0i64,
                0i64,
                now,
                "remote",
                gear_id,
            ],
        )?;
        self.mark_uploaded(&id, provider_id, remote_id)?;

        Ok(Some(ActivitySummary {
            id,
            sha256: sha,
            started_at: started_at.map(|s| s.to_string()),
            name: display_name,
            sport: sport.to_string(),
            subsport: "generic".into(),
            duration_ms,
            elapsed_ms,
            distance_m,
            avg_hr,
            max_hr,
            avg_speed_mps,
            ascent_m,
            descent_m: None,
            calories,
            has_gps: false,
            has_workout: false,
            raw_format: "remote".into(),
            uploaded_intervals: provider_id == "intervals_icu",
            uploaded_smashrun: provider_id == "smashrun",
            gear_id,
            exclude_from_pr: false,
        }))
    }

    /// Match an existing activity within ±2 minutes of `started_at` and ±5% distance (min 100 m).
    pub fn find_matching_activity(
        &self,
        started_at: Option<DateTime<Utc>>,
        distance_m: f64,
        remote_only: bool,
    ) -> Result<Option<(String, String)>> {
        let Some(target_dt) = started_at else {
            return Ok(None);
        };
        let sql = if remote_only {
            "SELECT id, raw_format, started_at, distance_m FROM activities
             WHERE raw_format = 'remote' AND started_at IS NOT NULL"
        } else {
            "SELECT id, raw_format, started_at, distance_m FROM activities
             WHERE raw_format != 'remote' AND started_at IS NOT NULL"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?;
        for row in rows {
            let (id, fmt, started_str, row_dist) = row?;
            let Ok(row_dt) = DateTime::parse_from_rfc3339(&started_str) else {
                continue;
            };
            let dt_diff = (row_dt.with_timezone(&Utc) - target_dt).num_seconds().abs();
            if dt_diff > 120 {
                continue;
            }
            let dist_ok = distance_m <= 1.0
                || row_dist <= 1.0
                || (row_dist - distance_m).abs() <= (distance_m * 0.05).max(100.0);
            if dist_ok {
                return Ok(Some((id, fmt)));
            }
        }
        Ok(None)
    }

    fn upgrade_activity_file(
        &self,
        existing_id: &str,
        sha: &str,
        raw_format: &str,
        bytes: &[u8],
        parsed: &ParsedActivity,
    ) -> Result<ActivitySummary> {
        let vpath = self.vault_path(sha, raw_format);
        if !vpath.exists() {
            fs::write(&vpath, bytes)?;
        }
        let has_gps = parsed
            .trackpoints
            .iter()
            .any(|p| p.lat.is_some() && p.lon.is_some());
        self.conn.execute(
            "UPDATE activities SET
                sha256 = ?2, raw_format = ?3, has_gps = ?4, has_workout = ?5,
                duration_ms = ?6, elapsed_ms = ?7, distance_m = ?8,
                avg_hr = ?9, max_hr = ?10, avg_speed_mps = ?11,
                ascent_m = ?12, descent_m = ?13, calories = ?14
             WHERE id = ?1",
            params![
                existing_id,
                sha,
                raw_format,
                if has_gps { 1 } else { 0 },
                if parsed.has_workout { 1 } else { 0 },
                parsed.duration_ms as i64,
                parsed.elapsed_ms as i64,
                parsed.distance_m,
                parsed.avg_hr.map(|v| v as i64),
                parsed.max_hr.map(|v| v as i64),
                parsed.avg_speed_mps,
                parsed.ascent_m,
                parsed.descent_m,
                parsed.calories.map(|v| v as i64),
            ],
        )?;
        self.invalidate_activity_zones_cache(existing_id);
        self.invalidate_activity_pr_cache(existing_id);
        self.list_activities()?
            .into_iter()
            .find(|a| a.id == existing_id)
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows.into())
    }

    /// Smart ingest for `.fit`, `.tcx`, or `.gpx` bytes: deduplicates by SHA-256 and
    /// start-time/distance, and automatically upgrades matching summary-only stubs in place.
    pub fn ingest_activity_smart(
        &self,
        raw_format: &str,
        bytes: &[u8],
        source_path: &str,
        fallback_name: &str,
    ) -> Result<IngestOutcome> {
        let sha = Self::sha256_hex(bytes);
        let exists: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM activities WHERE sha256 = ?1",
                params![sha],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Ok(IngestOutcome::Duplicate);
        }

        let parsed = match raw_format {
            "fit" => parse_activity_fit(bytes, fallback_name)?,
            "tcx" => import_tcx(&String::from_utf8_lossy(bytes), fallback_name)?,
            "gpx" => import_gpx(&String::from_utf8_lossy(bytes), fallback_name)?,
            other => {
                return Err(crate::error::BlazeError::Command(format!(
                    "Unsupported activity format: {other}"
                )));
            }
        };

        if let Some((existing_id, _)) =
            self.find_matching_activity(parsed.started_at, parsed.distance_m, true)?
        {
            let upgraded =
                self.upgrade_activity_file(&existing_id, &sha, raw_format, bytes, &parsed)?;
            return Ok(IngestOutcome::Upgraded(upgraded));
        }

        if self
            .find_matching_activity(parsed.started_at, parsed.distance_m, false)?
            .is_some()
        {
            return Ok(IngestOutcome::Duplicate);
        }

        let vpath = self.vault_path(&sha, raw_format);
        if !vpath.exists() {
            fs::write(&vpath, bytes)?;
        }
        let added = self.insert_parsed_activity(&sha, source_path, raw_format, &parsed)?;
        Ok(IngestOutcome::Added(added))
    }

    /// Smart ingest for remote stream payloads (e.g. Smashrun or Intervals.icu).
    /// Upgrades matching `remote` stubs in place without overwriting higher-fidelity FIT/GPX/TCX files.
    pub fn ingest_or_upgrade_streams_smart(
        &self,
        provider_id: &str,
        remote_id: &str,
        parsed: &ParsedActivity,
    ) -> Result<IngestOutcome> {
        let remote_only_id = self.find_remote_only_activity(provider_id, remote_id)?;
        if self.has_remote_upload(provider_id, remote_id)? && remote_only_id.is_none() {
            return Ok(IngestOutcome::Duplicate);
        }

        let match_remote = match remote_only_id {
            Some(id) => Some(id),
            None => self
                .find_matching_activity(parsed.started_at, parsed.distance_m, true)?
                .map(|(id, _)| id),
        };

        if let Some(existing_id) = match_remote {
            self.ingest_or_upgrade_streams(provider_id, remote_id, Some(&existing_id), parsed)?;
            let _ = self.mark_uploaded(&existing_id, provider_id, remote_id);
            let upgraded = self
                .list_activities()?
                .into_iter()
                .find(|a| a.id == existing_id)
                .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)?;
            return Ok(IngestOutcome::Upgraded(upgraded));
        }

        if let Some((existing_id, _)) =
            self.find_matching_activity(parsed.started_at, parsed.distance_m, false)?
        {
            let _ = self.mark_uploaded(&existing_id, provider_id, remote_id);
            return Ok(IngestOutcome::Duplicate);
        }

        self.ingest_or_upgrade_streams(provider_id, remote_id, None, parsed)?;
        let sha = Self::sha256_hex(format!("streams:{provider_id}:{remote_id}").as_bytes());
        let added = self
            .list_activities()?
            .into_iter()
            .find(|a| a.sha256 == sha)
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)?;
        Ok(IngestOutcome::Added(added))
    }

    pub fn delete_activity(&self, id: &str) -> Result<bool> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT sha256, raw_format FROM activities WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((sha, raw_format)) = row else {
            return Ok(false);
        };
        self.conn.execute(
            "DELETE FROM activity_uploads WHERE activity_id = ?1",
            params![id],
        )?;
        self.invalidate_activity_zones_cache(id);
        self.invalidate_activity_pr_cache(id);
        self.conn
            .execute("DELETE FROM activities WHERE id = ?1", params![id])?;

        if raw_format != "remote" {
            let remaining: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM activities WHERE sha256 = ?1",
                params![sha],
                |r| r.get(0),
            )?;
            if remaining == 0 {
                let ext = if raw_format == "streams" {
                    "streams.json"
                } else {
                    raw_format.as_str()
                };
                let p = self.vault_path(&sha, ext);
                if p.exists() {
                    let _ = fs::remove_file(p);
                }
            }
        }
        Ok(true)
    }

    pub fn count_summary_only_activities(&self) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM activities WHERE raw_format = 'remote'",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn delete_summary_only_activities(&self) -> Result<usize> {
        self.conn.execute(
            "DELETE FROM activity_uploads
             WHERE activity_id IN (SELECT id FROM activities WHERE raw_format = 'remote')",
            [],
        )?;
        let deleted = self
            .conn
            .execute("DELETE FROM activities WHERE raw_format = 'remote'", [])?;
        Ok(deleted)
    }

    pub fn load_activity_raw(&self, id: &str) -> Result<(ActivitySummary, Vec<u8>)> {
        let summary = self.conn.query_row(
            "SELECT a.id, a.sha256, a.started_at, a.name, a.sport, a.subsport,
                    a.duration_ms, a.elapsed_ms, a.distance_m, a.avg_hr, a.max_hr,
                    a.avg_speed_mps, a.ascent_m, a.descent_m, a.calories,
                    a.has_gps, a.has_workout, a.raw_format,
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'intervals_icu'),
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'smashrun'),
                    a.gear_id,
                    COALESCE(a.exclude_from_pr, 0)
             FROM activities a
             WHERE a.id = ?1",
            params![id],
            |r| {
                Ok(ActivitySummary {
                    id: r.get(0)?,
                    sha256: r.get(1)?,
                    started_at: r.get(2)?,
                    name: r.get(3)?,
                    sport: r.get(4)?,
                    subsport: r.get(5)?,
                    duration_ms: r.get::<_, i64>(6)? as u64,
                    elapsed_ms: r.get::<_, i64>(7)? as u64,
                    distance_m: r.get(8)?,
                    avg_hr: r.get::<_, Option<i64>>(9)?.map(|v| v as u8),
                    max_hr: r.get::<_, Option<i64>>(10)?.map(|v| v as u8),
                    avg_speed_mps: r.get(11)?,
                    ascent_m: r.get(12)?,
                    descent_m: r.get(13)?,
                    calories: r.get::<_, Option<i64>>(14)?.map(|v| v as u32),
                    has_gps: r.get::<_, i64>(15)? != 0,
                    has_workout: r.get::<_, i64>(16)? != 0,
                    raw_format: r.get(17)?,
                    uploaded_intervals: r.get::<_, i64>(18)? != 0,
                    uploaded_smashrun: r.get::<_, i64>(19)? != 0,
                    gear_id: r.get(20)?,
                    exclude_from_pr: r.get::<_, i64>(21)? != 0,
                })
            },
        )?;
        if summary.raw_format == "remote" {
            return Ok((summary, Vec::new()));
        }
        let ext = if summary.raw_format == "streams" {
            "streams.json"
        } else {
            &summary.raw_format
        };
        let bytes = fs::read(self.vault_path(&summary.sha256, ext))?;
        Ok((summary, bytes))
    }

    pub fn load_activity_detail(&self, id: &str) -> Result<ParsedActivity> {
        let (summary, bytes) = self.load_activity_raw(id)?;
        if summary.raw_format == "streams" {
            return Ok(serde_json::from_slice(&bytes)?);
        }
        if summary.raw_format == "remote" {
            let started_at = summary
                .started_at
                .as_deref()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));
            return Ok(ParsedActivity {
                started_at,
                name: summary.name,
                sport: summary.sport,
                subsport: summary.subsport,
                duration_ms: summary.duration_ms,
                elapsed_ms: summary.elapsed_ms,
                distance_m: summary.distance_m,
                avg_hr: summary.avg_hr,
                max_hr: summary.max_hr,
                avg_speed_mps: summary.avg_speed_mps,
                ascent_m: summary.ascent_m,
                descent_m: summary.descent_m,
                calories: summary.calories,
                trackpoints: Vec::new(),
                laps: Vec::new(),
                splits_km: Vec::new(),
                splits_mi: Vec::new(),
                step_compliance: Vec::new(),
                has_workout: false,
            });
        }
        if summary.raw_format == "tcx" {
            import_tcx(&String::from_utf8_lossy(&bytes), &summary.name)
        } else if summary.raw_format == "gpx" {
            import_gpx(&String::from_utf8_lossy(&bytes), &summary.name)
        } else {
            parse_activity_fit(&bytes, &summary.name)
        }
    }

    /// Back up the original activity file once, repair GPS anomalies, persist the repaired
    /// activity as `streams.json`, and invalidate PR/zone caches.
    pub fn apply_gps_repair(
        &self,
        id: &str,
    ) -> Result<(ActivitySummary, ParsedActivity, crate::fit::GpsRepairResult)> {
        let (summary, raw_bytes) = self.load_activity_raw(id)?;
        let detail = self.load_activity_detail(id)?;

        // Preserve original file once so the repair is always reversible on disk.
        let orig_ext = if summary.raw_format == "streams" {
            "streams.json"
        } else {
            summary.raw_format.as_str()
        };
        let backup_path = self.vault_dir.join(format!("{id}.orig.{orig_ext}"));
        if !backup_path.exists() {
            let _ = fs::write(&backup_path, &raw_bytes);
        }

        let (repaired, repair_res) = crate::fit::repair_activity_gps(&detail);
        let json_bytes = serde_json::to_vec(&repaired)?;
        let new_sha = Self::sha256_hex(&json_bytes);
        let new_path = self.vault_path(&new_sha, "streams.json");
        fs::write(&new_path, &json_bytes)?;

        self.conn.execute(
            "UPDATE activities
             SET sha256 = ?1,
                 raw_format = 'streams',
                 distance_m = ?2,
                 avg_speed_mps = ?3,
                 ascent_m = ?4,
                 descent_m = ?5
             WHERE id = ?6",
            params![
                new_sha,
                repaired.distance_m,
                repaired.avg_speed_mps,
                repaired.ascent_m,
                repaired.descent_m,
                id
            ],
        )?;
        let _ = self.conn.execute(
            "DELETE FROM activity_pr_cache WHERE activity_id = ?1",
            params![id],
        );
        let _ = self.conn.execute(
            "DELETE FROM activity_zones_cache WHERE activity_id = ?1",
            params![id],
        );

        let updated = self.load_activity_raw(id)?.0;
        Ok((updated, repaired, repair_res))
    }

    pub fn mark_uploaded(
        &self,
        activity_id: &str,
        provider_id: &str,
        remote_id: &str,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT OR REPLACE INTO activity_uploads (activity_id, provider_id, remote_id, uploaded_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![activity_id, provider_id, remote_id, now],
        )?;
        Ok(())
    }

    pub fn get_activity_remote_id(
        &self,
        activity_id: &str,
        provider_id: &str,
    ) -> Result<Option<String>> {
        let id = self
            .conn
            .query_row(
                "SELECT remote_id FROM activity_uploads WHERE activity_id = ?1 AND provider_id = ?2",
                params![activity_id, provider_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(id)
    }

    pub fn pending_uploads(&self, provider_id: &str) -> Result<Vec<ActivitySummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.sha256, a.started_at, a.name, a.sport, a.subsport,
                    a.duration_ms, a.elapsed_ms, a.distance_m, a.avg_hr, a.max_hr,
                    a.avg_speed_mps, a.ascent_m, a.descent_m, a.calories,
                    a.has_gps, a.has_workout, a.raw_format,
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'intervals_icu'),
                    EXISTS(SELECT 1 FROM activity_uploads u WHERE u.activity_id = a.id AND u.provider_id = 'smashrun'),
                    a.gear_id,
                    COALESCE(a.exclude_from_pr, 0)
             FROM activities a
             WHERE a.raw_format = 'fit'
               AND (
                   a.source_path LIKE '/Apps/%'
                   OR a.source_path LIKE '/Activity/%'
                   OR a.source_path LIKE '/Activities/%'
                   OR a.source_path LIKE 'watch://%'
               )
               AND NOT EXISTS (
                   SELECT 1 FROM activity_uploads u
                   WHERE u.activity_id = a.id AND u.provider_id = ?1
               )
             ORDER BY COALESCE(a.started_at, a.imported_at) DESC",
        )?;
        let rows = stmt.query_map(params![provider_id], |r| {
            Ok(ActivitySummary {
                id: r.get(0)?,
                sha256: r.get(1)?,
                started_at: r.get(2)?,
                name: r.get(3)?,
                sport: r.get(4)?,
                subsport: r.get(5)?,
                duration_ms: r.get::<_, i64>(6)? as u64,
                elapsed_ms: r.get::<_, i64>(7)? as u64,
                distance_m: r.get(8)?,
                avg_hr: r.get::<_, Option<i64>>(9)?.map(|v| v as u8),
                max_hr: r.get::<_, Option<i64>>(10)?.map(|v| v as u8),
                avg_speed_mps: r.get(11)?,
                ascent_m: r.get(12)?,
                descent_m: r.get(13)?,
                calories: r.get::<_, Option<i64>>(14)?.map(|v| v as u32),
                has_gps: r.get::<_, i64>(15)? != 0,
                has_workout: r.get::<_, i64>(16)? != 0,
                raw_format: r.get(17)?,
                uploaded_intervals: r.get::<_, i64>(18)? != 0,
                uploaded_smashrun: r.get::<_, i64>(19)? != 0,
                gear_id: r.get(20)?,
                exclude_from_pr: r.get::<_, i64>(21)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn weekly_totals(&self, max_weeks: usize) -> Result<Vec<WeeklyTotal>> {
        let activities = self.list_activities()?;
        let mut map: std::collections::BTreeMap<(i32, u32), WeeklyTotal> =
            std::collections::BTreeMap::new();
        for a in activities {
            let Some(ref s) = a.started_at else { continue };
            let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) else {
                continue;
            };
            let iso = dt.iso_week();
            let key = (iso.year(), iso.week());
            let entry = map.entry(key).or_insert_with(|| WeeklyTotal {
                week_label: format!("{}-W{:02}", iso.year(), iso.week()),
                distance_m: 0.0,
                duration_ms: 0,
                count: 0,
            });
            entry.distance_m += a.distance_m;
            entry.duration_ms += a.duration_ms;
            entry.count += 1;
        }
        let mut items: Vec<WeeklyTotal> = map.into_values().collect();
        if items.len() > max_weeks {
            items = items.split_off(items.len() - max_weeks);
        }
        Ok(items)
    }

    pub fn list_synced_workouts(&self, provider_id: &str) -> Result<Vec<SyncedWorkoutRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT watch_path, provider_id, external_event_id, scheduled_date, name, sha256, synced_at
             FROM synced_workouts WHERE provider_id = ?1",
        )?;
        let rows = stmt.query_map(params![provider_id], |r| {
            Ok(SyncedWorkoutRecord {
                watch_path: r.get(0)?,
                provider_id: r.get(1)?,
                external_event_id: r.get(2)?,
                scheduled_date: r.get(3)?,
                name: r.get(4)?,
                sha256: r.get(5)?,
                synced_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_synced_workout(&self, rec: &SyncedWorkoutRecord) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO synced_workouts
             (watch_path, provider_id, external_event_id, scheduled_date, name, sha256, synced_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                rec.watch_path,
                rec.provider_id,
                rec.external_event_id,
                rec.scheduled_date,
                rec.name,
                rec.sha256,
                rec.synced_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_synced_workout(&self, watch_path: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM synced_workouts WHERE watch_path = ?1",
            params![watch_path],
        )?;
        Ok(())
    }

    pub fn clear_provider_synced_workouts(&self, provider_id: &str) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT watch_path FROM synced_workouts WHERE provider_id = ?1")?;
        let rows = stmt.query_map(params![provider_id], |r| r.get::<_, String>(0))?;
        let mut paths = Vec::new();
        for r in rows {
            paths.push(r?);
        }
        self.conn.execute(
            "DELETE FROM synced_workouts WHERE provider_id = ?1",
            params![provider_id],
        )?;
        Ok(paths)
    }

    /// Distinct YYYY-MM-DD dates with at least one completed activity in `[oldest_iso, newest_iso]`.
    pub fn completed_activity_dates(
        &self,
        oldest_iso: &str,
        newest_iso: &str,
    ) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT substr(started_at, 1, 10)
             FROM activities
             WHERE started_at IS NOT NULL
               AND substr(started_at, 1, 10) >= ?1
               AND substr(started_at, 1, 10) <= ?2",
        )?;
        let rows = stmt
            .query_map(params![oldest_iso, newest_iso], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<std::collections::HashSet<_>, _>>()?;
        Ok(rows)
    }

    pub fn clear_provider_planned_workouts(&self, provider_id: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM planned_workouts_cache WHERE provider_id = ?1",
            params![provider_id],
        )?;
        Ok(deleted)
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        let mut s = AppSettings::default();
        let mut stmt = self.conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (k, v) = row?;
            match k.as_str() {
                "units" => s.units = v,
                "sync_days_ahead" => {
                    if let Ok(n) = v.parse() {
                        s.sync_days_ahead = n;
                    }
                }
                "prune_after_days" => {
                    if let Ok(n) = v.parse() {
                        s.prune_after_days = n;
                    }
                }
                "auto_upload_intervals" => s.auto_upload_intervals = v == "true",
                "intervals_athlete_id" => s.intervals_athlete_id = v,
                "smashrun_client_id" => s.smashrun_client_id = v,
                "auto_upload_smashrun" => s.auto_upload_smashrun = v == "true",
                "theme_mode" => s.theme_mode = v,
                "accent_color" => s.accent_color = v,
                "auto_sync_on_connect" => s.auto_sync_on_connect = v == "true",
                "sync_trainasone_workouts" => s.sync_trainasone_workouts = v == "true",
                "week_starts_on" if v == "monday" || v == "sunday" => {
                    s.week_starts_on = v;
                }
                "training_zones_json" => {
                    if let Ok(z) = serde_json::from_str::<crate::archive::zones::TrainingZones>(&v)
                    {
                        s.zones = z.normalized();
                    }
                }
                "athlete_profile_json" => {
                    if let Ok(a) = serde_json::from_str::<AthleteProfile>(&v) {
                        s.athlete = a;
                    }
                }
                "bridge_url" if !v.trim().is_empty() => {
                    s.bridge_url = Some(v);
                }
                _ => {}
            }
        }
        Ok(s)
    }

    pub fn save_settings(&self, s: &AppSettings) -> Result<()> {
        let pairs = [
            ("units", s.units.clone()),
            ("sync_days_ahead", s.sync_days_ahead.to_string()),
            ("prune_after_days", s.prune_after_days.to_string()),
            (
                "auto_upload_intervals",
                if s.auto_upload_intervals {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            ("intervals_athlete_id", s.intervals_athlete_id.clone()),
            ("smashrun_client_id", s.smashrun_client_id.clone()),
            (
                "auto_upload_smashrun",
                if s.auto_upload_smashrun {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            ("theme_mode", s.theme_mode.clone()),
            ("accent_color", s.accent_color.clone()),
            (
                "auto_sync_on_connect",
                if s.auto_sync_on_connect {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            (
                "sync_trainasone_workouts",
                if s.sync_trainasone_workouts {
                    "true"
                } else {
                    "false"
                }
                .to_string(),
            ),
            (
                "week_starts_on",
                if s.week_starts_on == "sunday" {
                    "sunday"
                } else {
                    "monday"
                }
                .to_string(),
            ),
            (
                "training_zones_json",
                serde_json::to_string(&s.zones.normalized()).unwrap_or_default(),
            ),
            (
                "athlete_profile_json",
                serde_json::to_string(&s.athlete).unwrap_or_else(|_| "{}".into()),
            ),
            ("bridge_url", s.bridge_url.clone().unwrap_or_default()),
        ];
        for (k, v) in pairs {
            self.conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_watch_app(
        &self,
        app_id: &str,
        dir_name: &str,
        name: &str,
        category: &str,
        icon: &str,
        manifest_json: &str,
        last_synced_at: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO watch_apps
             (app_id, dir_name, name, category, icon, manifest_json, last_synced_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                app_id,
                dir_name,
                name,
                category,
                icon,
                manifest_json,
                last_synced_at
            ],
        )?;
        Ok(())
    }

    pub fn list_watch_apps(&self) -> Result<Vec<WatchAppRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT app_id, dir_name, name, category, icon, manifest_json, last_synced_at
             FROM watch_apps
             ORDER BY LOWER(name) ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(WatchAppRow {
                app_id: r.get(0)?,
                dir_name: r.get(1)?,
                name: r.get(2)?,
                category: r.get(3)?,
                icon: r.get(4)?,
                manifest_json: r.get(5)?,
                last_synced_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_watch_app(&self, app_id: &str) -> Result<Option<WatchAppRow>> {
        self.conn
            .query_row(
                "SELECT app_id, dir_name, name, category, icon, manifest_json, last_synced_at
                 FROM watch_apps WHERE app_id = ?1",
                params![app_id],
                |r| {
                    Ok(WatchAppRow {
                        app_id: r.get(0)?,
                        dir_name: r.get(1)?,
                        name: r.get(2)?,
                        category: r.get(3)?,
                        icon: r.get(4)?,
                        manifest_json: r.get(5)?,
                        last_synced_at: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_app_snapshot(
        &self,
        app_id: &str,
        stream_id: &str,
        updated_at: &str,
        payload_json: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO app_snapshots (app_id, stream_id, updated_at, payload_json)
             VALUES (?1, ?2, ?3, ?4)",
            params![app_id, stream_id, updated_at, payload_json],
        )?;
        Ok(())
    }

    pub fn get_app_snapshots(&self, app_id: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT stream_id, payload_json FROM app_snapshots WHERE app_id = ?1")?;
        let rows = stmt.query_map(params![app_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn upsert_app_records_batch(
        &self,
        app_id: &str,
        stream_id: &str,
        records: &[(String, Option<i64>, Option<String>, String)],
    ) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO app_records
                 (app_id, stream_id, record_key, ts_utc, day_iso, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (record_key, ts_utc, day_iso, payload_json) in records {
                stmt.execute(params![
                    app_id,
                    stream_id,
                    record_key,
                    ts_utc,
                    day_iso,
                    payload_json
                ])?;
            }
        }
        tx.commit()?;
        Ok(records.len())
    }

    pub fn count_app_records(&self, app_id: &str, stream_id: &str) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM app_records WHERE app_id = ?1 AND stream_id = ?2",
            params![app_id, stream_id],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }

    pub fn watch_app_stats(&self, app_id: &str) -> Result<(usize, Option<String>)> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM app_records WHERE app_id = ?1",
            params![app_id],
            |r| r.get(0),
        )?;
        let latest_day: Option<String> = self
            .conn
            .query_row(
                "SELECT MAX(day_iso) FROM app_records WHERE app_id = ?1 AND day_iso IS NOT NULL",
                params![app_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        Ok((total.max(0) as usize, latest_day))
    }

    pub fn query_app_records(
        &self,
        app_id: &str,
        stream_id: &str,
        min_day_iso: Option<&str>,
        min_ts_utc: Option<i64>,
    ) -> Result<Vec<String>> {
        let mut out = Vec::new();
        match (min_day_iso, min_ts_utc) {
            (Some(day), Some(ts)) => {
                let mut stmt = self.conn.prepare(
                    "SELECT payload_json FROM app_records
                     WHERE app_id = ?1 AND stream_id = ?2
                       AND ((day_iso IS NOT NULL AND day_iso >= ?3) OR (ts_utc IS NOT NULL AND ts_utc >= ?4))
                     ORDER BY COALESCE(day_iso, '') ASC, COALESCE(ts_utc, 0) ASC, record_key ASC",
                )?;
                let rows = stmt.query_map(params![app_id, stream_id, day, ts], |r| r.get(0))?;
                for row in rows {
                    out.push(row?);
                }
            }
            _ => {
                let mut stmt = self.conn.prepare(
                    "SELECT payload_json FROM app_records
                     WHERE app_id = ?1 AND stream_id = ?2
                     ORDER BY COALESCE(day_iso, '') ASC, COALESCE(ts_utc, 0) ASC, record_key ASC",
                )?;
                let rows = stmt.query_map(params![app_id, stream_id], |r| r.get(0))?;
                for row in rows {
                    out.push(row?);
                }
            }
        }
        Ok(out)
    }

    pub fn query_app_records_day_range(
        &self,
        app_id: &str,
        stream_id: &str,
        oldest_day_iso: &str,
        newest_day_iso: &str,
    ) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT day_iso, payload_json FROM app_records
             WHERE app_id = ?1 AND stream_id = ?2
               AND day_iso IS NOT NULL AND day_iso >= ?3 AND day_iso <= ?4
             ORDER BY day_iso ASC, COALESCE(ts_utc, 0) ASC, record_key ASC",
        )?;
        let rows = stmt.query_map(
            params![app_id, stream_id, oldest_day_iso, newest_day_iso],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Replace cached planned workouts for a specific provider inside `[oldest_iso, newest_iso]`.
    /// Leaves other providers and dates outside the range untouched.
    pub fn replace_planned_workouts_range(
        &self,
        provider_id: &str,
        oldest_iso: &str,
        newest_iso: &str,
        workouts: &[crate::providers::PlannedWorkout],
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM planned_workouts_cache
             WHERE provider_id = ?1 AND scheduled_date >= ?2 AND scheduled_date <= ?3",
            params![provider_id, oldest_iso, newest_iso],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO planned_workouts_cache (
                    provider_id, external_event_id, scheduled_date, name, sport,
                    description, program_json, degraded_notes_json, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for w in workouts {
                let Some(date) = w.date else {
                    continue;
                };
                let date_iso = date.format("%Y-%m-%d").to_string();
                let program_json = serde_json::to_string(&w.program)?;
                let notes_json = serde_json::to_string(&w.degraded_notes)?;
                stmt.execute(params![
                    provider_id,
                    w.external_event_id,
                    date_iso,
                    w.name,
                    w.sport,
                    w.description,
                    program_json,
                    notes_json,
                    now,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Read cached planned workouts across all training providers within `[oldest_iso, newest_iso]`.
    pub fn list_planned_workouts_range(
        &self,
        oldest_iso: &str,
        newest_iso: &str,
    ) -> Result<Vec<crate::providers::PlannedWorkout>> {
        let mut stmt = self.conn.prepare(
            "SELECT provider_id, external_event_id, scheduled_date, name, sport,
                    description, program_json, degraded_notes_json
             FROM planned_workouts_cache
             WHERE scheduled_date >= ?1 AND scheduled_date <= ?2
             ORDER BY scheduled_date ASC, LOWER(name) ASC",
        )?;
        let rows = stmt.query_map(params![oldest_iso, newest_iso], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (
                provider_id,
                external_event_id,
                scheduled_date,
                name,
                sport,
                description,
                program_json,
                notes_json,
            ) = row?;
            let Ok(program) = serde_json::from_str(&program_json) else {
                continue;
            };
            let degraded_notes: Vec<String> = serde_json::from_str(&notes_json).unwrap_or_default();
            let date = NaiveDate::parse_from_str(&scheduled_date, "%Y-%m-%d").ok();
            out.push(crate::providers::PlannedWorkout {
                provider_id,
                external_event_id,
                date,
                name,
                description,
                sport,
                program,
                raw_fit: None,
                degraded_notes,
            });
        }
        Ok(out)
    }

    pub fn find_default_gear_for_sport(
        &self,
        sport: &str,
        subsport: &str,
    ) -> Result<Option<String>> {
        let bucket = classify_gear_sport(sport, subsport);
        let id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM gear WHERE retired = 0 AND default_sport = ?1 LIMIT 1",
                params![bucket],
                |r| r.get(0),
            )
            .optional()?;
        Ok(id)
    }

    pub fn list_gear(&self) -> Result<Vec<GearItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.kind, g.brand, g.model, g.nickname,
                    g.initial_distance_m, g.max_distance_m, g.default_sport,
                    g.retired, g.retired_at, g.notes, g.created_at,
                    COALESCE(SUM(a.distance_m), 0.0),
                    COUNT(a.id)
             FROM gear g
             LEFT JOIN activities a ON a.gear_id = g.id
             GROUP BY g.id
             ORDER BY g.retired ASC,
                      LOWER(CASE WHEN TRIM(g.nickname) != '' THEN g.nickname ELSE g.brand || ' ' || g.model END) ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let initial_distance_m: f64 = r.get(5)?;
            let tracked_distance_m: f64 = r.get(12)?;
            Ok(GearItem {
                id: r.get(0)?,
                kind: r.get(1)?,
                brand: r.get(2)?,
                model: r.get(3)?,
                nickname: r.get(4)?,
                initial_distance_m,
                max_distance_m: r.get(6)?,
                default_sport: r.get(7)?,
                retired: r.get::<_, i64>(8)? != 0,
                retired_at: r.get(9)?,
                notes: r.get(10)?,
                created_at: r.get(11)?,
                tracked_distance_m,
                total_distance_m: initial_distance_m + tracked_distance_m,
                activity_count: r.get::<_, i64>(13)?.max(0) as u32,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn save_gear(&self, input: &GearInput) -> Result<GearItem> {
        let brand = input.brand.trim().to_string();
        let model = input.model.trim().to_string();
        let nickname = input.nickname.trim().to_string();
        if nickname.is_empty() && brand.is_empty() && model.is_empty() {
            return Err(crate::error::BlazeError::Command(
                "Enter a nickname or brand/model for the gear item.".into(),
            ));
        }
        let kind = match input.kind.trim().to_ascii_lowercase().as_str() {
            "bike" => "bike",
            "other" => "other",
            _ => "shoes",
        };
        let initial_distance_m = if input.initial_distance_m.is_finite() {
            input.initial_distance_m.max(0.0)
        } else {
            0.0
        };
        let max_distance_m = input.max_distance_m.filter(|v| v.is_finite() && *v > 0.0);
        let default_sport = if input.retired {
            None
        } else {
            input
                .default_sport
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| {
                    matches!(
                        s.as_str(),
                        "road_run" | "trail_run" | "cycling" | "hiking" | "other"
                    )
                })
        };
        let notes = input.notes.trim().to_string();
        let now = Utc::now().to_rfc3339();

        let tx = self.conn.unchecked_transaction()?;
        let target_id = if let Some(ref existing_id) = input.id {
            let trimmed = existing_id.trim();
            if trimmed.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                trimmed.to_string()
            }
        } else {
            uuid::Uuid::new_v4().to_string()
        };

        if let Some(ref ds) = default_sport {
            tx.execute(
                "UPDATE gear SET default_sport = NULL WHERE default_sport = ?1 AND id != ?2",
                params![ds, target_id],
            )?;
        }

        let existing: Option<(i64, Option<String>)> = tx
            .query_row(
                "SELECT retired, retired_at FROM gear WHERE id = ?1",
                params![target_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let retired_at: Option<String> = if input.retired {
            match existing.as_ref() {
                Some((1, Some(prev))) => Some(prev.clone()),
                _ => Some(now.clone()),
            }
        } else {
            None
        };

        if existing.is_some() {
            tx.execute(
                "UPDATE gear SET
                    kind = ?2, brand = ?3, model = ?4, nickname = ?5,
                    initial_distance_m = ?6, max_distance_m = ?7, default_sport = ?8,
                    retired = ?9, retired_at = ?10, notes = ?11
                 WHERE id = ?1",
                params![
                    target_id,
                    kind,
                    brand,
                    model,
                    nickname,
                    initial_distance_m,
                    max_distance_m,
                    default_sport,
                    if input.retired { 1 } else { 0 },
                    retired_at,
                    notes,
                ],
            )?;
        } else {
            tx.execute(
                "INSERT INTO gear (
                    id, kind, brand, model, nickname, initial_distance_m,
                    max_distance_m, default_sport, retired, retired_at, notes, created_at
                ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    target_id,
                    kind,
                    brand,
                    model,
                    nickname,
                    initial_distance_m,
                    max_distance_m,
                    default_sport,
                    if input.retired { 1 } else { 0 },
                    retired_at,
                    notes,
                    now,
                ],
            )?;
        }
        tx.commit()?;

        self.list_gear()?
            .into_iter()
            .find(|g| g.id == target_id)
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows.into())
    }

    pub fn set_gear_retired(&self, id: &str, retired: bool) -> Result<GearItem> {
        let now = Utc::now().to_rfc3339();
        let affected = if retired {
            self.conn.execute(
                "UPDATE gear SET retired = 1, default_sport = NULL,
                    retired_at = COALESCE(retired_at, ?2)
                 WHERE id = ?1",
                params![id, now],
            )?
        } else {
            self.conn.execute(
                "UPDATE gear SET retired = 0, retired_at = NULL WHERE id = ?1",
                params![id],
            )?
        };
        if affected == 0 {
            return Err(crate::error::BlazeError::NotFound(format!(
                "Gear item '{id}' not found"
            )));
        }
        self.list_gear()?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows.into())
    }

    pub fn delete_gear(&self, id: &str) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE activities SET gear_id = NULL WHERE gear_id = ?1",
            params![id],
        )?;
        let deleted = tx.execute("DELETE FROM gear WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn set_activity_gear(&self, activity_id: &str, gear_id: Option<&str>) -> Result<bool> {
        let normalized = gear_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(gid) = normalized {
            let exists: Option<String> = self
                .conn
                .query_row("SELECT id FROM gear WHERE id = ?1", params![gid], |r| {
                    r.get(0)
                })
                .optional()?;
            if exists.is_none() {
                return Err(crate::error::BlazeError::NotFound(format!(
                    "Gear item '{gid}' not found"
                )));
            }
        }
        let updated = self.conn.execute(
            "UPDATE activities SET gear_id = ?2 WHERE id = ?1",
            params![activity_id, normalized],
        )?;
        Ok(updated > 0)
    }

    fn invalidate_activity_zones_cache(&self, activity_id: &str) {
        let _ = self.conn.execute(
            "DELETE FROM activity_zones_cache WHERE activity_id = ?1",
            params![activity_id],
        );
    }

    pub fn aggregate_zones(
        &self,
        days_back: u32,
        today: NaiveDate,
    ) -> Result<crate::archive::zones::AggregateZoneDistribution> {
        let settings = self.get_settings()?;
        let zones = settings.zones.normalized();
        let sig = zones.signature();
        let cutoff = (today - Duration::days(days_back.max(1) as i64))
            .format("%Y-%m-%d")
            .to_string();

        let activities = self.list_activities()?;
        let mut out = crate::archive::zones::AggregateZoneDistribution {
            days_back,
            ..Default::default()
        };

        for act in activities {
            if act.raw_format == "remote" {
                continue;
            }
            let Some(ref started_at) = act.started_at else {
                continue;
            };
            if started_at.len() < 10 || started_at[..10] < cutoff[..] {
                continue;
            }

            let cached: Option<([u64; 5], [u64; 5])> = self
                .conn
                .query_row(
                    "SELECT hr_z1_s, hr_z2_s, hr_z3_s, hr_z4_s, hr_z5_s,
                            pace_z1_s, pace_z2_s, pace_z3_s, pace_z4_s, pace_z5_s
                     FROM activity_zones_cache
                     WHERE activity_id = ?1 AND zones_sig = ?2",
                    params![act.id, sig],
                    |r| {
                        Ok((
                            [
                                r.get::<_, i64>(0)?.max(0) as u64,
                                r.get::<_, i64>(1)?.max(0) as u64,
                                r.get::<_, i64>(2)?.max(0) as u64,
                                r.get::<_, i64>(3)?.max(0) as u64,
                                r.get::<_, i64>(4)?.max(0) as u64,
                            ],
                            [
                                r.get::<_, i64>(5)?.max(0) as u64,
                                r.get::<_, i64>(6)?.max(0) as u64,
                                r.get::<_, i64>(7)?.max(0) as u64,
                                r.get::<_, i64>(8)?.max(0) as u64,
                                r.get::<_, i64>(9)?.max(0) as u64,
                            ],
                        ))
                    },
                )
                .optional()?;

            let (hr, pace) = if let Some(pair) = cached {
                pair
            } else {
                let Ok(detail) = self.load_activity_detail(&act.id) else {
                    continue;
                };
                let computed = crate::archive::zones::compute_activity_zones(
                    &detail.trackpoints,
                    &act.sport,
                    &zones,
                );
                let _ = self.conn.execute(
                    "INSERT OR REPLACE INTO activity_zones_cache (
                        activity_id, zones_sig,
                        hr_z1_s, hr_z2_s, hr_z3_s, hr_z4_s, hr_z5_s,
                        pace_z1_s, pace_z2_s, pace_z3_s, pace_z4_s, pace_z5_s
                    ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                    params![
                        act.id,
                        sig,
                        computed.hr_seconds[0] as i64,
                        computed.hr_seconds[1] as i64,
                        computed.hr_seconds[2] as i64,
                        computed.hr_seconds[3] as i64,
                        computed.hr_seconds[4] as i64,
                        computed.pace_seconds[0] as i64,
                        computed.pace_seconds[1] as i64,
                        computed.pace_seconds[2] as i64,
                        computed.pace_seconds[3] as i64,
                        computed.pace_seconds[4] as i64,
                    ],
                );
                (computed.hr_seconds, computed.pace_seconds)
            };

            let hr_sum: u64 = hr.iter().sum();
            let pace_sum: u64 = pace.iter().sum();
            if hr_sum > 0 {
                out.hr_activity_count += 1;
                for i in 0..5 {
                    out.hr_seconds[i] += hr[i];
                }
            }
            if pace_sum > 0 {
                out.pace_activity_count += 1;
                for i in 0..5 {
                    out.pace_seconds[i] += pace[i];
                }
            }
        }

        Ok(out)
    }

    fn invalidate_activity_pr_cache(&self, activity_id: &str) {
        let _ = self.conn.execute(
            "DELETE FROM activity_pr_cache WHERE activity_id = ?1",
            params![activity_id],
        );
    }

    pub fn set_activity_exclude_from_pr(&self, activity_id: &str, excluded: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE activities SET exclude_from_pr = ?2 WHERE id = ?1",
            params![activity_id, if excluded { 1 } else { 0 }],
        )?;
        Ok(())
    }

    /// Scan all archived running activities (using SQLite `activity_pr_cache`) to compute
    /// All-Time and Current Year Personal Records, Longest Run, Biggest Climb, and activity badges.
    pub fn personal_records(
        &self,
        current_year: i32,
    ) -> Result<crate::archive::records::PersonalRecordsSummary> {
        use crate::archive::records::{
            compute_activity_best_efforts, effort_label_and_distance, PersonalRecordBoard,
            PersonalRecordEntry, PersonalRecordsSummary, PrBadge, BEST_EFFORT_TARGETS,
        };
        use std::collections::{BTreeMap, HashSet};

        let year_prefix = format!("{current_year}-");
        let activities = self.list_activities()?;

        let mut all_efforts: BTreeMap<String, PersonalRecordEntry> = BTreeMap::new();
        let mut yr_efforts: BTreeMap<String, PersonalRecordEntry> = BTreeMap::new();
        let mut all_longest: Option<PersonalRecordEntry> = None;
        let mut yr_longest: Option<PersonalRecordEntry> = None;
        let mut all_climb: Option<PersonalRecordEntry> = None;
        let mut yr_climb: Option<PersonalRecordEntry> = None;
        let mut scanned_count: u32 = 0;

        let update_min_effort = |map: &mut BTreeMap<String, PersonalRecordEntry>,
                                 entry: PersonalRecordEntry| {
            let replace = map
                .get(&entry.kind)
                .is_none_or(|cur| entry.value < cur.value);
            if replace {
                map.insert(entry.kind.clone(), entry);
            }
        };

        for act in activities {
            if act.exclude_from_pr || !crate::providers::is_smashrun_supported_sport(&act.sport) {
                continue;
            }
            scanned_count += 1;
            let in_year = act
                .started_at
                .as_deref()
                .is_some_and(|s| s.starts_with(&year_prefix));

            let act_dur_s = if act.duration_ms > 0 {
                Some(act.duration_ms as f64 / 1000.0)
            } else {
                None
            };
            let plausible_longest = act.distance_m > 0.0
                && act_dur_s
                    .map(|d| d <= 0.0 || act.distance_m / d <= 7.5)
                    .unwrap_or(true);

            if plausible_longest {
                let entry = PersonalRecordEntry {
                    kind: "longest_run".to_string(),
                    label: "Longest Run".to_string(),
                    activity_id: act.id.clone(),
                    activity_name: act.name.clone(),
                    started_at: act.started_at.clone(),
                    value: act.distance_m,
                    distance_m: Some(act.distance_m),
                    duration_s: act_dur_s,
                    avg_speed_mps: act.avg_speed_mps,
                    start_tp_idx: None,
                    end_tp_idx: None,
                };
                if all_longest
                    .as_ref()
                    .is_none_or(|cur| entry.value > cur.value)
                {
                    all_longest = Some(entry.clone());
                }
                if in_year
                    && yr_longest
                        .as_ref()
                        .is_none_or(|cur| entry.value > cur.value)
                {
                    yr_longest = Some(entry);
                }
            }

            if let Some(ascent) = act.ascent_m.filter(|&a| a > 0.0 && a.is_finite()) {
                let dur_s = if act.duration_ms > 0 {
                    Some(act.duration_ms as f64 / 1000.0)
                } else {
                    None
                };
                let entry = PersonalRecordEntry {
                    kind: "biggest_climb".to_string(),
                    label: "Biggest Climb".to_string(),
                    activity_id: act.id.clone(),
                    activity_name: act.name.clone(),
                    started_at: act.started_at.clone(),
                    value: ascent,
                    distance_m: if act.distance_m > 0.0 {
                        Some(act.distance_m)
                    } else {
                        None
                    },
                    duration_s: dur_s,
                    avg_speed_mps: act.avg_speed_mps,
                    start_tp_idx: None,
                    end_tp_idx: None,
                };
                if all_climb.as_ref().is_none_or(|cur| entry.value > cur.value) {
                    all_climb = Some(entry.clone());
                }
                if in_year && yr_climb.as_ref().is_none_or(|cur| entry.value > cur.value) {
                    yr_climb = Some(entry);
                }
            }

            if act.raw_format == "remote" {
                continue;
            }

            let is_cached: Option<String> = self
                .conn
                .query_row(
                    "SELECT sha256 FROM activity_pr_cache
                     WHERE activity_id = ?1 AND kind = '__scanned__'",
                    params![act.id],
                    |r| r.get(0),
                )
                .optional()?;

            let cached_rows: Vec<(String, f64, usize, usize)> =
                if is_cached.as_deref() == Some(act.sha256.as_str()) {
                    let mut stmt = self.conn.prepare(
                        "SELECT kind, duration_s, start_tp_idx, end_tp_idx
                         FROM activity_pr_cache
                         WHERE activity_id = ?1 AND kind != '__scanned__'",
                    )?;
                    let rows = stmt
                        .query_map(params![act.id], |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, f64>(1)?,
                                r.get::<_, i64>(2)?.max(0) as usize,
                                r.get::<_, i64>(3)?.max(0) as usize,
                            ))
                        })?
                        .collect::<std::result::Result<Vec<_>, _>>()?;
                    rows
                } else {
                    let Ok(detail) = self.load_activity_detail(&act.id) else {
                        continue;
                    };
                    let computed =
                        compute_activity_best_efforts(&detail.trackpoints, &act.sport, act_dur_s);
                    self.invalidate_activity_pr_cache(&act.id);
                    let _ = self.conn.execute(
                        "INSERT OR REPLACE INTO activity_pr_cache
                         (activity_id, sha256, kind, duration_s, start_tp_idx, end_tp_idx)
                         VALUES (?1, ?2, '__scanned__', 0.0, 0, 0)",
                        params![act.id, act.sha256],
                    );
                    let mut out_rows = Vec::with_capacity(computed.len());
                    for c in computed {
                        let _ = self.conn.execute(
                            "INSERT OR REPLACE INTO activity_pr_cache
                             (activity_id, sha256, kind, duration_s, start_tp_idx, end_tp_idx)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![
                                act.id,
                                act.sha256,
                                c.kind,
                                c.duration_s,
                                c.start_tp_idx as i64,
                                c.end_tp_idx as i64,
                            ],
                        );
                        out_rows.push((c.kind, c.duration_s, c.start_tp_idx, c.end_tp_idx));
                    }
                    out_rows
                };

            for (kind, duration_s, start_tp_idx, end_tp_idx) in cached_rows {
                let Some((label, dist_m)) = effort_label_and_distance(&kind) else {
                    continue;
                };
                if duration_s <= 0.0 || !duration_s.is_finite() {
                    continue;
                }
                let entry = PersonalRecordEntry {
                    kind: kind.clone(),
                    label: label.to_string(),
                    activity_id: act.id.clone(),
                    activity_name: act.name.clone(),
                    started_at: act.started_at.clone(),
                    value: duration_s,
                    distance_m: Some(dist_m),
                    duration_s: Some(duration_s),
                    avg_speed_mps: Some(dist_m / duration_s),
                    start_tp_idx: Some(start_tp_idx),
                    end_tp_idx: Some(end_tp_idx),
                };
                update_min_effort(&mut all_efforts, entry.clone());
                if in_year {
                    update_min_effort(&mut yr_efforts, entry);
                }
            }
        }

        let ordered =
            |map: &mut BTreeMap<String, PersonalRecordEntry>| -> Vec<PersonalRecordEntry> {
                BEST_EFFORT_TARGETS
                    .iter()
                    .filter_map(|(k, _, _, _)| map.remove(*k))
                    .collect()
            };

        let all_time = PersonalRecordBoard {
            efforts: ordered(&mut all_efforts),
            longest_run: all_longest,
            biggest_climb: all_climb,
        };
        let current_year_board = PersonalRecordBoard {
            efforts: ordered(&mut yr_efforts),
            longest_run: yr_longest,
            biggest_climb: yr_climb,
        };

        let mut activity_badges: BTreeMap<String, Vec<PrBadge>> = BTreeMap::new();
        let mut seen_all_time: HashSet<(String, String)> = HashSet::new();

        let mut push_board_badges = |board: &PersonalRecordBoard, scope: &str| {
            let iter = board
                .efforts
                .iter()
                .chain(board.longest_run.iter())
                .chain(board.biggest_climb.iter());
            for e in iter {
                let key = (e.activity_id.clone(), e.kind.clone());
                if scope == "all_time" {
                    seen_all_time.insert(key);
                } else if seen_all_time.contains(&key) {
                    continue;
                }
                activity_badges
                    .entry(e.activity_id.clone())
                    .or_default()
                    .push(PrBadge {
                        kind: e.kind.clone(),
                        label: e.label.clone(),
                        scope: scope.to_string(),
                        start_tp_idx: e.start_tp_idx,
                        end_tp_idx: e.end_tp_idx,
                    });
            }
        };

        push_board_badges(&all_time, "all_time");
        push_board_badges(&current_year_board, "year");

        Ok(PersonalRecordsSummary {
            year: current_year,
            scanned_count,
            all_time,
            current_year: current_year_board,
            activity_badges,
        })
    }

    // --- Planned Routes (`.uroute` watch navigation) -------------------------

    fn unique_route_slug(&self, base_name: &str) -> Result<String> {
        let base = crate::routes::slugify_route_name(base_name);
        let mut candidate = base.clone();
        let mut suffix = 2u32;
        loop {
            let exists: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM routes WHERE slug = ?1",
                    params![candidate],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(candidate);
            }
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
    }

    pub fn save_route(
        &self,
        parsed: &crate::routes::ParsedRoute,
        cues: &[crate::routes::RouteCue],
        roads: &[crate::routes::OsmRoadSegment],
        osm_status: &str,
    ) -> Result<crate::routes::StoredRouteDetail> {
        let id = uuid::Uuid::new_v4().to_string();
        let slug = self.unique_route_slug(&parsed.name)?;
        let now = Utc::now().to_rfc3339();
        let track_json = serde_json::to_string(&parsed.points)?;
        let cues_json = serde_json::to_string(cues)?;
        let roads_json = serde_json::to_string(roads)?;

        self.conn.execute(
            "INSERT INTO routes (
                id, slug, name, source_format, distance_m, ascent_m, descent_m,
                cue_count, road_segment_count, has_course_points, osm_status,
                sync_to_watch, track_json, cues_json, roads_json, created_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,1,?12,?13,?14,?15)",
            params![
                id,
                slug,
                parsed.name,
                parsed.source_format,
                parsed.distance_m,
                parsed.ascent_m,
                parsed.descent_m,
                cues.len() as i64,
                roads.len() as i64,
                if parsed.has_course_points { 1 } else { 0 },
                osm_status,
                track_json,
                cues_json,
                roads_json,
                now,
            ],
        )?;

        Ok(crate::routes::StoredRouteDetail {
            summary: crate::routes::StoredRouteSummary {
                id,
                slug,
                name: parsed.name.clone(),
                source_format: parsed.source_format.clone(),
                distance_m: parsed.distance_m,
                ascent_m: parsed.ascent_m,
                descent_m: parsed.descent_m,
                cue_count: cues.len(),
                road_segment_count: roads.len(),
                has_course_points: parsed.has_course_points,
                osm_status: osm_status.to_string(),
                sync_to_watch: true,
                created_at: now,
            },
            points: parsed.points.clone(),
            cues: cues.to_vec(),
            roads: roads.to_vec(),
            climbs: crate::routes::detect_climbs(&parsed.points),
        })
    }

    pub fn list_routes(&self) -> Result<Vec<crate::routes::StoredRouteSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, slug, name, source_format, distance_m, ascent_m, descent_m,
                    cue_count, road_segment_count, has_course_points, osm_status,
                    sync_to_watch, created_at
             FROM routes
             ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(crate::routes::StoredRouteSummary {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    name: r.get(2)?,
                    source_format: r.get(3)?,
                    distance_m: r.get(4)?,
                    ascent_m: r.get(5)?,
                    descent_m: r.get(6)?,
                    cue_count: r.get::<_, i64>(7)? as usize,
                    road_segment_count: r.get::<_, i64>(8)? as usize,
                    has_course_points: r.get::<_, i64>(9)? != 0,
                    osm_status: r.get(10)?,
                    sync_to_watch: r.get::<_, i64>(11)? != 0,
                    created_at: r.get(12)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_route_detail(&self, id: &str) -> Result<crate::routes::StoredRouteDetail> {
        let (summary, track_json, cues_json, roads_json): (
            crate::routes::StoredRouteSummary,
            String,
            String,
            String,
        ) = self
            .conn
            .query_row(
                "SELECT id, slug, name, source_format, distance_m, ascent_m, descent_m,
                        cue_count, road_segment_count, has_course_points, osm_status,
                        sync_to_watch, created_at, track_json, cues_json, roads_json
                 FROM routes
                 WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        crate::routes::StoredRouteSummary {
                            id: r.get(0)?,
                            slug: r.get(1)?,
                            name: r.get(2)?,
                            source_format: r.get(3)?,
                            distance_m: r.get(4)?,
                            ascent_m: r.get(5)?,
                            descent_m: r.get(6)?,
                            cue_count: r.get::<_, i64>(7)? as usize,
                            road_segment_count: r.get::<_, i64>(8)? as usize,
                            has_course_points: r.get::<_, i64>(9)? != 0,
                            osm_status: r.get(10)?,
                            sync_to_watch: r.get::<_, i64>(11)? != 0,
                            created_at: r.get(12)?,
                        },
                        r.get(13)?,
                        r.get(14)?,
                        r.get(15)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| crate::error::BlazeError::NotFound(format!("Route '{id}' not found")))?;

        let points: Vec<crate::routes::RoutePoint> = serde_json::from_str(&track_json)?;
        let cues = serde_json::from_str(&cues_json)?;
        let roads = serde_json::from_str(&roads_json)?;
        let climbs = crate::routes::detect_climbs(&points);

        Ok(crate::routes::StoredRouteDetail {
            summary,
            points,
            cues,
            roads,
            climbs,
        })
    }

    /// Replace custom aid-station/checkpoint cues (`Water`/`Summit`/`Info` with `from_course_point = false`
    /// or user-added) while preserving turn cues, sorted monotonically by distance.
    pub fn add_route_checkpoint(
        &self,
        id: &str,
        cp: &crate::routes::RouteCheckpointInput,
    ) -> Result<crate::routes::StoredRouteDetail> {
        let detail = self.get_route_detail(id)?;
        if detail.points.is_empty() {
            return Err(crate::error::BlazeError::Command(
                "Route has no track points.".into(),
            ));
        }
        let target_dist = cp.dist_m.clamp(0.0, detail.summary.distance_m);
        let mut best_idx = 0usize;
        let mut best_diff = f64::MAX;
        for (i, pt) in detail.points.iter().enumerate() {
            let diff = (pt.cum_dist_m - target_dist).abs();
            if diff < best_diff {
                best_diff = diff;
                best_idx = i;
            }
        }
        let snap = &detail.points[best_idx];
        let label = crate::routes::sanitize_ascii(&cp.name, 47);
        if label.is_empty() {
            return Err(crate::error::BlazeError::Command(
                "Checkpoint name cannot be empty.".into(),
            ));
        }
        let mut cues = detail.cues;
        cues.push(crate::routes::RouteCue {
            dist_m: snap.cum_dist_m,
            lat: snap.lat,
            lon: snap.lon,
            track_idx: best_idx,
            turn_type: cp.turn_type,
            text: label,
            from_course_point: true,
        });
        cues.sort_by(|a, b| {
            a.dist_m
                .partial_cmp(&b.dist_m)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let cues_json = serde_json::to_string(&cues)?;
        self.conn.execute(
            "UPDATE routes SET cues_json = ?2, cue_count = ?3 WHERE id = ?1",
            params![id, cues_json, cues.len() as i64],
        )?;
        self.get_route_detail(id)
    }

    pub fn set_route_sync(&self, id: &str, sync_to_watch: bool) -> Result<()> {
        let affected = self.conn.execute(
            "UPDATE routes SET sync_to_watch = ?2 WHERE id = ?1",
            params![id, if sync_to_watch { 1 } else { 0 }],
        )?;
        if affected == 0 {
            return Err(crate::error::BlazeError::NotFound(format!(
                "Route '{id}' not found"
            )));
        }
        Ok(())
    }

    pub fn update_route_osm(
        &self,
        id: &str,
        roads: &[crate::routes::OsmRoadSegment],
        osm_status: &str,
        cues: &[crate::routes::RouteCue],
    ) -> Result<crate::routes::StoredRouteDetail> {
        let roads_json = serde_json::to_string(roads)?;
        let cues_json = serde_json::to_string(cues)?;
        let affected = self.conn.execute(
            "UPDATE routes
             SET roads_json = ?2, road_segment_count = ?3, osm_status = ?4,
                 cues_json = ?5, cue_count = ?6
             WHERE id = ?1",
            params![
                id,
                roads_json,
                roads.len() as i64,
                osm_status,
                cues_json,
                cues.len() as i64,
            ],
        )?;
        if affected == 0 {
            return Err(crate::error::BlazeError::NotFound(format!(
                "Route '{id}' not found"
            )));
        }
        self.get_route_detail(id)
    }

    pub fn delete_route(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM routes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_synced_routes_detail(&self) -> Result<Vec<crate::routes::StoredRouteDetail>> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM routes WHERE sync_to_watch = 1 ORDER BY created_at DESC",
            )?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(detail) = self.get_route_detail(&id) {
                out.push(detail);
            }
        }
        Ok(out)
    }

    // --- App Routine Builder Library (#48) -----------------------------------

    pub fn get_watch_app_manifest_and_dir(
        &self,
        app_id: &str,
    ) -> Result<(crate::apps::BlazeAppManifest, String)> {
        let row = self.get_watch_app(app_id)?.ok_or_else(|| {
            crate::error::BlazeError::NotFound(format!("Watch app '{app_id}' not found"))
        })?;
        let manifest: crate::apps::BlazeAppManifest = serde_json::from_str(&row.manifest_json)?;
        Ok((manifest, row.dir_name))
    }

    pub fn list_app_routines(&self, app_id: &str) -> Result<Vec<crate::apps::SavedAppRoutine>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, app_id, name, nodes_json, active_on_watch, sort_order, updated_at
             FROM app_routines
             WHERE app_id = ?1
             ORDER BY active_on_watch DESC, sort_order ASC, updated_at DESC",
        )?;
        let rows = stmt
            .query_map(params![app_id], |r| {
                let nodes_json: String = r.get(3)?;
                let nodes: Vec<crate::apps::RoutineNode> =
                    serde_json::from_str(&nodes_json).unwrap_or_default();
                Ok(crate::apps::SavedAppRoutine {
                    id: r.get(0)?,
                    app_id: r.get(1)?,
                    name: r.get(2)?,
                    nodes,
                    active_on_watch: r.get::<_, i64>(4)? != 0,
                    sort_order: r.get(5)?,
                    updated_at: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_app_routine(
        &self,
        routine: &crate::apps::SavedAppRoutine,
        max_active: usize,
    ) -> Result<crate::apps::SavedAppRoutine> {
        let name = routine.name.trim();
        if name.is_empty() {
            return Err(crate::error::BlazeError::InvalidPath(
                "Routine name must not be empty".into(),
            ));
        }
        let id = if routine.id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            routine.id.trim().to_string()
        };
        let nodes_json = serde_json::to_string(&routine.nodes)?;
        let now = Utc::now().to_rfc3339();

        if routine.active_on_watch {
            if max_active <= 1 {
                self.conn.execute(
                    "UPDATE app_routines SET active_on_watch = 0 WHERE app_id = ?1 AND id != ?2",
                    params![routine.app_id, id],
                )?;
            } else {
                let active_count: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM app_routines
                     WHERE app_id = ?1 AND active_on_watch = 1 AND id != ?2",
                    params![routine.app_id, id],
                    |r| r.get(0),
                )?;
                if active_count as usize >= max_active {
                    return Err(crate::error::BlazeError::InvalidPath(format!(
                        "Watch already has {max_active} active routine(s). Disable one before enabling another."
                    )));
                }
            }
        }

        self.conn.execute(
            "INSERT INTO app_routines (id, app_id, name, nodes_json, active_on_watch, sort_order, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               nodes_json = excluded.nodes_json,
               active_on_watch = excluded.active_on_watch,
               sort_order = excluded.sort_order,
               updated_at = excluded.updated_at",
            params![
                id,
                routine.app_id,
                name,
                nodes_json,
                if routine.active_on_watch { 1 } else { 0 },
                routine.sort_order,
                now,
            ],
        )?;

        self.upsert_learned_exercises_from_nodes(&routine.app_id, &routine.nodes, &now)?;

        Ok(crate::apps::SavedAppRoutine {
            id,
            app_id: routine.app_id.clone(),
            name: name.to_string(),
            nodes: routine.nodes.clone(),
            active_on_watch: routine.active_on_watch,
            sort_order: routine.sort_order,
            updated_at: now,
        })
    }

    fn upsert_learned_exercises_from_nodes(
        &self,
        app_id: &str,
        nodes: &[crate::apps::RoutineNode],
        now: &str,
    ) -> Result<()> {
        let save_step = |step: &crate::apps::RoutineStep| -> Result<()> {
            let trimmed = step.name.trim();
            if trimmed.is_empty() {
                return Ok(());
            }
            let ex_id = if step.id.trim().is_empty() {
                trimmed
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect::<String>()
            } else {
                step.id.trim().to_string()
            };
            self.conn.execute(
                "INSERT INTO app_learned_exercises (
                    app_id, exercise_id, name, default_duration_s, default_sets,
                    default_reps, default_rest_s, default_hr_zone, bilateral, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(app_id, exercise_id) DO UPDATE SET
                    name = excluded.name,
                    default_duration_s = COALESCE(excluded.default_duration_s, app_learned_exercises.default_duration_s),
                    default_sets = COALESCE(excluded.default_sets, app_learned_exercises.default_sets),
                    default_reps = COALESCE(excluded.default_reps, app_learned_exercises.default_reps),
                    default_rest_s = COALESCE(excluded.default_rest_s, app_learned_exercises.default_rest_s),
                    default_hr_zone = COALESCE(excluded.default_hr_zone, app_learned_exercises.default_hr_zone),
                    bilateral = excluded.bilateral,
                    updated_at = excluded.updated_at",
                params![
                    app_id,
                    ex_id,
                    trimmed,
                    step.duration_s.map(|v| v as i64),
                    step.sets.map(|v| v as i64),
                    step.reps.map(|v| v as i64),
                    step.rest_s.map(|v| v as i64),
                    step.hr_zone.map(|v| v as i64),
                    if step.bilateral { 1 } else { 0 },
                    now,
                ],
            )?;
            Ok(())
        };

        for node in nodes {
            match node {
                crate::apps::RoutineNode::Step { step } => save_step(step)?,
                crate::apps::RoutineNode::RepeatBlock { steps, .. } => {
                    for s in steps {
                        save_step(s)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn list_learned_exercises(
        &self,
        app_id: &str,
    ) -> Result<Vec<crate::apps::RoutineCatalogItem>> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM app_learned_exercises WHERE app_id = ?1",
            params![app_id],
            |r| r.get(0),
        )?;
        if count == 0 {
            // One-time backfill from already-saved routines for this app.
            if let Ok(existing) = self.list_app_routines(app_id) {
                let now = Utc::now().to_rfc3339();
                for r in &existing {
                    let _ = self.upsert_learned_exercises_from_nodes(app_id, &r.nodes, &now);
                }
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT exercise_id, name, default_duration_s, default_sets, default_reps, default_rest_s, default_hr_zone, bilateral, hidden
             FROM app_learned_exercises
             WHERE app_id = ?1
             ORDER BY name COLLATE NOCASE ASC",
        )?;
        let rows = stmt
            .query_map(params![app_id], |r| {
                Ok(crate::apps::RoutineCatalogItem {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    category: Some("Saved Exercises".to_string()),
                    default_duration_s: r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
                    default_sets: r.get::<_, Option<i64>>(3)?.map(|v| v as u32),
                    default_reps: r.get::<_, Option<i64>>(4)?.map(|v| v as u32),
                    default_rest_s: r.get::<_, Option<i64>>(5)?.map(|v| v as u32),
                    default_hr_zone: r.get::<_, Option<i64>>(6)?.map(|v| v as u8),
                    bilateral: r.get::<_, i64>(7)? != 0,
                    hidden: r.get::<_, i64>(8)? != 0,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_app_exercise(
        &self,
        app_id: &str,
        item: &crate::apps::RoutineCatalogItem,
    ) -> Result<()> {
        let trimmed = item.name.trim();
        if trimmed.is_empty() {
            return Err(crate::error::BlazeError::InvalidPath(
                "Exercise name cannot be empty.".into(),
            ));
        }
        let ex_id = if item.id.trim().is_empty() {
            trimmed
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>()
        } else {
            item.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO app_learned_exercises (
                app_id, exercise_id, name, default_duration_s, default_sets,
                default_reps, default_rest_s, default_hr_zone, bilateral, hidden, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)
             ON CONFLICT(app_id, exercise_id) DO UPDATE SET
                name = excluded.name,
                default_duration_s = excluded.default_duration_s,
                default_sets = excluded.default_sets,
                default_reps = excluded.default_reps,
                default_rest_s = excluded.default_rest_s,
                default_hr_zone = excluded.default_hr_zone,
                bilateral = excluded.bilateral,
                hidden = 0,
                updated_at = excluded.updated_at",
            params![
                app_id,
                ex_id,
                trimmed,
                item.default_duration_s.map(|v| v as i64),
                item.default_sets.map(|v| v as i64),
                item.default_reps.map(|v| v as i64),
                item.default_rest_s.map(|v| v as i64),
                item.default_hr_zone.map(|v| v as i64),
                if item.bilateral { 1 } else { 0 },
                now,
            ],
        )?;
        Ok(())
    }

    pub fn remove_app_exercise(
        &self,
        app_id: &str,
        exercise_id: &str,
        name: &str,
        is_builtin: bool,
    ) -> Result<()> {
        if is_builtin {
            let now = Utc::now().to_rfc3339();
            self.conn.execute(
                "INSERT INTO app_learned_exercises (
                    app_id, exercise_id, name, bilateral, hidden, updated_at
                 ) VALUES (?1, ?2, ?3, 0, 1, ?4)
                 ON CONFLICT(app_id, exercise_id) DO UPDATE SET
                    hidden = 1,
                    updated_at = excluded.updated_at",
                params![app_id, exercise_id.trim(), name.trim(), now],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM app_learned_exercises WHERE app_id = ?1 AND exercise_id = ?2",
                params![app_id, exercise_id.trim()],
            )?;
        }
        Ok(())
    }

    pub fn set_app_routine_active(
        &self,
        app_id: &str,
        routine_id: &str,
        active: bool,
        max_active: usize,
    ) -> Result<Vec<crate::apps::SavedAppRoutine>> {
        if active {
            if max_active <= 1 {
                self.conn.execute(
                    "UPDATE app_routines SET active_on_watch = 0 WHERE app_id = ?1 AND id != ?2",
                    params![app_id, routine_id],
                )?;
            } else {
                let active_count: i64 = self.conn.query_row(
                    "SELECT COUNT(*) FROM app_routines
                     WHERE app_id = ?1 AND active_on_watch = 1 AND id != ?2",
                    params![app_id, routine_id],
                    |r| r.get(0),
                )?;
                if active_count as usize >= max_active {
                    return Err(crate::error::BlazeError::InvalidPath(format!(
                        "Watch already has {max_active} active routine(s). Disable one first."
                    )));
                }
            }
        }
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE app_routines SET active_on_watch = ?3, updated_at = ?4
             WHERE app_id = ?1 AND id = ?2",
            params![app_id, routine_id, if active { 1 } else { 0 }, now],
        )?;
        self.list_app_routines(app_id)
    }

    pub fn delete_app_routine(&self, app_id: &str, routine_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM app_routines WHERE app_id = ?1 AND id = ?2",
            params![app_id, routine_id],
        )?;
        Ok(())
    }

    pub fn prune_past_scheduled_plan_items(&self, today_iso: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM scheduled_plan_items WHERE scheduled_date < ?1",
            params![today_iso],
        )?;
        Ok(deleted)
    }

    pub fn prune_past_queued_watch_workouts(&self, today_iso: &str) -> Result<usize> {
        let deleted = self.conn.execute(
            "DELETE FROM queued_watch_workouts WHERE scheduled_date IS NOT NULL AND scheduled_date < ?1",
            params![today_iso],
        )?;
        Ok(deleted)
    }

    pub fn list_scheduled_plan_items(&self) -> Result<Vec<ScheduledPlanItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, scheduled_date, kind, ref_id, app_id, title, subtitle, created_at
             FROM scheduled_plan_items
             ORDER BY scheduled_date ASC, created_at ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ScheduledPlanItem {
                    id: r.get(0)?,
                    scheduled_date: r.get(1)?,
                    kind: r.get(2)?,
                    ref_id: r.get(3)?,
                    app_id: r.get(4)?,
                    title: r.get(5)?,
                    subtitle: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn add_scheduled_plan_item(&self, item: &ScheduledPlanItem) -> Result<ScheduledPlanItem> {
        let date = item.scheduled_date.trim();
        if date.len() != 10 || chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
            return Err(crate::error::BlazeError::InvalidPath(
                "Scheduled date must be YYYY-MM-DD".into(),
            ));
        }
        let kind = item.kind.trim();
        if kind != "routine" && kind != "route" {
            return Err(crate::error::BlazeError::InvalidPath(format!(
                "Invalid plan item kind: '{kind}'"
            )));
        }
        let title = item.title.trim();
        if title.is_empty() {
            return Err(crate::error::BlazeError::InvalidPath(
                "Title must not be empty".into(),
            ));
        }
        let id = if item.id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            item.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO scheduled_plan_items (id, scheduled_date, kind, ref_id, app_id, title, subtitle, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                scheduled_date = excluded.scheduled_date,
                title = excluded.title,
                subtitle = excluded.subtitle",
            params![
                id,
                date,
                kind,
                item.ref_id.trim(),
                item.app_id.as_deref(),
                title,
                item.subtitle.trim(),
                now,
            ],
        )?;
        Ok(ScheduledPlanItem {
            id,
            scheduled_date: date.to_string(),
            kind: kind.to_string(),
            ref_id: item.ref_id.trim().to_string(),
            app_id: item.app_id.clone(),
            title: title.to_string(),
            subtitle: item.subtitle.trim().to_string(),
            created_at: now,
        })
    }

    pub fn delete_scheduled_plan_item(&self, id: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "DELETE FROM scheduled_plan_items WHERE id = ?1",
            params![id],
        )?;
        Ok(changed > 0)
    }

    pub fn rename_activity(&self, activity_id: &str, new_name: &str) -> Result<String> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err(crate::error::BlazeError::InvalidPath(
                "Activity name must not be empty".into(),
            ));
        }
        let limited: String = trimmed.chars().take(120).collect();
        self.conn.execute(
            "UPDATE activities SET name = ?1 WHERE id = ?2",
            params![limited, activity_id],
        )?;
        Ok(limited)
    }

    pub fn beautify_raw_activity_names(&self) -> Result<usize> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, sport, subsport, started_at
             FROM activities
             WHERE name = '' OR name LIKE 'activity_%' OR name NOT GLOB '*[^0-9]*'",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut updated = 0usize;
        for (id, name, sport, subsport, started_at) in rows {
            let pretty = friendly_activity_name(&name, &sport, &subsport, started_at.as_deref());
            if pretty != name {
                self.conn.execute(
                    "UPDATE activities SET name = ?1 WHERE id = ?2",
                    params![pretty, id],
                )?;
                updated += 1;
            }
        }
        Ok(updated)
    }
}

fn is_raw_activity_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() {
        return true;
    }
    if t.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if let Some(rest) = t.strip_prefix("activity_") {
        return rest
            .chars()
            .all(|c| c.is_ascii_digit() || c == 'T' || c == 't' || c == '-' || c == '_');
    }
    false
}

/// Produce a clean Strava/Garmin-style display name when an imported activity only has a raw
/// timestamp filename (`activity_20261222T180222`) or numeric ID (`3707104821`).
pub fn friendly_activity_name(
    raw_name: &str,
    sport: &str,
    subsport: &str,
    started_at: Option<&str>,
) -> String {
    if !is_raw_activity_name(raw_name) {
        return raw_name.trim().to_string();
    }

    let combined = format!("{sport} {subsport}").to_ascii_lowercase();
    let label = if combined.contains("trail") && combined.contains("run") {
        "Trail Run"
    } else if combined.contains("treadmill") {
        "Treadmill Run"
    } else if combined.contains("run") || combined.contains("track") || combined.contains("street")
    {
        "Run"
    } else if combined.contains("indoor") && (combined.contains("cycl") || combined.contains("bik"))
    {
        "Indoor Ride"
    } else if combined.contains("cycl") || combined.contains("bik") || combined.contains("ride") {
        "Ride"
    } else if combined.contains("stretch")
        || combined.contains("flexib")
        || combined.contains("yoga")
    {
        "Stretching"
    } else if combined.contains("strength")
        || combined.contains("weight")
        || combined.contains("training")
    {
        "Strength"
    } else if combined.contains("hik") {
        "Hike"
    } else if combined.contains("walk") {
        "Walk"
    } else {
        let s = sport.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("generic") {
            "Workout"
        } else {
            return format!("{}{}", s[..1].to_ascii_uppercase(), &s[1..]);
        }
    };

    let tod = started_at
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Local).hour())
        .map(|h| match h {
            5..=11 => "Morning",
            12..=16 => "Afternoon",
            17..=20 => "Evening",
            _ => "Night",
        });

    match tod {
        Some(prefix) => format!("{prefix} {label}"),
        None => label.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledPlanItem {
    pub id: String,
    pub scheduled_date: String,
    pub kind: String,
    pub ref_id: String,
    #[serde(default)]
    pub app_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub created_at: String,
}

impl ArchiveStore {
    pub fn get_plugin_config(&self, plugin_id: &str) -> Result<Option<(bool, serde_json::Value)>> {
        let row: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT enabled, config_json FROM plugin_configs WHERE plugin_id = ?1",
                params![plugin_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            Some((en, raw)) => {
                let cfg = serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({}));
                Ok(Some((en != 0, cfg)))
            }
            None => Ok(None),
        }
    }

    pub fn set_plugin_config(
        &self,
        plugin_id: &str,
        enabled: bool,
        config: &serde_json::Value,
    ) -> Result<()> {
        let raw = serde_json::to_string(config)?;
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO plugin_configs (plugin_id, enabled, config_json, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(plugin_id) DO UPDATE SET
                enabled = excluded.enabled,
                config_json = excluded.config_json,
                updated_at = excluded.updated_at",
            params![plugin_id, if enabled { 1 } else { 0 }, raw, now],
        )?;
        Ok(())
    }

    /// Return the first valid GPS `(lat, lon)` from the most recent GPS activity.
    pub fn latest_gps_origin(&self) -> Result<Option<(f64, f64)>> {
        let id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM activities
                 WHERE has_gps = 1
                 ORDER BY started_at DESC
                 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let Some(act_id) = id else {
            return Ok(None);
        };
        let detail = self.load_activity_detail(&act_id)?;
        for tp in &detail.trackpoints {
            if let (Some(lat), Some(lon)) = (tp.lat, tp.lon) {
                if lat.is_finite()
                    && lon.is_finite()
                    && lat.abs() <= 90.0
                    && lon.abs() <= 180.0
                    && (lat.abs() >= 0.01 || lon.abs() >= 0.01)
                {
                    return Ok(Some((lat, lon)));
                }
            }
        }
        Ok(None)
    }

    /// Upsert daily wellness rows using COALESCE so partial imports never wipe existing metrics.
    /// Returns `(days_inserted, days_updated)`.
    pub fn upsert_wellness_days(&self, days: &[WellnessDay]) -> Result<(usize, usize)> {
        let mut inserted = 0usize;
        let mut updated = 0usize;
        let now = Utc::now().to_rfc3339();
        for d in days {
            if d.day_iso.trim().is_empty() {
                continue;
            }
            let existing: Option<WellnessDay> = self
                .conn
                .query_row(
                    "SELECT day_iso, weight_kg, body_fat_pct, resting_hr, hrv_rmssd, sleep_secs,
                            steps, spo2_pct, respiratory_rate, kcal_consumed, protein_g, carbs_g,
                            fat_g, hydration_ml, source, pushed_intervals_at, updated_at
                     FROM wellness_daily WHERE day_iso = ?1",
                    params![d.day_iso],
                    row_to_wellness_day,
                )
                .optional()?;

            if let Some(prev) = existing {
                let weight_kg = d.weight_kg.or(prev.weight_kg);
                let body_fat_pct = d.body_fat_pct.or(prev.body_fat_pct);
                let resting_hr = d.resting_hr.or(prev.resting_hr);
                let hrv_rmssd = d.hrv_rmssd.or(prev.hrv_rmssd);
                let sleep_secs = d.sleep_secs.or(prev.sleep_secs);
                let steps = match (d.steps, prev.steps) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                let spo2_pct = d.spo2_pct.or(prev.spo2_pct);
                let respiratory_rate = d.respiratory_rate.or(prev.respiratory_rate);
                let kcal_consumed = d.kcal_consumed.or(prev.kcal_consumed);
                let protein_g = d.protein_g.or(prev.protein_g);
                let carbs_g = d.carbs_g.or(prev.carbs_g);
                let fat_g = d.fat_g.or(prev.fat_g);
                let hydration_ml = d.hydration_ml.or(prev.hydration_ml);

                let changed = !opt_f64_eq(weight_kg, prev.weight_kg)
                    || !opt_f64_eq(body_fat_pct, prev.body_fat_pct)
                    || !opt_f64_eq(resting_hr, prev.resting_hr)
                    || !opt_f64_eq(hrv_rmssd, prev.hrv_rmssd)
                    || sleep_secs != prev.sleep_secs
                    || steps != prev.steps
                    || !opt_f64_eq(spo2_pct, prev.spo2_pct)
                    || !opt_f64_eq(respiratory_rate, prev.respiratory_rate)
                    || !opt_f64_eq(kcal_consumed, prev.kcal_consumed)
                    || !opt_f64_eq(protein_g, prev.protein_g)
                    || !opt_f64_eq(carbs_g, prev.carbs_g)
                    || !opt_f64_eq(fat_g, prev.fat_g)
                    || !opt_f64_eq(hydration_ml, prev.hydration_ml);

                let source = merge_sources(&prev.source, &d.source);
                let pushed_at = if changed {
                    None
                } else {
                    prev.pushed_intervals_at
                };

                if changed || source != prev.source {
                    self.conn.execute(
                        "UPDATE wellness_daily SET
                            weight_kg = ?2, body_fat_pct = ?3, resting_hr = ?4, hrv_rmssd = ?5,
                            sleep_secs = ?6, steps = ?7, spo2_pct = ?8, respiratory_rate = ?9,
                            kcal_consumed = ?10, protein_g = ?11, carbs_g = ?12, fat_g = ?13,
                            hydration_ml = ?14, source = ?15, pushed_intervals_at = ?16,
                            updated_at = ?17
                         WHERE day_iso = ?1",
                        params![
                            d.day_iso,
                            weight_kg,
                            body_fat_pct,
                            resting_hr,
                            hrv_rmssd,
                            sleep_secs,
                            steps,
                            spo2_pct,
                            respiratory_rate,
                            kcal_consumed,
                            protein_g,
                            carbs_g,
                            fat_g,
                            hydration_ml,
                            source,
                            pushed_at,
                            now,
                        ],
                    )?;
                    updated += 1;
                }
            } else {
                self.conn.execute(
                    "INSERT INTO wellness_daily (
                        day_iso, weight_kg, body_fat_pct, resting_hr, hrv_rmssd, sleep_secs,
                        steps, spo2_pct, respiratory_rate, kcal_consumed, protein_g, carbs_g,
                        fat_g, hydration_ml, source, pushed_intervals_at, updated_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, NULL, ?16
                    )",
                    params![
                        d.day_iso,
                        d.weight_kg,
                        d.body_fat_pct,
                        d.resting_hr,
                        d.hrv_rmssd,
                        d.sleep_secs,
                        d.steps,
                        d.spo2_pct,
                        d.respiratory_rate,
                        d.kcal_consumed,
                        d.protein_g,
                        d.carbs_g,
                        d.fat_g,
                        d.hydration_ml,
                        d.source,
                        now,
                    ],
                )?;
                inserted += 1;
            }
        }
        Ok((inserted, updated))
    }

    /// List daily wellness records ordered newest-first.
    pub fn list_wellness_days(&self, limit: usize) -> Result<Vec<WellnessDay>> {
        let cap = limit.clamp(1, 5000) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT day_iso, weight_kg, body_fat_pct, resting_hr, hrv_rmssd, sleep_secs,
                    steps, spo2_pct, respiratory_rate, kcal_consumed, protein_g, carbs_g,
                    fat_g, hydration_ml, source, pushed_intervals_at, updated_at
             FROM wellness_daily
             ORDER BY day_iso DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![cap], row_to_wellness_day)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Backfill `wellness_daily` from UNA Watch (Mend) `daily` app records.
    /// Existing metrics from external sources (such as Withings sleep or Garmin/RingConn RHR)
    /// are preserved; Mend only fills missing values or updates rows it previously supplied.
    pub fn sync_mend_daily_to_wellness(&self) -> Result<(usize, usize)> {
        const MEND_APP_ID: &str = "5A4C5C6C8EE30E54";
        const MEND_SOURCE: &str = "UNA Watch (Mend)";

        let mut stmt = self.conn.prepare(
            "SELECT day_iso, payload_json
             FROM app_records
             WHERE app_id = ?1 AND stream_id = 'daily' AND day_iso IS NOT NULL AND trim(day_iso) != ''",
        )?;
        let rows: Vec<(String, String)> = stmt
            .query_map(params![MEND_APP_ID], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut days: Vec<WellnessDay> = Vec::new();
        for (day_iso, payload_json) in rows {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&payload_json) else {
                continue;
            };
            let mend_rhr = v
                .get("sleep_hr")
                .and_then(|x| x.as_f64())
                .filter(|&hr| (25.0..=150.0).contains(&hr))
                .or_else(|| {
                    v.get("base_hr")
                        .and_then(|x| x.as_f64())
                        .filter(|&hr| (25.0..=150.0).contains(&hr))
                });
            let mend_sleep_secs = v
                .get("sleep_min")
                .and_then(|x| x.as_i64())
                .filter(|&m| (10..=1440).contains(&m))
                .map(|m| m * 60);
            let mend_hrv = v
                .get("rmssd")
                .and_then(|x| x.as_f64())
                .filter(|&r| r > 0.0 && r < 300.0);
            let mend_steps = v.get("steps").and_then(|x| x.as_i64()).filter(|&s| s > 0);

            if mend_rhr.is_none()
                && mend_sleep_secs.is_none()
                && mend_hrv.is_none()
                && mend_steps.is_none()
            {
                continue;
            }

            let existing: Option<WellnessDay> = self
                .conn
                .query_row(
                    "SELECT day_iso, weight_kg, body_fat_pct, resting_hr, hrv_rmssd, sleep_secs,
                            steps, spo2_pct, respiratory_rate, kcal_consumed, protein_g, carbs_g,
                            fat_g, hydration_ml, source, pushed_intervals_at, updated_at
                     FROM wellness_daily WHERE day_iso = ?1",
                    params![day_iso],
                    row_to_wellness_day,
                )
                .optional()?;

            let can_override_existing = existing
                .as_ref()
                .map(|prev| prev.source.contains("UNA Watch"))
                .unwrap_or(true);

            let resting_hr = match (&existing, can_override_existing) {
                (Some(prev), false) if prev.resting_hr.is_some() => None,
                _ => mend_rhr,
            };
            let sleep_secs = match (&existing, can_override_existing) {
                (Some(prev), false) if prev.sleep_secs.is_some() => None,
                _ => mend_sleep_secs,
            };
            let hrv_rmssd = match (&existing, can_override_existing) {
                (Some(prev), false) if prev.hrv_rmssd.is_some() => None,
                _ => mend_hrv,
            };

            if resting_hr.is_none()
                && sleep_secs.is_none()
                && hrv_rmssd.is_none()
                && mend_steps.is_none()
            {
                continue;
            }

            days.push(WellnessDay {
                day_iso,
                resting_hr,
                hrv_rmssd,
                sleep_secs,
                steps: mend_steps,
                source: MEND_SOURCE.into(),
                ..Default::default()
            });
        }

        if days.is_empty() {
            return Ok((0, 0));
        }
        self.upsert_wellness_days(&days)
    }

    pub fn mark_wellness_pushed_intervals(&self, day_iso: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "UPDATE wellness_daily SET pushed_intervals_at = ?2 WHERE day_iso = ?1",
            params![day_iso, now],
        )?;
        Ok(())
    }

    pub fn list_archived_watch_file_sizes(&self) -> Result<std::collections::HashMap<String, u64>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_path, sha256 FROM activities
             WHERE source_path LIKE '/%' AND raw_format = 'fit'",
        )?;
        let rows = stmt.query_map([], |r| {
            let path: String = r.get(0)?;
            let sha256: String = r.get(1)?;
            Ok((path, sha256))
        })?;
        let mut out = std::collections::HashMap::new();
        for row in rows.flatten() {
            if let Ok(meta) = fs::metadata(self.vault_path(&row.1, "fit")) {
                out.insert(row.0, meta.len());
            }
        }
        Ok(out)
    }

    pub fn get_watch_file_digest(&self, watch_path: &str) -> Result<Option<(u64, u32)>> {
        let row = self
            .conn
            .query_row(
                "SELECT file_size, crc32 FROM watch_file_digests WHERE watch_path = ?1",
                params![watch_path],
                |r| {
                    let size: i64 = r.get(0)?;
                    let crc: i64 = r.get(1)?;
                    Ok((size.max(0) as u64, crc as u32))
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn set_watch_file_digest(&self, watch_path: &str, size: u64, crc32: u32) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO watch_file_digests (watch_path, file_size, crc32, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(watch_path) DO UPDATE SET
                file_size = excluded.file_size,
                crc32 = excluded.crc32,
                updated_at = excluded.updated_at",
            params![watch_path, size as i64, crc32 as i64, now],
        )?;
        Ok(())
    }

    pub fn latest_wellness_weight_kg(&self) -> Result<Option<(String, f64)>> {
        let row = self
            .conn
            .query_row(
                "SELECT day_iso, weight_kg FROM wellness_daily
                 WHERE weight_kg IS NOT NULL AND weight_kg > 20.0
                 ORDER BY day_iso DESC
                 LIMIT 1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn get_run_profiles(&self) -> Result<Option<crate::apps::RunProfilesConfig>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'run_profiles_json'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(serde_json::from_str(&s).ok()),
            None => Ok(None),
        }
    }

    pub fn save_run_profiles(&self, cfg: &crate::apps::RunProfilesConfig) -> Result<()> {
        let norm = crate::apps::validate_and_normalize_profiles(cfg)?;
        let json = serde_json::to_string(&norm)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('run_profiles_json', ?1)",
            params![json],
        )?;
        Ok(())
    }

    pub fn get_watch_face_config(&self) -> Result<Option<crate::apps::WatchFaceConfig>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'watch_face_json'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(serde_json::from_str(&s).ok()),
            None => Ok(None),
        }
    }

    pub fn save_watch_face_config(&self, cfg: &crate::apps::WatchFaceConfig) -> Result<()> {
        let norm = crate::apps::normalize_watch_face_config(cfg);
        let json = serde_json::to_string(&norm)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('watch_face_json', ?1)",
            params![json],
        )?;
        Ok(())
    }

    pub fn set_watch_sync_checkpoint(
        &self,
        kind: &str,
        target_id: &str,
        content_hash: &str,
        label: &str,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO watch_sync_checkpoints (kind, target_id, content_hash, label, synced_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(kind, target_id) DO UPDATE SET
                content_hash = excluded.content_hash,
                label = excluded.label,
                synced_at = excluded.synced_at",
            params![kind, target_id, content_hash, label, now],
        )?;
        Ok(())
    }

    pub fn delete_watch_sync_checkpoint(&self, kind: &str, target_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM watch_sync_checkpoints WHERE kind = ?1 AND target_id = ?2",
            params![kind, target_id],
        )?;
        Ok(())
    }

    pub fn list_watch_sync_checkpoints(&self, kind: &str) -> Result<Vec<(String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT target_id, content_hash, label FROM watch_sync_checkpoints WHERE kind = ?1",
        )?;
        let rows = stmt
            .query_map(params![kind], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn route_content_hash(
        slug: &str,
        name: &str,
        track_json: &str,
        cues_json: &str,
        roads_json: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(slug.as_bytes());
        hasher.update(b"\0");
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update(track_json.as_bytes());
        hasher.update(b"\0");
        hasher.update(cues_json.as_bytes());
        hasher.update(b"\0");
        hasher.update(roads_json.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    /// Record exact checkpoints for synced routes and remove stale route checkpoints.
    pub fn record_synced_routes_checkpoints(&self, synced_ids: &[String]) -> Result<()> {
        let active_set: std::collections::HashSet<&str> =
            synced_ids.iter().map(|s| s.as_str()).collect();
        for id in synced_ids {
            let row: Option<(String, String, String, String, String)> = self
                .conn
                .query_row(
                    "SELECT slug, name, track_json, cues_json, roads_json FROM routes WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()?;
            if let Some((slug, name, track_json, cues_json, roads_json)) = row {
                let hash =
                    Self::route_content_hash(&slug, &name, &track_json, &cues_json, &roads_json);
                self.set_watch_sync_checkpoint("route", id, &hash, &name)?;
            }
        }
        let existing = self.list_watch_sync_checkpoints("route")?;
        for (target_id, _, _) in existing {
            if !active_set.contains(target_id.as_str()) {
                self.delete_watch_sync_checkpoint("route", &target_id)?;
            }
        }
        Ok(())
    }

    pub fn enqueue_watch_workout(
        &self,
        name: &str,
        file_name: &str,
        scheduled_date: Option<&str>,
        fit_bytes: &[u8],
    ) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO queued_watch_workouts (id, name, file_name, scheduled_date, fit_bytes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, name, file_name, scheduled_date, fit_bytes, now],
        )?;
        Ok(id)
    }

    pub fn list_queued_watch_workouts(&self) -> Result<Vec<QueuedWatchWorkout>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, file_name, scheduled_date, fit_bytes, created_at
             FROM queued_watch_workouts
             ORDER BY created_at ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(QueuedWatchWorkout {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    file_name: r.get(2)?,
                    scheduled_date: r.get(3)?,
                    fit_bytes: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_queued_watch_workout(&self, id: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "DELETE FROM queued_watch_workouts WHERE id = ?1",
            params![id],
        )?;
        Ok(changed > 0)
    }

    pub fn list_all_synced_workout_keys(
        &self,
    ) -> Result<std::collections::HashSet<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT provider_id, external_event_id FROM synced_workouts")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<std::result::Result<std::collections::HashSet<_>, _>>()?;
        Ok(rows)
    }

    /// Compute all pending routes, app routines, queued custom workouts, and unsynced planned workouts
    /// waiting to be pushed to or removed from the watch.
    pub fn compute_pending_watch_sync(&self, today: NaiveDate) -> Result<PendingSyncSummary> {
        self.compute_pending_watch_sync_for_providers(today, None)
    }

    /// Same as `compute_pending_watch_sync`, but when `active_providers` is `Some`,
    /// only counts cached planned workouts from providers currently connected and enabled.
    pub fn compute_pending_watch_sync_for_providers(
        &self,
        today: NaiveDate,
        active_providers: Option<&std::collections::HashSet<&str>>,
    ) -> Result<PendingSyncSummary> {
        let mut items: Vec<PendingSyncItem> = Vec::new();
        let mut routes_count = 0usize;
        let mut routines_count = 0usize;
        let mut workouts_count = 0usize;

        // 1. Routes
        let route_ckpts: std::collections::HashMap<String, (String, String)> = self
            .list_watch_sync_checkpoints("route")?
            .into_iter()
            .map(|(id, hash, label)| (id, (hash, label)))
            .collect();
        let mut active_route_ids = std::collections::HashSet::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT id, slug, name, distance_m, sync_to_watch, track_json, cues_json, roads_json
                 FROM routes ORDER BY created_at DESC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, f64>(3)?,
                        r.get::<_, i64>(4)? != 0,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;

            for (id, slug, name, distance_m, sync_to_watch, track_json, cues_json, roads_json) in
                rows
            {
                if !sync_to_watch {
                    continue;
                }
                active_route_ids.insert(id.clone());
                let cur_hash =
                    Self::route_content_hash(&slug, &name, &track_json, &cues_json, &roads_json);
                let action = match route_ckpts.get(&id) {
                    None => Some("add"),
                    Some((prev_hash, _)) if prev_hash != &cur_hash => Some("update"),
                    Some(_) => None,
                };
                if let Some(act) = action {
                    let km = distance_m / 1000.0;
                    items.push(PendingSyncItem {
                        id: format!("route:{id}"),
                        kind: "route".into(),
                        action: act.into(),
                        title: name,
                        subtitle: format!("{km:.1} km · Route"),
                        app_id: None,
                        scheduled_date: None,
                        removable: false,
                    });
                    routes_count += 1;
                }
            }
        }
        for (ckpt_id, (_hash, label)) in route_ckpts {
            if !active_route_ids.contains(&ckpt_id) {
                let title = if label.trim().is_empty() {
                    "Route".into()
                } else {
                    label
                };
                items.push(PendingSyncItem {
                    id: format!("route:{ckpt_id}"),
                    kind: "route".into(),
                    action: "remove".into(),
                    title,
                    subtitle: "Remove from watch".into(),
                    app_id: None,
                    scheduled_date: None,
                    removable: false,
                });
                routes_count += 1;
            }
        }

        // 2. App Routines
        let routine_ckpts: std::collections::HashMap<String, String> = self
            .list_watch_sync_checkpoints("routine_app")?
            .into_iter()
            .map(|(id, hash, _)| (id, hash))
            .collect();
        if let Ok(apps) = self.list_watch_apps() {
            for app in apps {
                let Ok((manifest, _)) = self.get_watch_app_manifest_and_dir(&app.app_id) else {
                    continue;
                };
                let Some(spec) = manifest.routine_builder else {
                    continue;
                };
                let active: Vec<crate::apps::SavedAppRoutine> = self
                    .list_app_routines(&app.app_id)?
                    .into_iter()
                    .filter(|r| r.active_on_watch)
                    .take(spec.max_routines)
                    .collect();
                let prev_hash = routine_ckpts.get(&app.app_id);
                if active.is_empty() {
                    if let Some(prev) = prev_hash {
                        if prev != "EMPTY" {
                            items.push(PendingSyncItem {
                                id: format!("routine:{}", app.app_id),
                                kind: "routine".into(),
                                action: "remove".into(),
                                title: format!("{}: Clear watch routines", app.name),
                                subtitle: "Remove from watch".into(),
                                app_id: Some(app.app_id),
                                scheduled_date: None,
                                removable: false,
                            });
                            routines_count += 1;
                        }
                    }
                    continue;
                }
                let Ok(bytes) = crate::apps::serialize_routines_for_watch(&spec, &active) else {
                    continue;
                };
                let cur_hash = format!("{:x}", Sha256::digest(&bytes));
                let action = match prev_hash {
                    None => Some("add"),
                    Some(prev) if prev == "EMPTY" => Some("add"),
                    Some(prev) if prev != &cur_hash => Some("update"),
                    Some(_) => None,
                };
                if let Some(act) = action {
                    let title = if active.len() == 1 {
                        format!("{}: {}", app.name, active[0].name)
                    } else {
                        format!("{}: {} routines", app.name, active.len())
                    };
                    items.push(PendingSyncItem {
                        id: format!("routine:{}", app.app_id),
                        kind: "routine".into(),
                        action: act.into(),
                        title,
                        subtitle: format!("{} active on watch", active.len()),
                        app_id: Some(app.app_id),
                        scheduled_date: None,
                        removable: false,
                    });
                    routines_count += 1;
                }
            }
        }

        // 2.5 Blaze Run Data Screen Profiles
        if let Ok(Some(mut cfg)) = self.get_run_profiles() {
            if cfg.weight_kg.is_none() {
                if let Ok(Some((_, w))) = self.latest_wellness_weight_kg() {
                    cfg.weight_kg = Some(w);
                } else if let Ok(s) = self.get_settings() {
                    cfg.weight_kg = s.athlete.weight_kg;
                }
            }
            if let Ok(cur_hash) = crate::apps::profiles_content_hash(&cfg) {
                let prev_hash = self
                    .list_watch_sync_checkpoints("run_profiles")
                    .ok()
                    .and_then(|rows| {
                        rows.into_iter()
                            .find(|(id, _, _)| id == "blaze-run")
                            .map(|(_, h, _)| h)
                    });
                let action = match prev_hash {
                    None => Some("add"),
                    Some(prev) if prev != cur_hash => Some("update"),
                    Some(_) => None,
                };
                if let Some(act) = action {
                    let active_prof = cfg
                        .profiles
                        .get(cfg.active_profile)
                        .or_else(|| cfg.profiles.first());
                    let sub = match active_prof {
                        Some(p) => format!("{} · {} screen(s)", p.name, p.screens.len()),
                        None => "Data screens".into(),
                    };
                    items.push(PendingSyncItem {
                        id: "blaze-run".into(),
                        kind: "run_profiles".into(),
                        action: act.into(),
                        title: "Blaze Run: Data Screens".into(),
                        subtitle: sub,
                        app_id: None,
                        scheduled_date: None,
                        removable: false,
                    });
                    routines_count += 1;
                }
            }
        }

        // 2.6 Blaze Sundial Watch Face
        if let Ok(Some(cfg)) = self.get_watch_face_config() {
            let cur_hash = crate::apps::watch_face_config_hash(&cfg);
            let prev_hash = self
                .list_watch_sync_checkpoints("watch_face")
                .ok()
                .and_then(|rows| {
                    rows.into_iter()
                        .find(|(id, _, _)| id == "face.json")
                        .map(|(_, h, _)| h)
                });
            let action = match prev_hash {
                None => Some("add"),
                Some(prev) if prev != cur_hash => Some("update"),
                Some(_) => None,
            };
            if let Some(act) = action {
                items.push(PendingSyncItem {
                    id: "face.json".into(),
                    kind: "watch_face".into(),
                    action: act.into(),
                    title: "Blaze Sundial: Watch Face".into(),
                    subtitle: format!(
                        "{} · {}",
                        cfg.style,
                        if cfg.light_theme { "Daylight" } else { "Dark" }
                    ),
                    app_id: Some("496A28ADB1C8A978".into()),
                    scheduled_date: None,
                    removable: false,
                });
                routines_count += 1;
            }
        }

        // 3. Offline Queued Custom Workouts
        let today_iso = today.format("%Y-%m-%d").to_string();
        for q in self.list_queued_watch_workouts()? {
            if let Some(ref d_iso) = q.scheduled_date {
                if d_iso < &today_iso {
                    continue;
                }
            }
            let subtitle = q
                .scheduled_date
                .clone()
                .unwrap_or_else(|| "Watch library".into());
            items.push(PendingSyncItem {
                id: q.id,
                kind: "queued_workout".into(),
                action: "add".into(),
                title: q.name,
                subtitle,
                app_id: None,
                scheduled_date: q.scheduled_date,
                removable: true,
            });
            workouts_count += 1;
        }

        // 4. Unsynced Planned Provider Workouts
        let settings = self.get_settings()?;
        let end_iso = (today + Duration::days(settings.sync_days_ahead as i64))
            .format("%Y-%m-%d")
            .to_string();
        let completed_dates = self
            .completed_activity_dates(&today_iso, &today_iso)
            .unwrap_or_default();
        let synced_keys = self.list_all_synced_workout_keys().unwrap_or_default();
        let planned = self
            .list_planned_workouts_range(&today_iso, &end_iso)
            .unwrap_or_default();
        for pw in planned {
            if let Some(active) = active_providers {
                if !active.contains(pw.provider_id.as_str()) {
                    continue;
                }
            }
            if pw.provider_id == "trainasone" && !settings.sync_trainasone_workouts {
                continue;
            }
            if synced_keys.contains(&(pw.provider_id.clone(), pw.external_event_id.clone())) {
                continue;
            }
            let date_iso = pw.date.map(|d| d.format("%Y-%m-%d").to_string());
            if let Some(ref d_iso) = date_iso {
                if d_iso == &today_iso && completed_dates.contains(d_iso) {
                    continue;
                }
            }
            let prov_label = match pw.provider_id.as_str() {
                "intervals_icu" => "Intervals.icu",
                "trainasone" => "TrainAsOne",
                other => other,
            };
            let subtitle = match &date_iso {
                Some(d) => format!("{d} · {prov_label}"),
                None => prov_label.into(),
            };
            items.push(PendingSyncItem {
                id: format!("planned:{}:{}", pw.provider_id, pw.external_event_id),
                kind: "planned_workout".into(),
                action: "add".into(),
                title: pw.name,
                subtitle,
                app_id: None,
                scheduled_date: date_iso,
                removable: false,
            });
            workouts_count += 1;
        }

        Ok(PendingSyncSummary {
            total: items.len(),
            routes: routes_count,
            routines: routines_count,
            workouts: workouts_count,
            items,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedWatchWorkout {
    pub id: String,
    pub name: String,
    pub file_name: String,
    pub scheduled_date: Option<String>,
    pub fit_bytes: Vec<u8>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingSyncItem {
    pub id: String,
    pub kind: String,
    pub action: String,
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub scheduled_date: Option<String>,
    #[serde(default)]
    pub removable: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PendingSyncSummary {
    pub total: usize,
    pub routes: usize,
    pub routines: usize,
    pub workouts: usize,
    pub items: Vec<PendingSyncItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WellnessDay {
    pub day_iso: String,
    #[serde(default)]
    pub weight_kg: Option<f64>,
    #[serde(default)]
    pub body_fat_pct: Option<f64>,
    #[serde(default)]
    pub resting_hr: Option<f64>,
    #[serde(default)]
    pub hrv_rmssd: Option<f64>,
    #[serde(default)]
    pub sleep_secs: Option<i64>,
    #[serde(default)]
    pub steps: Option<i64>,
    #[serde(default)]
    pub spo2_pct: Option<f64>,
    #[serde(default)]
    pub respiratory_rate: Option<f64>,
    #[serde(default)]
    pub kcal_consumed: Option<f64>,
    #[serde(default)]
    pub protein_g: Option<f64>,
    #[serde(default)]
    pub carbs_g: Option<f64>,
    #[serde(default)]
    pub fat_g: Option<f64>,
    #[serde(default)]
    pub hydration_ml: Option<f64>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub pushed_intervals_at: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WellnessImportReport {
    pub format: String,
    pub days_imported: usize,
    pub days_updated: usize,
    pub metrics_summary: String,
    pub warnings: Vec<String>,
}

fn row_to_wellness_day(r: &rusqlite::Row<'_>) -> rusqlite::Result<WellnessDay> {
    Ok(WellnessDay {
        day_iso: r.get(0)?,
        weight_kg: r.get(1)?,
        body_fat_pct: r.get(2)?,
        resting_hr: r.get(3)?,
        hrv_rmssd: r.get(4)?,
        sleep_secs: r.get(5)?,
        steps: r.get(6)?,
        spo2_pct: r.get(7)?,
        respiratory_rate: r.get(8)?,
        kcal_consumed: r.get(9)?,
        protein_g: r.get(10)?,
        carbs_g: r.get(11)?,
        fat_g: r.get(12)?,
        hydration_ml: r.get(13)?,
        source: r.get(14)?,
        pushed_intervals_at: r.get(15)?,
        updated_at: r.get(16)?,
    })
}

fn opt_f64_eq(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-4,
        (None, None) => true,
        _ => false,
    }
}

fn merge_sources(existing: &str, incoming: &str) -> String {
    let mut parts: Vec<String> = existing
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for s in incoming.split(',').map(|s| s.trim()) {
        if !s.is_empty() && !parts.iter().any(|p| p == s) {
            parts.push(s.to_string());
        }
    }
    parts.join(", ")
}
