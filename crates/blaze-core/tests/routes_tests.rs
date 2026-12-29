use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use blaze_core::archive::ArchiveStore;
use blaze_core::routes::{
    compile_uroute, decode_uroute, parse_overpass_json, parse_route_file, sanitize_ascii,
    synthesize_turn_cues, OsmRoadClass, OsmRoadSegment, RoutePoint, TurnType, DEFAULT_CORRIDOR_M,
    UROUTE_CLIMB_SIZE, UROUTE_CUE_SIZE, UROUTE_ELEV_SIZE, UROUTE_HEADER_SIZE, UROUTE_ROAD_PT_SIZE,
    UROUTE_ROAD_SEG_SIZE, UROUTE_TRACK_PT_SIZE,
};
use blaze_core::sync_engine::sync_routes;
use blaze_core::transport::{TransportKind, WatchEntry, WatchTransport};
use blaze_core::{BlazeError, Result};
use crc32fast::Hasher;

#[derive(Default)]
struct MockTransport {
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    dirs: Arc<Mutex<Vec<String>>>,
}

impl WatchTransport for MockTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::UsbMassStorage
    }
    fn list_dir(&self, _abs_path: &str) -> Result<Vec<WatchEntry>> {
        Ok(Vec::new())
    }
    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .get(abs_path)
            .cloned()
            .ok_or_else(|| BlazeError::NotFound(abs_path.to_string()))
    }
    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .insert(abs_path.to_string(), data.to_vec());
        Ok(())
    }
    fn delete_file(&self, abs_path: &str) -> Result<()> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .remove(abs_path)
            .ok_or_else(|| BlazeError::NotFound(abs_path.to_string()))?;
        Ok(())
    }
    fn mkdir_all(&self, abs_path: &str) -> Result<()> {
        self.dirs
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .push(abs_path.to_string());
        Ok(())
    }
    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let data = self.read_file(abs_path)?;
        let mut h = Hasher::new();
        h.update(&data);
        Ok((data.len() as u64, h.finalize()))
    }
}

const SAMPLE_RUNGO_TCX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<TrainingCenterDatabase xmlns="http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2">
  <Courses>
    <Course>
      <Name>Pine Trail 5K — Out &amp; Back</Name>
      <Track>
        <Trackpoint>
          <Position><LatitudeDegrees>45.10000</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
          <AltitudeMeters>50.0</AltitudeMeters>
        </Trackpoint>
        <Trackpoint>
          <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
          <AltitudeMeters>55.0</AltitudeMeters>
        </Trackpoint>
        <Trackpoint>
          <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.49900</LongitudeDegrees></Position>
          <AltitudeMeters>60.0</AltitudeMeters>
        </Trackpoint>
        <Trackpoint>
          <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
          <AltitudeMeters>55.0</AltitudeMeters>
        </Trackpoint>
        <Trackpoint>
          <Position><LatitudeDegrees>45.10000</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
          <AltitudeMeters>50.0</AltitudeMeters>
        </Trackpoint>
      </Track>
      <CoursePoint>
        <Name>Right</Name>
        <PointType>Right</PointType>
        <Notes>Turn right onto Pine Trail — watch roots!</Notes>
        <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
      </CoursePoint>
      <CoursePoint>
        <Name>Turnaround</Name>
        <PointType>U-Turn</PointType>
        <Notes>Head back on Pine Trail</Notes>
        <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.49900</LongitudeDegrees></Position>
      </CoursePoint>
      <CoursePoint>
        <Name>Left</Name>
        <PointType>Left</PointType>
        <Notes>Left back to trailhead</Notes>
        <Position><LatitudeDegrees>45.10100</LatitudeDegrees><LongitudeDegrees>-64.50000</LongitudeDegrees></Position>
      </CoursePoint>
    </Course>
  </Courses>
</TrainingCenterDatabase>"#;

#[test]
fn parses_rungo_tcx_with_monotonic_course_points() {
    let parsed = parse_route_file("pine_trail.tcx", SAMPLE_RUNGO_TCX.as_bytes()).unwrap();
    assert_eq!(parsed.source_format, "tcx");
    assert!(parsed.has_course_points);
    assert_eq!(parsed.cues.len(), 3);
    assert_eq!(parsed.cues[0].turn_type, TurnType::Right);
    assert!(parsed.cues[0].text.contains("Pine Trail - watch roots!"));
    assert!(parsed.cues[0].text.is_ascii());
    assert_eq!(parsed.cues[1].turn_type, TurnType::UTurn);
    assert_eq!(parsed.cues[2].turn_type, TurnType::Left);
    // Out-and-back monotonic ordering: cue 0 < cue 1 < cue 2.
    assert!(parsed.cues[0].track_idx < parsed.cues[1].track_idx);
    assert!(parsed.cues[1].track_idx < parsed.cues[2].track_idx);
    assert!(parsed.distance_m > 300.0);
    assert!(parsed.ascent_m >= 9.0);
    assert!(parsed.descent_m >= 9.0);
}

