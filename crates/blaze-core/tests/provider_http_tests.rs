use std::sync::Arc;

use blaze_core::archive::ArchiveStore;
use blaze_core::providers::{
    pull_smashrun_activities, IntervalsProvider, SmashrunProvider, TrainingProvider,
};
use chrono::NaiveDate;
use serde_json::json;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Handler = Arc<dyn Fn(&str) -> (u16, &'static str, String) + Send + Sync>;

async fn spawn_mock_server(handler: Handler) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let h = handler.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (status, reason, body) = h(path);
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (base_url, handle)
}

#[tokio::test]
async fn intervals_provider_handles_401_and_valid_responses() {
    let handler: Handler = Arc::new(|path| {
        if path == "/athlete/0" {
            (
                200,
                "OK",
                json!({
                    "id": "i123",
                    "name": "Test Runner",
                    "sportSettings": [
                        {
                            "types": ["Run"],
                            "max_hr": 192,
                            "lthr": 172,
                            "hr_zones": [140, 152, 162, 172, 192],
                            "threshold_pace": 3.7037,
                            "pace_zones": [78, 88, 95, 101]
                        }
                    ]
                })
                .to_string(),
            )
        } else if path.starts_with("/athlete/0/events") {
            (
                200,
                "OK",
                json!([
                    {
                        "id": 9001,
                        "category": "WORKOUT",
                        "start_date_local": "2026-12-20T00:00:00",
                        "name": "Easy Aerobic 30m",
                        "type": "Run",
                        "description": "- 30m 70% LTHR",
                        "workout_doc": {
                            "steps": [
                                { "duration": 1800, "hr": { "start": 65, "end": 75, "units": "%hr" } }
                            ]
                        }
                    }
                ])
                .to_string(),
            )
        } else {
            (401, "Unauthorized", r#"{"error":"bad key"}"#.to_string())
        }
    });

    let (base_url, server) = spawn_mock_server(handler).await;

    let ok_provider = IntervalsProvider::with_base_url(base_url.clone(), "0".into(), "good".into());
    let acct = ok_provider.test_connection().await.unwrap();
    assert_eq!(acct.id, "i123");
    assert_eq!(acct.name, "Test Runner");

    let planned = ok_provider
        .fetch_planned_workouts(
            NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 26).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].name, "Easy Aerobic 30m");

    let zones = ok_provider.fetch_training_zones().await.unwrap();
    assert_eq!(zones.hr_max, 192);
    assert_eq!(zones.hr_zones, [140, 152, 162, 172]);
    assert_eq!(zones.threshold_pace_sec_per_km, 270);

    let bad_provider = IntervalsProvider::with_base_url(base_url, "i999".into(), "bad".into());
    let err = bad_provider
        .test_connection()
        .await
        .expect_err("expected 401 error");
    assert!(err.to_string().contains("401"), "unexpected error: {err}");

    server.abort();
}

#[tokio::test]
async fn smashrun_provider_handles_200_429_rate_limit_and_400_upload() {
    let handler: Handler = Arc::new(|path| {
        if path == "/my/userinfo" {
            (
                200,
                "OK",
                json!({ "id": 42, "userName": "trailfan" }).to_string(),
            )
        } else if path.starts_with("/my/activities/search/ids") {
            (200, "OK", json!([1001, 1002]).to_string())
        } else if path.starts_with("/my/activities/search") {
            (
                200,
                "OK",
                json!([
                    { "activityId": 1001, "startDateTimeLocal": "2026-12-18T08:00:00-04:00", "distance": 5.0, "duration": 1500 },
                    { "activityId": 1002, "startDateTimeLocal": "2026-12-17T08:00:00-04:00", "distance": 6.0, "duration": 1800 }
                ])
                .to_string(),
            )
        } else if path == "/my/activities/1001" {
            (
                200,
                "OK",
                json!({
                    "activityId": 1001,
                    "startDateTimeLocal": "2026-12-18T08:00:00-04:00",
                    "distance": 5.0,
                    "duration": 1500,
                    "heartRateAverage": 148,
                    "heartRateMax": 162,
                    "elevationGain": 45,
                    "calories": 320,
                    "recordingValues": {
                        "clock": [0, 750, 1500],
                        "distance": [0.0, 2.5, 5.0],
                        "heartRate": [138, 148, 156]
                    }
                })
                .to_string(),
            )
        } else if path == "/my/activities/1002" {
            (
                429,
                "Too Many Requests",
                r#"{"error":"rate limit"}"#.to_string(),
            )
        } else if path.starts_with("/my/activities/") {
            (
                400,
                "Bad Request",
                r#"{"validations":{"invalidFIT":["Not a run"]}}"#.to_string(),
            )
        } else {
            (404, "Not Found", r#"{"error":"not found"}"#.to_string())
        }
    });

    let (base_url, server) = spawn_mock_server(handler).await;
    let provider = SmashrunProvider::with_base_url(base_url, "mock-token".into());

    let acct = provider.test_connection().await.unwrap();
    assert_eq!(acct.id, "42");
    assert_eq!(acct.name, "trailfan");

    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().to_path_buf()).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();

    let rep = pull_smashrun_activities(&store, &provider, 7, today)
        .await
        .unwrap();
    assert_eq!(rep.imported, 1);
    assert!(
        rep.warnings.iter().any(|w| w.contains("250 req/hr")),
        "expected rate limit warning, got: {:?}",
        rep.warnings
    );
    assert_eq!(store.list_activities().unwrap().len(), 1);

    let upload_err = provider
        .upload_activity_fit(b"fake-fit-bytes", "bad.fit")
        .await
        .expect_err("expected HTTP 400 error");
    assert!(
        upload_err.to_string().contains("400"),
        "unexpected upload error: {upload_err}"
    );

    server.abort();
}
