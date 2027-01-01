use std::fs;

use blaze_core::apps::{
    export_stream_csv, export_stream_json, get_app_dashboard, list_calendar_app_badges,
    list_watch_apps, sync_watch_apps, validate_and_resolve_stream_path, BlazeAppManifest,
    MAX_MANIFEST_BYTES,
};
use blaze_core::archive::ArchiveStore;
use blaze_core::transport::UsbMassStorageTransport;
use serde_json::json;
use tempfile::TempDir;

fn sample_mend_manifest() -> String {
    json!({
        "schema_version": 1,
        "app_id": "5A4C5C6C8EE30E54",
        "name": "Mend",
        "category": "recovery",
        "icon": "heart-pulse",
        "accent": "emerald",
        "streams": [
            { "id": "snapshot", "kind": "snapshot", "path": "../SharedData/mend_state.json" },
            { "id": "daily", "kind": "jsonl", "path": "blaze_daily.jsonl", "key_field": "day", "day_field": "day", "ts_field": "t" },
            { "id": "epochs", "kind": "jsonl", "path": "blaze_epochs.jsonl", "key_field": "t", "ts_field": "t" }
        ],
        "widgets": [
            {
                "type": "kpi_row",
                "items": [
                    { "label": "Freshness", "stream": "snapshot", "field": "freshness", "format": "percent" },
                    { "label": "Mend", "stream": "snapshot", "field": "mendScore", "format": "integer" }
                ]
            },
            {
                "type": "state_strip",
                "title": "24h Energy & State",
                "stream": "epochs",
                "ts_field": "t",
                "value_field": "fresh",
                "state_field": "state",
                "states": [
                    { "value": 0, "label": "Unworn", "color": "slate" },
                    { "value": 1, "label": "Sleep", "color": "violet" }
                ]
            },
            {
                "type": "line_chart",
                "title": "Readiness Trend",
                "stream": "daily",
                "x_field": "day",
                "series": [
                    { "field": "mend", "label": "Mend", "color": "emerald" },
                    { "field": "mend7d", "label": "7d Avg", "color": "sky", "dashed": true }
                ]
            }
        ]
    })
    .to_string()
}

