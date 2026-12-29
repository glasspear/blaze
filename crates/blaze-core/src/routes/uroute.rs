//! `.uroute` v2 binary compiler & decoder shared between Blaze (Rust) and Blaze Run (C++).
//! Decoder remains backwards-compatible with v1 files.

use crc32fast::Hasher;

use crate::error::{BlazeError, Result};
use crate::routes::climbs::{detect_climbs, MAX_CLIMBS};
use crate::routes::model::{sanitize_ascii, OsmRoadClass, StoredRouteDetail, TurnType};

pub const UROUTE_MAGIC: &[u8; 4] = b"URT1";
pub const UROUTE_VERSION: u16 = 2;
pub const UROUTE_HEADER_SIZE: usize = 64;
pub const UROUTE_TRACK_PT_SIZE: usize = 12;
pub const UROUTE_CUE_SIZE: usize = 64;
pub const UROUTE_ROAD_SEG_SIZE: usize = 24;
pub const UROUTE_ROAD_PT_SIZE: usize = 8;
pub const UROUTE_ELEV_SIZE: usize = 2;
pub const UROUTE_CLIMB_SIZE: usize = 16;

pub const FLAG_HAS_OSM_ROADS: u16 = 1 << 0;
pub const FLAG_HAS_COURSE_POINTS: u16 = 1 << 1;
pub const FLAG_HAS_ELEVATION: u16 = 1 << 2;

pub const MAX_TRACK_PTS: usize = 4096;
pub const MAX_CUES: usize = 256;
pub const MAX_ROAD_SEGS: usize = 1024;
pub const MAX_ROAD_PTS: usize = 8192;

