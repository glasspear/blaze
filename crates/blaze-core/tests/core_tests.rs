use std::fs;

use async_trait::async_trait;
use blaze_core::archive::ArchiveStore;
use blaze_core::fit::crc::fit_crc;
use blaze_core::fit::{
    decode_workout, encode_workout, encode_workout_with_timestamp, export_gpx, export_tcx,
    import_tcx, parse_activity_fit, ComplianceStatus, FitSport, FitSubSport, ParsedActivity,
    StepEnd, StepIntensity, StepTarget, TrackPoint, WorkoutProgram, WorkoutStep,
};
use blaze_core::providers::intervals::convert_workout_doc;
use blaze_core::providers::{PlannedWorkout, ProviderAccount, TrainingProvider, UploadResult};
use blaze_core::sync_engine::{list_watch_workouts, sync_all};
use blaze_core::transport::usb_serial::{
    parse_dev_apps, parse_dev_info, parse_dev_mem, validate_uapp_crc, DevStreamParser,
};
use blaze_core::transport::{UsbMassStorageTransport, WatchTransport};
use chrono::{NaiveDate, TimeZone, Utc};
use serde_json::json;
use tempfile::TempDir;

fn sample_interval_workout() -> WorkoutProgram {
    WorkoutProgram {
        name: "Threshold 4x4m".into(),
        description: "Warmup, 4x4m at threshold, cooldown".into(),
        sport: FitSport::Running,
        sub_sport: FitSubSport::Street,
        degraded: false,
        steps: vec![
            WorkoutStep {
                index: 0,
                name: "Warmup".into(),
                notes: "Easy jog".into(),
                end: StepEnd::TimeMs { ms: 600_000 },
                target: StepTarget::HeartRateZone { zone: 2 },
                intensity: StepIntensity::Warmup,
                degraded: false,
            },
            WorkoutStep {
                index: 1,
                name: "Threshold".into(),
                notes: "Hold steady".into(),
                end: StepEnd::DistanceCm { cm: 100_000 },
                target: StepTarget::SpeedMmps {
                    low: 3800,
                    high: 4100,
                },
                intensity: StepIntensity::Active,
                degraded: false,
            },
            WorkoutStep {
                index: 2,
                name: "Recovery".into(),
                notes: "Easy float".into(),
                end: StepEnd::TimeMs { ms: 120_000 },
                target: StepTarget::HeartRateBpm {
                    low: 125,
                    high: 145,
                },
                intensity: StepIntensity::Recovery,
                degraded: false,
            },
            WorkoutStep {
                index: 3,
                name: "Repeat 4x".into(),
                notes: String::new(),
                end: StepEnd::Repeat {
                    from_index: 1,
                    count: 4,
                },
                target: StepTarget::Open,
                intensity: StepIntensity::Active,
                degraded: false,
            },
            WorkoutStep {
                index: 4,
                name: "Cooldown".into(),
                notes: "Walk/jog".into(),
                end: StepEnd::Open,
                target: StepTarget::HeartRatePctMax { low: 60, high: 70 },
                intensity: StepIntensity::Cooldown,
                degraded: false,
            },
        ],
    }
}

#[test]
fn workout_fit_roundtrip() {
    let orig = sample_interval_workout();
    let encoded = encode_workout(&orig).expect("encode should succeed");
    let decoded = decode_workout(&encoded).expect("decode should succeed");

    assert_eq!(decoded.name, orig.name);
    assert_eq!(decoded.sport, orig.sport);
    assert_eq!(decoded.sub_sport, orig.sub_sport);
    assert_eq!(decoded.steps.len(), orig.steps.len());
    assert_eq!(
        decoded.steps[0].target,
        StepTarget::HeartRateZone { zone: 2 }
    );
    assert_eq!(
        decoded.steps[1].target,
        StepTarget::SpeedMmps {
            low: 3800,
            high: 4100
        }
    );
    assert_eq!(
        decoded.steps[2].target,
        StepTarget::HeartRateBpm {
            low: 125,
            high: 145
        }
    );
    assert_eq!(
        decoded.steps[3].end,
        StepEnd::Repeat {
            from_index: 1,
            count: 4
        }
    );
    assert_eq!(
        decoded.steps[4].target,
        StepTarget::HeartRatePctMax { low: 60, high: 70 }
    );
    assert!(!decoded.degraded);
}

#[test]
fn workout_validation_rejects_bad_repeat() {
    let mut bad = sample_interval_workout();
    bad.steps[3].end = StepEnd::Repeat {
        from_index: 3, // non-earlier!
        count: 2,
    };
    assert!(encode_workout(&bad).is_err());
}

#[test]
fn workout_totals_expand_repeats() {
    let w = sample_interval_workout();
    let (time_ms, dist_cm, instances) = w.totals();
    // 600s warmup + 4*(1km + 120s) + open cooldown = 1080s, 4000m, 10 steps
    assert_eq!(time_ms, 1_080_000);
    assert_eq!(dist_cm, 400_000);
    assert_eq!(instances, 10);
}

#[test]
fn intervals_workout_doc_conversion() {
    let doc = json!({
        "steps": [
            { "warmup": true, "duration": 600, "hr": { "units": "hr_zone", "value": 2 }, "text": "Easy WU" },
            {
                "reps": 3,
                "steps": [
                    { "distance": 800, "pace": { "start": 4.0, "end": 4.3 }, "text": "800m hard" },
                    { "duration": 90, "intensity": "recovery", "hr": { "units": "bpm", "start": 120, "end": 140 } }
                ]
            },
            { "cooldown": true, "duration": 300, "text": "CD" }
        ]
    });

    let (prog, notes) = convert_workout_doc("Track 3x800", "Fast track work", "Track", &doc);
    assert!(notes.is_empty());
    assert_eq!(prog.sport, FitSport::Running);
    assert_eq!(prog.sub_sport, FitSubSport::Track);
    assert_eq!(prog.steps.len(), 5);
    assert_eq!(
        prog.steps[3].end,
        StepEnd::Repeat {
            from_index: 1,
            count: 3
        }
    );
    let encoded = encode_workout(&prog).expect("intervals workout should encode");
    let decoded = decode_workout(&encoded).expect("intervals workout should decode");
    assert_eq!(decoded.steps.len(), 5);
}