#[test]
fn discovers_ingests_rotates_and_deduplicates_mend_fixture() {
    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let mend_dir = watch.path().join("Apps").join("Mend");
    let shared_dir = watch.path().join("Apps").join("SharedData");
    fs::create_dir_all(&mend_dir).unwrap();
    fs::create_dir_all(&shared_dir).unwrap();

    fs::write(mend_dir.join("blaze_manifest.json"), sample_mend_manifest()).unwrap();
    fs::write(
        shared_dir.join("mend_state.json"),
        json!({ "freshness": 82, "mendScore": 76, "quadrant": 1 }).to_string(),
    )
    .unwrap();

    // Rotated prev file has t=100 (older) and t=200 (to be overwritten by active file)
    fs::write(
        mend_dir.join("blaze_epochs.prev.jsonl"),
        "{\"t\":100,\"fresh\":70,\"state\":1,\"hr\":52}\n\
         {\"t\":200,\"fresh\":72,\"state\":1,\"hr\":53}\n",
    )
    .unwrap();
    // Active file overwrites t=200, adds t=300, and includes one truncated/corrupt line
    fs::write(
        mend_dir.join("blaze_epochs.jsonl"),
        "{\"t\":200,\"fresh\":74,\"state\":2,\"hr\":50}\n\
         {\"t\":300,\"fresh\":80,\"state\":3,\"hr\":58}\n\
         {\"t\":301,TRUNCATED\n",
    )
    .unwrap();
    fs::write(
        mend_dir.join("blaze_daily.jsonl"),
        "{\"day\":\"2026-12-18\",\"t\":1797600000,\"mend\":71,\"mend7d\":69,\"sleep_min\":440}\n\
         {\"day\":\"2026-12-19\",\"t\":1797686400,\"mend\":76,\"mend7d\":71,\"sleep_min\":465}\n",
    )
    .unwrap();

    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();

    let rep = sync_watch_apps(&transport, &store).unwrap();
    assert_eq!(rep.apps_synced, 1);
    assert_eq!(rep.snapshots_updated, 1);
    // 1 warning from the truncated JSONL line
    assert!(rep.warnings.iter().any(|w| w.contains("skipped 1")));

    let apps = list_watch_apps(&store).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].name, "Mend");
    assert_eq!(apps[0].app_id, "5A4C5C6C8EE30E54");
    assert_eq!(apps[0].latest_day.as_deref(), Some("2026-12-19"));

    let dash = get_app_dashboard(&store, "5A4C5C6C8EE30E54", None).unwrap();
    assert_eq!(dash.snapshots["snapshot"]["freshness"], 82);
    let epochs = &dash.streams["epochs"];
    assert_eq!(epochs.len(), 3);
    // Active file value (74) must win over rotated prev file value (72) for t=200
    let e200 = epochs.iter().find(|r| r["t"] == 200).unwrap();
    assert_eq!(e200["fresh"], 74);

    // Re-syncing is idempotent (no duplicate rows)
    let _ = sync_watch_apps(&transport, &store).unwrap();
    let dash2 = get_app_dashboard(&store, "5A4C5C6C8EE30E54", None).unwrap();
    assert_eq!(dash2.stream_counts["epochs"], 3);
    assert_eq!(dash2.stream_counts["daily"], 2);

    // Export JSON works cleanly
    let json_out = export_stream_json(&dash2.streams["daily"]).unwrap();
    assert!(json_out.contains("2026-12-19"));

    // Calendar daily badge extraction pulls Mend score generically from manifest
    let badges = list_calendar_app_badges(&store, "2026-12-01", "2026-12-31").unwrap();
    assert_eq!(badges.len(), 2);
    assert_eq!(badges[0].app_name, "Mend");
    assert_eq!(badges[0].day_iso, "2026-12-18");
    assert_eq!(badges[0].formatted, "71");
    assert_eq!(badges[1].day_iso, "2026-12-19");
    assert_eq!(badges[1].formatted, "76");
    assert_eq!(badges[1].accent, "emerald");
}

#[test]
fn rejects_path_traversal_and_oversized_manifests() {
    assert!(validate_and_resolve_stream_path("Mend", "../SharedData/mend_state.json").is_ok());
    assert_eq!(
        validate_and_resolve_stream_path("Mend", "../SharedData/mend_state.json").unwrap(),
        "/Apps/SharedData/mend_state.json"
    );
    assert_eq!(
        validate_and_resolve_stream_path("Mend", "blaze_daily.jsonl").unwrap(),
        "/Apps/Mend/blaze_daily.jsonl"
    );

    assert!(validate_and_resolve_stream_path("Mend", "../../etc/passwd").is_err());
    assert!(validate_and_resolve_stream_path("Mend", "/etc/passwd").is_err());
    assert!(validate_and_resolve_stream_path("Mend", "sub\\file.json").is_err());
    assert!(validate_and_resolve_stream_path("Mend", "../OtherApp/secret.json").is_err());
    assert!(validate_and_resolve_stream_path("Mend", "../SharedData/sub/bad.json").is_err());
    assert!(validate_and_resolve_stream_path("../Bad", "a.json").is_err());

    let huge = vec![b' '; MAX_MANIFEST_BYTES + 1];
    assert!(BlazeAppManifest::parse_and_validate(&huge, "Mend").is_err());
}

