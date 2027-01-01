export interface BleWatchDevice {
  id: string;
  name: string;
  rssi: number | null;
}

export interface BleWatchInfo {
  id: string;
  name: string;
  protocol_version: number;
  battery_pct: number | null;
  firmware: string | null;
}

export interface BridgeWatchInfo {
  connected: boolean;
  watch_name: string | null;
  watch_address: string | null;
  protocol_version: number | null;
  battery_pct: number | null;
  firmware: string | null;
  bridge_version: string | null;
  error?: string | null;
}

export interface BridgeSavedConfig {
  url: string | null;
  has_token: boolean;
}

export interface WatchStatus {
  usb_drive_mounted: boolean;
  usb_drive_path: string | null;
  usb_serial_available: boolean;
  serial_port: string | null;
  firmware_version: string | null;
  developer_mode: boolean | null;
  ble_connected: boolean;
  ble_name: string | null;
  ble_protocol_version: number | null;
  ble_battery_pct: number | null;
  ble_firmware: string | null;
  bridge_connected: boolean;
  bridge_url: string | null;
  bridge_name: string | null;
  bridge_protocol_version: number | null;
  bridge_battery_pct: number | null;
  bridge_firmware: string | null;
}

export type ThemeMode = "system" | "dark" | "light";
export type AccentColor = "pine" | "alpine" | "violet" | "teal" | "orange" | "red";

export interface TrainingZones {
  hr_max: number;
  hr_lthr: number;
  hr_zones: [number, number, number, number];
  threshold_pace_sec_per_km: number;
  pace_zones_sec_per_km: [number, number, number, number];
}

export interface AggregateZoneDistribution {
  days_back: number;
  hr_seconds: [number, number, number, number, number];
  pace_seconds: [number, number, number, number, number];
  hr_activity_count: number;
  pace_activity_count: number;
}

export interface AthleteProfile {
  weight_kg: number | null;
  height_cm: number | null;
  birth_year: number | null;
  sex: "unspecified" | "male" | "female";
  activity_level: "sedentary" | "lightly_active" | "active" | "very_active";
  sync_weight_from_wellness: boolean;
}

export interface AppSettings {
  units: "km" | "mi";
  sync_days_ahead: number;
  prune_after_days: number;
  auto_upload_intervals: boolean;
  intervals_athlete_id: string;
  smashrun_client_id: string;
  smashrun_username?: string;
  auto_upload_smashrun: boolean;
  theme_mode: ThemeMode;
  accent_color: AccentColor;
  auto_sync_on_connect: boolean;
  week_starts_on: "monday" | "sunday";
  update_channel: "beta" | "stable";
  sync_trainasone_workouts?: boolean;
  zones: TrainingZones;
  athlete?: AthleteProfile;
  bridge_url?: string | null;
}

export interface SyncProgress {
  stage: string;
  detail: string;
  step: number;
  total_steps: number;
}

export interface AppUpdateInfo {
  current_version: string;
  version: string;
  date: string | null;
  body: string | null;
  channel: string;
}

export interface AppUpdateProgress {
  stage: "downloading" | "installing" | "restarting";
  downloaded: number;
  total: number | null;
}

export interface PullRemoteReport {
  fetched: number;
  imported_fit: number;
  imported_streams: number;
  imported_summary: number;
  upgraded: number;
  skipped_existing: number;
  skipped_strava: number;
  warnings: string[];
}

export interface BulkImportReport {
  scanned: number;
  imported: number;
  upgraded: number;
  skipped_duplicates: number;
  skipped_unsupported: number;
  errors: string[];
}

export interface BulkImportProgress {
  processed: number;
  total: number;
  imported: number;
  upgraded: number;
  skipped_duplicates: number;
  errors: number;
  current_file: string;
}

export interface SmashrunStatus {
  has_client_secret: boolean;
  connected: boolean;
  redirect_uri: string;
}

export interface SmashrunPullReport {
  fetched: number;
  imported: number;
  upgraded: number;
  skipped_existing: number;
  warnings: string[];
}

export interface SyncReport {
  activities_found_on_watch: number;
  activities_pulled: number;
  activities_already_archived: number;
  activities_uploaded: number;
  activities_uploaded_smashrun: number;
  workouts_pushed: number;
  workouts_unchanged: number;
  workouts_removed: number;
  apps_synced: number;
  app_records_ingested: number;
  routes_pushed: number;
  routes_unchanged: number;
  routes_removed: number;
  warnings: string[];
  errors: string[];
}

