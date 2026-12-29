//! Planned route parsing (RunGo TCX / GPX), OSM Overpass corridor clipping,
//! automatic turn cue generation, and `.uroute` v1 binary compilation.

pub mod climbs;
pub mod cues;
pub mod model;
pub mod osm;
pub mod parser;
pub mod provider;
pub mod uroute;

pub use climbs::{detect_climbs, DetectedClimb, MAX_CLIMBS};
pub use cues::synthesize_turn_cues;
pub use model::{
    sanitize_ascii, slugify_route_name, OsmRoadClass, OsmRoadSegment, ParsedRoute,
    RouteCheckpointInput, RouteCue, RoutePoint, RouteSyncReport, StoredRouteDetail,
    StoredRouteSummary, TurnType,
};
pub use osm::{
    fetch_osm_corridor, fetch_osm_corridor_from_url, parse_overpass_json, DEFAULT_CORRIDOR_M,
};
pub use parser::parse_route_file;
pub use provider::{RemoteRouteSummary, RouteProvider};
pub use uroute::{
    compile_uroute, decode_uroute, DecodedUroute, UrouteClimb, UROUTE_CLIMB_SIZE, UROUTE_CUE_SIZE,
    UROUTE_ELEV_SIZE, UROUTE_HEADER_SIZE, UROUTE_MAGIC, UROUTE_ROAD_PT_SIZE, UROUTE_ROAD_SEG_SIZE,
    UROUTE_TRACK_PT_SIZE, UROUTE_VERSION,
};