#[test]
fn csv_export_neutralizes_formula_injection() {
    let rows = vec![
        json!({ "day": "2026-12-19", "note": "=CMD|' /C calc'!A0", "delta": "+10", "neg": "-5", "at": "@SUM(A1)" }),
        json!({ "day": "2026-12-20", "note": "Normal, \"quoted\"", "delta": "ok", "neg": "fine", "at": "hi" }),
    ];
    let cols = vec![
        "day".into(),
        "note".into(),
        "delta".into(),
        "neg".into(),
        "at".into(),
    ];
    let csv = export_stream_csv(&rows, Some(&cols));
    assert!(csv.contains("'=CMD|' /C calc'!A0"));
    assert!(csv.contains("'+10"));
    assert!(csv.contains("'-5"));
    assert!(csv.contains("'@SUM(A1)"));
    assert!(csv.contains("\"Normal, \"\"quoted\"\"\""));
}

#[test]
fn auto_discovers_builtin_blaze_workout_manifest_before_first_launch() {
    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let bw_dir = watch.path().join("Apps").join("BlazeWorkout");
    fs::create_dir_all(&bw_dir).unwrap();
    fs::write(bw_dir.join("BlazeWorkout_0.0.0-dev.uapp"), b"stub").unwrap();

    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    let report = sync_watch_apps(&transport, &store).unwrap();
    assert_eq!(report.apps_synced, 1);

    let apps = list_watch_apps(&store).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].app_id, "354103FD0F33AA9C");
    assert_eq!(apps[0].name, "Blaze Workout");

    let dash = get_app_dashboard(&store, "354103FD0F33AA9C", None).unwrap();
    let rb = dash
        .manifest
        .routine_builder
        .expect("routine_builder present");
    assert!(rb.allow_repeat_blocks);
    assert_eq!(rb.output_format, "routines_v1");
    assert!(bw_dir.join("blaze_manifest.json").exists());
}

#[test]
fn auto_discovers_builtin_indoor_ride_manifest_and_syncs_routines() {
    use blaze_core::apps::{sync_app_routines_to_watch, RoutineNode, RoutineStep, SavedAppRoutine};

    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let ir_dir = watch.path().join("Apps").join("IndoorRide");
    fs::create_dir_all(&ir_dir).unwrap();
    fs::write(ir_dir.join("IndoorRide_1.1.2.uapp"), b"stub").unwrap();

    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    let report = sync_watch_apps(&transport, &store).unwrap();
    assert_eq!(report.apps_synced, 1);

    let apps = list_watch_apps(&store).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].app_id, "9E24947B7C5CF7D7");
    assert_eq!(apps[0].name, "Indoor Ride");

    let dash = get_app_dashboard(&store, "9E24947B7C5CF7D7", None).unwrap();
    let rb = dash
        .manifest
        .routine_builder
        .expect("indoor ride routine_builder present");
    assert_eq!(rb.max_routines, 8);
    assert!(rb.allow_repeat_blocks);
    assert_eq!(rb.output_format, "routines_v1");
    assert_eq!(
        rb.step_fields,
        vec!["duration_s".to_string(), "hr_zone".to_string()]
    );
    assert!(ir_dir.join("blaze_manifest.json").exists());

    let routine = SavedAppRoutine {
        id: String::new(),
        app_id: "9E24947B7C5CF7D7".into(),
        name: "VO2 Pyramid".into(),
        nodes: vec![
            RoutineNode::Step {
                step: RoutineStep {
                    id: "warmup".into(),
                    name: "Warmup".into(),
                    duration_s: Some(300),
                    sets: None,
                    reps: None,
                    rest_s: None,
                    weight: None,
                    weight_unit: None,
                    hr_zone: Some(1),
                    bilateral: false,
                },
            },
            RoutineNode::RepeatBlock {
                label: Some("Main".into()),
                rounds: 3,
                rest_between_rounds_s: Some(0),
                steps: vec![
                    RoutineStep {
                        id: "vo2_max".into(),
                        name: "VO2 Max".into(),
                        duration_s: Some(240),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: Some(5),
                        bilateral: false,
                    },
                    RoutineStep {
                        id: "recovery_spin".into(),
                        name: "Recovery Spin".into(),
                        duration_s: Some(180),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: Some(1),
                        bilateral: false,
                    },
                ],
            },
        ],
        active_on_watch: true,
        sort_order: 0,
        updated_at: String::new(),
    };
    store.save_app_routine(&routine, 8).unwrap();

    let sync_rep = sync_app_routines_to_watch(&store, &transport, "9E24947B7C5CF7D7").unwrap();
    assert_eq!(sync_rep.routines_synced, 1);
    let raw = fs::read_to_string(ir_dir.join("routines.json")).unwrap();
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(val["version"], 1);
    assert_eq!(val["routines"][0]["nodes"][0]["step"]["hr_zone"], 1);
    assert_eq!(val["routines"][0]["nodes"][1]["kind"], "repeat_block");
    assert_eq!(val["routines"][0]["nodes"][1]["steps"][0]["hr_zone"], 5);
}

