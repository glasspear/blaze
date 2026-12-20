import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowRight,
  Calendar as CalendarIcon,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Clock,
  Mountain,
  RefreshCw,
  Watch,
  X,
} from "lucide-react";
import type {
  ActivitySummary,
  AppSettings,
  CalendarAppBadge,
  PlannedWorkout,
  WatchAppSummary,
  WatchWorkoutItem,
  WorkoutProgram,
} from "../types";
import {
  formatDate,
  formatDistance,
  formatDurationMs,
  formatPace,
  formatStepEnd,
  formatStepTarget,
  localTodayIso,
} from "../utils/format";
import { resolveAppIcon, resolveWidgetColor } from "./widgets/widgetPalette";

interface TrainingCalendarProps {
  activities: ActivitySummary[];
  watchWorkouts: WatchWorkoutItem[];
  watchApps: WatchAppSummary[];
  settings: AppSettings;
  hasProviderConfigured: boolean;
  effectiveTheme: "dark" | "light";
  accentHex: string;
  onOpenActivity: (activity: ActivitySummary) => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

type CalendarMode = "month" | "week";
type SportFilter = "all" | "running" | "trail" | "training" | "cycling" | "other";

interface UnifiedPlannedItem {
  id: string;
  date: string;
  name: string;
  sport: string;
  providerId: string;
  description: string;
  program: WorkoutProgram;
  degradedNotes: string[];
  onWatch: boolean;
}

type CalendarSelection =
  | { kind: "activity"; activity: ActivitySummary }
  | { kind: "planned"; planned: UnifiedPlannedItem }
  | { kind: "day"; dayIso: string };

const SPORT_FILTERS: { id: SportFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "running", label: "Running" },
  { id: "trail", label: "Trail" },
  { id: "training", label: "Training" },
  { id: "cycling", label: "Cycling" },
  { id: "other", label: "Other" },
];

const WEEKDAYS_MON = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const WEEKDAYS_SUN = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

