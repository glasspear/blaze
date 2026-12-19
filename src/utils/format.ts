import type { StepEnd, StepTarget } from "../types";

export function formatDurationMs(ms: number): string {
  const totalSec = Math.round(ms / 1000);
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return `${m}:${String(s).padStart(2, "0")}`;
}

export function formatDistance(meters: number, units: "km" | "mi"): string {
  if (units === "mi") return `${(meters / 1609.344).toFixed(2)} mi`;
  return `${(meters / 1000).toFixed(2)} km`;
}

export function formatPace(speedMps: number | null | undefined, units: "km" | "mi"): string {
  if (!speedMps || speedMps <= 0.1) return "--:--";
  const dist = units === "mi" ? 1609.344 : 1000;
  const sec = Math.round(dist / speedMps);
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${String(s).padStart(2, "0")}/${units}`;
}

export function formatDate(iso: string | null): string {
  if (!iso) return "--";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso.slice(0, 10);
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

export function formatStepEnd(end: StepEnd, units: "km" | "mi"): string {
  switch (end.kind) {
    case "time_ms":
      return formatDurationMs(end.ms);
    case "distance_cm":
      return formatDistance(end.cm / 100, units);
    case "open":
      return "Lap button";
    case "repeat":
      return `Repeat ${end.count}× (from #${end.from_index + 1})`;
  }
}

export function formatStepTarget(target: StepTarget, units: "km" | "mi"): string {
  switch (target.kind) {
    case "open":
      return "Open";
    case "speed_mmps":
      return `${formatPace(target.high / 1000, units)} – ${formatPace(target.low / 1000, units)}`;
    case "heart_rate_zone":
      return `HR Zone ${target.zone}`;
    case "heart_rate_bpm":
      return `${target.low}–${target.high} bpm`;
    case "heart_rate_pct_max":
      return `${target.low}–${target.high}% max HR`;
  }
}

export function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}
