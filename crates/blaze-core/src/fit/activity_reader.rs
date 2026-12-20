//! Activity FIT reader using `fitparser` with split & workout compliance calculation.

use chrono::{DateTime, Utc};
use fitparser::{FitDataRecord, Value};

use crate::error::{BlazeError, Result};
use crate::fit::model::{
    ActivityLap, ComplianceStatus, ParsedActivity, Split, StepCompliance, StepTarget, TrackPoint,
};
use crate::fit::workout_reader::decode_workout;

const SEMICIRCLES_TO_DEG: f64 = 180.0 / 2_147_483_648.0;

fn field_f64(rec: &FitDataRecord, names: &[&str]) -> Option<f64> {
    for &name in names {
        if let Some(f) = rec.fields().iter().find(|f| f.name() == name) {
            return match f.value() {
                Value::Float64(v) => Some(*v),
                Value::Float32(v) => Some(*v as f64),
                Value::UInt8(v) => Some(*v as f64),
                Value::UInt16(v) => Some(*v as f64),
                Value::UInt32(v) => Some(*v as f64),
                Value::UInt64(v) => Some(*v as f64),
                Value::SInt8(v) => Some(*v as f64),
                Value::SInt16(v) => Some(*v as f64),
                Value::SInt32(v) => Some(*v as f64),
                Value::SInt64(v) => Some(*v as f64),
                Value::UInt8z(v) => Some(*v as f64),
                Value::UInt16z(v) => Some(*v as f64),
                Value::UInt32z(v) => Some(*v as f64),
                _ => None,
            };
        }
    }
    None
}

fn field_u64(rec: &FitDataRecord, names: &[&str]) -> Option<u64> {
    field_f64(rec, names).and_then(|v| {
        if v >= 0.0 {
            Some(v.round() as u64)
        } else {
            None
        }
    })
}

fn field_string(rec: &FitDataRecord, names: &[&str]) -> Option<String> {
    for &name in names {
        if let Some(f) = rec.fields().iter().find(|f| f.name() == name) {
            return match f.value() {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                other => {
                    let s = other.to_string();
                    if s.is_empty() {
                        None
                    } else {
                        Some(s)
                    }
                }
            };
        }
    }
    None
}

fn field_timestamp(rec: &FitDataRecord, names: &[&str]) -> Option<DateTime<Utc>> {
    for &name in names {
        if let Some(f) = rec.fields().iter().find(|f| f.name() == name) {
            if let Value::Timestamp(dt) = f.value() {
                return Some(dt.with_timezone(&Utc));
            }
        }
    }
    None
}

fn coord_to_deg(rec: &FitDataRecord, name: &str) -> Option<f64> {
    let f = rec.fields().iter().find(|f| f.name() == name)?;
    match f.value() {
        Value::SInt32(v) => {
            if *v == i32::MAX {
                None
            } else {
                Some((*v as f64) * SEMICIRCLES_TO_DEG)
            }
        }
        Value::Float64(v) => Some(*v),
        Value::Float32(v) => Some(*v as f64),
        _ => None,
    }
}

