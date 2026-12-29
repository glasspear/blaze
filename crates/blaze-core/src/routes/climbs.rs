//! Automatic climb detection for trail and road routes.

use serde::{Deserialize, Serialize};

use crate::routes::model::RoutePoint;

pub const MAX_CLIMBS: usize = 32;
pub const MIN_CLIMB_GAIN_M: f64 = 30.0;
pub const MIN_CLIMB_LEN_M: f64 = 250.0;
pub const MIN_CLIMB_AVG_GRADE_PCT: f64 = 3.0;
const SMOOTH_HALF_WINDOW_M: f64 = 15.0;
const MAX_BENCH_LEN_M: f64 = 120.0;
const MAX_BENCH_DROP_M: f64 = 15.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetectedClimb {
    pub start_idx: u16,
    pub end_idx: u16,
    pub start_dist_m: f64,
    pub end_dist_m: f64,
    pub gain_m: u16,
    pub avg_grade_pct: f64,
}

/// Smooth point elevations using a distance-based moving average (`+-15 m`).
pub fn smooth_elevations(points: &[RoutePoint]) -> Vec<Option<f64>> {
    let n = points.len();
    let mut out = vec![None; n];
    let mut lo = 0usize;
    let mut hi = 0usize;
    for i in 0..n {
        if points[i].ele_m.is_none() {
            continue;
        }
        let d = points[i].cum_dist_m;
        while lo < i && d - points[lo].cum_dist_m > SMOOTH_HALF_WINDOW_M {
            lo += 1;
        }
        if hi < i {
            hi = i;
        }
        while hi + 1 < n && points[hi + 1].cum_dist_m - d <= SMOOTH_HALF_WINDOW_M {
            hi += 1;
        }
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for pt in &points[lo..=hi] {
            if let Some(e) = pt.ele_m {
                sum += e;
                cnt += 1;
            }
        }
        if cnt > 0 {
            out[i] = Some(sum / cnt as f64);
        }
    }
    out
}

