//! Automatic turn cue synthesis for plain GPX/TCX routes without CoursePoints.

use crate::fit::activity_reader::haversine_m;
use crate::routes::model::{
    sanitize_ascii, OsmRoadClass, OsmRoadSegment, RouteCue, RoutePoint, TurnType,
};

const LOOKBACK_M: f64 = 20.0;
const MIN_TURN_ANGLE_DEG: f64 = 30.0;
const MIN_CUE_SPACING_M: f64 = 30.0;
const MAX_SYNTH_CUES: usize = 250;
const ROAD_MATCH_MAX_M: f64 = 25.0;
const ROAD_MATCH_MAX_ANGLE_DEG: f64 = 35.0;

/// Synthesize turn cues along a route polyline using smoothed heading changes
/// and optional nearby named OSM road segments.
pub fn synthesize_turn_cues(points: &[RoutePoint], osm_roads: &[OsmRoadSegment]) -> Vec<RouteCue> {
    if points.len() < 2 {
        return Vec::new();
    }

    let mut candidates: Vec<(usize, f64, TurnType, f64)> = Vec::new();
    // Compute signed heading delta at each interior vertex.
    for i in 1..(points.len() - 1) {
        let back_idx = find_lookback_index(points, i, LOOKBACK_M);
        let fwd_idx = find_lookahead_index(points, i, LOOKBACK_M);
        if back_idx == i || fwd_idx == i {
            continue;
        }
        let in_bearing = bearing_deg(&points[back_idx], &points[i]);
        let out_bearing = bearing_deg(&points[i], &points[fwd_idx]);
        let delta = signed_angle_diff_deg(in_bearing, out_bearing);
        let abs_delta = delta.abs();
        if abs_delta >= MIN_TURN_ANGLE_DEG {
            let turn_type = classify_turn_angle(delta);
            candidates.push((i, abs_delta, turn_type, out_bearing));
        }
    }

    // Keep local maxima separated by at least MIN_CUE_SPACING_M.
    let mut picked: Vec<(usize, f64, TurnType, f64)> = Vec::new();
    for cand in candidates {
        let cand_dist = points[cand.0].cum_dist_m;
        if let Some(last) = picked.last_mut() {
            let last_dist = points[last.0].cum_dist_m;
            if cand_dist - last_dist < MIN_CUE_SPACING_M {
                if cand.1 > last.1 {
                    *last = cand;
                }
                continue;
            }
        }
        picked.push(cand);
    }

    // Cap total cues (keeping room for Finish).
    if picked.len() > MAX_SYNTH_CUES {
        picked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        picked.truncate(MAX_SYNTH_CUES);
        picked.sort_by_key(|c| c.0);
    }

    let mut cues: Vec<RouteCue> = Vec::with_capacity(picked.len() + 1);
    for (idx, _abs_delta, turn_type, out_bearing) in picked {
        let pt = &points[idx];
        let matched_name = match_outgoing_road_name(pt.lat, pt.lon, out_bearing, osm_roads);
        let prompt = match matched_name {
            Some(ref name) => {
                let prefix = match turn_type {
                    TurnType::Left => "Turn left onto",
                    TurnType::SlightLeft => "Slight left onto",
                    TurnType::SharpLeft => "Sharp left onto",
                    TurnType::Right => "Turn right onto",
                    TurnType::SlightRight => "Slight right onto",
                    TurnType::SharpRight => "Sharp right onto",
                    TurnType::UTurn => "U-turn onto",
                    _ => "Onto",
                };
                sanitize_ascii(&format!("{prefix} {name}"), 47)
            }
            None => turn_type.short_label().to_string(),
        };
        cues.push(RouteCue {
            dist_m: pt.cum_dist_m,
            lat: pt.lat,
            lon: pt.lon,
            track_idx: idx,
            turn_type,
            text: prompt,
            from_course_point: false,
        });
    }

    // Append Finish cue at the final trackpoint.
    let last_idx = points.len() - 1;
    let last = &points[last_idx];
    cues.push(RouteCue {
        dist_m: last.cum_dist_m,
        lat: last.lat,
        lon: last.lon,
        track_idx: last_idx,
        turn_type: TurnType::Finish,
        text: "Finish".to_string(),
        from_course_point: false,
    });

    cues
}