/// Decimeters per 1e-7 degree of latitude (`111319.4908 m/deg * 10 / 1e7`).
const DM_PER_E7_DEG: f64 = 0.111_319_490_8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrouteTrackPt {
    pub x_dm: i32,
    pub y_dm: i32,
    pub cum_dist_dm: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrouteCue {
    pub dist_dm: u32,
    pub x_dm: i32,
    pub y_dm: i32,
    pub track_idx: u16,
    pub turn_type: TurnType,
    pub from_course_point: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrouteRoadSeg {
    pub start_pt: u16,
    pub pt_count: u16,
    pub road_class: OsmRoadClass,
    pub min_x_dm: i32,
    pub min_y_dm: i32,
    pub max_x_dm: i32,
    pub max_y_dm: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrouteRoadPt {
    pub x_dm: i32,
    pub y_dm: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrouteClimb {
    pub start_idx: u16,
    pub end_idx: u16,
    pub start_dist_dm: u32,
    pub end_dist_dm: u32,
    pub gain_m: u16,
    pub avg_grade_bp: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedUroute {
    pub version: u16,
    pub flags: u16,
    pub route_id_hash: u32,
    pub origin_lat_e7: i32,
    pub origin_lon_e7: i32,
    pub cos_lat_q15: u16,
    pub total_dist_dm: u32,
    pub ascent_m: u16,
    pub descent_m: u16,
    pub name: String,
    pub track_pts: Vec<UrouteTrackPt>,
    pub cues: Vec<UrouteCue>,
    pub road_segs: Vec<UrouteRoadSeg>,
    pub road_pts: Vec<UrouteRoadPt>,
    pub track_elev_dm: Vec<i16>,
    pub climbs: Vec<UrouteClimb>,
}

fn project_dm(
    lat_deg: f64,
    lon_deg: f64,
    origin_lat_e7: i32,
    origin_lon_e7: i32,
    cos_lat_q15: u16,
) -> (i32, i32) {
    let lat_e7 = (lat_deg * 1e7).round() as i32;
    let lon_e7 = (lon_deg * 1e7).round() as i32;
    let d_lat = (lat_e7 - origin_lat_e7) as f64;
    let d_lon = (lon_e7 - origin_lon_e7) as f64;
    let cos_scale = cos_lat_q15 as f64 / 32768.0;
    let y_dm = (d_lat * DM_PER_E7_DEG).round() as i32;
    let x_dm = (d_lon * DM_PER_E7_DEG * cos_scale).round() as i32;
    (x_dm, y_dm)
}

fn write_fixed_ascii(dst: &mut [u8], text: &str) {
    let max_chars = dst.len().saturating_sub(1);
    let clean = sanitize_ascii(text, max_chars);
    let bytes = clean.as_bytes();
    let n = bytes.len().min(max_chars);
    dst[..n].copy_from_slice(&bytes[..n]);
}

fn read_fixed_ascii(src: &[u8]) -> String {
    let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    String::from_utf8_lossy(&src[..end]).to_string()
}

/// Compile a `StoredRouteDetail` into a compact binary `.uroute` v1 payload with trailing CRC32.
pub fn compile_uroute(route: &StoredRouteDetail) -> Result<Vec<u8>> {
    if route.points.len() < 2 {
        return Err(BlazeError::Command(
            "Route must have at least 2 points to compile.".to_string(),
        ));
    }

    let origin = &route.points[0];
    let origin_lat_e7 = (origin.lat * 1e7).round() as i32;
    let origin_lon_e7 = (origin.lon * 1e7).round() as i32;
    let cos_lat_q15 = (origin.lat.to_radians().cos() * 32768.0)
        .round()
        .clamp(1.0, 32768.0) as u16;

    let mut id_hasher = Hasher::new();
    id_hasher.update(route.summary.id.as_bytes());
    let route_id_hash = id_hasher.finalize();

    // Track points (capped at MAX_TRACK_PTS).
    let track_count = route.points.len().min(MAX_TRACK_PTS);
    let mut flags: u16 = 0;
    if route.points.iter().any(|p| p.ele_m.is_some()) {
        flags |= FLAG_HAS_ELEVATION;
    }
    if route.summary.has_course_points {
        flags |= FLAG_HAS_COURSE_POINTS;
    }

    // Cues (capped at MAX_CUES).
    let cue_count = route.cues.len().min(MAX_CUES);

    // Road segments & points (capped at MAX_ROAD_SEGS / MAX_ROAD_PTS).
    let mut road_segs: Vec<UrouteRoadSeg> = Vec::new();
    let mut road_pts: Vec<UrouteRoadPt> = Vec::new();
    for seg in &route.roads {
        if road_segs.len() >= MAX_ROAD_SEGS || seg.points.len() < 2 {
            continue;
        }
        if road_pts.len() + seg.points.len() > MAX_ROAD_PTS {
            continue;
        }
        let start_pt = road_pts.len() as u16;
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for &(lat, lon) in &seg.points {
            let (x_dm, y_dm) = project_dm(lat, lon, origin_lat_e7, origin_lon_e7, cos_lat_q15);
            min_x = min_x.min(x_dm);
            min_y = min_y.min(y_dm);
            max_x = max_x.max(x_dm);
            max_y = max_y.max(y_dm);
            road_pts.push(UrouteRoadPt { x_dm, y_dm });
        }
        road_segs.push(UrouteRoadSeg {
            start_pt,
            pt_count: seg.points.len() as u16,
            road_class: seg.class,
            min_x_dm: min_x,
            min_y_dm: min_y,
            max_x_dm: max_x,
            max_y_dm: max_y,
        });
    }
    if !road_segs.is_empty() {
        flags |= FLAG_HAS_OSM_ROADS;
    }

    let climbs_detected = if (flags & FLAG_HAS_ELEVATION) != 0 {
        detect_climbs(&route.points[..track_count])
    } else {
        Vec::new()
    };
    let elev_count = if (flags & FLAG_HAS_ELEVATION) != 0 {
        track_count
    } else {
        0
    };
    let climb_count = climbs_detected.len().min(MAX_CLIMBS);

    let total_size = UROUTE_HEADER_SIZE
        + track_count * UROUTE_TRACK_PT_SIZE
        + cue_count * UROUTE_CUE_SIZE
        + road_segs.len() * UROUTE_ROAD_SEG_SIZE
        + road_pts.len() * UROUTE_ROAD_PT_SIZE
        + elev_count * UROUTE_ELEV_SIZE
        + climb_count * UROUTE_CLIMB_SIZE
        + 4;
    let mut buf = Vec::with_capacity(total_size);

    // Header (64 bytes).
    let mut hdr = [0u8; UROUTE_HEADER_SIZE];
    hdr[0..4].copy_from_slice(UROUTE_MAGIC);
    hdr[4..6].copy_from_slice(&UROUTE_VERSION.to_le_bytes());
    hdr[6..8].copy_from_slice(&flags.to_le_bytes());
    hdr[8..12].copy_from_slice(&route_id_hash.to_le_bytes());
    hdr[12..16].copy_from_slice(&origin_lat_e7.to_le_bytes());
    hdr[16..20].copy_from_slice(&origin_lon_e7.to_le_bytes());
    hdr[20..22].copy_from_slice(&cos_lat_q15.to_le_bytes());
    hdr[22..24].copy_from_slice(&(climb_count as u16).to_le_bytes());
    let total_dist_dm = (route.summary.distance_m * 10.0).round().max(0.0) as u32;
    let ascent_m = route.summary.ascent_m.round().clamp(0.0, u16::MAX as f64) as u16;
    let descent_m = route.summary.descent_m.round().clamp(0.0, u16::MAX as f64) as u16;
    hdr[24..28].copy_from_slice(&total_dist_dm.to_le_bytes());
    hdr[28..30].copy_from_slice(&ascent_m.to_le_bytes());
    hdr[30..32].copy_from_slice(&descent_m.to_le_bytes());
    hdr[32..34].copy_from_slice(&(track_count as u16).to_le_bytes());
    hdr[34..36].copy_from_slice(&(cue_count as u16).to_le_bytes());
    hdr[36..38].copy_from_slice(&(road_segs.len() as u16).to_le_bytes());
    hdr[38..40].copy_from_slice(&(road_pts.len() as u16).to_le_bytes());
    write_fixed_ascii(&mut hdr[40..64], &route.summary.name);
    buf.extend_from_slice(&hdr);

    // Section 1: TrackPt (12 bytes each).
    for pt in route.points.iter().take(track_count) {
        let (x_dm, y_dm) = project_dm(pt.lat, pt.lon, origin_lat_e7, origin_lon_e7, cos_lat_q15);
        let cum_dist_dm = (pt.cum_dist_m * 10.0).round().max(0.0) as u32;
        buf.extend_from_slice(&x_dm.to_le_bytes());
        buf.extend_from_slice(&y_dm.to_le_bytes());
        buf.extend_from_slice(&cum_dist_dm.to_le_bytes());
    }

    // Section 2: RouteCue (64 bytes each).
    for cue in route.cues.iter().take(cue_count) {
        let (x_dm, y_dm) = project_dm(cue.lat, cue.lon, origin_lat_e7, origin_lon_e7, cos_lat_q15);
        let dist_dm = (cue.dist_m * 10.0).round().max(0.0) as u32;
        let track_idx = cue.track_idx.min(track_count.saturating_sub(1)) as u16;
        let cue_flags: u8 = if cue.from_course_point { 1 } else { 0 };
        let mut raw = [0u8; UROUTE_CUE_SIZE];
        raw[0..4].copy_from_slice(&dist_dm.to_le_bytes());
        raw[4..8].copy_from_slice(&x_dm.to_le_bytes());
        raw[8..12].copy_from_slice(&y_dm.to_le_bytes());
        raw[12..14].copy_from_slice(&track_idx.to_le_bytes());
        raw[14] = cue.turn_type.as_u8();
        raw[15] = cue_flags;
        write_fixed_ascii(&mut raw[16..64], &cue.text);
        buf.extend_from_slice(&raw);
    }

    // Section 3: RoadSeg (24 bytes each).
    for seg in &road_segs {
        buf.extend_from_slice(&seg.start_pt.to_le_bytes());
        buf.extend_from_slice(&seg.pt_count.to_le_bytes());
        buf.push(seg.road_class.as_u8());
        buf.extend_from_slice(&[0u8; 3]);
        buf.extend_from_slice(&seg.min_x_dm.to_le_bytes());
        buf.extend_from_slice(&seg.min_y_dm.to_le_bytes());
        buf.extend_from_slice(&seg.max_x_dm.to_le_bytes());
        buf.extend_from_slice(&seg.max_y_dm.to_le_bytes());
    }

    // Section 4: RoadPt (8 bytes each).
    for pt in &road_pts {
        buf.extend_from_slice(&pt.x_dm.to_le_bytes());
        buf.extend_from_slice(&pt.y_dm.to_le_bytes());
    }

    // Section 5 (v2): Track elevation in decimeters (i16 LE, i16::MIN if missing).
    if elev_count > 0 {
        for pt in route.points.iter().take(elev_count) {
            let elev_dm = match pt.ele_m {
                Some(e) => (e * 10.0)
                    .round()
                    .clamp((i16::MIN + 1) as f64, i16::MAX as f64)
                    as i16,
                None => i16::MIN,
            };
            buf.extend_from_slice(&elev_dm.to_le_bytes());
        }
    }

    // Section 6 (v2): Detected climbs (16 bytes each).
    for c in climbs_detected.iter().take(climb_count) {
        let start_dist_dm = (c.start_dist_m * 10.0).round().max(0.0) as u32;
        let end_dist_dm = (c.end_dist_m * 10.0).round().max(0.0) as u32;
        let avg_grade_bp = (c.avg_grade_pct * 100.0)
            .round()
            .clamp(i16::MIN as f64, i16::MAX as f64) as i16;
        buf.extend_from_slice(&c.start_idx.to_le_bytes());
        buf.extend_from_slice(&c.end_idx.to_le_bytes());
        buf.extend_from_slice(&start_dist_dm.to_le_bytes());
        buf.extend_from_slice(&end_dist_dm.to_le_bytes());
        buf.extend_from_slice(&c.gain_m.to_le_bytes());
        buf.extend_from_slice(&avg_grade_bp.to_le_bytes());
    }

    // Trailer: IEEE CRC32 over all preceding bytes.
    let mut crc_hasher = Hasher::new();
    crc_hasher.update(&buf);
    let crc = crc_hasher.finalize();
    buf.extend_from_slice(&crc.to_le_bytes());

    Ok(buf)
}

/// Decode and CRC-verify a binary `.uroute` v1 payload.
pub fn decode_uroute(bytes: &[u8]) -> Result<DecodedUroute> {
    if bytes.len() < UROUTE_HEADER_SIZE + 4 {
        return Err(BlazeError::Command(
            "Invalid .uroute file: too short.".to_string(),
        ));
    }
    if &bytes[0..4] != UROUTE_MAGIC {
        return Err(BlazeError::Command(
            "Invalid .uroute file: bad magic.".to_string(),
        ));
    }

    let payload_len = bytes.len() - 4;
    let stored_crc = u32::from_le_bytes([
        bytes[payload_len],
        bytes[payload_len + 1],
        bytes[payload_len + 2],
        bytes[payload_len + 3],
    ]);
    let mut hasher = Hasher::new();
    hasher.update(&bytes[..payload_len]);
    let actual_crc = hasher.finalize();
    if stored_crc != actual_crc {
        return Err(BlazeError::CrcMismatch {
            path: ".uroute".to_string(),
            expected: stored_crc,
            actual: actual_crc,
        });
    }

    let version = read_u16(bytes, 4)?;
    if version != 1 && version != UROUTE_VERSION {
        return Err(BlazeError::Command(format!(
            "Unsupported .uroute version: {version}"
        )));
    }
    let flags = read_u16(bytes, 6)?;
    let route_id_hash = read_u32(bytes, 8)?;
    let origin_lat_e7 = read_i32(bytes, 12)?;
    let origin_lon_e7 = read_i32(bytes, 16)?;
    let cos_lat_q15 = read_u16(bytes, 20)?;
    let num_climbs = if version >= 2 {
        read_u16(bytes, 22)? as usize
    } else {
        0
    };
    let total_dist_dm = read_u32(bytes, 24)?;
    let ascent_m = read_u16(bytes, 28)?;
    let descent_m = read_u16(bytes, 30)?;
    let num_track_pts = read_u16(bytes, 32)? as usize;
    let num_cues = read_u16(bytes, 34)? as usize;
    let num_road_segs = read_u16(bytes, 36)? as usize;
    let num_road_pts = read_u16(bytes, 38)? as usize;
    let name = read_fixed_ascii(&bytes[40..64]);

    if num_track_pts > MAX_TRACK_PTS
        || num_cues > MAX_CUES
        || num_road_segs > MAX_ROAD_SEGS
        || num_road_pts > MAX_ROAD_PTS
        || num_climbs > MAX_CLIMBS
    {
        return Err(BlazeError::Command(
            "Invalid .uroute file: section count exceeds cap.".to_string(),
        ));
    }

    let elev_count = if version >= 2 && (flags & FLAG_HAS_ELEVATION) != 0 {
        num_track_pts
    } else {
        0
    };

    let expected_len = UROUTE_HEADER_SIZE
        + num_track_pts * UROUTE_TRACK_PT_SIZE
        + num_cues * UROUTE_CUE_SIZE
        + num_road_segs * UROUTE_ROAD_SEG_SIZE
        + num_road_pts * UROUTE_ROAD_PT_SIZE
        + elev_count * UROUTE_ELEV_SIZE
        + num_climbs * UROUTE_CLIMB_SIZE
        + 4;
    if bytes.len() != expected_len {
        return Err(BlazeError::Command(format!(
            "Invalid .uroute file size: expected {expected_len}, got {}",
            bytes.len()
        )));
    }

    let mut off = UROUTE_HEADER_SIZE;
    let mut track_pts = Vec::with_capacity(num_track_pts);
    for _ in 0..num_track_pts {
        track_pts.push(UrouteTrackPt {
            x_dm: read_i32(bytes, off)?,
            y_dm: read_i32(bytes, off + 4)?,
            cum_dist_dm: read_u32(bytes, off + 8)?,
        });
        off += UROUTE_TRACK_PT_SIZE;
    }

    let mut cues = Vec::with_capacity(num_cues);
    for _ in 0..num_cues {
        let dist_dm = read_u32(bytes, off)?;
        let x_dm = read_i32(bytes, off + 4)?;
        let y_dm = read_i32(bytes, off + 8)?;
        let track_idx = read_u16(bytes, off + 12)?;
        let turn_type = TurnType::from_u8(bytes[off + 14]);
        let from_course_point = (bytes[off + 15] & 1) != 0;
        let text = read_fixed_ascii(&bytes[off + 16..off + 64]);
        cues.push(UrouteCue {
            dist_dm,
            x_dm,
            y_dm,
            track_idx,
            turn_type,
            from_course_point,
            text,
        });
        off += UROUTE_CUE_SIZE;
    }

    let mut road_segs = Vec::with_capacity(num_road_segs);
    for _ in 0..num_road_segs {
        road_segs.push(UrouteRoadSeg {
            start_pt: read_u16(bytes, off)?,
            pt_count: read_u16(bytes, off + 2)?,
            road_class: OsmRoadClass::from_u8(bytes[off + 4]),
            min_x_dm: read_i32(bytes, off + 8)?,
            min_y_dm: read_i32(bytes, off + 12)?,
            max_x_dm: read_i32(bytes, off + 16)?,
            max_y_dm: read_i32(bytes, off + 20)?,
        });
        off += UROUTE_ROAD_SEG_SIZE;
    }

    let mut road_pts = Vec::with_capacity(num_road_pts);
    for _ in 0..num_road_pts {
        road_pts.push(UrouteRoadPt {
            x_dm: read_i32(bytes, off)?,
            y_dm: read_i32(bytes, off + 4)?,
        });
        off += UROUTE_ROAD_PT_SIZE;
    }

    let mut track_elev_dm = Vec::with_capacity(elev_count);
    for _ in 0..elev_count {
        track_elev_dm.push(read_i16(bytes, off)?);
        off += UROUTE_ELEV_SIZE;
    }

    let mut climbs = Vec::with_capacity(num_climbs);
    for _ in 0..num_climbs {
        climbs.push(UrouteClimb {
            start_idx: read_u16(bytes, off)?,
            end_idx: read_u16(bytes, off + 2)?,
            start_dist_dm: read_u32(bytes, off + 4)?,
            end_dist_dm: read_u32(bytes, off + 8)?,
            gain_m: read_u16(bytes, off + 12)?,
            avg_grade_bp: read_i16(bytes, off + 14)?,
        });
        off += UROUTE_CLIMB_SIZE;
    }

    Ok(DecodedUroute {
        version,
        flags,
        route_id_hash,
        origin_lat_e7,
        origin_lon_e7,
        cos_lat_q15,
        total_dist_dm,
        ascent_m,
        descent_m,
        name,
        track_pts,
        cues,
        road_segs,
        road_pts,
        track_elev_dm,
        climbs,
    })
}

fn read_i16(bytes: &[u8], off: usize) -> Result<i16> {
    let slice = bytes
        .get(off..off + 2)
        .ok_or_else(|| BlazeError::Command("Truncated .uroute i16.".to_string()))?;
    Ok(i16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u16(bytes: &[u8], off: usize) -> Result<u16> {
    let slice = bytes
        .get(off..off + 2)
        .ok_or_else(|| BlazeError::Command("Truncated .uroute u16.".to_string()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> Result<u32> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| BlazeError::Command("Truncated .uroute u32.".to_string()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(bytes: &[u8], off: usize) -> Result<i32> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| BlazeError::Command("Truncated .uroute i32.".to_string()))?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
