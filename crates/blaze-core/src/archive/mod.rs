pub mod bulk_import;
pub mod calories;
pub mod records;
pub mod secrets;
pub mod store;
pub mod zones;

pub use bulk_import::{
    import_from_path, import_from_path_with_progress, BulkImportProgress, BulkImportReport,
};
pub use calories::{
    baseline_multiplier, compute_bmr_kcal, estimate_activity_calories, CalorieEstimate,
};
pub use records::{
    compute_activity_best_efforts, BestEffortCandidate, PersonalRecordBoard, PersonalRecordEntry,
    PersonalRecordsSummary, PrBadge, BEST_EFFORT_TARGETS,
};
pub use secrets::SecretStore;
pub use store::{
    classify_gear_sport, friendly_activity_name, ActivitySummary, AppSettings, ArchiveStore,
    AthleteProfile, GearInput, GearItem, IngestOutcome, PendingSyncItem, PendingSyncSummary,
    QueuedWatchWorkout, ScheduledPlanItem, SyncedWorkoutRecord, WeeklyTotal, WellnessDay,
    WellnessImportReport,
};
pub use zones::{
    compute_activity_zones, hr_zones_from_lthr, hr_zones_from_max_hr, pace_zones_from_threshold,
    ActivityZoneSeconds, AggregateZoneDistribution, TrainingZones,
};
