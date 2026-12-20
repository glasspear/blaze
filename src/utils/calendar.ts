import type { WorkoutProgram } from "../types";

export type CalendarMode = "month" | "week";
export type SportFilter = "all" | "running" | "trail" | "training" | "cycling" | "other";

export function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

export function toIsoDate(year: number, monthIndex: number, day: number): string {
  const d = new Date(year, monthIndex, day);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

export function parseIsoDate(iso: string): Date {
  const parts = iso.split("-").map(Number);
  return new Date(parts[0] || 2026, (parts[1] || 1) - 1, parts[2] || 1);
}

export function addDays(iso: string, delta: number): string {
  const d = parseIsoDate(iso);
  d.setDate(d.getDate() + delta);
  return toIsoDate(d.getFullYear(), d.getMonth(), d.getDate());
}

export function addMonths(iso: string, delta: number): string {
  const d = parseIsoDate(iso);
  const next = new Date(d.getFullYear(), d.getMonth() + delta, 1);
  return toIsoDate(next.getFullYear(), next.getMonth(), 1);
}

export function startOfWeek(iso: string, weekStartsOn: "monday" | "sunday"): string {
  const d = parseIsoDate(iso);
  const dow = d.getDay(); // 0=Sun..6=Sat
  const offset = weekStartsOn === "monday" ? (dow + 6) % 7 : dow;
  return addDays(iso, -offset);
}

export function buildMonthWeeks(
  anchorIso: string,
  weekStartsOn: "monday" | "sunday"
): string[][] {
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

export function buildSingleWeek(
  anchorIso: string,
  weekStartsOn: "monday" | "sunday"
): string[][] {
  const start = startOfWeek(anchorIso, weekStartsOn);
  const row: string[] = [];
  for (let i = 0; i < 7; i++) {
    row.push(addDays(start, i));
  }
  return [row];
}

export function getActivityLocalDay(startedAt: string | null): string | null {
  if (!startedAt) return null;
  const d = new Date(startedAt);
  if (Number.isNaN(d.getTime())) {
    return startedAt.length >= 10 ? startedAt.slice(0, 10) : null;
  }
  return toIsoDate(d.getFullYear(), d.getMonth(), d.getDate());
}

export function classifySport(sport: string, subsport?: string): Exclude<SportFilter, "all"> {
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

export function formatProviderName(providerId: string): string {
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

export function formatShortDistance(meters: number, units: "km" | "mi"): string {
  if (meters <= 0) return "0";
  if (units === "mi") {
    const mi = meters / 1609.344;
    return `${mi >= 10 ? mi.toFixed(1) : mi.toFixed(2)} mi`;
  }
  const km = meters / 1000;
  return `${km >= 10 ? km.toFixed(1) : km.toFixed(2)} km`;
}

export function formatCompactHours(ms: number): string {
  const totalMin = Math.round(ms / 60000);
  if (totalMin <= 0) return "0m";
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  if (h === 0) return `${m}m`;
  if (m === 0) return `${h}h`;
  return `${h}h ${m}m`;
}

export function formatRangeHeading(
  mode: CalendarMode,
  anchorIso: string,
  weeks: string[][]
): string {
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

export function computeProgramTotals(program: WorkoutProgram): { timeMs: number; distM: number } {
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

export function formatLongDayHeading(iso: string): string {
  const d = parseIsoDate(iso);
  return d.toLocaleDateString(undefined, {
    weekday: "long",
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}
