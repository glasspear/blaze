use blaze_core::archive::SecretStore;
use blaze_core::fit::model::{StepEnd, StepIntensity, StepTarget};
use blaze_core::providers::{normalize_trainasone_url, parse_ics_workouts};
use chrono::NaiveDate;
use tempfile::TempDir;

#[test]
fn normalizes_webcal_and_rejects_unsafe_schemes() {
    assert_eq!(
        normalize_trainasone_url("webcal://beta.trainasone.com/calendar/abc.ics").unwrap(),
        "https://beta.trainasone.com/calendar/abc.ics"
    );
    assert_eq!(
        normalize_trainasone_url("  https://trainasone.com/cal.ics  ").unwrap(),
        "https://trainasone.com/cal.ics"
    );
    assert!(normalize_trainasone_url("").is_err());
    assert!(normalize_trainasone_url("file:///etc/passwd").is_err());
    assert!(normalize_trainasone_url("ftp://example.com/cal.ics").is_err());
}

#[test]
fn parses_ics_with_folded_lines_steps_targets_and_fallback() {
    let ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "PRODID:-//TrainAsONE//Test//EN\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:tao-1\r\n",
        "DTSTART:20261221T070000Z\r\n",
        "DTEND:20261221T074500Z\r\n",
        "SUMMARY:Economy Run\r\n",
        "DESCRIPTION:Warm up 10 min easy\\n\r\n",
        " 20 min 5:00-5:30/km\\n\r\n",
        " 5 min recovery 135-145 bpm\\n\r\n",
        " Cool down 5 min\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:tao-2\r\n",
        "DTSTART:20261222T070000Z\r\n",
        "DTEND:20261222T073000Z\r\n",
        "SUMMARY:Easy Run\r\n",
        "DESCRIPTION:Just get out and enjoy a relaxed run.\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:tao-outside\r\n",
        "DTSTART:20261230\r\n",
        "SUMMARY:Far Future Run\r\n",
        "DESCRIPTION:5 km easy\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );

    let oldest = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
    let newest = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
    let workouts = parse_ics_workouts(ics, oldest, newest).unwrap();
    assert_eq!(workouts.len(), 2);

    let w1 = &workouts[0];
    assert_eq!(w1.provider_id, "trainasone");
    assert_eq!(w1.external_event_id, "tao-1");
    assert_eq!(w1.name, "Economy Run");
    assert!(!w1.program.degraded);
    assert_eq!(w1.program.steps.len(), 4);
    assert_eq!(w1.program.steps[0].intensity, StepIntensity::Warmup);
    assert_eq!(w1.program.steps[0].end, StepEnd::TimeMs { ms: 600_000 });
    assert!(matches!(
        w1.program.steps[1].target,
        StepTarget::SpeedMmps { .. }
    ));
    assert_eq!(
        w1.program.steps[2].target,
        StepTarget::HeartRateBpm {
            low: 135,
            high: 145
        }
    );
    assert_eq!(w1.program.steps[3].intensity, StepIntensity::Cooldown);

    // Prose-only fallback uses DTEND - DTSTART and sets degraded=true
    let w2 = &workouts[1];
    assert!(w2.program.degraded);
    assert_eq!(w2.program.steps.len(), 1);
    assert_eq!(w2.program.steps[0].end, StepEnd::TimeMs { ms: 1_800_000 });
}

#[test]
fn secret_store_roundtrips_trainasone_ics_url() {
    let dir = TempDir::new().unwrap();
    let store = SecretStore::open_at(dir.path().to_path_buf()).unwrap();
    assert_eq!(store.get_trainasone_ics_url(), None);

    store
        .set_trainasone_ics_url("https://beta.trainasone.com/calendar/demo.ics")
        .unwrap();
    assert_eq!(
        store.get_trainasone_ics_url().as_deref(),
        Some("https://beta.trainasone.com/calendar/demo.ics")
    );

    store.clear_trainasone_ics_url().unwrap();
    assert_eq!(store.get_trainasone_ics_url(), None);
}

#[test]
fn clear_provider_planned_workouts_is_scoped_to_provider() {
    use blaze_core::archive::ArchiveStore;
    use blaze_core::fit::model::{FitSport, FitSubSport, WorkoutProgram};
    use blaze_core::providers::PlannedWorkout;

    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().to_path_buf()).unwrap();
    let prog = WorkoutProgram {
        name: "Easy Run".into(),
        description: String::new(),
        sport: FitSport::Running,
        sub_sport: FitSubSport::Generic,
        steps: Vec::new(),
        degraded: false,
    };
    let make = |pid: &str, id: &str| PlannedWorkout {
        provider_id: pid.into(),
        external_event_id: id.into(),
        date: NaiveDate::from_ymd_opt(2026, 12, 21),
        name: format!("{pid} workout"),
        description: String::new(),
        sport: "Run".into(),
        program: prog.clone(),
        raw_fit: None,
        degraded_notes: Vec::new(),
    };

    store
        .replace_planned_workouts_range(
            "trainasone",
            "2026-12-20",
            "2026-12-25",
            &[make("trainasone", "t1")],
        )
        .unwrap();
    store
        .replace_planned_workouts_range(
            "intervals_icu",
            "2026-12-20",
            "2026-12-25",
            &[make("intervals_icu", "i1")],
        )
        .unwrap();

    let removed = store.clear_provider_planned_workouts("trainasone").unwrap();
    assert_eq!(removed, 1);

    let remaining = store
        .list_planned_workouts_range("2026-12-20", "2026-12-25")
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].provider_id, "intervals_icu");
}