#[test]
fn learned_exercises_persist_after_routine_deletion() {
    let data = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    let routine = blaze_core::apps::SavedAppRoutine {
        id: String::new(),
        app_id: "354103FD0F33AA9C".into(),
        name: "Everfit Strength".into(),
        nodes: vec![blaze_core::apps::RoutineNode::RepeatBlock {
            label: Some("SUPERSET".into()),
            rounds: 3,
            rest_between_rounds_s: Some(60),
            steps: vec![blaze_core::apps::RoutineStep {
                id: "custom_face_pull".into(),
                name: "Cable Face Pull".into(),
                duration_s: None,
                sets: Some(1),
                reps: Some(15),
                rest_s: Some(30),
                weight: None,
                weight_unit: None,
                hr_zone: None,
                bilateral: false,
            }],
        }],
        active_on_watch: false,
        sort_order: 0,
        updated_at: String::new(),
    };
    let saved = store.save_app_routine(&routine, 5).unwrap();
    store
        .delete_app_routine("354103FD0F33AA9C", &saved.id)
        .unwrap();

    let learned = store.list_learned_exercises("354103FD0F33AA9C").unwrap();
    assert_eq!(learned.len(), 1);
    assert_eq!(learned[0].name, "Cable Face Pull");
    assert_eq!(learned[0].default_reps, Some(15));
    assert_eq!(learned[0].category.as_deref(), Some("Saved Exercises"));
}

#[test]
fn scheduled_plan_items_round_trip() {
    let data = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();

    let added = store
        .add_scheduled_plan_item(&blaze_core::archive::ScheduledPlanItem {
            id: String::new(),
            scheduled_date: "2026-12-24".into(),
            kind: "routine".into(),
            ref_id: "r1".into(),
            app_id: Some("354103FD0F33AA9C".into()),
            title: "Upper Strength".into(),
            subtitle: "Blaze Workout".into(),
            created_at: String::new(),
        })
        .unwrap();
    let added_route = store
        .add_scheduled_plan_item(&blaze_core::archive::ScheduledPlanItem {
            id: String::new(),
            scheduled_date: "2026-12-25".into(),
            kind: "route".into(),
            ref_id: "route-1".into(),
            app_id: None,
            title: "Centreville 3K".into(),
            subtitle: "3.00 km".into(),
            created_at: String::new(),
        })
        .unwrap();

    let all = store.list_scheduled_plan_items().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].title, "Upper Strength");
    assert_eq!(all[1].title, "Centreville 3K");

    assert!(store.delete_scheduled_plan_item(&added.id).unwrap());
    assert!(store.delete_scheduled_plan_item(&added_route.id).unwrap());
    assert!(store.list_scheduled_plan_items().unwrap().is_empty());
}

#[test]
fn friendly_activity_names_and_rename() {
    use blaze_core::archive::friendly_activity_name;

    assert_eq!(
        friendly_activity_name("Valley Harvest 5k", "running", "generic", None),
        "Valley Harvest 5k"
    );
    assert!(friendly_activity_name(
        "activity_20261222T180222",
        "running",
        "generic",
        Some("2026-12-22T22:02:22+00:00")
    )
    .ends_with("Run"));
    assert!(friendly_activity_name(
        "3707104821",
        "running",
        "trail",
        Some("2020-05-18T11:59:34+00:00")
    )
    .ends_with("Trail Run"));
}

