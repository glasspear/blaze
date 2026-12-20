//! Intervals.icu REST API provider (Basic Auth: `API_KEY:<key>`).

use std::io::Read;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use flate2::read::GzDecoder;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{BlazeError, Result};
use crate::fit::activity_reader::compute_splits;
use crate::fit::model::{
    FitSport, FitSubSport, ParsedActivity, StepEnd, StepIntensity, StepTarget, TrackPoint,
    WorkoutProgram, WorkoutStep, MAX_REPEAT_COUNT,
};
use crate::fit::workout_reader::decode_workout;
use crate::providers::{PlannedWorkout, ProviderAccount, TrainingProvider, UploadResult};

pub const DEFAULT_INTERVALS_BASE_URL: &str = "https://intervals.icu/api/v1";

pub struct IntervalsProvider {
    client: reqwest::Client,
    base_url: String,
    athlete_id: String,
    api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteActivitySummary {
    pub remote_id: String,
    pub started_at: Option<String>,
    pub name: String,
    pub sport: String,
    pub duration_ms: u64,
    pub elapsed_ms: u64,
    pub distance_m: f64,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    pub avg_speed_mps: Option<f64>,
    pub ascent_m: Option<f64>,
    pub calories: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PastActivitiesBatch {
    pub activities: Vec<RemoteActivitySummary>,
    pub skipped_strava: usize,
}

impl IntervalsProvider {
    pub fn new(athlete_id: String, api_key: String) -> Self {
        Self::with_base_url(DEFAULT_INTERVALS_BASE_URL.to_string(), athlete_id, api_key)
    }

    pub fn with_base_url(base_url: String, athlete_id: String, api_key: String) -> Self {
        let athlete_id = if athlete_id.trim().is_empty() {
            "0".to_string()
        } else {
            athlete_id.trim().to_string()
        };
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(45))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            athlete_id,
            api_key,
        }
    }

