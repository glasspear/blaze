use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const MAX_WORKOUT_STEPS: usize = 100;
pub const MAX_REPEAT_DEPTH: usize = 4;
pub const MAX_REPEAT_COUNT: u32 = 99;

pub const MAX_NAME_BYTES: usize = 63;
pub const MAX_DESC_BYTES: usize = 511;
pub const MAX_STEP_NAME_BYTES: usize = 31;
pub const MAX_STEP_NOTES_BYTES: usize = 63;

/// FIT sport constants used by UNA Watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitSport {
    Generic = 0,
    Running = 1,
    Cycling = 2,
    Training = 10,
    Walking = 11,
    Hiking = 17,
}

impl FitSport {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Running,
            2 => Self::Cycling,
            10 => Self::Training,
            11 => Self::Walking,
            17 => Self::Hiking,
            _ => Self::Generic,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Running => "running",
            Self::Cycling => "cycling",
            Self::Training => "training",
            Self::Walking => "walking",
            Self::Hiking => "hiking",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitSubSport {
    Generic = 0,
    Treadmill = 1,
    Street = 2,
    Trail = 3,
    Track = 4,
    IndoorCycling = 6,
}

impl FitSubSport {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Treadmill,
            2 => Self::Street,
            3 => Self::Trail,
            4 => Self::Track,
            6 => Self::IndoorCycling,
            _ => Self::Generic,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepEnd {
    TimeMs { ms: u32 },
    DistanceCm { cm: u32 },
    Open,
    Repeat { from_index: u16, count: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepTarget {
    Open,
    SpeedMmps { low: u32, high: u32 },
    HeartRateZone { zone: u8 },
    HeartRateBpm { low: u16, high: u16 },
    HeartRatePctMax { low: u16, high: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepIntensity {
    Active = 0,
    Rest = 1,
    Warmup = 2,
    Cooldown = 3,
    Recovery = 4,
}

impl StepIntensity {
    pub fn from_fit_u8(v: u8) -> Self {
        match v {
            1 => Self::Rest,
            2 => Self::Warmup,
            3 => Self::Cooldown,
            4 => Self::Recovery,
            _ => Self::Active,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkoutStep {
    pub index: u16,
    pub name: String,
    pub notes: String,
    pub end: StepEnd,
    pub target: StepTarget,
    pub intensity: StepIntensity,
    pub degraded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkoutProgram {
    pub name: String,
    pub description: String,
    pub sport: FitSport,
    pub sub_sport: FitSubSport,
    pub steps: Vec<WorkoutStep>,
    pub degraded: bool,
}

impl WorkoutProgram {
    /// Total estimated duration in ms and distance in cm with repeats expanded.
    pub fn totals(&self) -> (u64, u64, u32) {
        let mut time_ms: u64 = 0;
        let mut dist_cm: u64 = 0;
        let mut step_instances: u32 = 0;
        let mut stack: Vec<(u16, u32)> = Vec::new();
        let mut i: usize = 0;
        let mut guard: usize = 0;
        while i < self.steps.len() && guard < 10_000 {
            guard += 1;
            match self.steps[i].end {
                StepEnd::TimeMs { ms } => {
                    time_ms = time_ms.saturating_add(ms as u64);
                    step_instances = step_instances.saturating_add(1);
                    i += 1;
                }
                StepEnd::DistanceCm { cm } => {
                    dist_cm = dist_cm.saturating_add(cm as u64);
                    step_instances = step_instances.saturating_add(1);
                    i += 1;
                }
                StepEnd::Open => {
                    step_instances = step_instances.saturating_add(1);
                    i += 1;
                }
                StepEnd::Repeat { from_index, count } => {
                    let key = i as u16;
                    if let Some(pos) = stack.iter().position(|(k, _)| *k == key) {
                        let (_, remaining) = stack[pos];
                        if remaining > 1 {
                            stack[pos].1 -= 1;
                            i = from_index as usize;
                        } else {
                            stack.remove(pos);
                            i += 1;
                        }
                    } else if count > 1 && (from_index as usize) < i {
                        stack.push((key, count - 1));
                        i = from_index as usize;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        (time_ms, dist_cm, step_instances)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPoint {
    pub timestamp: Option<DateTime<Utc>>,
    pub elapsed_s: f64,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub distance_m: Option<f64>,
    pub speed_mps: Option<f64>,
    pub altitude_m: Option<f64>,
    pub hr: Option<u8>,
    pub cadence: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityLap {
    pub index: usize,
    pub start_time: Option<DateTime<Utc>>,
    pub elapsed_s: f64,
    pub timer_s: f64,
    pub distance_m: f64,
    pub avg_speed_mps: Option<f64>,
    pub max_speed_mps: Option<f64>,
    pub avg_hr: Option<u8>,
    pub max_hr: Option<u8>,
    pub ascent_m: Option<f64>,
    pub descent_m: Option<f64>,
    pub intensity: Option<String>,
    pub lap_trigger: Option<String>,
    pub wkt_step_index: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Split {
    pub index: usize,
    pub distance_m: f64,
    pub duration_s: f64,
    pub avg_speed_mps: f64,
    pub avg_hr: Option<u8>,
    pub elev_delta_m: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComplianceStatus {
    OnTarget,
    AboveTarget,
    BelowTarget,
    Open,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepCompliance {
    pub lap_index: usize,
    pub step_index: u16,
    pub step_name: String,
    pub target_desc: String,
    pub actual_desc: String,
    pub status: ComplianceStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedActivity {
    pub started_at: Option<DateTime<Utc>>,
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
    pub trackpoints: Vec<TrackPoint>,
    pub laps: Vec<ActivityLap>,
    pub splits_km: Vec<Split>,
    pub splits_mi: Vec<Split>,
    pub step_compliance: Vec<StepCompliance>,
    pub has_workout: bool,
}

/// Truncate a UTF-8 string to at most `max_bytes` on a char boundary.
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