#[test]
fn gpx_tcx_export_and_import_roundtrip() {
    let t0 = Utc.with_ymd_and_hms(2026, 12, 19, 8, 0, 0).unwrap();
    let act = ParsedActivity {
        started_at: Some(t0),
        name: "Morning Run".into(),
        sport: "running".into(),
        subsport: "street".into(),
        duration_ms: 600_000,
        elapsed_ms: 600_000,
        distance_m: 2000.0,
        avg_hr: Some(150),
        max_hr: Some(165),
        avg_speed_mps: Some(3.33),
        ascent_m: Some(25.0),
        descent_m: Some(25.0),
        calories: Some(180),
        trackpoints: vec![
            TrackPoint {
                timestamp: Some(t0),
                elapsed_s: 0.0,
                lat: Some(45.1),
                lon: Some(-64.5),
                distance_m: Some(0.0),
                speed_mps: Some(3.2),
                altitude_m: Some(50.0),
                hr: Some(140),
                cadence: Some(170),
            },
            TrackPoint {
                timestamp: Some(t0 + chrono::Duration::seconds(300)),
                elapsed_s: 300.0,
                lat: Some(45.105),
                lon: Some(-64.505),
                distance_m: Some(1000.0),
                speed_mps: Some(3.33),
                altitude_m: Some(60.0),
                hr: Some(150),
                cadence: Some(172),
            },
            TrackPoint {
                timestamp: Some(t0 + chrono::Duration::seconds(600)),
                elapsed_s: 600.0,
                lat: Some(45.11),
                lon: Some(-64.51),
                distance_m: Some(2000.0),
                speed_mps: Some(3.4),
                altitude_m: Some(50.0),
                hr: Some(160),
                cadence: Some(174),
            },
        ],
        laps: Vec::new(),
        splits_km: Vec::new(),
        splits_mi: Vec::new(),
        step_compliance: Vec::new(),
        has_workout: false,
    };

    let gpx = export_gpx(&act);
    assert!(gpx.contains("<gpx"));
    assert!(gpx.contains("Morning Run"));
    assert!(gpx.contains("<gpxtpx:hr>150</gpxtpx:hr>"));

    let tcx = export_tcx(&act);
    let imported = import_tcx(&tcx, "Morning Run").expect("tcx import should succeed");
    assert_eq!(imported.trackpoints.len(), 3);
    assert_eq!(imported.splits_km.len(), 2);
    assert_eq!(imported.avg_hr, Some(150));
}

struct MockProvider {
    workouts: Vec<PlannedWorkout>,
}

#[async_trait]
impl TrainingProvider for MockProvider {
    fn id(&self) -> &'static str {
        "intervals_icu"
    }
    fn display_name(&self) -> &'static str {
        "Mock Intervals"
    }
    async fn test_connection(&self) -> blaze_core::Result<ProviderAccount> {
        Ok(ProviderAccount {
            id: "0".into(),
            name: "Tester".into(),
        })
    }
    async fn fetch_planned_workouts(
        &self,
        _oldest: NaiveDate,
        _newest: NaiveDate,
    ) -> blaze_core::Result<Vec<PlannedWorkout>> {
        Ok(self.workouts.clone())
    }
    async fn upload_activity(
        &self,
        _fit_bytes: &[u8],
        _filename: &str,
        external_id: &str,
        _name: &str,
    ) -> blaze_core::Result<UploadResult> {
        Ok(UploadResult {
            remote_id: external_id.into(),
            already_existed: false,
        })
    }
}

#[tokio::test]
async fn sync_pushes_updates_removes_and_prunes() {
    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    fs::create_dir_all(watch_dir.path().join("Apps/Running/Activity")).unwrap();
    fs::create_dir_all(watch_dir.path().join("Workouts/Schedule")).unwrap();

    let transport = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    // Seed an old workout (> 7 days ago) that should be pruned
    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let old_bytes = encode_workout(&sample_interval_workout()).unwrap();
    transport
        .write_file("/Workouts/Schedule/2026-12-01.fit", &old_bytes)
        .unwrap();

    // First sync pushes 2026-12-20 and prunes 2026-12-01
    let prov = MockProvider {
        workouts: vec![PlannedWorkout {
            provider_id: "intervals_icu".into(),
            external_event_id: "ev1".into(),
            date: NaiveDate::from_ymd_opt(2026, 12, 20),
            name: "Threshold 4x4m".into(),
            description: String::new(),
            sport: "Run".into(),
            program: sample_interval_workout(),
            raw_fit: None,
            degraded_notes: Vec::new(),
        }],
    };
    let rep1 = sync_all(&transport, &store, Some(&prov), today)
        .await
        .unwrap();
    assert_eq!(rep1.workouts_pushed, 1);
    assert_eq!(rep1.workouts_removed, 1); // pruned 2026-12-01
    assert_eq!(list_watch_workouts(&transport).unwrap().len(), 1);

    // Second sync with same workout reports unchanged
    let rep2 = sync_all(&transport, &store, Some(&prov), today)
        .await
        .unwrap();
    assert_eq!(rep2.workouts_pushed, 0);
    assert_eq!(rep2.workouts_unchanged, 1);

    // Third sync with empty calendar removes Blaze-managed 2026-12-20
    let empty_prov = MockProvider { workouts: vec![] };
    let rep3 = sync_all(&transport, &store, Some(&empty_prov), today)
        .await
        .unwrap();
    assert_eq!(rep3.workouts_removed, 1);
    assert_eq!(list_watch_workouts(&transport).unwrap().len(), 0);
}

#[tokio::test]
async fn sync_auto_removes_completed_scheduled_workout() {
    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    fs::create_dir_all(watch_dir.path().join("Apps/Running/Activity")).unwrap();
    fs::create_dir_all(watch_dir.path().join("Workouts/Schedule")).unwrap();

    let transport = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    let today = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
    let tomorrow = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    let wf_bytes = encode_workout(&sample_interval_workout()).unwrap();
    transport
        .write_file("/Workouts/Schedule/2026-12-23.fit", &wf_bytes)
        .unwrap();

    // Seed a completed activity on today's date via ingest_remote_summary
    store
        .ingest_remote_summary(
            "intervals_icu",
            "ev-done",
            Some("2026-12-23T12:00:00+00:00"),
            "Completed Run",
            "running",
            1_800_000,
            1_800_000,
            5_000.0,
            Some(148),
            Some(165),
            Some(2.77),
            Some(20.0),
            Some(320),
        )
        .unwrap();

    let prov = MockProvider {
        workouts: vec![
            PlannedWorkout {
                provider_id: "intervals_icu".into(),
                external_event_id: "ev-today".into(),
                date: Some(today),
                name: "Today Easy".into(),
                description: String::new(),
                sport: "Run".into(),
                program: sample_interval_workout(),
                raw_fit: None,
                degraded_notes: Vec::new(),
            },
            PlannedWorkout {
                provider_id: "intervals_icu".into(),
                external_event_id: "ev-tomorrow".into(),
                date: Some(tomorrow),
                name: "Tomorrow Tempo".into(),
                description: String::new(),
                sport: "Run".into(),
                program: sample_interval_workout(),
                raw_fit: None,
                degraded_notes: Vec::new(),
            },
        ],
    };

    let rep = sync_all(&transport, &store, Some(&prov), today)
        .await
        .unwrap();
    assert_eq!(rep.workouts_pushed, 1); // only tomorrow
    assert_eq!(rep.workouts_removed, 1); // removed today
    let remaining = list_watch_workouts(&transport).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].file_name, "2026-12-24.fit");
}