    pub async fn fetch_past_activities(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<PastActivitiesBatch> {
        let url = format!(
            "{}/athlete/{}/activities?oldest={}&newest={}",
            self.base_url,
            self.athlete_id,
            oldest.format("%Y-%m-%d"),
            newest.format("%Y-%m-%d"),
        );
        let resp = self
            .client
            .get(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(BlazeError::Provider {
                provider: self.display_name().into(),
                message: format!("Failed to fetch past activities: HTTP {}", resp.status()),
            });
        }

        let items: Vec<Value> = resp.json().await?;
        Ok(parse_past_activities_json(&items))
    }

    pub async fn download_activity_fit(&self, remote_id: &str) -> Result<Option<Vec<u8>>> {
        // Try /fit-file first (Intervals.icu native FIT export), then /file (original upload)
        for suffix in ["fit-file", "file"] {
            let url = format!("{}/activity/{}/{}", self.base_url, remote_id, suffix);
            let resp = self
                .client
                .get(&url)
                .basic_auth("API_KEY", Some(&self.api_key))
                .send()
                .await?;

            if !resp.status().is_success() {
                continue;
            }
            let raw = resp.bytes().await?.to_vec();
            if raw.is_empty() {
                continue;
            }
            // Decompress gzip if Intervals.icu returned a .fit.gz payload
            let bytes = if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
                let mut decoder = GzDecoder::new(&raw[..]);
                let mut out = Vec::new();
                if decoder.read_to_end(&mut out).is_err() {
                    continue;
                }
                out
            } else {
                raw
            };
            if bytes.len() >= 12 && &bytes[8..12] == b".FIT" {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    pub async fn download_activity_streams(
        &self,
        summary: &RemoteActivitySummary,
    ) -> Result<Option<ParsedActivity>> {
        let url = format!(
            "{}/activity/{}/streams.json?types=time,latlng,heartrate,altitude,distance,velocity_smooth,cadence",
            self.base_url, summary.remote_id
        );
        let resp = self
            .client
            .get(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Ok(None);
        }
        let val: Value = resp.json().await?;
        Ok(parse_intervals_streams_json(&val, summary))
    }

    fn is_supported_sport(sport_str: &str) -> bool {
        let s = sport_str.to_lowercase();
        s.is_empty()
            || s.contains("run")
            || s.contains("trail")
            || s.contains("track")
            || s.contains("treadmill")
            || s.contains("walk")
            || s.contains("hike")
            || s.contains("ride")
            || s.contains("cycl")
            || s.contains("workout")
            || s.contains("other")
    }
}

pub fn parse_past_activities_json(items: &[Value]) -> PastActivitiesBatch {
    let mut out = Vec::new();
    let mut skipped_strava = 0usize;

    for item in items {
        // Detect Strava-redacted stub activities returned by Intervals.icu API
        let note = item
            .get("_note")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_uppercase();
        let source = item
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_uppercase();
        let moving_s = item
            .get("moving_time")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let distance_m = item.get("distance").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let start_raw = item
            .get("start_date_local")
            .or_else(|| item.get("start_date"))
            .and_then(|v| v.as_str());

        if note.contains("STRAVA")
            || (source == "STRAVA" && start_raw.is_none() && distance_m <= 0.0 && moving_s <= 0.0)
        {
            skipped_strava += 1;
            continue;
        }

        let Some(id_val) = item.get("id") else {
            continue;
        };
        let remote_id = value_id_to_string(id_val);
        let started_at = start_raw.map(|s| {
            if s.ends_with('Z') || s.contains('+') {
                s.to_string()
            } else {
                format!("{s}Z")
            }
        });
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Activity")
            .to_string();
        let sport = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("running")
            .to_lowercase();
        let elapsed_s = item
            .get("elapsed_time")
            .and_then(|v| v.as_f64())
            .unwrap_or(moving_s);
        let avg_hr = item
            .get("average_heartrate")
            .and_then(|v| v.as_f64())
            .map(|v| v.round().clamp(0.0, 255.0) as u8);
        let max_hr = item
            .get("max_heartrate")
            .and_then(|v| v.as_f64())
            .map(|v| v.round().clamp(0.0, 255.0) as u8);
        let avg_speed_mps = item
            .get("average_speed")
            .and_then(|v| v.as_f64())
            .filter(|v| *v > 0.0)
            .or_else(|| {
                if moving_s > 0.0 && distance_m > 0.0 {
                    Some(distance_m / moving_s)
                } else {
                    None
                }
            });
        let ascent_m = item.get("total_elevation_gain").and_then(|v| v.as_f64());
        let calories = item
            .get("calories")
            .and_then(|v| v.as_f64())
            .map(|v| v.round().max(0.0) as u32);

        out.push(RemoteActivitySummary {
            remote_id,
            started_at,
            name,
            sport,
            duration_ms: (moving_s * 1000.0).round() as u64,
            elapsed_ms: (elapsed_s * 1000.0).round() as u64,
            distance_m,
            avg_hr,
            max_hr,
            avg_speed_mps,
            ascent_m,
            calories,
        });
    }

    PastActivitiesBatch {
        activities: out,
        skipped_strava,
    }
}

/// Build a full `ParsedActivity` (trackpoints, HR, pace, elevation, splits) from
/// Intervals.icu's `/activity/{id}/streams.json` payload.
pub fn parse_intervals_streams_json(
    val: &Value,
    summary: &RemoteActivitySummary,
) -> Option<ParsedActivity> {
    let arr = val.as_array()?;
    let mut time: Vec<f64> = Vec::new();
    let mut latlng: Vec<(Option<f64>, Option<f64>)> = Vec::new();
    let mut hr: Vec<Option<u8>> = Vec::new();
    let mut alt: Vec<Option<f64>> = Vec::new();
    let mut dist: Vec<Option<f64>> = Vec::new();
    let mut vel: Vec<Option<f64>> = Vec::new();
    let mut cad: Vec<Option<u8>> = Vec::new();

    for stream in arr {
        let stype = stream.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let Some(data) = stream.get("data").and_then(|v| v.as_array()) else {
            continue;
        };
        match stype {
            "time" => {
                time = data.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
            }
            "latlng" => {
                // Intervals.icu returns either [[lat, lon], ...] OR { data: [lat...], data2: [lon...] }
                if let Some(data2) = stream.get("data2").and_then(|v| v.as_array()) {
                    latlng = data
                        .iter()
                        .zip(data2.iter())
                        .map(|(a, b)| (a.as_f64(), b.as_f64()))
                        .collect();
                } else {
                    latlng = data
                        .iter()
                        .map(|pair| {
                            if let Some(p) = pair.as_array() {
                                (
                                    p.first().and_then(|v| v.as_f64()),
                                    p.get(1).and_then(|v| v.as_f64()),
                                )
                            } else {
                                (None, None)
                            }
                        })
                        .collect();
                }
            }
            "heartrate" => {
                hr = data
                    .iter()
                    .map(|v| v.as_f64().map(|n| n.round().clamp(0.0, 255.0) as u8))
                    .collect();
            }
            "altitude" => {
                alt = data.iter().map(|v| v.as_f64()).collect();
            }
            "distance" => {
                dist = data.iter().map(|v| v.as_f64()).collect();
            }
            "velocity_smooth" => {
                vel = data.iter().map(|v| v.as_f64()).collect();
            }
            "cadence" => {
                cad = data
                    .iter()
                    .map(|v| v.as_f64().map(|n| n.round().clamp(0.0, 255.0) as u8))
                    .collect();
            }
            _ => {}
        }
    }

    let n = [
        time.len(),
        latlng.len(),
        hr.len(),
        alt.len(),
        dist.len(),
        vel.len(),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);
    if n == 0 {
        return None;
    }

    let started_at = summary
        .started_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));

    let mut trackpoints = Vec::with_capacity(n);
    for i in 0..n {
        let elapsed_s = time.get(i).copied().unwrap_or(i as f64);
        let timestamp = started_at
            .map(|s| s + chrono::Duration::milliseconds((elapsed_s * 1000.0).round() as i64));
        let (lat, lon) = latlng.get(i).copied().unwrap_or((None, None));
        trackpoints.push(TrackPoint {
            timestamp,
            elapsed_s,
            lat,
            lon,
            distance_m: dist.get(i).copied().flatten(),
            speed_mps: vel.get(i).copied().flatten(),
            altitude_m: alt.get(i).copied().flatten(),
            hr: hr.get(i).copied().flatten(),
            cadence: cad.get(i).copied().flatten(),
        });
    }

    let splits_km = compute_splits(&trackpoints, 1000.0);
    let splits_mi = compute_splits(&trackpoints, 1609.344);

    let distance_m = if summary.distance_m > 0.0 {
        summary.distance_m
    } else {
        trackpoints
            .iter()
            .filter_map(|p| p.distance_m)
            .fold(0.0, f64::max)
    };
    let duration_ms = if summary.duration_ms > 0 {
        summary.duration_ms
    } else {
        (trackpoints.last().map(|p| p.elapsed_s).unwrap_or(0.0) * 1000.0).round() as u64
    };

    Some(ParsedActivity {
        started_at,
        name: summary.name.clone(),
        sport: summary.sport.clone(),
        subsport: "generic".into(),
        duration_ms,
        elapsed_ms: summary.elapsed_ms.max(duration_ms),
        distance_m,
        avg_hr: summary.avg_hr,
        max_hr: summary.max_hr,
        avg_speed_mps: summary.avg_speed_mps,
        ascent_m: summary.ascent_m,
        descent_m: None,
        calories: summary.calories,
        trackpoints,
        laps: Vec::new(),
        splits_km,
        splits_mi,
        step_compliance: Vec::new(),
        has_workout: false,
    })
}

#[derive(Debug, Deserialize)]
struct AthleteResp {
    id: Value,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawEvent {
    id: Value,
    category: Option<String>,
    #[serde(rename = "type")]
    event_type: Option<String>,
    start_date_local: Option<String>,
    name: Option<String>,
    description: Option<String>,
    moving_time: Option<f64>,
    distance: Option<f64>,
    workout_doc: Option<Value>,
}

fn value_id_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn parse_event_date(s: Option<&str>) -> Option<NaiveDate> {
    let raw = s?;
    let date_part = raw.split('T').next()?;
    NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()
}

fn classify_sport(event_type: &str) -> (FitSport, FitSubSport) {
    let lower = event_type.to_lowercase();
    if lower.contains("treadmill") {
        (FitSport::Running, FitSubSport::Treadmill)
    } else if lower.contains("trail") {
        (FitSport::Running, FitSubSport::Trail)
    } else if lower.contains("track") {
        (FitSport::Running, FitSubSport::Track)
    } else if lower.contains("hike") {
        (FitSport::Hiking, FitSubSport::Generic)
    } else if lower.contains("walk") {
        (FitSport::Walking, FitSubSport::Generic)
    } else if lower.contains("ride") || lower.contains("cycling") {
        (FitSport::Cycling, FitSubSport::Generic)
    } else if lower.contains("run") {
        (FitSport::Running, FitSubSport::Generic)
    } else {
        (FitSport::Generic, FitSubSport::Generic)
    }
}

pub fn synthesize_fallback_workout(
    name: &str,
    description: &str,
    event_type: &str,
    moving_time_s: Option<f64>,
    distance_m: Option<f64>,
) -> WorkoutProgram {
    let (sport, sub_sport) = classify_sport(event_type);
    let end = if let Some(ms) = moving_time_s
        .filter(|v| *v > 0.0)
        .map(|v| (v * 1000.0).round() as u32)
    {
        StepEnd::TimeMs { ms }
    } else if let Some(cm) = distance_m
        .filter(|v| *v > 0.0)
        .map(|v| (v * 100.0).round() as u32)
    {
        StepEnd::DistanceCm { cm }
    } else {
        StepEnd::Open
    };
    WorkoutProgram {
        name: name.to_string(),
        description: description.to_string(),
        sport,
        sub_sport,
        degraded: false,
        steps: vec![WorkoutStep {
            index: 0,
            name: name.chars().take(31).collect(),
            notes: description.chars().take(63).collect(),
            end,
            target: StepTarget::Open,
            intensity: StepIntensity::Active,
            degraded: false,
        }],
    }
}

/// Convert an Intervals.icu `workout_doc` JSON object (from `resolve=true`) into a `WorkoutProgram`.
pub fn convert_workout_doc(
    name: &str,
    description: &str,
    event_type: &str,
    doc: &Value,
) -> (WorkoutProgram, Vec<String>) {
    let (sport, sub_sport) = classify_sport(event_type);
    let mut steps: Vec<WorkoutStep> = Vec::new();
    let mut degraded_notes: Vec<String> = Vec::new();
    let mut degraded = false;

    if let Some(raw_steps) = doc.get("steps").and_then(|v| v.as_array()) {
        flatten_steps(
            raw_steps,
            StepIntensity::Active,
            &mut steps,
            &mut degraded,
            &mut degraded_notes,
        );
    }

    if steps.is_empty() {
        steps.push(WorkoutStep {
            index: 0,
            name: name.chars().take(31).collect(),
            notes: description.chars().take(63).collect(),
            end: StepEnd::Open,
            target: StepTarget::Open,
            intensity: StepIntensity::Active,
            degraded: false,
        });
    }

    (
        WorkoutProgram {
            name: name.to_string(),
            description: description.to_string(),
            sport,
            sub_sport,
            steps,
            degraded,
        },
        degraded_notes,
    )
}

fn flatten_steps(
    raw_steps: &[Value],
    inherited_intensity: StepIntensity,
    out: &mut Vec<WorkoutStep>,
    degraded_any: &mut bool,
    notes: &mut Vec<String>,
) {
    for raw in raw_steps {
        let step_intensity = if raw.get("warmup").and_then(|v| v.as_bool()).unwrap_or(false) {
            StepIntensity::Warmup
        } else if raw
            .get("cooldown")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            StepIntensity::Cooldown
        } else if let Some(s) = raw.get("intensity").and_then(|v| v.as_str()) {
            match s.to_lowercase().as_str() {
                "warmup" => StepIntensity::Warmup,
                "cooldown" => StepIntensity::Cooldown,
                "rest" => StepIntensity::Rest,
                "recovery" => StepIntensity::Recovery,
                _ => inherited_intensity,
            }
        } else {
            inherited_intensity
        };

        // Repeat block: { reps: N, steps: [...] }
        if let Some(nested) = raw.get("steps").and_then(|v| v.as_array()) {
            let from_index = out.len() as u16;
            flatten_steps(nested, step_intensity, out, degraded_any, notes);
            if out.len() as u16 > from_index {
                let mut reps = raw.get("reps").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                let mut rep_degraded = false;
                if reps == 0 {
                    reps = 1;
                    rep_degraded = true;
                } else if reps > MAX_REPEAT_COUNT {
                    reps = MAX_REPEAT_COUNT;
                    rep_degraded = true;
                    *degraded_any = true;
                    notes.push("Repeat count clamped to 99".into());
                }
                let idx = out.len() as u16;
                out.push(WorkoutStep {
                    index: idx,
                    name: format!("Repeat {reps}x"),
                    notes: String::new(),
                    end: StepEnd::Repeat {
                        from_index,
                        count: reps,
                    },
                    target: StepTarget::Open,
                    intensity: StepIntensity::Active,
                    degraded: rep_degraded,
                });
            }
            continue;
        }

        let mut step_degraded = false;
        let text = raw
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let end = if let Some(dur_s) = raw.get("duration").and_then(|v| v.as_f64()) {
            if dur_s > 0.0 {
                StepEnd::TimeMs {
                    ms: (dur_s * 1000.0).round() as u32,
                }
            } else {
                StepEnd::Open
            }
        } else if let Some(dist_m) = raw.get("distance").and_then(|v| v.as_f64()) {
            if dist_m > 0.0 {
                StepEnd::DistanceCm {
                    cm: (dist_m * 100.0).round() as u32,
                }
            } else {
                StepEnd::Open
            }
        } else {
            StepEnd::Open
        };

        let target = parse_intervals_target(raw, &mut step_degraded, notes);
        if step_degraded {
            *degraded_any = true;
        }

        let default_name = match step_intensity {
            StepIntensity::Warmup => "Warmup",
            StepIntensity::Cooldown => "Cooldown",
            StepIntensity::Rest => "Rest",
            StepIntensity::Recovery => "Recovery",
            StepIntensity::Active => "Run",
        };
        let step_name = if text.is_empty() {
            default_name.to_string()
        } else {
            text.chars().take(31).collect()
        };

        let idx = out.len() as u16;
        out.push(WorkoutStep {
            index: idx,
            name: step_name,
            notes: text.chars().take(63).collect(),
            end,
            target,
            intensity: step_intensity,
            degraded: step_degraded,
        });
    }
}

fn parse_intervals_target(raw: &Value, degraded: &mut bool, notes: &mut Vec<String>) -> StepTarget {
    // Pace / speed target (Intervals.icu uses m/s in resolved `pace` objects)
    if let Some(pace) = raw.get("pace") {
        if let Some(target) = parse_speed_range(pace) {
            return target;
        }
    }

    // Heart rate target
    if let Some(hr) = raw.get("hr") {
        let units = hr.get("units").and_then(|v| v.as_str()).unwrap_or("");
        if let (Some(start), Some(end)) = (
            hr.get("start").and_then(|v| v.as_f64()),
            hr.get("end").and_then(|v| v.as_f64()),
        ) {
            let (lo, hi) = (start.min(end), start.max(end));
            return match units {
                "hr_zone" | "zone" => StepTarget::HeartRateZone {
                    zone: (lo.round() as u8).clamp(1, 5),
                },
                "%hr" | "%lthr" => StepTarget::HeartRatePctMax {
                    low: (lo.round() as u16).clamp(1, 100),
                    high: (hi.round() as u16).clamp(1, 100),
                },
                _ => StepTarget::HeartRateBpm {
                    low: (lo.round() as u16).clamp(1, 255),
                    high: (hi.round() as u16).clamp(1, 255),
                },
            };
        }
        if let Some(val) = hr.get("value").and_then(|v| v.as_f64()) {
            return match units {
                "hr_zone" | "zone" => StepTarget::HeartRateZone {
                    zone: (val.round() as u8).clamp(1, 5),
                },
                "%hr" | "%lthr" => StepTarget::HeartRatePctMax {
                    low: (val.round() as u16).clamp(1, 100),
                    high: (val.round() as u16).clamp(1, 100),
                },
                _ => {
                    let bpm = (val.round() as u16).clamp(1, 255);
                    StepTarget::HeartRateBpm {
                        low: bpm.saturating_sub(5).max(1),
                        high: bpm.saturating_add(5).min(255),
                    }
                }
            };
        }
    }

    // Power-only target isn't natively supported on UNA watch workouts
    if raw.get("power").is_some() {
        *degraded = true;
        notes.push("Power target converted to Open (not supported by watch)".into());
    }

    StepTarget::Open
}

fn parse_speed_range(pace: &Value) -> Option<StepTarget> {
    if let (Some(start), Some(end)) = (
        pace.get("start").and_then(|v| v.as_f64()),
        pace.get("end").and_then(|v| v.as_f64()),
    ) {
        let (lo, hi) = (start.min(end), start.max(end));
        if lo > 0.0 && hi > 0.0 {
            return Some(StepTarget::SpeedMmps {
                low: (lo * 1000.0).round() as u32,
                high: (hi * 1000.0).round() as u32,
            });
        }
    }
    if let Some(val) = pace.get("value").and_then(|v| v.as_f64()) {
        if val > 0.0 {
            let mmps = (val * 1000.0).round() as u32;
            return Some(StepTarget::SpeedMmps {
                low: (mmps as f64 * 0.96).round() as u32,
                high: (mmps as f64 * 1.04).round() as u32,
            });
        }
    }
    None
}

#[async_trait]
impl TrainingProvider for IntervalsProvider {
    fn id(&self) -> &'static str {
        "intervals_icu"
    }

