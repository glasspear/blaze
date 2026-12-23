import type { ParsedActivity, TrackPoint } from "../types";

export function isRunningSportName(sport: string): boolean {
  const s = sport.trim().toLowerCase();
  return (
    s.includes("run") ||
    s === "treadmill" ||
    s === "track" ||
    s === "street" ||
    s === "trail"
  );
}

export function normalizeCadence(
  raw: number,
  sport: string
): { value: number; unit: "spm" | "rpm" } {
  if (isRunningSportName(sport)) {
    const val = raw < 120 ? raw * 2 : raw;
    return { value: Math.round(val), unit: "spm" };
  }
  return { value: Math.round(raw), unit: "rpm" };
}

function haversineMeters(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const toRad = (deg: number) => (deg * Math.PI) / 180;
  const r = 6_371_000;
  const dLat = toRad(lat2 - lat1);
  const dLon = toRad(lon2 - lon1);
  const a =
    Math.sin(dLat / 2) * Math.sin(dLat / 2) +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLon / 2) * Math.sin(dLon / 2);
  return 2 * r * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function computeElevationGainLoss(points: TrackPoint[]): {
  ascentM: number | null;
  descentM: number | null;
} {
  let prevAlt: number | null = null;
  let ascent = 0;
  let descent = 0;
  let sawAlt = false;
  for (const p of points) {
    if (p.altitude_m === null || p.altitude_m === undefined) continue;
    sawAlt = true;
    if (prevAlt !== null) {
      const diff = p.altitude_m - prevAlt;
      if (diff > 0) ascent += diff;
      else if (diff < 0) descent += -diff;
    }
    prevAlt = p.altitude_m;
  }
  if (!sawAlt) return { ascentM: null, descentM: null };
  return { ascentM: ascent, descentM: descent };
}

/**
 * Minetti (2002) energy cost of running on a fractional grade `g` (rise / run).
 * Flat ground (`g = 0`) equals 3.6 J/(kg*m).
 */
function minettiCost(grade: number): number {
  const g = Math.max(-0.35, Math.min(0.35, grade));
  const g2 = g * g;
  const g3 = g2 * g;
  const g4 = g3 * g;
  const g5 = g4 * g;
  return 155.4 * g5 - 30.4 * g4 - 43.3 * g3 + 46.3 * g2 + 19.5 * g + 3.6;
}

/**
 * Compute Grade-Adjusted Speed (m/s) over smoothed >= 25 m distance windows
 * using Minetti's energy-cost ratio C(g) / C(0).
 */
export function computeGradeAdjustedSpeedMps(
  points: TrackPoint[],
  sport: string
): number | null {
  if (!isRunningSportName(sport) || points.length < 4) return null;

  let totalAdjustedDist = 0;
  let totalMovingTime = 0;
  let windows = 0;

  let anchorIdx = 0;
  let anchorDist = points[0].distance_m ?? 0;

  for (let i = 1; i < points.length; i++) {
    const p = points[i];
    const anchor = points[anchorIdx];
    const d = p.distance_m;
    const alt = p.altitude_m;
    const anchorAlt = anchor.altitude_m;
    if (d === null || alt === null || anchorAlt === null) continue;

    const segDist = d - anchorDist;
    if (segDist < 25) continue;

    const segDt = p.elapsed_s - anchor.elapsed_s;
    if (segDt > 0) {
      const rawSpeed = segDist / segDt;
      if (rawSpeed >= 0.5 && rawSpeed <= 8.0) {
        const grade = (alt - anchorAlt) / segDist;
        const factor = minettiCost(grade) / 3.6;
        if (Number.isFinite(factor) && factor > 0.3 && factor < 4.5) {
          totalAdjustedDist += segDist * factor;
          totalMovingTime += segDt;
          windows += 1;
        }
      }
    }
    anchorIdx = i;
    anchorDist = d;
  }

  if (windows < 3 || totalMovingTime <= 0 || totalAdjustedDist <= 0) return null;
  return totalAdjustedDist / totalMovingTime;
}

export interface ActivityExtras {
  ascentM: number | null;
  descentM: number | null;
  avgCadence: number | null;
  cadenceUnit: "spm" | "rpm";
  calories: number | null;
  pausedMs: number;
  decouplingPct: number | null;
  splitDeltaSecPerUnit: number | null;
  gapSpeedMps: number | null;
}