#[test]
fn serial_protocol_parsers_work() {
    let info = parse_dev_info("4 on 1.7.0", "/dev/cu.usbmodem1").unwrap();
    assert_eq!(info.protocol, 4);
    assert!(info.developer_on);
    assert_eq!(info.firmware.as_deref(), Some("1.7.0"));

    let apps = parse_dev_apps(&[
        "12\tActivity\tABCDEF0123456789\t/Apps/Running/Running.uapp\tRunning".into(),
    ]);
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].name, "Running");

    let mem = parse_dev_mem(&[
        "sys_heap free=102400 total=262144 min_ever=90000 peak_used=172144".into(),
        "os_heap free=40960 total=65536 min_ever=32000".into(),
        "isr_stack used=512 usable=2048".into(),
        "task stack_free_min=4096 priority=3 state=B GUI Task".into(),
    ]);
    assert_eq!(mem.sys_heap.unwrap().free, 102400);
    assert_eq!(mem.tasks[0].name, "GUI Task");

    let mut parser = DevStreamParser::default();
    let mut logs = Vec::new();
    parser.push(b"\x1b[32m#OK 4 on 1.7.0\r\n\x1eHELLO LOG\x1f#OK\n", |l| {
        logs.push(String::from_utf8_lossy(l).to_string());
    });
    assert_eq!(parser.next_line().as_deref(), Some("#OK 4 on 1.7.0"));
    assert_eq!(parser.next_line().as_deref(), Some("#OK"));
    assert_eq!(logs, vec!["HELLO LOG"]);

    // uapp crc helper
    let mut fake_uapp = b"fake-elf-payload".to_vec();
    let crc = crc32fast::hash(&fake_uapp);
    fake_uapp.extend_from_slice(&crc.to_le_bytes());
    assert_eq!(validate_uapp_crc(&fake_uapp).unwrap(), crc);
}

fn write_fit_def(buf: &mut Vec<u8>, local: u8, global: u16, fields: &[(u8, u8, u8)]) {
    buf.push(0x40 | (local & 0x0F));
    buf.push(0);
    buf.push(0); // little-endian
    buf.extend_from_slice(&global.to_le_bytes());
    buf.push(fields.len() as u8);
    for &(n, sz, bt) in fields {
        buf.push(n);
        buf.push(sz);
        buf.push(bt);
    }
}

fn build_sample_activity_fit() -> Vec<u8> {
    let mut data = Vec::new();
    let t0: u32 = 1_166_500_000; // FIT timestamp

    // FileId (0): type=4 (activity), manufacturer=351, product=1, time_created
    write_fit_def(
        &mut data,
        0,
        0,
        &[(0, 1, 0x00), (1, 2, 0x84), (2, 2, 0x84), (4, 4, 0x86)],
    );
    data.push(0);
    data.push(4);
    data.extend_from_slice(&351u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&t0.to_le_bytes());

    // Workout (26): sport=1, num_valid_steps=1, wkt_name (16B)
    write_fit_def(
        &mut data,
        1,
        26,
        &[(4, 1, 0x00), (6, 2, 0x84), (8, 16, 0x07)],
    );
    data.push(1);
    data.push(1);
    data.extend_from_slice(&1u16.to_le_bytes());
    let mut wname = [0u8; 16];
    wname[..8].copy_from_slice(b"Tempo 2k");
    data.extend_from_slice(&wname);

    // WorkoutStep (27): idx=0, name(16B), dur_type=1, dur_val=200000, tgt_type=1, tgt_val=0, low=240 (140bpm), high=260 (160bpm), intensity=0
    write_fit_def(
        &mut data,
        2,
        27,
        &[
            (254, 2, 0x84),
            (0, 16, 0x07),
            (1, 1, 0x00),
            (2, 4, 0x86),
            (3, 1, 0x00),
            (4, 4, 0x86),
            (5, 4, 0x86),
            (6, 4, 0x86),
            (7, 1, 0x00),
        ],
    );
    data.push(2);
    data.extend_from_slice(&0u16.to_le_bytes());
    let mut sname = [0u8; 16];
    sname[..5].copy_from_slice(b"Tempo");
    data.extend_from_slice(&sname);
    data.push(1);
    data.extend_from_slice(&200_000u32.to_le_bytes());
    data.push(1);
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&240u32.to_le_bytes());
    data.extend_from_slice(&260u32.to_le_bytes());
    data.push(0);

    // Record (20): timestamp, lat(s32), lon(s32), hr(u8), distance(u32 scale 100), enhanced_speed(u32 scale 1000)
    write_fit_def(
        &mut data,
        3,
        20,
        &[
            (253, 4, 0x86),
            (0, 4, 0x85),
            (1, 4, 0x85),
            (3, 1, 0x02),
            (5, 4, 0x86),
            (73, 4, 0x86),
        ],
    );
    let deg_to_semi = 2_147_483_648.0 / 180.0;
    let pts = [
        (0u32, 45.100_f64, -64.500_f64, 150u8, 0u32, 3333u32),
        (300, 45.105, -64.505, 150, 100_000, 3333),
        (600, 45.110, -64.510, 150, 200_000, 3333),
    ];
    for (dt, lat, lon, hr, dist_cm, spd_mmps) in pts {
        data.push(3);
        data.extend_from_slice(&(t0 + dt).to_le_bytes());
        data.extend_from_slice(&((lat * deg_to_semi).round() as i32).to_le_bytes());
        data.extend_from_slice(&((lon * deg_to_semi).round() as i32).to_le_bytes());
        data.push(hr);
        data.extend_from_slice(&dist_cm.to_le_bytes());
        data.extend_from_slice(&spd_mmps.to_le_bytes());
    }

    // Lap (19): message_index, timestamp, start_time, total_elapsed_time, total_timer_time, total_distance, avg_hr, max_hr, wkt_step_index
    write_fit_def(
        &mut data,
        4,
        19,
        &[
            (254, 2, 0x84),
            (253, 4, 0x86),
            (2, 4, 0x86),
            (7, 4, 0x86),
            (8, 4, 0x86),
            (9, 4, 0x86),
            (15, 1, 0x02),
            (16, 1, 0x02),
            (71, 2, 0x84),
        ],
    );
    data.push(4);
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&(t0 + 600).to_le_bytes());
    data.extend_from_slice(&t0.to_le_bytes());
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&200_000u32.to_le_bytes());
    data.push(150);
    data.push(155);
    data.extend_from_slice(&0u16.to_le_bytes());

    // Session (18): timestamp, start_time, sport, total_elapsed_time, total_timer_time, total_distance, avg_hr, max_hr
    write_fit_def(
        &mut data,
        5,
        18,
        &[
            (253, 4, 0x86),
            (2, 4, 0x86),
            (5, 1, 0x00),
            (7, 4, 0x86),
            (8, 4, 0x86),
            (9, 4, 0x86),
            (16, 1, 0x02),
            (17, 1, 0x02),
        ],
    );
    data.push(5);
    data.extend_from_slice(&(t0 + 600).to_le_bytes());
    data.extend_from_slice(&t0.to_le_bytes());
    data.push(1);
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&200_000u32.to_le_bytes());
    data.push(150);
    data.push(155);

    let mut file = Vec::with_capacity(14 + data.len() + 2);
    file.push(14);
    file.push(0x20);
    file.extend_from_slice(&2132u16.to_le_bytes());
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(b".FIT");
    let hdr_crc = fit_crc(&file);
    file.extend_from_slice(&hdr_crc.to_le_bytes());
    file.extend_from_slice(&data);
    let file_crc = fit_crc(&file);
    file.extend_from_slice(&file_crc.to_le_bytes());
    file
}

