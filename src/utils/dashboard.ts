import type {
  ActivitySummary,
  AppDashboardData,
  PlannedWorkout,
  WatchWorkoutItem,
  WorkoutProgram,
} from "../types";
import { formatMetricValue } from "./format";
import { addDays, buildSingleWeek, getActivityLocalDay, parseIsoDate } from "./calendar";
import { resolveWidgetColor } from "../components/widgets/widgetPalette";

export const DEFAULT_DASHBOARD_CARD_ORDER: readonly string[] = [
  "weather",
  "energy",
  "thisWeek",
  "upcoming",
  "recent",
  "prs",
  "gear",
  "zones",
  "routes",
];

export interface DashboardPrefs {
  showWeather: boolean;
  showThisWeek: boolean;
  showUpcomingWorkout: boolean;
  showRecentActivities: boolean;
  showPersonalRecords: boolean;
  showZones: boolean;
  showGear: boolean;
  showRoutes: boolean;
  showEnergyBalance: boolean;
  enabledWatchAppIds: string[];
  cardOrder: string[];
}

export const DASHBOARD_PREFS_KEY = "blaze.dashboard.prefs.v1";

export const DEFAULT_DASHBOARD_PREFS: DashboardPrefs = {
  showWeather: true,
  showThisWeek: true,
  showUpcomingWorkout: true,
  showRecentActivities: true,
  showPersonalRecords: true,
  showZones: true,
  showGear: false,
  showRoutes: false,
  showEnergyBalance: true,
  enabledWatchAppIds: [],
  cardOrder: [...DEFAULT_DASHBOARD_CARD_ORDER],
};

export function loadDashboardPrefs(): DashboardPrefs {
  try {
    const raw = window.localStorage.getItem(DASHBOARD_PREFS_KEY);
    if (!raw) {
      return {
        ...DEFAULT_DASHBOARD_PREFS,
        enabledWatchAppIds: [],
        cardOrder: [...DEFAULT_DASHBOARD_CARD_ORDER],
      };
    }
    const parsed = JSON.parse(raw) as Partial<DashboardPrefs>;
    return {
      showWeather: parsed.showWeather ?? DEFAULT_DASHBOARD_PREFS.showWeather,
      showThisWeek: parsed.showThisWeek ?? DEFAULT_DASHBOARD_PREFS.showThisWeek,
      showUpcomingWorkout:
        parsed.showUpcomingWorkout ?? DEFAULT_DASHBOARD_PREFS.showUpcomingWorkout,
      showRecentActivities:
        parsed.showRecentActivities ?? DEFAULT_DASHBOARD_PREFS.showRecentActivities,
      showPersonalRecords:
        parsed.showPersonalRecords ?? DEFAULT_DASHBOARD_PREFS.showPersonalRecords,
      showZones: parsed.showZones ?? DEFAULT_DASHBOARD_PREFS.showZones,
      showGear: parsed.showGear ?? DEFAULT_DASHBOARD_PREFS.showGear,
      showRoutes: parsed.showRoutes ?? DEFAULT_DASHBOARD_PREFS.showRoutes,
      showEnergyBalance:
        parsed.showEnergyBalance ?? DEFAULT_DASHBOARD_PREFS.showEnergyBalance,
      enabledWatchAppIds: Array.isArray(parsed.enabledWatchAppIds)
        ? parsed.enabledWatchAppIds.filter((id): id is string => typeof id === "string")
        : [],
      cardOrder: Array.isArray(parsed.cardOrder)
        ? parsed.cardOrder.filter((id): id is string => typeof id === "string")
        : [...DEFAULT_DASHBOARD_CARD_ORDER],
    };
  } catch {
    return {
      ...DEFAULT_DASHBOARD_PREFS,
      enabledWatchAppIds: [],
      cardOrder: [...DEFAULT_DASHBOARD_CARD_ORDER],
    };
  }
}

