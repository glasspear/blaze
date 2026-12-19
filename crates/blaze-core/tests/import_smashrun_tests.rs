use std::fs;
use std::io::Write;

use blaze_core::archive::{import_from_path, ArchiveStore, IngestOutcome, SecretStore};
use blaze_core::fit::import_gpx;
use blaze_core::providers::{
    build_authorize_url, parse_oauth_callback_request, parse_smashrun_activity_detail,
};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::json;
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

fn sample_gpx() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="Test"
  xmlns="http://www.topografix.com/GPX/1/1"
  xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <trk>
    <name>Morning Loop</name>
    <type>running</type>
    <trkseg>
      <trkpt lat="45.0000" lon="-64.5000">
        <ele>10.0</ele>
        <time>2026-12-18T12:00:00Z</time>
        <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>140</gpxtpx:hr><gpxtpx:cad>84</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions>
      </trkpt>
      <trkpt lat="45.0045" lon="-64.5000">
        <ele>14.0</ele>
        <time>2026-12-18T12:02:30Z</time>
        <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>152</gpxtpx:hr><gpxtpx:cad>86</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions>
      </trkpt>
      <trkpt lat="45.0095" lon="-64.5000">
        <ele>18.0</ele>
        <time>2026-12-18T12:05:30Z</time>
        <extensions><gpxtpx:TrackPointExtension><gpxtpx:hr>160</gpxtpx:hr><gpxtpx:cad>88</gpxtpx:cad></gpxtpx:TrackPointExtension></extensions>
      </trkpt>
    </trkseg>
  </trk>
</gpx>"#
}

#[test]
fn gpx_import_parses_distance_hr_elevation_and_splits() {
    let parsed = import_gpx(sample_gpx(), "Fallback").unwrap();
    assert_eq!(parsed.name, "Morning Loop");
    assert_eq!(parsed.sport, "running");
    assert_eq!(parsed.trackpoints.len(), 3);
    assert!(parsed.distance_m > 1000.0 && parsed.distance_m < 1150.0);
    assert_eq!(parsed.duration_ms, 330_000);
    assert_eq!(parsed.avg_hr, Some(150));
    assert_eq!(parsed.max_hr, Some(160));
    assert!(parsed.ascent_m.unwrap_or(0.0) > 7.5);
    assert_eq!(parsed.splits_km.len(), 2); // 1.0 km + 0.056 km partial split
}

#[test]
fn smart_upgrade_replaces_remote_stub_and_preserves_links() {
    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().to_path_buf()).unwrap();

    // Seed a Strava/Intervals summary-only stub at 2026-12-18T12:00:30Z (~1.05 km)
    let stub = store
        .ingest_remote_summary(
            "intervals_icu",
            "i999",
            Some("2026-12-18T12:00:30Z"),
            "Morning Loop",
            "running",
            330_000,
            330_000,
            1056.0,
            Some(150),
            Some(160),
            Some(3.2),
            Some(8.0),
            Some(90),
        )
        .unwrap()
        .unwrap();
    assert_eq!(store.count_summary_only_activities().unwrap(), 1);

    // Import matching GPX (starts 30s earlier -> within ±2 min window)
    let outcome = store
        .ingest_activity_smart("gpx", sample_gpx().as_bytes(), "morning.gpx", "morning")
        .unwrap();
    match outcome {
        IngestOutcome::Upgraded(upgraded) => {
            assert_eq!(upgraded.id, stub.id);
            assert_eq!(upgraded.raw_format, "gpx");
            assert!(upgraded.has_gps);
            assert!(upgraded.uploaded_intervals);
        }
        other => panic!("expected Upgraded, got {other:?}"),
    }
    assert_eq!(store.count_summary_only_activities().unwrap(), 0);
    assert_eq!(store.list_activities().unwrap().len(), 1);

    // Delete single activity cleanly
    assert!(store.delete_activity(&stub.id).unwrap());
    assert!(store.list_activities().unwrap().is_empty());
}

#[test]
fn bulk_zip_import_reads_strava_titles_gzip_and_blocks_traversal() {
    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().to_path_buf()).unwrap();
    let zip_path = dir.path().join("strava_export.zip");

    {
        let file = fs::File::create(&zip_path).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zw.start_file("activities.csv", opts).unwrap();
        zw.write_all(
            b"Activity ID,Activity Name,Filename\n\
              123,\"Trail Tempo, AM\",activities/run1.gpx.gz\n",
        )
        .unwrap();

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        let no_name_gpx = sample_gpx().replace("<name>Morning Loop</name>", "");
        gz.write_all(no_name_gpx.as_bytes()).unwrap();
        let gz_bytes = gz.finish().unwrap();

        zw.start_file("activities/run1.gpx.gz", opts).unwrap();
        zw.write_all(&gz_bytes).unwrap();

        // Malicious zip-slip entry must be skipped safely
        zw.start_file("../../evil.gpx", opts).unwrap();
        zw.write_all(sample_gpx().as_bytes()).unwrap();

        zw.finish().unwrap();
    }

    let rep = import_from_path(&store, &zip_path).unwrap();
    assert_eq!(rep.imported, 1);
    assert_eq!(rep.skipped_unsupported, 2); // activities.csv + ../../evil.gpx
    let list = store.list_activities().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Trail Tempo, AM");
    assert!(list[0].has_gps);
}