export type StreamKind = "jsonl" | "snapshot";

export interface StreamSpec {
  id: string;
  kind: StreamKind;
  path: string;
  key_field?: string | null;
  day_field?: string | null;
  ts_field?: string | null;
}

export interface KpiItemSpec {
  label: string;
  stream: string;
  field: string;
  unit?: string | null;
  format?: string | null;
  color?: string | null;
  labels?: Record<string, string>;
}

export interface SeriesSpec {
  field: string;
  label: string;
  color?: string | null;
  dashed?: boolean;
}

export interface StateStyleSpec {
  value: number;
  label: string;
  color?: string | null;
}

export interface TableColumnSpec {
  field: string;
  label: string;
  unit?: string | null;
  format?: string | null;
  labels?: Record<string, string>;
}

export interface QuadrantLabelsSpec {
  top_right: string;
  top_left: string;
  bottom_right: string;
  bottom_left: string;
}

export type WidgetSpec =
  | { type: "kpi_row"; title?: string | null; items: KpiItemSpec[] }
  | {
      type: "line_chart";
      title: string;
      stream: string;
      x_field: string;
      series: SeriesSpec[];
      y_unit?: string | null;
    }
  | {
      type: "bar_chart";
      title: string;
      stream: string;
      x_field: string;
      series: SeriesSpec[];
      stacked?: boolean;
      y_unit?: string | null;
    }
  | {
      type: "state_strip";
      title: string;
      stream: string;
      ts_field: string;
      value_field: string;
      state_field: string;
      value_label?: string | null;
      states: StateStyleSpec[];
    }
  | {
      type: "quadrant";
      title: string;
      stream: string;
      x_field: string;
      y_field: string;
      x_label: string;
      y_label: string;
      x_mid: number;
      y_mid: number;
      labels?: QuadrantLabelsSpec | null;
    }
  | {
      type: "calendar_heatmap";
      title: string;
      stream: string;
      day_field: string;
      value_field: string;
      color?: string | null;
    }
  | {
      type: "table";
      title: string;
      stream: string;
      columns: TableColumnSpec[];
    };

export interface RoutineCatalogItem {
  id: string;
  name: string;
  category?: string | null;
  default_duration_s?: number | null;
  default_sets?: number | null;
  default_reps?: number | null;
  default_rest_s?: number | null;
  default_hr_zone?: number | null;
  bilateral?: boolean;
  hidden?: boolean;
}

export interface RoutineBuilderSpec {
  output_path: string;
  output_format: "flat_items_id_sec" | "routines_v1" | string;
  max_routines: number;
  max_items_per_routine: number;
  max_bytes: number;
  min_duration_s?: number | null;
  max_duration_s?: number | null;
  allow_custom_items: boolean;
  allow_repeat_blocks: boolean;
  step_fields: string[];
  catalog: RoutineCatalogItem[];
}

export interface RoutineStep {
  id: string;
  name: string;
  duration_s?: number | null;
  sets?: number | null;
  reps?: number | null;
  rest_s?: number | null;
  weight?: number | null;
  weight_unit?: "lb" | "kg" | string | null;
  hr_zone?: number | null;
  bilateral?: boolean;
}

export type RoutineNode =
  | { kind: "step"; step: RoutineStep }
  | {
      kind: "repeat_block";
      label?: string | null;
      rounds: number;
      rest_between_rounds_s?: number | null;
      steps: RoutineStep[];
    };

export interface SavedAppRoutine {
  id: string;
  app_id: string;
  name: string;
  nodes: RoutineNode[];
  active_on_watch: boolean;
  sort_order: number;
  updated_at: string;
}

export interface RoutineSyncReport {
  app_id: string;
  output_path: string;
  routines_synced: number;
  bytes_written: number;
  removed: boolean;
}

export interface EverfitParsedWorkout {
  name: string;
  equipment: string[];
  nodes: RoutineNode[];
  warnings: string[];
}

export interface PluginSettingField {
  id: string;
  label: string;
  type: string;
  default?: unknown;
  secret?: boolean;
}

export interface PluginManifest {
  schema_version: number;
  id: string;
  name: string;
  version: string;
  description: string;
  runtime: string;
  entrypoint: string[];
  capabilities: string[];
  file_extensions: string[];
  settings: PluginSettingField[];
}