#[test]
fn parses_gpx_and_synthesizes_turn_cues_with_osm_street_name() {
    let gpx = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1">
  <trk><name>City Corner</name><trkseg>
    <trkpt lat="45.1000" lon="-64.5000"><ele>10</ele></trkpt>
    <trkpt lat="45.1005" lon="-64.5000"><ele>11</ele></trkpt>
    <trkpt lat="45.1010" lon="-64.5000"><ele>12</ele></trkpt>
    <trkpt lat="45.1010" lon="-64.4993"><ele>12</ele></trkpt>
    <trkpt lat="45.1010" lon="-64.4986"><ele>12</ele></trkpt>
  </trkseg></trk>
</gpx>"#;

    let parsed = parse_route_file("corner.gpx", gpx.as_bytes()).unwrap();
    assert_eq!(parsed.source_format, "gpx");
    assert!(!parsed.has_course_points);

    let roads = vec![OsmRoadSegment {
        name: Some("Main Street".to_string()),
        class: OsmRoadClass::Minor,
        points: vec![(45.1010, -64.5000), (45.1010, -64.4985)],
    }];
    let cues = synthesize_turn_cues(&parsed.points, &roads);
    assert!(cues.len() >= 2);
    assert_eq!(cues[0].turn_type, TurnType::Right);
    assert!(
        cues[0].text.contains("Main Street"),
        "got: {}",
        cues[0].text
    );
    assert_eq!(cues.last().unwrap().turn_type, TurnType::Finish);
}

#[test]
fn clips_overpass_json_to_corridor() {
    let pts = vec![
        RoutePoint {
            lat: 45.1000,
            lon: -64.5000,
            ele_m: Some(10.0),
            cum_dist_m: 0.0,
        },
        RoutePoint {
            lat: 45.1010,
            lon: -64.5000,
            ele_m: Some(10.0),
            cum_dist_m: 111.3,
        },
    ];
    let json = r#"{
        "elements": [
            {"type":"node","id":1,"lat":45.1000,"lon":-64.4995},
            {"type":"node","id":2,"lat":45.1010,"lon":-64.4995},
            {"type":"node","id":3,"lat":45.2000,"lon":-64.6000},
            {"type":"node","id":4,"lat":45.2010,"lon":-64.6000},
            {"type":"way","id":10,"nodes":[1,2],"tags":{"highway":"residential","name":"Oak Ave"}},
            {"type":"way","id":11,"nodes":[3,4],"tags":{"highway":"primary","name":"Far Hwy"}}
        ]
    }"#;
    let segs = parse_overpass_json(json, &pts, DEFAULT_CORRIDOR_M).unwrap();
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].name.as_deref(), Some("Oak Ave"));
    assert_eq!(segs[0].class, OsmRoadClass::Minor);
}

#[test]
fn compiles_decodes_and_syncs_uroute_binary() {
    let parsed = parse_route_file("pine_trail.tcx", SAMPLE_RUNGO_TCX.as_bytes()).unwrap();
    let roads = vec![OsmRoadSegment {
        name: Some("Pine Trail".to_string()),
        class: OsmRoadClass::Path,
        points: vec![(45.1010, -64.5002), (45.1010, -64.4988)],
    }];
    let tmp = tempfile::tempdir().unwrap();
    let store = ArchiveStore::open_at(tmp.path().to_path_buf()).unwrap();
    let saved = store
        .save_route(&parsed, &parsed.cues, &roads, "cached")
        .unwrap();

    let bin = compile_uroute(&saved).unwrap();
    let expected_len = UROUTE_HEADER_SIZE
        + saved.points.len() * UROUTE_TRACK_PT_SIZE
        + saved.cues.len() * UROUTE_CUE_SIZE
        + saved.roads.len() * UROUTE_ROAD_SEG_SIZE
        + 2 * UROUTE_ROAD_PT_SIZE
        + saved.points.len() * UROUTE_ELEV_SIZE
        + saved.climbs.len() * UROUTE_CLIMB_SIZE
        + 4;
    assert_eq!(bin.len(), expected_len);

    let decoded = decode_uroute(&bin).unwrap();
    assert_eq!(decoded.version, 2);
    assert_eq!(decoded.track_pts.len(), saved.points.len());
    assert_eq!(decoded.track_elev_dm.len(), saved.points.len());
    assert_eq!(decoded.track_elev_dm[0], 500);
    assert_eq!(decoded.cues.len(), saved.cues.len());
    assert_eq!(decoded.road_segs.len(), 1);
    assert_eq!(decoded.road_pts.len(), 2);
    assert!(decoded.name.is_ascii());

    // Corrupting one byte must fail CRC check.
    let mut bad = bin.clone();
    bad[10] ^= 0xFF;
    assert!(matches!(
        decode_uroute(&bad),
        Err(BlazeError::CrcMismatch { .. })
    ));

    // Sync to mock watch: push -> unchanged -> disable -> removed.
    let transport = MockTransport::default();
    let r1 = sync_routes(&transport, &store).unwrap();
    assert_eq!(r1.pushed, 1);
    assert_eq!(r1.unchanged, 0);

    let r2 = sync_routes(&transport, &store).unwrap();
    assert_eq!(r2.pushed, 0);
    assert_eq!(r2.unchanged, 1);

    store.set_route_sync(&saved.summary.id, false).unwrap();
    let r3 = sync_routes(&transport, &store).unwrap();
    assert_eq!(r3.removed, 1);

    assert_eq!(
        sanitize_ascii("Café — Trail’s End", 47),
        "Cafe - Trail's End"
    );
}
