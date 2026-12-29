//! Data structures for routes, turn cues, OSM corridor roads, and sync reports.

use serde::{Deserialize, Serialize};

/// Turn / point-of-interest type matching the `.uroute` v1 binary enum (`u8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum TurnType {
    Straight = 0,
    SlightLeft = 1,
    Left = 2,
    SharpLeft = 3,
    SlightRight = 4,
    Right = 5,
    SharpRight = 6,
    UTurn = 7,
    Summit = 8,
    Water = 9,
    Info = 10,
    Finish = 11,
}

impl TurnType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Straight,
            1 => Self::SlightLeft,
            2 => Self::Left,
            3 => Self::SharpLeft,
            4 => Self::SlightRight,
            5 => Self::Right,
            6 => Self::SharpRight,
            7 => Self::UTurn,
            8 => Self::Summit,
            9 => Self::Water,
            11 => Self::Finish,
            _ => Self::Info,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Straight => "Continue straight",
            Self::SlightLeft => "Slight left",
            Self::Left => "Turn left",
            Self::SharpLeft => "Sharp left",
            Self::SlightRight => "Slight right",
            Self::Right => "Turn right",
            Self::SharpRight => "Sharp right",
            Self::UTurn => "Make a U-turn",
            Self::Summit => "Summit",
            Self::Water => "Water",
            Self::Info => "Note",
            Self::Finish => "Finish",
        }
    }
}

/// Simplified trackpoint along a planned route.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutePoint {
    pub lat: f64,
    pub lon: f64,
    pub ele_m: Option<f64>,
    pub cum_dist_m: f64,
}

/// A turn prompt or point of interest snapped to a track vertex.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteCue {
    pub dist_m: f64,
    pub lat: f64,
    pub lon: f64,
    pub track_idx: usize,
    pub turn_type: TurnType,
    pub text: String,
    pub from_course_point: bool,
}

/// Road/trail/waterway classification matching the `.uroute` v1 binary enum (`u8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum OsmRoadClass {
    Path = 0,
    Minor = 1,
    Major = 2,
    Waterway = 3,
}

impl OsmRoadClass {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Path,
            1 => Self::Minor,
            2 => Self::Major,
            3 => Self::Waterway,
            _ => Self::Minor,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// A clipped OpenStreetMap road, trail, or waterway polyline near the route.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsmRoadSegment {
    pub name: Option<String>,
    pub class: OsmRoadClass,
    /// `(lat, lon)` coordinate pairs in degrees.
    pub points: Vec<(f64, f64)>,
}

/// Output of parsing a RunGo TCX or GPX route file.
#[derive(Debug, Clone)]
pub struct ParsedRoute {
    pub name: String,
    pub source_format: String,
    pub distance_m: f64,
    pub ascent_m: f64,
    pub descent_m: f64,
    pub has_course_points: bool,
    pub points: Vec<RoutePoint>,
    pub cues: Vec<RouteCue>,
}

/// Lightweight route row returned to the Blaze Routes list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredRouteSummary {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub source_format: String,
    pub distance_m: f64,
    pub ascent_m: f64,
    pub descent_m: f64,
    pub cue_count: usize,
    pub road_segment_count: usize,
    pub has_course_points: bool,
    /// `"cached"`, `"none"`, or `"offline"`.
    pub osm_status: String,
    pub sync_to_watch: bool,
    pub created_at: String,
}

/// Full route payload including geometry, cues, cached OSM corridor roads, and detected climbs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredRouteDetail {
    pub summary: StoredRouteSummary,
    pub points: Vec<RoutePoint>,
    pub cues: Vec<RouteCue>,
    pub roads: Vec<OsmRoadSegment>,
    #[serde(default)]
    pub climbs: Vec<crate::routes::DetectedClimb>,
}

/// Custom aid-station or checkpoint input snapped to the nearest route point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteCheckpointInput {
    pub name: String,
    pub dist_m: f64,
    pub turn_type: TurnType,
}

/// Outcome of syncing enabled `.uroute` files to the watch.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RouteSyncReport {
    pub pushed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub warnings: Vec<String>,
}

/// Sanitize arbitrary text to pure printable ASCII (`0x20..=0x7E`),
/// transliterating common punctuation and accented characters cleanly.
pub fn sanitize_ascii(input: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_len));
    let mut last_space = true;

    for ch in input.chars() {
        let mapped: Option<&str> = match ch {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' => Some("'"),
            '\u{201C}' | '\u{201D}' => Some("\""),
            '\u{2013}' | '\u{2014}' | '\u{2212}' => Some("-"),
            '\u{2026}' => Some("..."),
            '\u{00A0}' | '\t' | '\n' | '\r' => Some(" "),
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => Some("a"),
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => Some("A"),
            'è' | 'é' | 'ê' | 'ë' => Some("e"),
            'È' | 'É' | 'Ê' | 'Ë' => Some("E"),
            'ì' | 'í' | 'î' | 'ï' => Some("i"),
            'Ì' | 'Í' | 'Î' | 'Ï' => Some("I"),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => Some("o"),
            'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => Some("O"),
            'ù' | 'ú' | 'û' | 'ü' => Some("u"),
            'Ù' | 'Ú' | 'Û' | 'Ü' => Some("U"),
            'ç' => Some("c"),
            'Ç' => Some("C"),
            'ñ' => Some("n"),
            'Ñ' => Some("N"),
            'ß' => Some("ss"),
            '°' => Some(" deg"),
            _ if ch.is_ascii_graphic() => None,
            _ if ch == ' ' => Some(" "),
            _ => Some(""),
        };

        if let Some(s) = mapped {
            for b in s.chars() {
                if out.len() >= max_len {
                    break;
                }
                if b == ' ' {
                    if !last_space {
                        out.push(' ');
                        last_space = true;
                    }
                } else {
                    out.push(b);
                    last_space = false;
                }
            }
        } else if out.len() < max_len {
            out.push(ch);
            last_space = false;
        }

        if out.len() >= max_len {
            break;
        }
    }

    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Convert a route name into a safe filesystem slug (max 40 chars).
pub fn slugify_route_name(name: &str) -> String {
    let ascii = sanitize_ascii(name, 64);
    let mut out = String::new();
    for ch in ascii.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "route".to_string()
    } else {
        trimmed.to_string()
    }
}
