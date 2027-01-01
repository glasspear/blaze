//! High-level sync orchestration between watch transport, local archive, and training providers.

use std::collections::{HashMap, HashSet};

use chrono::{Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::apps::sync_watch_apps;
use crate::archive::{ArchiveStore, SyncedWorkoutRecord};
use crate::error::Result;
use crate::fit::model::WorkoutProgram;
use crate::fit::workout_reader::decode_workout;
use crate::fit::workout_writer::{encode_workout, encode_workout_with_timestamp};
use crate::providers::{PlannedWorkout, SmashrunProvider, TrainingProvider};
use crate::routes::{compile_uroute, RouteSyncReport};
use crate::transport::WatchTransport;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchWorkoutItem {
    pub watch_path: String,
    pub file_name: String,
    pub scheduled_date: Option<String>,
    pub name: String,
    pub sport: String,
    pub total_time_ms: u64,
    pub total_dist_cm: u64,
    pub step_count: usize,
    pub step_instances: u32,
    pub degraded: bool,
    pub program: WorkoutProgram,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncProgress {
    pub stage: String,
    pub detail: String,
    pub step: usize,
    pub total_steps: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub activities_found_on_watch: usize,
    pub activities_pulled: usize,
    pub activities_already_archived: usize,
    pub activities_uploaded: usize,
    pub activities_uploaded_smashrun: usize,
    pub workouts_pushed: usize,
    pub workouts_unchanged: usize,
    pub workouts_removed: usize,
    pub apps_synced: usize,
    pub app_records_ingested: usize,
    pub routes_pushed: usize,
    pub routes_unchanged: usize,
    pub routes_removed: usize,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "workout".into()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn parse_schedule_date_from_filename(name: &str) -> Option<NaiveDate> {
    let stem = name
        .strip_suffix(".fit")
        .or_else(|| name.strip_suffix(".FIT"))?;
    NaiveDate::parse_from_str(stem, "%Y-%m-%d").ok()
}

fn collect_fit_files_recursive(
    transport: &dyn WatchTransport,
    dir: &str,
    out: &mut Vec<(String, u64)>,
) -> Result<()> {
    for entry in transport.list_dir(dir)? {
        if entry.is_dir {
            let lower = entry.name.to_lowercase();
            if lower == "workouts" || lower == "routes" || lower == "shareddata" {
                continue;
            }
            collect_fit_files_recursive(transport, &entry.path, out)?;
        } else if entry.name.to_lowercase().ends_with(".fit") {
            out.push((entry.path, entry.size));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct PullWatchReport {
    pub found: usize,
    pub pulled: usize,
    pub already_archived: usize,
    pub warnings: Vec<String>,
}

/// Recursively pull completed `.fit` activities from `/Apps`, `/Activity`, and `/Activities`,
/// skipping workout files (`file_id.type == 5`) and already-archived files by size.
pub fn pull_activities(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
) -> Result<PullWatchReport> {
    let mut report = PullWatchReport::default();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut files: Vec<(String, u64)> = Vec::new();
    let archived_sizes = store.list_archived_watch_file_sizes().unwrap_or_default();

    for root_dir in ["/Apps", "/Activity", "/Activities"] {
        let _ = collect_fit_files_recursive(transport, root_dir, &mut files);
    }

    for (path, remote_size) in files {
        let lower = path.to_lowercase();
        // Skip workout folders or duplicate paths
        if lower.contains("/workouts/")
            || lower.ends_with(".uapp")
            || !seen_paths.insert(path.clone())
        {
            continue;
        }
        if remote_size > 0 {
            if archived_sizes.get(&path) == Some(&remote_size) {
                report.found += 1;
                report.already_archived += 1;
                continue;
            }
            if let Some((cached_size, cached_crc)) =
                store.get_watch_file_digest(&path).ok().flatten()
            {
                if cached_size == remote_size {
                    if cached_crc != 0 {
                        report.found += 1;
                        report.already_archived += 1;
                    }
                    continue;
                }
            }
        }
        let bytes = match transport.read_file(&path) {
            Ok(b) => b,
            Err(e) => {
                report.warnings.push(format!("Read '{path}': {e}"));
                continue;
            }
        };
        // Skip FIT workout files (file_id.type == 5)
        if decode_workout(&bytes).is_ok() {
            let _ = store.set_watch_file_digest(&path, bytes.len() as u64, 0);
            continue;
        }
        report.found += 1;
        let fallback = path
            .rsplit('/')
            .next()
            .unwrap_or("Activity")
            .trim_end_matches(".fit")
            .trim_end_matches(".FIT")
            .to_string();
        match store.ingest_fit_bytes(&bytes, &path, &fallback) {
            Ok(Some(_)) => {
                let _ =
                    store.set_watch_file_digest(&path, bytes.len() as u64, crc32fast::hash(&bytes));
                report.pulled += 1;
            }
            Ok(None) => {
                let _ =
                    store.set_watch_file_digest(&path, bytes.len() as u64, crc32fast::hash(&bytes));
                report.already_archived += 1;
            }
            Err(e) => report.warnings.push(format!("Parse '{path}': {e}")),
        }
    }
    Ok(report)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullRemoteReport {
    pub fetched: usize,
    pub imported_fit: usize,
    pub imported_streams: usize,
    pub imported_summary: usize,
    pub upgraded: usize,
    pub skipped_existing: usize,
    pub skipped_strava: usize,
    pub warnings: Vec<String>,
}

/// Preview planned workouts from Intervals.icu without requiring a mounted watch.
pub async fn preview_intervals_workouts(
    provider: &crate::providers::IntervalsProvider,
    days_back: u32,
    days_ahead: u32,
    today: NaiveDate,
) -> Result<Vec<PlannedWorkout>> {
    let oldest = today - Duration::days(days_back as i64);
    let newest = today + Duration::days(days_ahead as i64);
    provider.fetch_planned_workouts(oldest, newest).await
}

/// Fetch planned workouts for `[oldest, newest]` across all configured training providers,
/// cache them locally in SQLite for offline Calendar viewing, and return the merged list.
pub async fn refresh_planned_workouts_range(
    store: &ArchiveStore,
    providers: &[&dyn TrainingProvider],
    oldest: NaiveDate,
    newest: NaiveDate,
) -> Result<Vec<PlannedWorkout>> {
    let oldest_iso = oldest.format("%Y-%m-%d").to_string();
    let newest_iso = newest.format("%Y-%m-%d").to_string();
    let mut last_err: Option<crate::error::BlazeError> = None;
    let mut any_ok = false;

    for prov in providers {
        match prov.fetch_planned_workouts(oldest, newest).await {
            Ok(planned) => {
                store.replace_planned_workouts_range(
                    prov.id(),
                    &oldest_iso,
                    &newest_iso,
                    &planned,
                )?;
                any_ok = true;
            }
            Err(e) => {
                last_err = Some(e);
            }
        }
    }

    if !providers.is_empty() && !any_ok {
        if let Some(err) = last_err {
            return Err(err);
        }
    }

    store.list_planned_workouts_range(&oldest_iso, &newest_iso)
}

/// Pull historical completed activities from Intervals.icu into the local archive.
/// Tries `/fit-file`, `/file`, then `/streams.json` (map + HR + splits), then summary fallback.
/// Automatically upgrades existing summary-only `remote` rows when richer data is available.
pub async fn pull_intervals_activities(
    store: &ArchiveStore,
    provider: &crate::providers::IntervalsProvider,
    days_back: u32,
    today: NaiveDate,
) -> Result<PullRemoteReport> {
    let oldest = today - Duration::days(days_back.max(1) as i64);
    let batch = provider.fetch_past_activities(oldest, today).await?;
    let mut report = PullRemoteReport {
        fetched: batch.activities.len(),
        skipped_strava: batch.skipped_strava,
        ..Default::default()
    };

    if batch.skipped_strava > 0 {
        report.warnings.push(format!(
            "{} activity(ies) skipped due to Strava API restrictions on Intervals.icu. Connect your watch directly or sync over USB to archive original FIT files.",
            batch.skipped_strava
        ));
    }

    for item in batch.activities {
        let existing_remote_only_id =
            if store.has_remote_upload("intervals_icu", &item.remote_id)? {
                match store.find_remote_only_activity("intervals_icu", &item.remote_id)? {
                    Some(id) => Some(id),
                    None => {
                        report.skipped_existing += 1;
                        continue;
                    }
                }
            } else {
                None
            };

        // 1. Try FIT download (/fit-file then /file)
        if let Ok(Some(bytes)) = provider.download_activity_fit(&item.remote_id).await {
            if let Some(ref existing_id) = existing_remote_only_id {
                if store
                    .upgrade_activity_to_fit(existing_id, &bytes, &item.name)
                    .is_ok()
                {
                    report.upgraded += 1;
                    continue;
                }
            } else {
                let source = format!("intervals_icu://{}", item.remote_id);
                match store.ingest_fit_bytes(&bytes, &source, &item.name) {
                    Ok(Some(summary)) => {
                        let _ = store.mark_uploaded(&summary.id, "intervals_icu", &item.remote_id);
                        report.imported_fit += 1;
                        continue;
                    }
                    Ok(None) => {
                        report.skipped_existing += 1;
                        continue;
                    }
                    Err(e) => {
                        report.warnings.push(format!(
                            "FIT parse '{}': {e} (falling back to streams)",
                            item.name
                        ));
                    }
                }
            }
        }

        // 2. Try streams.json (GPS route, HR, pace, elevation, splits)
        if let Ok(Some(parsed)) = provider.download_activity_streams(&item).await {
            if store
                .ingest_or_upgrade_streams(
                    "intervals_icu",
                    &item.remote_id,
                    existing_remote_only_id.as_deref(),
                    &parsed,
                )
                .is_ok()
            {
                if existing_remote_only_id.is_some() {
                    report.upgraded += 1;
                } else {
                    report.imported_streams += 1;
                }
                continue;
            }
        }

        // If already stored as a summary and neither FIT nor streams were available, skip.
        if existing_remote_only_id.is_some() {
            report.skipped_existing += 1;
            continue;
        }

        // 3. Fallback to summary-only record
        match store.ingest_remote_summary(
            "intervals_icu",
            &item.remote_id,
            item.started_at.as_deref(),
            &item.name,
            &item.sport,
            item.duration_ms,
            item.elapsed_ms,
            item.distance_m,
            item.avg_hr,
            item.max_hr,
            item.avg_speed_mps,
            item.ascent_m,
            item.calories,
        ) {
            Ok(Some(_)) => report.imported_summary += 1,
            Ok(None) => report.skipped_existing += 1,
            Err(e) => report
                .warnings
                .push(format!("Summary save '{}': {e}", item.name)),
        }
    }

    Ok(report)
}

/// Scan `/Workouts` and `/Workouts/Schedule` on the watch and decode each FIT workout.
pub fn list_watch_workouts(transport: &dyn WatchTransport) -> Result<Vec<WatchWorkoutItem>> {
    let mut items = Vec::new();
    for (dir, is_sched) in [("/Workouts/Schedule", true), ("/Workouts", false)] {
        let entries = transport.list_dir(dir).unwrap_or_default();
        for e in entries {
            if e.is_dir || !e.name.to_lowercase().ends_with(".fit") {
                continue;
            }
            let Ok(bytes) = transport.read_file(&e.path) else {
                continue;
            };
            let Ok(program) = decode_workout(&bytes) else {
                continue;
            };
            let (total_time_ms, total_dist_cm, step_instances) = program.totals();
            let scheduled_date = if is_sched {
                parse_schedule_date_from_filename(&e.name).map(|d| d.format("%Y-%m-%d").to_string())
            } else {
                None
            };
            let name = if program.name.trim().is_empty() {
                e.name.trim_end_matches(".fit").to_string()
            } else {
                program.name.clone()
            };
            items.push(WatchWorkoutItem {
                watch_path: e.path,
                file_name: e.name,
                scheduled_date,
                name,
                sport: program.sport.as_str().to_string(),
                total_time_ms,
                total_dist_cm,
                step_count: program.steps.len(),
                step_instances,
                degraded: program.degraded,
                program,
            });
        }
    }

    items.sort_by(|a, b| match (&a.scheduled_date, &b.scheduled_date) {
        (Some(da), Some(db)) => da.cmp(db),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    });
    Ok(items)
}

/// Write a validated local `.fit` workout to the watch.
pub fn push_local_workout_fit(
    transport: &dyn WatchTransport,
    bytes: &[u8],
    file_name: &str,
    scheduled_date: Option<NaiveDate>,
) -> Result<String> {
    // Validate before writing
    decode_workout(bytes)?;
    transport.mkdir_all("/Workouts/Schedule")?;
    let dest = if let Some(d) = scheduled_date {
        format!("/Workouts/Schedule/{}.fit", d.format("%Y-%m-%d"))
    } else {
        let safe = if file_name.to_lowercase().ends_with(".fit") {
            file_name.to_string()
        } else {
            format!("{}.fit", slugify(file_name))
        };
        format!("/Workouts/{safe}")
    };
    transport.write_file(&dest, bytes)?;
    Ok(dest)
}

/// Full sync: pull activities, upload new activities (Intervals.icu & optional Smashrun),
/// push planned workouts, and prune old ones.
pub async fn sync_all(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
    provider: Option<&dyn TrainingProvider>,
    today: NaiveDate,
) -> Result<SyncReport> {
    sync_all_with_smashrun(transport, store, provider, None, today).await
}

pub async fn sync_all_with_smashrun(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
    provider: Option<&dyn TrainingProvider>,
    smashrun: Option<&SmashrunProvider>,
    today: NaiveDate,
) -> Result<SyncReport> {
    sync_all_with_progress(transport, store, provider, smashrun, today, |_| {}).await
}

/// Fetch, cache, and sync planned workouts from a single `TrainingProvider` to the watch.
#[allow(clippy::too_many_arguments)]
pub async fn sync_planned_workouts_for_provider(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
    prov: &dyn TrainingProvider,
    today: NaiveDate,
    window_days: (u32, u32),
    used_schedule_dates: &mut HashSet<NaiveDate>,
    completed_dates: &HashSet<String>,
    report: &mut SyncReport,
) -> Result<()> {
    let (_prune_after_days, sync_days_ahead) = window_days;
    let oldest = today;
    let newest = today + Duration::days(sync_days_ahead as i64);
    match prov.fetch_planned_workouts(oldest, newest).await {
        Ok(planned) => {
            let oldest_iso = oldest.format("%Y-%m-%d").to_string();
            let newest_iso = newest.format("%Y-%m-%d").to_string();
            let _ =
                store.replace_planned_workouts_range(prov.id(), &oldest_iso, &newest_iso, &planned);
            transport.mkdir_all("/Workouts/Schedule")?;
            let existing_records = store.list_synced_workouts(prov.id())?;
            let existing_by_path: HashMap<String, SyncedWorkoutRecord> = existing_records
                .into_iter()
                .map(|r| (r.watch_path.clone(), r))
                .collect();

            let mut active_paths: HashSet<String> = HashSet::new();

            for w in planned {
                for note in &w.degraded_notes {
                    report.warnings.push(format!("{}: {note}", w.name));
                }

                // Skip past dates and days where a completed activity is already synced.
                if let Some(d) = w.date {
                    let d_iso = d.format("%Y-%m-%d").to_string();
                    if d < today || (d == today && completed_dates.contains(&d_iso)) {
                        continue;
                    }
                }

                let (sha, prebuilt_fit) = match w.raw_fit {
                    Some(b) => (ArchiveStore::sha256_hex(&b), Some(b)),
                    None => match encode_workout_with_timestamp(&w.program, 0) {
                        Ok(canonical) => (ArchiveStore::sha256_hex(&canonical), None),
                        Err(e) => {
                            report.errors.push(format!("Encode '{}': {e}", w.name));
                            continue;
                        }
                    },
                };

                let watch_path = match w.date {
                    Some(d) if used_schedule_dates.insert(d) => {
                        format!("/Workouts/Schedule/{}.fit", d.format("%Y-%m-%d"))
                    }
                    Some(d) => {
                        format!(
                            "/Workouts/{}_{}.fit",
                            d.format("%Y-%m-%d"),
                            slugify(&w.name)
                        )
                    }
                    None => format!("/Workouts/{}.fit", slugify(&w.name)),
                };

                active_paths.insert(watch_path.clone());

                let needs_write = existing_by_path
                    .get(&watch_path)
                    .map(|r| r.sha256 != sha)
                    .unwrap_or(true);

                if needs_write {
                    let fit_bytes = match prebuilt_fit {
                        Some(b) => b,
                        None => match encode_workout(&w.program) {
                            Ok(b) => b,
                            Err(e) => {
                                report.errors.push(format!("Encode '{}': {e}", w.name));
                                continue;
                            }
                        },
                    };
                    transport.write_file(&watch_path, &fit_bytes)?;
                    store.upsert_synced_workout(&SyncedWorkoutRecord {
                        watch_path: watch_path.clone(),
                        provider_id: prov.id().into(),
                        external_event_id: w.external_event_id,
                        scheduled_date: w.date.map(|d| d.format("%Y-%m-%d").to_string()),
                        name: w.name,
                        sha256: sha,
                        synced_at: Utc::now().to_rfc3339(),
                    })?;
                    report.workouts_pushed += 1;
                } else {
                    report.workouts_unchanged += 1;
                }
            }

            // Remove workouts previously synced by Blaze that moved/vanished from calendar
            for (old_path, _rec) in existing_by_path {
                if !active_paths.contains(&old_path) {
                    let _ = transport.delete_file(&old_path);
                    let _ = store.delete_synced_workout(&old_path);
                    report.workouts_removed += 1;
                }
            }
        }
        Err(e) => report
            .errors
            .push(format!("Fetch workouts ({}): {e}", prov.display_name())),
    }
    Ok(())
}

pub async fn sync_all_with_progress<F>(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
    provider: Option<&dyn TrainingProvider>,
    smashrun: Option<&SmashrunProvider>,
    today: NaiveDate,
    mut on_progress: F,
) -> Result<SyncReport>
where
    F: FnMut(SyncProgress),
{
    sync_all_full(
        transport,
        store,
        provider,
        smashrun,
        &[],
        today,
        &mut on_progress,
    )
    .await
}

pub async fn sync_all_full<F>(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
    provider: Option<&dyn TrainingProvider>,
    smashrun: Option<&SmashrunProvider>,
    extra_workout_providers: &[&dyn TrainingProvider],
    today: NaiveDate,
    mut on_progress: F,
) -> Result<SyncReport>
where
    F: FnMut(SyncProgress),
{
    const TOTAL_STEPS: usize = 6;
    let mut emit = |step: usize, stage: &str, detail: String| {
        on_progress(SyncProgress {
            stage: stage.to_string(),
            detail,
            step,
            total_steps: TOTAL_STEPS,
        });
    };

    let settings = store.get_settings()?;
    let mut report = SyncReport::default();

    // 1. Pull completed activities from watch
    emit(
        1,
        "Watch activities",
        "Scanning watch for FIT files...".into(),
    );
    let pull_rep = pull_activities(transport, store)?;
    report.activities_found_on_watch = pull_rep.found;
    report.activities_pulled = pull_rep.pulled;
    report.activities_already_archived = pull_rep.already_archived;
    report.warnings.extend(pull_rep.warnings);
    emit(
        1,
        "Watch activities",
        format!(
            "Found {} activity file(s) ({} new)",
            pull_rep.found, pull_rep.pulled
        ),
    );

    // 1b. Discover and ingest Blaze Companion Protocol utility/activity apps
    emit(
        2,
        "Watch Insights",
        "Syncing companion watch app data...".into(),
    );
    match sync_watch_apps(transport, store) {
        Ok(app_rep) => {
            report.apps_synced = app_rep.apps_synced;
            report.app_records_ingested = app_rep.records_ingested;
            report.warnings.extend(app_rep.warnings);
            let _ = store.sync_mend_daily_to_wellness();
        }
        Err(e) => report.warnings.push(format!("App sync: {e}")),
    }

    // 2. Provider sync (upload new activities + push upcoming workouts)
    let oldest_window = today - Duration::days(settings.prune_after_days as i64);
    let completed_dates = store
        .completed_activity_dates(
            &oldest_window.format("%Y-%m-%d").to_string(),
            &today.format("%Y-%m-%d").to_string(),
        )
        .unwrap_or_default();
    let mut used_schedule_dates: HashSet<NaiveDate> = HashSet::new();
    if provider.is_none() && extra_workout_providers.is_empty() {
        report
            .warnings
            .push("No training provider configured — open Settings to connect.".into());
    }
    if let Some(prov) = provider {
        // 2a. Upload pending watch activities (load payloads before awaiting so `store` is not held across .await)
        if settings.auto_upload_intervals {
            let pending = store.pending_uploads(prov.id())?;
            let mut upload_queue = Vec::new();
            for act in pending {
                // Skip empty crash-recovery stubs on auto-upload (manual upload still available).
                if act.duration_ms == 0 && act.distance_m <= 0.0 {
                    continue;
                }
                match store.load_activity_raw(&act.id) {
                    Ok((_, bytes)) => upload_queue.push((act, bytes)),
                    Err(e) => report.errors.push(format!("Load '{}': {e}", act.name)),
                }
            }
            let total_up = upload_queue.len();
            let mut consecutive_errs = 0usize;
            for (idx, (act, bytes)) in upload_queue.into_iter().enumerate() {
                emit(
                    3,
                    "Intervals.icu",
                    format!("Uploading {}/{total_up}: {}", idx + 1, act.name),
                );
                let fname = format!("{}.fit", act.sha256);
                match prov
                    .upload_activity(&bytes, &fname, &act.sha256, &act.name)
                    .await
                {
                    Ok(res) => {
                        consecutive_errs = 0;
                        let _ = store.mark_uploaded(&act.id, prov.id(), &res.remote_id);
                        if !res.already_existed {
                            report.activities_uploaded += 1;
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        report.errors.push(format!("Upload '{}': {msg}", act.name));
                        consecutive_errs += 1;
                        if msg.contains("429") || consecutive_errs >= 3 {
                            report.warnings.push(
                                "Stopped remaining Intervals.icu uploads after repeated errors/rate limit."
                                    .into(),
                            );
                            break;
                        }
                    }
                }
            }
        }

        // 2b. Fetch past (within retention window) + upcoming workouts
        emit(
            3,
            "Intervals.icu",
            "Fetching & pushing planned workouts...".into(),
        );
        sync_planned_workouts_for_provider(
            transport,
            store,
            prov,
            today,
            (settings.prune_after_days, settings.sync_days_ahead),
            &mut used_schedule_dates,
            &completed_dates,
            &mut report,
        )
        .await?;
    }

    for extra_prov in extra_workout_providers {
        emit(
            3,
            extra_prov.display_name(),
            "Fetching & pushing planned workouts...".into(),
        );
        sync_planned_workouts_for_provider(
            transport,
            store,
            *extra_prov,
            today,
            (settings.prune_after_days, settings.sync_days_ahead),
            &mut used_schedule_dates,
            &completed_dates,
            &mut report,
        )
        .await?;
    }

    // 2c. Optional Smashrun auto-upload for new watch .fit running activities
    if settings.auto_upload_smashrun {
        if let Some(sr) = smashrun {
            let pending = store.pending_uploads("smashrun")?;
            let mut upload_queue = Vec::new();
            for act in pending {
                if !crate::providers::is_smashrun_supported_sport(&act.sport) {
                    continue;
                }
                // Smashrun rejects zero-duration or zero-distance runs (manual upload still available).
                if act.duration_ms == 0 || act.distance_m <= 0.0 {
                    continue;
                }
                match store.load_activity_raw(&act.id) {
                    Ok((_, bytes)) => upload_queue.push((act, bytes)),
                    Err(e) => report
                        .errors
                        .push(format!("Load '{}' for Smashrun: {e}", act.name)),
                }
            }
            let total_sr = upload_queue.len();
            let mut consecutive_errs = 0usize;
            for (idx, (act, bytes)) in upload_queue.into_iter().enumerate() {
                emit(
                    4,
                    "Smashrun",
                    format!("Uploading {}/{total_sr}: {}", idx + 1, act.name),
                );
                let fname = format!("{}.fit", act.sha256);
                match sr.upload_activity_fit(&bytes, &fname).await {
                    Ok(res) => {
                        consecutive_errs = 0;
                        let _ = store.mark_uploaded(&act.id, "smashrun", &res.remote_id);
                        if !res.already_existed {
                            report.activities_uploaded_smashrun += 1;
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        report
                            .errors
                            .push(format!("Smashrun upload '{}': {msg}", act.name));
                        consecutive_errs += 1;
                        if msg.contains("429") || consecutive_errs >= 3 {
                            report.warnings.push(
                                "Stopped remaining Smashrun uploads after repeated errors/rate limit."
                                    .into(),
                            );
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2.5 Prune past queued workouts & drain active offline-queued custom workouts
    let today_iso = today.format("%Y-%m-%d").to_string();
    let _ = store.prune_past_queued_watch_workouts(&today_iso);
    for q in store.list_queued_watch_workouts().unwrap_or_default() {
        let sched_date = q
            .scheduled_date
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        match push_local_workout_fit(transport, &q.fit_bytes, &q.file_name, sched_date) {
            Ok(_) => {
                let _ = store.delete_queued_watch_workout(&q.id);
                report.workouts_pushed += 1;
            }
            Err(e) => {
                report
                    .errors
                    .push(format!("Queued workout '{}': {e}", q.name));
            }
        }
    }

    // 3. Prune past (d < today) or completed-today scheduled workouts from `/Workouts/Schedule`
    emit(
        5,
        "Workouts",
        "Pruning past and completed scheduled workouts...".into(),
    );
    let _ = store.prune_past_scheduled_plan_items(&today_iso);
    for entry in transport.list_dir("/Workouts/Schedule").unwrap_or_default() {
        if entry.is_dir {
            continue;
        }
        if let Some(d) = parse_schedule_date_from_filename(&entry.name) {
            let d_iso = d.format("%Y-%m-%d").to_string();
            let is_past = d < today;
            let completed_today = d == today && completed_dates.contains(&d_iso);
            if (is_past || completed_today) && transport.delete_file(&entry.path).is_ok() {
                let _ = store.delete_synced_workout(&entry.path);
                report.workouts_removed += 1;
            }
        }
    }

    // 4. Sync enabled `.uroute` files to `/Apps/SharedData/routes/`
    emit(6, "Routes", "Syncing .uroute files to watch...".into());
    match sync_routes(transport, store) {
        Ok(rr) => {
            report.routes_pushed = rr.pushed;
            report.routes_unchanged = rr.unchanged;
            report.routes_removed = rr.removed;
            report.warnings.extend(rr.warnings);
        }
        Err(e) => report.warnings.push(format!("Route sync: {e}")),
    }

    // 5. Auto-sync active App Routines (e.g. Stretching, Blaze Workout) to watch
    if let Ok(apps) = store.list_watch_apps() {
        for app in apps {
            let has_builder = store
                .get_watch_app_manifest_and_dir(&app.app_id)
                .ok()
                .and_then(|(m, _)| m.routine_builder)
                .is_some();
            if !has_builder {
                continue;
            }
            if let Err(e) = crate::apps::sync_app_routines_to_watch(store, transport, &app.app_id) {
                report
                    .warnings
                    .push(format!("Routine sync ({}): {e}", app.name));
            }
        }
    }

    // 6. Sync Blaze Run configurable data screen profiles if saved
    if let Err(e) = crate::apps::sync_run_profiles_to_watch(store, transport) {
        report.warnings.push(format!("Run profiles sync: {e}"));
    }

    // 7. Sync Blaze Sundial watch face configuration if saved
    if let Err(e) = crate::apps::sync_watch_face_to_watch(store, transport) {
        report.warnings.push(format!("Watch face sync: {e}"));
    }

    let _ = Local::now(); // explicit local date reference
    Ok(report)
}

const WATCH_ROUTES_DIR: &str = "/Apps/SharedData/routes";
const MANAGED_ROUTES_MANIFEST: &str = "/Apps/SharedData/routes/.blaze_managed.json";

/// Compile and sync enabled routes as compact `.uroute` binaries into `/Apps/SharedData/routes/`.
/// Unmanaged files in that directory are left untouched.
pub fn sync_routes(
    transport: &dyn WatchTransport,
    store: &ArchiveStore,
) -> Result<RouteSyncReport> {
    let mut report = RouteSyncReport::default();
    let synced = store.list_synced_routes_detail()?;

    // Load previously managed filenames (if present).
    let prev_managed: HashSet<String> = transport
        .read_file(MANAGED_ROUTES_MANIFEST)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default();

    if synced.is_empty() && prev_managed.is_empty() {
        return Ok(report);
    }

    transport.mkdir_all(WATCH_ROUTES_DIR)?;

    let mut active_files: HashSet<String> = HashSet::new();
    for route in &synced {
        let file_name = format!("{}.uroute", route.summary.slug);
        let watch_path = format!("{WATCH_ROUTES_DIR}/{file_name}");
        let bytes = match compile_uroute(route) {
            Ok(b) => b,
            Err(e) => {
                report
                    .warnings
                    .push(format!("Compile route '{}': {e}", route.summary.name));
                continue;
            }
        };

        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&bytes);
        let local_crc = hasher.finalize();
        let local_len = bytes.len() as u64;

        let needs_write = match transport.digest_crc32(&watch_path) {
            Ok((remote_len, remote_crc)) => remote_len != local_len || remote_crc != local_crc,
            Err(_) => true,
        };

        active_files.insert(file_name);
        if needs_write {
            transport.write_file(&watch_path, &bytes)?;
            report.pushed += 1;
        } else {
            report.unchanged += 1;
        }
    }

    // Remove `.uroute` files previously managed by Blaze that were unchecked or deleted.
    for old_file in &prev_managed {
        if !active_files.contains(old_file) {
            let old_path = format!("{WATCH_ROUTES_DIR}/{old_file}");
            if transport.delete_file(&old_path).is_ok() {
                report.removed += 1;
            }
        }
    }

    if report.pushed > 0 || report.removed > 0 || prev_managed.len() != active_files.len() {
        let mut manifest_list: Vec<String> = active_files.into_iter().collect();
        manifest_list.sort();
        let manifest_bytes = serde_json::to_vec(&manifest_list)?;
        transport.write_file(MANAGED_ROUTES_MANIFEST, &manifest_bytes)?;
    }

    let synced_ids: Vec<String> = synced.iter().map(|r| r.summary.id.clone()).collect();
    store.record_synced_routes_checkpoints(&synced_ids)?;

    Ok(report)
}