export function saveDashboardPrefs(prefs: DashboardPrefs): void {
  try {
    window.localStorage.setItem(DASHBOARD_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

export function resolveDashboardCardOrder(
  savedOrder: readonly string[],
  visibleIds: readonly string[]
): string[] {
  const visibleSet = new Set(visibleIds);
  const result: string[] = [];
  const placed = new Set<string>();

  for (const id of savedOrder) {
    if (visibleSet.has(id) && !placed.has(id)) {
      result.push(id);
      placed.add(id);
    }
  }

  for (const id of visibleIds) {
    if (placed.has(id)) continue;
    if (id.startsWith("app:")) {
      const gearIdx = result.indexOf("gear");
      if (gearIdx >= 0) {
        result.splice(gearIdx + 1, 0, id);
      } else {
        const zonesIdx = result.indexOf("zones");
        if (zonesIdx >= 0) {
          result.splice(zonesIdx, 0, id);
        } else {
          result.push(id);
        }
      }
      placed.add(id);
      continue;
    }

    const defaultIdx = DEFAULT_DASHBOARD_CARD_ORDER.indexOf(id);
    if (defaultIdx >= 0) {
      let insertAt = result.length;
      for (let i = 0; i < result.length; i++) {
        const curDefaultIdx = DEFAULT_DASHBOARD_CARD_ORDER.indexOf(result[i]);
        if (curDefaultIdx > defaultIdx) {
          insertAt = i;
          break;
        }
      }
      result.splice(insertAt, 0, id);
    } else {
      result.push(id);
    }
    placed.add(id);
  }

  return result;
}

export function reorderCardIds(
  order: readonly string[],
  fromId: string,
  toId: string
): string[] {
  if (fromId === toId) return [...order];
  const fromIdx = order.indexOf(fromId);
  const toIdx = order.indexOf(toId);
  if (fromIdx < 0 || toIdx < 0) return [...order];
  const next = [...order];
  const [moved] = next.splice(fromIdx, 1);
  next.splice(toIdx, 0, moved);
  return next;
}

export function moveCardId(
  order: readonly string[],
  id: string,
  delta: -1 | 1
): string[] {
  const idx = order.indexOf(id);
  if (idx < 0) return [...order];
  const nextIdx = Math.max(0, Math.min(order.length - 1, idx + delta));
  if (nextIdx === idx) return [...order];
  const next = [...order];
  const [moved] = next.splice(idx, 1);
  next.splice(nextIdx, 0, moved);
  return next;
}

export interface CardRect {
  id: string;
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export function findGridDropTarget(params: {
  order: readonly string[];
  dragId: string;
  rects: readonly CardRect[];
  pointerX: number;
  pointerY: number;
  dx: number;
  dy: number;
  gapPadding?: number;
}): string | null {
  const { order, dragId, rects, pointerX, pointerY, dx, dy, gapPadding = 10 } = params;
  const dragIdx = order.indexOf(dragId);
  const dragRect = rects.find((r) => r.id === dragId);
  if (dragIdx < 0 || !dragRect) return null;

  const candidates = rects.filter((r) => r.id !== dragId && order.indexOf(r.id) >= 0);
  let target: CardRect | null = null;

  for (const r of candidates) {
    if (pointerX >= r.left && pointerX <= r.right && pointerY >= r.top && pointerY <= r.bottom) {
      target = r;
      break;
    }
  }

  if (!target) {
    let bestDist = Number.POSITIVE_INFINITY;
    for (const r of candidates) {
      if (
        pointerX >= r.left - gapPadding &&
        pointerX <= r.right + gapPadding &&
        pointerY >= r.top - gapPadding &&
        pointerY <= r.bottom + gapPadding
      ) {
        const cx = (r.left + r.right) / 2;
        const cy = (r.top + r.bottom) / 2;
        const dist = Math.hypot(pointerX - cx, pointerY - cy);
        if (dist < bestDist) {
          bestDist = dist;
          target = r;
        }
      }
    }
  }

  if (!target) return null;
  const targetIdx = order.indexOf(target.id);
  const overlapY = Math.min(dragRect.bottom, target.bottom) - Math.max(dragRect.top, target.top);
  const sameRow = overlapY > 20;

  if (sameRow) {
    const thresholdX = Math.min(40, target.width * 0.2);
    if (targetIdx > dragIdx) {
      return pointerX >= target.left + thresholdX && dx >= -2 ? target.id : null;
    }
    return pointerX <= target.right - thresholdX && dx <= 2 ? target.id : null;
  }

  const thresholdY = Math.min(48, target.height * 0.25);
  if (targetIdx > dragIdx) {
    return dy > 0 && pointerY >= target.top + thresholdY ? target.id : null;
  }
  return dy < 0 && pointerY <= target.bottom - thresholdY ? target.id : null;
}

export interface WeekDayBucket {
  dayIso: string;
  shortLabel: string;
  isToday: boolean;
  distanceM: number;
  ascentM: number;
  count: number;
}

export interface WeekComparison {
  weekStart: string;
  weekEnd: string;
  thisWeek: {
    distanceM: number;
    durationMs: number;
    count: number;
    ascentM: number;
  };
  lastWeek: {
    distanceM: number;
    durationMs: number;
    count: number;
    ascentM: number;
  };
  distanceDeltaPct: number | null;
  ascentDeltaPct: number | null;
  days: WeekDayBucket[];
}

export interface TrainingLoadRamp {
  acuteDistM: number;
  chronicWeeklyDistM: number;
  distRampPct: number | null;
  acuteAscentM: number;
  chronicWeeklyAscentM: number;
  vertRampPct: number | null;
  status: "steady" | "moderate" | "high";
}

export function computeTrainingLoadRamp(
  activities: ActivitySummary[],
  todayIso: string
): TrainingLoadRamp {
  const acuteStart = addDays(todayIso, -6);
  const chronicStart = addDays(todayIso, -27);

  let acuteDistM = 0;
  let chronicDistM = 0;
  let acuteAscentM = 0;
  let chronicAscentM = 0;

  for (const act of activities) {
    const day = getActivityLocalDay(act.started_at);
    if (!day || day > todayIso) continue;
    if (day >= chronicStart) {
      chronicDistM += act.distance_m;
      chronicAscentM += act.ascent_m ?? 0;
    }
    if (day >= acuteStart) {
      acuteDistM += act.distance_m;
      acuteAscentM += act.ascent_m ?? 0;
    }
  }

  const chronicWeeklyDistM = chronicDistM / 4;
  const chronicWeeklyAscentM = chronicAscentM / 4;
  const distRampPct =
    chronicWeeklyDistM > 500
      ? Math.round(((acuteDistM - chronicWeeklyDistM) / chronicWeeklyDistM) * 100)
      : null;
  const vertRampPct =
    chronicWeeklyAscentM > 25
      ? Math.round(((acuteAscentM - chronicWeeklyAscentM) / chronicWeeklyAscentM) * 100)
      : null;

  const status: TrainingLoadRamp["status"] =
    (distRampPct ?? 0) > 15 || (vertRampPct ?? 0) > 20
      ? "high"
      : (distRampPct ?? 0) > 10 || (vertRampPct ?? 0) > 12
      ? "moderate"
      : "steady";

  return {
    acuteDistM,
    chronicWeeklyDistM,
    distRampPct,
    acuteAscentM,
    chronicWeeklyAscentM,
    vertRampPct,
    status,
  };
}

const SHORT_WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

export function computeWeekComparison(
  activities: ActivitySummary[],
  todayIso: string,
  weekStartsOn: "monday" | "sunday"
): WeekComparison {
  const thisWeekDays = buildSingleWeek(todayIso, weekStartsOn)[0];
  const weekStart = thisWeekDays[0];
  const weekEnd = thisWeekDays[6];
  const lastWeekStart = addDays(weekStart, -7);
  const lastWeekEnd = addDays(weekStart, -1);

  const dayMap = new Map<string, WeekDayBucket>();
  for (const iso of thisWeekDays) {
    const dow = parseIsoDate(iso).getDay();
    dayMap.set(iso, {
      dayIso: iso,
      shortLabel: SHORT_WEEKDAYS[dow] ?? "",
      isToday: iso === todayIso,
      distanceM: 0,
      ascentM: 0,
      count: 0,
    });
  }

  const thisWeek = { distanceM: 0, durationMs: 0, count: 0, ascentM: 0 };
  const lastWeek = { distanceM: 0, durationMs: 0, count: 0, ascentM: 0 };

  for (const act of activities) {
    const day = getActivityLocalDay(act.started_at);
    if (!day) continue;
    if (day >= weekStart && day <= weekEnd) {
      thisWeek.distanceM += act.distance_m;
      thisWeek.durationMs += act.duration_ms;
      thisWeek.count += 1;
      thisWeek.ascentM += act.ascent_m ?? 0;
      const bucket = dayMap.get(day);
      if (bucket) {
        bucket.distanceM += act.distance_m;
        bucket.ascentM += act.ascent_m ?? 0;
        bucket.count += 1;
      }
    } else if (day >= lastWeekStart && day <= lastWeekEnd) {
      lastWeek.distanceM += act.distance_m;
      lastWeek.durationMs += act.duration_ms;
      lastWeek.count += 1;
      lastWeek.ascentM += act.ascent_m ?? 0;
    }
  }

  const distanceDeltaPct =
    lastWeek.distanceM > 0
      ? Math.round(((thisWeek.distanceM - lastWeek.distanceM) / lastWeek.distanceM) * 100)
      : null;
  const ascentDeltaPct =
    lastWeek.ascentM > 0
      ? Math.round(((thisWeek.ascentM - lastWeek.ascentM) / lastWeek.ascentM) * 100)
      : null;

  return {
    weekStart,
    weekEnd,
    thisWeek,
    lastWeek,
    distanceDeltaPct,
    ascentDeltaPct,
    days: thisWeekDays.map((iso) => dayMap.get(iso)!),
  };
}

export interface UpcomingWorkoutSummary {
  id: string;
  date: string;
  name: string;
  sport: string;
  onWatch: boolean;
  program: WorkoutProgram;
}

export function selectUpcomingWorkouts(
  planned: PlannedWorkout[],
  watchWorkouts: WatchWorkoutItem[],
  todayIso: string,
  limit = 4
): { today: UpcomingWorkoutSummary[]; upcoming: UpcomingWorkoutSummary[] } {
  const byKey = new Map<string, UpcomingWorkoutSummary>();

  const normKey = (date: string, name: string) =>
    `${date}::${name.trim().toLowerCase().replace(/\s+/g, " ")}`;

  for (const p of planned) {
    if (!p.date || p.date < todayIso) continue;
    const key = normKey(p.date, p.name);
    byKey.set(key, {
      id: `${p.provider_id}:${p.external_event_id}`,
      date: p.date,
      name: p.name,
      sport: p.sport,
      onWatch: false,
      program: p.program,
    });
  }

  for (const w of watchWorkouts) {
    if (!w.scheduled_date || w.scheduled_date < todayIso) continue;
    const key = normKey(w.scheduled_date, w.name);
    const existing = byKey.get(key);
    if (existing) {
      existing.onWatch = true;
    } else {
      byKey.set(key, {
        id: `watch:${w.watch_path}`,
        date: w.scheduled_date,
        name: w.name,
        sport: w.sport,
        onWatch: true,
        program: w.program,
      });
    }
  }

  const sorted = Array.from(byKey.values()).sort((a, b) =>
    a.date === b.date ? a.name.localeCompare(b.name) : a.date.localeCompare(b.date)
  );

  const today = sorted.filter((w) => w.date === todayIso);
  const upcoming = sorted.filter((w) => w.date > todayIso).slice(0, limit);
  return { today, upcoming };
}

export interface WatchAppGlanceMetric {
  label: string;
  value: string;
  color?: string;
}

export function extractWatchAppGlanceMetrics(
  data: AppDashboardData,
  theme: "dark" | "light",
  accentHex: string,
  maxItems = 4
): WatchAppGlanceMetric[] {
  const out: WatchAppGlanceMetric[] = [];
  for (const widget of data.manifest.widgets) {
    if (widget.type !== "kpi_row") continue;
    for (let idx = 0; idx < widget.items.length; idx++) {
      if (out.length >= maxItems) return out;
      const item = widget.items[idx];
      const snap = data.snapshots[item.stream];
      const rows = data.streams[item.stream];
      const latest = rows && rows.length > 0 ? rows[rows.length - 1] : undefined;
      const raw = snap?.[item.field] ?? latest?.[item.field];
      const value = formatMetricValue(raw, item.format, item.unit, item.labels);
      const color = item.color ? resolveWidgetColor(item.color, theme, accentHex, idx) : undefined;
      out.push({ label: item.label, value, color });
    }
  }
  if (out.length === 0) {
    return [
      {
        label: "Records",
        value: data.summary.total_records.toLocaleString(),
      },
    ];
  }
  return out;
}
