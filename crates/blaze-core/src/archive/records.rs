//! Personal Records & Best Efforts scanner over archived running trackpoints.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::fit::model::TrackPoint;
use crate::providers::is_smashrun_supported_sport;

/// Canonical distance best-effort targets in ascending order:
/// `(kind, label, distance_m, max_plausible_speed_mps)`.
/// Speed caps sit slightly above world-record pace so GPS glitches / bike rides
/// logged as runs cannot pollute PR boards.
pub const BEST_EFFORT_TARGETS: &[(&str, &str, f64, f64)] = &[
    ("1k", "1 km", 1_000.0, 7.2),        // min ~2:19
    ("1mi", "1 mi", 1_609.344, 6.9),     // min ~3:53
    ("5k", "5K", 5_000.0, 6.4),          // min ~13:01
    ("10k", "10K", 10_000.0, 6.0),       // min ~27:46
    ("half", "Half Marathon", 21_097.5, 5.8), // min ~1:00:37
    ("marathon", "Marathon", 42_195.0, 5.5),  // min ~2:07:51
];

pub fn effort_label_and_distance(kind: &str) -> Option<(&'static str, f64)> {
    BEST_EFFORT_TARGETS
        .iter()
        .find(|(k, _, _, _)| *k == kind)
        .map(|(_, label, dist, _)| (*label, *dist))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BestEffortCandidate {
    pub kind: String,
    pub distance_m: f64,
    pub duration_s: f64,
    pub start_tp_idx: usize,
    pub end_tp_idx: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonalRecordEntry {
    pub kind: String,
    pub label: String,
    pub activity_id: String,
    pub activity_name: String,
    pub started_at: Option<String>,
    /// Primary sortable value: duration_s for distance efforts, distance_m for longest_run, ascent_m for biggest_climb.
    pub value: f64,
    pub distance_m: Option<f64>,
    pub duration_s: Option<f64>,
    pub avg_speed_mps: Option<f64>,
    pub start_tp_idx: Option<usize>,
    pub end_tp_idx: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonalRecordBoard {
    pub efforts: Vec<PersonalRecordEntry>,
    pub longest_run: Option<PersonalRecordEntry>,
    pub biggest_climb: Option<PersonalRecordEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrBadge {
    pub kind: String,
    pub label: String,
    /// "all_time" or "year"
    pub scope: String,
    pub start_tp_idx: Option<usize>,
    pub end_tp_idx: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersonalRecordsSummary {
    pub year: i32,
    pub scanned_count: u32,
    pub all_time: PersonalRecordBoard,
    pub current_year: PersonalRecordBoard,
    pub activity_badges: BTreeMap<String, Vec<PrBadge>>,
}

struct DistPoint {
    tp_idx: usize,
    elapsed_s: f64,
    dist_m: f64,
}

/// Compute the fastest moving-window best efforts for each canonical distance target
/// in a single activity's trackpoint stream.
///
/// Rejects:
/// - Streams whose elapsed span is < 75% of `expected_duration_s` (e.g. smart-recorded
///   Smashrun streams whose `elapsed_s` was compressed to sample indices).
/// - Windows containing a GPS teleport spike (sudden large jump at impossible speed).
/// - Windows faster than each distance's `max_plausible_speed_mps`.
pub fn compute_activity_best_efforts(
    trackpoints: &[TrackPoint],
    sport: &str,
    expected_duration_s: Option<f64>,
) -> Vec<BestEffortCandidate> {
    if !is_smashrun_supported_sport(sport) || trackpoints.len() < 2 {
        return Vec::new();
    }

    let mut pts: Vec<DistPoint> = Vec::with_capacity(trackpoints.len());
    let mut last_dist = -1.0f64;
    let mut last_elapsed = -1.0f64;

    for (tp_idx, tp) in trackpoints.iter().enumerate() {
        let Some(d) = tp.distance_m else { continue };
        let e = tp.elapsed_s;
        if !d.is_finite() || !e.is_finite() || d < 0.0 || e < 0.0 {
            continue;
        }
        if !pts.is_empty() && (d < last_dist || e < last_elapsed) {
            continue;
        }
        last_dist = d;
        last_elapsed = e;
        pts.push(DistPoint {
            tp_idx,
            elapsed_s: e,
            dist_m: d,
        });
    }

    if pts.len() < 2 {
        return Vec::new();
    }

    let span_s = pts.last().unwrap().elapsed_s - pts[0].elapsed_s;
    if let Some(expected_s) = expected_duration_s {
        if expected_s > 60.0 && span_s < expected_s * 0.75 {
            return Vec::new();
        }
    }

    // Prefix count of GPS teleport / corrupted distance jumps so any window
    // spanning a bad step is skipped in O(1).
    let mut bad_prefix: Vec<usize> = Vec::with_capacity(pts.len());
    bad_prefix.push(0);
    for k in 1..pts.len() {
        let seg_dist = pts[k].dist_m - pts[k - 1].dist_m;
        let seg_dt = pts[k].elapsed_s - pts[k - 1].elapsed_s;
        let is_bad = (seg_dt == 0.0 && seg_dist > 25.0)
            || (seg_dt > 0.0 && seg_dist > 40.0 && seg_dist / seg_dt > 9.5)
            || (seg_dist > 150.0 && seg_dt <= 15.0);
        bad_prefix.push(bad_prefix[k - 1] + usize::from(is_bad));
    }

    let total_dist = pts.last().map(|p| p.dist_m - pts[0].dist_m).unwrap_or(0.0);

    let mut out = Vec::new();
    for &(kind, _label, target_m, max_speed_mps) in BEST_EFFORT_TARGETS {
        if total_dist < target_m {
            continue;
        }

        let mut best: Option<(f64, usize, usize)> = None;
        let mut j = 1usize;

        for i in 0..pts.len() {
            let start = &pts[i];
            let target_end_dist = start.dist_m + target_m;
            if j <= i {
                j = i + 1;
            }
            while j < pts.len() && pts[j].dist_m < target_end_dist {
                j += 1;
            }
            if j >= pts.len() {
                break;
            }
            if bad_prefix[j] > bad_prefix[i] {
                continue;
            }

            let prev = &pts[j - 1];
            let curr = &pts[j];
            let seg_dist = curr.dist_m - prev.dist_m;
            let end_elapsed = if seg_dist > 1e-6 {
                let frac = ((target_end_dist - prev.dist_m) / seg_dist).clamp(0.0, 1.0);
                prev.elapsed_s + frac * (curr.elapsed_s - prev.elapsed_s)
            } else {
                curr.elapsed_s
            };

            let dt = end_elapsed - start.elapsed_s;
            if dt <= 0.0 || !dt.is_finite() {
                continue;
            }
            let speed = target_m / dt;
            if speed > max_speed_mps {
                continue;
            }

            if best.is_none_or(|(best_dt, _, _)| dt < best_dt) {
                best = Some((dt, start.tp_idx, curr.tp_idx));
            }
        }

        if let Some((duration_s, start_tp_idx, end_tp_idx)) = best {
            out.push(BestEffortCandidate {
                kind: kind.to_string(),
                distance_m: target_m,
                duration_s,
                start_tp_idx,
                end_tp_idx,
            });
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_tp(elapsed_s: f64, distance_m: f64) -> TrackPoint {
        TrackPoint {
            timestamp: None,
            elapsed_s,
            lat: None,
            lon: None,
            distance_m: Some(distance_m),
            speed_mps: None,
            altitude_m: None,
            hr: None,
            cadence: None,
        }
    }

    #[test]
    fn constant_pace_6k_finds_exact_1k_1mi_5k() {
        // 4.0 m/s = 250 s/km (4:10/km) for 6000 m (1500 s).
        let tps: Vec<TrackPoint> = (0..=1500).map(|s| mk_tp(s as f64, s as f64 * 4.0)).collect();
        let efforts = compute_activity_best_efforts(&tps, "running", Some(1500.0));
        assert_eq!(efforts.len(), 3);

        let e1k = efforts.iter().find(|e| e.kind == "1k").unwrap();
        assert!((e1k.duration_s - 250.0).abs() < 1e-6);
        assert_eq!(e1k.start_tp_idx, 0);
        assert_eq!(e1k.end_tp_idx, 250);

        let e1mi = efforts.iter().find(|e| e.kind == "1mi").unwrap();
        assert!((e1mi.duration_s - 1609.344 / 4.0).abs() < 1e-3);

        let e5k = efforts.iter().find(|e| e.kind == "5k").unwrap();
        assert!((e5k.duration_s - 1250.0).abs() < 1e-6);
        assert_eq!(e5k.end_tp_idx, 1250);
    }

    #[test]
    fn negative_split_selects_faster_window() {
        // First 1 km at 2.5 m/s (400 s), next 1 km at 5.0 m/s (200 s).
        let mut tps = Vec::new();
        for s in 0..=400 {
            tps.push(mk_tp(s as f64, s as f64 * 2.5));
        }
        for s in 1..=200 {
            tps.push(mk_tp((400 + s) as f64, 1000.0 + s as f64 * 5.0));
        }
        let efforts = compute_activity_best_efforts(&tps, "trail_running", Some(600.0));
        let e1k = efforts.iter().find(|e| e.kind == "1k").unwrap();
        assert!((e1k.duration_s - 200.0).abs() < 1e-6);
        assert_eq!(e1k.start_tp_idx, 400);
        assert_eq!(e1k.end_tp_idx, 600);
    }

    #[test]
    fn rejects_compressed_smashrun_timestamps() {
        // 875 samples covering 6021 m with elapsed_s = 0..874, while activity duration was 2751 s.
        let tps: Vec<TrackPoint> = (0..875).map(|s| mk_tp(s as f64, s as f64 * 6.88)).collect();
        let efforts = compute_activity_best_efforts(&tps, "running", Some(2751.6));
        assert!(efforts.is_empty());
    }

    #[test]
    fn rejects_gps_teleport_spikes() {
        // Instant 1500 m jump in 10 s (150 m/s) -> must be ignored.
        let tps = vec![
            mk_tp(0.0, 0.0),
            mk_tp(10.0, 1500.0),
            mk_tp(20.0, 1510.0),
        ];
        let efforts = compute_activity_best_efforts(&tps, "running", None);
        assert!(efforts.is_empty());
    }

    #[test]
    fn skips_non_running_and_short_runs() {
        let tps: Vec<TrackPoint> = (0..=500).map(|s| mk_tp(s as f64, s as f64 * 5.0)).collect();
        assert!(compute_activity_best_efforts(&tps, "cycling", None).is_empty());

        let short: Vec<TrackPoint> = (0..=200).map(|s| mk_tp(s as f64, s as f64 * 4.0)).collect();
        assert!(compute_activity_best_efforts(&short, "running", None).is_empty());
    }
}
