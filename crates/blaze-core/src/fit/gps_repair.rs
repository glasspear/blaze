//! GPS anomaly detection and repair for recorded activities.

use serde::{Deserialize, Serialize};

use crate::fit::activity_reader::{compute_splits, haversine_m};
use crate::fit::model::{ParsedActivity, TrackPoint};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpsAnomalyReport {
    pub has_issues: bool,
    pub spike_count: usize,
    pub null_island_count: usize,
    pub dropout_gaps: usize,
    pub distance_mismatch_pct: Option<f64>,
    pub stored_distance_m: f64,
    pub gps_distance_m: f64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpsRepairResult {
    pub points_removed: usize,
    pub points_interpolated: usize,
    pub old_distance_m: f64,
    pub new_distance_m: f64,
}

fn max_speed_for_sport(sport: &str) -> f64 {
    let s = sport.to_ascii_lowercase();
    if s.contains("cycl") || s.contains("bik") || s.contains("ride") {
        28.0
    } else {
        11.0
    }
}

fn is_invalid_coord(lat: f64, lon: f64) -> bool {
    !lat.is_finite()
        || !lon.is_finite()
        || lat.abs() > 90.0
        || lon.abs() > 180.0
        || (lat.abs() < 0.01 && lon.abs() < 0.01)
}

/// Inspect an activity's GPS track for spikes, (0, 0) drops, dropout gaps, and distance drift.
pub fn detect_gps_anomalies(activity: &ParsedActivity) -> GpsAnomalyReport {
    let max_speed = max_speed_for_sport(&activity.sport);
    let mut null_island_count = 0usize;
    let mut spike_count = 0usize;
    let mut dropout_gaps = 0usize;
    let mut gps_distance_m = 0.0f64;

    let mut prev: Option<(f64, f64, f64)> = None; // (lat, lon, elapsed_s)
    for tp in &activity.trackpoints {
        let (Some(lat), Some(lon)) = (tp.lat, tp.lon) else {
            continue;
        };
        if is_invalid_coord(lat, lon) {
            null_island_count += 1;
            continue;
        }
        if let Some((plat, plon, pt)) = prev {
            let d = haversine_m(plat, plon, lat, lon);
            let dt = (tp.elapsed_s - pt).max(0.5);
            let speed = d / dt;
            if dt > 15.0 && d > 100.0 {
                dropout_gaps += 1;
            } else if speed > max_speed || (dt <= 5.0 && d > 60.0) {
                spike_count += 1;
            }
            gps_distance_m += d;
        }
        prev = Some((lat, lon, tp.elapsed_s));
    }

    let stored_distance_m = activity.distance_m;
    let denom = stored_distance_m.max(gps_distance_m);
    let distance_mismatch_pct = if denom > 200.0 && gps_distance_m > 0.0 {
        Some(((stored_distance_m - gps_distance_m).abs() / denom) * 100.0)
    } else {
        None
    };

    let mismatch_bad = distance_mismatch_pct.map(|p| p > 5.0).unwrap_or(false);
    let has_issues = null_island_count > 0 || spike_count > 0 || dropout_gaps > 0 || mismatch_bad;

    let mut parts: Vec<String> = Vec::new();
    if spike_count > 0 {
        parts.push(format!("{spike_count} spike(s)"));
    }
    if null_island_count > 0 {
        parts.push(format!("{null_island_count} invalid point(s)"));
    }
    if dropout_gaps > 0 {
        parts.push(format!("{dropout_gaps} dropout gap(s)"));
    }
    if mismatch_bad {
        if let Some(p) = distance_mismatch_pct {
            parts.push(format!("{p:.1}% distance mismatch"));
        }
    }

    let summary = if parts.is_empty() {
        "GPS track looks clean.".to_string()
    } else {
        parts.join(", ")
    };

    GpsAnomalyReport {
        has_issues,
        spike_count,
        null_island_count,
        dropout_gaps,
        distance_mismatch_pct,
        stored_distance_m,
        gps_distance_m,
        summary,
    }
}

/// Remove invalid/spike GPS points, linearly interpolate short gaps (<= 10 pts),
/// and recompute cumulative distance, average speed, elevation gain/loss, and splits.
pub fn repair_activity_gps(activity: &ParsedActivity) -> (ParsedActivity, GpsRepairResult) {
    let max_speed = max_speed_for_sport(&activity.sport);
    let old_distance_m = activity.distance_m;
    let mut pts: Vec<TrackPoint> = activity.trackpoints.clone();
    let mut removed = vec![false; pts.len()];
    let mut points_removed = 0usize;

    // Pass 1: strip invalid / (0, 0) coordinates
    for (i, tp) in pts.iter_mut().enumerate() {
        if let (Some(lat), Some(lon)) = (tp.lat, tp.lon) {
            if is_invalid_coord(lat, lon) {
                tp.lat = None;
                tp.lon = None;
                removed[i] = true;
                points_removed += 1;
            }
        }
    }

    // Pass 2: remove teleport spikes (velocity threshold) against last accepted point
    let mut last_valid: Option<(usize, f64, f64, f64)> = None;
    for i in 0..pts.len() {
        let (Some(lat), Some(lon)) = (pts[i].lat, pts[i].lon) else {
            continue;
        };
        if let Some((_, plat, plon, pt)) = last_valid {
            let d = haversine_m(plat, plon, lat, lon);
            let dt = (pts[i].elapsed_s - pt).max(0.5);
            let speed = d / dt;
            if dt <= 15.0 && (speed > max_speed || (dt <= 5.0 && d > 60.0)) {
                pts[i].lat = None;
                pts[i].lon = None;
                removed[i] = true;
                points_removed += 1;
                continue;
            }
        }
        last_valid = Some((i, lat, lon, pts[i].elapsed_s));
    }

    // Pass 3: remove single-point detour spikes where d(prev,cur)+d(cur,next) > 3 * d(prev,next)
    let valid_indices: Vec<usize> = pts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            if p.lat.is_some() && p.lon.is_some() {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    if valid_indices.len() >= 3 {
        for w in valid_indices.windows(3) {
            let (ia, ib, ic) = (w[0], w[1], w[2]);
            let (Some(a_lat), Some(a_lon)) = (pts[ia].lat, pts[ia].lon) else {
                continue;
            };
            let (Some(b_lat), Some(b_lon)) = (pts[ib].lat, pts[ib].lon) else {
                continue;
            };
            let (Some(c_lat), Some(c_lon)) = (pts[ic].lat, pts[ic].lon) else {
                continue;
            };
            let d_ab = haversine_m(a_lat, a_lon, b_lat, b_lon);
            let d_bc = haversine_m(b_lat, b_lon, c_lat, c_lon);
            let d_ac = haversine_m(a_lat, a_lon, c_lat, c_lon);
            if d_ab > 30.0 && (d_ab + d_bc) > (3.0 * d_ac.max(1.0)) {
                pts[ib].lat = None;
                pts[ib].lon = None;
                removed[ib] = true;
                points_removed += 1;
            }
        }
    }

    // Pass 4: linearly interpolate short runs (<= 10 consecutive removed points)
    let mut points_interpolated = 0usize;
    let mut i = 0usize;
    while i < pts.len() {
        if !removed[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < pts.len() && removed[i] {
            i += 1;
        }
        let end = i; // exclusive
        let run_len = end - start;
        if run_len <= 10 && start > 0 && end < pts.len() {
            let (Some(a_lat), Some(a_lon)) = (pts[start - 1].lat, pts[start - 1].lon) else {
                continue;
            };
            let (Some(b_lat), Some(b_lon)) = (pts[end].lat, pts[end].lon) else {
                continue;
            };
            let t0 = pts[start - 1].elapsed_s;
            let t1 = pts[end].elapsed_s;
            let span = (t1 - t0).max(1e-6);
            for (k, pt) in pts.iter_mut().enumerate().take(end).skip(start) {
                let frac = ((pt.elapsed_s - t0) / span).clamp(0.0, 1.0);
                let _ = k;
                pt.lat = Some(a_lat + (b_lat - a_lat) * frac);
                pt.lon = Some(a_lon + (b_lon - a_lon) * frac);
                points_interpolated += 1;
            }
        }
    }

    // Pass 5: recompute cumulative distance, elevation gain/loss, avg speed, and splits
    let mut cum_dist = 0.0f64;
    let mut prev_pos: Option<(f64, f64)> = None;
    let mut prev_alt: Option<f64> = None;
    let mut ascent = 0.0f64;
    let mut descent = 0.0f64;

    for tp in &mut pts {
        if let (Some(lat), Some(lon)) = (tp.lat, tp.lon) {
            if let Some((plat, plon)) = prev_pos {
                cum_dist += haversine_m(plat, plon, lat, lon);
            }
            prev_pos = Some((lat, lon));
        }
        tp.distance_m = Some(cum_dist);
        if let Some(alt) = tp.altitude_m {
            if let Some(pa) = prev_alt {
                let da = alt - pa;
                if da > 0.0 {
                    ascent += da;
                } else {
                    descent -= da;
                }
            }
            prev_alt = Some(alt);
        }
    }

    let mut repaired = activity.clone();
    repaired.distance_m = cum_dist;
    repaired.avg_speed_mps = if activity.duration_ms > 0 && cum_dist > 0.0 {
        Some(cum_dist / (activity.duration_ms as f64 / 1000.0))
    } else {
        activity.avg_speed_mps
    };
    if prev_alt.is_some() {
        repaired.ascent_m = Some(ascent);
        repaired.descent_m = Some(descent);
    }
    repaired.splits_km = compute_splits(&pts, 1000.0);
    repaired.splits_mi = compute_splits(&pts, 1609.344);
    repaired.trackpoints = pts;

    let result = GpsRepairResult {
        points_removed,
        points_interpolated,
        old_distance_m,
        new_distance_m: cum_dist,
    };

    (repaired, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_activity(coords: Vec<(f64, f64, f64)>) -> ParsedActivity {
        let mut pts = Vec::new();
        for (elapsed_s, lat, lon) in coords {
            pts.push(TrackPoint {
                timestamp: None,
                elapsed_s,
                lat: Some(lat),
                lon: Some(lon),
                distance_m: None,
                speed_mps: None,
                altitude_m: Some(100.0),
                hr: Some(150),
                cadence: None,
            });
        }
        ParsedActivity {
            started_at: None,
            name: "Test Run".into(),
            sport: "running".into(),
            subsport: "generic".into(),
            duration_ms: 10_000,
            elapsed_ms: 10_000,
            distance_m: 30.0,
            avg_hr: Some(150),
            max_hr: Some(155),
            avg_speed_mps: Some(3.0),
            ascent_m: Some(0.0),
            descent_m: Some(0.0),
            calories: None,
            trackpoints: pts,
            laps: vec![],
            splits_km: vec![],
            splits_mi: vec![],
            step_compliance: vec![],
            has_workout: false,
        }
    }

    #[test]
    fn clean_track_reports_no_issues() {
        // ~3m/s north near 45.0, -64.5
        let coords = (0..11)
            .map(|i| (i as f64, 45.0 + (i as f64) * 0.000027, -64.5))
            .collect();
        let act = mk_activity(coords);
        let rep = detect_gps_anomalies(&act);
        assert!(!rep.has_issues, "unexpected issue: {}", rep.summary);
        assert_eq!(rep.spike_count, 0);
        assert_eq!(rep.null_island_count, 0);
        assert_eq!(rep.dropout_gaps, 0);
    }

    #[test]
    fn detects_and_repairs_null_island_and_spike() {
        let mut coords: Vec<(f64, f64, f64)> = (0..11)
            .map(|i| (i as f64, 45.0 + (i as f64) * 0.000027, -64.5))
            .collect();
        coords[3] = (3.0, 0.0, 0.0); // null island
        coords[6] = (6.0, 45.005, -64.5); // ~550m teleport spike
        let mut act = mk_activity(coords);
        act.distance_m = 1200.0;

        let rep = detect_gps_anomalies(&act);
        assert!(rep.has_issues);
        assert_eq!(rep.null_island_count, 1);
        assert!(rep.spike_count >= 1);

        let (repaired, res) = repair_activity_gps(&act);
        assert!(res.points_removed >= 2);
        assert!(res.points_interpolated >= 2);
        assert!(repaired.distance_m < 60.0);
        let post = detect_gps_anomalies(&repaired);
        assert!(!post.has_issues, "post-repair issue: {}", post.summary);
    }
}