#[tokio::test]
async fn activity_fit_parse_and_pull_sync() {
    let fit_bytes = build_sample_activity_fit();
    let parsed = parse_activity_fit(&fit_bytes, "activity_001").expect("parse should succeed");

    let p0 = &parsed.trackpoints[0];
    assert!((p0.lat.unwrap() - 45.1).abs() < 0.001);
    assert!((p0.lon.unwrap() - (-64.5)).abs() < 0.001);
    assert!((parsed.distance_m - 2000.0).abs() < 1.0);
    assert_eq!(parsed.duration_ms, 600_000);
    assert_eq!(parsed.avg_hr, Some(150));
    assert!(parsed.splits_km.len() >= 2);
    assert_eq!(parsed.step_compliance.len(), 1);
    assert_eq!(parsed.step_compliance[0].step_index, 0);
    assert_eq!(parsed.step_compliance[0].status, ComplianceStatus::OnTarget);

    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    let transport = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    transport
        .write_file("/Apps/Running/Activity/202612/activity_001.fit", &fit_bytes)
        .unwrap();

    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let rep1 = sync_all(&transport, &store, None, today).await.unwrap();
    assert_eq!(rep1.activities_pulled, 1);
    assert_eq!(store.list_activities().unwrap().len(), 1);

    // Second sync deduplicates
    let rep2 = sync_all(&transport, &store, None, today).await.unwrap();
    assert_eq!(rep2.activities_pulled, 0);
}

#[test]
fn settings_persist_theme_accent_and_autosync() {
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    let defaults = store.get_settings().unwrap();
    assert_eq!(defaults.theme_mode, "system");
    assert_eq!(defaults.accent_color, "pine");
    assert!(defaults.auto_sync_on_connect);

    let mut updated = defaults;
    updated.theme_mode = "light".into();
    updated.accent_color = "violet".into();
    updated.auto_sync_on_connect = false;
    store.save_settings(&updated).unwrap();

    let loaded = store.get_settings().unwrap();
    assert_eq!(loaded.theme_mode, "light");
    assert_eq!(loaded.accent_color, "violet");
    assert!(!loaded.auto_sync_on_connect);
}

#[test]
fn remote_summary_ingests_and_deduplicates() {
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    let added = store
        .ingest_remote_summary(
            "intervals_icu",
            "i999",
            Some("2026-12-10T07:00:00Z"),
            "Past Tempo Run",
            "run",
            1_800_000,
            1_800_000,
            6000.0,
            Some(152),
            Some(168),
            Some(3.33),
            Some(45.0),
            Some(410),
        )
        .unwrap();
    assert!(added.is_some());
    assert!(store.has_remote_upload("intervals_icu", "i999").unwrap());

    // Duplicate remote ID is ignored
    let dup = store
        .ingest_remote_summary(
            "intervals_icu",
            "i999",
            Some("2026-12-10T07:00:00Z"),
            "Past Tempo Run",
            "run",
            1_800_000,
            1_800_000,
            6000.0,
            Some(152),
            Some(168),
            Some(3.33),
            Some(45.0),
            Some(410),
        )
        .unwrap();
    assert!(dup.is_none());

    let detail = store.load_activity_detail(&added.unwrap().id).unwrap();
    assert_eq!(detail.name, "Past Tempo Run");
    assert!((detail.distance_m - 6000.0).abs() < 0.1);
}

#[test]
fn haversine_computes_splits_without_record_distance() {
    use blaze_core::fit::activity_reader::haversine_m;
    let d = haversine_m(45.0, -64.5, 45.01, -64.5);
    assert!(d > 1050.0 && d < 1150.0, "expected ~1112m, got {d}");
}

#[tokio::test]
async fn pull_activities_surfaces_corrupt_fit_warning() {
    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    let transport = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    transport
        .write_file("/Apps/Running/Activity/202612/bad.fit", b"not-a-fit-file")
        .unwrap();

    let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
    let rep = sync_all(&transport, &store, None, today).await.unwrap();
    assert_eq!(rep.activities_pulled, 0);
    assert!(rep.warnings.iter().any(|w| w.contains("bad.fit")));
}