fn find_lookback_index(points: &[RoutePoint], idx: usize, dist_m: f64) -> usize {
    let target = points[idx].cum_dist_m - dist_m;
    let mut i = idx;
    while i > 0 && points[i].cum_dist_m > target {
        i -= 1;
    }
    i
}

fn find_lookahead_index(points: &[RoutePoint], idx: usize, dist_m: f64) -> usize {
    let target = points[idx].cum_dist_m + dist_m;
    let mut i = idx;
    while i + 1 < points.len() && points[i].cum_dist_m < target {
        i += 1;
    }
    i
}

/// Bearing in degrees `[0, 360)` from `a` to `b` (0=North, 90=East).
fn bearing_deg(a: &RoutePoint, b: &RoutePoint) -> f64 {
    bearing_latlon(a.lat, a.lon, b.lat, b.lon)
}

fn bearing_latlon(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let cos_lat = ((lat1 + lat2) * 0.5).to_radians().cos().max(0.01);
    let dx = (lon2 - lon1) * cos_lat;
    let dy = lat2 - lat1;
    dx.atan2(dy).to_degrees().rem_euclid(360.0)
}

/// Signed angle delta `(-180, 180]`: positive = turning right (clockwise), negative = left.
fn signed_angle_diff_deg(from_deg: f64, to_deg: f64) -> f64 {
    let mut d = (to_deg - from_deg) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    d
}

fn classify_turn_angle(signed_delta_deg: f64) -> TurnType {
    let a = signed_delta_deg.abs();
    if a > 155.0 {
        TurnType::UTurn
    } else if signed_delta_deg < 0.0 {
        if a < 60.0 {
            TurnType::SlightLeft
        } else if a <= 125.0 {
            TurnType::Left
        } else {
            TurnType::SharpLeft
        }
    } else if a < 60.0 {
        TurnType::SlightRight
    } else if a <= 125.0 {
        TurnType::Right
    } else {
        TurnType::SharpRight
    }
}

fn match_outgoing_road_name(
    lat: f64,
    lon: f64,
    out_bearing: f64,
    roads: &[OsmRoadSegment],
) -> Option<String> {
    let mut best_score = f64::MAX;
    let mut best_name: Option<String> = None;

    for seg in roads {
        if seg.class == OsmRoadClass::Waterway {
            continue;
        }
        let Some(ref raw_name) = seg.name else {
            continue;
        };
        let clean = sanitize_ascii(raw_name, 30);
        if clean.is_empty() {
            continue;
        }
        for pair in seg.points.windows(2) {
            let (lat1, lon1) = pair[0];
            let (lat2, lon2) = pair[1];
            let d1 = haversine_m(lat, lon, lat1, lon1);
            let d2 = haversine_m(lat, lon, lat2, lon2);
            let d = d1.min(d2);
            if d > ROAD_MATCH_MAX_M {
                continue;
            }
            let seg_b = bearing_latlon(lat1, lon1, lat2, lon2);
            let diff_fwd = signed_angle_diff_deg(out_bearing, seg_b).abs();
            let diff_rev = signed_angle_diff_deg(out_bearing, (seg_b + 180.0) % 360.0).abs();
            let angle_diff = diff_fwd.min(diff_rev);
            if angle_diff <= ROAD_MATCH_MAX_ANGLE_DEG {
                let score = d + angle_diff * 0.5;
                if score < best_score {
                    best_score = score;
                    best_name = Some(clean.clone());
                }
            }
        }
    }

    best_name
}
