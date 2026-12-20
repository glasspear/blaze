//! RunGo TCX (`<Courses><Course>`) and GPX 1.1 route parser with Douglas-Peucker simplification.

use std::collections::BTreeSet;

use quick_xml::events::Event;
use quick_xml::Reader;

use crate::error::{BlazeError, Result};
use crate::fit::activity_reader::haversine_m;
use crate::routes::model::{sanitize_ascii, ParsedRoute, RouteCue, RoutePoint, TurnType};

pub const MAX_ROUTE_POINTS: usize = 4000;
const SIMPLIFY_TOLERANCE_M: f64 = 3.0;
const ELE_HYSTERESIS_M: f64 = 3.0;
const WAYPOINT_SNAP_MAX_M: f64 = 40.0;

#[derive(Debug, Clone)]
struct RawPoint {
    lat: f64,
    lon: f64,
    ele_m: Option<f64>,
}

#[derive(Debug, Clone)]
struct RawCue {
    lat: f64,
    lon: f64,
    name: String,
    notes: String,
    point_type: String,
}

/// Parse a RunGo TCX or GPX 1.1 file into a simplified `ParsedRoute`.
pub fn parse_route_file(file_name: &str, bytes: &[u8]) -> Result<ParsedRoute> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| BlazeError::Xml(format!("Route file is not valid UTF-8: {e}")))?;
    let lower = file_name.to_lowercase();
    let is_gpx = lower.ends_with(".gpx") || text.contains("<gpx");
    let is_tcx = lower.ends_with(".tcx")
        || text.contains("<TrainingCenterDatabase")
        || text.contains("<Course");

    let (name, source_format, raw_pts, raw_cues) = if is_gpx && !is_tcx {
        parse_gpx_raw(text)?
    } else if is_tcx {
        parse_tcx_raw(text)?
    } else {
        return Err(BlazeError::Xml(format!(
            "Unsupported route file format for '{file_name}'. Expected .tcx or .gpx."
        )));
    };

    if raw_pts.len() < 2 {
        return Err(BlazeError::Xml(
            "Route file contains fewer than 2 valid GPS trackpoints.".to_string(),
        ));
    }

    let fallback_name = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .trim_end_matches('.')
        .to_string();
    let stem = fallback_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(&fallback_name);
    let clean_name = {
        let candidate = sanitize_ascii(&name, 48);
        if candidate.is_empty() {
            let s = sanitize_ascii(stem, 48);
            if s.is_empty() {
                "Imported Route".to_string()
            } else {
                s
            }
        } else {
            candidate
        }
    };

    // Build full cumulative distances before snapping cues.
    let mut full_pts = build_route_points(&raw_pts);
    let total_dist_m = full_pts.last().map(|p| p.cum_dist_m).unwrap_or(0.0);
    let (ascent_m, descent_m) = compute_elevation_gain_loss(&full_pts);

    // Snap CoursePoints / waypoints monotonically along the full route.
    let mut snapped_cues: Vec<(usize, RouteCue)> = Vec::new();
    let mut pinned: BTreeSet<usize> = BTreeSet::new();
    pinned.insert(0);
    pinned.insert(full_pts.len() - 1);

    let mut search_from = 0usize;
    let is_course_point_source = source_format == "tcx";
    for rc in &raw_cues {
        let turn_type = map_point_type(&rc.point_type, &rc.name, &rc.notes);
        let best = if is_course_point_source {
            snap_monotonic(&full_pts, rc.lat, rc.lon, search_from)
        } else {
            snap_within_radius(&full_pts, rc.lat, rc.lon, WAYPOINT_SNAP_MAX_M)
        };
        let Some((idx, _dist_off)) = best else {
            continue;
        };
        if is_course_point_source {
            search_from = idx;
        }
        let raw_text = if !rc.notes.trim().is_empty() {
            rc.notes.trim()
        } else if !rc.name.trim().is_empty() {
            rc.name.trim()
        } else {
            turn_type.short_label()
        };
        let text_clean = {
            let s = sanitize_ascii(raw_text, 47);
            if s.is_empty() {
                turn_type.short_label().to_string()
            } else {
                s
            }
        };
        let pt = &full_pts[idx];
        pinned.insert(idx);
        snapped_cues.push((
            idx,
            RouteCue {
                dist_m: pt.cum_dist_m,
                lat: pt.lat,
                lon: pt.lon,
                track_idx: idx,
                turn_type,
                text: text_clean,
                from_course_point: is_course_point_source,
            },
        ));
    }

    // Douglas-Peucker simplify while keeping pinned cue indices intact.
    let mut keep_indices = douglas_peucker_pinned(&full_pts, SIMPLIFY_TOLERANCE_M, &pinned);
    if keep_indices.len() > MAX_ROUTE_POINTS {
        // Increase tolerance progressively until within watch cap.
        let mut tol = SIMPLIFY_TOLERANCE_M * 1.6;
        while keep_indices.len() > MAX_ROUTE_POINTS && tol <= 120.0 {
            keep_indices = douglas_peucker_pinned(&full_pts, tol, &pinned);
            tol *= 1.5;
        }
        if keep_indices.len() > MAX_ROUTE_POINTS {
            keep_indices = downsample_indices(&keep_indices, MAX_ROUTE_POINTS, &pinned);
        }
    }

    // Remap trackpoints and cue indices.
    let mut idx_map = vec![0usize; full_pts.len()];
    let mut simplified_pts = Vec::with_capacity(keep_indices.len());
    for (new_idx, old_idx) in keep_indices.iter().copied().enumerate() {
        idx_map[old_idx] = new_idx;
        let pt = full_pts.get(old_idx).cloned().unwrap_or(RoutePoint {
            lat: 0.0,
            lon: 0.0,
            ele_m: None,
            cum_dist_m: 0.0,
        });
        simplified_pts.push(pt);
    }

    // Recompute cumulative distances lightly only if empty (preserve original accuracy otherwise).
    if simplified_pts.is_empty() {
        simplified_pts = std::mem::take(&mut full_pts);
    }

    let mut cues: Vec<RouteCue> = snapped_cues
        .into_iter()
        .map(|(old_idx, mut cue)| {
            let new_idx = idx_map[old_idx].min(simplified_pts.len().saturating_sub(1));
            cue.track_idx = new_idx;
            cue.dist_m = simplified_pts[new_idx].cum_dist_m;
            cue.lat = simplified_pts[new_idx].lat;
            cue.lon = simplified_pts[new_idx].lon;
            cue
        })
        .collect();
    cues.sort_by_key(|a| a.track_idx);

    let has_course_points = is_course_point_source && !cues.is_empty();

    Ok(ParsedRoute {
        name: clean_name,
        source_format: source_format.to_string(),
        distance_m: total_dist_m,
        ascent_m,
        descent_m,
        has_course_points,
        points: simplified_pts,
        cues,
    })
}