#[test]
fn parses_una_activity_writer_fit_with_dev_fields() {
    let mut data = Vec::new();
    let t0: u32 = 1_166_500_000;

    // FileId (0): type=4 (activity), manufacturer=351, product=1, serial=0, time_created, product_name
    write_fit_def(
        &mut data,
        0,
        0,
        &[
            (0, 1, 0x00),
            (1, 2, 0x84),
            (2, 2, 0x84),
            (3, 4, 0x8C),
            (4, 4, 0x86),
            (8, 10, 0x07),
        ],
    );
    data.push(0);
    data.push(4);
    data.extend_from_slice(&351u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&t0.to_le_bytes());
    data.extend_from_slice(b"UNA Watch\0");

    // DeveloperDataId (207): app_id(16), dev_data_index(1)
    write_fit_def(&mut data, 1, 207, &[(1, 16, 0x0D), (3, 1, 0x02)]);
    data.push(1);
    data.extend_from_slice(b"0123456789ABCDEF");
    data.push(0);

    // FieldDescription (206): hr_source with empty units ""
    write_fit_def(
        &mut data,
        2,
        206,
        &[
            (0, 1, 0x02),
            (1, 1, 0x02),
            (2, 1, 0x02),
            (3, 10, 0x07),
            (8, 1, 0x07),
        ],
    );
    data.push(2);
    data.push(0);
    data.push(2); // field def num 2
    data.push(2); // uint8
    data.extend_from_slice(b"hr_source\0");
    data.push(0); // empty units string

    // Record (20) with developer field flag (0x20), NO Record::Distance
    data.push(0x40 | 0x20 | 3);
    data.push(0);
    data.push(0);
    data.extend_from_slice(&20u16.to_le_bytes());
    data.push(5); // 5 native fields
    for &(n, sz, bt) in &[
        (253u8, 4u8, 0x86u8), // timestamp
        (0, 4, 0x85),         // position_lat
        (1, 4, 0x85),         // position_long
        (73, 4, 0x86),        // enhanced_speed
        (3, 1, 0x02),         // heart_rate
    ] {
        data.push(n);
        data.push(sz);
        data.push(bt);
    }
    data.push(1); // 1 dev field
    data.push(2); // field def num 2 (hr_source)
    data.push(1); // size 1
    data.push(0); // dev data index 0

    let deg_to_semi = 2_147_483_648.0 / 180.0;
    let pts = [
        (0u32, 45.100_f64, -64.500_f64, 3333u32, 148u8, 1u8),
        (150, 45.105, -64.505, 3333, 150, 1),
        (300, 45.110, -64.510, 3333, 152, 1),
        (450, 45.115, -64.515, 3333, 154, 1),
        (600, 45.120, -64.520, 3333, 156, 1),
    ];
    for (dt, lat, lon, spd_mmps, hr, hr_src) in pts {
        data.push(3);
        data.extend_from_slice(&(t0 + dt).to_le_bytes());
        data.extend_from_slice(&((lat * deg_to_semi).round() as i32).to_le_bytes());
        data.extend_from_slice(&((lon * deg_to_semi).round() as i32).to_le_bytes());
        data.extend_from_slice(&spd_mmps.to_le_bytes());
        data.push(hr);
        data.push(hr_src);
    }

    // Session (18)
    write_fit_def(
        &mut data,
        4,
        18,
        &[
            (253, 4, 0x86),
            (2, 4, 0x86),
            (5, 1, 0x00),
            (7, 4, 0x86),
            (8, 4, 0x86),
            (9, 4, 0x86),
            (16, 1, 0x02),
            (17, 1, 0x02),
        ],
    );
    data.push(4);
    data.extend_from_slice(&(t0 + 600).to_le_bytes());
    data.extend_from_slice(&t0.to_le_bytes());
    data.push(1);
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&600_000u32.to_le_bytes());
    data.extend_from_slice(&270_000u32.to_le_bytes());
    data.push(152);
    data.push(156);

    // Header with profileVersion = 0 (matches ActivityWriter.cpp!)
    let mut file = Vec::with_capacity(14 + data.len() + 2);
    file.push(14);
    file.push(0x20);
    file.extend_from_slice(&0u16.to_le_bytes()); // profileVersion = 0
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(b".FIT");
    let hdr_crc = fit_crc(&file);
    file.extend_from_slice(&hdr_crc.to_le_bytes());
    file.extend_from_slice(&data);
    let file_crc = fit_crc(&file);
    file.extend_from_slice(&file_crc.to_le_bytes());

    let parsed =
        parse_activity_fit(&file, "una_watch_run").expect("UNA ActivityWriter FIT should parse");
    assert_eq!(parsed.trackpoints.len(), 5);
    assert!((parsed.trackpoints[0].lat.unwrap() - 45.1).abs() < 0.001);
    assert!((parsed.distance_m - 2700.0).abs() < 1.0);
    assert_eq!(parsed.duration_ms, 600_000);
    assert_eq!(parsed.avg_hr, Some(152));
    assert!(!parsed.splits_km.is_empty());
}

#[test]
fn skips_strava_redacted_stubs_in_intervals_history() {
    use blaze_core::providers::intervals::parse_past_activities_json;
    let items = vec![
        json!({
            "id": "i100",
            "source": "STRAVA",
            "_note": "STRAVA activities are not available via the API"
        }),
        json!({
            "id": "i200",
            "source": "UPLOAD",
            "name": "Morning Trail Run",
            "type": "TrailRun",
            "start_date_local": "2026-12-18T07:30:00",
            "moving_time": 3600,
            "distance": 10000.0,
            "average_heartrate": 148
        }),
    ];
    let batch = parse_past_activities_json(&items);
    assert_eq!(batch.skipped_strava, 1);
    assert_eq!(batch.activities.len(), 1);
    assert_eq!(batch.activities[0].name, "Morning Trail Run");
}

#[test]
fn synthesizes_fallback_workout_when_no_steps() {
    use blaze_core::providers::intervals::synthesize_fallback_workout;
    let w = synthesize_fallback_workout(
        "Easy Shakeout",
        "Keep it relaxed",
        "Run",
        Some(1800.0),
        None,
    );
    assert_eq!(w.steps.len(), 1);
    assert_eq!(w.steps[0].end, StepEnd::TimeMs { ms: 1_800_000 });
    assert!(encode_workout(&w).is_ok());
}

#[test]
fn parses_intervals_streams_json() {
    use blaze_core::providers::intervals::{parse_intervals_streams_json, RemoteActivitySummary};
    let summary = RemoteActivitySummary {
        remote_id: "i500".into(),
        started_at: Some("2026-12-18T08:00:00Z".into()),
        name: "Streamed Run".into(),
        sport: "run".into(),
        duration_ms: 600_000,
        elapsed_ms: 600_000,
        distance_m: 2000.0,
        avg_hr: Some(150),
        max_hr: Some(165),
        avg_speed_mps: Some(3.33),
        ascent_m: Some(18.0),
        calories: Some(210),
    };
    let streams = json!([
        { "type": "time", "data": [0, 300, 600] },
        { "type": "latlng", "data": [[45.10, -64.50], [45.105, -64.505], [45.11, -64.51]] },
        { "type": "distance", "data": [0.0, 1000.0, 2000.0] },
        { "type": "heartrate", "data": [140, 152, 160] },
        { "type": "altitude", "data": [40.0, 52.0, 46.0] },
        { "type": "velocity_smooth", "data": [3.2, 3.35, 3.4] }
    ]);
    let parsed = parse_intervals_streams_json(&streams, &summary).expect("should parse streams");
    assert_eq!(parsed.trackpoints.len(), 3);
    assert_eq!(parsed.trackpoints[0].lat, Some(45.10));
    assert_eq!(parsed.trackpoints[1].hr, Some(152));
    assert_eq!(parsed.splits_km.len(), 2);
}