#[test]
fn save_and_remove_catalog_exercises() {
    let data = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    let app_id = "354103FD0F33AA9C";

    // Save custom exercise with bilateral = true
    let item = blaze_core::apps::RoutineCatalogItem {
        id: "copenhagen_plank".into(),
        name: "Copenhagen Plank".into(),
        category: Some("Core".into()),
        default_duration_s: Some(30),
        default_sets: None,
        default_reps: None,
        default_rest_s: Some(30),
        default_hr_zone: None,
        bilateral: true,
        hidden: false,
    };
    store.save_app_exercise(app_id, &item).unwrap();
    let list = store.list_learned_exercises(app_id).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].bilateral);
    assert!(!list[0].hidden);

    // Hide a built-in exercise (leaves tombstone with hidden = true)
    store
        .remove_app_exercise(app_id, "wall_sit", "Wall Sit", true)
        .unwrap();
    let list = store.list_learned_exercises(app_id).unwrap();
    let wall = list.iter().find(|e| e.id == "wall_sit").unwrap();
    assert!(wall.hidden);

    // Delete custom exercise completely
    store
        .remove_app_exercise(app_id, "copenhagen_plank", "Copenhagen Plank", false)
        .unwrap();
    let list = store.list_learned_exercises(app_id).unwrap();
    assert!(list.iter().all(|e| e.id != "copenhagen_plank"));
}

