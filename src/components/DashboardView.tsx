import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Activity,
  ArrowDown,
  ArrowRight,
  ArrowUp,
  Calendar,
  CloudSun,
  Footprints,
  GripVertical,
  Navigation,
  RotateCcw,
  SlidersHorizontal,
  Watch,
} from "lucide-react";
import type {
  ActivitySummary,
  AggregateZoneDistribution,
  AppDashboardData,
  AppSettings,
  GearItem,
  PersonalRecordEntry,
  PersonalRecordsSummary,
  PlannedWorkout,
  PluginState,
  ScheduledPlanItem,
  StoredRouteSummary,
  WatchAppSummary,
  WatchWorkoutItem,
  WeatherForecastPayload,
  WellnessDay,
} from "../types";
import { buildRunningOutfit, formatTemp, formatWind } from "../utils/weatherWear";
import { computeDailyEnergySummary } from "../utils/calories";
import {
  formatDate,
  formatDistance,
  formatDurationMs,
  formatPace,
  formatStepEnd,
  localTodayIso,
} from "../utils/format";
import { addDays, computeProgramTotals, formatLongDayHeading } from "../utils/calendar";
import {
  computeTrainingLoadRamp,
  computeWeekComparison,
  DEFAULT_DASHBOARD_CARD_ORDER,
  DEFAULT_DASHBOARD_PREFS,
  extractWatchAppGlanceMetrics,
  findGridDropTarget,
  loadDashboardPrefs,
  moveCardId,
  reorderCardIds,
  resolveDashboardCardOrder,
  saveDashboardPrefs,
  selectUpcomingWorkouts,
  type CardRect,
  type DashboardPrefs,
} from "../utils/dashboard";
import { formatElevationShort } from "../utils/activityStats";
import { gearDisplayName, gearWearPercent, gearWearStatus } from "../utils/gear";
import { resolveAppIcon, resolveWidgetColor } from "./widgets/widgetPalette";
import { ZoneDistributionBars } from "./ZoneDistributionBars";
import { PersonalRecordsCard } from "./PersonalRecordsCard";

interface DashboardViewProps {
  activities: ActivitySummary[];
  watchWorkouts: WatchWorkoutItem[];
  watchApps: WatchAppSummary[];
  scheduledPlanItems?: ScheduledPlanItem[];
  wellnessDays?: WellnessDay[];
  gear: GearItem[];
  aggregateZones: AggregateZoneDistribution | null;
  personalRecords: PersonalRecordsSummary | null;
  settings: AppSettings;
  effectiveTheme: "dark" | "light";
  accentHex: string;
  weatherPlugin?: PluginState | null;
  onOpenWeather?: () => void;
  onOpenActivity: (activity: ActivitySummary) => void;
  onOpenPrRecord: (entry: PersonalRecordEntry) => void;
  onNavigate: (view: "calendar" | "workouts" | "routes" | "activities" | "gear") => void;
  onOpenWatchApp: (appId: string) => void;
}

function isRunningSport(sport: string): boolean {
  const s = sport.trim().toLowerCase();
  return s.includes("run") || s === "treadmill" || s === "track" || s === "street";
}