#[test]
fn upgrades_remote_summary_to_fit_and_streams() {
    use blaze_core::providers::intervals::{parse_intervals_streams_json, RemoteActivitySummary};
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    let added = store
        .ingest_remote_summary(
            "intervals_icu",
            "i777",
            Some("2026-12-18T08:00:00Z"),
            "Upgrade Test",
            "run",
            600_000,
            600_000,
            2000.0,
            Some(150),
            Some(160),
            Some(3.33),
            None,
            None,
        )
        .unwrap()
        .unwrap();

    let found = store
        .find_remote_only_activity("intervals_icu", "i777")
        .unwrap();
    assert_eq!(found.as_deref(), Some(added.id.as_str()));

    let summary = RemoteActivitySummary {
        remote_id: "i777".into(),
        started_at: Some("2026-12-18T08:00:00Z".into()),
        name: "Upgrade Test".into(),
        sport: "run".into(),
        duration_ms: 600_000,
        elapsed_ms: 600_000,
        distance_m: 2000.0,
        avg_hr: Some(150),
        max_hr: Some(160),
        avg_speed_mps: Some(3.33),
        ascent_m: None,
        calories: None,
    };
    let streams = json!([
        { "type": "time", "data": [0, 300, 600] },
        { "type": "latlng", "data": [45.10, 45.105, 45.11], "data2": [-64.50, -64.505, -64.51] },
        { "type": "distance", "data": [0.0, 1000.0, 2000.0] },
        { "type": "heartrate", "data": [145, 150, 155] }
    ]);
    let parsed = parse_intervals_streams_json(&streams, &summary).unwrap();
    store
        .ingest_or_upgrade_streams("intervals_icu", "i777", Some(&added.id), &parsed)
        .unwrap();

    // No longer remote-only
    assert!(store
        .find_remote_only_activity("intervals_icu", "i777")
        .unwrap()
        .is_none());
    let detail = store.load_activity_detail(&added.id).unwrap();
    assert_eq!(detail.trackpoints.len(), 3);
    assert_eq!(detail.splits_km.len(), 2);

    // Also upgrade to full FIT
    let fit_bytes = build_sample_activity_fit();
    store
        .upgrade_activity_to_fit(&added.id, &fit_bytes, "Upgrade Test")
        .unwrap();
    let (raw_summary, _) = store.load_activity_raw(&added.id).unwrap();
    assert_eq!(raw_summary.raw_format, "fit");
    assert!(raw_summary.has_gps);
}

#[test]
fn workout_encoding_with_timestamp_is_deterministic() {
    let prog = sample_interval_workout();
    let canonical_a = encode_workout_with_timestamp(&prog, 0).unwrap();
    let canonical_b = encode_workout_with_timestamp(&prog, 0).unwrap();
    assert_eq!(canonical_a, canonical_b);

    let ts_100 = encode_workout_with_timestamp(&prog, 100).unwrap();
    let ts_200 = encode_workout_with_timestamp(&prog, 200).unwrap();
    assert_ne!(ts_100, ts_200);

    let decoded_100 = decode_workout(&ts_100).unwrap();
    let decoded_200 = decode_workout(&ts_200).unwrap();
    assert_eq!(decoded_100, decoded_200);
}

#[tokio::test]
async fn calendar_planned_cache_supports_multi_provider_and_week_start_setting() {
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    // Default week_starts_on is monday, persists sunday cleanly
    let mut settings = store.get_settings().unwrap();
    assert_eq!(settings.week_starts_on, "monday");
    settings.week_starts_on = "sunday".into();
    store.save_settings(&settings).unwrap();
    assert_eq!(store.get_settings().unwrap().week_starts_on, "sunday");

    // Seed an event in another provider and an event in another month
    let other_prov_workout = PlannedWorkout {
        provider_id: "trainasone".into(),
        external_event_id: "tao-1".into(),
        date: NaiveDate::from_ymd_opt(2026, 12, 22),
        name: "TAO Easy 35m".into(),
        description: "Keep HR easy".into(),
        sport: "Run".into(),
        program: sample_interval_workout(),
        raw_fit: None,
        degraded_notes: Vec::new(),
    };
    store
        .replace_planned_workouts_range(
            "trainasone",
            "2026-12-01",
            "2026-12-31",
            &[other_prov_workout],
        )
        .unwrap();

    let nov_workout = PlannedWorkout {
        provider_id: "intervals_icu".into(),
        external_event_id: "ev-nov".into(),
        date: NaiveDate::from_ymd_opt(2026, 11, 28),
        name: "November Long Run".into(),
        description: String::new(),
        sport: "TrailRun".into(),
        program: sample_interval_workout(),
        raw_fit: None,
        degraded_notes: Vec::new(),
    };
    store
        .replace_planned_workouts_range("intervals_icu", "2026-11-01", "2026-11-30", &[nov_workout])
        .unwrap();

    // Refresh December via provider-agnostic helper
    let prov = MockProvider {
        workouts: vec![PlannedWorkout {
            provider_id: "intervals_icu".into(),
            external_event_id: "ev-dec".into(),
            date: NaiveDate::from_ymd_opt(2026, 12, 20),
            name: "Threshold 4x4m".into(),
            description: "4x4m @ T pace".into(),
            sport: "Run".into(),
            program: sample_interval_workout(),
            raw_fit: None,
            degraded_notes: Vec::new(),
        }],
    };
    let dec = blaze_core::sync_engine::refresh_planned_workouts_range(
        &store,
        &[&prov],
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
    )
    .await
    .unwrap();

    // Both providers appear in December, sorted by date
    assert_eq!(dec.len(), 2);
    assert_eq!(dec[0].external_event_id, "ev-dec");
    assert_eq!(dec[1].external_event_id, "tao-1");
    assert_eq!(
        dec[0].program.steps.len(),
        sample_interval_workout().steps.len()
    );

    // November entry from intervals_icu must remain untouched
    let nov = store
        .list_planned_workouts_range("2026-11-01", "2026-11-30")
        .unwrap();
    assert_eq!(nov.len(), 1);
    assert_eq!(nov[0].name, "November Long Run");
}

