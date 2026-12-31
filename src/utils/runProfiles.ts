import type { RunDataScreen } from "../types";

export interface RunMetricMeta {
  id: string;
  label: string;
  category: "Time & Distance" | "Pace & Speed" | "Heart Rate" | "Elevation & Form" | "System";
  sampleKm: string;
  sampleMi: string;
  unitKm: string;
  unitMi: string;
  accentHex?: string;
}

export const RUN_METRICS: RunMetricMeta[] = [
  { id: "timer", label: "Timer", category: "Time & Distance", sampleKm: "0:42:18", sampleMi: "0:42:18", unitKm: "", unitMi: "" },
  { id: "distance", label: "Distance", category: "Time & Distance", sampleKm: "8.42", sampleMi: "5.23", unitKm: "km", unitMi: "mi" },
  { id: "lap_dist", label: "Lap Dist", category: "Time & Distance", sampleKm: "0.64", sampleMi: "0.40", unitKm: "km", unitMi: "mi" },
  { id: "lap_time", label: "Lap Time", category: "Time & Distance", sampleKm: "3:12", sampleMi: "3:12", unitKm: "", unitMi: "" },
  { id: "laps", label: "Laps", category: "Time & Distance", sampleKm: "5", sampleMi: "5", unitKm: "laps", unitMi: "laps" },
  { id: "pace", label: "Pace", category: "Pace & Speed", sampleKm: "5:02", sampleMi: "8:06", unitKm: "/km", unitMi: "/mi", accentHex: "#00C0C0" },
  { id: "avg_pace", label: "Avg Pace", category: "Pace & Speed", sampleKm: "5:05", sampleMi: "8:11", unitKm: "/km", unitMi: "/mi" },
  { id: "lap_pace", label: "Lap Pace", category: "Pace & Speed", sampleKm: "4:58", sampleMi: "7:59", unitKm: "/km", unitMi: "/mi" },
  { id: "speed", label: "Speed", category: "Pace & Speed", sampleKm: "11.9", sampleMi: "7.4", unitKm: "km/h", unitMi: "mph" },
  { id: "hr", label: "HR", category: "Heart Rate", sampleKm: "156", sampleMi: "156", unitKm: "bpm", unitMi: "bpm", accentHex: "#C00000" },
  { id: "hr_zone", label: "HR Zone", category: "Heart Rate", sampleKm: "Z3", sampleMi: "Z3", unitKm: "", unitMi: "", accentHex: "#00C000" },
  { id: "cadence", label: "Cadence", category: "Elevation & Form", sampleKm: "176", sampleMi: "176", unitKm: "spm", unitMi: "spm" },
  { id: "elevation", label: "Elev", category: "Elevation & Form", sampleKm: "142", sampleMi: "466", unitKm: "m", unitMi: "ft" },
  { id: "elev_gain", label: "Elev Gain", category: "Elevation & Form", sampleKm: "+215", sampleMi: "+705", unitKm: "m", unitMi: "ft", accentHex: "#00C000" },
  { id: "grade", label: "Grade", category: "Elevation & Form", sampleKm: "+4%", sampleMi: "+4%", unitKm: "", unitMi: "", accentHex: "#C08000" },
  { id: "calories", label: "Calories", category: "Elevation & Form", sampleKm: "580", sampleMi: "580", unitKm: "kcal", unitMi: "kcal" },
  { id: "clock", label: "Clock", category: "System", sampleKm: "07:45", sampleMi: "7:45", unitKm: "", unitMi: "AM" },
  { id: "battery", label: "Battery", category: "System", sampleKm: "82%", sampleMi: "82%", unitKm: "", unitMi: "" },
];

export const METRIC_MAP = new Map<string, RunMetricMeta>(RUN_METRICS.map((m) => [m.id, m]));

export const METRIC_CATEGORIES = [
  "Time & Distance",
  "Pace & Speed",
  "Heart Rate",
  "Elevation & Form",
  "System",
] as const;

/**
 * Quantize an sRGB hex color (#RRGGBB) to the UNA Watch 64-color ABGR2222 palette
 * (2 bits per channel: 0x00, 0x40, 0x80, 0xC0 matching SDK/GUI/Color.hpp).
 */
export function quantizeAbgr2222Hex(hex: string): string {
  const clean = hex.replace("#", "").trim();
  if (clean.length !== 6) return "#C0C0C0";
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  const q = (v: number) => Math.min(3, Math.floor((v + 32) / 64)) * 0x40;
  const toHex = (v: number) => v.toString(16).padStart(2, "0").toUpperCase();
  return `#${toHex(q(r))}${toHex(q(g))}${toHex(q(b))}`;
}

export function resizeScreenLayout(
  screen: RunDataScreen,
  nextLayout: 1 | 2 | 3 | 4
): RunDataScreen {
  const defaults = ["pace", "distance", "timer", "hr"];
  const fields: string[] = [];
  for (let i = 0; i < nextLayout; i++) {
    fields.push(screen.fields[i] ?? defaults[i] ?? "timer");
  }
  return { layout: nextLayout, fields };
}