#[tokio::test]
async fn pending_watch_sync_tracks_routes_routines_queued_and_planned() {
    use blaze_core::apps::{sync_app_routines_to_watch, RoutineNode, RoutineStep, SavedAppRoutine};
    use blaze_core::fit::model::{
        FitSport, FitSubSport, StepEnd, StepIntensity, StepTarget, WorkoutProgram, WorkoutStep,
    };
    use blaze_core::providers::PlannedWorkout;
    use blaze_core::routes::{ParsedRoute, RoutePoint};
    use blaze_core::sync_engine::{sync_all_full, sync_routes};
    use chrono::NaiveDate;

    let data = TempDir::new().unwrap();
    let watch = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let today = NaiveDate::from_ymd_opt(2026, 12, 26).unwrap();

    // Initially empty
    let p0 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(p0.total, 0);

    // 1. Add a route -> pending "add" -> sync clears -> uncheck -> pending "remove" -> sync clears
    let parsed_route = ParsedRoute {
        name: "River Loop".into(),
        source_format: "gpx".into(),
        distance_m: 5000.0,
        ascent_m: 30.0,
        descent_m: 30.0,
        points: vec![
            RoutePoint {
                lat: 45.0,
                lon: -64.0,
                ele_m: Some(10.0),
                cum_dist_m: 0.0,
            },
            RoutePoint {
                lat: 45.01,
                lon: -64.0,
                ele_m: Some(15.0),
                cum_dist_m: 1111.0,
            },
        ],
        cues: vec![],
        has_course_points: false,
    };
    let saved_route = store.save_route(&parsed_route, &[], &[], "none").unwrap();
    let p1 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(p1.routes, 1);
    assert_eq!(p1.items[0].action, "add");

    sync_routes(&transport, &store).unwrap();
    let p2 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(p2.routes, 0);

    store
        .set_route_sync(&saved_route.summary.id, false)
        .unwrap();
    let p3 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(p3.routes, 1);
    assert_eq!(p3.items[0].action, "remove");

    sync_routes(&transport, &store).unwrap();
    assert_eq!(store.compute_pending_watch_sync(today).unwrap().routes, 0);

    // 2. Routine builder app: active routine -> pending add -> sync clears -> edit -> pending update
    let app_id = "354103FD0F33AA9C";
    let app_dir = watch.path().join("Apps/BlazeWorkout");
    std::fs::create_dir_all(&app_dir).unwrap();
    let manifest_path = app_dir.join("blaze_manifest.json");
    std::fs::write(
        &manifest_path,
        r#"{
            "schema_version": 1,
            "app_id": "354103FD0F33AA9C",
            "name": "Blaze Workout",
            "category": "sport",
            "streams": [],
            "routine_builder": {
                "output_path": "routines.json",
                "output_format": "routines_v1",
                "max_routines": 6,
                "max_items_per_routine": 24,
                "max_bytes": 8192,
                "allow_custom_items": true,
                "allow_repeat_blocks": true,
                "step_fields": ["sets", "reps", "rest_s"],
                "catalog": []
            }
        }"#,
    )
    .unwrap();
    // Discover app via sync_watch_apps
    blaze_core::apps::sync_watch_apps(&transport, &store).unwrap();
    let routine = SavedAppRoutine {
        id: "r1".into(),
        app_id: app_id.into(),
        name: "Strength A".into(),
        nodes: vec![RoutineNode::Step {
            step: RoutineStep {
                id: "squat".into(),
                name: "Squat".into(),
                duration_s: None,
                sets: Some(3),
                reps: Some(10),
                rest_s: Some(60),
                weight: None,
                weight_unit: None,
                hr_zone: None,
                bilateral: false,
            },
        }],
        active_on_watch: true,
        sort_order: 0,
        updated_at: String::new(),
    };
    let saved_r = store.save_app_routine(&routine, 6).unwrap();
    let pr1 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(pr1.routines, 1);
    assert_eq!(pr1.items[0].action, "add");

    sync_app_routines_to_watch(&store, &transport, app_id).unwrap();
    assert_eq!(store.compute_pending_watch_sync(today).unwrap().routines, 0);

    let mut updated_r = saved_r;
    updated_r.name = "Strength A v2".into();
    store.save_app_routine(&updated_r, 6).unwrap();
    let pr2 = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(pr2.routines, 1);
    assert_eq!(pr2.items[0].action, "update");

    // 3. Offline queued custom workout + cached planned workout
    let fit_bytes = blaze_core::fit::workout_writer::encode_workout(&WorkoutProgram {
        name: "Tempo 20m".into(),
        description: String::new(),
        sport: FitSport::Running,
        sub_sport: FitSubSport::Generic,
        steps: vec![WorkoutStep {
            index: 0,
            name: "Tempo".into(),
            intensity: StepIntensity::Active,
            end: StepEnd::TimeMs { ms: 1_200_000 },
            target: StepTarget::Open,
            notes: String::new(),
            degraded: false,
        }],
        degraded: false,
    })
    .unwrap();
    store
        .enqueue_watch_workout("Tempo 20m", "tempo_20m.fit", Some("2026-12-27"), &fit_bytes)
        .unwrap();
    let planned = vec![PlannedWorkout {
        provider_id: "intervals_icu".into(),
        external_event_id: "ev-1".into(),
        date: Some(NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()),
        name: "Easy 45m".into(),
        sport: "running".into(),
        description: String::new(),
        program: WorkoutProgram {
            name: "Easy 45m".into(),
            description: String::new(),
            sport: FitSport::Running,
            sub_sport: FitSubSport::Generic,
            steps: vec![WorkoutStep {
                index: 0,
                name: "Easy".into(),
                intensity: StepIntensity::Active,
                end: StepEnd::TimeMs { ms: 2_700_000 },
                target: StepTarget::Open,
                notes: String::new(),
                degraded: false,
            }],
            degraded: false,
        },
        degraded_notes: vec![],
        raw_fit: None,
    }];
    store
        .replace_planned_workouts_range("intervals_icu", "2026-12-26", "2027-01-05", &planned)
        .unwrap();

    let pw = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(pw.workouts, 2);
    assert!(pw
        .items
        .iter()
        .any(|i| i.kind == "queued_workout" && i.removable));
    assert!(pw
        .items
        .iter()
        .any(|i| i.kind == "planned_workout" && !i.removable));

    // Filtering to an empty active provider set hides disconnected planned workouts
    // while still showing queued custom workouts.
    let no_providers = std::collections::HashSet::new();
    let pw_filtered = store
        .compute_pending_watch_sync_for_providers(today, Some(&no_providers))
        .unwrap();
    assert_eq!(pw_filtered.workouts, 1);
    assert!(pw_filtered
        .items
        .iter()
        .all(|i| i.kind != "planned_workout"));

    // Draining queued workout via sync_all_full pushes to watch and empties queue
    let rep = sync_all_full(&transport, &store, None, None, &[], today, |_| {})
        .await
        .unwrap();
    assert_eq!(rep.workouts_pushed, 1);
    assert!(store.list_queued_watch_workouts().unwrap().is_empty());
}