#[test]
fn gear_crud_default_sport_auto_assign_and_wear_totals() {
    use blaze_core::archive::{classify_gear_sport, GearInput};

    assert_eq!(classify_gear_sport("running", "generic"), "road_run");
    assert_eq!(classify_gear_sport("running", "trail"), "trail_run");
    assert_eq!(classify_gear_sport("TrailRun", "generic"), "trail_run");
    assert_eq!(classify_gear_sport("cycling", "indoor"), "cycling");
    assert_eq!(classify_gear_sport("hiking", "generic"), "hiking");
    assert_eq!(classify_gear_sport("training", "strength"), "other");

    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();

    let road = store
        .save_gear(&GearInput {
            id: None,
            kind: "shoes".into(),
            brand: "Saucony".into(),
            model: "Endorphin Speed".into(),
            nickname: "Road Trainers".into(),
            initial_distance_m: 100_000.0,
            max_distance_m: Some(600_000.0),
            default_sport: Some("road_run".into()),
            retired: false,
            notes: String::new(),
        })
        .unwrap();

    let trail = store
        .save_gear(&GearInput {
            id: None,
            kind: "shoes".into(),
            brand: "Hoka".into(),
            model: "Speedgoat".into(),
            nickname: "Trail Shoes".into(),
            initial_distance_m: 50_000.0,
            max_distance_m: Some(500_000.0),
            default_sport: Some("trail_run".into()),
            retired: false,
            notes: String::new(),
        })
        .unwrap();

    // Auto-assign road run vs trail run on ingest
    let road_act = store
        .ingest_remote_summary(
            "intervals_icu",
            "r1",
            Some("2026-12-18T08:00:00Z"),
            "Morning Road 10K",
            "Run",
            3_000_000,
            3_000_000,
            10_000.0,
            Some(150),
            Some(165),
            Some(3.33),
            Some(40.0),
            Some(600),
        )
        .unwrap()
        .unwrap();
    assert_eq!(road_act.gear_id.as_deref(), Some(road.id.as_str()));

    let trail_act = store
        .ingest_remote_summary(
            "intervals_icu",
            "t1",
            Some("2026-12-19T08:00:00Z"),
            "Ridge Loop",
            "TrailRun",
            4_500_000,
            4_500_000,
            15_000.0,
            Some(145),
            Some(168),
            Some(3.33),
            Some(350.0),
            Some(950),
        )
        .unwrap()
        .unwrap();
    assert_eq!(trail_act.gear_id.as_deref(), Some(trail.id.as_str()));

    let gear = store.list_gear().unwrap();
    let r_item = gear.iter().find(|g| g.id == road.id).unwrap();
    assert_eq!(r_item.activity_count, 1);
    assert!((r_item.tracked_distance_m - 10_000.0).abs() < 1e-6);
    assert!((r_item.total_distance_m - 110_000.0).abs() < 1e-6);

    // Reassign activity to trail shoe
    assert!(store
        .set_activity_gear(&road_act.id, Some(&trail.id))
        .unwrap());
    let gear2 = store.list_gear().unwrap();
    assert_eq!(
        gear2
            .iter()
            .find(|g| g.id == trail.id)
            .unwrap()
            .activity_count,
        2
    );
    assert!(
        (gear2
            .iter()
            .find(|g| g.id == trail.id)
            .unwrap()
            .total_distance_m
            - 75_000.0)
            .abs()
            < 1e-6
    );

    // Adding a second road_run default clears the first road shoe's default
    let road2 = store
        .save_gear(&GearInput {
            id: None,
            kind: "shoes".into(),
            brand: "Brooks".into(),
            model: "Ghost".into(),
            nickname: "Road #2".into(),
            initial_distance_m: 0.0,
            max_distance_m: Some(600_000.0),
            default_sport: Some("road_run".into()),
            retired: false,
            notes: String::new(),
        })
        .unwrap();
    assert_eq!(road2.default_sport.as_deref(), Some("road_run"));
    let gear3 = store.list_gear().unwrap();
    assert!(gear3
        .iter()
        .find(|g| g.id == road.id)
        .unwrap()
        .default_sport
        .is_none());

    // Retiring clears default_sport
    let retired = store.set_gear_retired(&road2.id, true).unwrap();
    assert!(retired.retired);
    assert!(retired.default_sport.is_none());
    assert!(retired.retired_at.is_some());

    // Deleting gear nulls activities.gear_id without deleting activities
    assert!(store.delete_gear(&trail.id).unwrap());
    let acts = store.list_activities().unwrap();
    assert_eq!(acts.len(), 2);
    assert!(acts.iter().all(|a| a.gear_id.is_none()));
}

#[test]
fn training_zones_compute_cache_invalidation_and_intervals_parser() {
    use blaze_core::archive::{
        compute_activity_zones, hr_zones_from_lthr, hr_zones_from_max_hr,
        pace_zones_from_threshold, TrainingZones,
    };
    use blaze_core::providers::intervals::parse_intervals_athlete_zones;

    // Presets produce strictly monotonic boundaries
    assert_eq!(hr_zones_from_max_hr(200), [120, 140, 160, 180]);
    assert_eq!(hr_zones_from_lthr(170), [138, 151, 160, 170]);
    let pace = pace_zones_from_threshold(270);
    assert!(pace[0] > pace[1] && pace[1] > pace[2] && pace[2] > pace[3]);

    let zones = TrainingZones::default();
    let t0 = Utc::now();
    let pts = vec![
        TrackPoint {
            timestamp: Some(t0),
            elapsed_s: 0.0,
            lat: None,
            lon: None,
            distance_m: Some(0.0),
            speed_mps: Some(2.8), // ~5:57/km -> Z1 pace
            altitude_m: None,
            hr: Some(130), // Z1 HR
            cadence: None,
        },
        TrackPoint {
            timestamp: Some(t0 + chrono::Duration::seconds(10)),
            elapsed_s: 10.0,
            lat: None,
            lon: None,
            distance_m: Some(30.0),
            speed_mps: Some(3.75), // ~4:27/km -> Z5 pace
            altitude_m: None,
            hr: Some(175), // Z5 HR
            cadence: None,
        },
    ];

    let run_z = compute_activity_zones(&pts, "running", &zones);
    assert_eq!(run_z.hr_seconds, [10, 0, 0, 0, 10]);
    assert_eq!(run_z.pace_seconds, [10, 0, 0, 0, 10]);

    // Non-running activity ignores pace zones
    let bike_z = compute_activity_zones(&pts, "cycling", &zones);
    assert_eq!(bike_z.hr_seconds, [10, 0, 0, 0, 10]);
    assert_eq!(bike_z.pace_seconds, [0, 0, 0, 0, 0]);

    // Aggregate cache computes and invalidates cleanly when zones change
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    let fit_bytes = build_sample_activity_fit();
    let added = store
        .ingest_fit_bytes(&fit_bytes, "test.fit", "Sample Run")
        .unwrap()
        .unwrap();
    let act_date = chrono::DateTime::parse_from_rfc3339(added.started_at.as_deref().unwrap())
        .unwrap()
        .date_naive();
    let agg1 = store.aggregate_zones(30, act_date).unwrap();
    assert_eq!(agg1.hr_activity_count, 1);
    assert!(agg1.hr_seconds.iter().sum::<u64>() > 0);

    // Changing HR thresholds forces recompute under new signature
    let mut settings = store.get_settings().unwrap();
    settings.zones.hr_zones = [200, 210, 220, 230];
    store.save_settings(&settings).unwrap();
    let agg2 = store.aggregate_zones(30, act_date).unwrap();
    assert_eq!(agg2.hr_seconds[0], agg2.hr_seconds.iter().sum::<u64>());

    // Intervals.icu sportSettings parser
    let profile = json!({
        "id": "i123",
        "sportSettings": [
            {
                "types": ["Ride"],
                "max_hr": 185,
                "lthr": 165,
                "hr_zones": [130, 145, 155, 165, 185]
            },
            {
                "types": ["Run", "VirtualRun"],
                "max_hr": 196,
                "lthr": 176,
                "hr_zones": [149, 158, 166, 176, 181, 186, 196],
                "threshold_pace": 3.846,
                "pace_zones": [77.5, 87.7, 94.3, 100.0, 103.4, 111.5, 999.0]
            }
        ]
    });
    let parsed = parse_intervals_athlete_zones(&profile).unwrap();
    assert_eq!(parsed.hr_max, 196);
    assert_eq!(parsed.hr_lthr, 176);
    assert_eq!(parsed.hr_zones, [149, 158, 166, 176]);
    assert_eq!(parsed.threshold_pace_sec_per_km, 260);
    assert!(
        parsed.pace_zones_sec_per_km[0] > parsed.pace_zones_sec_per_km[1]
            && parsed.pace_zones_sec_per_km[1] > parsed.pace_zones_sec_per_km[2]
            && parsed.pace_zones_sec_per_km[2] > parsed.pace_zones_sec_per_km[3]
    );
}