pub fn parse_activity_fit(bytes: &[u8], fallback_name: &str) -> Result<ParsedActivity> {
    if bytes.len() < 14 {
        return Err(BlazeError::Fit(
            "Activity FIT file is empty or truncated".into(),
        ));
    }
    let mut cursor = std::io::Cursor::new(bytes);
    let records = fitparser::from_reader(&mut cursor)
        .map_err(|e| BlazeError::Fit(format!("Failed to parse activity FIT: {e}")))?;

    let mut started_at: Option<DateTime<Utc>> = None;
    let mut sport = "running".to_string();
    let mut subsport = "generic".to_string();
    let mut duration_ms: u64 = 0;
    let mut elapsed_ms: u64 = 0;
    let mut distance_m: f64 = 0.0;
    let mut avg_hr: Option<u8> = None;
    let mut max_hr: Option<u8> = None;
    let mut avg_speed_mps: Option<f64> = None;
    let mut ascent_m: Option<f64> = None;
    let mut descent_m: Option<f64> = None;
    let mut calories: Option<u32> = None;
    let mut has_workout = false;
    let mut wkt_name: Option<String> = None;

    let mut trackpoints: Vec<TrackPoint> = Vec::new();
    let mut laps: Vec<ActivityLap> = Vec::new();
    let mut embedded_step_targets: std::collections::BTreeMap<u16, (String, StepTarget)> =
        std::collections::BTreeMap::new();

    for rec in &records {
        match rec.kind() {
            fitparser::profile::MesgNum::Session => {
                if started_at.is_none() {
                    started_at = field_timestamp(rec, &["start_time", "timestamp"]);
                }
                if let Some(s) = field_string(rec, &["sport"]) {
                    sport = s;
                }
                if let Some(s) = field_string(rec, &["sub_sport"]) {
                    subsport = s;
                }
                if let Some(t) = field_f64(rec, &["total_timer_time"]) {
                    duration_ms = (t * 1000.0).round() as u64;
                }
                if let Some(t) = field_f64(rec, &["total_elapsed_time"]) {
                    elapsed_ms = (t * 1000.0).round() as u64;
                }
                if let Some(d) = field_f64(rec, &["total_distance"]) {
                    distance_m = d;
                }
                avg_hr = field_u64(rec, &["avg_heart_rate"]).map(|v| v.min(255) as u8);
                max_hr = field_u64(rec, &["max_heart_rate"]).map(|v| v.min(255) as u8);
                avg_speed_mps = field_f64(rec, &["enhanced_avg_speed", "avg_speed"]);
                ascent_m = field_f64(rec, &["total_ascent"]);
                descent_m = field_f64(rec, &["total_descent"]);
                calories = field_u64(rec, &["total_calories"]).map(|v| v as u32);
            }
            fitparser::profile::MesgNum::Lap => {
                let idx = laps.len() + 1;
                laps.push(ActivityLap {
                    index: idx,
                    start_time: field_timestamp(rec, &["start_time", "timestamp"]),
                    elapsed_s: field_f64(rec, &["total_elapsed_time"]).unwrap_or(0.0),
                    timer_s: field_f64(rec, &["total_timer_time"]).unwrap_or(0.0),
                    distance_m: field_f64(rec, &["total_distance"]).unwrap_or(0.0),
                    avg_speed_mps: field_f64(rec, &["enhanced_avg_speed", "avg_speed"]),
                    max_speed_mps: field_f64(rec, &["enhanced_max_speed", "max_speed"]),
                    avg_hr: field_u64(rec, &["avg_heart_rate"]).map(|v| v.min(255) as u8),
                    max_hr: field_u64(rec, &["max_heart_rate"]).map(|v| v.min(255) as u8),
                    ascent_m: field_f64(rec, &["total_ascent"]),
                    descent_m: field_f64(rec, &["total_descent"]),
                    intensity: field_string(rec, &["intensity"]),
                    lap_trigger: field_string(rec, &["lap_trigger"]),
                    wkt_step_index: field_u64(rec, &["wkt_step_index"]).map(|v| v as u16),
                });
            }
            fitparser::profile::MesgNum::Record => {
                let ts = field_timestamp(rec, &["timestamp"]);
                if started_at.is_none() {
                    started_at = ts;
                }
                let elapsed_s = match (ts, started_at) {
                    (Some(t), Some(s)) => (t - s).num_milliseconds().max(0) as f64 / 1000.0,
                    _ => trackpoints.len() as f64,
                };
                trackpoints.push(TrackPoint {
                    timestamp: ts,
                    elapsed_s,
                    lat: coord_to_deg(rec, "position_lat"),
                    lon: coord_to_deg(rec, "position_long"),
                    distance_m: field_f64(rec, &["distance"]),
                    speed_mps: field_f64(rec, &["enhanced_speed", "speed"]),
                    altitude_m: field_f64(rec, &["enhanced_altitude", "altitude"]),
                    hr: field_u64(rec, &["heart_rate"]).map(|v| v.min(255) as u8),
                    cadence: field_u64(rec, &["cadence"]).map(|v| v.min(255) as u8),
                });
            }
            fitparser::profile::MesgNum::Workout => {
                has_workout = true;
                wkt_name = field_string(rec, &["wkt_name"]);
            }
            fitparser::profile::MesgNum::WorkoutStep => {
                has_workout = true;
                if let Some(step_idx) = field_u64(rec, &["message_index"]).map(|v| v as u16) {
                    let sname = field_string(rec, &["wkt_step_name"])
                        .unwrap_or_else(|| format!("Step {}", step_idx + 1));
                    let tgt = decode_embedded_target(rec);
                    embedded_step_targets.insert(step_idx, (sname, tgt));
                }
            }
            _ => {}
        }
    }

    // Populate cumulative distance via Haversine (or speed * dt) when per-second
    // Record::Distance is absent (e.g. UNA Watch ActivityWriter.cpp).
    fill_missing_trackpoint_distances(&mut trackpoints);

    // Fallback totals from trackpoints if session message was missing.
    if distance_m <= 0.0 {
        distance_m = trackpoints
            .iter()
            .filter_map(|p| p.distance_m)
            .fold(0.0, f64::max);
    }
    if duration_ms == 0 {
        if let Some(last) = trackpoints.last() {
            duration_ms = (last.elapsed_s * 1000.0).round() as u64;
        }
    }
    if elapsed_ms == 0 {
        elapsed_ms = duration_ms;
    }
    if avg_hr.is_none() {
        let hrs: Vec<u64> = trackpoints
            .iter()
            .filter_map(|p| p.hr.map(|h| h as u64))
            .collect();
        if !hrs.is_empty() {
            avg_hr = Some((hrs.iter().sum::<u64>() / hrs.len() as u64) as u8);
            max_hr = hrs.into_iter().max().map(|v| v as u8);
        }
    }
    if avg_speed_mps.is_none() && duration_ms > 0 && distance_m > 0.0 {
        avg_speed_mps = Some(distance_m / (duration_ms as f64 / 1000.0));
    }

    let splits_km = compute_splits(&trackpoints, 1000.0);
    let splits_mi = compute_splits(&trackpoints, 1609.344);
    let step_compliance = compute_step_compliance(&laps, &embedded_step_targets);

    let name = wkt_name.unwrap_or_else(|| fallback_name.to_string());

    Ok(ParsedActivity {
        started_at,
        name,
        sport,
        subsport,
        duration_ms,
        elapsed_ms,
        distance_m,
        avg_hr,
        max_hr,
        avg_speed_mps,
        ascent_m,
        descent_m,
        calories,
        trackpoints,
        laps,
        splits_km,
        splits_mi,
        step_compliance,
        has_workout,
    })
}