export interface PluginState {
  manifest: PluginManifest;
  enabled: boolean;
  config: Record<string, unknown>;
  is_builtin: boolean;
}

export interface WeatherSlot {
  time_iso: string;
  label: string;
  temp_c: number;
  feels_c: number;
  wind_kmh: number;
  gust_kmh: number | null;
  humidity_pct: number | null;
  precip_mm: number | null;
  precip_prob_pct: number | null;
  uv_index: number | null;
  weather_code: number | null;
  condition: string;
  is_day: boolean;
  is_sunny: boolean;
  is_raining: boolean;
  is_snowing: boolean;
  source: string;
}

export interface OutfitItem {
  kind: "head" | "torso" | "bottoms" | "hands" | "footwear" | string;
  slot: string;
  item: string;
  note: string;
}

export interface RunningOutfit {
  run_feel_c: number;
  items: OutfitItem[];
}

export interface WeatherForecastPayload {
  source_label: string;
  location_label: string;
  lat: number | null;
  lon: number | null;
  fetched_at: string;
  current: WeatherSlot;
  hourly: WeatherSlot[];
  warnings: string[];
}

export interface BlazeAppManifest {
  schema_version: number;
  app_id: string;
  name: string;
  category: string;
  icon: string;
  accent: string;
  streams: StreamSpec[];
  widgets: WidgetSpec[];
  routine_builder?: RoutineBuilderSpec | null;
}

export interface WatchAppSummary {
  app_id: string;
  name: string;
  category: string;
  icon: string;
  accent: string;
  last_synced_at: string;
  total_records: number;
  latest_day: string | null;
}

export interface AppDashboardData {
  summary: WatchAppSummary;
  manifest: BlazeAppManifest;
  snapshots: Record<string, Record<string, unknown>>;
  streams: Record<string, Record<string, unknown>[]>;
  stream_counts: Record<string, number>;
}

export interface CalendarAppBadge {
  app_id: string;
  app_name: string;
  accent: string;
  day_iso: string;
  label: string;
  value: number;
  formatted: string;
}

export interface PlannedWorkout {
  provider_id: string;
  external_event_id: string;
  date: string | null;
  name: string;
  description: string;
  sport: string;
  program: WorkoutProgram;
  degraded_notes: string[];
}

export type StepEnd =
  | { kind: "time_ms"; ms: number }
  | { kind: "distance_cm"; cm: number }
  | { kind: "open" }
  | { kind: "repeat"; from_index: number; count: number };

export type StepTarget =
  | { kind: "open" }
  | { kind: "speed_mmps"; low: number; high: number }
  | { kind: "heart_rate_zone"; zone: number }
  | { kind: "heart_rate_bpm"; low: number; high: number }
  | { kind: "heart_rate_pct_max"; low: number; high: number };

export interface WorkoutStep {
  index: number;
  name: string;
  notes: string;
  end: StepEnd;
  target: StepTarget;
  intensity: "active" | "rest" | "warmup" | "cooldown" | "recovery";
  degraded: boolean;
}

export interface WorkoutProgram {
  name: string;
  description: string;
  sport: string;
  sub_sport: string;
  steps: WorkoutStep[];
  degraded: boolean;
}

export interface WatchWorkoutItem {
  watch_path: string;
  file_name: string;
  scheduled_date: string | null;
  name: string;
  sport: string;
  total_time_ms: number;
  total_dist_cm: number;
  step_count: number;
  step_instances: number;
  degraded: boolean;
  program: WorkoutProgram;
}

export interface GpsAnomalyReport {
  has_issues: boolean;
  spike_count: number;
  null_island_count: number;
  dropout_gaps: number;
  distance_mismatch_pct: number | null;
  stored_distance_m: number;
  gps_distance_m: number;
  summary: string;
}

export interface GpsRepairResult {
  points_removed: number;
  points_interpolated: number;
  old_distance_m: number;
  new_distance_m: number;
}

export interface GpsRepairResponse {
  summary: ActivitySummary;
  detail: ParsedActivity;
  repair: GpsRepairResult;
}

export interface ActivitySummary {
  id: string;
  sha256: string;
  started_at: string | null;
  name: string;
  sport: string;
  subsport: string;
  duration_ms: number;
  elapsed_ms: number;
  distance_m: number;
  avg_hr: number | null;
  max_hr: number | null;
  avg_speed_mps: number | null;
  ascent_m: number | null;
  descent_m: number | null;
  calories: number | null;
  has_gps: boolean;
  has_workout: boolean;
  raw_format: string;
  uploaded_intervals: boolean;
  uploaded_smashrun: boolean;
  gear_id?: string | null;
  exclude_from_pr?: boolean;
}

