import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  Award,
  Bug,
  Calendar,
  CalendarDays,
  Check,
  Copy,
  Download,
  ExternalLink,
  Footprints,
  HeartPulse,
  LayoutDashboard,
  LayoutGrid,
  MessageSquarePlus,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  Search,
  Settings,
  Trash2,
  Trophy,
  Upload,
  Usb,
  Watch,
} from "lucide-react";
import changelogRaw from "../CHANGELOG.md?raw";
import { parseChangelog } from "./utils/changelog";
import { ActionMenu } from "./components/ActionMenu";
import { ActivityCharts } from "./components/ActivityCharts";
import { AppDashboard } from "./components/AppDashboard";
import { BlazeAppsView } from "./components/BlazeAppsView";
import { BlazeLogo } from "./components/BlazeLogo";
import { CommandPalette, type CommandItem } from "./components/CommandPalette";
import { DashboardView } from "./components/DashboardView";
import { WatchDock } from "./components/WatchDock";
import { EverfitImportModal } from "./components/EverfitImportModal";
import { GearView } from "./components/GearView";
import { RouteMap } from "./components/RouteMap";
import { RoutesView } from "./components/RoutesView";
import { RoutineBuilder } from "./components/RoutineBuilder";
const RunProfileDesigner = lazy(() =>
  import("./components/RunProfileDesigner").then((m) => ({ default: m.RunProfileDesigner }))
);
const WatchFaceDesigner = lazy(() =>
  import("./components/WatchFaceDesigner").then((m) => ({ default: m.WatchFaceDesigner }))
);
import { WeatherWearView } from "./components/WeatherWearView";
import { WellnessView } from "./components/WellnessView";
import { WorkoutBuilder } from "./components/WorkoutBuilder";
import { TrainingCalendar } from "./components/TrainingCalendar";
import { TrainingZonesCard } from "./components/TrainingZonesCard";
import { ZoneDistributionBars } from "./components/ZoneDistributionBars";
import {
  computeActivityExtras,
  formatElevationShort,
  formatSplitDelta,
} from "./utils/activityStats";
import { gearDisplayName } from "./utils/gear";
import { computeTrackpointZones, DEFAULT_TRAINING_ZONES } from "./utils/zones";
import type {
  AccentColor,
  ActivitySummary,
  AggregateZoneDistribution,
  AppDashboardData,
  AppSettings,
  AppUpdateInfo,
  AppUpdateProgress,
  BridgeSavedConfig,
  BridgeWatchInfo,
  BulkImportProgress,
  BulkImportReport,
  CatalogAppView,
  GearItem,
  InstalledApp,
  InstallResult,
  GpsAnomalyReport,
  GpsRepairResponse,
  ParsedActivity,
  PersonalRecordEntry,
  PersonalRecordsSummary,
  PlannedWorkout,
  PluginState,
  ProviderAccount,
  PullRemoteReport,
  RoutineBuilderSpec,
  SavedAppRoutine,
  ScheduledPlanItem,
  SmashrunPullReport,
  SmashrunStatus,
  StoredRouteSummary,
  SyncProgress,
  SyncReport,
  ThemeMode,
  WatchAppSummary,
  WatchDevInfo,
  WatchMemoryReport,
  WatchStatus,
  WatchWorkoutItem,
  WeeklyTotal,
  PendingSyncSummary,
  WellnessDay,
  WellnessImportReport,
  WellnessPushReport,
} from "./types";
import {
  cmToFeetInches,
  DEFAULT_ATHLETE_PROFILE,
  estimateActivityCalories,
  feetInchesToCm,
  resolveEffectiveWeightKg,
} from "./utils/calories";
import {
  formatBytes,
  formatDate,
  formatDistance,
  formatDurationMs,
  formatPace,
  formatStepEnd,
  formatStepTarget,
  localTodayIso,
} from "./utils/format";

type View = "dashboard" | "activities" | "calendar" | "wellness" | "plan" | "gear" | "watch" | "settings";

const DEFAULT_SETTINGS: AppSettings = {
  units: "km",
  sync_days_ahead: 14,
  prune_after_days: 7,
  auto_upload_intervals: true,
  intervals_athlete_id: "0",
  smashrun_client_id: "",
  auto_upload_smashrun: false,
  theme_mode: "system",
  accent_color: "pine",
  auto_sync_on_connect: true,
  week_starts_on: "monday",
  update_channel: "beta",
  zones: DEFAULT_TRAINING_ZONES,
};

const ACCENTS: { id: AccentColor; label: string; dark: string; light: string }[] = [
  { id: "pine", label: "Pine Green", dark: "#10B981", light: "#059669" },
  { id: "alpine", label: "Alpine Blue", dark: "#3B82F6", light: "#2563EB" },
  { id: "violet", label: "Deep Violet", dark: "#8B5CF6", light: "#7C3AED" },
  { id: "teal", label: "Nordic Teal", dark: "#14B8A6", light: "#0D9488" },
  { id: "orange", label: "Blaze Orange", dark: "#F97316", light: "#EA580C" },
  { id: "red", label: "Crimson Red", dark: "#EF4444", light: "#DC2626" },
];

function isRunningSport(sport: string): boolean {
  const s = sport.trim().toLowerCase();
  return s.includes("run") || s === "treadmill" || s === "track" || s === "street";
}

function useSystemTheme(): "dark" | "light" {
  const [sys, setSys] = useState<"dark" | "light">(() =>
    window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"
  );
  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: light)");
    const handler = (e: MediaQueryListEvent) => setSys(e.matches ? "light" : "dark");
    mq.addEventListener("change", handler);
    return () => mq.removeEventListener("change", handler);
  }, []);
  return sys;
}