#[test]
fn smashrun_parser_handles_column_and_row_oriented_recordings_and_oauth_csrf() {
    let col_detail = json!({
        "startDateTimeUtc": "2026-12-18T12:00:00Z",
        "distance": 1.0,
        "duration": 300,
        "activityType": "running",
        "notes": "Steady 1K test",
        "recordingKeys": ["clockDuration", "latitude", "longitude", "heartRate", "distance"],
        "recordingValues": [
            [0, 60, 120, 180, 240, 300],
            [45.0, 45.001, 45.002, 45.003, 45.004, 45.005],
            [-64.5, -64.5, -64.5, -64.5, -64.5, -64.5],
            [130, 140, 145, 150, 155, 158],
            [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]
        ]
    });
    let parsed_col = parse_smashrun_activity_detail(&col_detail).unwrap();
    assert_eq!(parsed_col.name, "Steady 1K test");
    assert_eq!(parsed_col.trackpoints.len(), 6);
    assert!((parsed_col.distance_m - 1000.0).abs() < 1.0);
    assert_eq!(parsed_col.max_hr, Some(158));
    assert_eq!(parsed_col.splits_km.len(), 1);

    let row_detail = json!({
        "startDateTimeUtc": "2026-12-18T12:00:00Z",
        "distance": 0.5,
        "duration": 150,
        "recordingKeys": ["clockDuration", "latitude", "longitude"],
        "recordingValues": [
            [0, 45.0, -64.5],
            [150, 45.004, -64.5]
        ]
    });
    let parsed_row = parse_smashrun_activity_detail(&row_detail).unwrap();
    assert_eq!(parsed_row.trackpoints.len(), 2);

    let url = build_authorize_url("cid123", "http://127.0.0.1:18423/callback", "state-abc");
    assert!(url.contains("client_id=cid123"));
    assert!(url.contains("state=state-abc"));

    let ok_req = "GET /callback?code=auth999&state=state-abc HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
    assert_eq!(
        parse_oauth_callback_request(ok_req, "state-abc").unwrap(),
        "auth999"
    );

    let bad_state = "GET /callback?code=auth999&state=wrong HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
    assert!(parse_oauth_callback_request(bad_state, "state-abc").is_err());
}

#[test]
fn delete_summary_only_activities_keeps_full_runs() {
    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().to_path_buf()).unwrap();

    store
        .ingest_remote_summary(
            "intervals_icu",
            "stub1",
            Some("2026-12-10T10:00:00Z"),
            "Stub Run",
            "running",
            1_800_000,
            1_800_000,
            5000.0,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
    store
        .ingest_activity_smart("gpx", sample_gpx().as_bytes(), "keep.gpx", "keep")
        .unwrap();

    assert_eq!(store.count_summary_only_activities().unwrap(), 1);
    assert_eq!(store.delete_summary_only_activities().unwrap(), 1);
    assert_eq!(store.count_summary_only_activities().unwrap(), 0);
    assert_eq!(store.list_activities().unwrap().len(), 1);
}

#[test]
fn secret_store_roundtrip_and_owner_only_permissions() {
    let dir = TempDir::new().unwrap();
    let secrets = SecretStore::open_at(dir.path().to_path_buf()).unwrap();
    assert!(secrets.get_intervals_api_key().is_none());
    assert!(secrets.get_smashrun_client_secret().is_none());
    assert!(secrets.get_smashrun_tokens().is_none());

    secrets.set_intervals_api_key("test-key-123").unwrap();
    secrets.set_smashrun_client_secret("sr-secret-456").unwrap();
    let tokens = blaze_core::providers::SmashrunTokens {
        access_token: "acc-789".into(),
        refresh_token: Some("ref-012".into()),
        expires_at_utc: Some(9_999_999_999),
    };
    secrets.set_smashrun_tokens(&tokens).unwrap();

    assert_eq!(
        secrets.get_intervals_api_key().as_deref(),
        Some("test-key-123")
    );
    assert_eq!(
        secrets.get_smashrun_client_secret().as_deref(),
        Some("sr-secret-456")
    );
    assert_eq!(
        secrets.get_smashrun_tokens().unwrap().access_token,
        "acc-789"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(secrets.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    secrets.clear_intervals_api_key().unwrap();
    secrets.clear_smashrun_tokens().unwrap();
    assert!(secrets.get_intervals_api_key().is_none());
    assert!(secrets.get_smashrun_tokens().is_none());
}

#[test]
fn smashrun_personal_token_never_expires_locally_and_roundtrips() {
    let dir = TempDir::new().unwrap();
    let secrets = SecretStore::open_at(dir.path().to_path_buf()).unwrap();
    let token =
        blaze_core::providers::SmashrunTokens::from_personal_token("  pat-xyz-123 \n".into());
    assert_eq!(token.access_token, "pat-xyz-123");
    assert!(token.refresh_token.is_none());
    assert!(token.expires_at_utc.is_none());
    assert!(!token.is_expired());

    secrets.set_smashrun_tokens(&token).unwrap();
    let loaded = secrets.get_smashrun_tokens().unwrap();
    assert_eq!(loaded.access_token, "pat-xyz-123");
    assert!(loaded.refresh_token.is_none());
    assert!(!loaded.is_expired());
}

#[test]
fn smashrun_sport_guard_allows_running_and_rejects_other_sports() {
    use blaze_core::providers::is_smashrun_supported_sport;
    assert!(is_smashrun_supported_sport("running"));
    assert!(is_smashrun_supported_sport("Trail_Running"));
    assert!(is_smashrun_supported_sport("treadmill"));
    assert!(!is_smashrun_supported_sport("training"));
    assert!(!is_smashrun_supported_sport("cycling"));
    assert!(!is_smashrun_supported_sport("walking"));
    assert!(!is_smashrun_supported_sport("generic"));
}