fn parse_tcx_raw(xml: &str) -> Result<(String, &'static str, Vec<RawPoint>, Vec<RawCue>)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut course_name = String::new();
    let mut pts: Vec<RawPoint> = Vec::new();
    let mut cues: Vec<RawCue> = Vec::new();

    let mut cur_lat: Option<f64> = None;
    let mut cur_lon: Option<f64> = None;
    let mut cur_ele: Option<f64> = None;
    let mut cur_cp_name = String::new();
    let mut cur_cp_notes = String::new();
    let mut cur_cp_type = String::new();
    let mut in_course_point = false;
    let mut in_trackpoint = false;
    let mut in_position = false;
    let mut saw_course_name = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = local_name(e.name().as_ref());
                match tag.as_str() {
                    "CoursePoint" => {
                        in_course_point = true;
                        cur_lat = None;
                        cur_lon = None;
                        cur_cp_name.clear();
                        cur_cp_notes.clear();
                        cur_cp_type.clear();
                    }
                    "Trackpoint" => {
                        in_trackpoint = true;
                        cur_lat = None;
                        cur_lon = None;
                        cur_ele = None;
                    }
                    "Position" => in_position = true,
                    _ => {}
                }
                stack.push(tag);
            }
            Ok(Event::Text(t)) => {
                let text = t.xml10_content().trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let Some(top) = stack.last() else {
                    continue;
                };
                if in_course_point {
                    match top.as_str() {
                        "Name" => cur_cp_name = text,
                        "Notes" => cur_cp_notes = text,
                        "PointType" => cur_cp_type = text,
                        "LatitudeDegrees" if in_position => cur_lat = text.parse().ok(),
                        "LongitudeDegrees" if in_position => cur_lon = text.parse().ok(),
                        _ => {}
                    }
                } else if in_trackpoint {
                    match top.as_str() {
                        "LatitudeDegrees" if in_position => cur_lat = text.parse().ok(),
                        "LongitudeDegrees" if in_position => cur_lon = text.parse().ok(),
                        "AltitudeMeters" => cur_ele = text.parse().ok(),
                        _ => {}
                    }
                } else if top == "Name" && !saw_course_name {
                    course_name = text;
                    saw_course_name = true;
                }
            }
            Ok(Event::End(e)) => {
                let tag = local_name(e.name().as_ref());
                match tag.as_str() {
                    "Position" => in_position = false,
                    "Trackpoint" => {
                        if in_trackpoint {
                            if let (Some(lat), Some(lon)) = (cur_lat, cur_lon) {
                                if lat.is_finite() && lon.is_finite() {
                                    pts.push(RawPoint {
                                        lat,
                                        lon,
                                        ele_m: cur_ele.filter(|v| v.is_finite()),
                                    });
                                }
                            }
                        }
                        in_trackpoint = false;
                    }
                    "CoursePoint" => {
                        if in_course_point {
                            if let (Some(lat), Some(lon)) = (cur_lat, cur_lon) {
                                if lat.is_finite() && lon.is_finite() {
                                    cues.push(RawCue {
                                        lat,
                                        lon,
                                        name: std::mem::take(&mut cur_cp_name),
                                        notes: std::mem::take(&mut cur_cp_notes),
                                        point_type: std::mem::take(&mut cur_cp_type),
                                    });
                                }
                            }
                        }
                        in_course_point = false;
                    }
                    _ => {}
                }
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BlazeError::Xml(format!("TCX parse error: {e}"))),
            _ => {}
        }
        buf.clear();
    }

    Ok((course_name, "tcx", pts, cues))
}