export type GearKind = "shoes" | "bike" | "other";
export type GearSport = "road_run" | "trail_run" | "cycling" | "hiking" | "other";

export interface GearItem {
  id: string;
  kind: GearKind;
  brand: string;
  model: string;
  nickname: string;
  initial_distance_m: number;
  max_distance_m: number | null;
  default_sport: GearSport | null;
  retired: boolean;
  retired_at: string | null;
  notes: string;
  created_at: string;
  tracked_distance_m: number;
  total_distance_m: number;
  activity_count: number;
}

export interface GearInput {
  id: string | null;
  kind: GearKind;
  brand: string;
  model: string;
  nickname: string;
  initial_distance_m: number;
  max_distance_m: number | null;
  default_sport: GearSport | null;
  retired: boolean;
  notes: string;
}

export type TurnType =
  | "straight"
  | "slight_left"
  | "left"
  | "sharp_left"
  | "slight_right"
  | "right"
  | "sharp_right"
  | "u_turn"
  | "summit"
  | "water"
  | "info"
  | "finish";

export type OsmRoadClass = "path" | "minor" | "major" | "waterway";

export interface RoutePoint {
  lat: number;
  lon: number;
  ele_m: number | null;
  cum_dist_m: number;
}

export interface RouteCue {
  dist_m: number;
  lat: number;
  lon: number;
  track_idx: number;
  turn_type: TurnType;
  text: string;
  from_course_point: boolean;
}

export interface OsmRoadSegment {
  name: string | null;
  class: OsmRoadClass;
  points: [number, number][];
}

export interface StoredRouteSummary {
  id: string;
  slug: string;
  name: string;
  source_format: string;
  distance_m: number;
  ascent_m: number;
  descent_m: number;
  cue_count: number;
  road_segment_count: number;
  has_course_points: boolean;
  osm_status: string;
  sync_to_watch: boolean;
  created_at: string;
}

export interface DetectedClimb {
  start_idx: number;
  end_idx: number;
  start_dist_m: number;
  end_dist_m: number;
  gain_m: number;
  avg_grade_pct: number;
}

export interface StoredRouteDetail {
  summary: StoredRouteSummary;
  points: RoutePoint[];
  cues: RouteCue[];
  roads: OsmRoadSegment[];
  climbs?: DetectedClimb[];
}

export interface RouteSyncReport {
  pushed: number;
  unchanged: number;
  removed: number;
  warnings: string[];
}

export interface AppCatalogEntry {
  id: string;
  name: string;
  app_id: string;
  watch_folder: string;
  app_type: string;
  description: string;
  github_repo: string | null;
  asset_prefix: string | null;
  local_uapp_path: string | null;
  is_private: boolean;
}

export interface CatalogAppView {
  entry: AppCatalogEntry;
  status: "installed" | "update_available" | "not_installed" | "watch_disconnected";
  installed_file: string | null;
  installed_version: string | null;
  installed_crc32: number | null;
  available_source: "local" | "github" | "none";
  available_version: string | null;
  available_file: string | null;
  available_download_url: string | null;
  available_crc32: number | null;
}

export interface WeeklyTotal {
  week_label: string;
  distance_m: number;
  duration_ms: number;
  count: number;
}

export interface TrackPoint {
  timestamp: string | null;
  elapsed_s: number;
  lat: number | null;
  lon: number | null;
  distance_m: number | null;
  speed_mps: number | null;
  altitude_m: number | null;
  hr: number | null;
  cadence: number | null;
}

export interface ActivityLap {
  index: number;
  start_time: string | null;
  elapsed_s: number;
  timer_s: number;
  distance_m: number;
  avg_speed_mps: number | null;
  max_speed_mps: number | null;
  avg_hr: number | null;
  max_hr: number | null;
  ascent_m: number | null;
  descent_m: number | null;
  intensity: string | null;
  lap_trigger: string | null;
  wkt_step_index: number | null;
}

export interface Split {
  index: number;
  distance_m: number;
  duration_s: number;
  avg_speed_mps: number;
  avg_hr: number | null;
  elev_delta_m: number | null;
}

export interface ScheduledPlanItem {
  id: string;
  scheduled_date: string;
  kind: "routine" | "route";
  ref_id: string;
  app_id: string | null;
  title: string;
  subtitle: string;
  created_at: string;
}