export function DashboardView({
  activities,
  watchWorkouts,
  watchApps,
  scheduledPlanItems = [],
  wellnessDays = [],
  gear,
  aggregateZones,
  personalRecords,
  settings,
  effectiveTheme,
  accentHex,
  weatherPlugin = null,
  onOpenWeather,
  onOpenActivity,
  onOpenPrRecord,
  onNavigate,
  onOpenWatchApp,
}: DashboardViewProps) {
  const todayIso = localTodayIso();
  const [prefs, setPrefs] = useState<DashboardPrefs>(() => loadDashboardPrefs());
  const [customizeOpen, setCustomizeOpen] = useState(false);
  const [planned, setPlanned] = useState<PlannedWorkout[]>([]);
  const [appDashboards, setAppDashboards] = useState<Record<string, AppDashboardData>>({});
  const [routes, setRoutes] = useState<StoredRouteSummary[]>([]);
  const [zoneMode, setZoneMode] = useState<"hr" | "pace">("hr");
  const [weatherForecast, setWeatherForecast] = useState<WeatherForecastPayload | null>(null);
  const [weatherLoading, setWeatherLoading] = useState(false);
  const [weatherError, setWeatherError] = useState<string | null>(null);
  const [dragState, setDragState] = useState<{
    id: string;
    label: string;
    x: number;
    y: number;
    placeholderHeight: number;
  } | null>(null);
  const [previewOrder, setPreviewOrder] = useState<string[] | null>(null);
  const previewOrderRef = useRef<string[] | null>(null);
  const lastPointRef = useRef<{ x: number; y: number } | null>(null);
  const lastSwapRef = useRef<{ targetId: string; time: number } | null>(null);

  useEffect(() => {
    if (!weatherPlugin?.enabled || !prefs.showWeather) {
      setWeatherForecast(null);
      setWeatherError(null);
      setWeatherLoading(false);
      return;
    }
    let cancelled = false;
    setWeatherLoading(true);
    setWeatherError(null);
    invoke<WeatherForecastPayload>("fetch_weather_forecast")
      .then((res) => {
        if (!cancelled) {
          setWeatherForecast(res);
          setWeatherLoading(false);
        }
      })
      .catch((e) => {
        if (!cancelled) {
          setWeatherForecast(null);
          setWeatherError(String(e));
          setWeatherLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [weatherPlugin, prefs.showWeather]);

  const updatePrefs = useCallback((next: DashboardPrefs) => {
    setPrefs(next);
    saveDashboardPrefs(next);
  }, []);

  const weekStats = useMemo(
    () =>
      computeWeekComparison(
        activities,
        todayIso,
        settings.week_starts_on === "sunday" ? "sunday" : "monday"
      ),
    [activities, todayIso, settings.week_starts_on]
  );

  const loadRamp = useMemo(
    () => computeTrainingLoadRamp(activities, todayIso),
    [activities, todayIso]
  );

  const energySummary = useMemo(
    () =>
      computeDailyEnergySummary({
        todayIso,
        activities,
        wellnessDays,
        athlete: settings.athlete,
      }),
    [todayIso, activities, wellnessDays, settings.athlete]
  );

  // Load cached planned workouts covering this week + next 3 weeks (offline-first).
  useEffect(() => {
    let cancelled = false;
    invoke<PlannedWorkout[]>("list_calendar_planned_workouts", {
      oldest: weekStats.weekStart,
      newest: addDays(todayIso, 21),
    })
      .then((rows) => {
        if (!cancelled) setPlanned(rows);
      })
      .catch(() => {
        if (!cancelled) setPlanned([]);
      });
    return () => {
      cancelled = true;
    };
  }, [weekStats.weekStart, todayIso, watchWorkouts.length]);

  const enabledApps = useMemo(() => {
    const idSet = new Set(prefs.enabledWatchAppIds);
    return watchApps.filter((a) => idSet.has(a.app_id));
  }, [watchApps, prefs.enabledWatchAppIds]);

  // Lazily fetch dashboard data only for Watch Insights apps pinned by the user.
  useEffect(() => {
    if (enabledApps.length === 0) return;
    let cancelled = false;
    for (const app of enabledApps) {
      if (appDashboards[app.app_id]) continue;
      invoke<AppDashboardData>("get_app_dashboard", {
        appId: app.app_id,
        daysBack: 30,
      })
        .then((d) => {
          if (!cancelled) {
            setAppDashboards((prev) => ({ ...prev, [app.app_id]: d }));
          }
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [enabledApps, appDashboards]);

  // Lazily fetch synced routes only when the Routes card is enabled.
  useEffect(() => {
    if (!prefs.showRoutes) return;
    let cancelled = false;
    invoke<StoredRouteSummary[]>("list_routes")
      .then((rows) => {
        if (!cancelled) setRoutes(rows);
      })
      .catch(() => {
        if (!cancelled) setRoutes([]);
      });
    return () => {
      cancelled = true;
    };
  }, [prefs.showRoutes]);

  const upcomingData = useMemo(
    () => selectUpcomingWorkouts(planned, watchWorkouts, todayIso, 3),
    [planned, watchWorkouts, todayIso]
  );

  const upcomingPlanItems = useMemo(
    () =>
      scheduledPlanItems
        .filter((sp) => sp.scheduled_date >= todayIso)
        .slice(0, 3),
    [scheduledPlanItems, todayIso]
  );

  const plannedDaySet = useMemo(() => {
    const s = new Set<string>();
    for (const p of planned) {
      if (p.date) s.add(p.date);
    }
    for (const w of watchWorkouts) {
      if (w.scheduled_date) s.add(w.scheduled_date);
    }
    for (const sp of scheduledPlanItems) {
      if (sp.scheduled_date) s.add(sp.scheduled_date);
    }
    return s;
  }, [planned, watchWorkouts, scheduledPlanItems]);

  const recentActivities = useMemo(() => activities.slice(0, 5), [activities]);

  const activeGear = useMemo(() => {
    return gear
      .filter((g) => !g.retired)
      .sort((a, b) => {
        const pa = a.max_distance_m ? a.total_distance_m / a.max_distance_m : 0;
        const pb = b.max_distance_m ? b.total_distance_m / b.max_distance_m : 0;
        return pb - pa;
      })
      .slice(0, 4);
  }, [gear]);

  const syncedRoutes = useMemo(() => routes.filter((r) => r.sync_to_watch), [routes]);

  const toggleWatchApp = (appId: string) => {
    const exists = prefs.enabledWatchAppIds.includes(appId);
    const nextIds = exists
      ? prefs.enabledWatchAppIds.filter((id) => id !== appId)
      : [...prefs.enabledWatchAppIds, appId];
    updatePrefs({ ...prefs, enabledWatchAppIds: nextIds });
  };

  const showWeatherCard = Boolean(weatherPlugin?.enabled && prefs.showWeather);

  const visibleIds: string[] = [];
  if (showWeatherCard) visibleIds.push("weather");
  if (prefs.showEnergyBalance && energySummary) visibleIds.push("energy");
  if (prefs.showThisWeek) visibleIds.push("thisWeek");
  if (prefs.showUpcomingWorkout) visibleIds.push("upcoming");
  if (prefs.showRecentActivities) visibleIds.push("recent");
  if (prefs.showPersonalRecords) visibleIds.push("prs");
  if (prefs.showGear) visibleIds.push("gear");
  for (const app of enabledApps) visibleIds.push(`app:${app.app_id}`);
  if (prefs.showZones) visibleIds.push("zones");
  if (prefs.showRoutes) visibleIds.push("routes");

  const orderedIds = resolveDashboardCardOrder(prefs.cardOrder, visibleIds);
  const anyCardVisible = orderedIds.length > 0;

  const commitVisibleOrder = useCallback(
    (nextVisibleOrder: string[]) => {
      const visibleSet = new Set(nextVisibleOrder);
      const nextFull: string[] = [];
      let cursor = 0;
      for (const id of prefs.cardOrder) {
        if (visibleSet.has(id)) {
          if (cursor < nextVisibleOrder.length) {
            nextFull.push(nextVisibleOrder[cursor++]);
          }
        } else if (!nextFull.includes(id)) {
          nextFull.push(id);
        }
      }
      while (cursor < nextVisibleOrder.length) {
        const id = nextVisibleOrder[cursor++];
        if (!nextFull.includes(id)) nextFull.push(id);
      }
      updatePrefs({ ...prefs, cardOrder: nextFull });
    },
    [prefs, updatePrefs]
  );

  const activeDragId = dragState?.id ?? null;

  useEffect(() => {
    if (!activeDragId) return;
    const prevUserSelect = document.body.style.userSelect;
    const prevCursor = document.body.style.cursor;
    document.body.style.userSelect = "none";
    document.body.style.cursor = "grabbing";

    const clearDrag = () => {
      previewOrderRef.current = null;
      lastPointRef.current = null;
      lastSwapRef.current = null;
      setPreviewOrder(null);
      setDragState(null);
    };

    const onMove = (e: PointerEvent) => {
      setDragState((cur) => (cur ? { ...cur, x: e.clientX, y: e.clientY } : null));
      const last = lastPointRef.current;
      if (!last) {
        lastPointRef.current = { x: e.clientX, y: e.clientY };
        return;
      }
      const dx = e.clientX - last.x;
      const dy = e.clientY - last.y;
      if (Math.hypot(dx, dy) < 4) return;
      lastPointRef.current = { x: e.clientX, y: e.clientY };

      const curOrder = previewOrderRef.current ?? orderedIds;
      const nodes = document.querySelectorAll<HTMLElement>("[data-dash-card-id]");
      const rects: CardRect[] = [];
      nodes.forEach((node) => {
        const id = node.dataset.dashCardId;
        if (!id) return;
        const r = node.getBoundingClientRect();
        rects.push({
          id,
          left: r.left,
          top: r.top,
          right: r.right,
          bottom: r.bottom,
          width: r.width,
          height: r.height,
        });
      });

      const targetId = findGridDropTarget({
        order: curOrder,
        dragId: activeDragId,
        rects,
        pointerX: e.clientX,
        pointerY: e.clientY,
        dx,
        dy,
      });
      if (!targetId) return;

      const now = Date.now();
      const lastSwap = lastSwapRef.current;
      if (lastSwap && lastSwap.targetId === targetId && now - lastSwap.time < 150) {
        return;
      }
      const nextOrder = reorderCardIds(curOrder, activeDragId, targetId);
      if (nextOrder.join(",") === curOrder.join(",")) return;
      lastSwapRef.current = { targetId, time: now };
      previewOrderRef.current = nextOrder;
      setPreviewOrder(nextOrder);
    };

    const onUp = () => {
      const finalOrder = previewOrderRef.current;
      if (finalOrder && finalOrder.join(",") !== orderedIds.join(",")) {
        commitVisibleOrder(finalOrder);
      }
      clearDrag();
    };

    const onCancel = () => {
      clearDrag();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") clearDrag();
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onCancel);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      document.body.style.userSelect = prevUserSelect;
      document.body.style.cursor = prevCursor;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onCancel);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [activeDragId, orderedIds, commitVisibleOrder]);

  const featuredWorkout = upcomingData.today[0] ?? upcomingData.upcoming[0] ?? null;
  const moreUpcoming = upcomingData.today[0]
    ? upcomingData.upcoming.slice(0, 2)
    : upcomingData.upcoming.slice(1, 3);

  const maxDayDist = Math.max(1, ...weekStats.days.map((d) => d.distanceM));

  const cardMap: Record<string, { label: string; wide?: boolean; render: () => ReactNode }> = {};

  if (showWeatherCard) {
    cardMap.weather = {
      label: "Run Weather",
      render: () => {
        const cfg = weatherPlugin?.config ?? {};
        const thermalOffsetC = typeof cfg.thermal_offset_c === "number" ? cfg.thermal_offset_c : 0;
        const effortOffsetC = typeof cfg.effort_offset_c === "number" ? cfg.effort_offset_c : 0;
        const cur = weatherForecast?.current ?? null;
        const outfit = cur ? buildRunningOutfit(cur, thermalOffsetC, effortOffsetC) : null;
        return (
          <>
            <div className="dash-card-head">
              <div className="row" style={{ gap: 8 }}>
                <CloudSun size={15} style={{ color: "var(--accent)" }} />
                <h3 style={{ margin: 0 }}>Run Weather</h3>
              </div>
              {onOpenWeather && (
                <button type="button" className="dash-section-link" onClick={onOpenWeather}>
                  Full Forecast <ArrowRight size={12} />
                </button>
              )}
            </div>
            {cur && outfit ? (
              <>
                <div className="weather-mini-metrics tabular">
                  <strong style={{ fontSize: 22 }}>{formatTemp(cur.temp_c, settings.units)}</strong>
                  <span className="muted" style={{ fontSize: 12.5 }}>
                    Feels {formatTemp(cur.feels_c, settings.units)} · {formatWind(cur.wind_kmh, settings.units)} · {cur.condition}
                  </span>
                </div>
                <div className="weather-outfit-chips">
                  {outfit.items.slice(0, 4).map((item) => (
                    <span key={`${item.kind}-${item.slot}`} className="weather-outfit-chip">
                      {item.item}
                    </span>
                  ))}
                </div>
              </>
            ) : weatherLoading ? (
              <div className="muted" style={{ fontSize: 12.5 }}>
                Loading forecast...
              </div>
            ) : (
              <div className="muted" style={{ fontSize: 12.5 }}>
                {weatherError
                  ? "Could not load forecast right now. Open Weather to check your source."
                  : "Open Weather to finish setup."}
              </div>
            )}
          </>
        );
      },
    };
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="page-header">
        <div>
          <h2>Dashboard</h2>
          <p>{formatLongDayHeading(todayIso)} · At-a-glance training overview</p>
        </div>
        <button
          type="button"
          className={`btn ${customizeOpen ? "primary" : ""}`}
          onClick={() => setCustomizeOpen((o) => !o)}
        >
          <SlidersHorizontal size={14} /> Customize
        </button>
      </div>

      {customizeOpen && (
        <div className="card dash-customize-panel">
          <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap" }}>
            <strong style={{ fontSize: 13 }}>Customize Dashboard</strong>
            <button
              type="button"
              className="btn sm"
              onClick={() =>
                updatePrefs({
                  ...DEFAULT_DASHBOARD_PREFS,
                  enabledWatchAppIds: [],
                  cardOrder: [...DEFAULT_DASHBOARD_CARD_ORDER],
                })
              }
            >
              <RotateCcw size={12} /> Reset defaults
            </button>
          </div>
          <div className="muted" style={{ fontSize: 12 }}>
            Drag cards using the grip handle or click the arrows to change their order.
          </div>
          <div>
            <div className="muted" style={{ fontSize: 11, fontWeight: 600, marginBottom: 6 }}>
              CORE &amp; OPTIONAL CARDS
            </div>
            <div className="dash-customize-grid">
              {(
                [
                  ...(weatherPlugin?.enabled ? ([["showWeather", "Run Weather"]] as const) : []),
                  ["showThisWeek", "This Week Snapshot"],
                  ["showUpcomingWorkout", "Today & Upcoming Workouts"],
                  ["showRecentActivities", "Recent Activities"],
                  ["showPersonalRecords", "Personal Records & Best Efforts"],
                  ["showZones", "Training Zones (30d)"],
                  ["showGear", "Active Gear Mileage"],
                  ["showRoutes", "Synced Routes"],
                  ["showEnergyBalance", "Daily Energy & TDEE"],
                ] as const
              ).map(([key, label]) => (
                <label key={key} className="dash-check-label">
                  <input
                    type="checkbox"
                    checked={prefs[key]}
                    onChange={(e) => updatePrefs({ ...prefs, [key]: e.target.checked })}
                  />
                  <span>{label}</span>
                </label>
              ))}
            </div>
          </div>
          <div>
            <div className="muted" style={{ fontSize: 11, fontWeight: 600, marginBottom: 6 }}>
              WATCH INSIGHTS TILES
            </div>
            {watchApps.length === 0 ? (
              <div className="muted" style={{ fontSize: 12 }}>
                Sync a companion app (like Mend or Stretching) to pin its metrics here.
              </div>
            ) : (
              <div className="dash-customize-grid">
                {watchApps.map((app) => (
                  <label key={app.app_id} className="dash-check-label">
                    <input
                      type="checkbox"
                      checked={prefs.enabledWatchAppIds.includes(app.app_id)}
                      onChange={() => toggleWatchApp(app.app_id)}
                    />
                    <span>{app.name}</span>
                  </label>
                ))}
              </div>
            )}
          </div>
        </div>
      )}

      {!anyCardVisible ? (
        <div className="card empty-state">
          <strong>Your dashboard is empty</strong>
          <p className="muted">Choose the cards and Watch Insights tiles you want to see.</p>
          <button
            type="button"
            className="btn primary sm"
            onClick={() => setCustomizeOpen(true)}
          >
            <SlidersHorizontal size={13} /> Customize Dashboard
          </button>
        </div>
      ) : (
        <div className="dash-grid">
          {(() => {
            if (prefs.showEnergyBalance && energySummary) {
              cardMap.energy = {
                label: "Daily Energy & TDEE",
                render: () => (
                  <>
              <div className="dash-card-head">
                <div className="row" style={{ gap: 8 }}>
                  <h3 style={{ margin: 0 }}>Daily Energy &amp; TDEE</h3>
                  <span className="pill">
                    {energySummary.weightSource === "wellness" ? "Wellness wt" : "Profile wt"}
                  </span>
                </div>
                <span className="muted tabular" style={{ fontSize: 12 }}>
                  7d avg {energySummary.avg7dTdeeKcal.toLocaleString()} kcal
                </span>
              </div>
              <div className="kpi-grid tabular" style={{ gridTemplateColumns: "repeat(3, minmax(0, 1fr))" }}>
                <div className="kpi">
                  <label>Today&apos;s TDEE</label>
                  <strong>{energySummary.tdeeKcal.toLocaleString()} kcal</strong>
                </div>
                <div className="kpi">
                  <label>Baseline</label>
                  <strong>{energySummary.baselineKcal.toLocaleString()} kcal</strong>
                </div>
                <div className="kpi">
                  <label>Activity Burn</label>
                  <strong>
                    {energySummary.activityEstimated && energySummary.activityKcal > 0 ? "~" : ""}
                    {energySummary.activityKcal.toLocaleString()} kcal
                  </strong>
                </div>
              </div>
              <div className="row between" style={{ fontSize: 12 }}>
                {energySummary.intakeKcal !== null ? (
                  <>
                    <span className="muted tabular">
                      Intake: <strong>{energySummary.intakeKcal.toLocaleString()} kcal</strong>
                    </span>
                    <span
                      className={`pill tabular ${
                        (energySummary.netBalanceKcal ?? 0) >= 0 ? "ok" : "warn"
                      }`}
                    >
                      {(energySummary.netBalanceKcal ?? 0) >= 0 ? "+" : ""}
                      {(energySummary.netBalanceKcal ?? 0).toLocaleString()} kcal net
                    </span>
                  </>
                ) : (
                  <span className="muted">
                    Log nutrition in Wellness to see daily energy balance.
                  </span>
                )}
              </div>
                  </>
                ),
              };
            }

            if (prefs.showThisWeek) {
              cardMap.thisWeek = {
                label: "This Week",
                wide: true,
                render: () => (
                  <>
              <div className="dash-card-head">
                <div className="row" style={{ gap: 8 }}>
                  <h3 style={{ margin: 0 }}>This Week</h3>
                  {weekStats.distanceDeltaPct !== null && (
                    <span
                      className={`pill ${
                        weekStats.distanceDeltaPct >= 0 ? "ok" : "warn"
                      }`}
                    >
                      {weekStats.distanceDeltaPct >= 0 ? "▲" : "▼"}{" "}
                      {Math.abs(weekStats.distanceDeltaPct)}% vs last wk
                    </span>
                  )}
                </div>
                <button
                  type="button"
                  className="dash-section-link"
                  onClick={() => onNavigate("calendar")}
                >
                  Calendar <ArrowRight size={13} />
                </button>
              </div>
              <div className="kpi-grid tabular">
                <div className="kpi">
                  <label>Distance</label>
                  <strong>{formatDistance(weekStats.thisWeek.distanceM, settings.units)}</strong>
                </div>
                <div className="kpi">
                  <label>Moving Time</label>
                  <strong>{formatDurationMs(weekStats.thisWeek.durationMs)}</strong>
                </div>
                <div className="kpi">
                  <label>Activities</label>
                  <strong>{weekStats.thisWeek.count}</strong>
                </div>
                <div className="kpi">
                  <label>Weekly Vert</label>
                  <strong>
                    +{formatElevationShort(weekStats.thisWeek.ascentM, settings.units)}
                  </strong>
                  {weekStats.ascentDeltaPct !== null && (
                    <span
                      className="muted tabular"
                      style={{ fontSize: 11, display: "block", marginTop: 2 }}
                    >
                      {weekStats.ascentDeltaPct >= 0 ? "+" : ""}
                      {weekStats.ascentDeltaPct}% vs last wk
                    </span>
                  )}
                </div>
              </div>
              {(loadRamp.distRampPct !== null || loadRamp.vertRampPct !== null) && (
                <div
                  className="row between"
                  style={{
                    flexWrap: "wrap",
                    gap: 8,
                    padding: "8px 10px",
                    borderRadius: 8,
                    background: "var(--surface-2)",
                    border: "1px solid var(--border)",
                    fontSize: 12,
                  }}
                >
                  <span className="muted">7d vs 28d avg</span>
                  <div className="row tabular" style={{ gap: 8, flexWrap: "wrap" }}>
                    {loadRamp.distRampPct !== null && (
                      <span>
                        Dist{" "}
                        <strong>
                          {loadRamp.distRampPct >= 0 ? "+" : ""}
                          {loadRamp.distRampPct}%
                        </strong>
                      </span>
                    )}
                    {loadRamp.vertRampPct !== null && (
                      <span>
                        Vert{" "}
                        <strong>
                          {loadRamp.vertRampPct >= 0 ? "+" : ""}
                          {loadRamp.vertRampPct}%
                        </strong>
                      </span>
                    )}
                    <span
                      className={`pill ${
                        loadRamp.status === "high"
                          ? "err"
                          : loadRamp.status === "moderate"
                          ? "warn"
                          : "ok"
                      }`}
                    >
                      {loadRamp.status === "high"
                        ? "High Ramp"
                        : loadRamp.status === "moderate"
                        ? "Building"
                        : "Steady"}
                    </span>
                  </div>
                </div>
              )}
              <div className="dash-week-strip">
                {weekStats.days.map((d) => {
                  const pct =
                    d.distanceM > 0
                      ? Math.max(18, Math.round((d.distanceM / maxDayDist) * 100))
                      : 0;
                  const hasPlanned = plannedDaySet.has(d.dayIso);
                  return (
                    <button
                      key={d.dayIso}
                      type="button"
                      className={`dash-day-cell ${d.isToday ? "today" : ""}`}
                      onClick={() => onNavigate("calendar")}
                      title={`${d.dayIso}${
                        d.count > 0
                          ? ` · ${formatDistance(d.distanceM, settings.units)}`
                          : hasPlanned
                          ? " · Workout scheduled"
                          : ""
                      }`}
                    >
                      <span className="dash-day-label">{d.shortLabel}</span>
                      <div className="dash-day-bar-track">
                        {pct > 0 && (
                          <div
                            className="dash-day-bar-fill"
                            style={{ height: `${pct}%`, background: accentHex }}
                          />
                        )}
                      </div>
                      <span className="dash-day-value tabular">
                        {d.count > 0
                          ? (
                              settings.units === "mi"
                                ? d.distanceM / 1609.344
                                : d.distanceM / 1000
                            ).toFixed(1)
                          : "-"}
                      </span>
                      <span
                        className="dash-day-dot"
                        style={{ opacity: hasPlanned ? 1 : 0, background: accentHex }}
                      />
                    </button>
                  );
                })}
              </div>
                  </>
                ),
              };
            }

            if (prefs.showUpcomingWorkout) {
              cardMap.upcoming = {
                label: "Today & Upcoming",
                render: () => (
                  <>
              <div className="dash-card-head">
                <h3 style={{ margin: 0 }}>Today &amp; Upcoming</h3>
                <div className="row" style={{ gap: 10 }}>
                  <button
                    type="button"
                    className="dash-section-link"
                    onClick={() => onNavigate("workouts")}
                  >
                    Workouts <ArrowRight size={13} />
                  </button>
                </div>
              </div>
              {!featuredWorkout && upcomingPlanItems.length === 0 ? (
                <div className="muted" style={{ fontSize: 13 }}>
                  No upcoming scheduled workouts cached yet. Connect Intervals.icu or sync your
                  watch to populate your plan.
                </div>
              ) : (
                <>
                  {!featuredWorkout && upcomingPlanItems.length > 0 && (
                    <div className="list" style={{ gap: 6 }}>
                      {upcomingPlanItems.map((sp) => (
                        <div key={sp.id} className="dash-compact-row">
                          <span className="pill accent tabular">{sp.scheduled_date}</span>
                          <strong style={{ fontSize: 13 }}>{sp.title}</strong>
                          <span className="muted" style={{ fontSize: 12 }}>
                            {sp.subtitle || (sp.kind === "route" ? "Route" : "Routine")}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                  {featuredWorkout && (() => {
                    const totals = computeProgramTotals(featuredWorkout.program);
                    const isToday = featuredWorkout.date === todayIso;
                    return (
                      <div className="dash-featured-workout">
                        <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                          <span className={`pill ${isToday ? "accent" : ""}`}>
                            <Calendar size={11} />
                            {isToday ? "Today" : featuredWorkout.date}
                          </span>
                          <div className="row" style={{ gap: 6 }}>
                            <span className="pill">{featuredWorkout.sport}</span>
                            {featuredWorkout.onWatch && (
                              <span className="pill ok">
                                <Watch size={11} /> On Watch
                              </span>
                            )}
                          </div>
                        </div>
                        <strong style={{ fontSize: 16 }}>{featuredWorkout.name}</strong>
                        <div className="muted tabular" style={{ fontSize: 12 }}>
                          {totals.timeMs > 0
                            ? formatDurationMs(totals.timeMs)
                            : totals.distM > 0
                            ? formatDistance(totals.distM, settings.units)
                            : `${featuredWorkout.program.steps.length} step(s)`}
                          {totals.timeMs > 0 && totals.distM > 0
                            ? ` · ${formatDistance(totals.distM, settings.units)}`
                            : ""}
                        </div>
                        {featuredWorkout.program.steps.length > 0 && (
                          <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                            {featuredWorkout.program.steps.slice(0, 3).map((st, i) => (
                              <span key={i} className="pill" style={{ fontWeight: 500 }}>
                                {st.intensity}: {formatStepEnd(st.end, settings.units)}
                              </span>
                            ))}
                            {featuredWorkout.program.steps.length > 3 && (
                              <span className="muted" style={{ fontSize: 11 }}>
                                +{featuredWorkout.program.steps.length - 3} more
                              </span>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })()}
                  {moreUpcoming.length > 0 && (
                    <div className="dash-mini-list">
                      {moreUpcoming.map((w) => (
                        <div key={w.id} className="dash-mini-row">
                          <div style={{ minWidth: 0 }}>
                            <div className="dash-truncate" style={{ fontSize: 13, fontWeight: 600 }}>
                              {w.name}
                            </div>
                            <div className="muted" style={{ fontSize: 11 }}>
                              {w.date} · {w.sport}
                            </div>
                          </div>
                          {w.onWatch && (
                            <span className="pill ok" style={{ flexShrink: 0 }}>
                              On Watch
                            </span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </>
              )}
                  </>
                ),
              };
            }

            if (prefs.showRecentActivities) {
              cardMap.recent = {
                label: "Recent Activities",
                render: () => (
                  <>
              <div className="dash-card-head">
                <h3 style={{ margin: 0 }}>Recent Activities</h3>
                <button
                  type="button"
                  className="dash-section-link"
                  onClick={() => onNavigate("activities")}
                >
                  All Activities <ArrowRight size={13} />
                </button>
              </div>
              {recentActivities.length === 0 ? (
                <div className="muted" style={{ fontSize: 13 }}>
                  No archived activities yet. Sync your watch or import a FIT/TCX/GPX file.
                </div>
              ) : (
                <div className="dash-mini-list">
                  {recentActivities.map((act) => (
                    <button
                      key={act.id}
                      type="button"
                      className="dash-activity-row"
                      onClick={() => onOpenActivity(act)}
                    >
                      <div style={{ minWidth: 0, textAlign: "left" }}>
                        <div className="dash-truncate" style={{ fontSize: 13, fontWeight: 600 }}>
                          {act.name}
                        </div>
                        <div className="muted" style={{ fontSize: 11 }}>
                          {formatDate(act.started_at)} · {act.sport}
                          {act.avg_hr ? ` · ${act.avg_hr} bpm` : ""}
                        </div>
                      </div>
                      <div className="tabular" style={{ textAlign: "right", flexShrink: 0 }}>
                        <div style={{ fontSize: 13, fontWeight: 600 }}>
                          {formatDistance(act.distance_m, settings.units)}
                        </div>
                        <div className="muted" style={{ fontSize: 11 }}>
                          {formatDurationMs(act.duration_ms)}
                          {isRunningSport(act.sport) && act.avg_speed_mps
                            ? ` · ${formatPace(act.avg_speed_mps, settings.units)}`
                            : ""}
                        </div>
                      </div>
                    </button>
                  ))}
                </div>
              )}
                  </>
                ),
              };
            }

            if (prefs.showPersonalRecords) {
              cardMap.prs = {
                label: "Personal Records",
                wide: true,
                render: () => (
                  <>
              <div className="dash-card-head">
                <h3 style={{ margin: 0 }}>Personal Records</h3>
                <button
                  type="button"
                  className="dash-section-link"
                  onClick={() => onNavigate("activities")}
                >
                  All Activities <ArrowRight size={13} />
                </button>
              </div>
              <PersonalRecordsCard
                records={personalRecords}
                units={settings.units}
                compact
                onOpenRecord={onOpenPrRecord}
              />
                  </>
                ),
              };
            }

            if (prefs.showGear) {
              cardMap.gear = {
                label: "Active Gear",
                render: () => (
                  <>
              <div className="dash-card-head">
                <div className="row" style={{ gap: 8 }}>
                  <Footprints size={15} className="muted" />
                  <h3 style={{ margin: 0 }}>Active Gear</h3>
                </div>
                <button
                  type="button"
                  className="dash-section-link"
                  onClick={() => onNavigate("gear")}
                >
                  Gear <ArrowRight size={13} />
                </button>
              </div>
              {activeGear.length === 0 ? (
                <div className="muted" style={{ fontSize: 13 }}>
                  No active gear yet. Add your running shoes or bike to track wear.
                </div>
              ) : (
                <div className="dash-mini-list">
                  {activeGear.map((g) => {
                    const rawPct = gearWearPercent(g.total_distance_m, g.max_distance_m);
                    const wearStatus = gearWearStatus(g.total_distance_m, g.max_distance_m);
                    const pct = rawPct !== null ? Math.min(100, Math.round(rawPct)) : null;
                    return (
                      <div key={g.id} style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                        <div className="row" style={{ justifyContent: "space-between", fontSize: 13 }}>
                          <span className="dash-truncate" style={{ fontWeight: 600 }}>
                            {gearDisplayName(g)}
                          </span>
                          <span className="muted tabular" style={{ fontSize: 12, flexShrink: 0 }}>
                            {formatDistance(g.total_distance_m, settings.units)}
                            {g.max_distance_m
                              ? ` / ${formatDistance(g.max_distance_m, settings.units)}`
                              : ""}
                          </span>
                        </div>
                        {pct !== null && (
                          <div className="sync-progress-bar">
                            <div
                              className="sync-progress-fill"
                              style={{
                                width: `${pct}%`,
                                background:
                                  wearStatus === "due"
                                    ? "#ef4444"
                                    : wearStatus === "warn"
                                    ? "#f59e0b"
                                    : accentHex,
                              }}
                            />
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
                  </>
                ),
              };
            }

            for (const app of enabledApps) {
              cardMap[`app:${app.app_id}`] = {
                label: app.name,
                render: () => {
                  const Icon = resolveAppIcon(app.icon);
                  const appAccent = resolveWidgetColor(app.accent, effectiveTheme, accentHex, 0);
                  const dash = appDashboards[app.app_id];
                  const metrics = dash
                    ? extractWatchAppGlanceMetrics(dash, effectiveTheme, accentHex, 4)
                    : [];
                  return (
                    <>
                <div className="dash-card-head">
                  <div className="row" style={{ gap: 8, minWidth: 0 }}>
                    <Icon size={16} style={{ color: appAccent, flexShrink: 0 }} />
                    <h3 className="dash-truncate" style={{ margin: 0 }}>
                      {app.name}
                    </h3>
                    {app.latest_day && (
                      <span className="pill" style={{ flexShrink: 0 }}>
                        {app.latest_day}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="dash-section-link"
                    onClick={() => onOpenWatchApp(app.app_id)}
                  >
                    Open <ArrowRight size={13} />
                  </button>
                </div>
                {!dash ? (
                  <div className="muted" style={{ fontSize: 12 }}>
                    Loading latest metrics...
                  </div>
                ) : (
                  <div className="dash-kpi-mini-grid tabular">
                    {metrics.map((m, idx) => (
                      <div key={`${m.label}-${idx}`} className="kpi">
                        <label>{m.label}</label>
                        <strong style={{ color: m.color, fontSize: 18 }}>{m.value}</strong>
                      </div>
                    ))}
                  </div>
                )}
                    </>
                  );
                },
              };
            }

            if (prefs.showZones) {
              cardMap.zones = {
                label: "Training Zones (30d)",
                render: () => (
                  <>
              <div className="dash-card-head">
                <div className="row" style={{ gap: 8 }}>
                  <Activity size={15} className="muted" />
                  <h3 style={{ margin: 0 }}>Training Zones (30d)</h3>
                </div>
                <div className="tabs">
                  <button
                    type="button"
                    className={`tab ${zoneMode === "hr" ? "active" : ""}`}
                    onClick={() => setZoneMode("hr")}
                  >
                    HR
                  </button>
                  <button
                    type="button"
                    className={`tab ${zoneMode === "pace" ? "active" : ""}`}
                    onClick={() => setZoneMode("pace")}
                  >
                    Pace
                  </button>
                </div>
              </div>
              {aggregateZones ? (
                <ZoneDistributionBars
                  mode={zoneMode}
                  seconds={
                    zoneMode === "hr" ? aggregateZones.hr_seconds : aggregateZones.pace_seconds
                  }
                  zones={settings.zones}
                  units={settings.units}
                />
              ) : (
                <div className="muted" style={{ fontSize: 13 }}>
                  No zone data yet. Sync activities with HR or GPS pace.
                </div>
              )}
              <button
                type="button"
                className="dash-section-link"
                style={{ alignSelf: "flex-end" }}
                onClick={() => onNavigate("activities")}
              >
                Explore Activities <ArrowRight size={13} />
              </button>
                  </>
                ),
              };
            }

            if (prefs.showRoutes) {
              cardMap.routes = {
                label: "Synced Routes",
                render: () => (
                  <>
              <div className="dash-card-head">
                <div className="row" style={{ gap: 8 }}>
                  <Navigation size={15} className="muted" />
                  <h3 style={{ margin: 0 }}>Synced Routes</h3>
                  <span className="pill">{syncedRoutes.length}</span>
                </div>
                <button
                  type="button"
                  className="dash-section-link"
                  onClick={() => onNavigate("routes")}
                >
                  Routes <ArrowRight size={13} />
                </button>
              </div>
              {syncedRoutes.length === 0 ? (
                <div className="muted" style={{ fontSize: 13 }}>
                  No routes marked to sync to your watch yet.
                </div>
              ) : (
                <div className="dash-mini-list">
                  {syncedRoutes.slice(0, 4).map((r) => (
                    <div key={r.id} className="dash-mini-row">
                      <span className="dash-truncate" style={{ fontSize: 13, fontWeight: 600 }}>
                        {r.name}
                      </span>
                      <span className="muted tabular" style={{ fontSize: 12, flexShrink: 0 }}>
                        {formatDistance(r.distance_m, settings.units)}
                      </span>
                    </div>
                  ))}
                </div>
              )}
                  </>
                ),
              };
            }

            const displayOrder = previewOrder ?? orderedIds;

            return displayOrder.map((id, idx) => {
              const entry = cardMap[id];
              if (!entry) return null;
              const isDragging = dragState?.id === id;

              if (isDragging) {
                return (
                  <section
                    key={id}
                    data-dash-card-id={id}
                    className={[
                      "card",
                      "dash-card",
                      "dash-drop-zone",
                      entry.wide ? "dash-card-wide" : "",
                    ]
                      .filter(Boolean)
                      .join(" ")}
                    style={{ minHeight: dragState.placeholderHeight }}
                    aria-label={`Drop zone for ${entry.label}`}
                  >
                    <span className="dash-drop-zone-label">
                      <GripVertical size={13} /> Drop &ldquo;{entry.label}&rdquo; here
                    </span>
                  </section>
                );
              }

              return (
                <section
                  key={id}
                  data-dash-card-id={id}
                  className={[
                    "card",
                    "dash-card",
                    entry.wide ? "dash-card-wide" : "",
                    customizeOpen ? "dash-card-customizing" : "",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                >
                  {customizeOpen && (
                    <div
                      className="dash-reorder-bar"
                      onPointerDown={(e) => {
                        if (e.button !== 0) return;
                        e.preventDefault();
                        const cardEl = e.currentTarget.closest<HTMLElement>("[data-dash-card-id]");
                        const rect = cardEl?.getBoundingClientRect();
                        const placeholderHeight = rect
                          ? Math.max(110, Math.min(240, Math.round(rect.height)))
                          : 140;
                        const initialOrder = [...orderedIds];
                        previewOrderRef.current = initialOrder;
                        lastPointRef.current = { x: e.clientX, y: e.clientY };
                        lastSwapRef.current = null;
                        setPreviewOrder(initialOrder);
                        setDragState({
                          id,
                          label: entry.label,
                          x: e.clientX,
                          y: e.clientY,
                          placeholderHeight,
                        });
                      }}
                    >
                      <span className="dash-drag-handle" aria-label="Drag to reorder">
                        <GripVertical size={14} /> Drag
                      </span>
                      <div className="row" style={{ gap: 4 }}>
                        <button
                          type="button"
                          className="btn sm"
                          style={{ padding: "3px 6px" }}
                          aria-label="Move earlier"
                          disabled={idx === 0}
                          onPointerDown={(e) => e.stopPropagation()}
                          onClick={() => commitVisibleOrder(moveCardId(orderedIds, id, -1))}
                        >
                          <ArrowUp size={12} />
                        </button>
                        <button
                          type="button"
                          className="btn sm"
                          style={{ padding: "3px 6px" }}
                          aria-label="Move later"
                          disabled={idx === displayOrder.length - 1}
                          onPointerDown={(e) => e.stopPropagation()}
                          onClick={() => commitVisibleOrder(moveCardId(orderedIds, id, 1))}
                        >
                          <ArrowDown size={12} />
                        </button>
                      </div>
                    </div>
                  )}
                  {entry.render()}
                </section>
              );
            });
          })()}
        </div>
      )}
      {dragState && (
        <div
          className="dash-drag-ghost"
          style={{ left: dragState.x, top: dragState.y }}
          aria-hidden="true"
        >
          <GripVertical size={14} />
          <span>{dragState.label}</span>
        </div>
      )}
    </div>
  );
}