fn parse_gpx_raw(xml: &str) -> Result<(String, &'static str, Vec<RawPoint>, Vec<RawCue>)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut route_name = String::new();
    let mut pts: Vec<RawPoint> = Vec::new();
    let mut cues: Vec<RawCue> = Vec::new();

    let mut in_pt = false;
    let mut in_wpt = false;
    let mut cur_lat: Option<f64> = None;
    let mut cur_lon: Option<f64> = None;
    let mut cur_ele: Option<f64> = None;
    let mut cur_wpt_name = String::new();
    let mut cur_wpt_desc = String::new();
    let mut cur_wpt_sym = String::new();
    let mut saw_route_name = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = local_name(e.name().as_ref());
                if tag == "trkpt" || tag == "rtept" {
                    in_pt = true;
                    cur_ele = None;
                    let (lat, lon) = parse_lat_lon_attrs(&e);
                    cur_lat = lat;
                    cur_lon = lon;
                } else if tag == "wpt" {
                    in_wpt = true;
                    cur_wpt_name.clear();
                    cur_wpt_desc.clear();
                    cur_wpt_sym.clear();
                    let (lat, lon) = parse_lat_lon_attrs(&e);
                    cur_lat = lat;
                    cur_lon = lon;
                }
                stack.push(tag);
            }
            Ok(Event::Empty(e)) => {
                let tag = local_name(e.name().as_ref());
                if tag == "trkpt" || tag == "rtept" {
                    let (lat, lon) = parse_lat_lon_attrs(&e);
                    if let (Some(lat), Some(lon)) = (lat, lon) {
                        if lat.is_finite() && lon.is_finite() {
                            pts.push(RawPoint {
                                lat,
                                lon,
                                ele_m: None,
                            });
                        }
                    }
                }
            }
            Ok(Event::Text(t)) => {
                let text = t.xml10_content().trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let Some(top) = stack.last() else {
                    continue;
                };
                if in_pt && top == "ele" {
                    cur_ele = text.parse().ok();
                } else if in_wpt {
                    match top.as_str() {
                        "name" => cur_wpt_name = text,
                        "desc" | "cmt" if cur_wpt_desc.is_empty() => cur_wpt_desc = text,
                        "sym" | "type" => cur_wpt_sym = text,
                        _ => {}
                    }
                } else if top == "name" && !saw_route_name {
                    route_name = text;
                    saw_route_name = true;
                }
            }
            Ok(Event::End(e)) => {
                let tag = local_name(e.name().as_ref());
                if (tag == "trkpt" || tag == "rtept") && in_pt {
                    if let (Some(lat), Some(lon)) = (cur_lat, cur_lon) {
                        if lat.is_finite() && lon.is_finite() {
                            pts.push(RawPoint {
                                lat,
                                lon,
                                ele_m: cur_ele.filter(|v| v.is_finite()),
                            });
                        }
                    }
                    in_pt = false;
                } else if tag == "wpt" && in_wpt {
                    if let (Some(lat), Some(lon)) = (cur_lat, cur_lon) {
                        if lat.is_finite() && lon.is_finite() {
                            cues.push(RawCue {
                                lat,
                                lon,
                                name: std::mem::take(&mut cur_wpt_name),
                                notes: std::mem::take(&mut cur_wpt_desc),
                                point_type: std::mem::take(&mut cur_wpt_sym),
                            });
                        }
                    }
                    in_wpt = false;
                }
                stack.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BlazeError::Xml(format!("GPX parse error: {e}"))),
            _ => {}
        }
        buf.clear();
    }

    Ok((route_name, "gpx", pts, cues))
}

