import type { DetectedClimb, RouteCue, RoutePoint } from "../types";

export type ClimbEffort = "conservative" | "balanced" | "aggressive";
export type SplitStrategy = "even" | "negative";

export interface PacingSplitRow {
  kind: "split" | "climb" | "aid";
  label: string;
  distM: number;
  segDistM: number;
  avgGradePct: number;
  targetPaceSecPerKm: number;
  segTimeSec: number;
  etaSec: number;
}

/**
 * Minetti (2002) relative energy cost of running on gradient `g` (rise/run).
 * Normalized so flat (g = 0) returns 1.0.
 */
export function minettiCostRatio(gradeFrac: number): number {
  const g = Math.max(-0.45, Math.min(0.45, gradeFrac));
  const c =
    155.4 * g ** 5 -
    30.4 * g ** 4 -
    43.3 * g ** 3 +
    46.3 * g ** 2 +
    19.5 * g +
    3.6;
  return Math.max(0.55, c / 3.6);
}

function effortMultiplier(gradeFrac: number, effort: ClimbEffort): number {
  if (gradeFrac <= 0.01) return 1.0;
  if (effort === "conservative") return 1.0 + Math.min(0.18, gradeFrac * 1.1);
  if (effort === "aggressive") return 1.0 - Math.min(0.1, gradeFrac * 0.6);
  return 1.0;
}

export function formatClock(totalSec: number): string {
  const s = Math.max(0, Math.round(totalSec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(rem).padStart(2, "0")}`;
  }
  return `${m}:${String(rem).padStart(2, "0")}`;
}

export function parseGoalTimeSec(text: string): number | null {
  const parts = text.trim().split(":").map((p) => Number(p));
  if (parts.some((n) => !Number.isFinite(n) || n < 0)) return null;
  if (parts.length === 2) {
    const s = parts[0] * 60 + parts[1];
    return s > 0 ? s : null;
  }
  if (parts.length === 3) {
    const s = parts[0] * 3600 + parts[1] * 60 + parts[2];
    return s > 0 ? s : null;
  }
  return null;
}

function interpEle(points: RoutePoint[], distM: number): number | null {
  if (points.length === 0) return null;
  if (distM <= points[0].cum_dist_m) return points[0].ele_m;
  const last = points[points.length - 1];
  if (distM >= last.cum_dist_m) return last.ele_m;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1];
    const b = points[i];
    if (distM <= b.cum_dist_m) {
      if (a.ele_m === null || b.ele_m === null) return a.ele_m ?? b.ele_m;
      const span = b.cum_dist_m - a.cum_dist_m;
      const t = span > 0 ? (distM - a.cum_dist_m) / span : 0;
      return a.ele_m + t * (b.ele_m - a.ele_m);
    }
  }
  return last.ele_m;
}

export function computeCoursePacing(
  points: RoutePoint[],
  cues: RouteCue[],
  climbs: DetectedClimb[],
  goalTimeSec: number,
  units: "km" | "mi",
  effort: ClimbEffort,
  strategy: SplitStrategy
): PacingSplitRow[] {
  if (points.length < 2 || goalTimeSec <= 0) return [];
  const totalDist = points[points.length - 1].cum_dist_m;
  if (totalDist <= 50) return [];

  const splitUnitM = units === "mi" ? 1609.344 : 1000.0;
  const markers: { distM: number; kind: PacingSplitRow["kind"]; label: string }[] = [];

  for (let d = splitUnitM; d < totalDist - 50; d += splitUnitM) {
    const idx = Math.round(d / splitUnitM);
    markers.push({
      distM: d,
      kind: "split",
      label: units === "mi" ? `Mi ${idx}` : `KM ${idx}`,
    });
  }
  markers.push({ distM: totalDist, kind: "split", label: "Finish" });

  climbs.forEach((c, i) => {
    if (c.end_dist_m > 10 && c.end_dist_m < totalDist - 10) {
      markers.push({
        distM: c.end_dist_m,
        kind: "climb",
        label: `Climb ${i + 1} Top (+${c.gain_m}m)`,
      });
    }
  });

  cues
    .filter((c) => c.turn_type === "water" || c.turn_type === "summit" || c.turn_type === "info")
    .forEach((c) => {
      if (c.dist_m > 10 && c.dist_m < totalDist - 10) {
        markers.push({
          distM: c.dist_m,
          kind: "aid",
          label: c.text || "Checkpoint",
        });
      }
    });

  markers.sort((a, b) => a.distM - b.distM);

  // Dedupe exact same distance markers (keep aid/climb priority over split label)
  const deduped: typeof markers = [];
  for (const m of markers) {
    const prev = deduped[deduped.length - 1];
    if (prev && Math.abs(m.distM - prev.distM) < 15) {
      if (prev.kind === "split" && m.kind !== "split") {
        deduped[deduped.length - 1] = m;
      }
      continue;
    }
    deduped.push(m);
  }

  let prevDist = 0;
  let prevEle = interpEle(points, 0);
  const rawWeights: {
    m: (typeof markers)[number];
    segDistM: number;
    gradeFrac: number;
    weight: number;
  }[] = [];

  for (const m of deduped) {
    const segDistM = m.distM - prevDist;
    const ele = interpEle(points, m.distM);
    const gradeFrac =
      prevEle !== null && ele !== null && segDistM > 1
        ? (ele - prevEle) / segDistM
        : 0;
    const midFrac = (prevDist + m.distM * 0.5) / totalDist;
    const splitFactor =
      strategy === "negative" ? 1.03 - 0.06 * Math.min(1, midFrac) : 1.0;
    const weight =
      segDistM *
      minettiCostRatio(gradeFrac) *
      effortMultiplier(gradeFrac, effort) *
      splitFactor;
    rawWeights.push({ m, segDistM, gradeFrac, weight });
    prevDist = m.distM;
    prevEle = ele;
  }

  const totalWeight = rawWeights.reduce((acc, r) => acc + r.weight, 0);
  if (totalWeight <= 0) return [];

  let etaSec = 0;
  return rawWeights.map((r) => {
    const segTimeSec = (r.weight / totalWeight) * goalTimeSec;
    etaSec += segTimeSec;
    const targetPaceSecPerKm =
      r.segDistM > 0 ? segTimeSec / (r.segDistM / 1000.0) : 0;
    return {
      kind: r.m.kind,
      label: r.m.label,
      distM: r.m.distM,
      segDistM: r.segDistM,
      avgGradePct: Math.round(r.gradeFrac * 1000) / 10,
      targetPaceSecPerKm,
      segTimeSec,
      etaSec,
    };
  });
}
