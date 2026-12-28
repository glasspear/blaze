pub mod builtin_manifests;
pub mod catalog;
pub mod everfit;
pub mod face_config;
pub mod ingest;
pub mod manifest;
pub mod query;
pub mod routines;
pub mod run_profiles;

pub use builtin_manifests::builtin_manifest_for_folder;

pub use catalog::{
    builtin_catalog, custom_apps_path, delete_custom_app, inspect_catalog, install_catalog_app,
    load_merged_catalog, parse_uapp_version, resolve_blaze_update_manifest_url, resolve_local_uapp,
    upsert_custom_app, write_uapp_to_transport, AppCatalogEntry, CatalogAppView,
    BLAZE_STABLE_UPDATER_URL,
};
pub use everfit::{
    everfit_to_fit_training_program, parse_everfit_pdf_bytes, parse_everfit_text,
    EverfitParsedWorkout,
};
pub use face_config::{
    default_watch_face_config, normalize_watch_face_config, serialize_face_json,
    sync_watch_face_to_watch, watch_face_config_hash, WatchFaceConfig, WatchFaceSlots,
    ALLOWED_ACCENTS, ALLOWED_SLOTS, ALLOWED_STYLES, MAX_FACE_JSON_BYTES, WATCH_FACE_WATCH_PATH,
};
pub use ingest::{sync_watch_apps, AppSyncReport};
pub use manifest::{
    validate_and_resolve_stream_path, BlazeAppManifest, KpiItemSpec, QuadrantLabelsSpec,
    RoutineBuilderSpec, RoutineCatalogItem, SeriesSpec, StateStyleSpec, StreamKind, StreamSpec,
    TableColumnSpec, WidgetSpec, MAX_LINES_PER_SYNC, MAX_LINE_BYTES, MAX_MANIFEST_BYTES,
    MAX_SNAPSHOT_BYTES, MAX_STREAMS, MAX_STREAM_BYTES, MAX_WIDGETS,
};
pub use query::{
    export_stream_csv, export_stream_json, get_app_dashboard, list_calendar_app_badges,
    list_watch_apps, AppDashboardData, CalendarAppBadge, WatchAppSummary,
};
pub use routines::{
    count_routine_steps, serialize_routines_for_watch, sync_app_routines_to_watch, RoutineNode,
    RoutineStep, RoutineSyncReport, SavedAppRoutine,
};
pub use run_profiles::{
    default_run_profiles, profiles_content_hash, serialize_profiles_json,
    sync_run_profiles_to_watch, validate_and_normalize_profiles, RunDataScreen, RunProfile,
    RunProfilesConfig, ALLOWED_METRIC_IDS, RUN_PROFILES_WATCH_PATH,
};
