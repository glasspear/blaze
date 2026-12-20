//! OpenStreetMap Overpass API corridor road/trail/waterway fetcher and clipper.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::error::{BlazeError, Result};
use crate::routes::model::{OsmRoadClass, OsmRoadSegment, RoutePoint};

pub const DEFAULT_CORRIDOR_M: f64 = 300.0;
pub const MAX_ROAD_SEGMENTS: usize = 1024;
pub const MAX_ROAD_POINTS: usize = 8192;

const OVERPASS_ENDPOINTS: &[&str] = &[
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
];
const MAX_BBOXES: usize = 8;
const CHUNK_TARGET_M: f64 = 2000.0;
const ROAD_SIMPLIFY_TOLERANCE_M: f64 = 6.0;
const M_PER_DEG_LAT: f64 = 111_319.490_8;

#[derive(Debug, Clone, Copy)]
struct BBox {
    south: f64,
    west: f64,
    north: f64,
    east: f64,
}

impl BBox {
    fn from_points(pts: &[RoutePoint], pad_m: f64) -> Option<Self> {
        let first = pts.first()?;
        let mut min_lat = first.lat;
        let mut max_lat = first.lat;
        let mut min_lon = first.lon;
        let mut max_lon = first.lon;
        for p in pts.iter().skip(1) {
            min_lat = min_lat.min(p.lat);
            max_lat = max_lat.max(p.lat);
            min_lon = min_lon.min(p.lon);
            max_lon = max_lon.max(p.lon);
        }
        let mid_lat = (min_lat + max_lat) * 0.5;
        let cos_lat = mid_lat.to_radians().cos().max(0.05);
        let d_lat = pad_m / M_PER_DEG_LAT;
        let d_lon = pad_m / (M_PER_DEG_LAT * cos_lat);
        Some(Self {
            south: min_lat - d_lat,
            west: min_lon - d_lon,
            north: max_lat + d_lat,
            east: max_lon + d_lon,
        })
    }

    fn intersects(&self, other: &BBox) -> bool {
        self.south <= other.north
            && self.north >= other.south
            && self.west <= other.east
            && self.east >= other.west
    }

    fn merge(&mut self, other: &BBox) {
        self.south = self.south.min(other.south);
        self.west = self.west.min(other.west);
        self.north = self.north.max(other.north);
        self.east = self.east.max(other.east);
    }
}

/// Fetch OSM corridor roads/trails/waterways from public Overpass API endpoints.
pub async fn fetch_osm_corridor(
    points: &[RoutePoint],
    corridor_m: f64,
) -> Result<Vec<OsmRoadSegment>> {
    if points.len() < 2 {
        return Ok(Vec::new());
    }
    let mut last_err: Option<BlazeError> = None;
    for endpoint in OVERPASS_ENDPOINTS {
        match fetch_osm_corridor_from_url(endpoint, points, corridor_m).await {
            Ok(segs) => return Ok(segs),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err
        .unwrap_or_else(|| BlazeError::Command("All Overpass endpoints failed.".to_string())))
}

/// Testable Overpass fetcher targeting an explicit endpoint URL (e.g. loopback mock server).
pub async fn fetch_osm_corridor_from_url(
    base_url: &str,
    points: &[RoutePoint],
    corridor_m: f64,
) -> Result<Vec<OsmRoadSegment>> {
    let query = build_overpass_query(points, corridor_m)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("BlazeWatchCompanion/0.1")
        .build()?;

    let resp = client
        .post(base_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("data={}", urlencoding_simple(&query)))
        .send()
        .await?;

    if !resp.status().is_success() {
        return Err(BlazeError::Command(format!(
            "Overpass HTTP {}",
            resp.status()
        )));
    }
    let body = resp.text().await?;
    parse_overpass_json(&body, points, corridor_m)
}

fn build_overpass_query(points: &[RoutePoint], corridor_m: f64) -> Result<String> {
    let bboxes = build_corridor_bboxes(points, corridor_m + 60.0);
    if bboxes.is_empty() {
        return Err(BlazeError::Command(
            "Unable to compute bounding box for route.".to_string(),
        ));
    }

    let highway_re = "^(motorway|trunk|primary|secondary|tertiary|unclassified|residential|service|living_street|pedestrian|track|path|footway|cycleway|bridleway|steps)$";
    let waterway_re = "^(river|stream|canal)$";

    let mut q = String::from("[out:json][timeout:18];(\n");
    for bb in &bboxes {
        q.push_str(&format!(
            "  way[\"highway\"~\"{highway_re}\"]({:.5},{:.5},{:.5},{:.5});\n",
            bb.south, bb.west, bb.north, bb.east
        ));
        q.push_str(&format!(
            "  way[\"waterway\"~\"{waterway_re}\"]({:.5},{:.5},{:.5},{:.5});\n",
            bb.south, bb.west, bb.north, bb.east
        ));
    }
    q.push_str(");\nout body;\n>;\nout skel qt;\n");
    Ok(q)
}

fn build_corridor_bboxes(points: &[RoutePoint], pad_m: f64) -> Vec<BBox> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut bboxes: Vec<BBox> = Vec::new();
    let mut chunk_start = 0usize;
    let mut start_dist = points[0].cum_dist_m;

    for (i, p) in points.iter().enumerate() {
        let is_last = i + 1 == points.len();
        if p.cum_dist_m - start_dist >= CHUNK_TARGET_M || is_last {
            if let Some(bb) = BBox::from_points(&points[chunk_start..=i], pad_m) {
                bboxes.push(bb);
            }
            chunk_start = i;
            start_dist = p.cum_dist_m;
        }
    }

    // Merge overlapping/excess boxes so the query stays compact.
    while bboxes.len() > MAX_BBOXES {
        let mut merged = false;
        'outer: for i in 0..bboxes.len() {
            for j in (i + 1)..bboxes.len() {
                if bboxes[i].intersects(&bboxes[j]) {
                    let other = bboxes.remove(j);
                    bboxes[i].merge(&other);
                    merged = true;
                    break 'outer;
                }
            }
        }
        if !merged {
            let last = bboxes.pop();
            if let (Some(l), Some(prev)) = (last, bboxes.last_mut()) {
                prev.merge(&l);
            } else {
                break;
            }
        }
    }
    bboxes
}

