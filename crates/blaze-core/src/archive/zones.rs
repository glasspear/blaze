//! Configurable 5-zone HR & Pace calculations and time-in-zone aggregation.

use serde::{Deserialize, Serialize};

use crate::fit::model::TrackPoint;
use crate::providers::is_smashrun_supported_sport;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingZones {
    pub hr_max: u16,
    pub hr_lthr: u16,
    /// Upper bpm ceilings for Z1, Z2, Z3, Z4 (Z5 is > hr_zones[3]).
    pub hr_zones: [u16; 4],
    /// Running threshold pace in seconds per km (e.g. 270 = 4:30/km).
    pub threshold_pace_sec_per_km: u32,
    /// Pace boundaries (slower -> faster) in sec/km for Z1/Z2, Z2/Z3, Z3/Z4, Z4/Z5.
    pub pace_zones_sec_per_km: [u32; 4],
}

impl Default for TrainingZones {
    fn default() -> Self {
        Self {
            hr_max: 190,
            hr_lthr: 170,
            hr_zones: hr_zones_from_lthr(170),
            threshold_pace_sec_per_km: 270,
            pace_zones_sec_per_km: pace_zones_from_threshold(270),
        }
    }
}

impl TrainingZones {
    pub fn normalized(&self) -> Self {
        let hr_max = self.hr_max.clamp(100, 240);
        let hr_lthr = self.hr_lthr.clamp(80, 230);
        let mut hr_zones = self.hr_zones;
        for i in 0..4 {
            hr_zones[i] = hr_zones[i].clamp(60, 240);
            if i > 0 && hr_zones[i] <= hr_zones[i - 1] {
                hr_zones[i] = (hr_zones[i - 1] + 1).min(240);
            }
        }
        let threshold_pace_sec_per_km = self.threshold_pace_sec_per_km.clamp(120, 900);
        let mut pace_zones_sec_per_km = self.pace_zones_sec_per_km;
        for i in 0..4 {
            pace_zones_sec_per_km[i] = pace_zones_sec_per_km[i].clamp(120, 1200);
            if i > 0 && pace_zones_sec_per_km[i] >= pace_zones_sec_per_km[i - 1] {
                pace_zones_sec_per_km[i] = pace_zones_sec_per_km[i - 1].saturating_sub(1).max(120);
            }
        }
        Self {
            hr_max,
            hr_lthr,
            hr_zones,
            threshold_pace_sec_per_km,
            pace_zones_sec_per_km,
        }
    }

    pub fn signature(&self) -> String {
        let z = self.normalized();
        format!(
            "hr:{},{},{},{}|p:{},{},{},{}",
            z.hr_zones[0],
            z.hr_zones[1],
            z.hr_zones[2],
            z.hr_zones[3],
            z.pace_zones_sec_per_km[0],
            z.pace_zones_sec_per_km[1],
            z.pace_zones_sec_per_km[2],
            z.pace_zones_sec_per_km[3],
        )
    }
}

/// 5-zone HR boundaries from Max HR using 60 / 70 / 80 / 90% ceilings.
pub fn hr_zones_from_max_hr(max_hr: u16) -> [u16; 4] {
    let m = max_hr.clamp(100, 240) as f64;
    let mut out = [
        (m * 0.60).round() as u16,
        (m * 0.70).round() as u16,
        (m * 0.80).round() as u16,
        (m * 0.90).round() as u16,
    ];
    for i in 1..4 {
        if out[i] <= out[i - 1] {
            out[i] = out[i - 1] + 1;
        }
    }
    out
}

/// 5-zone HR boundaries from LTHR using Friel percentages (81 / 89 / 94 / 100%).
pub fn hr_zones_from_lthr(lthr: u16) -> [u16; 4] {
    let l = lthr.clamp(80, 230) as f64;
    let mut out = [
        (l * 0.81).round() as u16,
        (l * 0.89).round() as u16,
        (l * 0.94).round() as u16,
        (l * 1.00).round() as u16,
    ];
    for i in 1..4 {
        if out[i] <= out[i - 1] {
            out[i] = out[i - 1] + 1;
        }
    }
    out
}

/// 5-zone running pace boundaries (sec/km, slower -> faster) from threshold pace.
pub fn pace_zones_from_threshold(threshold_sec_per_km: u32) -> [u32; 4] {
    let t = threshold_sec_per_km.clamp(120, 900) as f64;
    let mut out = [
        (t / 0.78).round() as u32,
        (t / 0.88).round() as u32,
        (t / 0.95).round() as u32,
        (t / 1.01).round() as u32,
    ];
    for i in 1..4 {
        if out[i] >= out[i - 1] {
            out[i] = out[i - 1].saturating_sub(1).max(120);
        }
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityZoneSeconds {
    pub hr_seconds: [u64; 5],
    pub pace_seconds: [u64; 5],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AggregateZoneDistribution {
    pub days_back: u32,
    pub hr_seconds: [u64; 5],
    pub pace_seconds: [u64; 5],
    pub hr_activity_count: u32,
    pub pace_activity_count: u32,
}

pub fn compute_activity_zones(
    trackpoints: &[TrackPoint],
    sport: &str,
    zones: &TrainingZones,
) -> ActivityZoneSeconds {
    let z = zones.normalized();
    let is_run = is_smashrun_supported_sport(sport);
    let mut hr_acc = [0.0f64; 5];
    let mut pace_acc = [0.0f64; 5];

    for (i, tp) in trackpoints.iter().enumerate() {
        let dt = if i == 0 {
            if trackpoints.len() > 1 {
                (trackpoints[1].elapsed_s - tp.elapsed_s).clamp(0.0, 10.0)
            } else {
                1.0
            }
        } else {
            (tp.elapsed_s - trackpoints[i - 1].elapsed_s).clamp(0.0, 30.0)
        };
        if dt <= 0.0 || !dt.is_finite() {
            continue;
        }

        if let Some(hr) = tp.hr {
            if hr > 0 {
                let h = hr as u16;
                let idx = if h <= z.hr_zones[0] {
                    0
                } else if h <= z.hr_zones[1] {
                    1
                } else if h <= z.hr_zones[2] {
                    2
                } else if h <= z.hr_zones[3] {
                    3
                } else {
                    4
                };
                hr_acc[idx] += dt;
            }
        }

        if is_run {
            if let Some(spd) = tp.speed_mps {
                if spd.is_finite() && (0.5..=12.0).contains(&spd) {
                    let sec_per_km = 1000.0 / spd;
                    let idx = if sec_per_km > z.pace_zones_sec_per_km[0] as f64 {
                        0
                    } else if sec_per_km > z.pace_zones_sec_per_km[1] as f64 {
                        1
                    } else if sec_per_km > z.pace_zones_sec_per_km[2] as f64 {
                        2
                    } else if sec_per_km > z.pace_zones_sec_per_km[3] as f64 {
                        3
                    } else {
                        4
                    };
                    pace_acc[idx] += dt;
                }
            }
        }
    }

    ActivityZoneSeconds {
        hr_seconds: hr_acc.map(|v| v.round() as u64),
        pace_seconds: pace_acc.map(|v| v.round() as u64),
    }
}