#[test]
fn mend_daily_syncs_to_wellness_without_overwriting_existing_sleep() {
    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let mend_dir = watch.path().join("Apps").join("Mend");
    let shared_dir = watch.path().join("Apps").join("SharedData");
    fs::create_dir_all(&mend_dir).unwrap();
    fs::create_dir_all(&shared_dir).unwrap();

    fs::write(mend_dir.join("blaze_manifest.json"), sample_mend_manifest()).unwrap();
    fs::write(
        shared_dir.join("mend_state.json"),
        json!({ "freshness": 82, "mendScore": 76 }).to_string(),
    )
    .unwrap();
    fs::write(
        mend_dir.join("blaze_daily.jsonl"),
        concat!(
            r#"{"day":"2026-12-27","t":1798390000,"sleep_hr":54.2,"base_hr":56.0,"sleep_min":420,"rmssd":0.0,"steps":6500}"#,
            "\n",
            r#"{"day":"2026-12-28","t":1798477357,"base_hr":56.9,"sleep_min":468,"rmssd":42.5,"steps":4762}"#,
            "\n"
        ),
    )
    .unwrap();

    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();

    // Pre-seed Health Connect / Withings sleep on 2026-12-27
    store
        .upsert_wellness_days(&[blaze_core::archive::WellnessDay {
            day_iso: "2026-12-27".into(),
            sleep_secs: Some(28_800),
            source: "Health Connect".into(),
            ..Default::default()
        }])
        .unwrap();

    sync_watch_apps(&transport, &store).unwrap();

    let (inserted, updated) = store.sync_mend_daily_to_wellness().unwrap();
    assert_eq!(inserted, 1);
    assert_eq!(updated, 1);

    let days = store.list_wellness_days(10).unwrap();
    let d27 = days.iter().find(|d| d.day_iso == "2026-12-27").unwrap();
    let d28 = days.iter().find(|d| d.day_iso == "2026-12-28").unwrap();

    assert_eq!(d27.sleep_secs, Some(28_800));
    assert_eq!(d27.resting_hr, Some(54.2));
    assert_eq!(d27.steps, Some(6500));
    assert!(d27.hrv_rmssd.is_none());

    assert_eq!(d28.resting_hr, Some(56.9));
    assert_eq!(d28.sleep_secs, Some(468 * 60));
    assert_eq!(d28.hrv_rmssd, Some(42.5));
    assert_eq!(d28.steps, Some(4762));
    assert_eq!(d28.source, "UNA Watch (Mend)");
}