    fn display_name(&self) -> &'static str {
        "Intervals.icu"
    }

    async fn test_connection(&self) -> Result<ProviderAccount> {
        let url = format!("{}/athlete/{}", self.base_url, self.athlete_id);
        let resp = self
            .client
            .get(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(BlazeError::Provider {
                provider: self.display_name().into(),
                message: format!("HTTP {}: check API key and Athlete ID", resp.status()),
            });
        }
        let body: AthleteResp = resp.json().await?;
        let id = value_id_to_string(&body.id);
        let name = body.name.unwrap_or_else(|| format!("Athlete {id}"));
        Ok(ProviderAccount { id, name })
    }

    async fn fetch_planned_workouts(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedWorkout>> {
        let url = format!(
            "{}/athlete/{}/events?oldest={}&newest={}&resolve=true",
            self.base_url,
            self.athlete_id,
            oldest.format("%Y-%m-%d"),
            newest.format("%Y-%m-%d"),
        );
        let resp = self
            .client
            .get(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(BlazeError::Provider {
                provider: self.display_name().into(),
                message: format!("Failed to fetch events: HTTP {}", resp.status()),
            });
        }

        let events: Vec<RawEvent> = resp.json().await?;
        let mut out = Vec::new();

        for ev in events {
            if ev.category.as_deref() != Some("WORKOUT") {
                continue;
            }
            let event_type = ev.event_type.clone().unwrap_or_default();
            if !Self::is_supported_sport(&event_type) {
                continue;
            }
            let event_id = value_id_to_string(&ev.id);
            let name = ev.name.unwrap_or_else(|| format!("Workout {event_id}"));
            let description = ev.description.unwrap_or_default();
            let date = parse_event_date(ev.start_date_local.as_deref());

            if let Some(doc) = ev.workout_doc.as_ref() {
                let (program, degraded_notes) =
                    convert_workout_doc(&name, &description, &event_type, doc);
                out.push(PlannedWorkout {
                    provider_id: self.id().into(),
                    external_event_id: event_id,
                    date,
                    name,
                    description,
                    sport: event_type,
                    program,
                    raw_fit: None,
                    degraded_notes,
                });
            } else {
                // Fallback to downloading FIT directly from Intervals.icu, then a 1-step workout
                let dl_url = format!(
                    "{}/athlete/{}/events/{}/download.fit",
                    self.base_url, self.athlete_id, event_id
                );
                let mut downloaded = None;
                if let Ok(dl_resp) = self
                    .client
                    .get(&dl_url)
                    .basic_auth("API_KEY", Some(&self.api_key))
                    .send()
                    .await
                {
                    if dl_resp.status().is_success() {
                        if let Ok(bytes) = dl_resp.bytes().await {
                            if let Ok(program) = decode_workout(&bytes) {
                                downloaded = Some((program, bytes.to_vec()));
                            }
                        }
                    }
                }
                if let Some((program, raw)) = downloaded {
                    out.push(PlannedWorkout {
                        provider_id: self.id().into(),
                        external_event_id: event_id,
                        date,
                        name,
                        description,
                        sport: event_type,
                        program,
                        raw_fit: Some(raw),
                        degraded_notes: Vec::new(),
                    });
                } else {
                    let program = synthesize_fallback_workout(
                        &name,
                        &description,
                        &event_type,
                        ev.moving_time,
                        ev.distance,
                    );
                    out.push(PlannedWorkout {
                        provider_id: self.id().into(),
                        external_event_id: event_id,
                        date,
                        name,
                        description,
                        sport: event_type,
                        program,
                        raw_fit: None,
                        degraded_notes: vec![
                            "No structured steps from Intervals.icu; synced as 1-step workout"
                                .into(),
                        ],
                    });
                }
            }
        }

        Ok(out)
    }

    async fn upload_activity(
        &self,
        fit_bytes: &[u8],
        filename: &str,
        external_id: &str,
        name: &str,
    ) -> Result<UploadResult> {
        let url = format!("{}/athlete/{}/activities", self.base_url, self.athlete_id);
        let part = Part::bytes(fit_bytes.to_vec())
            .file_name(filename.to_string())
            .mime_str("application/octet-stream")
            .map_err(|e| BlazeError::Provider {
                provider: self.display_name().into(),
                message: e.to_string(),
            })?;
        let form = Form::new().part("file", part);

        let resp = self
            .client
            .post(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .query(&[("external_id", external_id), ("name", name)])
            .multipart(form)
            .send()
            .await?;

        let status = resp.status();
        if status.as_u16() == 409 {
            return Ok(UploadResult {
                remote_id: external_id.to_string(),
                already_existed: true,
            });
        }
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            if text.to_lowercase().contains("duplicate") {
                return Ok(UploadResult {
                    remote_id: external_id.to_string(),
                    already_existed: true,
                });
            }
            return Err(BlazeError::Provider {
                provider: self.display_name().into(),
                message: format!("Upload failed (HTTP {status}): {text}"),
            });
        }

        let json: Value = resp.json().await.unwrap_or(Value::Null);
        let remote_id = json
            .get("id")
            .map(value_id_to_string)
            .unwrap_or_else(|| external_id.to_string());
        Ok(UploadResult {
            remote_id,
            already_existed: false,
        })
    }
}

