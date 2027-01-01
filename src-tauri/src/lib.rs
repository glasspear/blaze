use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blaze_core::apps::{
    custom_apps_path as core_custom_apps_path, delete_custom_app as core_delete_custom_app,
    everfit_to_fit_training_program, export_stream_csv, export_stream_json,
    get_app_dashboard as core_get_app_dashboard, inspect_catalog as core_inspect_catalog,
    install_catalog_app as core_install_catalog_app,
    list_calendar_app_badges as core_list_calendar_app_badges,
    list_watch_apps as core_list_watch_apps, parse_everfit_pdf_bytes, parse_everfit_text,
    resolve_blaze_update_manifest_url, sync_app_routines_to_watch as core_sync_app_routines,
    upsert_custom_app as core_upsert_custom_app, AppCatalogEntry, AppDashboardData,
    CalendarAppBadge, CatalogAppView, EverfitParsedWorkout, RoutineSyncReport, SavedAppRoutine,
    WatchAppSummary,
};
use blaze_core::archive::{
    import_from_path_with_progress, ActivitySummary, AggregateZoneDistribution, AppSettings,
    ArchiveStore, BulkImportReport, GearInput, GearItem, IngestOutcome, PersonalRecordsSummary,
    SecretStore, TrainingZones, WeeklyTotal,
};
use blaze_core::diagnostics::{build_github_issue_url, open_github_issue_url, DiagnosticsSnapshot};
use blaze_core::fit::{
    encode_workout, export_gpx, export_tcx, validate_program, ParsedActivity, WorkoutProgram,
};
use blaze_core::providers::{
    is_smashrun_supported_sport, normalize_trainasone_url, open_external_url,
    open_smashrun_explorer, pull_smashrun_activities as core_pull_smashrun,
    refresh_smashrun_tokens, run_browser_oauth_flow, smashrun_redirect_uri, IntervalsProvider,
    PlannedWorkout, ProviderAccount, SmashrunProvider, SmashrunPullReport, SmashrunTokens,
    TrainAsOneProvider, TrainingProvider, DEFAULT_REDIRECT_PORT,
};
use blaze_core::routes::{
    fetch_osm_corridor, parse_route_file, synthesize_turn_cues, RouteSyncReport, StoredRouteDetail,
    StoredRouteSummary, DEFAULT_CORRIDOR_M,
};
use blaze_core::sync_engine::{
    list_watch_workouts, preview_intervals_workouts as core_preview_intervals,
    pull_intervals_activities as core_pull_intervals, push_local_workout_fit,
    refresh_planned_workouts_range as core_refresh_planned_workouts_range, sync_all_full,
    sync_routes as core_sync_routes, PullRemoteReport, SyncReport, WatchWorkoutItem,
};
use blaze_core::transport::usb_serial::{
    find_watch_serial_ports, install_uapp_to_drive, InstallResult, InstalledApp, WatchDevInfo,
    WatchMemoryReport, WatchSerial,
};
use blaze_core::transport::{
    detect_watch_volume, eject_volume, scan_ble_watches, validate_bridge_url, BleFtsTransport,
    BleWatchDevice, BleWatchInfo, BridgeWatchInfo, LanBridgeTransport, UsbMassStorageTransport,
    WatchTransport,
};
use chrono::{Datelike, Local, NaiveDate};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State, Url};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub version: String,
    pub date: Option<String>,
    pub body: Option<String>,
    pub channel: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppUpdateProgress {
    pub stage: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SmashrunStatus {
    pub has_client_secret: bool,
    pub connected: bool,
    pub redirect_uri: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeSavedConfig {
    pub url: Option<String>,
    pub has_token: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WatchStatus {
    pub usb_drive_mounted: bool,
    pub usb_drive_path: Option<String>,
    pub usb_serial_available: bool,
    pub serial_port: Option<String>,
    pub firmware_version: Option<String>,
    pub developer_mode: Option<bool>,
    pub ble_connected: bool,
    pub ble_name: Option<String>,
    pub ble_protocol_version: Option<u32>,
    pub ble_battery_pct: Option<u8>,
    pub ble_firmware: Option<String>,
    pub bridge_connected: bool,
    pub bridge_url: Option<String>,
    pub bridge_name: Option<String>,
    pub bridge_protocol_version: Option<u32>,
    pub bridge_battery_pct: Option<u8>,
    pub bridge_firmware: Option<String>,
}

struct AppState {
    store: Mutex<ArchiveStore>,
    ble: Arc<Mutex<Option<Arc<BleFtsTransport>>>>,
    bridge: Arc<Mutex<Option<Arc<LanBridgeTransport>>>>,
    log_running: Arc<AtomicBool>,
    ejecting: Arc<AtomicBool>,
    syncing: Arc<AtomicBool>,
}

struct ResetBoolGuard(Arc<AtomicBool>);
impl Drop for ResetBoolGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn secret_store() -> Result<SecretStore, String> {
    SecretStore::open_default().map_err(|e| e.to_string())
}

fn load_intervals_key() -> Option<String> {
    secret_store().ok().and_then(|s| s.get_intervals_api_key())
}

fn load_smashrun_secret() -> Option<String> {
    secret_store()
        .ok()
        .and_then(|s| s.get_smashrun_client_secret())
}

fn load_smashrun_tokens() -> Option<SmashrunTokens> {
    secret_store().ok().and_then(|s| s.get_smashrun_tokens())
}

fn load_trainasone_url() -> Option<String> {
    secret_store().ok().and_then(|s| s.get_trainasone_ics_url())
}

fn load_phone_bridge_token() -> Option<String> {
    secret_store().ok().and_then(|s| s.get_phone_bridge_token())
}

fn save_phone_bridge_token(token: &str) -> Result<(), String> {
    secret_store()?
        .set_phone_bridge_token(token)
        .map_err(|e| e.to_string())
}

fn save_smashrun_tokens(tokens: &SmashrunTokens) -> Result<(), String> {
    secret_store()?
        .set_smashrun_tokens(tokens)
        .map_err(|e| e.to_string())
}

async fn resolve_smashrun_provider(client_id: &str) -> Result<SmashrunProvider, String> {
    let mut tokens =
        load_smashrun_tokens().ok_or_else(|| "Smashrun is not connected.".to_string())?;
    if tokens.is_expired() {
        if let (Some(rt), Some(secret)) = (tokens.refresh_token.clone(), load_smashrun_secret()) {
            tokens = refresh_smashrun_tokens(client_id, &secret, &rt)
                .await
                .map_err(|e| e.to_string())?;
            let _ = save_smashrun_tokens(&tokens);
        }
    }
    Ok(SmashrunProvider::new(tokens.access_token))
}

fn build_watch_status(
    ble_slot: &Arc<Mutex<Option<Arc<BleFtsTransport>>>>,
    bridge_slot: &Arc<Mutex<Option<Arc<LanBridgeTransport>>>>,
) -> WatchStatus {
    let vol = detect_watch_volume();
    let ports = find_watch_serial_ports();
    let serial_port = ports.first().cloned();
    let ble_info = ble_slot
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.info().clone()));
    let bridge_snapshot = bridge_slot.lock().ok().and_then(|g| {
        g.as_ref()
            .map(|b| (b.base_url().to_string(), b.info().clone()))
    });
    WatchStatus {
        usb_drive_mounted: vol.is_some(),
        usb_drive_path: vol.map(|p| p.display().to_string()),
        usb_serial_available: serial_port.is_some(),
        serial_port,
        firmware_version: ble_info
            .as_ref()
            .and_then(|i| i.firmware.clone())
            .or_else(|| {
                bridge_snapshot
                    .as_ref()
                    .and_then(|(_, i)| i.firmware.clone())
            }),
        developer_mode: None,
        ble_connected: ble_info.is_some(),
        ble_name: ble_info.as_ref().map(|i| i.name.clone()),
        ble_protocol_version: ble_info.as_ref().map(|i| i.protocol_version),
        ble_battery_pct: ble_info.as_ref().and_then(|i| i.battery_pct),
        ble_firmware: ble_info.as_ref().and_then(|i| i.firmware.clone()),
        bridge_connected: bridge_snapshot.is_some(),
        bridge_url: bridge_snapshot.as_ref().map(|(u, _)| u.clone()),
        bridge_name: bridge_snapshot
            .as_ref()
            .and_then(|(_, i)| i.watch_name.clone()),
        bridge_protocol_version: bridge_snapshot
            .as_ref()
            .and_then(|(_, i)| i.protocol_version),
        bridge_battery_pct: bridge_snapshot.as_ref().and_then(|(_, i)| i.battery_pct),
        bridge_firmware: bridge_snapshot
            .as_ref()
            .and_then(|(_, i)| i.firmware.clone()),
    }
}

fn require_watch_root() -> Result<PathBuf, String> {
    detect_watch_volume().ok_or_else(|| "UNA Watch USB drive is not mounted.".to_string())
}

fn active_transport(state: &State<'_, AppState>) -> Result<Arc<dyn WatchTransport>, String> {
    if let Some(root) = detect_watch_volume() {
        return Ok(Arc::new(UsbMassStorageTransport::new(root)));
    }
    if let Ok(guard) = state.ble.lock() {
        if let Some(ref ble) = *guard {
            return Ok(ble.clone());
        }
    }
    if let Ok(guard) = state.bridge.lock() {
        if let Some(ref bridge) = *guard {
            return Ok(bridge.clone());
        }
    }
    Err(
        "No UNA Watch connected. Plug in via USB, connect over BLE, or connect via Phone Bridge."
            .into(),
    )
}

#[tauri::command]
fn get_watch_status(state: State<'_, AppState>) -> WatchStatus {
    build_watch_status(&state.ble, &state.bridge)
}

#[tauri::command]
async fn ble_scan() -> Result<Vec<BleWatchDevice>, String> {
    tauri::async_runtime::spawn_blocking(|| scan_ble_watches(Duration::from_secs(5)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn ble_connect(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: Option<String>,
) -> Result<BleWatchInfo, String> {
    let ble = tauri::async_runtime::spawn_blocking(move || {
        BleFtsTransport::connect(device_id.as_deref(), Duration::from_secs(6))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let info = ble.info().clone();
    let arc = Arc::new(ble);
    if let Ok(mut guard) = state.ble.lock() {
        if let Some(old) = guard.replace(arc) {
            old.disconnect();
        }
    }
    let _ = app.emit(
        "watch-status",
        build_watch_status(&state.ble, &state.bridge),
    );
    Ok(info)
}

#[tauri::command]
async fn ble_disconnect(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let old = state.ble.lock().ok().and_then(|mut g| g.take());
    if let Some(ble) = old {
        tauri::async_runtime::spawn_blocking(move || ble.disconnect())
            .await
            .map_err(|e| e.to_string())?;
    }
    let _ = app.emit(
        "watch-status",
        build_watch_status(&state.ble, &state.bridge),
    );
    Ok(())
}

#[tauri::command]
fn get_bridge_saved_config(state: State<'_, AppState>) -> Result<BridgeSavedConfig, String> {
    let url = state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .get_settings()
        .map_err(|e| e.to_string())?
        .bridge_url;
    Ok(BridgeSavedConfig {
        url,
        has_token: load_phone_bridge_token().is_some(),
    })
}

#[tauri::command]
async fn bridge_connect(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    token: Option<String>,
) -> Result<BridgeWatchInfo, String> {
    let clean_url = validate_bridge_url(&url).map_err(|e| e.to_string())?;
    let effective_token = match token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None => load_phone_bridge_token()
            .ok_or_else(|| "Enter the pairing token shown in Blaze Bridge.".to_string())?,
    };
    let connect_url = clean_url.clone();
    let connect_token = effective_token.clone();

    let bridge = tauri::async_runtime::spawn_blocking(move || {
        LanBridgeTransport::connect(&connect_url, &connect_token)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let info = bridge.info().clone();
    save_phone_bridge_token(&effective_token)?;
    if let Ok(store) = state.store.lock() {
        if let Ok(mut settings) = store.get_settings() {
            settings.bridge_url = Some(clean_url);
            let _ = store.save_settings(&settings);
        }
    }
    if let Ok(mut guard) = state.bridge.lock() {
        *guard = Some(Arc::new(bridge));
    }
    let _ = app.emit(
        "watch-status",
        build_watch_status(&state.ble, &state.bridge),
    );
    Ok(info)
}

#[tauri::command]
async fn bridge_disconnect(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if let Ok(mut guard) = state.bridge.lock() {
        guard.take();
    }
    let _ = app.emit(
        "watch-status",
        build_watch_status(&state.ble, &state.bridge),
    );
    Ok(())
}

#[tauri::command]
async fn eject_watch(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let root = require_watch_root()?;
    state.ejecting.store(true, Ordering::SeqCst);
    let _guard = ResetBoolGuard(state.ejecting.clone());

    let res = tauri::async_runtime::spawn_blocking(move || eject_volume(&root))
        .await
        .map_err(|e| e.to_string())?;
    res.map_err(|e| e.to_string())?;

    let _ = app.emit(
        "watch-status",
        build_watch_status(&state.ble, &state.bridge),
    );
    Ok("Watch ejected safely. You can unplug USB now.".into())
}

#[tauri::command]
async fn run_sync(app: AppHandle, state: State<'_, AppState>) -> Result<SyncReport, String> {
    if state.syncing.swap(true, Ordering::SeqCst) {
        return Err("Sync is already in progress.".into());
    }
    let sync_flag = state.syncing.clone();

    let transport = match active_transport(&state) {
        Ok(t) => t,
        Err(e) => {
            sync_flag.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let (data_dir, athlete_id, smashrun_client_id, auto_upload_smashrun, sync_trainasone_workouts) = {
        let store = match state.store.lock() {
            Ok(s) => s,
            Err(e) => {
                sync_flag.store(false, Ordering::SeqCst);
                return Err(e.to_string());
            }
        };
        let settings = match store.get_settings() {
            Ok(s) => s,
            Err(e) => {
                sync_flag.store(false, Ordering::SeqCst);
                return Err(e.to_string());
            }
        };
        (
            store.data_dir().to_path_buf(),
            settings.intervals_athlete_id,
            settings.smashrun_client_id,
            settings.auto_upload_smashrun,
            settings.sync_trainasone_workouts,
        )
    };
    let key = load_intervals_key();
    let has_smashrun = auto_upload_smashrun && load_smashrun_tokens().is_some();
    let tao_url = if sync_trainasone_workouts {
        load_trainasone_url()
    } else {
        None
    };
    let today = Local::now().date_naive();

    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ResetBoolGuard(sync_flag);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        let provider = key.map(|k| IntervalsProvider::new(athlete_id, k));
        let sr = if has_smashrun {
            rt.block_on(resolve_smashrun_provider(&smashrun_client_id))
                .ok()
        } else {
            None
        };
        let tao = tao_url.map(TrainAsOneProvider::new);
        let mut extra_providers: Vec<&dyn TrainingProvider> = Vec::new();
        if let Some(ref t) = tao {
            extra_providers.push(t as &dyn TrainingProvider);
        }
        rt.block_on(sync_all_full(
            transport.as_ref(),
            &store,
            provider.as_ref().map(|p| p as &dyn TrainingProvider),
            sr.as_ref(),
            &extra_providers,
            today,
            |progress| {
                let _ = app.emit("sync-progress", progress);
            },
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_watch_workouts_cmd(
    state: State<'_, AppState>,
) -> Result<Vec<WatchWorkoutItem>, String> {
    let transport = active_transport(&state)?;
    tauri::async_runtime::spawn_blocking(move || list_watch_workouts(transport.as_ref()))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn push_local_workout(
    state: State<'_, AppState>,
    file_path: String,
    scheduled_date: Option<String>,
) -> Result<String, String> {
    let transport = active_transport(&state)?;
    let bytes = std::fs::read(&file_path).map_err(|e| e.to_string())?;
    let fname = PathBuf::from(&file_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workout.fit")
        .to_string();
    let date = scheduled_date
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    tauri::async_runtime::spawn_blocking(move || {
        push_local_workout_fit(transport.as_ref(), &bytes, &fname, date)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn push_workout_program(
    state: State<'_, AppState>,
    program: WorkoutProgram,
    scheduled_date: Option<String>,
) -> Result<String, String> {
    validate_program(&program).map_err(|e| e.to_string())?;
    let bytes = encode_workout(&program).map_err(|e| e.to_string())?;
    let slug: String = program
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(40)
        .collect();
    let fname = if slug.is_empty() {
        "workout.fit".to_string()
    } else {
        format!("{slug}.fit")
    };
    let date = scheduled_date
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let transport = active_transport(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        push_local_workout_fit(transport.as_ref(), &bytes, &fname, date)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn export_workout_program_fit(program: WorkoutProgram, dest_path: String) -> Result<usize, String> {
    validate_program(&program).map_err(|e| e.to_string())?;
    let bytes = encode_workout(&program).map_err(|e| e.to_string())?;
    std::fs::write(&dest_path, &bytes).map_err(|e| e.to_string())?;
    Ok(bytes.len())
}

#[tauri::command]
async fn delete_watch_workout(
    state: State<'_, AppState>,
    watch_path: String,
) -> Result<(), String> {
    let transport = active_transport(&state)?;
    tauri::async_runtime::spawn_blocking(move || transport.delete_file(&watch_path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_activities(state: State<'_, AppState>) -> Result<Vec<ActivitySummary>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.list_activities().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_weekly_totals(state: State<'_, AppState>) -> Result<Vec<WeeklyTotal>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.weekly_totals(12).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_activity_detail(state: State<'_, AppState>, id: String) -> Result<ParsedActivity, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.load_activity_detail(&id).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct GpsRepairResponse {
    summary: ActivitySummary,
    detail: ParsedActivity,
    repair: blaze_core::fit::GpsRepairResult,
}

#[tauri::command]
fn analyze_activity_gps(
    state: State<'_, AppState>,
    id: String,
) -> Result<blaze_core::fit::GpsAnomalyReport, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let detail = store.load_activity_detail(&id).map_err(|e| e.to_string())?;
    Ok(blaze_core::fit::detect_gps_anomalies(&detail))
}

#[tauri::command]
fn repair_activity_gps(
    state: State<'_, AppState>,
    id: String,
) -> Result<GpsRepairResponse, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let (summary, detail, repair) = store.apply_gps_repair(&id).map_err(|e| e.to_string())?;
    Ok(GpsRepairResponse {
        summary,
        detail,
        repair,
    })
}

#[tauri::command]
fn import_activity_file(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<Option<ActivitySummary>, String> {
    let bytes = std::fs::read(&file_path).map_err(|e| e.to_string())?;
    let p = PathBuf::from(&file_path);
    let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported");
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let fmt = match ext.as_str() {
        "tcx" => "tcx",
        "gpx" => "gpx",
        _ => "fit",
    };
    match store
        .ingest_activity_smart(fmt, &bytes, &file_path, name)
        .map_err(|e| e.to_string())?
    {
        IngestOutcome::Added(a) | IngestOutcome::Upgraded(a) => Ok(Some(a)),
        IngestOutcome::Duplicate => Ok(None),
    }
}

#[tauri::command]
async fn import_activity_bulk(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<BulkImportReport, String> {
    let data_dir = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.data_dir().to_path_buf()
    };
    tauri::async_runtime::spawn_blocking(move || {
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        import_from_path_with_progress(&store, PathBuf::from(path).as_path(), |prog| {
            let _ = app.emit("bulk-import-progress", prog);
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn delete_activity(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.delete_activity(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn count_summary_activities(state: State<'_, AppState>) -> Result<usize, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .count_summary_only_activities()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_summary_activities(state: State<'_, AppState>) -> Result<usize, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .delete_summary_only_activities()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_gear(state: State<'_, AppState>) -> Result<Vec<GearItem>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.list_gear().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_gear(state: State<'_, AppState>, input: GearInput) -> Result<GearItem, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.save_gear(&input).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_gear_retired(
    state: State<'_, AppState>,
    id: String,
    retired: bool,
) -> Result<GearItem, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .set_gear_retired(&id, retired)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_gear(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.delete_gear(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn set_activity_gear(
    state: State<'_, AppState>,
    activity_id: String,
    gear_id: Option<String>,
) -> Result<bool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .set_activity_gear(&activity_id, gear_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_activity_exclude_pr(
    state: State<'_, AppState>,
    id: String,
    excluded: bool,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .set_activity_exclude_from_pr(&id, excluded)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_aggregate_zones(
    state: State<'_, AppState>,
    days_back: u32,
) -> Result<AggregateZoneDistribution, String> {
    let data_dir = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.data_dir().to_path_buf()
    };
    let today = Local::now().date_naive();
    tauri::async_runtime::spawn_blocking(move || {
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        store
            .aggregate_zones(days_back, today)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_personal_records(
    state: State<'_, AppState>,
) -> Result<PersonalRecordsSummary, String> {
    let data_dir = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.data_dir().to_path_buf()
    };
    let year = Local::now().year();
    tauri::async_runtime::spawn_blocking(move || {
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        store.personal_records(year).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pull_intervals_zones(state: State<'_, AppState>) -> Result<TrainingZones, String> {
    let key = load_intervals_key().ok_or_else(|| "No Intervals.icu API key saved.".to_string())?;
    let athlete_id = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .get_settings()
            .map_err(|e| e.to_string())?
            .intervals_athlete_id
    };
    let provider = IntervalsProvider::new(athlete_id, key);
    provider
        .fetch_training_zones()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn smashrun_get_status() -> SmashrunStatus {
    SmashrunStatus {
        has_client_secret: load_smashrun_secret().is_some(),
        connected: load_smashrun_tokens().is_some(),
        redirect_uri: smashrun_redirect_uri(DEFAULT_REDIRECT_PORT),
    }
}

#[tauri::command]
fn smashrun_save_client_secret(client_secret: String) -> Result<(), String> {
    secret_store()?
        .set_smashrun_client_secret(&client_secret)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn smashrun_save_token(access_token: String) -> Result<(), String> {
    let trimmed = access_token.trim();
    if trimmed.is_empty() {
        return Err("Access token cannot be empty.".into());
    }
    let tokens = SmashrunTokens::from_personal_token(trimmed.to_string());
    save_smashrun_tokens(&tokens)
}

#[tauri::command]
fn smashrun_open_explorer() -> Result<(), String> {
    open_smashrun_explorer().map_err(|e| e.to_string())
}

#[tauri::command]
async fn smashrun_oauth_connect(
    state: State<'_, AppState>,
    client_id: String,
    client_secret: Option<String>,
) -> Result<ProviderAccount, String> {
    let secret = match client_secret.filter(|s| !s.trim().is_empty()) {
        Some(s) => {
            secret_store()?
                .set_smashrun_client_secret(&s)
                .map_err(|e| e.to_string())?;
            s.trim().to_string()
        }
        None => load_smashrun_secret()
            .ok_or_else(|| "Enter your Smashrun Client Secret first.".to_string())?,
    };
    {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let mut settings = store.get_settings().map_err(|e| e.to_string())?;
        settings.smashrun_client_id = client_id.trim().to_string();
        store.save_settings(&settings).map_err(|e| e.to_string())?;
    }
    let tokens = run_browser_oauth_flow(client_id.trim(), &secret, DEFAULT_REDIRECT_PORT)
        .await
        .map_err(|e| e.to_string())?;
    save_smashrun_tokens(&tokens)?;
    let acc = SmashrunProvider::new(tokens.access_token)
        .test_connection()
        .await
        .map_err(|e| e.to_string())?;
    if !acc.name.trim().is_empty() && acc.name != "Smashrun Athlete" {
        if let Ok(store) = state.store.lock() {
            if let Ok(mut settings) = store.get_settings() {
                settings.smashrun_username = acc.name.trim().to_string();
                let _ = store.save_settings(&settings);
            }
        }
    }
    Ok(acc)
}

#[tauri::command]
async fn smashrun_test_connection(state: State<'_, AppState>) -> Result<ProviderAccount, String> {
    let client_id = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .get_settings()
            .map_err(|e| e.to_string())?
            .smashrun_client_id
    };
    let provider = resolve_smashrun_provider(&client_id).await?;
    let acc = provider
        .test_connection()
        .await
        .map_err(|e| e.to_string())?;
    if !acc.name.trim().is_empty() && acc.name != "Smashrun Athlete" {
        if let Ok(store) = state.store.lock() {
            if let Ok(mut settings) = store.get_settings() {
                settings.smashrun_username = acc.name.trim().to_string();
                let _ = store.save_settings(&settings);
            }
        }
    }
    Ok(acc)
}

#[tauri::command]
async fn open_activity_external(
    state: State<'_, AppState>,
    activity_id: String,
    provider: String,
) -> Result<String, String> {
    if provider != "smashrun" && provider != "intervals_icu" {
        return Err(format!("Unsupported provider: {provider}"));
    }
    let (remote_id, client_id, mut smashrun_username) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let rid = store
            .get_activity_remote_id(&activity_id, &provider)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Activity has not been synced with {provider}."))?;
        let s = store.get_settings().map_err(|e| e.to_string())?;
        (rid, s.smashrun_client_id, s.smashrun_username)
    };
    let safe_id = remote_id.trim();
    if safe_id.is_empty()
        || !safe_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Invalid remote activity ID.".into());
    }
    let url = if provider == "intervals_icu" {
        format!("https://intervals.icu/activities/{safe_id}")
    } else {
        if smashrun_username.trim().is_empty() {
            if let Ok(sr) = resolve_smashrun_provider(&client_id).await {
                if let Ok(acc) = sr.test_connection().await {
                    if !acc.name.trim().is_empty() && acc.name != "Smashrun Athlete" {
                        smashrun_username = acc.name.trim().to_string();
                        if let Ok(store) = state.store.lock() {
                            if let Ok(mut settings) = store.get_settings() {
                                settings.smashrun_username = smashrun_username.clone();
                                let _ = store.save_settings(&settings);
                            }
                        }
                    }
                }
            }
        }
        let safe_user: String = smashrun_username
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_' || *c == '-')
            .collect();
        if safe_user.is_empty() {
            "https://smashrun.com/".to_string()
        } else {
            format!("https://smashrun.com/{safe_user}/run/{safe_id}")
        }
    };
    open_external_url(&url).map_err(|e| e.to_string())?;
    Ok(url)
}

#[tauri::command]
fn smashrun_disconnect() -> Result<(), String> {
    secret_store()?
        .clear_smashrun_tokens()
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn pull_smashrun_activities(
    state: State<'_, AppState>,
    days_back: u32,
) -> Result<SmashrunPullReport, String> {
    let (data_dir, client_id) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let s = store.get_settings().map_err(|e| e.to_string())?;
        (store.data_dir().to_path_buf(), s.smashrun_client_id)
    };
    let today = Local::now().date_naive();
    tauri::async_runtime::spawn_blocking(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        let provider = rt.block_on(resolve_smashrun_provider(&client_id))?;
        rt.block_on(core_pull_smashrun(&store, &provider, days_back, today))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn upload_activity_to_smashrun(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let (client_id, summary, bytes) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let s = store.get_settings().map_err(|e| e.to_string())?;
        let (summary, bytes) = store.load_activity_raw(&id).map_err(|e| e.to_string())?;
        (s.smashrun_client_id, summary, bytes)
    };
    if summary.raw_format != "fit" {
        return Err("Only FIT activities can be uploaded to Smashrun.".into());
    }
    if !is_smashrun_supported_sport(&summary.sport) {
        return Err(format!(
            "Smashrun only accepts running activities (this activity is '{}').",
            summary.sport
        ));
    }
    let provider = resolve_smashrun_provider(&client_id).await?;
    let res = provider
        .upload_activity_fit(&bytes, &format!("{}.fit", summary.sha256))
        .await
        .map_err(|e| e.to_string())?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .mark_uploaded(&summary.id, "smashrun", &res.remote_id)
        .map_err(|e| e.to_string())?;
    if res.already_existed {
        Ok("Already present on Smashrun.".into())
    } else {
        Ok(format!("Uploaded to Smashrun (ID {}).", res.remote_id))
    }
}

#[tauri::command]
fn export_activity_file(
    state: State<'_, AppState>,
    id: String,
    format: String,
    dest_path: String,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    match format.to_lowercase().as_str() {
        "fit" => {
            let (_, bytes) = store.load_activity_raw(&id).map_err(|e| e.to_string())?;
            std::fs::write(dest_path, bytes).map_err(|e| e.to_string())
        }
        "gpx" => {
            let parsed = store.load_activity_detail(&id).map_err(|e| e.to_string())?;
            std::fs::write(dest_path, export_gpx(&parsed)).map_err(|e| e.to_string())
        }
        "tcx" => {
            let parsed = store.load_activity_detail(&id).map_err(|e| e.to_string())?;
            std::fs::write(dest_path, export_tcx(&parsed)).map_err(|e| e.to_string())
        }
        other => Err(format!("Unsupported export format: {other}")),
    }
}

#[tauri::command]
async fn upload_activity_to_intervals(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let key =
        load_intervals_key().ok_or_else(|| "Intervals.icu API key not configured.".to_string())?;
    let (athlete_id, summary, bytes) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        let (summary, bytes) = store.load_activity_raw(&id).map_err(|e| e.to_string())?;
        (settings.intervals_athlete_id, summary, bytes)
    };
    if summary.raw_format != "fit" {
        return Err("Only FIT activities can be uploaded in P0.".into());
    }
    let provider = IntervalsProvider::new(athlete_id, key);
    let res = provider
        .upload_activity(
            &bytes,
            &format!("{}.fit", summary.sha256),
            &summary.sha256,
            &summary.name,
        )
        .await
        .map_err(|e| e.to_string())?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .mark_uploaded(&summary.id, provider.id(), &res.remote_id)
        .map_err(|e| e.to_string())?;
    if res.already_existed {
        Ok("Already present on Intervals.icu.".into())
    } else {
        Ok(format!("Uploaded to Intervals.icu (ID {}).", res.remote_id))
    }
}

#[tauri::command]
fn dev_info() -> Result<WatchDevInfo, String> {
    let mut s = WatchSerial::open_default(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    s.dev_info().map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_apps() -> Result<Vec<InstalledApp>, String> {
    let mut s = WatchSerial::open_default(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    s.require_developer_mode().map_err(|e| e.to_string())?;
    s.dev_apps().map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_launch(pid: String) -> Result<(), String> {
    let mut s = WatchSerial::open_default(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    s.require_developer_mode().map_err(|e| e.to_string())?;
    s.dev_launch(&pid).map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_stop(pid: String) -> Result<(), String> {
    let mut s = WatchSerial::open_default(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    s.require_developer_mode().map_err(|e| e.to_string())?;
    s.dev_stop(&pid).map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_mem() -> Result<WatchMemoryReport, String> {
    let mut s = WatchSerial::open_default(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    s.require_developer_mode().map_err(|e| e.to_string())?;
    s.dev_mem().map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_install_uapp(file_path: String) -> Result<InstallResult, String> {
    install_uapp_to_drive(std::path::Path::new(&file_path), None, None).map_err(|e| e.to_string())
}

#[tauri::command]
fn dev_log_start(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if state.log_running.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let running = state.log_running.clone();
    std::thread::spawn(move || {
        let mut serial = match WatchSerial::open_default(Duration::from_secs(3)) {
            Ok(s) => s,
            Err(e) => {
                let _ = app.emit("watch-log", format!("[error] {e}\n"));
                running.store(false, Ordering::SeqCst);
                return;
            }
        };
        if let Err(e) = serial.require_developer_mode() {
            let _ = app.emit("watch-log", format!("[error] {e}\n"));
            running.store(false, Ordering::SeqCst);
            return;
        }
        if let Err(e) = serial.dev_log(true) {
            let _ = app.emit("watch-log", format!("[error] {e}\n"));
            running.store(false, Ordering::SeqCst);
            return;
        }
        while running.load(Ordering::SeqCst) {
            let _ = serial.pump(Duration::from_millis(200), |chunk| {
                let text = String::from_utf8_lossy(chunk).to_string();
                let _ = app.emit("watch-log", text);
            });
        }
        let _ = serial.dev_log(false);
    });
    Ok(())
}

#[tauri::command]
fn dev_log_stop(state: State<'_, AppState>) {
    state.log_running.store(false, Ordering::SeqCst);
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.get_settings().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.save_settings(&settings).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_intervals_key(api_key: String) -> Result<(), String> {
    secret_store()?
        .set_intervals_api_key(&api_key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn has_intervals_key() -> bool {
    load_intervals_key().is_some()
}

fn remove_provider_workouts(
    state: &State<'_, AppState>,
    provider_id: &str,
) -> Result<usize, String> {
    let (removed, watch_paths) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let removed = store
            .clear_provider_planned_workouts(provider_id)
            .map_err(|e| e.to_string())?;
        let watch_paths = store
            .clear_provider_synced_workouts(provider_id)
            .map_err(|e| e.to_string())?;
        (removed, watch_paths)
    };
    if !watch_paths.is_empty() {
        if let Ok(transport) = active_transport(state) {
            for p in watch_paths {
                let _ = transport.delete_file(&p);
            }
        }
    }
    Ok(removed)
}

#[tauri::command]
fn clear_intervals_key(
    state: State<'_, AppState>,
    remove_workouts: Option<bool>,
) -> Result<usize, String> {
    secret_store()?
        .clear_intervals_api_key()
        .map_err(|e| e.to_string())?;
    if let Ok(store) = state.store.lock() {
        let _ = store.clear_provider_planned_workouts("intervals_icu");
    }
    if remove_workouts.unwrap_or(false) {
        remove_provider_workouts(&state, "intervals_icu")
    } else {
        Ok(0)
    }
}

#[tauri::command]
fn has_trainasone_url() -> bool {
    load_trainasone_url().is_some()
}

#[tauri::command]
fn save_trainasone_url(url: String) -> Result<(), String> {
    let normalized = normalize_trainasone_url(&url).map_err(|e| e.to_string())?;
    secret_store()?
        .set_trainasone_ics_url(&normalized)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_trainasone_url(
    state: State<'_, AppState>,
    remove_workouts: Option<bool>,
) -> Result<usize, String> {
    secret_store()?
        .clear_trainasone_ics_url()
        .map_err(|e| e.to_string())?;
    if let Ok(store) = state.store.lock() {
        let _ = store.clear_provider_planned_workouts("trainasone");
    }
    if remove_workouts.unwrap_or(false) {
        remove_provider_workouts(&state, "trainasone")
    } else {
        Ok(0)
    }
}

#[tauri::command]
async fn test_trainasone_connection() -> Result<ProviderAccount, String> {
    let url = load_trainasone_url()
        .ok_or_else(|| "No TrainAsONE calendar feed URL saved.".to_string())?;
    TrainAsOneProvider::new(url)
        .test_connection()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn test_intervals_connection(state: State<'_, AppState>) -> Result<ProviderAccount, String> {
    let key = load_intervals_key().ok_or_else(|| "No Intervals.icu API key saved.".to_string())?;
    let athlete_id = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .get_settings()
            .map_err(|e| e.to_string())?
            .intervals_athlete_id
    };
    let provider = IntervalsProvider::new(athlete_id, key);
    provider.test_connection().await.map_err(|e| e.to_string())
}

#[tauri::command]
async fn pull_intervals_activities(
    state: State<'_, AppState>,
    days_back: u32,
) -> Result<PullRemoteReport, String> {
    let key = load_intervals_key().ok_or_else(|| "No Intervals.icu API key saved.".to_string())?;
    let (data_dir, athlete_id) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        (
            store.data_dir().to_path_buf(),
            settings.intervals_athlete_id,
        )
    };
    let today = Local::now().date_naive();

    tauri::async_runtime::spawn_blocking(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        let provider = IntervalsProvider::new(athlete_id, key);
        rt.block_on(core_pull_intervals(&store, &provider, days_back, today))
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_intervals_workouts(
    state: State<'_, AppState>,
) -> Result<Vec<PlannedWorkout>, String> {
    let key = load_intervals_key().ok_or_else(|| "No Intervals.icu API key saved.".to_string())?;
    let (athlete_id, days_back, days_ahead) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        (
            settings.intervals_athlete_id,
            settings.prune_after_days,
            settings.sync_days_ahead,
        )
    };
    let today = Local::now().date_naive();
    let provider = IntervalsProvider::new(athlete_id, key);
    core_preview_intervals(&provider, days_back, days_ahead, today)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_calendar_planned_workouts(
    state: State<'_, AppState>,
    oldest: String,
    newest: String,
) -> Result<Vec<PlannedWorkout>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .list_planned_workouts_range(&oldest, &newest)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn refresh_calendar_planned_workouts(
    state: State<'_, AppState>,
    oldest: String,
    newest: String,
) -> Result<Vec<PlannedWorkout>, String> {
    let oldest_date = NaiveDate::parse_from_str(&oldest, "%Y-%m-%d")
        .map_err(|e| format!("Invalid oldest date '{oldest}': {e}"))?;
    let newest_date = NaiveDate::parse_from_str(&newest, "%Y-%m-%d")
        .map_err(|e| format!("Invalid newest date '{newest}': {e}"))?;
    let (data_dir, athlete_id) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        (
            store.data_dir().to_path_buf(),
            settings.intervals_athlete_id,
        )
    };
    let intervals_key = load_intervals_key();
    let tao_url = load_trainasone_url();

    tauri::async_runtime::spawn_blocking(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let store = ArchiveStore::open_at(data_dir).map_err(|e| e.to_string())?;
        let mut owned_providers: Vec<Box<dyn TrainingProvider>> = Vec::new();
        if let Some(key) = intervals_key {
            owned_providers.push(Box::new(IntervalsProvider::new(athlete_id, key)));
        }
        if let Some(url) = tao_url {
            owned_providers.push(Box::new(TrainAsOneProvider::new(url)));
        }
        let provider_refs: Vec<&dyn TrainingProvider> =
            owned_providers.iter().map(|p| p.as_ref()).collect();
        rt.block_on(core_refresh_planned_workouts_range(
            &store,
            &provider_refs,
            oldest_date,
            newest_date,
        ))
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_calendar_app_badges(
    state: State<'_, AppState>,
    oldest: String,
    newest: String,
) -> Result<Vec<CalendarAppBadge>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_list_calendar_app_badges(&store, &oldest, &newest).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_watch_apps(state: State<'_, AppState>) -> Result<Vec<WatchAppSummary>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_list_watch_apps(&store).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_app_dashboard(
    state: State<'_, AppState>,
    app_id: String,
    days_back: Option<u32>,
) -> Result<AppDashboardData, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_get_app_dashboard(&store, &app_id, days_back).map_err(|e| e.to_string())
}

#[tauri::command]
fn export_app_data(
    state: State<'_, AppState>,
    app_id: String,
    stream_id: String,
    format: String,
    dest_path: String,
    days_back: Option<u32>,
) -> Result<usize, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let dash = core_get_app_dashboard(&store, &app_id, days_back).map_err(|e| e.to_string())?;
    let records = dash
        .streams
        .get(&stream_id)
        .ok_or_else(|| format!("Stream '{stream_id}' not found for app '{app_id}'"))?;
    let body = match format.to_lowercase().as_str() {
        "json" => export_stream_json(records).map_err(|e| e.to_string())?,
        "csv" => export_stream_csv(records, None),
        other => return Err(format!("Unsupported export format '{other}'")),
    };
    std::fs::write(&dest_path, body).map_err(|e| e.to_string())?;
    Ok(records.len())
}

#[tauri::command]
fn get_autostart_enabled(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_autostart_enabled(app: AppHandle, enabled: bool) -> Result<(), String> {
    let mgr = app.autolaunch();
    if enabled {
        mgr.enable().map_err(|e| e.to_string())
    } else {
        mgr.disable().map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn list_routes(state: State<'_, AppState>) -> Result<Vec<StoredRouteSummary>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.list_routes().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_route_detail(id: String, state: State<'_, AppState>) -> Result<StoredRouteDetail, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.get_route_detail(&id).map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_route_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<StoredRouteDetail, String> {
    let p = PathBuf::from(&path);
    let file_name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "route.tcx".to_string());
    let bytes = std::fs::read(&p).map_err(|e| format!("Failed to read route file: {e}"))?;
    let parsed = parse_route_file(&file_name, &bytes).map_err(|e| e.to_string())?;

    // Fetch surrounding OSM road corridor; gracefully fall back to breadcrumb-only if offline.
    let (roads, osm_status) = match fetch_osm_corridor(&parsed.points, DEFAULT_CORRIDOR_M).await {
        Ok(segs) if !segs.is_empty() => (segs, "cached"),
        Ok(_) => (Vec::new(), "none"),
        Err(_) => (Vec::new(), "offline"),
    };

    let cues = if parsed.has_course_points {
        parsed.cues.clone()
    } else {
        synthesize_turn_cues(&parsed.points, &roads)
    };

    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .save_route(&parsed, &cues, &roads, osm_status)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn refresh_route_osm(
    id: String,
    state: State<'_, AppState>,
) -> Result<StoredRouteDetail, String> {
    let existing = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.get_route_detail(&id).map_err(|e| e.to_string())?
    };

    let roads = fetch_osm_corridor(&existing.points, DEFAULT_CORRIDOR_M)
        .await
        .map_err(|e| format!("Overpass fetch failed: {e}"))?;
    let osm_status = if roads.is_empty() { "none" } else { "cached" };
    let cues = if existing.summary.has_course_points {
        existing.cues.clone()
    } else {
        synthesize_turn_cues(&existing.points, &roads)
    };

    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .update_route_osm(&id, &roads, osm_status, &cues)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_route_sync(
    id: String,
    sync_to_watch: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .set_route_sync(&id, sync_to_watch)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn add_route_checkpoint(
    id: String,
    checkpoint: blaze_core::routes::RouteCheckpointInput,
    state: State<'_, AppState>,
) -> Result<StoredRouteDetail, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .add_route_checkpoint(&id, &checkpoint)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_route(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.delete_route(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn sync_routes_now(state: State<'_, AppState>) -> Result<RouteSyncReport, String> {
    let transport = active_transport(&state)?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_sync_routes(transport.as_ref(), &store).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_app_routines(
    app_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<SavedAppRoutine>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.list_app_routines(&app_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_app_exercises(
    app_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<blaze_core::apps::RoutineCatalogItem>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .list_learned_exercises(&app_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_app_exercise(
    app_id: String,
    item: blaze_core::apps::RoutineCatalogItem,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .save_app_exercise(&app_id, &item)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_app_exercise(
    app_id: String,
    exercise_id: String,
    name: String,
    is_builtin: bool,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .remove_app_exercise(&app_id, &exercise_id, &name, is_builtin)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_scheduled_plan_items(
    state: State<'_, AppState>,
) -> Result<Vec<blaze_core::archive::ScheduledPlanItem>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let today_iso = chrono::Local::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let _ = store.prune_past_scheduled_plan_items(&today_iso);
    store.list_scheduled_plan_items().map_err(|e| e.to_string())
}

#[tauri::command]
fn add_scheduled_plan_item(
    item: blaze_core::archive::ScheduledPlanItem,
    state: State<'_, AppState>,
) -> Result<blaze_core::archive::ScheduledPlanItem, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .add_scheduled_plan_item(&item)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_scheduled_plan_item(id: String, state: State<'_, AppState>) -> Result<bool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .delete_scheduled_plan_item(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn rename_activity(
    activity_id: String,
    name: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .rename_activity(&activity_id, &name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_app_routine(
    routine: SavedAppRoutine,
    state: State<'_, AppState>,
) -> Result<SavedAppRoutine, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let (manifest, _) = store
        .get_watch_app_manifest_and_dir(&routine.app_id)
        .map_err(|e| e.to_string())?;
    let max_active = manifest
        .routine_builder
        .map(|rb| rb.max_routines)
        .unwrap_or(1);
    store
        .save_app_routine(&routine, max_active)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_app_routine_active(
    app_id: String,
    routine_id: String,
    active: bool,
    state: State<'_, AppState>,
) -> Result<Vec<SavedAppRoutine>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let (manifest, _) = store
        .get_watch_app_manifest_and_dir(&app_id)
        .map_err(|e| e.to_string())?;
    let max_active = manifest
        .routine_builder
        .map(|rb| rb.max_routines)
        .unwrap_or(1);
    store
        .set_app_routine_active(&app_id, &routine_id, active, max_active)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_app_routine(
    app_id: String,
    routine_id: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .delete_app_routine(&app_id, &routine_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn sync_app_routines(
    app_id: String,
    state: State<'_, AppState>,
) -> Result<RoutineSyncReport, String> {
    let transport = active_transport(&state)?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_sync_app_routines(&store, transport.as_ref(), &app_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn import_everfit_pdf(file_path: String) -> Result<EverfitParsedWorkout, String> {
    let bytes = std::fs::read(&file_path).map_err(|e| e.to_string())?;
    parse_everfit_pdf_bytes(&bytes).map_err(|e| e.to_string())
}

#[tauri::command]
fn parse_everfit_workout_text(raw_text: String) -> Result<EverfitParsedWorkout, String> {
    parse_everfit_text(&raw_text).map_err(|e| e.to_string())
}

#[tauri::command]
async fn push_everfit_as_training_fit(
    state: State<'_, AppState>,
    parsed: EverfitParsedWorkout,
    scheduled_date: Option<String>,
) -> Result<String, String> {
    let program = everfit_to_fit_training_program(&parsed);
    validate_program(&program).map_err(|e| e.to_string())?;
    let bytes = encode_workout(&program).map_err(|e| e.to_string())?;
    let slug: String = parsed
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(40)
        .collect();
    let fname = if slug.is_empty() {
        "everfit_strength.fit".to_string()
    } else {
        format!("{slug}.fit")
    };
    let date = scheduled_date
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
    let transport = active_transport(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        push_local_workout_fit(transport.as_ref(), &bytes, &fname, date)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_blaze_apps(
    check_github: bool,
    state: State<'_, AppState>,
) -> Result<Vec<CatalogAppView>, String> {
    let data_dir = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.data_dir().to_path_buf()
    };
    let transport = active_transport(&state).ok();
    Ok(core_inspect_catalog(&data_dir, transport.as_deref(), check_github).await)
}

#[tauri::command]
async fn install_blaze_app(
    id: String,
    local_override: Option<String>,
    state: State<'_, AppState>,
) -> Result<InstallResult, String> {
    let data_dir = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store.data_dir().to_path_buf()
    };
    let transport = active_transport(&state)?;
    let res = core_install_catalog_app(
        &data_dir,
        transport.as_ref(),
        &id,
        local_override.as_deref(),
    )
    .await
    .map_err(|e| e.to_string())?;

    if let Ok(entries) = blaze_core::apps::load_merged_catalog(&data_dir) {
        if let Some(entry) = entries.into_iter().find(|e| e.id == id) {
            if let Some(raw_manifest) =
                blaze_core::apps::builtin_manifest_for_folder(&entry.watch_folder)
            {
                if let Ok(manifest) = blaze_core::apps::BlazeAppManifest::parse_and_validate(
                    raw_manifest.as_bytes(),
                    &entry.watch_folder,
                ) {
                    if let Ok(manifest_json) = serde_json::to_string(&manifest) {
                        if let Ok(store) = state.store.lock() {
                            let now = chrono::Utc::now().to_rfc3339();
                            let _ = store.upsert_watch_app(
                                &manifest.app_id,
                                &entry.watch_folder,
                                &manifest.name,
                                &manifest.category,
                                &manifest.icon,
                                &manifest_json,
                                &now,
                            );
                        }
                    }
                }
            }
        }
    }

    Ok(res)
}

#[tauri::command]
fn save_custom_blaze_app(
    entry: AppCatalogEntry,
    state: State<'_, AppState>,
) -> Result<Vec<AppCatalogEntry>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_upsert_custom_app(store.data_dir(), entry).map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_custom_blaze_app(
    id: String,
    state: State<'_, AppState>,
) -> Result<Vec<AppCatalogEntry>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    core_delete_custom_app(store.data_dir(), &id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_custom_apps_path(state: State<'_, AppState>) -> Result<String, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    Ok(core_custom_apps_path(store.data_dir())
        .to_string_lossy()
        .to_string())
}

#[tauri::command]
fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

fn collect_diagnostics_snapshot(
    app: &AppHandle,
    state: &State<'_, AppState>,
) -> Result<DiagnosticsSnapshot, String> {
    let status = build_watch_status(&state.ble, &state.bridge);
    let transport_mode = match (
        status.usb_drive_mounted,
        status.ble_connected,
        status.bridge_connected,
    ) {
        (true, _, _) => "USB Mass Storage",
        (false, true, _) => "BLE FTS",
        (false, false, true) => "Phone Bridge",
        (false, false, false) => "Disconnected",
    }
    .to_string();

    let has_intervals = load_intervals_key().is_some();
    let has_smashrun = load_smashrun_tokens().is_some();
    let has_tao = load_trainasone_url().is_some();

    let mut connected_providers = Vec::new();
    if has_intervals {
        connected_providers.push("Intervals.icu".to_string());
    }
    if has_smashrun {
        connected_providers.push("Smashrun".to_string());
    }
    if has_tao {
        connected_providers.push("TrainAsONE".to_string());
    }

    let store = state.store.lock().map_err(|e| e.to_string())?;
    let settings = store.get_settings().map_err(|e| e.to_string())?;
    let enabled_plugins: Vec<String> = blaze_core::plugins::list_plugins(store.data_dir(), &store)
        .into_iter()
        .filter(|p| p.enabled)
        .map(|p| p.manifest.id)
        .collect();
    let activity_count = store.list_activities().map(|v| v.len()).unwrap_or(0);
    let route_count = store.list_routes().map(|v| v.len()).unwrap_or(0);
    let watch_app_count = store.list_watch_apps().map(|v| v.len()).unwrap_or(0);
    let wellness_day_count = store.list_wellness_days(3650).map(|v| v.len()).unwrap_or(0);
    let routine_count: usize = ["una-stretching", "blaze-workout"]
        .iter()
        .map(|id| store.list_app_routines(id).map(|v| v.len()).unwrap_or(0))
        .sum();

    let today = chrono::Local::now().date_naive();
    let mut active_providers = std::collections::HashSet::new();
    if has_intervals {
        active_providers.insert("intervals_icu");
    }
    if settings.sync_trainasone_workouts && has_tao {
        active_providers.insert("trainasone");
    }
    let pending_sync_count = store
        .compute_pending_watch_sync_for_providers(today, Some(&active_providers))
        .map(|s| s.total)
        .unwrap_or(0);

    Ok(DiagnosticsSnapshot {
        blaze_version: app.package_info().version.to_string(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        update_channel: settings.update_channel,
        transport_mode,
        usb_serial_detected: status.usb_serial_available,
        watch_firmware: status.firmware_version.or(status.ble_firmware),
        ble_protocol_version: status.ble_protocol_version,
        connected_providers,
        enabled_plugins,
        units: settings.units,
        activity_count,
        route_count,
        routine_count,
        wellness_day_count,
        watch_app_count,
        pending_sync_count,
    })
}

#[tauri::command]
fn get_sanitized_diagnostics(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let snap = collect_diagnostics_snapshot(&app, &state)?;
    Ok(snap.to_markdown())
}

#[tauri::command]
fn open_feedback_issue(
    app: AppHandle,
    state: State<'_, AppState>,
    kind: String,
) -> Result<String, String> {
    let snap = collect_diagnostics_snapshot(&app, &state)?;
    let url = build_github_issue_url(&kind, &snap).map_err(|e| e.to_string())?;
    open_github_issue_url(&url).map_err(|e| e.to_string())?;
    Ok(url)
}

#[tauri::command]
async fn check_app_update(
    app: AppHandle,
    channel: String,
) -> Result<Option<AppUpdateInfo>, String> {
    let endpoint = resolve_blaze_update_manifest_url(&channel).await;
    let url = Url::parse(&endpoint).map_err(|e| e.to_string())?;
    let updater = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    Ok(Some(AppUpdateInfo {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        date: update.date.map(|d| d.to_string()),
        body: update.body.clone(),
        channel,
    }))
}

#[tauri::command]
async fn install_app_update(app: AppHandle, channel: String) -> Result<(), String> {
    let endpoint = resolve_blaze_update_manifest_url(&channel).await;
    let url = Url::parse(&endpoint).map_err(|e| e.to_string())?;
    let updater = app
        .updater_builder()
        .endpoints(vec![url])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "No update is currently available.".to_string())?;

    let mut downloaded: u64 = 0;
    let app_for_chunk = app.clone();
    let app_for_finish = app.clone();
    update
        .download_and_install(
            move |chunk_len, total| {
                downloaded += chunk_len as u64;
                let _ = app_for_chunk.emit(
                    "app-update-progress",
                    AppUpdateProgress {
                        stage: "downloading".into(),
                        downloaded,
                        total,
                    },
                );
            },
            move || {
                let _ = app_for_finish.emit(
                    "app-update-progress",
                    AppUpdateProgress {
                        stage: "installing".into(),
                        downloaded,
                        total: None,
                    },
                );
            },
        )
        .await
        .map_err(|e| e.to_string())?;

    let _ = app.emit(
        "app-update-progress",
        AppUpdateProgress {
            stage: "restarting".into(),
            downloaded,
            total: None,
        },
    );
    app.restart();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[tauri::command]
fn list_plugins(
    state: State<'_, AppState>,
) -> Result<Vec<blaze_core::plugins::PluginState>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    Ok(blaze_core::plugins::list_plugins(store.data_dir(), &store))
}

#[tauri::command]
fn save_plugin_config(
    plugin_id: String,
    enabled: bool,
    config: serde_json::Value,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .set_plugin_config(&plugin_id, enabled, &config)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn detect_home_coordinates(state: State<'_, AppState>) -> Result<Option<(f64, f64)>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.latest_gps_origin().map_err(|e| e.to_string())
}

#[tauri::command]
async fn fetch_weather_forecast(
    config_override: Option<serde_json::Value>,
    state: State<'_, AppState>,
) -> Result<blaze_core::plugins::weather_wear::WeatherForecastPayload, String> {
    use blaze_core::plugins::weather_wear::{
        fetch_weather_forecast as core_fetch_weather, WeatherPluginConfig, WEATHER_WEAR_PLUGIN_ID,
    };
    let (mut cfg, fallback_coords) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let raw_cfg = match config_override {
            Some(v) => v,
            None => store
                .get_plugin_config(WEATHER_WEAR_PLUGIN_ID)
                .map_err(|e| e.to_string())?
                .map(|(_, c)| c)
                .unwrap_or_else(|| serde_json::json!({})),
        };
        let parsed: WeatherPluginConfig = serde_json::from_value(raw_cfg).unwrap_or_default();
        let fallback = store.latest_gps_origin().ok().flatten();
        (parsed, fallback)
    };
    // For Open-Meteo or Hybrid when user hasn't set explicit coords, seed from latest GPS run.
    let needs_fallback = (cfg.source == "open_meteo"
        || (cfg.source == "hybrid" && cfg.station_url.trim().is_empty()))
        && (cfg.lat.is_none() || cfg.lon.is_none());
    if needs_fallback {
        if let Some((la, lo)) = fallback_coords {
            cfg.lat = Some(la);
            cfg.lon = Some(lo);
        }
    }
    core_fetch_weather(&cfg).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn get_run_profiles(
    state: State<'_, AppState>,
) -> Result<blaze_core::apps::RunProfilesConfig, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let weight = store
        .latest_wellness_weight_kg()
        .ok()
        .flatten()
        .map(|(_, w)| w)
        .or_else(|| store.get_settings().ok().and_then(|s| s.athlete.weight_kg));
    Ok(store
        .get_run_profiles()
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| blaze_core::apps::default_run_profiles(weight)))
}

#[tauri::command]
fn get_default_run_profiles(
    state: State<'_, AppState>,
) -> Result<blaze_core::apps::RunProfilesConfig, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let weight = store
        .latest_wellness_weight_kg()
        .ok()
        .flatten()
        .map(|(_, w)| w)
        .or_else(|| store.get_settings().ok().and_then(|s| s.athlete.weight_kg));
    Ok(blaze_core::apps::default_run_profiles(weight))
}

#[tauri::command]
fn save_run_profiles(
    config: blaze_core::apps::RunProfilesConfig,
    state: State<'_, AppState>,
) -> Result<blaze_core::apps::RunProfilesConfig, String> {
    let norm =
        blaze_core::apps::validate_and_normalize_profiles(&config).map_err(|e| e.to_string())?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store.save_run_profiles(&norm).map_err(|e| e.to_string())?;
    Ok(norm)
}

#[tauri::command]
fn sync_run_profiles_now(state: State<'_, AppState>) -> Result<bool, String> {
    let transport = active_transport(&state)?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    blaze_core::apps::sync_run_profiles_to_watch(&store, transport.as_ref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_watch_face_config(
    state: State<'_, AppState>,
) -> Result<blaze_core::apps::WatchFaceConfig, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    Ok(store
        .get_watch_face_config()
        .map_err(|e| e.to_string())?
        .unwrap_or_else(blaze_core::apps::default_watch_face_config))
}

#[tauri::command]
fn save_watch_face_config(
    config: blaze_core::apps::WatchFaceConfig,
    state: State<'_, AppState>,
) -> Result<blaze_core::apps::WatchFaceConfig, String> {
    let norm = blaze_core::apps::normalize_watch_face_config(&config);
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .save_watch_face_config(&norm)
        .map_err(|e| e.to_string())?;
    Ok(norm)
}

#[tauri::command]
fn sync_watch_face_now(state: State<'_, AppState>) -> Result<bool, String> {
    let transport = active_transport(&state)?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    blaze_core::apps::sync_watch_face_to_watch(&store, transport.as_ref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_pending_watch_sync(
    state: State<'_, AppState>,
) -> Result<blaze_core::archive::PendingSyncSummary, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let today = chrono::Local::now().date_naive();
    let today_iso = today.format("%Y-%m-%d").to_string();
    let _ = store.prune_past_queued_watch_workouts(&today_iso);
    let settings = store.get_settings().map_err(|e| e.to_string())?;
    let mut active_providers = std::collections::HashSet::new();
    if load_intervals_key().is_some() {
        active_providers.insert("intervals_icu");
    }
    if settings.sync_trainasone_workouts && load_trainasone_url().is_some() {
        active_providers.insert("trainasone");
    }
    store
        .compute_pending_watch_sync_for_providers(today, Some(&active_providers))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn queue_workout_program(
    state: State<'_, AppState>,
    program: WorkoutProgram,
    scheduled_date: Option<String>,
) -> Result<String, String> {
    validate_program(&program).map_err(|e| e.to_string())?;
    let bytes = encode_workout(&program).map_err(|e| e.to_string())?;
    let slug: String = program
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .chars()
        .take(40)
        .collect();
    let fname = if slug.is_empty() {
        "workout.fit".to_string()
    } else {
        format!("{slug}.fit")
    };
    let date_opt = scheduled_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .enqueue_watch_workout(&program.name, &fname, date_opt, &bytes)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_queued_watch_workout(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    store
        .delete_queued_watch_workout(&id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_wellness_days(
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<blaze_core::archive::WellnessDay>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let _ = store.sync_mend_daily_to_wellness();
    store
        .list_wellness_days(limit.unwrap_or(365))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn import_wellness_source(
    path: String,
    state: State<'_, AppState>,
) -> Result<blaze_core::archive::WellnessImportReport, String> {
    let p = PathBuf::from(&path);
    let (days, mut report) = tokio::task::spawn_blocking(move || {
        blaze_core::plugins::health_connect::import_wellness_path(&p)
    })
    .await
    .map_err(|e| format!("Wellness import task failed: {e}"))?
    .map_err(|e| e.to_string())?;

    let (inserted, updated) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .upsert_wellness_days(&days)
            .map_err(|e| e.to_string())?
    };
    report.days_imported = inserted;
    report.days_updated = updated;
    Ok(report)
}

#[tauri::command]
async fn scan_wellness_watched_folder(
    state: State<'_, AppState>,
) -> Result<Option<blaze_core::archive::WellnessImportReport>, String> {
    use blaze_core::plugins::health_connect::{
        import_wellness_path, scan_watched_folder, WellnessSyncConfig, HEALTH_CONNECT_PLUGIN_ID,
    };
    let (enabled, cfg_val, cfg) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let (en, raw) = store
            .get_plugin_config(HEALTH_CONNECT_PLUGIN_ID)
            .map_err(|e| e.to_string())?
            .unwrap_or((true, serde_json::json!({})));
        let parsed: WellnessSyncConfig = serde_json::from_value(raw.clone()).unwrap_or_default();
        (en, raw, parsed)
    };
    if !enabled || cfg.watched_folder.trim().is_empty() {
        return Ok(None);
    }
    let folder = PathBuf::from(cfg.watched_folder.trim());
    let Some((candidate, marker)) = scan_watched_folder(&folder, &cfg.last_imported_marker) else {
        return Ok(None);
    };
    let (days, mut report) = tokio::task::spawn_blocking(move || import_wellness_path(&candidate))
        .await
        .map_err(|e| format!("Watched folder import task failed: {e}"))?
        .map_err(|e| e.to_string())?;

    let (inserted, updated) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let res = store
            .upsert_wellness_days(&days)
            .map_err(|e| e.to_string())?;
        let mut next_cfg = cfg_val;
        if let Some(obj) = next_cfg.as_object_mut() {
            obj.insert("last_imported_marker".into(), serde_json::json!(marker));
        }
        let _ = store.set_plugin_config(HEALTH_CONNECT_PLUGIN_ID, enabled, &next_cfg);
        res
    };
    report.days_imported = inserted;
    report.days_updated = updated;
    Ok(Some(report))
}

#[tauri::command]
async fn push_wellness_to_provider(
    days_back: Option<u32>,
    force: Option<bool>,
    state: State<'_, AppState>,
) -> Result<blaze_core::plugins::health_connect::WellnessPushReport, String> {
    use blaze_core::plugins::health_connect::{
        IntervalsWellnessPusher, WellnessPushReport, WellnessPushTarget, WellnessSyncConfig,
        HEALTH_CONNECT_PLUGIN_ID,
    };
    let (cfg, athlete_id, days) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let raw = store
            .get_plugin_config(HEALTH_CONNECT_PLUGIN_ID)
            .map_err(|e| e.to_string())?
            .map(|(_, c)| c)
            .unwrap_or_else(|| serde_json::json!({}));
        let cfg: WellnessSyncConfig = serde_json::from_value(raw).unwrap_or_default();
        let settings = store.get_settings().map_err(|e| e.to_string())?;
        let limit = days_back.unwrap_or(90).clamp(1, 365) as usize;
        let days = store.list_wellness_days(limit).map_err(|e| e.to_string())?;
        (cfg, settings.intervals_athlete_id, days)
    };
    if cfg.push_provider != "intervals_icu" {
        return Err(
            "Select Intervals.icu as the outbound wellness provider in Setup & Sync first.".into(),
        );
    }
    let api_key = SecretStore::open_default()
        .map_err(|e| e.to_string())?
        .get_intervals_api_key()
        .ok_or_else(|| "Intervals.icu API key is not configured in Settings.".to_string())?;
    let pusher = IntervalsWellnessPusher::new(athlete_id, api_key);
    let force_all = force.unwrap_or(false);
    let mut report = WellnessPushReport {
        provider: pusher.provider_id().into(),
        ..WellnessPushReport::default()
    };
    for d in &days {
        if !force_all && d.pushed_intervals_at.is_some() {
            report.days_skipped += 1;
            continue;
        }
        match pusher.push_day(d, &cfg).await {
            Ok(true) => {
                let store = state.store.lock().map_err(|e| e.to_string())?;
                let _ = store.mark_wellness_pushed_intervals(&d.day_iso);
                report.days_pushed += 1;
            }
            Ok(false) => {
                report.days_skipped += 1;
            }
            Err(e) => {
                report.errors.push(format!("{}: {e}", d.day_iso));
            }
        }
    }
    Ok(report)
}

#[tauri::command]
async fn pull_intervals_wellness(
    days_back: Option<u32>,
    state: State<'_, AppState>,
) -> Result<blaze_core::archive::WellnessImportReport, String> {
    let athlete_id = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .get_settings()
            .map_err(|e| e.to_string())?
            .intervals_athlete_id
    };
    let api_key = SecretStore::open_default()
        .map_err(|e| e.to_string())?
        .get_intervals_api_key()
        .ok_or_else(|| "Intervals.icu API key is not configured in Settings.".to_string())?;
    let days = blaze_core::plugins::health_connect::pull_intervals_wellness(
        &athlete_id,
        &api_key,
        days_back.unwrap_or(90),
    )
    .await
    .map_err(|e| e.to_string())?;
    let (inserted, updated) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        store
            .upsert_wellness_days(&days)
            .map_err(|e| e.to_string())?
    };
    Ok(blaze_core::archive::WellnessImportReport {
        format: "intervals_icu".into(),
        days_imported: inserted,
        days_updated: updated,
        metrics_summary: format!("{} days fetched from Intervals.icu", days.len()),
        warnings: vec![],
    })
}

pub fn run() {
    let store = ArchiveStore::open_default().expect("failed to initialize Blaze database");
    let ble_slot: Arc<Mutex<Option<Arc<BleFtsTransport>>>> = Arc::new(Mutex::new(None));
    let bridge_slot: Arc<Mutex<Option<Arc<LanBridgeTransport>>>> = Arc::new(Mutex::new(None));
    let ejecting = Arc::new(AtomicBool::new(false));
    let state = AppState {
        store: Mutex::new(store),
        ble: ble_slot.clone(),
        bridge: bridge_slot.clone(),
        log_running: Arc::new(AtomicBool::new(false)),
        ejecting: ejecting.clone(),
        syncing: Arc::new(AtomicBool::new(false)),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(state)
        .setup(|app| {
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut prev_mounted = false;
                loop {
                    if !ejecting.load(Ordering::SeqCst) {
                        let status = build_watch_status(&ble_slot, &bridge_slot);
                        if status.usb_drive_mounted && !prev_mounted {
                            let _ = handle.emit("watch-connected", status.clone());
                        }
                        prev_mounted = status.usb_drive_mounted;
                        let _ = handle.emit("watch-status", status);
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_watch_status,
            ble_scan,
            ble_connect,
            ble_disconnect,
            get_bridge_saved_config,
            bridge_connect,
            bridge_disconnect,
            eject_watch,
            run_sync,
            list_watch_workouts_cmd,
            push_local_workout,
            push_workout_program,
            export_workout_program_fit,
            delete_watch_workout,
            list_activities,
            get_weekly_totals,
            get_activity_detail,
            analyze_activity_gps,
            repair_activity_gps,
            import_activity_file,
            export_activity_file,
            upload_activity_to_intervals,
            pull_intervals_activities,
            preview_intervals_workouts,
            dev_info,
            dev_apps,
            dev_launch,
            dev_stop,
            dev_mem,
            dev_install_uapp,
            dev_log_start,
            dev_log_stop,
            get_settings,
            save_settings,
            save_intervals_key,
            has_intervals_key,
            clear_intervals_key,
            test_intervals_connection,
            has_trainasone_url,
            save_trainasone_url,
            clear_trainasone_url,
            test_trainasone_connection,
            get_autostart_enabled,
            set_autostart_enabled,
            list_watch_apps,
            get_app_dashboard,
            export_app_data,
            import_activity_bulk,
            delete_activity,
            count_summary_activities,
            delete_summary_activities,
            smashrun_get_status,
            smashrun_save_client_secret,
            smashrun_save_token,
            smashrun_open_explorer,
            smashrun_oauth_connect,
            smashrun_test_connection,
            smashrun_disconnect,
            pull_smashrun_activities,
            upload_activity_to_smashrun,
            open_activity_external,
            list_calendar_planned_workouts,
            refresh_calendar_planned_workouts,
            list_calendar_app_badges,
            list_gear,
            save_gear,
            set_gear_retired,
            delete_gear,
            set_activity_gear,
            set_activity_exclude_pr,
            get_aggregate_zones,
            get_personal_records,
            pull_intervals_zones,
            list_routes,
            get_route_detail,
            import_route_file,
            refresh_route_osm,
            set_route_sync,
            add_route_checkpoint,
            delete_route,
            sync_routes_now,
            list_app_routines,
            list_app_exercises,
            save_app_exercise,
            remove_app_exercise,
            list_scheduled_plan_items,
            add_scheduled_plan_item,
            delete_scheduled_plan_item,
            rename_activity,
            save_app_routine,
            set_app_routine_active,
            delete_app_routine,
            sync_app_routines,
            import_everfit_pdf,
            parse_everfit_workout_text,
            push_everfit_as_training_fit,
            list_blaze_apps,
            install_blaze_app,
            save_custom_blaze_app,
            delete_custom_blaze_app,
            get_custom_apps_path,
            get_app_version,
            get_sanitized_diagnostics,
            open_feedback_issue,
            check_app_update,
            install_app_update,
            list_plugins,
            save_plugin_config,
            detect_home_coordinates,
            fetch_weather_forecast,
            list_wellness_days,
            import_wellness_source,
            scan_wellness_watched_folder,
            push_wellness_to_provider,
            pull_intervals_wellness,
            get_pending_watch_sync,
            queue_workout_program,
            remove_queued_watch_workout,
            get_run_profiles,
            get_default_run_profiles,
            save_run_profiles,
            sync_run_profiles_now,
            get_watch_face_config,
            save_watch_face_config,
            sync_watch_face_now,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Blaze");
}