export function computeActivityExtras(
  detail: ParsedActivity,
  units: "km" | "mi"
): ActivityExtras {
  const cadenceUnit: "spm" | "rpm" = isRunningSportName(detail.sport) ? "spm" : "rpm";
  const tpElev = computeElevationGainLoss(detail.trackpoints);
  const ascentM = detail.ascent_m ?? tpElev.ascentM;
  const descentM = detail.descent_m ?? tpElev.descentM;

  let cadSum = 0;
  let cadCount = 0;
  for (const p of detail.trackpoints) {
    if (p.cadence !== null && p.cadence > 0) {
      cadSum += normalizeCadence(p.cadence, detail.sport).value;
      cadCount += 1;
    }
  }
  const avgCadence = cadCount > 0 ? Math.round(cadSum / cadCount) : null;

  const pausedDiff = detail.elapsed_ms - detail.duration_ms;
  const pausedMs = pausedDiff > 15_000 ? pausedDiff : 0;

  // Aerobic decoupling (efficiency factor drift between 1st and 2nd half of moving points)
  let decouplingPct: number | null = null;
  const validEfPoints = detail.trackpoints.filter(
    (p) => p.speed_mps !== null && p.speed_mps > 0.5 && p.hr !== null && p.hr >= 60
  );
  if (validEfPoints.length >= 20) {
    const startS = validEfPoints[0].elapsed_s;
    const endS = validEfPoints[validEfPoints.length - 1].elapsed_s;
    const spanS = endS - startS;
    if (spanS >= 600) {
      const midS = startS + spanS / 2;
      const first = validEfPoints.filter((p) => p.elapsed_s <= midS);
      const second = validEfPoints.filter((p) => p.elapsed_s > midS);
      if (first.length >= 10 && second.length >= 10) {
        const avgSpeed = (arr: TrackPoint[]) =>
          arr.reduce((acc, p) => acc + (p.speed_mps ?? 0), 0) / arr.length;
        const avgHr = (arr: TrackPoint[]) =>
          arr.reduce((acc, p) => acc + (p.hr ?? 0), 0) / arr.length;
        const ef1 = avgSpeed(first) / avgHr(first);
        const ef2 = avgSpeed(second) / avgHr(second);
        if (ef1 > 0) {
          decouplingPct = Number((((ef1 - ef2) / ef1) * 100).toFixed(1));
        }
      }
    }
  }

  // Split delta (2nd half pace minus 1st half pace; negative = negative split)
  let splitDeltaSecPerUnit: number | null = null;
  if (
    isRunningSportName(detail.sport) &&
    detail.distance_m >= 1000 &&
    detail.trackpoints.length >= 10
  ) {
    const firstTp = detail.trackpoints[0];
    const lastTp = detail.trackpoints[detail.trackpoints.length - 1];
    const totalSpan = lastTp.elapsed_s - firstTp.elapsed_s;
    if (totalSpan >= 120) {
      const midS = firstTp.elapsed_s + totalSpan / 2;
      const firstMoving = detail.trackpoints.filter(
        (p) => p.elapsed_s <= midS && p.speed_mps !== null && p.speed_mps > 0.5
      );
      const secondMoving = detail.trackpoints.filter(
        (p) => p.elapsed_s > midS && p.speed_mps !== null && p.speed_mps > 0.5
      );
      if (firstMoving.length >= 5 && secondMoving.length >= 5) {
        const spd1 =
          firstMoving.reduce((acc, p) => acc + (p.speed_mps ?? 0), 0) / firstMoving.length;
        const spd2 =
          secondMoving.reduce((acc, p) => acc + (p.speed_mps ?? 0), 0) / secondMoving.length;
        if (spd1 > 0.5 && spd2 > 0.5) {
          const unitM = units === "mi" ? 1609.344 : 1000;
          splitDeltaSecPerUnit = Math.round(unitM / spd2 - unitM / spd1);
        }
      }
    }
  }

  const gapSpeedMps = computeGradeAdjustedSpeedMps(detail.trackpoints, detail.sport);

  return {
    ascentM,
    descentM,
    avgCadence,
    cadenceUnit,
    calories: detail.calories,
    pausedMs,
    decouplingPct,
    splitDeltaSecPerUnit,
    gapSpeedMps,
  };
}

export interface SliceStats {
  startIdx: number;
  endIdx: number;
  startElapsedS: number;
  endElapsedS: number;
  durationS: number;
  distanceM: number;
  avgSpeedMps: number | null;
  avgHr: number | null;
  maxHr: number | null;
  ascentM: number | null;
  descentM: number | null;
  avgGradePct: number | null;
  avgCadence: number | null;
  cadenceUnit: "spm" | "rpm";
}