export default function App() {
  const systemTheme = useSystemTheme();
  const [view, setView] = useState<View>("dashboard");
  const [wellnessSubTab, setWellnessSubTab] = useState<"health" | "insights">("health");
  const [planSubTab, setPlanSubTab] = useState<"workouts" | "routes" | "routines" | "weather" | "create">("workouts");
  const [plugins, setPlugins] = useState<PluginState[]>([]);
  const [watchSubTab, setWatchSubTab] = useState<
    "blaze_sundial" | "blaze_run" | "blaze_apps" | "devtools"
  >("blaze_sundial");
  const [settingsTab, setSettingsTab] = useState<
    "general" | "connections" | "athlete" | "features" | "about"
  >("general");
  const [openConn, setOpenConn] = useState<"intervals" | "smashrun" | "tao" | null>(null);
  const [cmdkOpen, setCmdkOpen] = useState(false);
  const [devMode, setDevMode] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem("blaze.devMode") === "true";
    } catch {
      return false;
    }
  });
  const [everfitEnabled, setEverfitEnabled] = useState<boolean>(() => {
    try {
      return window.localStorage.getItem("blaze.everfitEnabled") !== "false";
    } catch {
      return true;
    }
  });
  const [newRoutineNonce, setNewRoutineNonce] = useState(0);
  const [routineReloadNonce, setRoutineReloadNonce] = useState(0);
  const toggleEverfitEnabled = useCallback((next: boolean) => {
    setEverfitEnabled(next);
    try {
      window.localStorage.setItem("blaze.everfitEnabled", String(next));
    } catch {
      // ignore storage errors
    }
    if (!next) {
      setEverfitOpen(false);
    }
  }, []);
  const toggleDevMode = useCallback((next: boolean) => {
    setDevMode(next);
    try {
      window.localStorage.setItem("blaze.devMode", String(next));
    } catch {
      // ignore storage errors
    }
    if (!next) {
      setWatchSubTab((cur) => (cur === "devtools" ? "blaze_sundial" : cur));
    }
  }, []);
  const [status, setStatus] = useState<WatchStatus>({
    usb_drive_mounted: false,
    usb_drive_path: null,
    usb_serial_available: false,
    serial_port: null,
    firmware_version: null,
    developer_mode: null,
    bridge_connected: false,
    bridge_url: null,
    bridge_name: null,
    bridge_protocol_version: null,
    bridge_battery_pct: null,
    bridge_firmware: null,
  });
  const [bridgeUrl, setBridgeUrl] = useState("");
  const [bridgeToken, setBridgeToken] = useState("");
  const [bridgeHasSavedToken, setBridgeHasSavedToken] = useState(false);
  const [bridgeBusy, setBridgeBusy] = useState(false);
  const [bridgeGuideOpen, setBridgeGuideOpen] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [savedSettingsSnapshot, setSavedSettingsSnapshot] = useState<string>(
    JSON.stringify(DEFAULT_SETTINGS)
  );
  const settingsRef = useRef<AppSettings>(DEFAULT_SETTINGS);
  settingsRef.current = settings;
  const hasUnsavedSettings = JSON.stringify(settings) !== savedSettingsSnapshot;

  const [autostartEnabled, setAutostartEnabled] = useState(false);
  const [hasKey, setHasKey] = useState(false);
  const [hasTrainAsOne, setHasTrainAsOne] = useState(false);
  const [taoUrlInput, setTaoUrlInput] = useState("");
  const [taoBusy, setTaoBusy] = useState(false);
  const [taoConnStatus, setTaoConnStatus] = useState<{ kind: "ok" | "err"; text: string } | null>(
    null
  );
  const [confirmDisconnectTao, setConfirmDisconnectTao] = useState(false);
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [syncing, setSyncing] = useState(false);
  const syncingRef = useRef(false);
  const [syncProgress, setSyncProgress] = useState<SyncProgress | null>(null);
  const [pendingSync, setPendingSync] = useState<PendingSyncSummary | null>(null);
  const [heightUnit, setHeightUnit] = useState<"cm" | "ft">(() => {
    try {
      return window.localStorage.getItem("blaze.heightUnit") === "ft" ? "ft" : "cm";
    } catch {
      return "cm";
    }
  });
  const toggleHeightUnit = useCallback((next: "cm" | "ft") => {
    setHeightUnit(next);
    try {
      window.localStorage.setItem("blaze.heightUnit", next);
    } catch {
      // ignore storage errors
    }
  }, []);
  const [weightUnit, setWeightUnit] = useState<"kg" | "lb">(() => {
    try {
      const saved = window.localStorage.getItem("blaze.weightUnit");
      if (saved === "kg" || saved === "lb") return saved;
    } catch {
      // ignore storage errors
    }
    return "kg";
  });
  const toggleWeightUnit = useCallback((next: "kg" | "lb") => {
    setWeightUnit(next);
    try {
      window.localStorage.setItem("blaze.weightUnit", next);
    } catch {
      // ignore storage errors
    }
  }, []);
  const [wellnessDays, setWellnessDays] = useState<WellnessDay[]>([]);
  const refreshWellnessDays = useCallback(() => {
    void invoke<WellnessDay[]>("list_wellness_days", { limit: 14 })
      .then((rows) => setWellnessDays(rows))
      .catch(() => {});
  }, []);
  useEffect(() => {
    if (view === "dashboard" || view === "activities" || view === "settings") {
      refreshWellnessDays();
    }
  }, [view, refreshWellnessDays]);
  const refreshPendingSync = useCallback(() => {
    void invoke<PendingSyncSummary>("get_pending_watch_sync")
      .then((res) => setPendingSync(res))
      .catch(() => {});
  }, []);
  const [appVersion, setAppVersion] = useState<string>("");
  const [availableUpdate, setAvailableUpdate] = useState<AppUpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<AppUpdateProgress | null>(null);
  const [updateMessage, setUpdateMessage] = useState<{ kind: "ok" | "err"; text: string } | null>(
    null
  );
  const [diagnosticsPreview, setDiagnosticsPreview] = useState<string | null>(null);
  const [copiedDiag, setCopiedDiag] = useState(false);
  const [loadingDiag, setLoadingDiag] = useState(false);
  const changelogReleases = useMemo(() => parseChangelog(changelogRaw), []);
  const [ejecting, setEjecting] = useState(false);
  const [testingConn, setTestingConn] = useState(false);
  const [connStatus, setConnStatus] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const [savedFeedback, setSavedFeedback] = useState(false);
  const [pullingRemote, setPullingRemote] = useState(false);
  const [pullSource, setPullSource] = useState<"intervals" | "smashrun">("intervals");
  const [backfillDays, setBackfillDays] = useState<number>(90);
  const [backfillReport, setBackfillReport] = useState<PullRemoteReport | null>(null);
  const [bulkReport, setBulkReport] = useState<BulkImportReport | null>(null);
  const [smashrunPullReport, setSmashrunPullReport] = useState<SmashrunPullReport | null>(null);
  const [smashrunStatus, setSmashrunStatus] = useState<SmashrunStatus>({
    has_client_secret: false,
    connected: false,
    redirect_uri: "http://127.0.0.1:18423/callback",
  });
  const [smashrunTokenInput, setSmashrunTokenInput] = useState("");
  const [smashrunSecretInput, setSmashrunSecretInput] = useState("");
  const [smashrunBusy, setSmashrunBusy] = useState(false);
  const [smashrunConnStatus, setSmashrunConnStatus] = useState<{
    kind: "ok" | "err";
    text: string;
  } | null>(null);
  const [summaryStubCount, setSummaryStubCount] = useState(0);
  const [confirmCleanSummaries, setConfirmCleanSummaries] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [previewWorkouts, setPreviewWorkouts] = useState<PlannedWorkout[] | null>(null);
  const [syncReport, setSyncReport] = useState<SyncReport | null>(null);
  const [toast, setToast] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const toastTimerRef = useRef<number | null>(null);

  // Workouts state
  const [workouts, setWorkouts] = useState<WatchWorkoutItem[]>([]);
  const [workoutTab, setWorkoutTab] = useState<"upcoming" | "past" | "create" | "routines">("upcoming");
  const [selectedWorkout, setSelectedWorkout] = useState<WatchWorkoutItem | null>(null);
  const [routineApps, setRoutineApps] = useState<AppDashboardData[]>([]);
  const [selectedRoutineAppId, setSelectedRoutineAppId] = useState<string | null>(null);
  const [everfitOpen, setEverfitOpen] = useState(false);
  const [scheduledPlanItems, setScheduledPlanItems] = useState<ScheduledPlanItem[]>([]);

  // Activities state
  const [activities, setActivities] = useState<ActivitySummary[]>([]);
  const [activitySearch, setActivitySearch] = useState("");
  const [hoverTrackIndex, setHoverTrackIndex] = useState<number | null>(null);
  const [sliceRange, setSliceRange] = useState<[number, number] | null>(null);
  const [editingActivityName, setEditingActivityName] = useState(false);
  const [activityNameDraft, setActivityNameDraft] = useState("");
  const [loadingActivity, setLoadingActivity] = useState(false);
  const [importingBulk, setImportingBulk] = useState(false);
  const [bulkProgress, setBulkProgress] = useState<BulkImportProgress | null>(null);
  const [bulkError, setBulkError] = useState<string | null>(null);
  const [, setWeeklyTotals] = useState<WeeklyTotal[]>([]);
  const [selectedActivity, setSelectedActivity] = useState<ActivitySummary | null>(null);
  const [activityDetail, setActivityDetail] = useState<ParsedActivity | null>(null);
  const [gpsReport, setGpsReport] = useState<GpsAnomalyReport | null>(null);
  const [repairingGps, setRepairingGps] = useState(false);
  const [gear, setGear] = useState<GearItem[]>([]);
  const [zoneDaysBack] = useState<7 | 30 | 90>(30);
  const [aggregateZones, setAggregateZones] = useState<AggregateZoneDistribution | null>(null);
  const [detailZoneMode, setDetailZoneMode] = useState<"hr" | "pace">("hr");
  const [personalRecords, setPersonalRecords] = useState<PersonalRecordsSummary | null>(null);
  const pendingPrSliceRef = useRef<{ activityId: string; range: [number, number] } | null>(null);

  // Blaze Apps catalog state (built-in + private custom_apps.json)
  const [blazeApps, setBlazeApps] = useState<CatalogAppView[]>([]);
  const [selectedBlazeAppId, setSelectedBlazeAppId] = useState<string | null>(null);
  const [checkingBlazeApps, setCheckingBlazeApps] = useState(false);

  // Watch Insights state (Blaze Companion Protocol v1)
  const [watchApps, setWatchApps] = useState<WatchAppSummary[]>([]);
  const [selectedAppId, setSelectedAppId] = useState<string | null>(null);
  const [appDaysBack, setAppDaysBack] = useState<number>(30);
  const [appDashboard, setAppDashboard] = useState<AppDashboardData | null>(null);
  const [loadingAppDashboard, setLoadingAppDashboard] = useState(false);

  // Dev Tools state
  const [devInfo, setDevInfo] = useState<WatchDevInfo | null>(null);
  const [devApps, setDevApps] = useState<InstalledApp[]>([]);
  const [devMem, setDevMem] = useState<WatchMemoryReport | null>(null);
  const [devLogText, setDevLogText] = useState<string>("");
  const [devLogFilter, setDevLogFilter] = useState("");
  const [devLogActive, setDevLogActive] = useState(false);
  const logBoxRef = useRef<HTMLDivElement | null>(null);

  const effectiveTheme: "dark" | "light" =
    settings.theme_mode === "system" ? systemTheme : settings.theme_mode;

  const activeAccentMeta =
    ACCENTS.find((a) => a.id === settings.accent_color) ?? ACCENTS[0];
  const accentHex = effectiveTheme === "light" ? activeAccentMeta.light : activeAccentMeta.dark;

  useEffect(() => {
    document.documentElement.dataset.theme = effectiveTheme;
    document.documentElement.dataset.accent = settings.accent_color;
  }, [effectiveTheme, settings.accent_color]);

  const showToast = useCallback((kind: "ok" | "err", text: string) => {
    setToast({ kind, text });
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, 6000);
  }, []);

  // Auto-dismiss clean sync/pull/import banners after 9s (keep warning banners until dismissed)
  useEffect(() => {
    if (!syncReport || syncReport.warnings.length > 0 || syncReport.errors.length > 0) return;
    const t = window.setTimeout(() => setSyncReport(null), 9000);
    return () => window.clearTimeout(t);
  }, [syncReport]);

  useEffect(() => {
    if (!bulkReport || bulkReport.errors.length > 0) return;
    const t = window.setTimeout(() => setBulkReport(null), 9000);
    return () => window.clearTimeout(t);
  }, [bulkReport]);

  useEffect(() => {
    if (!smashrunPullReport || smashrunPullReport.warnings.length > 0) return;
    const t = window.setTimeout(() => setSmashrunPullReport(null), 9000);
    return () => window.clearTimeout(t);
  }, [smashrunPullReport]);

  useEffect(() => {
    if (!backfillReport || backfillReport.warnings.length > 0 || backfillReport.skipped_strava > 0)
      return;
    const t = window.setTimeout(() => setBackfillReport(null), 9000);
    return () => window.clearTimeout(t);
  }, [backfillReport]);

  const persistSettings = async (next: AppSettings, toastMsg?: string) => {
    setSettings(next);
    try {
      await invoke("save_settings", { settings: next });
      setSavedSettingsSnapshot(JSON.stringify(next));
      if (toastMsg) showToast("ok", toastMsg);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const refreshWatchApps = async () => {
    try {
      const list = await invoke<WatchAppSummary[]>("list_watch_apps");
      setWatchApps(list);
      if (list.length > 0 && !selectedAppId) {
        setSelectedAppId(list[0].app_id);
      }
    } catch {
      // Keep UI quiet on empty/initial state
    }
  };

  const refreshBlazeApps = async (checkGithub = false) => {
    setCheckingBlazeApps(true);
    try {
      const list = await invoke<CatalogAppView[]>("list_blaze_apps", {
        checkGithub,
      });
      setBlazeApps(list);
      if (list.length > 0 && !selectedBlazeAppId) {
        setSelectedBlazeAppId(list[0].entry.id);
      }
    } catch {
      // Keep UI quiet if unavailable
    } finally {
      setCheckingBlazeApps(false);
    }
  };

  const refreshArchive = async () => {
    try {
      const [acts, weekly, stubCount, gearList] = await Promise.all([
        invoke<ActivitySummary[]>("list_activities"),
        invoke<WeeklyTotal[]>("get_weekly_totals"),
        invoke<number>("count_summary_activities"),
        invoke<GearItem[]>("list_gear"),
      ]);
      setActivities(acts);
      setWeeklyTotals(weekly);
      setSummaryStubCount(stubCount);
      setGear(gearList);
      if (selectedActivity) {
        const refreshed = acts.find((a) => a.id === selectedActivity.id);
        setSelectedActivity(refreshed ?? acts[0] ?? null);
      } else if (acts.length > 0) {
        setSelectedActivity(acts[0]);
      }
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleSetActivityGear = async (activityId: string, gearId: string | null) => {
    try {
      await invoke("set_activity_gear", { activityId, gearId });
      setActivities((prev) =>
        prev.map((a) => (a.id === activityId ? { ...a, gear_id: gearId } : a))
      );
      setSelectedActivity((prev) =>
        prev && prev.id === activityId ? { ...prev, gear_id: gearId } : prev
      );
      const gearList = await invoke<GearItem[]>("list_gear");
      setGear(gearList);
      showToast("ok", gearId ? "Gear updated for activity." : "Gear cleared from activity.");
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const refreshSmashrunStatus = async () => {
    try {
      const st = await invoke<SmashrunStatus>("smashrun_get_status");
      setSmashrunStatus(st);
    } catch {
      // ignore on initial load
    }
  };

  const refreshWorkouts = async () => {
    refreshPendingSync();
    try {
      const list = await invoke<WatchWorkoutItem[]>("list_watch_workouts_cmd");
      setWorkouts(list);
      if (list.length > 0 && !selectedWorkout) setSelectedWorkout(list[0]);
    } catch {
      setWorkouts([]);
    }
  };

  const handleCheckUpdate = async (channelOverride?: "beta" | "stable", silent = false) => {
    const channel = channelOverride ?? settingsRef.current.update_channel ?? "beta";
    if (!silent) {
      setCheckingUpdate(true);
      setUpdateMessage(null);
    }
    try {
      const info = await invoke<AppUpdateInfo | null>("check_app_update", { channel });
      setAvailableUpdate(info);
      if (!silent) {
        setUpdateMessage(
          info
            ? { kind: "ok", text: `Update v${info.version} is available (${channel}).` }
            : { kind: "ok", text: `You're up to date on the ${channel} channel.` }
        );
      }
    } catch (e) {
      if (!silent) {
        setUpdateMessage({ kind: "err", text: String(e) });
      }
    } finally {
      if (!silent) setCheckingUpdate(false);
    }
  };

  const handleInstallUpdate = async () => {
    const channel = settingsRef.current.update_channel ?? "beta";
    setInstallingUpdate(true);
    setUpdateProgress({ stage: "downloading", downloaded: 0, total: null });
    setUpdateMessage(null);
    try {
      await invoke("install_app_update", { channel });
    } catch (e) {
      setUpdateMessage({ kind: "err", text: String(e) });
      showToast("err", `Update failed: ${String(e)}`);
      setInstallingUpdate(false);
      setUpdateProgress(null);
    }
  };

  const handleSync = async () => {
    if (syncingRef.current) return;
    syncingRef.current = true;
    setSyncing(true);
    setSyncProgress({ stage: "Starting", detail: "Preparing watch sync...", step: 0, total_steps: 6 });
    try {
      const rep = await invoke<SyncReport>("run_sync");
      setSyncReport(rep);
      await refreshWorkouts();
      await refreshArchive();
      await refreshWatchApps();
      refreshPendingSync();
      if (view === "wellness" && wellnessSubTab === "insights" && selectedAppId) {
        invoke<AppDashboardData>("get_app_dashboard", {
          appId: selectedAppId,
          daysBack: appDaysBack > 0 ? appDaysBack : null,
        })
          .then(setAppDashboard)
          .catch(() => {});
      }
      const appMsg =
        rep.apps_synced > 0 ? ` · ${rep.apps_synced} app(s) (${rep.app_records_ingested} rec)` : "";
      const routeMsg =
        rep.routes_pushed > 0 || rep.routes_removed > 0
          ? ` · Routes +${rep.routes_pushed}/-${rep.routes_removed}`
          : "";
      let wellnessMsg = "";
      const hcPlugin = plugins.find((p) => p.manifest.id === "health-connect" && p.enabled);
      const hcCfg = hcPlugin?.config ?? {};
      if (hcPlugin && status.bridge_connected) {
        try {
          const wRep = await invoke<WellnessImportReport>("sync_phone_bridge_wellness", {
            daysBack: 30,
          });
          wellnessMsg = ` · Health Connect +${wRep.days_imported}/${wRep.days_updated}`;
          if (
            hcCfg.push_provider === "intervals_icu" &&
            hcCfg.auto_push_on_import === true &&
            hasKey
          ) {
            const pRep = await invoke<WellnessPushReport>("push_wellness_to_provider", {
              daysBack: 30,
              force: false,
            });
            if (pRep.days_pushed > 0) {
              wellnessMsg += ` (pushed ${pRep.days_pushed})`;
            }
          }
        } catch {
          wellnessMsg = " · Health Connect sync failed";
        }
      } else if (
        hcPlugin &&
        hcCfg.auto_scan_on_sync === true &&
        typeof hcCfg.watched_folder === "string" &&
        hcCfg.watched_folder.trim().length > 0
      ) {
        try {
          const wRep = await invoke<WellnessImportReport | null>("scan_wellness_watched_folder");
          if (wRep) {
            wellnessMsg = ` · Wellness +${wRep.days_imported}/${wRep.days_updated}`;
            if (
              hcCfg.push_provider === "intervals_icu" &&
              hcCfg.auto_push_on_import === true &&
              hasKey
            ) {
              const pRep = await invoke<WellnessPushReport>("push_wellness_to_provider", {
                daysBack: 90,
                force: false,
              });
              if (pRep.days_pushed > 0) {
                wellnessMsg += ` (pushed ${pRep.days_pushed})`;
              }
            }
          }
        } catch {
          wellnessMsg = " · Wellness scan failed";
        }
      }
      const errMsg =
        rep.errors.length > 0
          ? ` · Errors (${rep.errors.length}): ${rep.errors[0]}`
          : "";
      showToast(
        rep.errors.length ? "err" : "ok",
        `Pulled ${rep.activities_pulled} · Uploaded ${rep.activities_uploaded} · Pushed ${rep.workouts_pushed} · Removed ${rep.workouts_removed}${appMsg}${routeMsg}${wellnessMsg}${errMsg}`
      );
    } catch (e) {
      showToast("err", String(e));
    } finally {
      syncingRef.current = false;
      setSyncing(false);
      setSyncProgress(null);
    }
  };

  useEffect(() => {
    invoke<WatchStatus>("get_watch_status").then(setStatus).catch(() => {});
    invoke<AppSettings>("get_settings")
      .then((s) => {
        const merged: AppSettings = {
          ...DEFAULT_SETTINGS,
          ...s,
          zones: {
            ...DEFAULT_TRAINING_ZONES,
            ...(s.zones ?? {}),
          },
        };
        setSettings(merged);
        setSavedSettingsSnapshot(JSON.stringify(merged));
      })
      .catch(() => {});
    invoke<boolean>("has_intervals_key").then(setHasKey).catch(() => {});
    invoke<boolean>("has_trainasone_url").then(setHasTrainAsOne).catch(() => {});
    invoke<boolean>("get_autostart_enabled").then(setAutostartEnabled).catch(() => {});
    invoke<string>("get_app_version").then(setAppVersion).catch(() => {});
    invoke<BridgeSavedConfig>("get_bridge_saved_config")
      .then((cfg) => {
        if (cfg.url) setBridgeUrl(cfg.url);
        setBridgeHasSavedToken(cfg.has_token);
        if (cfg.url && cfg.has_token) {
          void invoke<BridgeWatchInfo>("bridge_connect", {
            url: cfg.url,
            token: null,
          }).catch(() => {});
        }
      })
      .catch(() => {});
    refreshSmashrunStatus();
    refreshArchive();
    refreshWatchApps();
    refreshPendingSync();
    refreshWellnessDays();
    void invoke<ScheduledPlanItem[]>("list_scheduled_plan_items")
      .then((rows) => setScheduledPlanItems(rows))
      .catch(() => {});
    void invoke<PluginState[]>("list_plugins")
      .then((rows) => setPlugins(rows))
      .catch(() => {});

    const updateTimer = window.setTimeout(() => {
      void handleCheckUpdate(undefined, true);
    }, 3000);

    const unlistenStatus = listen<WatchStatus>("watch-status", (ev) => {
      const next = ev.payload;
      setStatus((prev) =>
        prev.usb_drive_mounted === next.usb_drive_mounted &&
        prev.usb_drive_path === next.usb_drive_path &&
        prev.usb_serial_available === next.usb_serial_available &&
        prev.serial_port === next.serial_port &&
        prev.firmware_version === next.firmware_version &&
        prev.developer_mode === next.developer_mode &&
        prev.bridge_connected === next.bridge_connected &&
        prev.bridge_url === next.bridge_url &&
        prev.bridge_name === next.bridge_name &&
        prev.bridge_protocol_version === next.bridge_protocol_version &&
        prev.bridge_battery_pct === next.bridge_battery_pct &&
        prev.bridge_firmware === next.bridge_firmware
          ? prev
          : next
      );
    });
    const unlistenConnected = listen<WatchStatus>("watch-connected", () => {
      if (settingsRef.current.auto_sync_on_connect && !syncingRef.current) {
        showToast("ok", "UNA Watch connected. Starting sync...");
        handleSync();
      }
    });
    const unlistenSyncProgress = listen<SyncProgress>("sync-progress", (ev) => {
      setSyncProgress(ev.payload);
    });
    const unlistenUpdateProgress = listen<AppUpdateProgress>("app-update-progress", (ev) => {
      setUpdateProgress(ev.payload);
    });
    const unlistenLog = listen<string>("watch-log", (ev) => {
      setDevLogText((prev) => (prev + ev.payload).slice(-40_000));
    });
    return () => {
      window.clearTimeout(updateTimer);
      unlistenStatus.then((f) => f());
      unlistenConnected.then((f) => f());
      unlistenSyncProgress.then((f) => f());
      unlistenUpdateProgress.then((f) => f());
      unlistenLog.then((f) => f());
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (watchApps.length === 0) {
      setRoutineApps([]);
      return;
    }
    let cancelled = false;
    Promise.all(
      watchApps.map((a) =>
        invoke<AppDashboardData>("get_app_dashboard", {
          appId: a.app_id,
          daysBack: 7,
        }).catch(() => null)
      )
    ).then((results) => {
      if (cancelled) return;
      const withBuilder = results.filter(
        (d): d is AppDashboardData => Boolean(d && d.manifest.routine_builder)
      );
      setRoutineApps(withBuilder);
      setSelectedRoutineAppId((prev) =>
        prev && withBuilder.some((d) => d.summary.app_id === prev)
          ? prev
          : withBuilder[0]?.summary.app_id ?? null
      );
    });
    return () => {
      cancelled = true;
    };
  }, [watchApps]);

  const watchConnected = status.usb_drive_mounted || status.bridge_connected;

  useEffect(() => {
    if (view === "watch" && watchSubTab === "blaze_apps") {
      void refreshBlazeApps(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, watchSubTab, watchConnected]);

  useEffect(() => {
    if (watchConnected) {
      refreshWorkouts();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [watchConnected]);

  useEffect(() => {
    setEditingActivityName(false);
    setActivityNameDraft("");
    if (!selectedActivity) {
      setActivityDetail(null);
      setGpsReport(null);
      setHoverTrackIndex(null);
      setSliceRange(null);
      pendingPrSliceRef.current = null;
      return;
    }
    setHoverTrackIndex(null);
    setSliceRange(null);
    setGpsReport(null);
    let cancelled = false;
    setLoadingActivity(true);
    if (selectedActivity.has_gps) {
      invoke<GpsAnomalyReport>("analyze_activity_gps", { id: selectedActivity.id })
        .then((rep) => {
          if (!cancelled) setGpsReport(rep);
        })
        .catch(() => {
          if (!cancelled) setGpsReport(null);
        });
    }
    invoke<ParsedActivity>("get_activity_detail", { id: selectedActivity.id })
      .then((d) => {
        if (!cancelled) {
          setActivityDetail(d);
          const p = pendingPrSliceRef.current;
          if (p && p.activityId === selectedActivity.id && d.trackpoints.length > 1) {
            const maxIdx = d.trackpoints.length - 1;
            const lo = Math.max(0, Math.min(maxIdx, Math.min(p.range[0], p.range[1])));
            const hi = Math.max(0, Math.min(maxIdx, Math.max(p.range[0], p.range[1])));
            if (hi > lo) {
              setSliceRange([lo, hi]);
            }
            pendingPrSliceRef.current = null;
          }
        }
      })
      .catch((e) => {
        if (!cancelled) showToast("err", String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingActivity(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedActivity?.id]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    listen<BulkImportProgress>("bulk-import-progress", (e) => {
      setBulkProgress(e.payload);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    if (view !== "wellness" || wellnessSubTab !== "insights" || !selectedAppId) {
      return;
    }
    let cancelled = false;
    setLoadingAppDashboard(true);
    invoke<AppDashboardData>("get_app_dashboard", {
      appId: selectedAppId,
      daysBack: appDaysBack > 0 ? appDaysBack : null,
    })
      .then((d) => {
        if (!cancelled) setAppDashboard(d);
      })
      .catch((e) => {
        if (!cancelled) showToast("err", String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingAppDashboard(false);
      });
    return () => {
      cancelled = true;
    };
  }, [view, wellnessSubTab, selectedAppId, appDaysBack]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCmdkOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    if (logBoxRef.current) {
      logBoxRef.current.scrollTop = logBoxRef.current.scrollHeight;
    }
  }, [devLogText]);

  const handleBridgeConnect = async () => {
    setBridgeBusy(true);
    try {
      const info = await invoke<BridgeWatchInfo>("bridge_connect", {
        url: bridgeUrl,
        token: bridgeToken.trim() ? bridgeToken.trim() : null,
      });
      setBridgeToken("");
      setBridgeHasSavedToken(true);
      showToast(
        "ok",
        `Connected via Phone Bridge${
          info.watch_name ? ` to ${info.watch_name}` : ""
        }${
          info.protocol_version !== null ? ` (FTS v${info.protocol_version})` : ""
        }`
      );
      await refreshWorkouts();
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setBridgeBusy(false);
    }
  };

  const handleBridgeDisconnect = async () => {
    setBridgeBusy(true);
    try {
      await invoke("bridge_disconnect");
      showToast("ok", "Disconnected Phone Bridge.");
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setBridgeBusy(false);
    }
  };

  const handleEject = async () => {
    setEjecting(true);
    try {
      const msg = await invoke<string>("eject_watch");
      showToast("ok", msg);
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setEjecting(false);
    }
  };

  const handlePullPastFromIntervals = async (daysBack: number) => {
    setPullingRemote(true);
    setBackfillReport(null);
    setSmashrunPullReport(null);
    setBulkReport(null);
    try {
      const rep = await invoke<PullRemoteReport>("pull_intervals_activities", { daysBack });
      setBackfillReport(rep);
      await refreshArchive();
      showToast(
        rep.warnings.length &&
          rep.imported_fit === 0 &&
          rep.imported_streams === 0 &&
          rep.imported_summary === 0 &&
          rep.upgraded === 0
          ? "err"
          : "ok",
        `Pulled ${rep.imported_fit} FIT, ${rep.imported_streams} streams, ${rep.imported_summary} summary · ${rep.upgraded} upgraded · ${rep.skipped_existing} existing` +
          (rep.skipped_strava > 0 ? ` · ${rep.skipped_strava} Strava-restricted` : "")
      );
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setPullingRemote(false);
    }
  };

  const handlePreviewIntervals = async () => {
    try {
      const list = await invoke<PlannedWorkout[]>("preview_intervals_workouts");
      setPreviewWorkouts(list);
      showToast("ok", `Found ${list.length} planned workout(s) on Intervals.icu.`);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handlePushLocalWorkout = async () => {
    const file = await open({
      multiple: false,
      filters: [{ name: "FIT Workout", extensions: ["fit", "FIT"] }],
    });
    if (typeof file !== "string") return;
    try {
      const dest = await invoke<string>("push_local_workout", {
        filePath: file,
        scheduledDate: null,
      });
      await refreshWorkouts();
      showToast("ok", `Pushed to ${dest}`);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleDeleteWorkout = async (w: WatchWorkoutItem) => {
    try {
      await invoke("delete_watch_workout", { watchPath: w.watch_path });
      if (selectedWorkout?.watch_path === w.watch_path) setSelectedWorkout(null);
      await refreshWorkouts();
      showToast("ok", `Removed ${w.name}`);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleImportActivity = async () => {
    const file = await open({
      multiple: false,
      filters: [
        {
          name: "Activity / Archive",
          extensions: ["fit", "FIT", "tcx", "TCX", "gpx", "GPX", "gz", "GZ", "zip", "ZIP"],
        },
      ],
    });
    if (typeof file !== "string") return;
    setImportingBulk(true);
    setBulkError(null);
    setBulkReport(null);
    setBackfillReport(null);
    setSmashrunPullReport(null);
    setBulkProgress({
      processed: 0,
      total: 0,
      imported: 0,
      upgraded: 0,
      skipped_duplicates: 0,
      errors: 0,
      current_file: "Scanning archive...",
    });
    try {
      const rep = await invoke<BulkImportReport>("import_activity_bulk", { path: file });
      setBulkReport(rep);
      await refreshArchive();
      showToast(
        rep.errors.length > 0 && rep.imported === 0 && rep.upgraded === 0 ? "err" : "ok",
        `Imported ${rep.imported} · Upgraded ${rep.upgraded} · ${rep.skipped_duplicates} duplicate(s)${
          rep.errors.length > 0 ? ` · ${rep.errors.length} error(s)` : ""
        }`
      );
    } catch (e) {
      const msg = String(e);
      setBulkError(msg);
      showToast("err", `Import failed: ${msg}`);
    } finally {
      setImportingBulk(false);
      setBulkProgress(null);
    }
  };

  const handleImportFolder = async () => {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir !== "string") return;
    setImportingBulk(true);
    setBulkError(null);
    setBulkReport(null);
    setBackfillReport(null);
    setSmashrunPullReport(null);
    setBulkProgress({
      processed: 0,
      total: 0,
      imported: 0,
      upgraded: 0,
      skipped_duplicates: 0,
      errors: 0,
      current_file: "Scanning folder...",
    });
    try {
      const rep = await invoke<BulkImportReport>("import_activity_bulk", { path: dir });
      setBulkReport(rep);
      await refreshArchive();
      showToast(
        rep.errors.length > 0 && rep.imported === 0 && rep.upgraded === 0 ? "err" : "ok",
        `Imported ${rep.imported} · Upgraded ${rep.upgraded} · ${rep.skipped_duplicates} duplicate(s)${
          rep.errors.length > 0 ? ` · ${rep.errors.length} error(s)` : ""
        }`
      );
    } catch (e) {
      const msg = String(e);
      setBulkError(msg);
      showToast("err", `Import failed: ${msg}`);
    } finally {
      setImportingBulk(false);
      setBulkProgress(null);
    }
  };

  const handlePullSmashrun = async (daysBack: number) => {
    setPullingRemote(true);
    setSmashrunPullReport(null);
    setBackfillReport(null);
    setBulkReport(null);
    try {
      const rep = await invoke<SmashrunPullReport>("pull_smashrun_activities", { daysBack });
      setSmashrunPullReport(rep);
      await refreshArchive();
      showToast(
        "ok",
        `Smashrun: ${rep.imported} imported · ${rep.upgraded} upgraded · ${rep.skipped_existing} existing`
      );
    } catch (e) {
      showToast("err", String(e));
    } finally {
      setPullingRemote(false);
    }
  };

  const handleUploadSmashrun = async () => {
    if (!selectedActivity) return;
    try {
      const msg = await invoke<string>("upload_activity_to_smashrun", {
        id: selectedActivity.id,
      });
      await refreshArchive();
      showToast("ok", msg);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleDeleteActivity = async (id: string) => {
    try {
      await invoke("delete_activity", { id });
      setConfirmDeleteId(null);
      if (selectedActivity?.id === id) {
        setSelectedActivity(null);
      }
      await refreshArchive();
      showToast("ok", "Activity deleted from archive.");
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleCleanSummaries = async () => {
    try {
      const deleted = await invoke<number>("delete_summary_activities");
      setConfirmCleanSummaries(false);
      await refreshArchive();
      showToast("ok", `Deleted ${deleted} summary-only activity stub(s).`);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleExportActivity = async (format: "fit" | "gpx" | "tcx") => {
    if (!selectedActivity) return;
    const dest = await save({
      defaultPath: `${selectedActivity.name.replace(/\s+/g, "_")}.${format}`,
      filters: [{ name: format.toUpperCase(), extensions: [format] }],
    });
    if (!dest) return;
    try {
      await invoke("export_activity_file", {
        id: selectedActivity.id,
        format,
        destPath: dest,
      });
      showToast("ok", `Exported ${format.toUpperCase()}`);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleUploadIntervals = async () => {
    if (!selectedActivity) return;
    try {
      const msg = await invoke<string>("upload_activity_to_intervals", {
        id: selectedActivity.id,
      });
      await refreshArchive();
      showToast("ok", msg);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const refreshDevTools = async () => {
    try {
      const info = await invoke<WatchDevInfo>("dev_info");
      setDevInfo(info);
      if (info.developer_on) {
        const apps = await invoke<InstalledApp[]>("dev_apps");
        setDevApps(apps);
        try {
          const mem = await invoke<WatchMemoryReport>("dev_mem");
          setDevMem(mem);
        } catch {
          setDevMem(null);
        }
      }
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const handleInstallUapp = async () => {
    const file = await open({
      multiple: false,
      filters: [{ name: "UNA App", extensions: ["uapp"] }],
    });
    if (typeof file !== "string") return;
    try {
      const res = await invoke<InstallResult>("dev_install_uapp", { filePath: file });
      showToast("ok", res.message);
    } catch (e) {
      showToast("err", String(e));
    }
  };

  const toggleDevLog = async () => {
    if (devLogActive) {
      await invoke("dev_log_stop");
      setDevLogActive(false);
    } else {
      await invoke("dev_log_start");
      setDevLogActive(true);
    }
  };

  const todayStr = localTodayIso();
  const filteredWorkouts = useMemo(() => {
    return workouts.filter((w) => {
      if (!w.scheduled_date) return workoutTab === "upcoming";
      return workoutTab === "upcoming"
        ? w.scheduled_date >= todayStr
        : w.scheduled_date < todayStr;
    });
  }, [workouts, workoutTab, todayStr]);

  const filteredActivities = useMemo(() => {
    const q = activitySearch.trim().toLowerCase();
    if (!q) return activities;
    return activities.filter(
      (a) =>
        a.name.toLowerCase().includes(q) ||
        a.sport.toLowerCase().includes(q) ||
        (a.started_at ?? "").toLowerCase().includes(q)
    );
  }, [activities, activitySearch]);

  const detailZones = useMemo(() => {
    if (!activityDetail || !selectedActivity) {
      return { hrSeconds: [0, 0, 0, 0, 0], paceSeconds: [0, 0, 0, 0, 0] };
    }
    return computeTrackpointZones(
      activityDetail.trackpoints,
      selectedActivity.sport,
      settings.zones
    );
  }, [activityDetail, selectedActivity, settings.zones]);

  const hasDetailPaceZones = useMemo(
    () =>
      Boolean(selectedActivity && isRunningSport(selectedActivity.sport)) &&
      detailZones.paceSeconds.some((v) => v > 0),
    [selectedActivity, detailZones]
  );

  useEffect(() => {
    if (!hasDetailPaceZones && detailZoneMode === "pace") {
      setDetailZoneMode("hr");
    }
  }, [hasDetailPaceZones, detailZoneMode]);

  useEffect(() => {
    if (activities.length === 0) {
      setAggregateZones(null);
      return;
    }
    invoke<AggregateZoneDistribution>("get_aggregate_zones", { daysBack: zoneDaysBack })
      .then(setAggregateZones)
      .catch(() => {});
  }, [zoneDaysBack, activities.length, settings.zones]);

  useEffect(() => {
    if (activities.length === 0) {
      setPersonalRecords(null);
      return;
    }
    invoke<PersonalRecordsSummary>("get_personal_records")
      .then(setPersonalRecords)
      .catch(() => {});
  }, [activities.length]);

  const handleOpenPrRecord = useCallback(
    (entry: PersonalRecordEntry) => {
      const target = activities.find((a) => a.id === entry.activity_id);
      if (!target) {
        showToast("err", "Activity not found in archive.");
        return;
      }
      const hasRange =
        entry.start_tp_idx !== null &&
        entry.end_tp_idx !== null &&
        entry.end_tp_idx > entry.start_tp_idx;
      if (hasRange) {
        const range: [number, number] = [entry.start_tp_idx!, entry.end_tp_idx!];
        if (selectedActivity?.id === target.id && activityDetail) {
          setSliceRange(range);
          pendingPrSliceRef.current = null;
        } else {
          pendingPrSliceRef.current = { activityId: target.id, range };
        }
      } else {
        pendingPrSliceRef.current = null;
      }
      setSelectedActivity(target);
      setView("activities");
      document.querySelector(".main")?.scrollTo({ top: 0, behavior: "smooth" });
    },
    [activities, selectedActivity?.id, activityDetail, showToast]
  );

  const activityExtras = useMemo(
    () => (activityDetail ? computeActivityExtras(activityDetail, settings.units) : null),
    [activityDetail, settings.units]
  );

  const filteredLog = useMemo(() => {
    if (!devLogFilter.trim()) return devLogText;
    const f = devLogFilter.toLowerCase();
    return devLogText
      .split("\n")
      .filter((line) => line.toLowerCase().includes(f))
      .join("\n");
  }, [devLogText, devLogFilter]);

  const commandItems = useMemo<CommandItem[]>(() => {
    const nav: CommandItem[] = [
      { id: "nav-dashboard", section: "Navigate", label: "Dashboard", onSelect: () => setView("dashboard") },
      { id: "nav-activities", section: "Navigate", label: "Activities", onSelect: () => setView("activities") },
      { id: "nav-calendar", section: "Navigate", label: "Calendar", onSelect: () => setView("calendar") },
      {
        id: "nav-wellness",
        section: "Navigate",
        label: "Wellness",
        hint: "Health & Metrics",
        onSelect: () => {
          setWellnessSubTab("health");
          setView("wellness");
        },
      },
      {
        id: "nav-insights",
        section: "Navigate",
        label: "Watch Insights",
        hint: "Wellness",
        onSelect: () => {
          setWellnessSubTab("insights");
          setView("wellness");
        },
      },
      {
        id: "nav-plan-workouts",
        section: "Navigate",
        label: "Workouts",
        hint: "Plan",
        onSelect: () => {
          setPlanSubTab("workouts");
          setView("plan");
        },
      },
      {
        id: "nav-plan-routes",
        section: "Navigate",
        label: "Routes",
        hint: "Plan",
        onSelect: () => {
          setPlanSubTab("routes");
          setView("plan");
        },
      },
      {
        id: "nav-plan-routines",
        section: "Navigate",
        label: "Routines",
        hint: "Plan",
        onSelect: () => {
          setPlanSubTab("routines");
          setView("plan");
        },
      },
      {
        id: "nav-weather",
        section: "Navigate",
        label: "Run Weather",
        hint: "Forecast & Outfit",
        onSelect: () => {
          setPlanSubTab("weather");
          setView("plan");
        },
      },
      { id: "nav-gear", section: "Navigate", label: "Gear", onSelect: () => setView("gear") },
      {
        id: "nav-watch-face",
        section: "Navigate",
        label: "Watch Face",
        hint: "Blaze Sundial",
        onSelect: () => {
          setWatchSubTab("blaze_sundial");
          setView("watch");
        },
      },
      {
        id: "nav-watch-run",
        section: "Navigate",
        label: "Run Screens",
        hint: "Blaze Run",
        onSelect: () => {
          setWatchSubTab("blaze_run");
          setView("watch");
        },
      },
      {
        id: "nav-watch-catalog",
        section: "Navigate",
        label: "App Catalog",
        hint: "Watch",
        onSelect: () => {
          setWatchSubTab("blaze_apps");
          setView("watch");
        },
      },
      {
        id: "nav-settings-general",
        section: "Navigate",
        label: "Settings",
        hint: "General",
        onSelect: () => {
          setSettingsTab("general");
          setView("settings");
        },
      },
      {
        id: "nav-settings-conn",
        section: "Navigate",
        label: "Connections",
        hint: "Settings",
        onSelect: () => {
          setSettingsTab("connections");
          setView("settings");
        },
      },
      {
        id: "nav-settings-athlete",
        section: "Navigate",
        label: "Athlete & Zones",
        hint: "Settings",
        onSelect: () => {
          setSettingsTab("athlete");
          setView("settings");
        },
      },
      {
        id: "nav-settings-features",
        section: "Navigate",
        label: "Features & Dev",
        hint: "Settings",
        onSelect: () => {
          setSettingsTab("features");
          setView("settings");
        },
      },
      {
        id: "nav-settings-about",
        section: "Navigate",
        label: "About & Updates",
        hint: "Settings",
        onSelect: () => {
          setSettingsTab("about");
          setView("settings");
        },
      },
    ];
    if (devMode) {
      nav.push({
        id: "nav-watch-dev",
        section: "Navigate",
        label: "Dev Tools",
        hint: "Watch",
        onSelect: () => {
          setWatchSubTab("devtools");
          setView("watch");
          if (status.usb_serial_available) refreshDevTools();
        },
      });
    }

    const acts: CommandItem[] = [
      {
        id: "act-sync",
        section: "Actions",
        label: "Sync Watch Now",
        hint: watchConnected ? "Ready" : "Offline",
        disabled: !watchConnected || syncing,
        onSelect: () => void handleSync(),
      },
      {
        id: "act-hc",
        section: "Actions",
        label: "Sync Health Connect from Phone",
        hint: status.bridge_connected ? "Phone Bridge" : "Offline",
        disabled: !status.bridge_connected,
        onSelect: async () => {
          try {
            const rep = await invoke<WellnessImportReport>("sync_phone_bridge_wellness", {
              daysBack: 30,
            });
            showToast(
              "ok",
              `Health Connect: ${rep.days_imported} new, ${rep.days_updated} updated.`
            );
            refreshWellnessDays();
          } catch (e) {
            showToast("err", String(e));
          }
        },
      },
      {
        id: "act-theme",
        section: "Actions",
        label: `Switch to ${effectiveTheme === "dark" ? "Light" : "Dark"} Theme`,
        onSelect: () =>
          void persistSettings({
            ...settings,
            theme_mode: effectiveTheme === "dark" ? "light" : "dark",
          }),
      },
    ];

    const recentActs: CommandItem[] = activities.slice(0, 20).map((a) => ({
      id: `act-open-${a.id}`,
      section: "Activities",
      label: a.name,
      hint: `${formatDate(a.started_at)} · ${formatDistance(a.distance_m, settings.units)}`,
      onSelect: () => {
        setSelectedActivity(a);
        setView("activities");
      },
    }));

    return [...acts, ...nav, ...recentActs];
  }, [
    activities,
    devMode,
    effectiveTheme,
    settings.units,
    status.bridge_connected,
    status.usb_serial_available,
    syncing,
    watchConnected,
  ]);

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <BlazeLogo size={28} />
          <div style={{ flex: 1, minWidth: 0 }}>
            <h1>Blaze</h1>
            <span>Watch Companion</span>
          </div>
          {availableUpdate ? (
            <button
              type="button"
              className="pill accent"
              style={{ border: "none", cursor: "pointer", flexShrink: 0 }}
              title={`Update to v${availableUpdate.version}`}
              onClick={() => {
                setSettingsTab("about");
                setView("settings");
              }}
            >
              v{availableUpdate.version}
            </button>
          ) : (
            <button
              type="button"
              className="cmdk-trigger"
              title="Command palette (Cmd+K)"
              onClick={() => setCmdkOpen(true)}
            >
              ⌘K
            </button>
          )}
        </div>

        <nav className="nav" aria-label="Primary navigation">
          <button
            className={`nav-btn ${view === "dashboard" ? "active" : ""}`}
            onClick={() => setView("dashboard")}
          >
            <LayoutDashboard size={16} /> Dashboard
          </button>
          <button
            className={`nav-btn ${view === "activities" ? "active" : ""}`}
            onClick={() => setView("activities")}
          >
            <Activity size={16} /> Activities
          </button>
          <button
            className={`nav-btn ${view === "calendar" ? "active" : ""}`}
            onClick={() => setView("calendar")}
          >
            <Calendar size={16} /> Calendar
          </button>
          {(plugins.some((p) => p.manifest.id === "health-connect" && p.enabled) ||
            watchApps.length > 0) && (
            <button
              className={`nav-btn ${view === "wellness" ? "active" : ""}`}
              onClick={() => setView("wellness")}
            >
              <HeartPulse size={16} /> Wellness
            </button>
          )}
          <button
            className={`nav-btn ${view === "plan" ? "active" : ""}`}
            onClick={() => setView("plan")}
          >
            <CalendarDays size={16} /> Plan
          </button>
          <button
            className={`nav-btn ${view === "gear" ? "active" : ""}`}
            onClick={() => setView("gear")}
          >
            <Footprints size={16} /> Gear
          </button>
          <button
            className={`nav-btn ${view === "watch" ? "active" : ""}`}
            onClick={() => setView("watch")}
          >
            <Watch size={16} /> Watch
          </button>
        </nav>

        <div
          style={{
            marginTop: "auto",
            display: "flex",
            flexDirection: "column",
            gap: 8,
            paddingTop: 10,
            borderTop: "1px solid var(--border)",
          }}
        >
          <WatchDock
            status={status}
            watchConnected={watchConnected}
            devMode={devMode}
            syncing={syncing}
            syncProgress={syncProgress}
            pendingSync={pendingSync}
            ejecting={ejecting}
            bridgeBusy={bridgeBusy}
            bridgeUrl={bridgeUrl}
            bridgeToken={bridgeToken}
            bridgeHasSavedToken={bridgeHasSavedToken}
            onChangeBridgeUrl={setBridgeUrl}
            onChangeBridgeToken={setBridgeToken}
            onBridgeConnect={handleBridgeConnect}
            onBridgeDisconnect={handleBridgeDisconnect}
            onEject={handleEject}
            onSync={handleSync}
            onNavigatePending={(item) => {
              if (item.kind === "run_profiles") {
                setView("watch");
                setWatchSubTab("blaze_run");
              } else if (item.kind === "watch_face") {
                setView("watch");
                setWatchSubTab("blaze_sundial");
              } else {
                setView("plan");
                if (item.kind === "route") {
                  setPlanSubTab("routes");
                } else if (item.kind === "routine") {
                  if (item.app_id) setSelectedRoutineAppId(item.app_id);
                  setPlanSubTab("routines");
                } else {
                  setPlanSubTab("workouts");
                }
              }
            }}
            onRemovePending={async (id) => {
              try {
                await invoke("remove_queued_watch_workout", { id });
                refreshPendingSync();
              } catch (e) {
                showToast("err", String(e));
              }
            }}
          />
          <button
            className={`nav-btn ${view === "settings" ? "active" : ""}`}
            style={{ width: "100%" }}
            onClick={() => setView("settings")}
          >
            <Settings size={16} /> Settings
          </button>
        </div>
      </aside>

      <main className="main">
        {view === "dashboard" && (
          <DashboardView
            activities={activities}
            watchWorkouts={workouts}
            watchApps={watchApps}
            scheduledPlanItems={scheduledPlanItems}
            wellnessDays={wellnessDays}
            gear={gear}
            aggregateZones={aggregateZones}
            personalRecords={personalRecords}
            settings={settings}
            effectiveTheme={effectiveTheme}
            accentHex={accentHex}
            weatherPlugin={plugins.find((p) => p.manifest.id === "weather-wear") ?? null}
            onOpenWeather={() => {
              setPlanSubTab("weather");
              setView("plan");
            }}
            onOpenActivity={(act) => {
              setSelectedActivity(act);
              setView("activities");
            }}
            onOpenPrRecord={handleOpenPrRecord}
            onNavigate={(nextView) => {
              if (nextView === "workouts") {
                setPlanSubTab("workouts");
                setView("plan");
              } else if (nextView === "routes") {
                setPlanSubTab("routes");
                setView("plan");
              } else {
                setView(nextView);
              }
            }}
            onOpenWatchApp={(appId) => {
              setSelectedAppId(appId);
              setWellnessSubTab("insights");
              setView("wellness");
            }}
          />
        )}

        {view === "calendar" && (
          <TrainingCalendar
            activities={activities}
            watchWorkouts={workouts}
            watchApps={watchApps}
            scheduledPlanItems={scheduledPlanItems}
            settings={settings}
            hasProviderConfigured={hasKey || hasTrainAsOne}
            effectiveTheme={effectiveTheme}
            accentHex={accentHex}
            onOpenActivity={(act) => {
              setSelectedActivity(act);
              setView("activities");
            }}
            onToast={showToast}
          />
        )}

        {view === "wellness" && (() => {
          const hcPlugin = plugins.find((p) => p.manifest.id === "health-connect");
          const showHc = !!hcPlugin?.enabled;
          const activeSubTab =
            wellnessSubTab === "health" && !showHc ? "insights" : wellnessSubTab;
          return (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="segmented-tabs" role="tablist" aria-label="Wellness sections">
                {showHc && (
                  <button
                    type="button"
                    role="tab"
                    aria-selected={activeSubTab === "health"}
                    className={`segmented-tab ${activeSubTab === "health" ? "active" : ""}`}
                    onClick={() => setWellnessSubTab("health")}
                  >
                    Health &amp; Metrics
                  </button>
                )}
                <button
                  type="button"
                  role="tab"
                  aria-selected={activeSubTab === "insights"}
                  className={`segmented-tab ${activeSubTab === "insights" ? "active" : ""}`}
                  onClick={() => setWellnessSubTab("insights")}
                >
                  Watch Insights
                </button>
              </div>

              {activeSubTab === "health" && hcPlugin ? (
                <WellnessView
                  units={settings.units}
                  accentHex={accentHex}
                  hasIntervalsKey={hasKey}
                  bridgeConnected={status.bridge_connected}
                  plugin={hcPlugin}
                  onPluginUpdated={() => {
                    invoke<PluginState[]>("list_plugins")
                      .then(setPlugins)
                      .catch(() => {});
                  }}
                  onToast={showToast}
                />
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                  <div className="page-header">
                    <div>
                      <h2>Watch Insights</h2>
                      <p>Dashboards synced from companion watch apps like Mend.</p>
                    </div>
                  </div>
                  {watchApps.length > 1 && (
                    <div className="tabs">
                      {watchApps.map((app) => (
                        <button
                          key={app.app_id}
                          type="button"
                          className={`tab ${selectedAppId === app.app_id ? "active" : ""}`}
                          onClick={() => setSelectedAppId(app.app_id)}
                        >
                          {app.name}
                        </button>
                      ))}
                    </div>
                  )}
                  {!selectedAppId || watchApps.length === 0 ? (
                    <div className="card empty-state" style={{ padding: 36 }}>
                      <LayoutGrid size={32} className="muted" />
                      <strong>No watch companion apps synced yet</strong>
                      <p className="muted" style={{ maxWidth: 460 }}>
                        Any UNA Watch app that writes a <code>blaze_manifest.json</code> appears here
                        automatically after you sync.
                      </p>
                      <button
                        className="btn primary"
                        disabled={!watchConnected || syncing}
                        onClick={handleSync}
                      >
                        <RefreshCw size={14} className={syncing ? "spin" : ""} />
                        {watchConnected ? "Sync Watch Now" : "Connect Watch to Sync"}
                      </button>
                    </div>
                  ) : loadingAppDashboard || !appDashboard ? (
                    <div className="card muted">Loading app dashboard...</div>
                  ) : (
                    <AppDashboard
                      data={appDashboard}
                      daysBack={appDaysBack}
                      onChangeDaysBack={setAppDaysBack}
                      theme={effectiveTheme}
                      accentHex={accentHex}
                      watchConnected={watchConnected}
                      onToast={showToast}
                    />
                  )}
                </div>
              )}
            </div>
          );
        })()}

        {view === "plan" && (() => {
          const activeRoutineApp =
            routineApps.find((ra) => ra.summary.app_id === selectedRoutineAppId) ??
            routineApps[0] ??
            null;
          const showEverfitHere =
            everfitEnabled &&
            planSubTab === "routines" &&
            !!activeRoutineApp?.manifest.routine_builder?.allow_repeat_blocks &&
            !!activeRoutineApp?.manifest.routine_builder?.step_fields.includes("reps");
          const planTitle =
            planSubTab === "routes"
              ? "Routes"
              : planSubTab === "create"
              ? "New Running Workout"
              : planSubTab === "routines"
              ? activeRoutineApp?.summary.name ?? "App Routines"
              : "Scheduled Workouts";
          const planSubtitle =
            planSubTab === "routes"
              ? "Import courses, cache OSM road corridors, and sync to Blaze Run."
              : planSubTab === "create"
              ? "Build structured intervals and push directly to your watch."
              : planSubTab === "routines"
              ? activeRoutineApp?.manifest.routine_builder?.step_fields.includes("hr_zone")
                ? "Build structured cycling interval workouts synced to your watch."
                : activeRoutineApp?.manifest.routine_builder?.allow_repeat_blocks
                ? "Build strength routines and supersets synced to your watch."
                : "Build timed mobility routines synced to your watch."
              : "Upcoming and completed structured workouts on your watch.";
          return (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="row between" style={{ gap: 12, flexWrap: "wrap" }}>
              <div className="segmented-tabs" role="tablist" aria-label="Plan sections">
                <button
                  type="button"
                  role="tab"
                  aria-selected={planSubTab === "workouts" || planSubTab === "create"}
                  className={`segmented-tab ${
                    planSubTab === "workouts" || planSubTab === "create" ? "active" : ""
                  }`}
                  onClick={() => setPlanSubTab("workouts")}
                >
                  Workouts
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={planSubTab === "routes"}
                  className={`segmented-tab ${planSubTab === "routes" ? "active" : ""}`}
                  onClick={() => setPlanSubTab("routes")}
                >
                  Routes
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={planSubTab === "routines"}
                  className={`segmented-tab ${planSubTab === "routines" ? "active" : ""}`}
                  onClick={() => setPlanSubTab("routines")}
                >
                  Routines
                </button>
                {plugins.some((p) => p.manifest.id === "weather-wear" && p.enabled) && (
                  <button
                    type="button"
                    role="tab"
                    aria-selected={planSubTab === "weather"}
                    className={`segmented-tab ${planSubTab === "weather" ? "active" : ""}`}
                    onClick={() => setPlanSubTab("weather")}
                  >
                    Weather
                  </button>
                )}
              </div>
            </div>

            {planSubTab === "routines" && routineApps.length > 1 && (
              <div className="tabs">
                {routineApps.map((ra) => (
                  <button
                    key={ra.summary.app_id}
                    type="button"
                    className={`tab ${
                      (selectedRoutineAppId ?? routineApps[0]?.summary.app_id) === ra.summary.app_id
                        ? "active"
                        : ""
                    }`}
                    onClick={() => setSelectedRoutineAppId(ra.summary.app_id)}
                  >
                    {ra.summary.name}
                  </button>
                ))}
              </div>
            )}

            {planSubTab !== "routes" && planSubTab !== "weather" && (
            <div className="page-header">
              <div>
                <h2>{planTitle}</h2>
                <p>{planSubtitle}</p>
              </div>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                {planSubTab === "workouts" && (
                  <button
                    className="btn sm"
                    disabled={!watchConnected}
                    title={
                      watchConnected
                        ? "Import a .FIT workout file directly to your watch"
                        : "Connect your watch to import a .FIT workout"
                    }
                    onClick={() => void handlePushLocalWorkout()}
                  >
                    <Upload size={13} /> Import .FIT
                  </button>
                )}
                {planSubTab === "workouts" && (
                  <button
                    className="btn sm"
                    disabled={!watchConnected}
                    onClick={refreshWorkouts}
                  >
                    <RefreshCw size={13} /> Refresh
                  </button>
                )}
                {planSubTab === "create" ? (
                  <button
                    className="btn sm"
                    onClick={() => setPlanSubTab("workouts")}
                  >
                    Back to Workouts
                  </button>
                ) : (
                  <ActionMenu label="+ New Workout" size="sm" align="right" width={220}>
                    {(close) => (
                      <>
                        <button
                          type="button"
                          className="action-menu-item"
                          onClick={() => {
                            close();
                            setPlanSubTab("create");
                          }}
                        >
                          <span>Running Workout</span>
                        </button>
                        {routineApps.map((ra) => (
                          <button
                            key={ra.summary.app_id}
                            type="button"
                            className="action-menu-item"
                            onClick={() => {
                              close();
                              setSelectedRoutineAppId(ra.summary.app_id);
                              setPlanSubTab("routines");
                              setNewRoutineNonce((n) => n + 1);
                            }}
                          >
                            <span>{ra.summary.name} Routine</span>
                          </button>
                        ))}
                        {showEverfitHere && (
                          <>
                            <div className="action-menu-divider" />
                            <button
                              type="button"
                              className="action-menu-item"
                              onClick={() => {
                                close();
                                setEverfitOpen(true);
                              }}
                            >
                              <span className="action-menu-item-main">Import Everfit PDF</span>
                              <span className="action-menu-sub">.pdf</span>
                            </button>
                          </>
                        )}
                      </>
                    )}
                  </ActionMenu>
                )}
              </div>
            </div>
            )}

            {everfitOpen && everfitEnabled && (
              <EverfitImportModal
                watchConnected={watchConnected}
                routineApps={routineApps}
                onClose={() => setEverfitOpen(false)}
                onPushed={() => {
                  void refreshWorkouts();
                  setPlanSubTab("workouts");
                  setWorkoutTab("upcoming");
                }}
                onSaved={() => {
                  setRoutineReloadNonce((n) => n + 1);
                }}
                onToast={showToast}
              />
            )}

            {planSubTab === "weather" && (() => {
              const wwPlugin = plugins.find((p) => p.manifest.id === "weather-wear");
              if (!wwPlugin) return null;
              return (
                <WeatherWearView
                  units={settings.units}
                  plugin={wwPlugin}
                  onPluginUpdated={() => {
                    void invoke<PluginState[]>("list_plugins")
                      .then(setPlugins)
                      .catch(() => {});
                  }}
                  onToast={showToast}
                />
              );
            })()}

            {planSubTab === "routes" && (
              <RoutesView
                units={settings.units}
                theme={effectiveTheme}
                accentHex={accentHex}
                watchConnected={watchConnected}
                onScheduleRoute={async (route: StoredRouteSummary, dateIso: string) => {
                  try {
                    await invoke("add_scheduled_plan_item", {
                      item: {
                        id: "",
                        scheduled_date: dateIso,
                        kind: "route",
                        ref_id: route.id,
                        app_id: null,
                        title: route.name,
                        subtitle: `${formatDistance(route.distance_m, settings.units)} · Route`,
                        created_at: "",
                      },
                    });
                    const rows = await invoke<ScheduledPlanItem[]>("list_scheduled_plan_items");
                    setScheduledPlanItems(rows);
                    showToast("ok", `Scheduled "${route.name}" for ${dateIso}.`);
                  } catch (e) {
                    showToast("err", String(e));
                  }
                }}
                onPendingChanged={refreshPendingSync}
                onToast={showToast}
              />
            )}

            {planSubTab === "create" && (
              <WorkoutBuilder
                units={settings.units}
                watchConnected={watchConnected}
                onPushed={() => {
                  void refreshWorkouts();
                  setPlanSubTab("workouts");
                  setWorkoutTab("upcoming");
                }}
                onToast={showToast}
              />
            )}

            {planSubTab === "routines" &&
              (routineApps.length === 0 ? (
                <div className="card empty-state" style={{ padding: 32 }}>
                  <LayoutGrid size={28} className="muted" />
                  <strong>No routine-capable watch apps synced yet</strong>
                  <p className="muted" style={{ maxWidth: 460 }}>
                    Any watch app that declares a <code>routine_builder</code> block in{" "}
                    <code>blaze_manifest.json</code> (such as Stretching) appears here automatically
                    after you sync your watch.
                  </p>
                </div>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                  {(() => {
                    if (!activeRoutineApp || !activeRoutineApp.manifest.routine_builder) return null;
                    const otherRoutineApps = routineApps.map((ra) => ({
                      appId: ra.summary.app_id,
                      name: ra.summary.name,
                      allowRepeatBlocks: !!ra.manifest.routine_builder?.allow_repeat_blocks,
                    }));
                    return (
                      <RoutineBuilder
                        appId={activeRoutineApp.summary.app_id}
                        appName={activeRoutineApp.summary.name}
                        spec={activeRoutineApp.manifest.routine_builder as RoutineBuilderSpec}
                        watchConnected={watchConnected}
                        newRoutineNonce={newRoutineNonce}
                        reloadNonce={routineReloadNonce}
                        otherRoutineApps={otherRoutineApps}
                        onMovedToApp={(targetId) => setSelectedRoutineAppId(targetId)}
                        onPendingChanged={refreshPendingSync}
                        onScheduleRoutine={async (routine: SavedAppRoutine, dateIso: string) => {
                          try {
                            await invoke("add_scheduled_plan_item", {
                              item: {
                                id: "",
                                scheduled_date: dateIso,
                                kind: "routine",
                                ref_id: routine.id,
                                app_id: activeRoutineApp.summary.app_id,
                                title: routine.name,
                                subtitle: activeRoutineApp.summary.name,
                                created_at: "",
                              },
                            });
                            const rows = await invoke<ScheduledPlanItem[]>(
                              "list_scheduled_plan_items"
                            );
                            setScheduledPlanItems(rows);
                            showToast("ok", `Scheduled "${routine.name}" for ${dateIso}.`);
                          } catch (e) {
                            showToast("err", String(e));
                          }
                        }}
                        onToast={showToast}
                      />
                    );
                  })()}
                </div>
              ))}

            {planSubTab === "workouts" && (
              <>
                <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                  <div className="tabs">
                    <button
                      className={`tab ${workoutTab === "upcoming" ? "active" : ""}`}
                      onClick={() => setWorkoutTab("upcoming")}
                    >
                      Upcoming &amp; Library
                    </button>
                    <button
                      className={`tab ${workoutTab === "past" ? "active" : ""}`}
                      onClick={() => setWorkoutTab("past")}
                    >
                      Past Scheduled
                    </button>
                  </div>
                  {hasKey && (
                    <button className="btn sm" onClick={handlePreviewIntervals}>
                      <CalendarDays size={13} /> Preview Intervals.icu
                    </button>
                  )}
                </div>

            {syncReport && (
              <div className="banner banner-dismissible ok tabular">
                <div>
                  Last sync: <strong>{syncReport.workouts_pushed}</strong> pushed,{" "}
                  <strong>{syncReport.workouts_unchanged}</strong> unchanged,{" "}
                  <strong>{syncReport.workouts_removed}</strong> removed · watch activities:{" "}
                  <strong>{syncReport.activities_found_on_watch}</strong> found,{" "}
                  <strong>{syncReport.activities_pulled}</strong> new,{" "}
                  <strong>{syncReport.activities_already_archived}</strong> already archived
                  {syncReport.apps_synced > 0 && (
                    <>
                      {" "}
                      · apps: <strong>{syncReport.apps_synced}</strong> synced (
                      <strong>{syncReport.app_records_ingested}</strong> records)
                    </>
                  )}
                  .
                  {syncReport.warnings.length > 0 && (
                    <div className="muted" style={{ marginTop: 4 }}>
                      Notes: {syncReport.warnings.join(" · ")}
                    </div>
                  )}
                  {syncReport.errors.length > 0 && (
                    <div style={{ marginTop: 4, color: "var(--err-text)" }}>
                      Errors: {syncReport.errors.join(" · ")}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  className="toast-close"
                  onClick={() => setSyncReport(null)}
                  aria-label="Dismiss sync summary"
                >
                  ×
                </button>
              </div>
            )}

            {previewWorkouts && (
              <div className="card">
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                  <strong>Intervals.icu Calendar Preview ({previewWorkouts.length})</strong>
                  <button className="btn sm" onClick={() => setPreviewWorkouts(null)}>
                    Close
                  </button>
                </div>
                {previewWorkouts.length === 0 ? (
                  <p className="muted" style={{ margin: 0 }}>
                    No planned workouts found in your current sync window on Intervals.icu.
                  </p>
                ) : (
                  <div className="list">
                    {previewWorkouts.map((pw) => (
                      <div key={pw.external_event_id} className="step-row">
                        <div className="step-bar active" />
                        <div>
                          <strong>{pw.name}</strong>
                          <div className="muted">{pw.sport}</div>
                        </div>
                        <span className="tabular">{pw.date ?? "unscheduled"}</span>
                        <span className="pill tabular">{pw.program.steps.length} steps</span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {(() => {
              const todayIso = localTodayIso();
              const visiblePlanItems = scheduledPlanItems.filter((sp) =>
                workoutTab === "past"
                  ? sp.scheduled_date < todayIso
                  : sp.scheduled_date >= todayIso
              );
              if (visiblePlanItems.length === 0) return null;
              return (
                <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div className="row between">
                    <strong style={{ fontSize: 13 }}>
                      Scheduled App Routines &amp; Routes ({visiblePlanItems.length})
                    </strong>
                  </div>
                  <div className="list" style={{ gap: 6 }}>
                    {visiblePlanItems.map((sp) => (
                      <div key={sp.id} className="row between" style={{ gap: 8, flexWrap: "wrap" }}>
                        <div className="row" style={{ gap: 8 }}>
                          <span className="pill accent tabular">{sp.scheduled_date}</span>
                          <strong style={{ fontSize: 13 }}>{sp.title}</strong>
                          <span className="pill">
                            {sp.subtitle || (sp.kind === "route" ? "Route" : "Routine")}
                          </span>
                        </div>
                        <div className="row" style={{ gap: 6 }}>
                          <button
                            type="button"
                            className="btn sm"
                            onClick={() => {
                              if (sp.kind === "route") {
                                setPlanSubTab("routes");
                              } else {
                                if (sp.app_id) setSelectedRoutineAppId(sp.app_id);
                                setPlanSubTab("routines");
                              }
                            }}
                          >
                            Open
                          </button>
                          <button
                            type="button"
                            className="btn sm"
                            onClick={async () => {
                              try {
                                await invoke("delete_scheduled_plan_item", { id: sp.id });
                                setScheduledPlanItems((prev) =>
                                  prev.filter((item) => item.id !== sp.id)
                                );
                              } catch (e) {
                                showToast("err", String(e));
                              }
                            }}
                          >
                            <Trash2 size={12} /> Remove
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              );
            })()}

            <div className="split-grid">
              <div className="list split-list-scroll">
                {!watchConnected && (
                  <div className="card empty-state">
                    <Usb size={24} className="muted" />
                    <strong>Watch not connected</strong>
                    <p className="muted">
                      Plug in over USB or connect via Phone Bridge in the sidebar to inspect and edit workouts.
                    </p>
                  </div>
                )}
                {watchConnected && filteredWorkouts.length === 0 && (
                  <div className="card empty-state">
                    <CalendarDays size={24} className="muted" />
                    <strong>No workouts here yet</strong>
                    <p className="muted">Sync with Intervals.icu or import a workout file.</p>
                  </div>
                )}
                {filteredWorkouts.map((w) => (
                  <button
                    key={w.watch_path}
                    className={`list-item ${selectedWorkout?.watch_path === w.watch_path ? "selected" : ""}`}
                    onClick={() => setSelectedWorkout(w)}
                  >
                    <div className="row" style={{ justifyContent: "space-between", width: "100%" }}>
                      <strong>{w.name}</strong>
                      <span className="pill accent tabular">
                        {w.scheduled_date ?? "library"}
                      </span>
                    </div>
                    <span className="muted tabular">
                      {w.sport} · {w.step_instances} steps
                      {w.total_time_ms > 0 ? ` · ${formatDurationMs(w.total_time_ms)}` : ""}
                      {w.total_dist_cm > 0
                        ? ` · ${formatDistance(w.total_dist_cm / 100, settings.units)}`
                        : ""}
                    </span>
                  </button>
                ))}
              </div>

              <div className="card">
                {!selectedWorkout ? (
                  <p className="muted">Select a workout to inspect its steps and targets.</p>
                ) : (
                  <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                    <div className="row" style={{ justifyContent: "space-between" }}>
                      <div>
                        <h3 style={{ margin: 0 }}>{selectedWorkout.name}</h3>
                        <span className="muted">{selectedWorkout.watch_path}</span>
                      </div>
                      <button
                        className="btn sm"
                        onClick={() => handleDeleteWorkout(selectedWorkout)}
                      >
                        <Trash2 size={13} /> Remove
                      </button>
                    </div>
                    {selectedWorkout.program.description && (
                      <p className="muted" style={{ margin: 0 }}>
                        {selectedWorkout.program.description}
                      </p>
                    )}
                    <div className="list">
                      {selectedWorkout.program.steps.map((s) => (
                        <div key={s.index} className="step-row">
                          <div className={`step-bar ${s.intensity}`} />
                          <div>
                            <strong>
                              {s.index + 1}. {s.name}
                            </strong>
                            {s.notes && <div className="muted">{s.notes}</div>}
                          </div>
                          <span className="tabular">{formatStepEnd(s.end, settings.units)}</span>
                          <span className="pill tabular">
                            {formatStepTarget(s.target, settings.units)}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            </div>
            </>
            )}
          </div>
          );
        })()}

        {view === "activities" && (
          <>
            <div className="page-header">
              <div>
                <h2>Activities</h2>
                <p>Permanent local archive of completed watch runs, splits, maps, and exports.</p>
              </div>
              <div className="row">
                <ActionMenu
                  label={pullingRemote ? "Pulling..." : "Pull from Cloud"}
                  icon={<Download size={14} />}
                  disabled={pullingRemote}
                  width={260}
                >
                  {(close) => {
                    const sourceReady =
                      pullSource === "intervals" ? hasKey : smashrunStatus.connected;
                    return (
                      <div className="action-menu-form">
                        <div className="field">
                          <label>Provider</label>
                          <select
                            className="inline-input"
                            aria-label="History source"
                            value={pullSource}
                            onChange={(e) =>
                              setPullSource(e.target.value as "intervals" | "smashrun")
                            }
                          >
                            <option value="intervals">Intervals.icu</option>
                            <option value="smashrun">Smashrun</option>
                          </select>
                        </div>
                        <div className="field">
                          <label>Timeframe</label>
                          <select
                            className="inline-input"
                            aria-label="History date range"
                            value={backfillDays}
                            onChange={(e) => setBackfillDays(Number(e.target.value))}
                          >
                            <option value={30}>Past 30 days</option>
                            <option value={90}>Past 90 days</option>
                            <option value={365}>Past 1 year</option>
                            <option value={3650}>All history</option>
                          </select>
                        </div>
                        {!sourceReady && (
                          <div className="muted" style={{ fontSize: 12 }}>
                            Connect {pullSource === "intervals" ? "Intervals.icu" : "Smashrun"} in
                            Settings first.
                          </div>
                        )}
                        <button
                          type="button"
                          className="btn primary"
                          style={{ width: "100%", justifyContent: "center" }}
                          disabled={pullingRemote || !sourceReady}
                          onClick={() => {
                            close();
                            if (pullSource === "intervals") {
                              handlePullPastFromIntervals(backfillDays);
                            } else {
                              handlePullSmashrun(backfillDays);
                            }
                          }}
                        >
                          <Download size={14} /> Pull History
                        </button>
                      </div>
                    );
                  }}
                </ActionMenu>

                <ActionMenu
                  label={importingBulk ? "Importing..." : "Import"}
                  icon={
                    importingBulk ? (
                      <RefreshCw size={14} className="spin" />
                    ) : (
                      <Upload size={14} />
                    )
                  }
                  disabled={importingBulk}
                  width={250}
                >
                  {(close) => (
                    <>
                      <div className="action-menu-section">From Computer</div>
                      <button
                        type="button"
                        className="action-menu-item"
                        onClick={() => {
                          close();
                          handleImportActivity();
                        }}
                      >
                        <span className="action-menu-item-main">Import File or .zip</span>
                        <span className="action-menu-sub">FIT / GPX / TCX</span>
                      </button>
                      <button
                        type="button"
                        className="action-menu-item"
                        onClick={() => {
                          close();
                          handleImportFolder();
                        }}
                      >
                        <span className="action-menu-item-main">Import Folder</span>
                        <span className="action-menu-sub">Recursive scan</span>
                      </button>
                      {summaryStubCount > 0 && (
                        <>
                          <div className="action-menu-divider" />
                          <div className="action-menu-section">Archive Cleanup</div>
                          <button
                            type="button"
                            className="action-menu-item"
                            style={{ color: "var(--err-text)" }}
                            onClick={() => {
                              close();
                              setConfirmCleanSummaries(true);
                            }}
                          >
                            <span className="action-menu-item-main">
                              <Trash2 size={13} /> Clean Summary Stubs
                            </span>
                            <span className="action-menu-sub">{summaryStubCount}</span>
                          </button>
                        </>
                      )}
                    </>
                  )}
                </ActionMenu>

                {confirmCleanSummaries && summaryStubCount > 0 && (
                  <>
                    <button
                      className="btn"
                      style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                      onClick={handleCleanSummaries}
                    >
                      Delete {summaryStubCount} Stubs
                    </button>
                    <button className="btn" onClick={() => setConfirmCleanSummaries(false)}>
                      Cancel
                    </button>
                  </>
                )}
              </div>
            </div>

            {importingBulk && bulkProgress && (
              <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <div className="row" style={{ justifyContent: "space-between", gap: 10 }}>
                  <div className="row" style={{ gap: 8 }}>
                    <RefreshCw size={14} className="spin" />
                    <strong>Importing activities...</strong>
                    <span className="muted tabular">
                      {bulkProgress.total > 0
                        ? `${bulkProgress.processed} / ${bulkProgress.total}`
                        : "Scanning archive..."}
                    </span>
                  </div>
                  <span className="muted tabular" style={{ fontSize: 12 }}>
                    {bulkProgress.imported} new · {bulkProgress.upgraded} upgraded ·{" "}
                    {bulkProgress.skipped_duplicates} dupes
                    {bulkProgress.errors > 0 ? ` · ${bulkProgress.errors} errors` : ""}
                  </span>
                </div>
                <div
                  style={{
                    height: 6,
                    width: "100%",
                    borderRadius: 999,
                    background: "var(--border)",
                    overflow: "hidden",
                  }}
                >
                  <div
                    style={{
                      height: "100%",
                      width:
                        bulkProgress.total > 0
                          ? `${Math.min(100, Math.round((bulkProgress.processed / bulkProgress.total) * 100))}%`
                          : "15%",
                      background: "var(--accent)",
                      transition: "width 120ms ease",
                    }}
                  />
                </div>
                {bulkProgress.current_file && (
                  <span className="muted" style={{ fontSize: 12 }}>
                    {bulkProgress.current_file}
                  </span>
                )}
              </div>
            )}

            {bulkError && (
              <div
                className="banner banner-dismissible tabular"
                style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
              >
                <div>
                  <strong>Import failed:</strong> {bulkError}
                </div>
                <button
                  type="button"
                  className="toast-close"
                  onClick={() => setBulkError(null)}
                  aria-label="Dismiss import error"
                >
                  ×
                </button>
              </div>
            )}

            {bulkReport && (
              <div
                className={`banner banner-dismissible ${bulkReport.errors.length > 0 ? "" : "ok"} tabular`}
                style={
                  bulkReport.errors.length > 0 &&
                  bulkReport.imported === 0 &&
                  bulkReport.upgraded === 0
                    ? { borderColor: "var(--err)", color: "var(--err-text)" }
                    : bulkReport.errors.length > 0
                    ? { borderColor: "var(--warn)" }
                    : undefined
                }
              >
                <div>
                  {bulkReport.errors.length > 0 &&
                  bulkReport.imported === 0 &&
                  bulkReport.upgraded === 0
                    ? "Bulk import failed: "
                    : "Bulk import complete: "}
                  <strong>{bulkReport.imported}</strong> imported,{" "}
                  <strong>{bulkReport.upgraded}</strong> upgraded,{" "}
                  <strong>{bulkReport.skipped_duplicates}</strong> duplicates,{" "}
                  <strong>{bulkReport.skipped_unsupported}</strong> skipped
                  {bulkReport.errors.length > 0 && (
                    <>
                      , <strong>{bulkReport.errors.length}</strong> error(s)
                    </>
                  )}
                  .
                  {bulkReport.errors.length > 0 && (
                    <div className="muted" style={{ marginTop: 4 }}>
                      {bulkReport.errors.slice(0, 3).join(" · ")}
                      {bulkReport.errors.length > 3
                        ? ` (+${bulkReport.errors.length - 3} more)`
                        : ""}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  className="toast-close"
                  onClick={() => setBulkReport(null)}
                  aria-label="Dismiss import summary"
                >
                  ×
                </button>
              </div>
            )}

            {smashrunPullReport && (
              <div className="banner banner-dismissible ok tabular">
                <div>
                  Smashrun pull complete: <strong>{smashrunPullReport.imported}</strong> imported,{" "}
                  <strong>{smashrunPullReport.upgraded}</strong> upgraded,{" "}
                  <strong>{smashrunPullReport.skipped_existing}</strong> already archived (from{" "}
                  <strong>{smashrunPullReport.fetched}</strong>).
                  {smashrunPullReport.warnings.length > 0 && (
                    <div className="muted" style={{ marginTop: 4 }}>
                      {smashrunPullReport.warnings.slice(0, 3).join(" · ")}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  className="toast-close"
                  onClick={() => setSmashrunPullReport(null)}
                  aria-label="Dismiss Smashrun pull summary"
                >
                  ×
                </button>
              </div>
            )}

            {backfillReport && (
              <div
                className={`banner banner-dismissible ${backfillReport.skipped_strava > 0 ? "" : "ok"} tabular`}
              >
                <div>
                  Backfill complete: <strong>{backfillReport.imported_fit}</strong> FIT,{" "}
                  <strong>{backfillReport.imported_streams}</strong> streams,{" "}
                  <strong>{backfillReport.imported_summary}</strong> summary,{" "}
                  <strong>{backfillReport.upgraded}</strong> upgraded,{" "}
                  <strong>{backfillReport.skipped_existing}</strong> already archived
                  {backfillReport.skipped_strava > 0 && (
                    <>
                      , <strong>{backfillReport.skipped_strava}</strong> Strava-restricted
                    </>
                  )}
                  .
                  {backfillReport.warnings.length > 0 && (
                    <div className="muted" style={{ marginTop: 4 }}>
                      {backfillReport.warnings.join(" · ")}
                    </div>
                  )}
                </div>
                <button
                  type="button"
                  className="toast-close"
                  onClick={() => setBackfillReport(null)}
                  aria-label="Dismiss backfill summary"
                >
                  ×
                </button>
              </div>
            )}

            {(() => {
              const todayIso = localTodayIso();
              const visiblePlanItems = scheduledPlanItems.filter((sp) =>
                workoutTab === "past"
                  ? sp.scheduled_date < todayIso
                  : sp.scheduled_date >= todayIso
              );
              if (visiblePlanItems.length === 0) return null;
              return (
                <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div className="row between">
                    <strong style={{ fontSize: 13 }}>
                      Scheduled App Routines &amp; Routes ({visiblePlanItems.length})
                    </strong>
                  </div>
                  <div className="list" style={{ gap: 6 }}>
                    {visiblePlanItems.map((sp) => (
                      <div key={sp.id} className="row between" style={{ gap: 8, flexWrap: "wrap" }}>
                        <div className="row" style={{ gap: 8 }}>
                          <span className="pill accent tabular">{sp.scheduled_date}</span>
                          <strong style={{ fontSize: 13 }}>{sp.title}</strong>
                          <span className="pill">
                            {sp.subtitle || (sp.kind === "route" ? "Route" : "Routine")}
                          </span>
                        </div>
                        <div className="row" style={{ gap: 6 }}>
                          <button
                            type="button"
                            className="btn sm"
                            onClick={() => {
                              if (sp.kind === "route") {
                                setPlanSubTab("routes");
                              } else {
                                if (sp.app_id) setSelectedRoutineAppId(sp.app_id);
                                setPlanSubTab("routines");
                              }
                            }}
                          >
                            Open
                          </button>
                          <button
                            type="button"
                            className="btn sm"
                            onClick={async () => {
                              try {
                                await invoke("delete_scheduled_plan_item", { id: sp.id });
                                setScheduledPlanItems((prev) =>
                                  prev.filter((item) => item.id !== sp.id)
                                );
                              } catch (e) {
                                showToast("err", String(e));
                              }
                            }}
                          >
                            <Trash2 size={12} /> Remove
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                </div>
              );
            })()}

            <div className="split-grid">
              <div className="list split-list-scroll">
                {activities.length > 0 && (
                  <div className="search-box">
                    <Search size={14} className="muted" />
                    <input
                      aria-label="Filter activities"
                      placeholder="Search name, sport, or date..."
                      value={activitySearch}
                      onChange={(e) => setActivitySearch(e.target.value)}
                    />
                  </div>
                )}
                {activities.length === 0 && (
                  <div className="card empty-state">
                    <Activity size={24} className="muted" />
                    <strong>No activities archived yet</strong>
                    <p className="muted">
                      Sync your watch, pull history from Intervals.icu, or import a FIT/TCX file.
                    </p>
                    <button className="btn sm" onClick={handleImportActivity}>
                      <Upload size={13} /> Import FIT / TCX
                    </button>
                  </div>
                )}
                {activities.length > 0 && filteredActivities.length === 0 && (
                  <div className="card muted">No activities match &ldquo;{activitySearch}&rdquo;.</div>
                )}
                {filteredActivities.map((a) => {
                  const badges = personalRecords?.activity_badges[a.id] ?? [];
                  const hasPr = badges.length > 0;
                  return (
                  <button
                    key={a.id}
                    className={`list-item ${selectedActivity?.id === a.id ? "selected" : ""}`}
                    onClick={() => setSelectedActivity(a)}
                  >
                    <div className="row" style={{ justifyContent: "space-between", width: "100%" }}>
                      <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                        {a.name}
                      </strong>
                      {hasPr && (
                        <Trophy
                          size={13}
                          className="pr-icon-gold"
                          aria-label={badges.map((b) => b.label).join(", ")}
                        />
                      )}
                    </div>
                    <span className="muted tabular">
                      {formatDate(a.started_at)} · {formatDistance(a.distance_m, settings.units)} ·{" "}
                      {formatDurationMs(a.duration_ms)}
                    </span>
                    <span className="muted tabular">
                      {formatPace(a.avg_speed_mps, settings.units)}
                      {a.avg_hr ? ` · ${a.avg_hr} bpm` : ""}
                    </span>
                  </button>
                  );
                })}
              </div>

              <div className="card split-detail-sticky">
                {!selectedActivity || !activityDetail ? (
                  loadingActivity ? (
                    <p className="muted">Loading activity...</p>
                  ) : (
                    <p className="muted">Select an activity to view its map, charts, and splits.</p>
                  )
                ) : (
                  <div
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: 14,
                      opacity: loadingActivity ? 0.65 : 1,
                      transition: "opacity 120ms ease",
                    }}
                  >
                    <div className="row" style={{ justifyContent: "space-between" }}>
                      <div>
                        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                          {editingActivityName ? (
                            <form
                              className="row"
                              style={{ gap: 6 }}
                              onSubmit={async (e) => {
                                e.preventDefault();
                                const trimmed = activityNameDraft.trim();
                                if (!trimmed) return;
                                try {
                                  const saved = await invoke<string>("rename_activity", {
                                    activityId: selectedActivity.id,
                                    name: trimmed,
                                  });
                                  setSelectedActivity((cur) =>
                                    cur && cur.id === selectedActivity.id
                                      ? { ...cur, name: saved }
                                      : cur
                                  );
                                  setActivities((prev) =>
                                    prev.map((a) =>
                                      a.id === selectedActivity.id ? { ...a, name: saved } : a
                                    )
                                  );
                                  setEditingActivityName(false);
                                  void invoke<PersonalRecordsSummary>("get_personal_records")
                                    .then((pr) => setPersonalRecords(pr))
                                    .catch(() => {});
                                  showToast("ok", `Renamed to "${saved}".`);
                                } catch (err) {
                                  showToast("err", String(err));
                                }
                              }}
                            >
                              <input
                                type="text"
                                className="rb-input"
                                style={{ fontSize: 15, fontWeight: 600, minWidth: 200 }}
                                autoFocus
                                maxLength={120}
                                value={activityNameDraft}
                                onChange={(e) => setActivityNameDraft(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Escape") {
                                    setEditingActivityName(false);
                                  }
                                }}
                              />
                              <button type="submit" className="btn primary sm">
                                Save
                              </button>
                              <button
                                type="button"
                                className="btn sm"
                                onClick={() => setEditingActivityName(false)}
                              >
                                Cancel
                              </button>
                            </form>
                          ) : (
                            <>
                              <h3 style={{ margin: 0 }}>{selectedActivity.name}</h3>
                              <button
                                type="button"
                                className="rb-icon-btn"
                                title="Rename activity"
                                aria-label="Rename activity"
                                onClick={() => {
                                  setActivityNameDraft(selectedActivity.name);
                                  setEditingActivityName(true);
                                }}
                              >
                                <Pencil size={13} />
                              </button>
                            </>
                          )}
                          {loadingActivity && <span className="pill">Loading...</span>}
                        </div>
                        <span className="muted">
                          {formatDate(selectedActivity.started_at)} · {selectedActivity.sport}
                          {selectedActivity.uploaded_intervals ? " · Intervals" : ""}
                          {selectedActivity.uploaded_smashrun ? " · Smashrun" : ""}
                        </span>
                        {(personalRecords?.activity_badges[selectedActivity.id] ?? []).length > 0 && (
                          <div className="row" style={{ gap: 6, flexWrap: "wrap", marginTop: 6 }}>
                            {(personalRecords?.activity_badges[selectedActivity.id] ?? []).map(
                              (b) => {
                                const canHighlight =
                                  b.start_tp_idx !== null &&
                                  b.end_tp_idx !== null &&
                                  b.end_tp_idx > b.start_tp_idx;
                                return (
                                  <button
                                    key={`${b.scope}-${b.kind}`}
                                    type="button"
                                    className={`pr-badge ${
                                      b.scope === "all_time" ? "all-time" : "year"
                                    }${canHighlight ? " clickable" : ""}`}
                                    disabled={!canHighlight}
                                    title={
                                      canHighlight
                                        ? `Highlight ${b.label} effort on map & chart`
                                        : b.label
                                    }
                                    onClick={() => {
                                      if (canHighlight) {
                                        setSliceRange([b.start_tp_idx!, b.end_tp_idx!]);
                                      }
                                    }}
                                  >
                                    {b.scope === "all_time" ? (
                                      <Trophy size={11} />
                                    ) : (
                                      <Award size={11} />
                                    )}
                                    {b.scope === "all_time" ? "PR" : personalRecords?.year}{" "}
                                    {b.label}
                                  </button>
                                );
                              }
                            )}
                          </div>
                        )}
                      </div>
                      <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                        {selectedActivity.raw_format !== "remote" && (
                          <ActionMenu
                            label="Export"
                            icon={<Download size={13} />}
                            size="sm"
                            width={200}
                          >
                            {(close) => (
                              <>
                                <div className="action-menu-section">Save Copy</div>
                                {selectedActivity.raw_format === "fit" && (
                                  <button
                                    type="button"
                                    className="action-menu-item"
                                    onClick={() => {
                                      close();
                                      handleExportActivity("fit");
                                    }}
                                  >
                                    <span className="action-menu-item-main">Original FIT</span>
                                    <span className="action-menu-sub">.fit</span>
                                  </button>
                                )}
                                <button
                                  type="button"
                                  className="action-menu-item"
                                  onClick={() => {
                                    close();
                                    handleExportActivity("gpx");
                                  }}
                                >
                                  <span className="action-menu-item-main">GPX Track</span>
                                  <span className="action-menu-sub">.gpx</span>
                                </button>
                                <button
                                  type="button"
                                  className="action-menu-item"
                                  onClick={() => {
                                    close();
                                    handleExportActivity("tcx");
                                  }}
                                >
                                  <span className="action-menu-item-main">TCX Activity</span>
                                  <span className="action-menu-sub">.tcx</span>
                                </button>
                              </>
                            )}
                          </ActionMenu>
                        )}
                        {confirmDeleteId === selectedActivity.id ? (
                          <>
                            <button
                              className="btn sm"
                              style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                              onClick={() => handleDeleteActivity(selectedActivity.id)}
                            >
                              Confirm Delete
                            </button>
                            <button className="btn sm" onClick={() => setConfirmDeleteId(null)}>
                              Cancel
                            </button>
                          </>
                        ) : (
                          <ActionMenu
                            label="More"
                            icon={<MoreHorizontal size={14} />}
                            size="sm"
                            width={225}
                          >
                            {(close) => {
                              const isFit = selectedActivity.raw_format === "fit";
                              const canSmashrun =
                                smashrunStatus.connected &&
                                isFit &&
                                isRunningSport(selectedActivity.sport);
                              return (
                                <>
                                  {selectedActivity.raw_format !== "remote" && (
                                    <>
                                      <div className="action-menu-section">Upload</div>
                                      <button
                                        type="button"
                                        className="action-menu-item"
                                        disabled={!hasKey || !isFit}
                                        onClick={() => {
                                          close();
                                          handleUploadIntervals();
                                        }}
                                      >
                                        <span className="action-menu-item-main">Intervals.icu</span>
                                        <span className="action-menu-sub">
                                          {!hasKey ? "Off" : selectedActivity.uploaded_intervals ? "Sent" : "Send"}
                                        </span>
                                      </button>
                                      <button
                                        type="button"
                                        className="action-menu-item"
                                        disabled={!canSmashrun}
                                        onClick={() => {
                                          close();
                                          handleUploadSmashrun();
                                        }}
                                      >
                                        <span className="action-menu-item-main">Smashrun</span>
                                        <span className="action-menu-sub">
                                          {!smashrunStatus.connected ? "Off" : selectedActivity.uploaded_smashrun ? "Sent" : "Send"}
                                        </span>
                                      </button>
                                    </>
                                  )}
                                  {(selectedActivity.uploaded_smashrun || selectedActivity.uploaded_intervals) && (
                                    <div className="action-menu-section">View Online</div>
                                  )}
                                  {selectedActivity.uploaded_smashrun && (
                                    <button
                                      type="button"
                                      className="action-menu-item"
                                      onClick={() => {
                                        close();
                                        invoke("open_activity_external", {
                                          activityId: selectedActivity.id,
                                          provider: "smashrun",
                                        }).catch((e) => showToast("err", String(e)));
                                      }}
                                    >
                                      <span className="action-menu-item-main">Open on Smashrun</span>
                                      <ExternalLink size={12} />
                                    </button>
                                  )}
                                  {selectedActivity.uploaded_intervals && (
                                    <button
                                      type="button"
                                      className="action-menu-item"
                                      onClick={() => {
                                        close();
                                        invoke("open_activity_external", {
                                          activityId: selectedActivity.id,
                                          provider: "intervals_icu",
                                        }).catch((e) => showToast("err", String(e)));
                                      }}
                                    >
                                      <span className="action-menu-item-main">Open on Intervals.icu</span>
                                      <ExternalLink size={12} />
                                    </button>
                                  )}
                                  <div className="action-menu-section">Actions</div>
                                  {isRunningSport(selectedActivity.sport) && (
                                    <button
                                      type="button"
                                      className="action-menu-item"
                                      onClick={async () => {
                                        close();
                                        const nextExcluded = !selectedActivity.exclude_from_pr;
                                        try {
                                          await invoke("set_activity_exclude_pr", {
                                            id: selectedActivity.id,
                                            excluded: nextExcluded,
                                          });
                                          setActivities((prev) =>
                                            prev.map((a) =>
                                              a.id === selectedActivity.id
                                                ? { ...a, exclude_from_pr: nextExcluded }
                                                : a
                                            )
                                          );
                                          setSelectedActivity((prev) =>
                                            prev && prev.id === selectedActivity.id
                                              ? { ...prev, exclude_from_pr: nextExcluded }
                                              : prev
                                          );
                                          const updatedPr = await invoke<PersonalRecordsSummary>(
                                            "get_personal_records"
                                          );
                                          setPersonalRecords(updatedPr);
                                          showToast(
                                            "ok",
                                            nextExcluded
                                              ? "Excluded from Personal Records."
                                              : "Included in Personal Records."
                                          );
                                        } catch (e) {
                                          showToast("err", String(e));
                                        }
                                      }}
                                    >
                                      <span className="action-menu-item-main">
                                        {selectedActivity.exclude_from_pr
                                          ? "Include in PRs"
                                          : "Exclude from PRs"}
                                      </span>
                                    </button>
                                  )}
                                  {selectedActivity.has_gps && (
                                    <button
                                      type="button"
                                      className="action-menu-item"
                                      disabled={repairingGps}
                                      onClick={async () => {
                                        close();
                                        setRepairingGps(true);
                                        try {
                                          const res = await invoke<GpsRepairResponse>(
                                            "repair_activity_gps",
                                            { id: selectedActivity.id }
                                          );
                                          setActivities((prev) =>
                                            prev.map((a) =>
                                              a.id === selectedActivity.id ? res.summary : a
                                            )
                                          );
                                          setSelectedActivity(res.summary);
                                          setActivityDetail(res.detail);
                                          const [rep, pr] = await Promise.all([
                                            invoke<GpsAnomalyReport>("analyze_activity_gps", {
                                              id: selectedActivity.id,
                                            }),
                                            invoke<PersonalRecordsSummary>("get_personal_records"),
                                          ]);
                                          setGpsReport(rep);
                                          setPersonalRecords(pr);
                                          showToast(
                                            "ok",
                                            `Fixed GPS: removed ${res.repair.points_removed} point(s), distance ${formatDistance(res.repair.old_distance_m, settings.units)} → ${formatDistance(res.repair.new_distance_m, settings.units)}.`
                                          );
                                        } catch (e) {
                                          showToast("err", String(e));
                                        } finally {
                                          setRepairingGps(false);
                                        }
                                      }}
                                    >
                                      <span className="action-menu-item-main">Fix GPS Track</span>
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    className="action-menu-item"
                                    style={{ color: "var(--err-text)" }}
                                    onClick={() => {
                                      close();
                                      setConfirmDeleteId(selectedActivity.id);
                                    }}
                                  >
                                    <span className="action-menu-item-main">Delete Activity</span>
                                    <Trash2 size={12} />
                                  </button>
                                </>
                              );
                            }}
                          </ActionMenu>
                        )}
                      </div>
                    </div>

                    <div className="activity-gear-row">
                      <label htmlFor="activity-gear-select" className="muted">
                        Gear
                      </label>
                      <select
                        id="activity-gear-select"
                        className="inline-input sm"
                        value={selectedActivity.gear_id ?? ""}
                        onChange={(e) =>
                          handleSetActivityGear(
                            selectedActivity.id,
                            e.target.value ? e.target.value : null
                          )
                        }
                      >
                        <option value="">None</option>
                        {gear
                          .filter((g) => !g.retired || g.id === selectedActivity.gear_id)
                          .map((g) => (
                            <option key={g.id} value={g.id}>
                              {gearDisplayName(g)}
                              {g.retired ? " (Retired)" : ""}
                            </option>
                          ))}
                      </select>
                    </div>

                    {gpsReport?.has_issues && (
                      <div
                        className="row between"
                        style={{
                          gap: 10,
                          flexWrap: "wrap",
                          padding: "8px 12px",
                          borderRadius: 8,
                          border: "1px solid rgba(245, 158, 11, 0.45)",
                          background: "rgba(245, 158, 11, 0.1)",
                          fontSize: 12.5,
                        }}
                      >
                        <span>
                          <strong>GPS issue:</strong> {gpsReport.summary}
                        </span>
                        <button
                          type="button"
                          className="btn sm primary"
                          disabled={repairingGps}
                          onClick={async () => {
                            setRepairingGps(true);
                            try {
                              const res = await invoke<GpsRepairResponse>("repair_activity_gps", {
                                id: selectedActivity.id,
                              });
                              setActivities((prev) =>
                                prev.map((a) =>
                                  a.id === selectedActivity.id ? res.summary : a
                                )
                              );
                              setSelectedActivity(res.summary);
                              setActivityDetail(res.detail);
                              const [rep, pr] = await Promise.all([
                                invoke<GpsAnomalyReport>("analyze_activity_gps", {
                                  id: selectedActivity.id,
                                }),
                                invoke<PersonalRecordsSummary>("get_personal_records"),
                              ]);
                              setGpsReport(rep);
                              setPersonalRecords(pr);
                              showToast(
                                "ok",
                                `Fixed GPS: removed ${res.repair.points_removed} point(s), distance ${formatDistance(res.repair.old_distance_m, settings.units)} → ${formatDistance(res.repair.new_distance_m, settings.units)}.`
                              );
                            } catch (e) {
                              showToast("err", String(e));
                            } finally {
                              setRepairingGps(false);
                            }
                          }}
                        >
                          {repairingGps ? "Fixing..." : "Fix GPS"}
                        </button>
                      </div>
                    )}

                    <div className="activity-hero-stats tabular">
                      <div className="activity-hero-stat">
                        <label>Distance</label>
                        <strong>{formatDistance(activityDetail.distance_m, settings.units)}</strong>
                      </div>
                      <div className="activity-hero-stat">
                        <label>Duration</label>
                        <strong>{formatDurationMs(activityDetail.duration_ms)}</strong>
                      </div>
                      <div className="activity-hero-stat">
                        <label>Avg Pace</label>
                        <strong>{formatPace(activityDetail.avg_speed_mps, settings.units)}</strong>
                      </div>
                      <div className="activity-hero-stat">
                        <label>Avg / Max HR</label>
                        <strong>
                          {activityDetail.avg_hr ?? "--"} / {activityDetail.max_hr ?? "--"}
                        </strong>
                      </div>
                    </div>

                    {activityExtras &&
                      (activityExtras.ascentM !== null ||
                        activityExtras.gapSpeedMps !== null ||
                        activityExtras.avgCadence !== null ||
                        activityExtras.calories !== null ||
                        activityExtras.decouplingPct !== null ||
                        activityExtras.splitDeltaSecPerUnit !== null ||
                        activityExtras.pausedMs > 0) && (
                        <div className="activity-extras-row tabular">
                          {activityExtras.gapSpeedMps !== null && (
                            <div
                              className="activity-extra-chip"
                              title="Grade-Adjusted Pace (Minetti energy-cost curve)"
                            >
                              <span>GAP</span>
                              <strong>{formatPace(activityExtras.gapSpeedMps, settings.units)}</strong>
                            </div>
                          )}
                          {(activityExtras.ascentM !== null || activityExtras.descentM !== null) && (
                            <div className="activity-extra-chip">
                              <span>Elev</span>
                              <strong>
                                +{formatElevationShort(activityExtras.ascentM, settings.units)} / -
                                {formatElevationShort(activityExtras.descentM, settings.units)}
                              </strong>
                            </div>
                          )}
                          {activityExtras.avgCadence !== null && (
                            <div className="activity-extra-chip">
                              <span>Cadence</span>
                              <strong>
                                {activityExtras.avgCadence} {activityExtras.cadenceUnit}
                              </strong>
                            </div>
                          )}
                          {(() => {
                            const latestWt = wellnessDays.find(
                              (d) => d.weight_kg != null && d.weight_kg > 20
                            );
                            const { weightKg } = resolveEffectiveWeightKg(
                              settings.athlete,
                              latestWt?.weight_kg ?? null
                            );
                            const est = estimateActivityCalories({
                              recorded: activityExtras.calories,
                              sport: activityDetail.sport,
                              durationMs: activityDetail.duration_ms,
                              distanceM: activityDetail.distance_m,
                              avgHr: activityDetail.avg_hr,
                              weightKg,
                              birthYear: settings.athlete?.birth_year ?? null,
                              sex: settings.athlete?.sex,
                            });
                            if (!est) return null;
                            return (
                              <div className="activity-extra-chip" title={est.label}>
                                <span>Calories</span>
                                <strong>
                                  {est.estimated ? "~" : ""}
                                  {est.kcal} kcal
                                </strong>
                              </div>
                            );
                          })()}
                          {activityExtras.decouplingPct !== null && (
                            <div className="activity-extra-chip" title="Aerobic HR/pace drift between 1st and 2nd half">
                              <span>Aerobic Drift</span>
                              <strong>{activityExtras.decouplingPct}%</strong>
                            </div>
                          )}
                          {activityExtras.splitDeltaSecPerUnit !== null && (
                            <div className="activity-extra-chip" title="2nd half pace vs 1st half pace">
                              <span>Split</span>
                              <strong>
                                {formatSplitDelta(activityExtras.splitDeltaSecPerUnit, settings.units)}
                              </strong>
                            </div>
                          )}
                          {activityExtras.pausedMs > 0 && (
                            <div className="activity-extra-chip">
                              <span>Paused</span>
                              <strong>{formatDurationMs(activityExtras.pausedMs)}</strong>
                            </div>
                          )}
                        </div>
                      )}

                    {selectedActivity.raw_format === "remote" && (
                      <div className="banner">
                        Summary only from Intervals.icu. Re-run <strong>Backfill from Intervals.icu</strong> to upgrade this activity with GPS route, HR chart, and splits.
                      </div>
                    )}

                    {selectedActivity.has_gps && (
                      <RouteMap
                        points={activityDetail.trackpoints}
                        theme={effectiveTheme}
                        accentHex={accentHex}
                        hoverIndex={hoverTrackIndex}
                        highlightRange={sliceRange}
                      />
                    )}

                    <ActivityCharts
                      trackpoints={activityDetail.trackpoints}
                      sport={selectedActivity.sport}
                      units={settings.units}
                      accentHex={accentHex}
                      sliceRange={sliceRange}
                      onHoverIndex={setHoverTrackIndex}
                      onSliceRangeChange={setSliceRange}
                    />

                    {activityDetail.step_compliance.length > 0 && (
                      <div>
                        <h4 style={{ margin: "6px 0" }}>Workout Step Compliance</h4>
                        <table>
                          <thead>
                            <tr>
                              <th>Step</th>
                              <th>Target</th>
                              <th>Actual</th>
                              <th>Status</th>
                            </tr>
                          </thead>
                          <tbody className="tabular">
                            {activityDetail.step_compliance.map((c) => (
                              <tr key={`${c.lap_index}-${c.step_index}`}>
                                <td>{c.step_name}</td>
                                <td>{c.target_desc}</td>
                                <td>{c.actual_desc}</td>
                                <td>
                                  <span
                                    className={`pill ${
                                      c.status === "on_target"
                                        ? "ok"
                                        : c.status === "above_target"
                                        ? "warn"
                                        : c.status === "below_target"
                                        ? "err"
                                        : ""
                                    }`}
                                  >
                                    {c.status.replace("_", " ")}
                                  </span>
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    )}

                    {(settings.units === "mi"
                      ? activityDetail.splits_mi
                      : activityDetail.splits_km
                    ).length > 0 && (
                      <div>
                        <h4 style={{ margin: "6px 0" }}>
                          Splits ({settings.units === "mi" ? "Mile" : "Kilometre"})
                        </h4>
                        <table>
                          <thead>
                            <tr>
                              <th>#</th>
                              <th>Distance</th>
                              <th>Time</th>
                              <th>Pace</th>
                              <th>Avg HR</th>
                            </tr>
                          </thead>
                          <tbody className="tabular">
                            {(settings.units === "mi"
                              ? activityDetail.splits_mi
                              : activityDetail.splits_km
                            ).map((sp) => (
                              <tr key={sp.index}>
                                <td>{sp.index}</td>
                                <td>{formatDistance(sp.distance_m, settings.units)}</td>
                                <td>{formatDurationMs(sp.duration_s * 1000)}</td>
                                <td>{formatPace(sp.avg_speed_mps, settings.units)}</td>
                                <td>{sp.avg_hr ?? "--"}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    )}

                    {(detailZones.hrSeconds.some((v) => v > 0) || hasDetailPaceZones) && (
                      <div className="detail-zones-block">
                        <div className="row" style={{ justifyContent: "space-between" }}>
                          <strong style={{ fontSize: 13 }}>Time in Zones</strong>
                          {hasDetailPaceZones && (
                            <div className="tabs">
                              <button
                                className={`tab ${detailZoneMode === "hr" ? "active" : ""}`}
                                onClick={() => setDetailZoneMode("hr")}
                              >
                                HR
                              </button>
                              <button
                                className={`tab ${detailZoneMode === "pace" ? "active" : ""}`}
                                onClick={() => setDetailZoneMode("pace")}
                              >
                                Pace
                              </button>
                            </div>
                          )}
                        </div>
                        <ZoneDistributionBars
                          mode={hasDetailPaceZones ? detailZoneMode : "hr"}
                          seconds={
                            hasDetailPaceZones && detailZoneMode === "pace"
                              ? detailZones.paceSeconds
                              : detailZones.hrSeconds
                          }
                          zones={settings.zones}
                          units={settings.units}
                          emptyMessage="No zone samples recorded for this activity."
                        />
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>

          </>
        )}

        {view === "gear" && (
          <GearView
            gear={gear}
            units={settings.units}
            onChanged={refreshArchive}
            onToast={showToast}
          />
        )}

        {view === "watch" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="segmented-tabs" role="tablist" aria-label="Watch sections">
              <button
                type="button"
                role="tab"
                aria-selected={watchSubTab === "blaze_sundial"}
                className={`segmented-tab ${watchSubTab === "blaze_sundial" ? "active" : ""}`}
                onClick={() => setWatchSubTab("blaze_sundial")}
              >
                Watch Face
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={watchSubTab === "blaze_run"}
                className={`segmented-tab ${watchSubTab === "blaze_run" ? "active" : ""}`}
                onClick={() => setWatchSubTab("blaze_run")}
              >
                Run Screens
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={watchSubTab === "blaze_apps"}
                className={`segmented-tab ${watchSubTab === "blaze_apps" ? "active" : ""}`}
                onClick={() => setWatchSubTab("blaze_apps")}
              >
                App Catalog
              </button>
              {devMode && (
                <button
                  type="button"
                  role="tab"
                  aria-selected={watchSubTab === "devtools"}
                  className={`segmented-tab ${watchSubTab === "devtools" ? "active" : ""}`}
                  onClick={() => {
                    setWatchSubTab("devtools");
                    if (status.usb_serial_available) refreshDevTools();
                  }}
                >
                  Dev Tools
                </button>
              )}
            </div>

            <div className="page-header">
              <div>
                <h2>
                  {watchSubTab === "blaze_apps"
                    ? "App Catalog"
                    : watchSubTab === "blaze_run"
                    ? "Run Screens"
                    : watchSubTab === "devtools"
                    ? "Dev Tools"
                    : "Watch Face"}
                </h2>
                <p>
                  {watchSubTab === "blaze_apps"
                    ? "Install and update Blaze watch apps over USB or Phone Bridge."
                    : watchSubTab === "blaze_run"
                    ? "Customize 240x240 data screens for Blaze Run."
                    : watchSubTab === "devtools"
                    ? "Serial console, RAM/stack monitor, and raw .uapp sideloading."
                    : "Customize your Blaze Sundial watch face."}
                </p>
              </div>
            </div>

            {watchSubTab === "blaze_run" && (
              <Suspense
                fallback={
                  <div className="card">
                    <p className="muted" style={{ margin: 0 }}>
                      Loading Blaze Run designer...
                    </p>
                  </div>
                }
              >
                <RunProfileDesigner
                  units={settings.units}
                  watchConnected={watchConnected}
                  onPendingChanged={refreshPendingSync}
                  onToast={showToast}
                />
              </Suspense>
            )}

            {watchSubTab === "blaze_sundial" && (
              <Suspense
                fallback={
                  <div className="card">
                    <p className="muted" style={{ margin: 0 }}>
                      Loading Blaze Sundial designer...
                    </p>
                  </div>
                }
              >
                <WatchFaceDesigner
                  watchConnected={watchConnected}
                  onPendingChanged={refreshPendingSync}
                  onToast={showToast}
                />
              </Suspense>
            )}

            {watchSubTab === "blaze_apps" && (
              <BlazeAppsView
                apps={blazeApps}
                selectedAppId={selectedBlazeAppId}
                watchConnected={watchConnected}
                checkingUpdates={checkingBlazeApps}
                onRefresh={refreshBlazeApps}
                onInstalled={() => {
                  void refreshWatchApps();
                }}
                onSelectApp={setSelectedBlazeAppId}
                onToast={showToast}
              />
            )}

            {devMode && watchSubTab === "devtools" && (
              <>
                <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
                  <span className="muted" style={{ fontSize: 12 }}>
                    USB serial console tools (requires watch Settings &gt; Device &gt; Developer = On).
                  </span>
                  <div className="row">
                    <button className="btn sm" onClick={handleInstallUapp}>
                      <Upload size={13} /> Sideload .uapp
                    </button>
                    <button className="btn primary sm" onClick={refreshDevTools}>
                      <RefreshCw size={13} /> Query Watch
                    </button>
                  </div>
                </div>

            {devInfo && (
              <div className="banner ok tabular">
                Port <strong>{devInfo.port_name}</strong> · Protocol{" "}
                <strong>{devInfo.protocol}</strong> · Firmware{" "}
                <strong>{devInfo.firmware ?? "unknown"}</strong> · Developer{" "}
                <strong>{devInfo.developer_on ? "ON" : "OFF"}</strong>
              </div>
            )}

            <div className="card">
              <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                <h3 style={{ margin: 0 }}>Installed Apps</h3>
                <span className="muted">{devApps.length} apps</span>
              </div>
              {devApps.length === 0 ? (
                <p className="muted">Click Query Watch with Developer Mode enabled to list apps.</p>
              ) : (
                <table>
                  <thead>
                    <tr>
                      <th>Name</th>
                      <th>Type</th>
                      <th>PID</th>
                      <th>App ID</th>
                      <th>Actions</th>
                    </tr>
                  </thead>
                  <tbody className="tabular">
                    {devApps.map((app) => (
                      <tr key={`${app.pid}-${app.app_id}`}>
                        <td><strong>{app.name}</strong></td>
                        <td>{app.app_type}</td>
                        <td>{app.pid}</td>
                        <td className="muted">{app.app_id}</td>
                        <td className="row">
                          <button
                            className="btn sm"
                            onClick={() =>
                              invoke("dev_launch", { pid: app.pid })
                                .then(() => showToast("ok", `Launched ${app.name}`))
                                .catch((e) => showToast("err", String(e)))
                            }
                          >
                            Launch
                          </button>
                          <button
                            className="btn sm"
                            onClick={() =>
                              invoke("dev_stop", { pid: app.pid })
                                .then(() => showToast("ok", `Stopped ${app.name}`))
                                .catch((e) => showToast("err", String(e)))
                            }
                          >
                            Stop
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>

            {devMem && (
              <div className="card">
                <h3 style={{ marginTop: 0 }}>Memory &amp; Task Stacks</h3>
                <div className="kpi-grid tabular" style={{ marginBottom: 14 }}>
                  {devMem.sys_heap && (
                    <div className="kpi">
                      <label>System Heap Free</label>
                      <strong>{formatBytes(devMem.sys_heap.free)}</strong>
                      <div className="progress-track" style={{ marginTop: 6 }}>
                        <div
                          className="progress-fill"
                          style={{
                            width: `${Math.min(
                              100,
                              ((devMem.sys_heap.total - devMem.sys_heap.free) /
                                Math.max(1, devMem.sys_heap.total)) *
                                100
                            )}%`,
                          }}
                        />
                      </div>
                    </div>
                  )}
                  {devMem.os_heap && (
                    <div className="kpi">
                      <label>RTOS Heap Free</label>
                      <strong>{formatBytes(devMem.os_heap.free)}</strong>
                      <div className="progress-track" style={{ marginTop: 6 }}>
                        <div
                          className="progress-fill"
                          style={{
                            width: `${Math.min(
                              100,
                              ((devMem.os_heap.total - devMem.os_heap.free) /
                                Math.max(1, devMem.os_heap.total)) *
                                100
                            )}%`,
                          }}
                        />
                      </div>
                    </div>
                  )}
                  {devMem.isr_used !== null && devMem.isr_usable !== null && (
                    <div className="kpi">
                      <label>ISR Stack</label>
                      <strong>
                        {formatBytes(devMem.isr_used)} / {formatBytes(devMem.isr_usable)}
                      </strong>
                    </div>
                  )}
                </div>
                {devMem.tasks.length > 0 && (
                  <table>
                    <thead>
                      <tr>
                        <th>Task</th>
                        <th>State</th>
                        <th>Priority</th>
                        <th>Min Stack Free</th>
                      </tr>
                    </thead>
                    <tbody className="tabular">
                      {devMem.tasks.map((t) => (
                        <tr key={t.name}>
                          <td>{t.name}</td>
                          <td>{t.state}</td>
                          <td>{t.priority}</td>
                          <td>{formatBytes(t.stack_free_min)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                )}
              </div>
            )}

            <div className="card">
              <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                <h3 style={{ margin: 0 }}>Live Watch Log</h3>
                <div className="row">
                  <input
                    className="inline-input"
                    placeholder="Filter logs..."
                    value={devLogFilter}
                    onChange={(e) => setDevLogFilter(e.target.value)}
                  />
                  <button className="btn sm" onClick={() => setDevLogText("")}>
                    Clear
                  </button>
                  <button className="btn sm primary" onClick={toggleDevLog}>
                    {devLogActive ? "Stop Stream" : "Start Stream"}
                  </button>
                </div>
              </div>
              <div ref={logBoxRef} className="log-box">
                {filteredLog || "No log output yet."}
              </div>
            </div>
          </>
        )}
        </div>
        )}

        {view === "settings" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="page-header">
              <div>
                <h2>Settings</h2>
                <p>General preferences, connected services, athlete profile, and app info.</p>
              </div>
            </div>

            <div className="segmented-tabs" role="tablist" aria-label="Settings sections">
              {(
                [
                  ["general", "General"],
                  ["connections", "Connections"],
                  ["athlete", "Athlete"],
                  ["features", "Features & Dev"],
                  ["about", "About"],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={settingsTab === id}
                  className={`segmented-tab ${settingsTab === id ? "active" : ""}`}
                  onClick={() => setSettingsTab(id)}
                >
                  {label}
                </button>
              ))}
            </div>

            {settingsTab === "features" && (
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              {plugins.map((p) => {
                const label =
                  p.manifest.id === "health-connect"
                    ? "Wellness Hub"
                    : p.manifest.id === "weather-wear"
                    ? "Run Weather & Outfit"
                    : p.manifest.name;
                const desc =
                  p.manifest.id === "health-connect"
                    ? "Show Wellness tab and pull Health Connect data from Blaze Bridge."
                    : p.manifest.id === "weather-wear"
                    ? "Show Run Weather card on Dashboard and full hourly outfit forecast."
                    : p.manifest.description;
                return (
                  <div
                    key={p.manifest.id}
                    className="row between"
                    style={{ gap: 8, flexWrap: "wrap", paddingBottom: 10, borderBottom: "1px solid var(--border)" }}
                  >
                    <div style={{ minWidth: 0 }}>
                      <h3 style={{ margin: 0 }}>{label}</h3>
                      <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
                        {desc}
                      </p>
                    </div>
                    <label className="dash-check-label" style={{ fontSize: 13 }}>
                      <input
                        type="checkbox"
                        checked={p.enabled}
                        onChange={async (e) => {
                          const next = e.target.checked;
                          try {
                            await invoke("save_plugin_config", {
                              pluginId: p.manifest.id,
                              enabled: next,
                              config: p.config,
                            });
                            const updated = await invoke<PluginState[]>("list_plugins");
                            setPlugins(updated);
                            if (!next && p.manifest.id === "weather-wear" && planSubTab === "weather") {
                              setPlanSubTab("workouts");
                            }
                          } catch (err) {
                            showToast("err", String(err));
                          }
                        }}
                      />
                      <span>{p.enabled ? "Enabled" : "Off"}</span>
                    </label>
                  </div>
                );
              })}
              <div
                className="row between"
                style={{
                  flexWrap: "wrap",
                  gap: 8,
                  paddingBottom: 10,
                  borderBottom: "1px solid var(--border)",
                }}
              >
                <div>
                  <h3 style={{ margin: 0 }}>Everfit PDF Importer</h3>
                  <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
                    Adds Import Everfit PDF to the + New Workout menu under Plan &gt; Routines.
                  </p>
                </div>
                <label className="dash-check-label" style={{ fontSize: 13 }}>
                  <input
                    type="checkbox"
                    checked={everfitEnabled}
                    onChange={(e) => toggleEverfitEnabled(e.target.checked)}
                  />
                  <span>{everfitEnabled ? "Enabled" : "Off"}</span>
                </label>
              </div>
              <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
                <div>
                  <h3 style={{ margin: 0 }}>Developer Mode</h3>
                  <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
                    Show Dev Tools (serial console, memory monitor, raw .uapp sideloading) under Watch.
                  </p>
                </div>
                <label className="dash-check-label" style={{ fontSize: 13 }}>
                  <input
                    type="checkbox"
                    checked={devMode}
                    onChange={(e) => toggleDevMode(e.target.checked)}
                  />
                  <span>{devMode ? "Enabled" : "Off"}</span>
                </label>
              </div>
            </div>
            )}

            {settingsTab === "about" && (
            <>
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <h3 style={{ margin: 0 }}>App Updates</h3>
                <span className="pill">{appVersion ? `v${appVersion}` : "Blaze"}</span>
              </div>
              <div className="field">
                <label>Update Channel</label>
                <select
                  value={settings.update_channel ?? "beta"}
                  onChange={(e) => {
                    const ch = e.target.value === "stable" ? "stable" : "beta";
                    void persistSettings({ ...settings, update_channel: ch });
                    setAvailableUpdate(null);
                    setUpdateMessage(null);
                  }}
                >
                  <option value="beta">Beta (pre-releases)</option>
                  <option value="stable">Stable releases</option>
                </select>
              </div>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <button
                  className="btn"
                  disabled={checkingUpdate || installingUpdate}
                  onClick={() => handleCheckUpdate(undefined, false)}
                >
                  <RefreshCw size={14} className={checkingUpdate ? "spin" : ""} />
                  {checkingUpdate ? "Checking..." : "Check for Updates"}
                </button>
                {availableUpdate && (
                  <button
                    className="btn primary"
                    disabled={installingUpdate}
                    onClick={handleInstallUpdate}
                  >
                    <Download size={14} />
                    {installingUpdate
                      ? updateProgress?.stage === "installing"
                        ? "Installing..."
                        : updateProgress?.stage === "restarting"
                        ? "Relaunching..."
                        : "Downloading..."
                      : `Update & Relaunch (v${availableUpdate.version})`}
                  </button>
                )}
              </div>
              {installingUpdate && updateProgress && (
                <div className="sync-progress">
                  <div className="sync-progress-text">
                    {updateProgress.stage === "downloading"
                      ? updateProgress.total
                        ? `Downloading ${formatBytes(updateProgress.downloaded)} / ${formatBytes(updateProgress.total)}`
                        : `Downloading ${formatBytes(updateProgress.downloaded)}...`
                      : updateProgress.stage === "installing"
                      ? "Installing update..."
                      : "Relaunching Blaze..."}
                  </div>
                  <div className="sync-progress-bar">
                    <div
                      className="sync-progress-fill"
                      style={{
                        width: `${
                          updateProgress.stage !== "downloading"
                            ? 100
                            : updateProgress.total && updateProgress.total > 0
                            ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
                            : 25
                        }%`,
                      }}
                    />
                  </div>
                </div>
              )}
              {updateMessage && (
                <span
                  className={`pill ${updateMessage.kind === "ok" ? "ok" : "err"}`}
                  style={{ alignSelf: "flex-start" }}
                >
                  {updateMessage.text}
                </span>
              )}
              {availableUpdate?.body && (
                <div className="muted" style={{ fontSize: 12, whiteSpace: "pre-wrap" }}>
                  {availableUpdate.body}
                </div>
              )}
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <h3 style={{ margin: 0 }}>Feedback &amp; Support</h3>
              <p className="muted" style={{ margin: 0, fontSize: 13 }}>
                Opens a pre-filled GitHub issue with Blaze version, OS, and watch status. API keys,
                tokens, and personal paths are never included.
              </p>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <button
                  className="btn"
                  onClick={async () => {
                    try {
                      await invoke("open_feedback_issue", { kind: "bug" });
                    } catch (err) {
                      showToast("err", String(err));
                    }
                  }}
                >
                  <Bug size={14} />
                  Report Bug
                </button>
                <button
                  className="btn"
                  onClick={async () => {
                    try {
                      await invoke("open_feedback_issue", { kind: "feature" });
                    } catch (err) {
                      showToast("err", String(err));
                    }
                  }}
                >
                  <MessageSquarePlus size={14} />
                  Suggest Feature
                </button>
                <button
                  className="btn"
                  disabled={loadingDiag}
                  onClick={async () => {
                    setLoadingDiag(true);
                    try {
                      const md = await invoke<string>("get_sanitized_diagnostics");
                      setDiagnosticsPreview(md);
                      let copied = false;
                      if (navigator.clipboard?.writeText) {
                        try {
                          await navigator.clipboard.writeText(md);
                          copied = true;
                        } catch {
                          copied = false;
                        }
                      }
                      if (!copied) {
                        const ta = document.createElement("textarea");
                        ta.value = md;
                        ta.style.position = "fixed";
                        ta.style.opacity = "0";
                        document.body.appendChild(ta);
                        ta.select();
                        copied = document.execCommand("copy");
                        document.body.removeChild(ta);
                      }
                      if (copied) {
                        setCopiedDiag(true);
                        window.setTimeout(() => setCopiedDiag(false), 2500);
                        showToast("ok", "Copied sanitized diagnostics to clipboard.");
                      } else {
                        showToast("err", "Could not access clipboard; view preview below.");
                      }
                    } catch (err) {
                      showToast("err", String(err));
                    } finally {
                      setLoadingDiag(false);
                    }
                  }}
                >
                  {copiedDiag ? <Check size={14} /> : <Copy size={14} />}
                  {copiedDiag ? "Copied!" : "Copy Diagnostics"}
                </button>
              </div>
              <details
                style={{ fontSize: 12 }}
                onToggle={(e) => {
                  if ((e.currentTarget as HTMLDetailsElement).open && !diagnosticsPreview) {
                    void invoke<string>("get_sanitized_diagnostics")
                      .then((md) => setDiagnosticsPreview(md))
                      .catch((err) => showToast("err", String(err)));
                  }
                }}
              >
                <summary className="muted" style={{ cursor: "pointer" }}>
                  Preview sanitized diagnostics
                </summary>
                <pre
                  style={{
                    marginTop: 8,
                    padding: 10,
                    borderRadius: 6,
                    background: "var(--surface-2, rgba(0,0,0,0.2))",
                    whiteSpace: "pre-wrap",
                    wordBreak: "break-word",
                    fontSize: 11,
                    lineHeight: 1.5,
                  }}
                >
                  {diagnosticsPreview ?? "Loading..."}
                </pre>
              </details>
            </div>
            </>
            )}

            {settingsTab === "general" && (
            <>
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <h3 style={{ margin: 0 }}>Appearance</h3>
              <div className="field">
                <label>Theme Mode</label>
                <div className="tabs">
                  {(["system", "dark", "light"] as ThemeMode[]).map((m) => (
                    <button
                      key={m}
                      className={`tab ${settings.theme_mode === m ? "active" : ""}`}
                      onClick={() => persistSettings({ ...settings, theme_mode: m })}
                    >
                      {m[0].toUpperCase() + m.slice(1)}
                    </button>
                  ))}
                </div>
              </div>
              <div className="field">
                <label>Accent Color</label>
                <div className="swatch-grid">
                  {ACCENTS.map((a) => (
                    <button
                      key={a.id}
                      className={`swatch-btn ${settings.accent_color === a.id ? "active" : ""}`}
                      onClick={() => persistSettings({ ...settings, accent_color: a.id })}
                    >
                      <span
                        className="swatch-dot"
                        style={{ background: effectiveTheme === "light" ? a.light : a.dark }}
                      />
                      {a.label}
                    </button>
                  ))}
                </div>
              </div>
              <div className="field">
                <label>Calendar Week Starts On</label>
                <div className="tabs">
                  {(
                    [
                      { id: "monday", label: "Monday" },
                      { id: "sunday", label: "Sunday" },
                    ] as const
                  ).map((opt) => (
                    <button
                      key={opt.id}
                      className={`tab ${settings.week_starts_on === opt.id ? "active" : ""}`}
                      onClick={() => persistSettings({ ...settings, week_starts_on: opt.id })}
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
              </div>
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <h3 style={{ margin: 0 }}>Automation</h3>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={settings.auto_sync_on_connect}
                  onChange={(e) =>
                    persistSettings({ ...settings, auto_sync_on_connect: e.target.checked })
                  }
                />
                Automatically sync when UNA Watch connects over USB
              </label>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={autostartEnabled}
                  onChange={async (e) => {
                    const next = e.target.checked;
                    try {
                      await invoke("set_autostart_enabled", { enabled: next });
                      setAutostartEnabled(next);
                      showToast("ok", next ? "Launch at login enabled." : "Launch at login disabled.");
                    } catch (err) {
                      showToast("err", String(err));
                    }
                  }}
                />
                Launch Blaze automatically at login
              </label>
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="conn-card-header">
                <div>
                  <h3 style={{ margin: 0 }}>Phone Bridge</h3>
                  <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
                    Connect wirelessly to your bonded UNA Watch and Health Connect via Blaze Bridge.
                  </p>
                </div>
                <span className={`pill ${status.bridge_connected ? "ok" : ""}`}>
                  {status.bridge_connected ? "Connected" : "Offline"}
                </span>
              </div>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <input
                  className="input"
                  style={{ flex: 1, minWidth: 220 }}
                  type="text"
                  placeholder="http://192.168.1.x:7842"
                  value={bridgeUrl}
                  onChange={(e) => setBridgeUrl(e.target.value)}
                />
                <input
                  className="input"
                  style={{ flex: 1, minWidth: 200 }}
                  type="password"
                  placeholder={
                    bridgeHasSavedToken
                      ? "Saved token (leave blank to reuse)"
                      : "Pairing token"
                  }
                  value={bridgeToken}
                  onChange={(e) => setBridgeToken(e.target.value)}
                />
                {status.bridge_connected ? (
                  <button
                    type="button"
                    className="btn"
                    disabled={bridgeBusy}
                    onClick={() => void handleBridgeDisconnect()}
                  >
                    Disconnect
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn primary"
                    disabled={bridgeBusy || !bridgeUrl.trim()}
                    onClick={() => void handleBridgeConnect()}
                  >
                    {bridgeBusy ? "Connecting..." : "Connect"}
                  </button>
                )}
              </div>
              <button
                type="button"
                className="disclosure-btn"
                aria-expanded={bridgeGuideOpen}
                onClick={() => setBridgeGuideOpen((o) => !o)}
              >
                <span>How to install Blaze Bridge on Android (APK sideload)</span>
                <span className="muted" style={{ fontSize: 11.5 }}>
                  {bridgeGuideOpen ? "Hide" : "Show"}
                </span>
              </button>
              {bridgeGuideOpen && (
                <div
                  className="muted"
                  style={{
                    fontSize: 12,
                    lineHeight: 1.55,
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    padding: "10px 12px",
                    borderRadius: 9,
                    background: "var(--surface-2)",
                    border: "1px solid var(--border)",
                  }}
                >
                  <div>
                    <strong>Direct on phone:</strong> Copy <code>BlazeBridge-0.2.0-debug.apk</code> to your phone, open it in Files or Drive, turn on <strong>Allow from this source</strong>, and tap Install or Update. Then open Blaze Bridge and grant Bluetooth, Notifications, and Health Connect access.
                  </div>
                  <div>
                    <strong>Android 13+ tip:</strong> If Android blocks a permission with &ldquo;Restricted setting&rdquo;, open <strong>Settings -&gt; Apps -&gt; Blaze Bridge</strong>, tap the three-dot menu, and pick <strong>Allow restricted settings</strong>.
                  </div>
                  <div>
                    <strong>Via USB (adb):</strong> Enable USB debugging on your phone and run <code>adb install -r BlazeBridge-0.2.0-debug.apk</code> (updates in place and keeps your saved token).
                  </div>
                  <div>
                    <strong>Connect:</strong> On the same Wi-Fi network, tap <strong>Start Bridge</strong> on your phone and paste the Server URL and Pairing Token above. Blaze saves both after the first connect.
                  </div>
                </div>
              )}
            </div>
            </>
            )}

            {settingsTab === "athlete" && (
            <TrainingZonesCard
              zones={settings.zones}
              units={settings.units}
              hasIntervalsKey={hasKey}
              onSaveZones={async (nextZones, toastMsg) => {
                await persistSettings({ ...settings, zones: nextZones }, toastMsg);
              }}
              onToast={showToast}
            />
            )}

            {settingsTab === "connections" && (
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="conn-card-header">
                <div className="row" style={{ gap: 8 }}>
                  <h3 style={{ margin: 0 }}>Intervals.icu</h3>
                  <span className={`pill ${hasKey ? "ok" : ""}`}>
                    {hasKey ? "Configured" : "Not Configured"}
                  </span>
                </div>
                <button
                  type="button"
                  className="btn sm"
                  onClick={() =>
                    setOpenConn((cur) => (cur === "intervals" ? null : "intervals"))
                  }
                >
                  {openConn === "intervals" ? "Hide" : hasKey ? "Configure" : "Connect"}
                </button>
              </div>
              {openConn === "intervals" && (
              <>
              <div className="field">
                <label>Athlete ID (use 0 for your own account)</label>
                <input
                  value={settings.intervals_athlete_id}
                  onChange={(e) =>
                    setSettings({ ...settings, intervals_athlete_id: e.target.value })
                  }
                />
              </div>
              <div className="field">
                <label>API Key (stored locally, owner-only 0600)</label>
                <div className="row">
                  <input
                    type="password"
                    placeholder={hasKey ? "••••••••••••••••" : "Paste Intervals.icu API key"}
                    value={apiKeyInput}
                    onChange={(e) => setApiKeyInput(e.target.value)}
                    style={{ flex: 1 }}
                  />
                  <button
                    className="btn"
                    onClick={async () => {
                      if (!apiKeyInput.trim()) return;
                      await invoke("save_intervals_key", { apiKey: apiKeyInput });
                      setApiKeyInput("");
                      setHasKey(true);
                      showToast("ok", "Saved API key.");
                    }}
                  >
                    Save Key
                  </button>
                  <button
                    className="btn"
                    disabled={(!hasKey && !apiKeyInput.trim()) || testingConn}
                    onClick={async () => {
                      setTestingConn(true);
                      setConnStatus(null);
                      try {
                        // Auto-save edited API key and Athlete ID before testing
                        if (apiKeyInput.trim()) {
                          await invoke("save_intervals_key", { apiKey: apiKeyInput.trim() });
                          setApiKeyInput("");
                          setHasKey(true);
                        }
                        await invoke("save_settings", { settings });
                        const acc = await invoke<ProviderAccount>("test_intervals_connection");
                        const msg = `Connected as ${acc.name} (${acc.id})`;
                        setConnStatus({ kind: "ok", text: msg });
                        showToast("ok", msg);
                      } catch (e) {
                        const msg = String(e);
                        setConnStatus({ kind: "err", text: msg });
                        showToast("err", msg);
                      } finally {
                        setTestingConn(false);
                      }
                    }}
                  >
                    {testingConn ? "Testing..." : "Test Connection"}
                  </button>
                </div>
                {connStatus && (
                  <span
                    className={`pill ${connStatus.kind === "ok" ? "ok" : "err"}`}
                    style={{ alignSelf: "flex-start", marginTop: 4 }}
                  >
                    {connStatus.kind === "ok" ? "✓ " : "✗ "}
                    {connStatus.text}
                  </span>
                )}
              </div>
              <div className="row" style={{ gap: 18 }}>
                <div className="field">
                  <label>Sync Horizon (days ahead)</label>
                  <input
                    type="number"
                    min={1}
                    max={60}
                    value={settings.sync_days_ahead}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        sync_days_ahead: Number(e.target.value) || 14,
                      })
                    }
                  />
                </div>
                <div className="field">
                  <label>Retention window (past days)</label>
                  <input
                    type="number"
                    min={1}
                    max={90}
                    value={settings.prune_after_days}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        prune_after_days: Number(e.target.value) || 7,
                      })
                    }
                  />
                </div>
                <div className="field">
                  <label>Units</label>
                  <select
                    value={settings.units}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        units: e.target.value as "km" | "mi",
                      })
                    }
                  >
                    <option value="km">Metric (km)</option>
                    <option value="mi">Imperial (mi)</option>
                  </select>
                </div>
              </div>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={settings.auto_upload_intervals}
                  onChange={(e) =>
                    setSettings({ ...settings, auto_upload_intervals: e.target.checked })
                  }
                />
                Automatically upload new watch activities to Intervals.icu during sync
              </label>
              <div className="row">
                <button
                  className="btn primary"
                  onClick={async () => {
                    await persistSettings(settings, "Settings saved.");
                    setSavedFeedback(true);
                    window.setTimeout(() => setSavedFeedback(false), 3000);
                  }}
                >
                  Save Settings
                </button>
                {hasUnsavedSettings && !savedFeedback && (
                  <span className="pill warn">Unsaved changes</span>
                )}
                {savedFeedback && <span className="pill ok">Saved ✓</span>}
              </div>
              </>
              )}
            </div>
            )}

            {settingsTab === "athlete" && (
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <h3 style={{ margin: 0 }}>Athlete Profile</h3>
                {(() => {
                  const latestWt = wellnessDays.find(
                    (d) => d.weight_kg != null && d.weight_kg > 20
                  );
                  if (!latestWt || latestWt.weight_kg == null) return null;
                  const disp =
                    weightUnit === "lb"
                      ? `${(latestWt.weight_kg * 2.20462).toFixed(1)} lb`
                      : `${latestWt.weight_kg.toFixed(1)} kg`;
                  return (
                    <span className="pill ok tabular">
                      Wellness wt: {disp} ({latestWt.day_iso})
                    </span>
                  );
                })()}
              </div>
              <p className="muted" style={{ margin: 0, fontSize: 13 }}>
                Used to estimate calories burned on activities missing watch calories and to
                calculate daily BMR / TDEE on the Dashboard.
              </p>
              <div className="row" style={{ gap: 14, flexWrap: "wrap" }}>
                <div className="field">
                  <div className="row between" style={{ gap: 8 }}>
                    <label style={{ margin: 0 }}>Bodyweight ({weightUnit})</label>
                    <div className="row" style={{ gap: 2 }}>
                      <button
                        type="button"
                        className={`pill ${weightUnit === "kg" ? "accent" : ""}`}
                        style={{ border: "none", cursor: "pointer", padding: "1px 6px", fontSize: 10 }}
                        onClick={() => toggleWeightUnit("kg")}
                      >
                        kg
                      </button>
                      <button
                        type="button"
                        className={`pill ${weightUnit === "lb" ? "accent" : ""}`}
                        style={{ border: "none", cursor: "pointer", padding: "1px 6px", fontSize: 10 }}
                        onClick={() => toggleWeightUnit("lb")}
                      >
                        lb
                      </button>
                    </div>
                  </div>
                  <input
                    type="number"
                    step="0.1"
                    placeholder="Optional"
                    value={
                      settings.athlete?.weight_kg != null
                        ? weightUnit === "lb"
                          ? Number((settings.athlete.weight_kg * 2.20462).toFixed(1))
                          : settings.athlete.weight_kg
                        : ""
                    }
                    onChange={(e) => {
                      const raw = e.target.value.trim();
                      const val = raw ? Number(raw) : null;
                      const kg =
                        val != null && Number.isFinite(val)
                          ? weightUnit === "lb"
                            ? Number((val / 2.20462).toFixed(2))
                            : val
                          : null;
                      setSettings({
                        ...settings,
                        athlete: {
                          ...DEFAULT_ATHLETE_PROFILE,
                          ...(settings.athlete ?? {}),
                          weight_kg: kg,
                        },
                      });
                    }}
                  />
                </div>
                <div className="field">
                  <div className="row between" style={{ gap: 8 }}>
                    <label style={{ margin: 0 }}>
                      Height ({heightUnit === "ft" ? "ft / in" : "cm"})
                    </label>
                    <div className="row" style={{ gap: 2 }}>
                      <button
                        type="button"
                        className={`pill ${heightUnit === "cm" ? "accent" : ""}`}
                        style={{ border: "none", cursor: "pointer", padding: "1px 6px", fontSize: 10 }}
                        onClick={() => toggleHeightUnit("cm")}
                      >
                        cm
                      </button>
                      <button
                        type="button"
                        className={`pill ${heightUnit === "ft" ? "accent" : ""}`}
                        style={{ border: "none", cursor: "pointer", padding: "1px 6px", fontSize: 10 }}
                        onClick={() => toggleHeightUnit("ft")}
                      >
                        ft
                      </button>
                    </div>
                  </div>
                  {heightUnit === "cm" ? (
                    <input
                      type="number"
                      min={100}
                      max={250}
                      placeholder="e.g. 175"
                      value={settings.athlete?.height_cm ?? ""}
                      onChange={(e) => {
                        const raw = e.target.value.trim();
                        setSettings({
                          ...settings,
                          athlete: {
                            ...DEFAULT_ATHLETE_PROFILE,
                            ...(settings.athlete ?? {}),
                            height_cm: raw ? Number(raw) : null,
                          },
                        });
                      }}
                    />
                  ) : (() => {
                    const fi =
                      settings.athlete?.height_cm != null
                        ? cmToFeetInches(settings.athlete.height_cm)
                        : null;
                    return (
                      <div className="row" style={{ gap: 6 }}>
                        <input
                          type="number"
                          min={3}
                          max={8}
                          placeholder="5"
                          style={{ width: 62 }}
                          aria-label="Height feet"
                          value={fi ? fi.feet : ""}
                          onChange={(e) => {
                            const raw = e.target.value.trim();
                            const f = raw ? Number(raw) : null;
                            const inc = fi ? fi.inches : 0;
                            setSettings({
                              ...settings,
                              athlete: {
                                ...DEFAULT_ATHLETE_PROFILE,
                                ...(settings.athlete ?? {}),
                                height_cm: f != null && Number.isFinite(f) ? feetInchesToCm(f, inc) : null,
                              },
                            });
                          }}
                        />
                        <span className="muted" style={{ fontSize: 12 }}>ft</span>
                        <input
                          type="number"
                          min={0}
                          max={11}
                          placeholder="10"
                          style={{ width: 62 }}
                          aria-label="Height inches"
                          value={fi ? fi.inches : ""}
                          onChange={(e) => {
                            const raw = e.target.value.trim();
                            const inc = raw ? Math.max(0, Math.min(11, Number(raw))) : 0;
                            const f = fi ? fi.feet : 5;
                            setSettings({
                              ...settings,
                              athlete: {
                                ...DEFAULT_ATHLETE_PROFILE,
                                ...(settings.athlete ?? {}),
                                height_cm: raw === "" && !fi ? null : feetInchesToCm(f, inc),
                              },
                            });
                          }}
                        />
                        <span className="muted" style={{ fontSize: 12 }}>in</span>
                      </div>
                    );
                  })()}
                </div>
                <div className="field">
                  <label>Birth Year</label>
                  <input
                    type="number"
                    min={1920}
                    max={2020}
                    placeholder="e.g. 1990"
                    value={settings.athlete?.birth_year ?? ""}
                    onChange={(e) => {
                      const raw = e.target.value.trim();
                      setSettings({
                        ...settings,
                        athlete: {
                          ...DEFAULT_ATHLETE_PROFILE,
                          ...(settings.athlete ?? {}),
                          birth_year: raw ? Number(raw) : null,
                        },
                      });
                    }}
                  />
                </div>
                <div className="field">
                  <label>Sex</label>
                  <select
                    value={settings.athlete?.sex ?? "unspecified"}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        athlete: {
                          ...DEFAULT_ATHLETE_PROFILE,
                          ...(settings.athlete ?? {}),
                          sex: e.target.value as "unspecified" | "male" | "female",
                        },
                      })
                    }
                  >
                    <option value="unspecified">Unspecified</option>
                    <option value="male">Male</option>
                    <option value="female">Female</option>
                  </select>
                </div>
                <div className="field">
                  <label>Baseline Activity Level</label>
                  <select
                    value={settings.athlete?.activity_level ?? "lightly_active"}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        athlete: {
                          ...DEFAULT_ATHLETE_PROFILE,
                          ...(settings.athlete ?? {}),
                          activity_level: e.target.value as
                            | "sedentary"
                            | "lightly_active"
                            | "active"
                            | "very_active",
                        },
                      })
                    }
                  >
                    <option value="sedentary">Sedentary (1.2×)</option>
                    <option value="lightly_active">Lightly active (1.3×)</option>
                    <option value="active">Active (1.4×)</option>
                    <option value="very_active">Very active (1.5×)</option>
                  </select>
                </div>
              </div>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={settings.athlete?.sync_weight_from_wellness ?? true}
                  onChange={(e) =>
                    setSettings({
                      ...settings,
                      athlete: {
                        ...DEFAULT_ATHLETE_PROFILE,
                        ...(settings.athlete ?? {}),
                        sync_weight_from_wellness: e.target.checked,
                      },
                    })
                  }
                />
                Auto-use latest bodyweight from Wellness / Intervals.icu when available
              </label>
              <div className="row">
                <button
                  className="btn primary"
                  onClick={async () => {
                    await persistSettings(settings, "Athlete profile saved.");
                  }}
                >
                  Save Profile
                </button>
              </div>
            </div>
            )}

            {settingsTab === "connections" && (
            <>
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div className="conn-card-header">
                <div className="row" style={{ gap: 8 }}>
                  <h3 style={{ margin: 0 }}>Smashrun</h3>
                  <span className={`pill ${smashrunStatus.connected ? "ok" : ""}`}>
                    {smashrunStatus.connected ? "Connected" : "Not Connected"}
                  </span>
                </div>
                <button
                  type="button"
                  className="btn sm"
                  onClick={() =>
                    setOpenConn((cur) => (cur === "smashrun" ? null : "smashrun"))
                  }
                >
                  {openConn === "smashrun"
                    ? "Hide"
                    : smashrunStatus.connected
                    ? "Configure"
                    : "Connect"}
                </button>
              </div>
              {openConn === "smashrun" && (
              <>
              <p className="muted" style={{ margin: 0 }}>
                Pull full historical runs (GPS, HR, elevation, splits) to upgrade Strava-redacted
                Intervals.icu summaries, and optionally auto-upload new watch runs.
              </p>

              <div
                style={{
                  background: "var(--surface-2, rgba(128,128,128,0.08))",
                  border: "1px solid var(--border)",
                  borderRadius: 8,
                  padding: "12px 14px",
                  display: "flex",
                  flexDirection: "column",
                  gap: 8,
                  fontSize: 13,
                }}
              >
                <div className="row" style={{ justifyContent: "space-between" }}>
                  <strong>Quick Setup (User-Level Access Token)</strong>
                  <button
                    className="btn sm"
                    onClick={() => {
                      invoke("smashrun_open_explorer").catch((e) =>
                        showToast("err", String(e))
                      );
                    }}
                  >
                    Open Smashrun API Explorer
                  </button>
                </div>
                <ol style={{ margin: 0, paddingLeft: 18, display: "flex", flexDirection: "column", gap: 4 }}>
                  <li>
                    Sign in to your account at <strong>smashrun.com</strong>.
                  </li>
                  <li>
                    Click <strong>Open Smashrun API Explorer</strong> above (<code>api.smashrun.com/v1/explorer</code>).
                  </li>
                  <li>
                    Enter <code>client</code> as the Client ID, click Connect/Authorize, and approve{" "}
                    <code>read_activity</code> and <code>write_activity</code>.
                  </li>
                  <li>
                    Copy the generated Access Token, paste it below, and click <strong>Save &amp; Test</strong>.
                    Tokens stay valid for up to <strong>12 weeks</strong> (250 requests/hour).
                  </li>
                </ol>
              </div>

              <div className="field">
                <label>Access Token (stored locally, owner-only 0600)</label>
                <input
                  type="password"
                  placeholder={
                    smashrunStatus.connected
                      ? "•••••••••••••••• (paste to replace)"
                      : "Paste Smashrun user-level access token"
                  }
                  value={smashrunTokenInput}
                  onChange={(e) => setSmashrunTokenInput(e.target.value)}
                />
              </div>

              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={settings.auto_upload_smashrun}
                  onChange={(e) =>
                    persistSettings({ ...settings, auto_upload_smashrun: e.target.checked })
                  }
                />
                Automatically upload new watch activities to Smashrun during sync
              </label>

              <div className="row">
                <button
                  className="btn primary"
                  disabled={smashrunBusy || !smashrunTokenInput.trim()}
                  onClick={async () => {
                    setSmashrunBusy(true);
                    setSmashrunConnStatus(null);
                    try {
                      await invoke("smashrun_save_token", {
                        accessToken: smashrunTokenInput.trim(),
                      });
                      setSmashrunTokenInput("");
                      await refreshSmashrunStatus();
                      const acc = await invoke<ProviderAccount>("smashrun_test_connection");
                      const msg = `Connected as ${acc.name} (${acc.id})`;
                      setSmashrunConnStatus({ kind: "ok", text: msg });
                      showToast("ok", msg);
                    } catch (e) {
                      const msg = String(e);
                      setSmashrunConnStatus({ kind: "err", text: msg });
                      showToast("err", msg);
                    } finally {
                      setSmashrunBusy(false);
                    }
                  }}
                >
                  {smashrunBusy ? "Testing..." : "Save & Test"}
                </button>
                <button
                  className="btn"
                  disabled={smashrunBusy || !smashrunTokenInput.trim()}
                  onClick={async () => {
                    setSmashrunBusy(true);
                    try {
                      await invoke("smashrun_save_token", {
                        accessToken: smashrunTokenInput.trim(),
                      });
                      setSmashrunTokenInput("");
                      await refreshSmashrunStatus();
                      showToast("ok", "Saved Smashrun access token.");
                    } catch (e) {
                      showToast("err", String(e));
                    } finally {
                      setSmashrunBusy(false);
                    }
                  }}
                >
                  Save Token
                </button>
                <button
                  className="btn"
                  disabled={!smashrunStatus.connected || smashrunBusy}
                  onClick={async () => {
                    setSmashrunBusy(true);
                    try {
                      const acc = await invoke<ProviderAccount>("smashrun_test_connection");
                      const msg = `Connected as ${acc.name} (${acc.id})`;
                      setSmashrunConnStatus({ kind: "ok", text: msg });
                      showToast("ok", msg);
                    } catch (e) {
                      const msg = String(e);
                      setSmashrunConnStatus({ kind: "err", text: msg });
                      showToast("err", msg);
                    } finally {
                      setSmashrunBusy(false);
                    }
                  }}
                >
                  Test Connection
                </button>
                {smashrunStatus.connected && (
                  <button
                    className="btn"
                    onClick={async () => {
                      await invoke("smashrun_disconnect");
                      await refreshSmashrunStatus();
                      setSmashrunConnStatus(null);
                      showToast("ok", "Disconnected Smashrun.");
                    }}
                  >
                    Disconnect
                  </button>
                )}
              </div>

              {smashrunConnStatus && (
                <span
                  className={`pill ${smashrunConnStatus.kind === "ok" ? "ok" : "err"}`}
                  style={{ alignSelf: "flex-start" }}
                >
                  {smashrunConnStatus.kind === "ok" ? "✓ " : "✗ "}
                  {smashrunConnStatus.text}
                </span>
              )}

              <details style={{ marginTop: 4 }}>
                <summary
                  className="muted"
                  style={{ cursor: "pointer", fontSize: 13, userSelect: "none" }}
                >
                  Advanced: Custom OAuth 2.0 App
                </summary>
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 12,
                    marginTop: 12,
                    paddingTop: 12,
                    borderTop: "1px solid var(--border)",
                  }}
                >
                  <div className="field">
                    <label>OAuth Redirect URI (register in your Smashrun developer app)</label>
                    <div className="row">
                      <input readOnly value={smashrunStatus.redirect_uri} style={{ flex: 1 }} />
                      <button
                        className="btn sm"
                        onClick={() => {
                          navigator.clipboard
                            .writeText(smashrunStatus.redirect_uri)
                            .then(() => showToast("ok", "Copied redirect URI."))
                            .catch(() => showToast("err", "Could not copy URI."));
                        }}
                      >
                        Copy
                      </button>
                    </div>
                  </div>
                  <div className="field">
                    <label>Client ID</label>
                    <input
                      placeholder="Your Smashrun OAuth Client ID"
                      value={settings.smashrun_client_id}
                      onChange={(e) =>
                        setSettings({ ...settings, smashrun_client_id: e.target.value })
                      }
                    />
                  </div>
                  <div className="field">
                    <label>Client Secret (stored locally, owner-only 0600)</label>
                    <input
                      type="password"
                      placeholder={
                        smashrunStatus.has_client_secret
                          ? "••••••••••••••••"
                          : "Paste Smashrun OAuth Client Secret"
                      }
                      value={smashrunSecretInput}
                      onChange={(e) => setSmashrunSecretInput(e.target.value)}
                    />
                  </div>
                  <div className="row">
                    <button
                      className="btn"
                      disabled={
                        smashrunBusy ||
                        !settings.smashrun_client_id.trim() ||
                        (!smashrunStatus.has_client_secret && !smashrunSecretInput.trim())
                      }
                      onClick={async () => {
                        setSmashrunBusy(true);
                        setSmashrunConnStatus(null);
                        try {
                          const acc = await invoke<ProviderAccount>("smashrun_oauth_connect", {
                            clientId: settings.smashrun_client_id.trim(),
                            clientSecret: smashrunSecretInput.trim() || null,
                          });
                          setSmashrunSecretInput("");
                          await refreshSmashrunStatus();
                          const msg = `Connected as ${acc.name} (${acc.id})`;
                          setSmashrunConnStatus({ kind: "ok", text: msg });
                          showToast("ok", msg);
                        } catch (e) {
                          const msg = String(e);
                          setSmashrunConnStatus({ kind: "err", text: msg });
                          showToast("err", msg);
                        } finally {
                          setSmashrunBusy(false);
                        }
                      }}
                    >
                      {smashrunBusy ? "Waiting for browser sign-in..." : "Connect in Browser"}
                    </button>
                  </div>
                </div>
              </details>
              </>
              )}
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <div className="conn-card-header">
                <div className="row" style={{ gap: 8 }}>
                  <h3 style={{ margin: 0 }}>TrainAsONE</h3>
                  <span className={`pill ${hasTrainAsOne ? "ok" : ""}`}>
                    {hasTrainAsOne ? "Connected (Calendar Feed)" : "Not configured"}
                  </span>
                </div>
                <button
                  type="button"
                  className="btn sm"
                  onClick={() => setOpenConn((cur) => (cur === "tao" ? null : "tao"))}
                >
                  {openConn === "tao" ? "Hide" : hasTrainAsOne ? "Configure" : "Connect"}
                </button>
              </div>
              {openConn === "tao" && (
              <>
              <p className="muted" style={{ margin: 0, fontSize: 13 }}>
                Pull upcoming TrainAsONE workouts into Blaze&apos;s Calendar, Dashboard, and watch using
                your personal <code>webcal://</code> / <code>.ics</code> calendar feed URL.
                TrainAsONE does not currently expose a public REST upload API, so this feed is
                pull-only.
              </p>
              <div className="field">
                <label>Calendar Feed URL (stored locally, owner-only 0600)</label>
                <input
                  type="password"
                  placeholder={
                    hasTrainAsOne
                      ? "•••••••••••••••• (paste to replace)"
                      : "webcal://beta.trainasone.com/calendar/..."
                  }
                  value={taoUrlInput}
                  onChange={(e) => setTaoUrlInput(e.target.value)}
                />
              </div>
              <label className="row" style={{ fontSize: 13 }}>
                <input
                  type="checkbox"
                  checked={settings.sync_trainasone_workouts !== false}
                  onChange={(e) =>
                    persistSettings({
                      ...settings,
                      sync_trainasone_workouts: e.target.checked,
                    })
                  }
                />
                Sync TrainAsONE planned workouts to watch
              </label>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <button
                  type="button"
                  className="btn primary"
                  disabled={taoBusy || !taoUrlInput.trim()}
                  onClick={async () => {
                    setTaoBusy(true);
                    setTaoConnStatus(null);
                    try {
                      await invoke("save_trainasone_url", { url: taoUrlInput.trim() });
                      setTaoUrlInput("");
                      setHasTrainAsOne(true);
                      const acc = await invoke<ProviderAccount>("test_trainasone_connection");
                      setTaoConnStatus({ kind: "ok", text: `Connected: ${acc.name}` });
                      showToast("ok", `TrainAsONE connected: ${acc.name}`);
                    } catch (e) {
                      const msg = String(e);
                      setTaoConnStatus({ kind: "err", text: msg });
                      showToast("err", msg);
                    } finally {
                      setTaoBusy(false);
                    }
                  }}
                >
                  {taoBusy ? "Testing..." : "Save & Test"}
                </button>
                <button
                  type="button"
                  className="btn"
                  disabled={!hasTrainAsOne || taoBusy}
                  onClick={async () => {
                    setTaoBusy(true);
                    setTaoConnStatus(null);
                    try {
                      const acc = await invoke<ProviderAccount>("test_trainasone_connection");
                      setTaoConnStatus({ kind: "ok", text: `Connected: ${acc.name}` });
                      showToast("ok", `TrainAsONE connected: ${acc.name}`);
                    } catch (e) {
                      const msg = String(e);
                      setTaoConnStatus({ kind: "err", text: msg });
                      showToast("err", msg);
                    } finally {
                      setTaoBusy(false);
                    }
                  }}
                >
                  Test Feed
                </button>
                {hasTrainAsOne && !confirmDisconnectTao && (
                  <button
                    type="button"
                    className="btn"
                    onClick={() => setConfirmDisconnectTao(true)}
                  >
                    Disconnect
                  </button>
                )}
                {hasTrainAsOne && confirmDisconnectTao && (
                  <>
                    <button
                      type="button"
                      className="btn"
                      style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                      onClick={async () => {
                        const removed = await invoke<number>("clear_trainasone_url", {
                          removeWorkouts: true,
                        });
                        setHasTrainAsOne(false);
                        setConfirmDisconnectTao(false);
                        setTaoConnStatus(null);
                        await refreshWorkouts();
                        showToast(
                          "ok",
                          `Disconnected TrainAsONE and removed ${removed} scheduled workout(s).`
                        );
                      }}
                    >
                      Disconnect &amp; Remove Workouts
                    </button>
                    <button
                      type="button"
                      className="btn"
                      onClick={async () => {
                        await invoke("clear_trainasone_url", { removeWorkouts: false });
                        setHasTrainAsOne(false);
                        setConfirmDisconnectTao(false);
                        setTaoConnStatus(null);
                        showToast("ok", "Disconnected TrainAsONE (kept scheduled workouts).");
                      }}
                    >
                      Keep Workouts
                    </button>
                    <button
                      type="button"
                      className="btn"
                      onClick={() => setConfirmDisconnectTao(false)}
                    >
                      Cancel
                    </button>
                  </>
                )}
              </div>
              {taoConnStatus && (
                <span
                  className={`pill ${taoConnStatus.kind === "ok" ? "ok" : "err"}`}
                  style={{ alignSelf: "flex-start" }}
                >
                  {taoConnStatus.kind === "ok" ? "✓ " : "✗ "}
                  {taoConnStatus.text}
                </span>
              )}
              </>
              )}
            </div>
            </>
            )}

            {settingsTab === "about" && (
              <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                <h3 style={{ margin: 0 }}>What&apos;s New in Blaze</h3>
                <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                  {changelogReleases.map((rel) => (
                    <div key={rel.version} style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                      <div className="row" style={{ justifyContent: "space-between", alignItems: "baseline" }}>
                        <strong style={{ fontSize: 14 }}>
                          {rel.version === "Unreleased" ? "Unreleased (main)" : `v${rel.version}`}
                        </strong>
                        {rel.date && (
                          <span className="muted" style={{ fontSize: 12 }}>
                            {rel.date}
                          </span>
                        )}
                      </div>
                      {rel.sections.map((sec) => (
                        <div key={sec.heading}>
                          <div className="muted" style={{ fontSize: 12, fontWeight: 600, marginBottom: 4 }}>
                            {sec.heading}
                          </div>
                          <ul style={{ margin: 0, paddingLeft: 18, fontSize: 13, lineHeight: 1.5 }}>
                            {sec.items.map((item, idx) => (
                              <li key={idx}>{item}</li>
                            ))}
                          </ul>
                        </div>
                      ))}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}
      </main>
      <CommandPalette
        open={cmdkOpen}
        items={commandItems}
        onClose={() => setCmdkOpen(false)}
      />
      {toast && (
        <div className={`banner toast-floating ${toast.kind}`} role="status">
          <span>{toast.text}</span>
          <button
            className="toast-close"
            onClick={() => setToast(null)}
            aria-label="Dismiss notification"
          >
            ×
          </button>
        </div>
      )}
    </div>
  );
}