export interface StepCompliance {
  lap_index: number;
  step_index: number;
  step_name: string;
  target_desc: string;
  actual_desc: string;
  status: "on_target" | "above_target" | "below_target" | "open";
}

export interface ParsedActivity {
  started_at: string | null;
  name: string;
  sport: string;
  subsport: string;
  duration_ms: number;
  elapsed_ms: number;
  distance_m: number;
  avg_hr: number | null;
  max_hr: number | null;
  avg_speed_mps: number | null;
  ascent_m: number | null;
  descent_m: number | null;
  calories: number | null;
  trackpoints: TrackPoint[];
  laps: ActivityLap[];
  splits_km: Split[];
  splits_mi: Split[];
  step_compliance: StepCompliance[];
  has_workout: boolean;
}

export interface WatchDevInfo {
  protocol: number;
  developer_on: boolean;
  firmware: string | null;
  port_name: string;
}

export interface InstalledApp {
  pid: string;
  app_type: string;
  app_id: string;
  path: string;
  name: string;
}

export interface MemorySegment {
  free: number;
  total: number;
  min_ever: number;
  peak_used: number | null;
}

export interface TaskStackInfo {
  name: string;
  stack_free_min: number;
  priority: number;
  state: string;
}

export interface WatchMemoryReport {
  sys_heap: MemorySegment | null;
  os_heap: MemorySegment | null;
  isr_used: number | null;
  isr_usable: number | null;
  tasks: TaskStackInfo[];
}

export interface InstallResult {
  dest_path: string;
  size_bytes: number;
  crc32: number;
  restarted: boolean;
  message: string;
}

export interface ProviderAccount {
  id: string;
  name: string;
}

export interface PersonalRecordEntry {
  kind: string;
  label: string;
  activity_id: string;
  activity_name: string;
  started_at: string | null;
  value: number;
  distance_m: number | null;
  duration_s: number | null;
  avg_speed_mps: number | null;
  start_tp_idx: number | null;
  end_tp_idx: number | null;
}

export interface PersonalRecordBoard {
  efforts: PersonalRecordEntry[];
  longest_run: PersonalRecordEntry | null;
  biggest_climb: PersonalRecordEntry | null;
}

export interface PrBadge {
  kind: string;
  label: string;
  scope: "all_time" | "year";
  start_tp_idx: number | null;
  end_tp_idx: number | null;
}

export interface PersonalRecordsSummary {
  year: number;
  scanned_count: number;
  all_time: PersonalRecordBoard;
  current_year: PersonalRecordBoard;
  activity_badges: Record<string, PrBadge[]>;
}

export interface WellnessDay {
  day_iso: string;
  weight_kg: number | null;
  body_fat_pct: number | null;
  resting_hr: number | null;
  hrv_rmssd: number | null;
  sleep_secs: number | null;
  steps: number | null;
  spo2_pct: number | null;
  respiratory_rate: number | null;
  kcal_consumed: number | null;
  protein_g: number | null;
  carbs_g: number | null;
  fat_g: number | null;
  hydration_ml: number | null;
  source: string;
  pushed_intervals_at: string | null;
  updated_at: string;
}

export interface WellnessImportReport {
  format: string;
  days_imported: number;
  days_updated: number;
  metrics_summary: string;
  warnings: string[];
}

export interface WellnessPushReport {
  provider: string;
  days_pushed: number;
  days_skipped: number;
  errors: string[];
}

export interface PendingSyncItem {
  id: string;
  kind: "route" | "routine" | "queued_workout" | "planned_workout" | string;
  action: "add" | "update" | "remove" | string;
  title: string;
  subtitle: string;
  app_id: string | null;
  scheduled_date: string | null;
  removable: boolean;
}

export interface PendingSyncSummary {
  total: number;
  routes: number;
  routines: number;
  workouts: number;
  items: PendingSyncItem[];
}

export interface RunDataScreen {
  layout: 1 | 2 | 3 | 4;
  fields: string[];
}

export interface RunProfile {
  id: string;
  name: string;
  run_type?: "road" | "trail" | "track" | "treadmill" | "indoor_track" | "race";
  show_map: boolean;
  screens: RunDataScreen[];
}

export interface RunProfilesConfig {
  schema_version: number;
  active_profile: number;
  weight_kg: number | null;
  profiles: RunProfile[];
}