#[test]
fn pending_uploads_filters_to_watch_originated_fit_files() {
    let fit_bytes = build_sample_activity_fit();
    let cases = [
        ("/Apps/Running/run1.fit", 1usize),
        ("/Activity/run2.fit", 1usize),
        ("/Activities/run3.fit", 1usize),
        ("watch://run4.fit", 1usize),
        ("/tmp/export.zip!activities/123.fit", 0usize),
        ("intervals_icu://i999", 0usize),
        ("/home/demo/Downloads/run.fit", 0usize),
    ];

    for (source_path, expected) in cases {
        let data_dir = TempDir::new().unwrap();
        let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
        store
            .ingest_fit_bytes(&fit_bytes, source_path, "Sample Run")
            .unwrap();
        let pending = store.pending_uploads("intervals_icu").unwrap();
        assert_eq!(
            pending.len(),
            expected,
            "unexpected pending_uploads count for source_path='{source_path}'"
        );
    }
}

#[tokio::test]
async fn sync_prunes_uncompleted_yesterday_workout_and_past_plan_items() {
    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    fs::create_dir_all(watch_dir.path().join("Workouts/Schedule")).unwrap();

    let transport = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();
    let bytes = encode_workout(&sample_interval_workout()).unwrap();

    // Seed yesterday's uncompleted workout (2026-12-25) and today's workout (2026-12-26)
    transport
        .write_file("/Workouts/Schedule/2026-12-25.fit", &bytes)
        .unwrap();
    transport
        .write_file("/Workouts/Schedule/2026-12-26.fit", &bytes)
        .unwrap();

    // Seed yesterday and today scheduled_plan_items
    store
        .add_scheduled_plan_item(&blaze_core::archive::ScheduledPlanItem {
            id: String::new(),
            scheduled_date: "2026-12-25".into(),
            kind: "route".into(),
            ref_id: "r1".into(),
            app_id: None,
            title: "Yesterday Route".into(),
            subtitle: String::new(),
            created_at: String::new(),
        })
        .unwrap();
    store
        .add_scheduled_plan_item(&blaze_core::archive::ScheduledPlanItem {
            id: String::new(),
            scheduled_date: "2026-12-26".into(),
            kind: "route".into(),
            ref_id: "r2".into(),
            app_id: None,
            title: "Today Route".into(),
            subtitle: String::new(),
            created_at: String::new(),
        })
        .unwrap();

    let rep = sync_all(&transport, &store, None, today).await.unwrap();
    assert_eq!(rep.workouts_removed, 1);

    let remaining = list_watch_workouts(&transport).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].scheduled_date.as_deref(), Some("2026-12-26"));

    let plan_items = store.list_scheduled_plan_items().unwrap();
    assert_eq!(plan_items.len(), 1);
    assert_eq!(plan_items[0].title, "Today Route");
}

#[test]
fn settings_round_trips_bridge_url() {
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    let mut s = store.get_settings().unwrap();
    assert_eq!(s.bridge_url, None);
    s.bridge_url = Some("http://10.10.2.214:7842".into());
    store.save_settings(&s).unwrap();
    let loaded = store.get_settings().unwrap();
    assert_eq!(
        loaded.bridge_url.as_deref(),
        Some("http://10.10.2.214:7842")
    );
}

#[test]
fn pull_activities_skips_already_archived_fit_without_reading() {
    use blaze_core::sync_engine::pull_activities;
    use blaze_core::transport::{TransportKind, WatchEntry, WatchTransport};
    use std::sync::{Arc, Mutex};

    struct CountingTransport {
        inner: UsbMassStorageTransport,
        reads: Arc<Mutex<usize>>,
    }

    impl WatchTransport for CountingTransport {
        fn kind(&self) -> TransportKind {
            TransportKind::LanBridge
        }
        fn list_dir(&self, abs_path: &str) -> blaze_core::Result<Vec<WatchEntry>> {
            self.inner.list_dir(abs_path)
        }
        fn read_file(&self, abs_path: &str) -> blaze_core::Result<Vec<u8>> {
            *self.reads.lock().unwrap() += 1;
            self.inner.read_file(abs_path)
        }
        fn write_file(&self, abs_path: &str, data: &[u8]) -> blaze_core::Result<()> {
            self.inner.write_file(abs_path, data)
        }
        fn delete_file(&self, abs_path: &str) -> blaze_core::Result<()> {
            self.inner.delete_file(abs_path)
        }
        fn mkdir_all(&self, abs_path: &str) -> blaze_core::Result<()> {
            self.inner.mkdir_all(abs_path)
        }
        fn digest_crc32(&self, abs_path: &str) -> blaze_core::Result<(u64, u32)> {
            self.inner.digest_crc32(abs_path)
        }
    }

    let watch_dir = TempDir::new().unwrap();
    let data_dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data_dir.path().to_path_buf()).unwrap();
    let inner = UsbMassStorageTransport::new(watch_dir.path().to_path_buf());
    let fit_bytes = build_sample_activity_fit();
    inner
        .write_file("/Apps/Running/Activity/202612/run1.fit", &fit_bytes)
        .unwrap();

    let reads = Arc::new(Mutex::new(0usize));
    let transport = CountingTransport {
        inner,
        reads: reads.clone(),
    };

    let rep1 = pull_activities(&transport, &store).unwrap();
    assert_eq!(rep1.pulled, 1);
    assert_eq!(*reads.lock().unwrap(), 1);

    // Verify vault file size lookup works (no missing raw_fit column error).
    let sizes = store.list_archived_watch_file_sizes().unwrap();
    assert_eq!(
        sizes.get("/Apps/Running/Activity/202612/run1.fit").copied(),
        Some(fit_bytes.len() as u64)
    );

    *reads.lock().unwrap() = 0;
    let rep2 = pull_activities(&transport, &store).unwrap();
    assert_eq!(rep2.pulled, 0);
    assert_eq!(rep2.already_archived, 1);
    assert_eq!(*reads.lock().unwrap(), 0);
}