fn parse_lat_lon_attrs(e: &quick_xml::events::BytesStart<'_>) -> (Option<f64>, Option<f64>) {
    let mut lat = None;
    let mut lon = None;
    for attr in e.attributes().flatten() {
        let key = local_name(attr.key.as_ref());
        let val = attr.value.as_ref();
        if key == "lat" {
            lat = val.trim().parse().ok();
        } else if key == "lon" {
            lon = val.trim().parse().ok();
        }
    }
    (lat, lon)
}

fn local_name(raw: &str) -> String {
    raw.rsplit(':').next().unwrap_or(raw).to_string()
}

fn map_point_type(point_type: &str, name: &str, notes: &str) -> TurnType {
    let pt = point_type.trim().to_lowercase();
    match pt.as_str() {
        "left" => return TurnType::Left,
        "right" => return TurnType::Right,
        "straight" => return TurnType::Straight,
        "slight left" | "slightleft" => return TurnType::SlightLeft,
        "slight right" | "slightright" => return TurnType::SlightRight,
        "sharp left" | "sharpleft" => return TurnType::SharpLeft,
        "sharp right" | "sharpright" => return TurnType::SharpRight,
        "u-turn" | "uturn" | "u turn" => return TurnType::UTurn,
        "summit" => return TurnType::Summit,
        "water" => return TurnType::Water,
        "finish" | "end" => return TurnType::Finish,
        _ => {}
    }

    let combined = format!("{} {}", name.to_lowercase(), notes.to_lowercase());
    if combined.contains("u-turn") || combined.contains("u turn") {
        TurnType::UTurn
    } else if combined.contains("sharp left") {
        TurnType::SharpLeft
    } else if combined.contains("slight left") || combined.contains("keep left") {
        TurnType::SlightLeft
    } else if combined.contains("turn left") || combined.starts_with("left ") {
        TurnType::Left
    } else if combined.contains("sharp right") {
        TurnType::SharpRight
    } else if combined.contains("slight right") || combined.contains("keep right") {
        TurnType::SlightRight
    } else if combined.contains("turn right") || combined.starts_with("right ") {
        TurnType::Right
    } else if combined.contains("water") || combined.contains("fountain") {
        TurnType::Water
    } else if combined.contains("summit") || combined.contains("peak") {
        TurnType::Summit
    } else if combined.contains("finish") {
        TurnType::Finish
    } else {
        TurnType::Info
    }
}

fn build_route_points(raw: &[RawPoint]) -> Vec<RoutePoint> {
    let mut out = Vec::with_capacity(raw.len());
    let mut cum = 0.0;
    for (i, p) in raw.iter().enumerate() {
        if i > 0 {
            let prev = &raw[i - 1];
            cum += haversine_m(prev.lat, prev.lon, p.lat, p.lon);
        }
        out.push(RoutePoint {
            lat: p.lat,
            lon: p.lon,
            ele_m: p.ele_m,
            cum_dist_m: cum,
        });
    }
    out
}

fn compute_elevation_gain_loss(pts: &[RoutePoint]) -> (f64, f64) {
    let mut ascent = 0.0;
    let mut descent = 0.0;
    let mut last_ref: Option<f64> = None;

    for p in pts {
        let Some(ele) = p.ele_m else {
            continue;
        };
        if let Some(prev) = last_ref {
            let delta = ele - prev;
            if delta >= ELE_HYSTERESIS_M {
                ascent += delta;
                last_ref = Some(ele);
            } else if delta <= -ELE_HYSTERESIS_M {
                descent += -delta;
                last_ref = Some(ele);
            }
        } else {
            last_ref = Some(ele);
        }
    }

    (ascent, descent)
}