#[test]
fn syncing_empty_routines_v1_sets_empty_checkpoint_and_clears_pending() {
    use blaze_core::apps::{sync_app_routines_to_watch, sync_watch_apps};
    use chrono::NaiveDate;

    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let app_dir = watch.path().join("Apps").join("IndoorRide");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        app_dir.join("blaze_manifest.json"),
        json!({
            "schema_version": 2,
            "app_id": "9E24947B7C5CF7D7",
            "name": "Indoor Ride",
            "category": "sport",
            "icon": "bike",
            "accent": "teal",
            "streams": [],
            "widgets": [],
            "routine_builder": {
                "output_path": "routines.json",
                "output_format": "routines_v1",
                "max_routines": 8,
                "max_items_per_routine": 32,
                "max_bytes": 8192,
                "min_duration_s": 10,
                "max_duration_s": 3600,
                "allow_custom_items": true,
                "allow_repeat_blocks": true,
                "step_fields": ["duration_s", "hr_zone"],
                "catalog": [
                    { "id": "warmup", "name": "Warmup", "default_duration_s": 300, "default_hr_zone": 1, "bilateral": false }
                ]
            }
        })
        .to_string(),
    )
    .unwrap();

    let transport = UsbMassStorageTransport::new(watch.path().to_path_buf());
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();
    sync_watch_apps(&transport, &store).unwrap();

    let rep = sync_app_routines_to_watch(&store, &transport, "9E24947B7C5CF7D7").unwrap();
    assert_eq!(rep.routines_synced, 0);

    let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
    let pending = store.compute_pending_watch_sync(today).unwrap();
    assert_eq!(pending.routines, 0);
}

#[test]
fn sync_watch_apps_skips_unchanged_streams_via_digest_cache() {
    use blaze_core::transport::{TransportKind, WatchEntry, WatchTransport};
    use std::sync::{Arc, Mutex};

    struct CountingTransport {
        inner: UsbMassStorageTransport,
        read_paths: Arc<Mutex<Vec<String>>>,
    }

    impl WatchTransport for CountingTransport {
        fn kind(&self) -> TransportKind {
            TransportKind::LanBridge
        }
        fn list_dir(&self, abs_path: &str) -> blaze_core::Result<Vec<WatchEntry>> {
            self.inner.list_dir(abs_path)
        }
        fn read_file(&self, abs_path: &str) -> blaze_core::Result<Vec<u8>> {
            self.read_paths.lock().unwrap().push(abs_path.to_string());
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

    let watch = TempDir::new().unwrap();
    let data = TempDir::new().unwrap();
    let app_dir = watch.path().join("Apps/Mend");
    let shared_dir = watch.path().join("Apps/SharedData");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&shared_dir).unwrap();
    fs::write(app_dir.join("blaze_manifest.json"), sample_mend_manifest()).unwrap();
    fs::write(
        shared_dir.join("mend_state.json"),
        r#"{"freshness":80,"mendScore":76}"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("blaze_daily.jsonl"),
        "{\"day\":\"2027-01-01\",\"t\":1798761600,\"mend\":80}\n",
    )
    .unwrap();

    let reads = Arc::new(Mutex::new(Vec::new()));
    let transport = CountingTransport {
        inner: UsbMassStorageTransport::new(watch.path().to_path_buf()),
        read_paths: reads.clone(),
    };
    let store = ArchiveStore::open_at(data.path().to_path_buf()).unwrap();

    // First sync reads both snapshot and daily JSONL.
    let rep1 = sync_watch_apps(&transport, &store).unwrap();
    assert_eq!(rep1.snapshots_updated, 1, "warnings: {:?}", rep1.warnings);
    assert_eq!(rep1.records_ingested, 1, "warnings: {:?}", rep1.warnings);

    // Second sync with unchanged files skips reading both streams.
    reads.lock().unwrap().clear();
    let rep2 = sync_watch_apps(&transport, &store).unwrap();
    assert_eq!(rep2.snapshots_updated, 0);
    assert_eq!(rep2.records_ingested, 0);
    let read_after = reads.lock().unwrap().clone();
    assert!(!read_after.iter().any(|p| p.ends_with("mend_state.json")));
    assert!(!read_after.iter().any(|p| p.ends_with("blaze_daily.jsonl")));
}