/// Extract running HR & Pace training zones from an Intervals.icu `/athlete/{id}` JSON response.
pub fn parse_intervals_athlete_zones(body: &Value) -> Option<crate::archive::TrainingZones> {
    let settings = body.get("sportSettings")?.as_array()?;
    let chosen = settings
        .iter()
        .find(|entry| {
            entry
                .get("types")
                .and_then(|t| t.as_array())
                .map(|arr| {
                    arr.iter().any(|v| {
                        v.as_str()
                            .map(|s| s.eq_ignore_ascii_case("run"))
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false)
        })
        .or_else(|| {
            settings
                .iter()
                .find(|entry| entry.get("hr_zones").and_then(|v| v.as_array()).is_some())
        })?;

    let mut zones = crate::archive::TrainingZones::default();

    if let Some(m) = chosen.get("max_hr").and_then(|v| v.as_u64()) {
        if (100..=240).contains(&m) {
            zones.hr_max = m as u16;
        }
    }
    if let Some(l) = chosen.get("lthr").and_then(|v| v.as_u64()) {
        if (80..=230).contains(&l) {
            zones.hr_lthr = l as u16;
        }
    }

    let raw_hr: Vec<u16> = chosen
        .get("hr_zones")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_u64().filter(|&n| (60..=240).contains(&n)))
                .map(|n| n as u16)
                .collect()
        })
        .unwrap_or_default();
    if raw_hr.len() >= 4 {
        zones.hr_zones = [raw_hr[0], raw_hr[1], raw_hr[2], raw_hr[3]];
    } else if chosen.get("lthr").and_then(|v| v.as_u64()).is_some() {
        zones.hr_zones = crate::archive::hr_zones_from_lthr(zones.hr_lthr);
    } else if chosen.get("max_hr").and_then(|v| v.as_u64()).is_some() {
        zones.hr_zones = crate::archive::hr_zones_from_max_hr(zones.hr_max);
    }

    if let Some(tp_mps) = chosen.get("threshold_pace").and_then(|v| v.as_f64()) {
        if tp_mps.is_finite() && (1.0..=8.5).contains(&tp_mps) {
            let sec_per_km = (1000.0 / tp_mps).round() as u32;
            zones.threshold_pace_sec_per_km = sec_per_km;
            let raw_pace_pct: Vec<f64> = chosen
                .get("pace_zones")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_f64().filter(|&n| n > 30.0 && n < 250.0))
                        .collect()
                })
                .unwrap_or_default();
            if raw_pace_pct.len() >= 4 {
                zones.pace_zones_sec_per_km = [
                    (sec_per_km as f64 / (raw_pace_pct[0] / 100.0)).round() as u32,
                    (sec_per_km as f64 / (raw_pace_pct[1] / 100.0)).round() as u32,
                    (sec_per_km as f64 / (raw_pace_pct[2] / 100.0)).round() as u32,
                    (sec_per_km as f64 / (raw_pace_pct[3] / 100.0)).round() as u32,
                ];
            } else {
                zones.pace_zones_sec_per_km = crate::archive::pace_zones_from_threshold(sec_per_km);
            }
        }
    }

    Some(zones.normalized())
}

impl IntervalsProvider {
    pub async fn fetch_training_zones(&self) -> Result<crate::archive::TrainingZones> {
        let url = format!("{}/athlete/{}", self.base_url, self.athlete_id);
        let resp = self
            .client
            .get(&url)
            .basic_auth("API_KEY", Some(&self.api_key))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(BlazeError::Provider {
                provider: self.display_name().into(),
                message: format!(
                    "HTTP {}: failed to fetch Intervals.icu zones",
                    resp.status()
                ),
            });
        }
        let body: Value = resp.json().await?;
        parse_intervals_athlete_zones(&body).ok_or_else(|| BlazeError::Provider {
            provider: self.display_name().into(),
            message: "No HR or Pace zone settings found on your Intervals.icu athlete profile."
                .into(),
        })
    }
}