fn decode_embedded_target(rec: &FitDataRecord) -> StepTarget {
    let tgt_type = field_string(rec, &["target_type"])
        .unwrap_or_default()
        .to_lowercase();
    let low = field_u64(
        rec,
        &[
            "custom_target_value_low",
            "custom_target_heart_rate_low",
            "custom_target_speed_low",
        ],
    );
    let high = field_u64(
        rec,
        &[
            "custom_target_value_high",
            "custom_target_heart_rate_high",
            "custom_target_speed_high",
        ],
    );
    let tgt_val = field_u64(
        rec,
        &["target_value", "target_hr_zone", "target_speed_zone"],
    );

    if tgt_type.contains("speed") || tgt_type == "0" {
        if let (Some(lo), Some(hi)) = (low, high) {
            return StepTarget::SpeedMmps {
                low: lo as u32,
                high: hi as u32,
            };
        }
    } else if tgt_type.contains("heart") || tgt_type == "1" {
        if let Some(z) = tgt_val {
            if (1..=5).contains(&z) {
                return StepTarget::HeartRateZone { zone: z as u8 };
            }
        }
        if let (Some(lo), Some(hi)) = (low, high) {
            if lo <= 100 && hi <= 100 && lo >= 1 && hi >= 1 {
                return StepTarget::HeartRatePctMax {
                    low: lo as u16,
                    high: hi as u16,
                };
            }
            if lo > 100 && hi > 100 && lo <= 355 && hi <= 355 {
                return StepTarget::HeartRateBpm {
                    low: (lo - 100) as u16,
                    high: (hi - 100) as u16,
                };
            }
        }
    }
    StepTarget::Open
}

fn format_pace_mmps(mmps: u32) -> String {
    if mmps == 0 {
        return "--:--".into();
    }
    let sec_per_km = 1_000_000.0 / mmps as f64;
    let total = sec_per_km.round() as u32;
    format!("{}:{:02}/km", total / 60, total % 60)
}

fn compute_step_compliance(
    laps: &[ActivityLap],
    targets: &std::collections::BTreeMap<u16, (String, StepTarget)>,
) -> Vec<StepCompliance> {
    let mut out = Vec::new();
    for lap in laps {
        let Some(step_idx) = lap.wkt_step_index else {
            continue;
        };
        let (step_name, target) = targets
            .get(&step_idx)
            .cloned()
            .unwrap_or_else(|| (format!("Step {}", step_idx + 1), StepTarget::Open));

        let (target_desc, actual_desc, status) = match target {
            StepTarget::SpeedMmps { low, high } => {
                let tdesc = format!("{} - {}", format_pace_mmps(high), format_pace_mmps(low));
                if let Some(spd) = lap.avg_speed_mps {
                    let mmps = (spd * 1000.0).round() as u32;
                    let adesc = format_pace_mmps(mmps);
                    let st = if mmps < low {
                        ComplianceStatus::BelowTarget
                    } else if mmps > high {
                        ComplianceStatus::AboveTarget
                    } else {
                        ComplianceStatus::OnTarget
                    };
                    (tdesc, adesc, st)
                } else {
                    (tdesc, "--".into(), ComplianceStatus::Open)
                }
            }
            StepTarget::HeartRateBpm { low, high } => {
                let tdesc = format!("{low}-{high} bpm");
                if let Some(hr) = lap.avg_hr {
                    let adesc = format!("{hr} bpm");
                    let st = if (hr as u16) < low {
                        ComplianceStatus::BelowTarget
                    } else if (hr as u16) > high {
                        ComplianceStatus::AboveTarget
                    } else {
                        ComplianceStatus::OnTarget
                    };
                    (tdesc, adesc, st)
                } else {
                    (tdesc, "--".into(), ComplianceStatus::Open)
                }
            }
            StepTarget::HeartRateZone { zone } => (
                format!("HR Zone {zone}"),
                lap.avg_hr
                    .map(|h| format!("{h} bpm"))
                    .unwrap_or_else(|| "--".into()),
                ComplianceStatus::Open,
            ),
            StepTarget::HeartRatePctMax { low, high } => (
                format!("{low}-{high}% max HR"),
                lap.avg_hr
                    .map(|h| format!("{h} bpm"))
                    .unwrap_or_else(|| "--".into()),
                ComplianceStatus::Open,
            ),
            StepTarget::Open => (
                "Open".into(),
                lap.avg_speed_mps
                    .map(|s| format_pace_mmps((s * 1000.0).round() as u32))
                    .unwrap_or_else(|| "--".into()),
                ComplianceStatus::Open,
            ),
        };

        out.push(StepCompliance {
            lap_index: lap.index,
            step_index: step_idx,
            step_name,
            target_desc,
            actual_desc,
            status,
        });
    }
    out
}