fn snap_monotonic(
    pts: &[RoutePoint],
    lat: f64,
    lon: f64,
    start_idx: usize,
) -> Option<(usize, f64)> {
    if pts.is_empty() {
        return None;
    }
    let from = start_idx.min(pts.len() - 1);
    let mut best_idx = from;
    let mut best_dist = f64::MAX;

    // First look in a local window ahead so out-and-back / loop overlaps snap cleanly
    // in forward order; widen to the remainder if nothing close is found.
    let window_end = (from + 250).min(pts.len());
    for (i, p) in pts.iter().enumerate().take(window_end).skip(from) {
        let d = haversine_m(lat, lon, p.lat, p.lon);
        if d < best_dist {
            best_dist = d;
            best_idx = i;
        }
    }

    if best_dist > 50.0 {
        for (i, p) in pts.iter().enumerate().skip(from) {
            let d = haversine_m(lat, lon, p.lat, p.lon);
            if d < best_dist {
                best_dist = d;
                best_idx = i;
            }
        }
    }

    Some((best_idx, best_dist))
}

fn snap_within_radius(pts: &[RoutePoint], lat: f64, lon: f64, max_m: f64) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (i, p) in pts.iter().enumerate() {
        let d = haversine_m(lat, lon, p.lat, p.lon);
        if d <= max_m && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((i, d));
        }
    }
    best
}

fn perpendicular_distance_m(p: &RoutePoint, a: &RoutePoint, b: &RoutePoint) -> f64 {
    let cos_lat = ((a.lat + b.lat) * 0.5).to_radians().cos().max(0.01);
    let m_per_deg = 111_319.490_8;
    let ax = a.lon * m_per_deg * cos_lat;
    let ay = a.lat * m_per_deg;
    let bx = b.lon * m_per_deg * cos_lat;
    let by = b.lat * m_per_deg;
    let px = p.lon * m_per_deg * cos_lat;
    let py = p.lat * m_per_deg;

    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-6 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

fn douglas_peucker_pinned(
    pts: &[RoutePoint],
    tolerance_m: f64,
    pinned: &BTreeSet<usize>,
) -> Vec<usize> {
    if pts.len() <= 2 {
        return (0..pts.len()).collect();
    }
    let mut keep = BTreeSet::new();
    for &idx in pinned {
        if idx < pts.len() {
            keep.insert(idx);
        }
    }
    keep.insert(0);
    keep.insert(pts.len() - 1);

    let ordered_pinned: Vec<usize> = keep.iter().copied().collect();
    for pair in ordered_pinned.windows(2) {
        let start = pair[0];
        let end = pair[1];
        if end > start + 1 {
            dp_segment(pts, start, end, tolerance_m, &mut keep);
        }
    }

    keep.into_iter().collect()
}

fn dp_segment(
    pts: &[RoutePoint],
    start: usize,
    end: usize,
    tolerance_m: f64,
    keep: &mut BTreeSet<usize>,
) {
    let mut stack = vec![(start, end)];
    while let Some((s, e)) = stack.pop() {
        if e <= s + 1 {
            continue;
        }
        let mut max_d = -1.0;
        let mut max_idx = s;
        for (i, p) in pts.iter().enumerate().take(e).skip(s + 1) {
            let d = perpendicular_distance_m(p, &pts[s], &pts[e]);
            if d > max_d {
                max_d = d;
                max_idx = i;
            }
        }
        if max_d > tolerance_m && max_idx > s && max_idx < e {
            keep.insert(max_idx);
            stack.push((s, max_idx));
            stack.push((max_idx, e));
        }
    }
}

fn downsample_indices(indices: &[usize], cap: usize, pinned: &BTreeSet<usize>) -> Vec<usize> {
    if indices.len() <= cap {
        return indices.to_vec();
    }
    let mut out = Vec::with_capacity(cap);
    let step = indices.len() as f64 / cap as f64;
    let mut seen = BTreeSet::new();

    for &idx in pinned {
        seen.insert(idx);
    }
    let mut pos = 0.0;
    while seen.len() < cap && (pos as usize) < indices.len() {
        seen.insert(indices[pos as usize]);
        pos += step;
    }
    out.extend(seen);
    out
}
