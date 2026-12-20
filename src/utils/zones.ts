import type { TrackPoint, TrainingZones } from "../types";

const MI_PER_KM = 1.609344;

export const DEFAULT_TRAINING_ZONES: TrainingZones = {
  hr_max: 190,
  hr_lthr: 170,
  hr_zones: [138, 151, 160, 170],
  threshold_pace_sec_per_km: 270,
  pace_zones_sec_per_km: [346, 307, 284, 267],
};

export const ZONE_META = [
  { key: "z1", badge: "Z1", label: "Recovery" },
  { key: "z2", badge: "Z2", label: "Aerobic" },
  { key: "z3", badge: "Z3", label: "Tempo" },
  { key: "z4", badge: "Z4", label: "Threshold" },
  { key: "z5", badge: "Z5", label: "VO2max" },
] as const;

export function hrZonesFromMaxHr(maxHr: number): [number, number, number, number] {
  const m = Math.min(240, Math.max(100, Math.round(maxHr)));
  const out: [number, number, number, number] = [
    Math.round(m * 0.6),
    Math.round(m * 0.7),
    Math.round(m * 0.8),
    Math.round(m * 0.9),
  ];
  for (let i = 1; i < 4; i++) {
    if (out[i] <= out[i - 1]) out[i] = out[i - 1] + 1;
  }
  return out;
}

export function hrZonesFromLthr(lthr: number): [number, number, number, number] {
  const l = Math.min(230, Math.max(80, Math.round(lthr)));
  const out: [number, number, number, number] = [
    Math.round(l * 0.81),
    Math.round(l * 0.89),
    Math.round(l * 0.94),
    Math.round(l * 1.0),
  ];
  for (let i = 1; i < 4; i++) {
    if (out[i] <= out[i - 1]) out[i] = out[i - 1] + 1;
  }
  return out;
}

export function paceZonesFromThreshold(
  thresholdSecPerKm: number
): [number, number, number, number] {
  const t = Math.min(900, Math.max(120, Math.round(thresholdSecPerKm)));
  const out: [number, number, number, number] = [
    Math.round(t / 0.78),
    Math.round(t / 0.88),
    Math.round(t / 0.95),
    Math.round(t / 1.01),
  ];
  for (let i = 1; i < 4; i++) {
    if (out[i] >= out[i - 1]) out[i] = Math.max(120, out[i - 1] - 1);
  }
  return out;
}

function isRunningSportName(sport: string): boolean {
  const s = sport.trim().toLowerCase();
  return s.includes("run") || s === "treadmill" || s === "track" || s === "street";
}

export function computeTrackpointZones(
  trackpoints: TrackPoint[],
  sport: string,
  zones: TrainingZones
): { hrSeconds: number[]; paceSeconds: number[] } {
  const isRun = isRunningSportName(sport);
  const hrAcc = [0, 0, 0, 0, 0];
  const paceAcc = [0, 0, 0, 0, 0];

  for (let i = 0; i < trackpoints.length; i++) {
    const tp = trackpoints[i];
    const dt =
      i === 0
        ? trackpoints.length > 1
          ? Math.min(10, Math.max(0, trackpoints[1].elapsed_s - tp.elapsed_s))
          : 1
        : Math.min(30, Math.max(0, tp.elapsed_s - trackpoints[i - 1].elapsed_s));
    if (dt <= 0 || !Number.isFinite(dt)) continue;

    if (tp.hr !== null && tp.hr > 0) {
      const h = tp.hr;
      const idx =
        h <= zones.hr_zones[0]
          ? 0
          : h <= zones.hr_zones[1]
          ? 1
          : h <= zones.hr_zones[2]
          ? 2
          : h <= zones.hr_zones[3]
          ? 3
          : 4;
      hrAcc[idx] += dt;
    }

    if (isRun && tp.speed_mps !== null && tp.speed_mps >= 0.5 && tp.speed_mps <= 12.0) {
      const secPerKm = 1000 / tp.speed_mps;
      const idx =
        secPerKm > zones.pace_zones_sec_per_km[0]
          ? 0
          : secPerKm > zones.pace_zones_sec_per_km[1]
          ? 1
          : secPerKm > zones.pace_zones_sec_per_km[2]
          ? 2
          : secPerKm > zones.pace_zones_sec_per_km[3]
          ? 3
          : 4;
      paceAcc[idx] += dt;
    }
  }

  return {
    hrSeconds: hrAcc.map((v) => Math.round(v)),
    paceSeconds: paceAcc.map((v) => Math.round(v)),
  };
}

export function formatZoneDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s === 0) return "0s";
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) return m > 0 ? `${h}h ${m}m` : `${h}h`;
  if (m > 0) return rem > 0 ? `${m}m ${rem}s` : `${m}m`;
  return `${rem}s`;
}

export function formatPaceInput(secPerKm: number, units: "km" | "mi"): string {
  const sec = Math.max(60, Math.round(units === "mi" ? secPerKm * MI_PER_KM : secPerKm));
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

export function formatPaceSec(secPerKm: number, units: "km" | "mi"): string {
  return `${formatPaceInput(secPerKm, units)}/${units}`;
}

export function parsePaceInput(raw: string, units: "km" | "mi"): number | null {
  const trimmed = raw.trim();
  const match = /^(\d{1,2}):([0-5]\d)$/.exec(trimmed);
  if (!match) return null;
  const totalSec = Number(match[1]) * 60 + Number(match[2]);
  if (totalSec < 120 || totalSec > 1800) return null;
  const secPerKm = units === "mi" ? totalSec / MI_PER_KM : totalSec;
  return Math.round(secPerKm);
}

export function formatHrZoneRange(
  index: number,
  hrZones: [number, number, number, number]
): string {
  if (index === 0) return `≤ ${hrZones[0]} bpm`;
  if (index === 4) return `> ${hrZones[3]} bpm`;
  return `${hrZones[index - 1] + 1}–${hrZones[index]} bpm`;
}

export function formatPaceZoneRange(
  index: number,
  paceZones: [number, number, number, number],
  units: "km" | "mi"
): string {
  if (index === 0) return `> ${formatPaceSec(paceZones[0], units)}`;
  if (index === 4) return `≤ ${formatPaceSec(paceZones[3], units)}`;
  return `${formatPaceInput(paceZones[index], units)}–${formatPaceSec(paceZones[index - 1], units)}`;
}

export function computeIntensitySplit(
  seconds: number[]
): { easyPct: number; moderatePct: number; hardPct: number } | null {
  const total = seconds.reduce((acc, v) => acc + Math.max(0, v), 0);
  if (total <= 0) return null;
  const easy = (seconds[0] ?? 0) + (seconds[1] ?? 0);
  const mod = seconds[2] ?? 0;
  const easyPct = Math.round((easy / total) * 100);
  const moderatePct = Math.round((mod / total) * 100);
  const hardPct = Math.max(0, 100 - easyPct - moderatePct);
  return { easyPct, moderatePct, hardPct };
}
