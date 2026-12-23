import { describe, expect, it } from "vitest";
import type { ParsedActivity, TrackPoint } from "../types";
import {
  buildTelemetrySamples,
  computeActivityExtras,
  computeGradeAdjustedSpeedMps,
  computeSliceStats,
  normalizeCadence,
} from "./activityStats";

function makeTrack(count: number, opts?: { useDistance?: boolean }): TrackPoint[] {
  const pts: TrackPoint[] = [];
  for (let i = 0; i < count; i++) {
    const secondHalf = i >= count / 2;
    const elapsed_s = i * 30; // 30s intervals
    const speed_mps = secondHalf ? 3.2 : 3.0; // negative split
    const hr = secondHalf ? 160 : 145; // higher HR -> positive drift check
    const dist = opts?.useDistance === false ? null : i * 95;
    pts.push({
      timestamp: null,
      elapsed_s,
      lat: 45.0 + i * 0.0005,
      lon: -64.0,
      distance_m: dist,
      speed_mps,
      altitude_m: 100 + i * 1.5,
      hr,
      cadence: 86,
    });
  }
  return pts;
}

describe("normalizeCadence", () => {
  it("doubles single-foot FIT running cadence and keeps full/cycling values", () => {
    expect(normalizeCadence(88, "running")).toEqual({ value: 176, unit: "spm" });
    expect(normalizeCadence(172, "trail_running")).toEqual({ value: 172, unit: "spm" });
    expect(normalizeCadence(88, "cycling")).toEqual({ value: 88, unit: "rpm" });
  });
});

describe("computeActivityExtras", () => {
  it("computes elevation, doubled running cadence, paused time, decoupling, and split delta", () => {
    const detail: ParsedActivity = {
      started_at: "2026-12-20T09:00:00Z",
      name: "Test Run",
      sport: "running",
      subsport: "generic",
      duration_ms: 1_200_000,
      elapsed_ms: 1_260_000,
      distance_m: 5_000,
      avg_hr: 152,
      max_hr: 165,
      avg_speed_mps: 3.1,
      ascent_m: null,
      descent_m: null,
      calories: 410,
      trackpoints: makeTrack(40),
      laps: [],
      splits_km: [],
      splits_mi: [],
      step_compliance: [],
      has_workout: false,
    };

    const extras = computeActivityExtras(detail, "km");
    expect(extras.avgCadence).toBe(172);
    expect(extras.cadenceUnit).toBe("spm");
    expect(extras.calories).toBe(410);
    expect(extras.pausedMs).toBe(60_000);
    expect(extras.ascentM).toBeCloseTo(39 * 1.5, 1);
    expect(extras.descentM).toBe(0);
    expect(extras.decouplingPct).not.toBeNull();
    expect(extras.decouplingPct as number).toBeGreaterThan(0);
    expect(extras.splitDeltaSecPerUnit as number).toBeLessThan(0); // faster 2nd half
  });
});

describe("computeSliceStats", () => {
  it("computes slice distance via distance_m and falls back to haversine", () => {
    const pts = makeTrack(20, { useDistance: true });
    const s1 = computeSliceStats(pts, 2, 10, "running");
    expect(s1).not.toBeNull();
    expect(s1!.distanceM).toBe(8 * 95);
    expect(s1!.durationS).toBe(8 * 30);
    expect(s1!.avgHr).toBeGreaterThan(140);
    expect(s1!.maxHr).toBe(160);
    expect(s1!.ascentM).toBeCloseTo(8 * 1.5, 1);
    expect(s1!.avgGradePct).not.toBeNull();
    expect(s1!.avgCadence).toBe(172);

    const ptsNoDist = makeTrack(20, { useDistance: false });
    const s2 = computeSliceStats(ptsNoDist, 10, 2, "running"); // reversed bounds
    expect(s2).not.toBeNull();
    expect(s2!.startIdx).toBe(2);
    expect(s2!.endIdx).toBe(10);
    expect(s2!.distanceM).toBeGreaterThan(400);
  });
});

describe("buildTelemetrySamples", () => {
  it("downsamples while preserving exact tpIndex mapping and endpoints", () => {
    const pts = makeTrack(500);
    const samples = buildTelemetrySamples(pts, "km", "running", 120);
    expect(samples.length).toBeLessThanOrEqual(120);
    expect(samples[0].tpIndex).toBe(0);
    expect(samples[samples.length - 1].tpIndex).toBe(499);
    expect(samples[0].cadence).toBe(172);
    expect(samples[0].altitude).toBe(100);
  });
});

describe("computeGradeAdjustedSpeedMps", () => {
  it("matches raw pace on flat ground, speeds up uphill, and ignores non-running", () => {
    const flat: TrackPoint[] = Array.from({ length: 20 }, (_, i) => ({
      timestamp: null,
      elapsed_s: i * 10,
      lat: null,
      lon: null,
      distance_m: i * 30, // 3.0 m/s
      speed_mps: 3.0,
      altitude_m: 100,
      hr: 145,
      cadence: 85,
    }));
    const flatGap = computeGradeAdjustedSpeedMps(flat, "running");
    expect(flatGap).not.toBeNull();
    expect(flatGap!).toBeCloseTo(3.0, 1);

    const uphill: TrackPoint[] = flat.map((p, i) => ({
      ...p,
      altitude_m: 100 + i * 2.4, // +8% grade
    }));
    const uphillGap = computeGradeAdjustedSpeedMps(uphill, "trail_running");
    expect(uphillGap).not.toBeNull();
    expect(uphillGap!).toBeGreaterThan(3.5);

    expect(computeGradeAdjustedSpeedMps(uphill, "cycling")).toBeNull();
  });
});