function toIsoDate(year: number, monthIndex: number, day: number): string {
  const d = new Date(year, monthIndex, day);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

function parseIsoDate(iso: string): Date {
  const parts = iso.split("-").map(Number);
  return new Date(parts[0] || 2026, (parts[1] || 1) - 1, parts[2] || 1);
}

function addDays(iso: string, delta: number): string {
  const d = parseIsoDate(iso);
  d.setDate(d.getDate() + delta);
  return toIsoDate(d.getFullYear(), d.getMonth(), d.getDate());
}

function addMonths(iso: string, delta: number): string {
  const d = parseIsoDate(iso);
  const next = new Date(d.getFullYear(), d.getMonth() + delta, 1);
  return toIsoDate(next.getFullYear(), next.getMonth(), 1);
}

function startOfWeek(iso: string, weekStartsOn: "monday" | "sunday"): string {
  const d = parseIsoDate(iso);
  const dow = d.getDay(); // 0=Sun..6=Sat
  const offset = weekStartsOn === "monday" ? (dow + 6) % 7 : dow;
  return addDays(iso, -offset);
}

function buildMonthWeeks(anchorIso: string, weekStartsOn: "monday" | "sunday"): string[][] {
  const d = parseIsoDate(anchorIso);
  const firstOfMonth = toIsoDate(d.getFullYear(), d.getMonth(), 1);
  const lastOfMonthDate = new Date(d.getFullYear(), d.getMonth() + 1, 0);
  const lastOfMonth = toIsoDate(
    lastOfMonthDate.getFullYear(),
    lastOfMonthDate.getMonth(),
    lastOfMonthDate.getDate()
  );

  const gridStart = startOfWeek(firstOfMonth, weekStartsOn);
  const weeks: string[][] = [];
  let cursor = gridStart;
  while (weeks.length < 6) {
    const row: string[] = [];
    for (let i = 0; i < 7; i++) {
      row.push(cursor);
      cursor = addDays(cursor, 1);
    }
    weeks.push(row);
    if (row[6] >= lastOfMonth && weeks.length >= 4) {
      break;
    }
  }
  return weeks;
}

function buildSingleWeek(anchorIso: string, weekStartsOn: "monday" | "sunday"): string[][] {
  const start = startOfWeek(anchorIso, weekStartsOn);
  const row: string[] = [];
  for (let i = 0; i < 7; i++) {
    row.push(addDays(start, i));
  }
  return [row];
}

function getActivityLocalDay(startedAt: string | null): string | null {
  if (!startedAt) return null;
  const d = new Date(startedAt);
  if (Number.isNaN(d.getTime())) {
    return startedAt.length >= 10 ? startedAt.slice(0, 10) : null;
  }
  return toIsoDate(d.getFullYear(), d.getMonth(), d.getDate());
}

function classifySport(sport: string, subsport?: string): Exclude<SportFilter, "all"> {
  const s = `${sport} ${subsport ?? ""}`.trim().toLowerCase();
  if (s.includes("trail") || s.includes("hik")) return "trail";
  if (s.includes("run") || s.includes("treadmill") || s.includes("track") || s.includes("street")) {
    return "running";
  }
  if (s.includes("cycl") || s.includes("bik") || s.includes("ride") || s.includes("spin")) {
    return "cycling";
  }
  if (
    s.includes("train") ||
    s.includes("strength") ||
    s.includes("gym") ||
    s.includes("stretch") ||
    s.includes("yoga") ||
    s.includes("hiit") ||
    s.includes("swim") ||
    s.includes("workout")
  ) {
    return "training";
  }
  return "other";
}

function sportColor(
  cat: Exclude<SportFilter, "all">,
  theme: "dark" | "light",
  accentHex: string
): string {
  switch (cat) {
    case "running":
      return accentHex;
    case "trail":
      return resolveWidgetColor("amber", theme, accentHex);
    case "training":
      return resolveWidgetColor("violet", theme, accentHex);
    case "cycling":
      return resolveWidgetColor("sky", theme, accentHex);
    default:
      return resolveWidgetColor("slate", theme, accentHex);
  }
}

function formatProviderName(providerId: string): string {
  switch (providerId) {
    case "intervals_icu":
      return "Intervals.icu";
    case "trainasone":
      return "TrainAsONE";
    case "watch":
      return "On Watch";
    default:
      return providerId.replace(/_/g, " ");
  }
}

function formatShortDistance(meters: number, units: "km" | "mi"): string {
  if (meters <= 0) return "0";
  if (units === "mi") {
    const mi = meters / 1609.344;
    return `${mi >= 10 ? mi.toFixed(1) : mi.toFixed(2)} mi`;
  }
  const km = meters / 1000;
  return `${km >= 10 ? km.toFixed(1) : km.toFixed(2)} km`;
}

function formatCompactHours(ms: number): string {
  const totalMin = Math.round(ms / 60000);
  if (totalMin <= 0) return "0m";
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  if (h === 0) return `${m}m`;
  if (m === 0) return `${h}h`;
  return `${h}h ${m}m`;
}

function formatRangeHeading(mode: CalendarMode, anchorIso: string, weeks: string[][]): string {
  if (mode === "month") {
    const d = parseIsoDate(anchorIso);
    return d.toLocaleDateString(undefined, { month: "long", year: "numeric" });
  }
  const first = parseIsoDate(weeks[0][0]);
  const last = parseIsoDate(weeks[0][6]);
  const sameMonth = first.getMonth() === last.getMonth();
  const sameYear = first.getFullYear() === last.getFullYear();
  if (sameMonth) {
    return `${first.toLocaleDateString(undefined, {
      month: "long",
    })} ${first.getDate()}–${last.getDate()}, ${last.getFullYear()}`;
  }
  if (sameYear) {
    return `${first.toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
    })} – ${last.toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      year: "numeric",
    })}`;
  }
  return `${first.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  })} – ${last.toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  })}`;
}

function computeProgramTotals(program: WorkoutProgram): { timeMs: number; distM: number } {
  let timeMs = 0;
  let distCm = 0;
  const steps = program.steps;
  for (let i = 0; i < steps.length; i++) {
    const st = steps[i];
    if (st.end.kind === "time_ms") {
      timeMs += st.end.ms;
    } else if (st.end.kind === "distance_cm") {
      distCm += st.end.cm;
    } else if (st.end.kind === "repeat" && st.end.count > 1) {
      const from = Math.max(0, Math.min(st.end.from_index, i));
      const extraReps = st.end.count - 1;
      for (let j = from; j < i; j++) {
        const inner = steps[j];
        if (inner.end.kind === "time_ms") timeMs += inner.end.ms * extraReps;
        else if (inner.end.kind === "distance_cm") distCm += inner.end.cm * extraReps;
      }
    }
  }
  return { timeMs, distM: distCm / 100 };
}

function formatLongDayHeading(iso: string): string {
  const d = parseIsoDate(iso);
  return d.toLocaleDateString(undefined, {
    weekday: "long",
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}

export function TrainingCalendar({
  activities,
  watchWorkouts,
  watchApps,
  settings,
  hasProviderConfigured,
  effectiveTheme,
  accentHex,
  onOpenActivity,
  onToast,
}: TrainingCalendarProps) {
  const todayIso = localTodayIso();
  const [mode, setMode] = useState<CalendarMode>("month");
  const [anchorIso, setAnchorIso] = useState<string>(todayIso);
  const [sportFilter, setSportFilter] = useState<SportFilter>("all");
  const [hiddenAppIds, setHiddenAppIds] = useState<Record<string, boolean>>({});
  const [cachedPlanned, setCachedPlanned] = useState<PlannedWorkout[]>([]);
  const [appBadges, setAppBadges] = useState<CalendarAppBadge[]>([]);
  const [refreshingPlan, setRefreshingPlan] = useState(false);
  const [selection, setSelection] = useState<CalendarSelection | null>(null);
  const fetchedRangesRef = useRef<Set<string>>(new Set());

  const weekStartsOn = settings.week_starts_on === "sunday" ? "sunday" : "monday";
  const weekdayLabels = weekStartsOn === "sunday" ? WEEKDAYS_SUN : WEEKDAYS_MON;

  const weeks = useMemo(
    () =>
      mode === "month"
        ? buildMonthWeeks(anchorIso, weekStartsOn)
        : buildSingleWeek(anchorIso, weekStartsOn),
    [mode, anchorIso, weekStartsOn]
  );

  const rangeStart = weeks[0][0];
  const rangeEnd = weeks[weeks.length - 1][6];
  const anchorMonth = parseIsoDate(anchorIso).getMonth();

  // 1. Always load instant offline cache + Watch App badges whenever visible range changes.
  // 2. Auto-fetch planned workouts from configured provider(s) once per visible range per session.
  useEffect(() => {
    let cancelled = false;
    const rangeKey = `${rangeStart}:${rangeEnd}`;

    (async () => {
      try {
        const [cached, badges] = await Promise.all([
          invoke<PlannedWorkout[]>("list_calendar_planned_workouts", {
            oldest: rangeStart,
            newest: rangeEnd,
          }),
          invoke<CalendarAppBadge[]>("list_calendar_app_badges", {
            oldest: rangeStart,
            newest: rangeEnd,
          }),
        ]);
        if (!cancelled) {
          setCachedPlanned(cached);
          setAppBadges(badges);
        }
      } catch {
        // Keep calendar responsive even if offline cache is empty
      }

      if (hasProviderConfigured && !fetchedRangesRef.current.has(rangeKey)) {
        fetchedRangesRef.current.add(rangeKey);
        if (!cancelled) setRefreshingPlan(true);
        try {
          const fresh = await invoke<PlannedWorkout[]>("refresh_calendar_planned_workouts", {
            oldest: rangeStart,
            newest: rangeEnd,
          });
          if (!cancelled) {
            setCachedPlanned(fresh);
          }
        } catch {
          // Stay silent on background auto-fetch failure; offline cache remains visible
        } finally {
          if (!cancelled) setRefreshingPlan(false);
        }
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [rangeStart, rangeEnd, hasProviderConfigured]);

  const handleManualRefreshPlan = async () => {
    setRefreshingPlan(true);
    try {
      const [fresh, badges] = await Promise.all([
        hasProviderConfigured
          ? invoke<PlannedWorkout[]>("refresh_calendar_planned_workouts", {
              oldest: rangeStart,
              newest: rangeEnd,
            })
          : invoke<PlannedWorkout[]>("list_calendar_planned_workouts", {
              oldest: rangeStart,
              newest: rangeEnd,
            }),
        invoke<CalendarAppBadge[]>("list_calendar_app_badges", {
          oldest: rangeStart,
          newest: rangeEnd,
        }),
      ]);
      setCachedPlanned(fresh);
      setAppBadges(badges);
      fetchedRangesRef.current.add(`${rangeStart}:${rangeEnd}`);
      if (hasProviderConfigured) {
        onToast("ok", `Calendar plan refreshed (${fresh.length} scheduled).`);
      }
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setRefreshingPlan(false);
    }
  };

  // Merge cloud-cached planned workouts with scheduled watch-resident workouts
  const unifiedPlanned = useMemo<UnifiedPlannedItem[]>(() => {
    const watchByDate = new Map<string, WatchWorkoutItem[]>();
    for (const w of watchWorkouts) {
      if (!w.scheduled_date) continue;
      const list = watchByDate.get(w.scheduled_date) ?? [];
      list.push(w);
      watchByDate.set(w.scheduled_date, list);
    }

    const items: UnifiedPlannedItem[] = [];
    const matchedWatchPaths = new Set<string>();

    for (const pw of cachedPlanned) {
      if (!pw.date) continue;
      const sameDayWatch = watchByDate.get(pw.date) ?? [];
      const match =
        sameDayWatch.find(
          (w) => w.name.trim().toLowerCase() === pw.name.trim().toLowerCase()
        ) ?? (sameDayWatch.length === 1 ? sameDayWatch[0] : undefined);
      if (match) matchedWatchPaths.add(match.watch_path);
      items.push({
        id: `${pw.provider_id}:${pw.external_event_id}`,
        date: pw.date,
        name: pw.name,
        sport: pw.sport,
        providerId: pw.provider_id,
        description: pw.description,
        program: pw.program,
        degradedNotes: pw.degraded_notes,
        onWatch: Boolean(match),
      });
    }

    for (const w of watchWorkouts) {
      if (!w.scheduled_date || matchedWatchPaths.has(w.watch_path)) continue;
      if (w.scheduled_date < rangeStart || w.scheduled_date > rangeEnd) continue;
      items.push({
        id: `watch:${w.watch_path}`,
        date: w.scheduled_date,
        name: w.name,
        sport: w.sport,
        providerId: "watch",
        description: w.program.description ?? "",
        program: w.program,
        degradedNotes: [],
        onWatch: true,
      });
    }

    return items.sort((a, b) => a.date.localeCompare(b.date) || a.name.localeCompare(b.name));
  }, [cachedPlanned, watchWorkouts, rangeStart, rangeEnd]);

  // Index completed activities by local YYYY-MM-DD (with sport filter)
  const activitiesByDay = useMemo(() => {
    const map = new Map<string, ActivitySummary[]>();
    for (const act of activities) {
      const day = getActivityLocalDay(act.started_at);
      if (!day || day < rangeStart || day > rangeEnd) continue;
      if (sportFilter !== "all" && classifySport(act.sport, act.subsport) !== sportFilter) {
        continue;
      }
      const list = map.get(day) ?? [];
      list.push(act);
      map.set(day, list);
    }
    return map;
  }, [activities, rangeStart, rangeEnd, sportFilter]);

  // Index planned workouts by YYYY-MM-DD (with sport filter)
  const plannedByDay = useMemo(() => {
    const map = new Map<string, UnifiedPlannedItem[]>();
    for (const pw of unifiedPlanned) {
      if (pw.date < rangeStart || pw.date > rangeEnd) continue;
      if (sportFilter !== "all" && classifySport(pw.sport) !== sportFilter) {
        continue;
      }
      const list = map.get(pw.date) ?? [];
      list.push(pw);
      map.set(pw.date, list);
    }
    return map;
  }, [unifiedPlanned, rangeStart, rangeEnd, sportFilter]);

  // Available Watch App overlays (present in archived watchApps or badges)
  const overlayApps = useMemo(() => {
    const byId = new Map<string, { app_id: string; name: string; accent: string; icon: string }>();
    for (const app of watchApps) {
      byId.set(app.app_id, {
        app_id: app.app_id,
        name: app.name,
        accent: app.accent,
        icon: app.icon,
      });
    }
    for (const b of appBadges) {
      if (!byId.has(b.app_id)) {
        byId.set(b.app_id, {
          app_id: b.app_id,
          name: b.app_name,
          accent: b.accent,
          icon: "layout-grid",
        });
      }
    }
    return Array.from(byId.values());
  }, [watchApps, appBadges]);

  const badgesByDay = useMemo(() => {
    const map = new Map<string, CalendarAppBadge[]>();
    for (const b of appBadges) {
      if (hiddenAppIds[b.app_id]) continue;
      const list = map.get(b.day_iso) ?? [];
      list.push(b);
      map.set(b.day_iso, list);
    }
    return map;
  }, [appBadges, hiddenAppIds]);

  // Period KPIs (in month mode, only count days inside the focal month; in week mode, all 7 days)
  const periodTotals = useMemo(() => {
    let distanceM = 0;
    let durationMs = 0;
    let ascentM = 0;
    let completedCount = 0;
    let plannedCount = 0;
    for (const row of weeks) {
      for (const iso of row) {
        if (mode === "month" && parseIsoDate(iso).getMonth() !== anchorMonth) continue;
        const acts = activitiesByDay.get(iso) ?? [];
        for (const a of acts) {
          distanceM += a.distance_m;
          durationMs += a.duration_ms;
          ascentM += a.ascent_m ?? 0;
          completedCount += 1;
        }
        plannedCount += (plannedByDay.get(iso) ?? []).length;
      }
    }
    return { distanceM, durationMs, ascentM, completedCount, plannedCount };
  }, [weeks, mode, anchorMonth, activitiesByDay, plannedByDay]);

  const handleNavigate = (dir: -1 | 1) => {
    if (mode === "month") {
      setAnchorIso((prev) => addMonths(prev, dir));
    } else {
      setAnchorIso((prev) => addDays(prev, dir * 7));
    }
  };

  const handleToday = () => {
    setAnchorIso(todayIso);
  };

  const toggleAppOverlay = (appId: string) => {
    setHiddenAppIds((prev) => ({ ...prev, [appId]: !prev[appId] }));
  };

  const isSelectedActivity = (id: string) =>
    selection?.kind === "activity" && selection.activity.id === id;
  const isSelectedPlanned = (id: string) =>
    selection?.kind === "planned" && selection.planned.id === id;

  return (
    <>
      <div className="page-header">
        <div>
          <h2>Calendar</h2>
          <p>Completed activities, scheduled workouts, and daily Watch App metrics at a glance.</p>
        </div>
        <div className="row">
          <div className="tabs" role="tablist" aria-label="Calendar view mode">
            <button
              className={`tab ${mode === "month" ? "active" : ""}`}
              onClick={() => setMode("month")}
            >
              Month
            </button>
            <button
              className={`tab ${mode === "week" ? "active" : ""}`}
              onClick={() => setMode("week")}
            >
              Week
            </button>
          </div>
          <div className="row" style={{ gap: 4 }}>
            <button
              className="btn"
              onClick={() => handleNavigate(-1)}
              aria-label={mode === "month" ? "Previous month" : "Previous week"}
            >
              <ChevronLeft size={14} />
            </button>
            <button className="btn" onClick={handleToday}>
              Today
            </button>
            <button
              className="btn"
              onClick={() => handleNavigate(1)}
              aria-label={mode === "month" ? "Next month" : "Next week"}
            >
              <ChevronRight size={14} />
            </button>
          </div>
          <button
            className="btn"
            disabled={refreshingPlan}
            onClick={handleManualRefreshPlan}
            title={
              hasProviderConfigured
                ? "Refresh planned workouts from connected providers"
                : "Reload cached workouts and Watch App badges"
            }
          >
            <RefreshCw size={14} className={refreshingPlan ? "spin" : ""} />
            {refreshingPlan ? "Refreshing..." : "Refresh Plan"}
          </button>
        </div>
      </div>

      {/* Period summary + Filter bar */}
      <div className="cal-toolbar-card card">
        <div className="cal-heading-row">
          <div className="row" style={{ gap: 10 }}>
            <CalendarIcon size={16} style={{ color: "var(--accent)" }} />
            <h3 className="cal-period-title">{formatRangeHeading(mode, anchorIso, weeks)}</h3>
          </div>
          <div className="cal-summary-pills tabular">
            <span className="cal-summary-stat">
              <strong>{formatShortDistance(periodTotals.distanceM, settings.units)}</strong>
              <span className="muted">distance</span>
            </span>
            <span className="cal-summary-stat">
              <strong>{formatCompactHours(periodTotals.durationMs)}</strong>
              <span className="muted">time</span>
            </span>
            {periodTotals.ascentM > 0 && (
              <span className="cal-summary-stat">
                <strong>+{Math.round(periodTotals.ascentM)} m</strong>
                <span className="muted">elev</span>
              </span>
            )}
            <span className="cal-summary-stat">
              <strong>{periodTotals.completedCount}</strong>
              <span className="muted">
                done{periodTotals.plannedCount > 0 ? ` · ${periodTotals.plannedCount} planned` : ""}
              </span>
            </span>
          </div>
        </div>

        <div className="cal-filter-row">
          <div className="row" style={{ gap: 6 }}>
            {SPORT_FILTERS.map((sf) => (
              <button
                key={sf.id}
                className={`cal-filter-pill ${sportFilter === sf.id ? "active" : ""}`}
                onClick={() => setSportFilter(sf.id)}
              >
                {sf.label}
              </button>
            ))}
          </div>

          <div className="row" style={{ gap: 8 }}>
            {overlayApps.map((app) => {
              const Icon = resolveAppIcon(app.icon);
              const enabled = !hiddenAppIds[app.app_id];
              const color = resolveWidgetColor(app.accent, effectiveTheme, accentHex);
              return (
                <button
                  key={app.app_id}
                  className={`cal-app-toggle ${enabled ? "active" : ""}`}
                  style={
                    enabled
                      ? { borderColor: color, color }
                      : undefined
                  }
                  onClick={() => toggleAppOverlay(app.app_id)}
                  title={`Toggle ${app.name} daily badge overlay`}
                >
                  <Icon size={12} />
                  {app.name}
                </button>
              );
            })}
            <span className="cal-legend">
              <span className="cal-legend-swatch solid" /> Completed
            </span>
            <span className="cal-legend">
              <span className="cal-legend-swatch planned" /> Planned
            </span>
          </div>
        </div>
      </div>

      {/* Main Calendar Grid + Collapsible Side Preview Drawer */}
      <div className={`cal-layout ${selection ? "with-drawer" : ""}`}>
        <div className="cal-board card">
          <div className="cal-grid-header">
            {weekdayLabels.map((wd) => (
              <div key={wd} className="cal-col-head">
                {wd}
              </div>
            ))}
            <div className="cal-col-head cal-total-head">Week Total</div>
          </div>

          <div className={`cal-weeks ${mode}`}>
            {weeks.map((row) => {
              let wkDist = 0;
              let wkDur = 0;
              let wkAscent = 0;
              let wkDone = 0;
              let wkPlanned = 0;

              for (const iso of row) {
                const acts = activitiesByDay.get(iso) ?? [];
                for (const a of acts) {
                  wkDist += a.distance_m;
                  wkDur += a.duration_ms;
                  wkAscent += a.ascent_m ?? 0;
                  wkDone += 1;
                }
                wkPlanned += (plannedByDay.get(iso) ?? []).length;
              }

              return (
                <div key={row[0]} className={`cal-week-row ${mode}`}>
                  {row.map((iso) => {
                    const d = parseIsoDate(iso);
                    const inMonth = mode === "week" || d.getMonth() === anchorMonth;
                    const isToday = iso === todayIso;
                    const dayActs = activitiesByDay.get(iso) ?? [];
                    const dayPlanned = plannedByDay.get(iso) ?? [];
                    const dayBadges = badgesByDay.get(iso) ?? [];
                    const totalEvents = dayActs.length + dayPlanned.length;
                    const maxVisible = mode === "month" ? 3 : 8;

                    type DayChip =
                      | { kind: "act"; act: ActivitySummary }
                      | { kind: "plan"; plan: UnifiedPlannedItem };
                    const combined: DayChip[] = [
                      ...dayActs.map((act) => ({ kind: "act" as const, act })),
                      ...dayPlanned.map((plan) => ({ kind: "plan" as const, plan })),
                    ];
                    const visible = combined.slice(0, maxVisible);
                    const overflowCount = Math.max(0, combined.length - maxVisible);

                    return (
                      <div
                        key={iso}
                        className={`cal-day ${mode} ${!inMonth ? "outside" : ""} ${
                          isToday ? "today" : ""
                        } ${selection?.kind === "day" && selection.dayIso === iso ? "selected-day" : ""}`}
                      >
                        <div className="cal-day-head">
                          <button
                            type="button"
                            className={`cal-day-num tabular ${isToday ? "today" : ""}`}
                            onClick={() => {
                              if (totalEvents > 0 || dayBadges.length > 0) {
                                setSelection({ kind: "day", dayIso: iso });
                              }
                            }}
                            title={formatLongDayHeading(iso)}
                          >
                            {mode === "week"
                              ? d.toLocaleDateString(undefined, { month: "short", day: "numeric" })
                              : d.getDate()}
                          </button>

                          {dayBadges.length > 0 && (
                            <div className="cal-badges">
                              {dayBadges.map((b) => {
                                const c = resolveWidgetColor(b.accent, effectiveTheme, accentHex);
                                return (
                                  <span
                                    key={b.app_id}
                                    className="cal-app-badge tabular"
                                    style={{
                                      borderColor: c,
                                      color: c,
                                    }}
                                    title={`${b.app_name} · ${b.label}: ${b.formatted}`}
                                  >
                                    {b.formatted}
                                  </span>
                                );
                              })}
                            </div>
                          )}
                        </div>

                        <div className="cal-events">
                          {visible.map((item) => {
                            if (item.kind === "act") {
                              const a = item.act;
                              const cat = classifySport(a.sport, a.subsport);
                              const barColor = sportColor(cat, effectiveTheme, accentHex);
                              return (
                                <button
                                  key={a.id}
                                  type="button"
                                  className={`cal-chip completed ${
                                    isSelectedActivity(a.id) ? "selected" : ""
                                  }`}
                                  style={{ borderLeftColor: barColor }}
                                  onClick={() => setSelection({ kind: "activity", activity: a })}
                                >
                                  <span className="cal-chip-title">
                                    <span className="cal-chip-title-text">{a.name}</span>
                                  </span>
                                  <span className="cal-chip-meta tabular">
                                    {a.distance_m > 0
                                      ? formatShortDistance(a.distance_m, settings.units)
                                      : formatCompactHours(a.duration_ms)}
                                    {mode === "week" && a.distance_m > 0
                                      ? ` · ${formatDurationMs(a.duration_ms)}`
                                      : ""}
                                  </span>
                                  {mode === "week" && (
                                    <span className="cal-chip-extra tabular muted">
                                      {a.avg_speed_mps
                                        ? formatPace(a.avg_speed_mps, settings.units)
                                        : a.sport}
                                      {a.avg_hr ? ` · ${a.avg_hr} bpm` : ""}
                                      {a.ascent_m && a.ascent_m >= 5
                                        ? ` · +${Math.round(a.ascent_m)}m`
                                        : ""}
                                    </span>
                                  )}
                                </button>
                              );
                            }

                            const p = item.plan;
                            const cat = classifySport(p.sport);
                            const barColor = sportColor(cat, effectiveTheme, accentHex);
                            return (
                              <button
                                key={p.id}
                                type="button"
                                className={`cal-chip planned ${
                                  isSelectedPlanned(p.id) ? "selected" : ""
                                }`}
                                style={{ borderLeftColor: barColor }}
                                onClick={() => setSelection({ kind: "planned", planned: p })}
                              >
                                <span className="cal-chip-title">
                                  <span className="cal-chip-title-text">{p.name}</span>
                                  {p.onWatch && (
                                    <span
                                      className="cal-watch-dot"
                                      title="Synced to UNA Watch"
                                      aria-label="On Watch"
                                    />
                                  )}
                                </span>
                                <span className="cal-chip-meta tabular">
                                  {p.program.steps.length > 0
                                    ? `${p.program.steps.length} steps`
                                    : p.sport}
                                  {mode === "week"
                                    ? ` · ${p.onWatch ? "On Watch" : formatProviderName(p.providerId)}`
                                    : ""}
                                </span>
                              </button>
                            );
                          })}

                          {overflowCount > 0 && (
                            <button
                              type="button"
                              className="cal-more-btn"
                              onClick={() => setSelection({ kind: "day", dayIso: iso })}
                            >
                              +{overflowCount} more
                            </button>
                          )}
                        </div>
                      </div>
                    );
                  })}

                  {/* 8th Column: Weekly Totals */}
                  <div className={`cal-week-total tabular ${wkDone === 0 && wkPlanned === 0 ? "empty" : ""}`}>
                    <div className="cal-wt-dist">
                      {wkDist > 0 ? formatShortDistance(wkDist, settings.units) : "--"}
                    </div>
                    <div className="cal-wt-sub">
                      <Clock size={11} />
                      <span>{wkDur > 0 ? formatCompactHours(wkDur) : "0m"}</span>
                    </div>
                    {wkAscent >= 1 && (
                      <div className="cal-wt-sub">
                        <Mountain size={11} />
                        <span>+{Math.round(wkAscent)} m</span>
                      </div>
                    )}
                    <div className="cal-wt-counts muted">
                      {wkDone > 0 ? `${wkDone} done` : "0 done"}
                      {wkPlanned > 0 ? ` · ${wkPlanned} plan` : ""}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        {/* Collapsible Side Preview Panel */}
        {selection && (
          <aside className="cal-drawer card" aria-label="Calendar event details">
            {selection.kind === "activity" && (
              <div className="cal-drawer-body">
                <div className="cal-drawer-header">
                  <div>
                    <span className="pill ok" style={{ marginBottom: 6 }}>
                      <CheckCircle2 size={11} /> Completed
                    </span>
                    <h3 style={{ margin: "4px 0 2px", fontSize: 16 }}>{selection.activity.name}</h3>
                    <div className="muted">
                      {formatDate(selection.activity.started_at)} · {selection.activity.sport}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="toast-close"
                    onClick={() => setSelection(null)}
                    aria-label="Close preview"
                  >
                    <X size={16} />
                  </button>
                </div>

                <div className="kpi-grid tabular">
                  <div className="kpi">
                    <label>Distance</label>
                    <strong>
                      {selection.activity.distance_m > 0
                        ? formatDistance(selection.activity.distance_m, settings.units)
                        : "--"}
                    </strong>
                  </div>
                  <div className="kpi">
                    <label>Duration</label>
                    <strong>{formatDurationMs(selection.activity.duration_ms)}</strong>
                  </div>
                  <div className="kpi">
                    <label>Avg Pace</label>
                    <strong>{formatPace(selection.activity.avg_speed_mps, settings.units)}</strong>
                  </div>
                  <div className="kpi">
                    <label>Avg / Max HR</label>
                    <strong>
                      {selection.activity.avg_hr ? `${selection.activity.avg_hr}` : "--"}
                      {selection.activity.max_hr ? ` / ${selection.activity.max_hr}` : ""}
                    </strong>
                  </div>
                  {selection.activity.ascent_m !== null && selection.activity.ascent_m > 0 && (
                    <div className="kpi">
                      <label>Elevation Gain</label>
                      <strong>+{Math.round(selection.activity.ascent_m)} m</strong>
                    </div>
                  )}
                  {selection.activity.calories !== null && selection.activity.calories > 0 && (
                    <div className="kpi">
                      <label>Calories</label>
                      <strong>{selection.activity.calories} kcal</strong>
                    </div>
                  )}
                </div>

                <div className="row" style={{ gap: 6 }}>
                  {selection.activity.has_gps && <span className="pill accent">GPS</span>}
                  {selection.activity.raw_format === "fit" && <span className="pill">FIT</span>}
                  {selection.activity.uploaded_intervals && (
                    <span className="pill ok">Intervals.icu</span>
                  )}
                  {selection.activity.uploaded_smashrun && (
                    <span className="pill ok">Smashrun</span>
                  )}
                </div>

                <button
                  className="btn primary"
                  style={{ width: "100%", justifyContent: "center" }}
                  onClick={() => onOpenActivity(selection.activity)}
                >
                  Open Full Activity <ArrowRight size={14} />
                </button>
              </div>
            )}

            {selection.kind === "planned" && (() => {
              const p = selection.planned;
              const totals = computeProgramTotals(p.program);
              return (
                <div className="cal-drawer-body">
                  <div className="cal-drawer-header">
                    <div>
                      <div className="row" style={{ gap: 6, marginBottom: 6 }}>
                        <span className="pill accent">
                          {formatProviderName(p.providerId)}
                        </span>
                        {p.onWatch && (
                          <span className="pill ok">
                            <Watch size={11} /> On Watch
                          </span>
                        )}
                      </div>
                      <h3 style={{ margin: "4px 0 2px", fontSize: 16 }}>{p.name}</h3>
                      <div className="muted">
                        {formatLongDayHeading(p.date)} · {p.sport}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="toast-close"
                      onClick={() => setSelection(null)}
                      aria-label="Close preview"
                    >
                      <X size={16} />
                    </button>
                  </div>

                  <div className="kpi-grid tabular">
                    <div className="kpi">
                      <label>Steps</label>
                      <strong>{p.program.steps.length}</strong>
                    </div>
                    {totals.timeMs > 0 && (
                      <div className="kpi">
                        <label>Planned Time</label>
                        <strong>{formatDurationMs(totals.timeMs)}</strong>
                      </div>
                    )}
                    {totals.distM > 0 && (
                      <div className="kpi">
                        <label>Planned Dist</label>
                        <strong>{formatDistance(totals.distM, settings.units)}</strong>
                      </div>
                    )}
                  </div>

                  {p.description.trim().length > 0 && (
                    <div className="cal-plan-desc">{p.description.trim()}</div>
                  )}

                  {p.degradedNotes.length > 0 && (
                    <div className="banner warn" style={{ fontSize: 12 }}>
                      {p.degradedNotes.join(" · ")}
                    </div>
                  )}

                  {p.program.steps.length > 0 ? (
                    <div className="list" style={{ maxHeight: 380, overflowY: "auto" }}>
                      {p.program.steps.map((st) => (
                        <div key={st.index} className="step-row">
                          <div className={`step-bar ${st.intensity}`} />
                          <div>
                            <strong>{st.name || `Step ${st.index + 1}`}</strong>
                            <div className="muted" style={{ fontSize: 11.5 }}>
                              {st.intensity}
                              {st.notes ? ` · ${st.notes}` : ""}
                            </div>
                          </div>
                          <span className="tabular">{formatStepEnd(st.end, settings.units)}</span>
                          <span className="pill tabular">
                            {formatStepTarget(st.target, settings.units)}
                          </span>
                        </div>
                      ))}
                    </div>
                  ) : (
                    <p className="muted" style={{ margin: 0 }}>
                      No structured interval steps attached to this planned session.
                    </p>
                  )}
                </div>
              );
            })()}

            {selection.kind === "day" && (() => {
              const iso = selection.dayIso;
              const dayActs = activitiesByDay.get(iso) ?? [];
              const dayPlanned = plannedByDay.get(iso) ?? [];
              const dayBadges = badgesByDay.get(iso) ?? [];
              return (
                <div className="cal-drawer-body">
                  <div className="cal-drawer-header">
                    <div>
                      <h3 style={{ margin: "0 0 2px", fontSize: 16 }}>
                        {formatLongDayHeading(iso)}
                      </h3>
                      <div className="muted">
                        {dayActs.length} completed · {dayPlanned.length} planned
                      </div>
                    </div>
                    <button
                      type="button"
                      className="toast-close"
                      onClick={() => setSelection(null)}
                      aria-label="Close day overview"
                    >
                      <X size={16} />
                    </button>
                  </div>

                  {dayBadges.length > 0 && (
                    <div className="row" style={{ gap: 6 }}>
                      {dayBadges.map((b) => {
                        const c = resolveWidgetColor(b.accent, effectiveTheme, accentHex);
                        return (
                          <span
                            key={b.app_id}
                            className="pill tabular"
                            style={{ borderColor: c, color: c }}
                          >
                            {b.app_name} · {b.label}: {b.formatted}
                          </span>
                        );
                      })}
                    </div>
                  )}

                  <div className="list">
                    {dayActs.map((a) => (
                      <button
                        key={a.id}
                        type="button"
                        className="list-item"
                        style={{ textAlign: "left" }}
                        onClick={() => setSelection({ kind: "activity", activity: a })}
                      >
                        <div className="row" style={{ justifyContent: "space-between" }}>
                          <strong>{a.name}</strong>
                          <span className="pill ok">Done</span>
                        </div>
                        <div className="muted tabular" style={{ marginTop: 4 }}>
                          {a.sport} ·{" "}
                          {a.distance_m > 0
                            ? formatDistance(a.distance_m, settings.units)
                            : formatDurationMs(a.duration_ms)}
                          {a.avg_hr ? ` · ${a.avg_hr} bpm` : ""}
                        </div>
                      </button>
                    ))}

                    {dayPlanned.map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        className="list-item"
                        style={{ textAlign: "left" }}
                        onClick={() => setSelection({ kind: "planned", planned: p })}
                      >
                        <div className="row" style={{ justifyContent: "space-between" }}>
                          <strong>{p.name}</strong>
                          <span className={`pill ${p.onWatch ? "ok" : "accent"}`}>
                            {p.onWatch ? "On Watch" : "Planned"}
                          </span>
                        </div>
                        <div className="muted tabular" style={{ marginTop: 4 }}>
                          {p.sport} · {p.program.steps.length} steps ·{" "}
                          {formatProviderName(p.providerId)}
                        </div>
                      </button>
                    ))}
                  </div>
                </div>
              );
            })()}
          </aside>
        )}
      </div>
    </>
  );
}