export function computeSliceStats(
  trackpoints: TrackPoint[],
  startIdx: number,
  endIdx: number,
  sport: string
): SliceStats | null {
  if (trackpoints.length < 2) return null;
  const maxIdx = trackpoints.length - 1;
  const lo = Math.max(0, Math.min(maxIdx, Math.min(startIdx, endIdx)));
  const hi = Math.max(0, Math.min(maxIdx, Math.max(startIdx, endIdx)));
  if (hi <= lo) return null;

  const slice = trackpoints.slice(lo, hi + 1);
  const startElapsedS = slice[0].elapsed_s;
  const endElapsedS = slice[slice.length - 1].elapsed_s;
  const durationS = Math.max(0, endElapsedS - startElapsedS);

  let distanceM = 0;
  const dStart = slice[0].distance_m;
  const dEnd = slice[slice.length - 1].distance_m;
  if (dStart !== null && dEnd !== null && dEnd >= dStart) {
    distanceM = dEnd - dStart;
  } else {
    let prevLatLon: [number, number] | null = null;
    for (const p of slice) {
      if (p.lat !== null && p.lon !== null) {
        if (prevLatLon) {
          const step = haversineMeters(prevLatLon[0], prevLatLon[1], p.lat, p.lon);
          if (step >= 0 && step < 5000) distanceM += step;
        }
        prevLatLon = [p.lat, p.lon];
      }
    }
  }

  const avgSpeedMps = durationS > 0 && distanceM > 0 ? distanceM / durationS : null;

  let hrSum = 0;
  let hrCount = 0;
  let maxHr: number | null = null;
  let cadSum = 0;
  let cadCount = 0;
  for (const p of slice) {
    if (p.hr !== null && p.hr > 0) {
      hrSum += p.hr;
      hrCount += 1;
      if (maxHr === null || p.hr > maxHr) maxHr = p.hr;
    }
    if (p.cadence !== null && p.cadence > 0) {
      cadSum += normalizeCadence(p.cadence, sport).value;
      cadCount += 1;
    }
  }

  const { ascentM, descentM } = computeElevationGainLoss(slice);
  let avgGradePct: number | null = null;
  const firstAlt = slice.find((p) => p.altitude_m !== null)?.altitude_m ?? null;
  const lastAlt = [...slice].reverse().find((p) => p.altitude_m !== null)?.altitude_m ?? null;
  if (firstAlt !== null && lastAlt !== null && distanceM >= 20) {
    avgGradePct = Number((((lastAlt - firstAlt) / distanceM) * 100).toFixed(1));
  }

  return {
    startIdx: lo,
    endIdx: hi,
    startElapsedS,
    endElapsedS,
    durationS,
    distanceM,
    avgSpeedMps,
    avgHr: hrCount > 0 ? Math.round(hrSum / hrCount) : null,
    maxHr,
    ascentM,
    descentM,
    avgGradePct,
    avgCadence: cadCount > 0 ? Math.round(cadSum / cadCount) : null,
    cadenceUnit: isRunningSportName(sport) ? "spm" : "rpm",
  };
}

export interface ChartSample {
  tpIndex: number;
  min: number;
  elapsedS: number;
  distUnit: number | null;
  hr: number | null;
  pace: number | null;
  altitude: number | null;
  cadence: number | null;
}

export function buildTelemetrySamples(
  trackpoints: TrackPoint[],
  units: "km" | "mi",
  sport: string,
  maxSamples = 240
): ChartSample[] {
  const n = trackpoints.length;
  if (n === 0) return [];

  const indices: number[] = [];
  if (n <= maxSamples) {
    for (let i = 0; i < n; i++) indices.push(i);
  } else {
    const step = (n - 1) / (maxSamples - 1);
    for (let i = 0; i < maxSamples; i++) {
      const idx = Math.round(i * step);
      if (indices.length === 0 || indices[indices.length - 1] !== idx) {
        indices.push(idx);
      }
    }
    if (indices[indices.length - 1] !== n - 1) {
      indices.push(n - 1);
    }
  }

  const unitM = units === "mi" ? 1609.344 : 1000;
  const altScale = units === "mi" ? 3.28084 : 1;

  return indices.map((tpIndex) => {
    const tp = trackpoints[tpIndex];
    let pace: number | null = null;
    if (tp.speed_mps !== null && tp.speed_mps > 0.4) {
      const rawPace = unitM / tp.speed_mps / 60;
      if (rawPace >= 2.0 && rawPace <= 20.0) {
        pace = Number(rawPace.toFixed(2));
      }
    }
    return {
      tpIndex,
      min: Number((tp.elapsed_s / 60).toFixed(2)),
      elapsedS: tp.elapsed_s,
      distUnit: tp.distance_m !== null ? Number((tp.distance_m / unitM).toFixed(2)) : null,
      hr: tp.hr,
      pace,
      altitude: tp.altitude_m !== null ? Number((tp.altitude_m * altScale).toFixed(1)) : null,
      cadence: tp.cadence !== null && tp.cadence > 0 ? normalizeCadence(tp.cadence, sport).value : null,
    };
  });
}

export function formatElevationShort(meters: number | null, units: "km" | "mi"): string {
  if (meters === null || !Number.isFinite(meters)) return "--";
  if (units === "mi") {
    return `${Math.round(meters * 3.28084)} ft`;
  }
  return `${Math.round(meters)} m`;
}

export function formatSplitDelta(deltaSec: number | null, units: "km" | "mi"): string {
  if (deltaSec === null) return "--";
  if (deltaSec === 0) return "Even";
  const abs = Math.abs(deltaSec);
  const label = deltaSec < 0 ? "neg" : "pos";
  return `${deltaSec < 0 ? "-" : "+"}${abs}s/${units} (${label})`;
}