pub fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).max(0.0).sqrt());
    R * c
}

fn fill_missing_trackpoint_distances(points: &mut [TrackPoint]) {
    if points.is_empty() || points.iter().any(|p| p.distance_m.is_some()) {
        return;
    }
    let mut cum = 0.0;
    let mut prev_lat_lon: Option<(f64, f64)> = None;
    let mut prev_t: Option<f64> = None;
    for p in points.iter_mut() {
        let dt = prev_t.map(|pt| (p.elapsed_s - pt).max(0.0)).unwrap_or(0.0);
        if let (Some(lat), Some(lon)) = (p.lat, p.lon) {
            if let Some((plat, plon)) = prev_lat_lon {
                let d = haversine_m(plat, plon, lat, lon);
                let max_step_m = (dt * 25.0).max(200.0);
                if d.is_finite() && d < max_step_m {
                    cum += d;
                }
            }
            prev_lat_lon = Some((lat, lon));
        } else if let Some(spd) = p.speed_mps {
            if spd.is_finite() && spd > 0.0 {
                cum += spd * dt;
            }
        }
        p.distance_m = Some(cum);
        prev_t = Some(p.elapsed_s);
    }
}

pub fn compute_splits(points: &[TrackPoint], split_len_m: f64) -> Vec<Split> {
    let mut splits = Vec::new();
    let mut next_target = split_len_m;
    let mut start_dist = 0.0;
    let mut start_time = points.first().map(|p| p.elapsed_s).unwrap_or(0.0);
    let mut start_alt = points.iter().find_map(|p| p.altitude_m);
    let mut hr_sum: u64 = 0;
    let mut hr_cnt: u64 = 0;

    for p in points {
        let Some(d) = p.distance_m else { continue };
        if let Some(hr) = p.hr {
            hr_sum += hr as u64;
            hr_cnt += 1;
        }
        while d >= next_target {
            let seg_dist = next_target - start_dist;
            let seg_time = (p.elapsed_s - start_time).max(0.1);
            let elev_delta = match (p.altitude_m, start_alt) {
                (Some(a), Some(sa)) => Some(a - sa),
                _ => None,
            };
            splits.push(Split {
                index: splits.len() + 1,
                distance_m: seg_dist,
                duration_s: seg_time,
                avg_speed_mps: seg_dist / seg_time,
                avg_hr: hr_sum.checked_div(hr_cnt).map(|v| v as u8),
                elev_delta_m: elev_delta,
            });
            start_dist = next_target;
            start_time = p.elapsed_s;
            start_alt = p.altitude_m;
            hr_sum = 0;
            hr_cnt = 0;
            next_target += split_len_m;
        }
    }

    // Final partial split if meaningfully > 50 m
    if let Some(last) = points.last() {
        if let Some(d) = last.distance_m {
            let rem = d - start_dist;
            if rem >= 50.0 {
                let seg_time = (last.elapsed_s - start_time).max(0.1);
                let elev_delta = match (last.altitude_m, start_alt) {
                    (Some(a), Some(sa)) => Some(a - sa),
                    _ => None,
                };
                splits.push(Split {
                    index: splits.len() + 1,
                    distance_m: rem,
                    duration_s: seg_time,
                    avg_speed_mps: rem / seg_time,
                    avg_hr: hr_sum.checked_div(hr_cnt).map(|v| v as u8),
                    elev_delta_m: elev_delta,
                });
            }
        }
    }

    splits
}

/// Convenience helper for verifying whether bytes are a valid UNA FIT workout.
pub fn is_valid_workout_fit(bytes: &[u8]) -> bool {
    decode_workout(bytes).is_ok()
}