/// Detect sustained climbs (`>=30 m` gain, `>=250 m` length, `>=3.0%` avg grade).
/// Brief flat benches or dips (`<120 m` and `<15 m` descent) are merged into one climb.
pub fn detect_climbs(points: &[RoutePoint]) -> Vec<DetectedClimb> {
    if points.len() < 2 {
        return Vec::new();
    }
    let smooth = smooth_elevations(points);
    if smooth.iter().filter(|e| e.is_some()).count() < 2 {
        return Vec::new();
    }

    let mut climbs: Vec<DetectedClimb> = Vec::new();
    let mut in_climb = false;
    let mut start_idx = 0usize;
    let mut peak_idx = 0usize;
    let mut peak_ele = 0.0;
    let mut prev_idx: Option<usize> = None;

    let finalize = |s_idx: usize, e_idx: usize, out: &mut Vec<DetectedClimb>| {
        if out.len() >= MAX_CLIMBS || e_idx <= s_idx {
            return;
        }
        let dist_m = points[e_idx].cum_dist_m - points[s_idx].cum_dist_m;
        if dist_m < MIN_CLIMB_LEN_M {
            return;
        }
        let mut gain = 0.0;
        let mut last_e: Option<f64> = None;
        for e in smooth[s_idx..=e_idx].iter().flatten() {
            if let Some(le) = last_e {
                let d = *e - le;
                if d > 0.0 {
                    gain += d;
                }
            }
            last_e = Some(*e);
        }
        if gain < MIN_CLIMB_GAIN_M {
            return;
        }
        let net_gain = match (smooth[s_idx], smooth[e_idx]) {
            (Some(a), Some(b)) => (b - a).max(0.0),
            _ => gain,
        };
        let used_gain = net_gain.max(gain * 0.85);
        let avg_grade_pct = (used_gain / dist_m) * 100.0;
        if avg_grade_pct < MIN_CLIMB_AVG_GRADE_PCT {
            return;
        }
        out.push(DetectedClimb {
            start_idx: s_idx.min(u16::MAX as usize) as u16,
            end_idx: e_idx.min(u16::MAX as usize) as u16,
            start_dist_m: points[s_idx].cum_dist_m,
            end_dist_m: points[e_idx].cum_dist_m,
            gain_m: used_gain.round().clamp(1.0, u16::MAX as f64) as u16,
            avg_grade_pct: (avg_grade_pct * 10.0).round() / 10.0,
        });
    };

    for (i, ele_opt) in smooth.iter().enumerate() {
        let Some(e) = *ele_opt else {
            continue;
        };
        let Some(pi) = prev_idx else {
            prev_idx = Some(i);
            continue;
        };
        let pe = smooth[pi].unwrap_or(e);
        let de = e - pe;

        if !in_climb {
            if de > 0.0 {
                in_climb = true;
                start_idx = pi;
                peak_idx = i;
                peak_ele = e;
            }
        } else if e >= peak_ele {
            peak_idx = i;
            peak_ele = e;
        } else {
            let bench_len = points[i].cum_dist_m - points[peak_idx].cum_dist_m;
            let bench_drop = peak_ele - e;
            if bench_len > MAX_BENCH_LEN_M || bench_drop > MAX_BENCH_DROP_M {
                finalize(start_idx, peak_idx, &mut climbs);
                in_climb = false;
            }
        }
        prev_idx = Some(i);
    }

    if in_climb {
        finalize(start_idx, peak_idx, &mut climbs);
    }

    climbs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_points(profile: &[(f64, f64)]) -> Vec<RoutePoint> {
        profile
            .iter()
            .map(|&(d, e)| RoutePoint {
                lat: 45.0 + d / 111_320.0,
                lon: -64.5,
                ele_m: Some(e),
                cum_dist_m: d,
            })
            .collect()
    }

    #[test]
    fn flat_route_has_no_climbs() {
        let pts = mk_points(
            &(0..=40)
                .map(|i| (i as f64 * 50.0, 100.0))
                .collect::<Vec<_>>(),
        );
        assert!(detect_climbs(&pts).is_empty());
    }

    #[test]
    fn detects_single_sustained_climb() {
        let mut prof = Vec::new();
        for i in 0..=30 {
            let d = i as f64 * 50.0;
            let e = if d < 200.0 {
                100.0
            } else if d <= 1200.0 {
                100.0 + (d - 200.0) * 0.08
            } else {
                180.0 - (d - 1200.0) * 0.05
            };
            prof.push((d, e));
        }
        let pts = mk_points(&prof);
        let climbs = detect_climbs(&pts);
        assert_eq!(climbs.len(), 1);
        assert!(climbs[0].gain_m >= 65 && climbs[0].gain_m <= 85);
        assert!(climbs[0].avg_grade_pct >= 6.0);
    }

    #[test]
    fn detects_two_separate_climbs_and_merges_short_bench() {
        let mut prof = Vec::new();
        for i in 0..=60 {
            let d = i as f64 * 50.0;
            let e = if d <= 600.0 {
                100.0 + d * 0.08
            } else if d <= 680.0 {
                148.0 - (d - 600.0) * 0.05 // short bench (<120m, <15m drop) -> merged
            } else if d <= 1100.0 {
                144.0 + (d - 680.0) * 0.08
            } else if d <= 1900.0 {
                177.6 - (d - 1100.0) * 0.07 // real descent -> splits climbs
            } else if d <= 2700.0 {
                121.6 + (d - 1900.0) * 0.07
            } else {
                177.6 - (d - 2700.0) * 0.06
            };
            prof.push((d, e));
        }
        let pts = mk_points(&prof);
        let climbs = detect_climbs(&pts);
        assert_eq!(climbs.len(), 2);
        assert!(climbs[0].gain_m >= 65);
        assert!(climbs[1].gain_m >= 45);
    }
}