/// Parse Overpass JSON response, clip ways to `corridor_m`, simplify, and enforce watch caps.
pub fn parse_overpass_json(
    body: &str,
    points: &[RoutePoint],
    corridor_m: f64,
) -> Result<Vec<OsmRoadSegment>> {
    if points.len() < 2 {
        return Ok(Vec::new());
    }
    let val: Value = serde_json::from_str(body)?;
    let Some(elements) = val.get("elements").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    // Index nodes by ID.
    let mut nodes: HashMap<i64, (f64, f64)> = HashMap::new();
    for el in elements {
        if el.get("type").and_then(|v| v.as_str()) == Some("node") {
            if let (Some(id), Some(lat), Some(lon)) = (
                el.get("id").and_then(|v| v.as_i64()),
                el.get("lat").and_then(|v| v.as_f64()),
                el.get("lon").and_then(|v| v.as_f64()),
            ) {
                if lat.is_finite() && lon.is_finite() {
                    nodes.insert(id, (lat, lon));
                }
            }
        }
    }

    // Build local projection helper centered at route origin for fast distance clipping.
    let origin = &points[0];
    let cos_lat = origin.lat.to_radians().cos().max(0.05);
    let to_xy = |lat: f64, lon: f64| -> (f64, f64) {
        (
            (lon - origin.lon) * M_PER_DEG_LAT * cos_lat,
            (lat - origin.lat) * M_PER_DEG_LAT,
        )
    };
    let route_xy: Vec<(f64, f64)> = points.iter().map(|p| to_xy(p.lat, p.lon)).collect();

    // Collect candidate clipped segments with priority score `(class_rank, min_dist_m)`.
    let mut candidates: Vec<(f64, u8, OsmRoadSegment)> = Vec::new();

    for el in elements {
        if el.get("type").and_then(|v| v.as_str()) != Some("way") {
            continue;
        }
        let Some(tags) = el.get("tags").and_then(|v| v.as_object()) else {
            continue;
        };
        let Some(class) = classify_osm_way(tags) else {
            continue;
        };
        let Some(nd_ids) = el.get("nodes").and_then(|v| v.as_array()) else {
            continue;
        };
        let name = tags
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut way_pts: Vec<(f64, f64, f64)> = Vec::with_capacity(nd_ids.len());
        for nid in nd_ids {
            if let Some(id) = nid.as_i64() {
                if let Some(&(lat, lon)) = nodes.get(&id) {
                    let (x, y) = to_xy(lat, lon);
                    let d = min_dist_to_polyline(x, y, &route_xy);
                    way_pts.push((lat, lon, d));
                }
            }
        }

        // Split into contiguous runs within `corridor_m` (including 1 neighbor vertex for clean edges).
        let mut run: Vec<(f64, f64)> = Vec::new();
        let mut run_min_d = f64::MAX;
        for (idx, &(lat, lon, d)) in way_pts.iter().enumerate() {
            let inside = d <= corridor_m;
            let neighbor_inside = !inside
                && ((idx > 0 && way_pts[idx - 1].2 <= corridor_m)
                    || (idx + 1 < way_pts.len() && way_pts[idx + 1].2 <= corridor_m));
            if inside || neighbor_inside {
                run.push((lat, lon));
                if d < run_min_d {
                    run_min_d = d;
                }
            } else if run.len() >= 2 {
                let simplified = simplify_latlon(&run, ROAD_SIMPLIFY_TOLERANCE_M, &to_xy);
                if simplified.len() >= 2 {
                    candidates.push((
                        run_min_d,
                        class_priority(class),
                        OsmRoadSegment {
                            name: name.clone(),
                            class,
                            points: simplified,
                        },
                    ));
                }
                run.clear();
                run_min_d = f64::MAX;
            } else {
                run.clear();
                run_min_d = f64::MAX;
            }
        }
        if run.len() >= 2 {
            let simplified = simplify_latlon(&run, ROAD_SIMPLIFY_TOLERANCE_M, &to_xy);
            if simplified.len() >= 2 {
                candidates.push((
                    run_min_d,
                    class_priority(class),
                    OsmRoadSegment {
                        name,
                        class,
                        points: simplified,
                    },
                ));
            }
        }
    }

    // Prioritize closer roads and higher road classes when enforcing watch caps.
    candidates.sort_by(|a, b| {
        let score_a = a.0 - (a.1 as f64) * 30.0;
        let score_b = b.0 - (b.1 as f64) * 30.0;
        score_a
            .partial_cmp(&score_b)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut out: Vec<OsmRoadSegment> = Vec::new();
    let mut total_pts = 0usize;
    for (_, _, seg) in candidates {
        if out.len() >= MAX_ROAD_SEGMENTS {
            break;
        }
        if total_pts + seg.points.len() > MAX_ROAD_POINTS {
            continue;
        }
        total_pts += seg.points.len();
        out.push(seg);
    }

    Ok(out)
}

fn classify_osm_way(tags: &serde_json::Map<String, Value>) -> Option<OsmRoadClass> {
    if let Some(hw) = tags.get("highway").and_then(|v| v.as_str()) {
        return match hw {
            "motorway" | "trunk" | "primary" | "secondary" | "tertiary" => {
                Some(OsmRoadClass::Major)
            }
            "unclassified" | "residential" | "service" | "living_street" | "pedestrian" => {
                Some(OsmRoadClass::Minor)
            }
            "track" | "path" | "footway" | "cycleway" | "bridleway" | "steps" => {
                Some(OsmRoadClass::Path)
            }
            _ => None,
        };
    }
    if let Some(ww) = tags.get("waterway").and_then(|v| v.as_str()) {
        return match ww {
            "river" | "stream" | "canal" => Some(OsmRoadClass::Waterway),
            _ => None,
        };
    }
    None
}

fn class_priority(class: OsmRoadClass) -> u8 {
    match class {
        OsmRoadClass::Major => 3,
        OsmRoadClass::Minor => 2,
        OsmRoadClass::Path => 1,
        OsmRoadClass::Waterway => 0,
    }
}

fn min_dist_to_polyline(px: f64, py: f64, poly: &[(f64, f64)]) -> f64 {
    let mut best_sq = f64::MAX;
    for seg in poly.windows(2) {
        let (ax, ay) = seg[0];
        let (bx, by) = seg[1];
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq < 1e-6 {
            0.0
        } else {
            (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let qx = ax + t * dx;
        let qy = ay + t * dy;
        let d_sq = (px - qx).powi(2) + (py - qy).powi(2);
        if d_sq < best_sq {
            best_sq = d_sq;
        }
    }
    best_sq.sqrt()
}

fn simplify_latlon(
    pts: &[(f64, f64)],
    tol_m: f64,
    to_xy: &dyn Fn(f64, f64) -> (f64, f64),
) -> Vec<(f64, f64)> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let xy: Vec<(f64, f64)> = pts.iter().map(|&(la, lo)| to_xy(la, lo)).collect();
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;

    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((s, e)) = stack.pop() {
        if e <= s + 1 {
            continue;
        }
        let (ax, ay) = xy[s];
        let (bx, by) = xy[e];
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let mut max_d = -1.0;
        let mut max_i = s;

        for (i, &(px, py)) in xy.iter().enumerate().take(e).skip(s + 1) {
            let t = if len_sq < 1e-6 {
                0.0
            } else {
                (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
            };
            let qx = ax + t * dx;
            let qy = ay + t * dy;
            let d = ((px - qx).powi(2) + (py - qy).powi(2)).sqrt();
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tol_m && max_i > s && max_i < e {
            keep[max_i] = true;
            stack.push((s, max_i));
            stack.push((max_i, e));
        }
    }

    pts.iter()
        .zip(keep.iter())
        .filter_map(|(&p, &k)| if k { Some(p) } else { None })
        .collect()
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
