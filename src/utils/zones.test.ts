import { describe, expect, it } from "vitest";
import type { TrackPoint } from "../types";
import {
  computeIntensitySplit,
  computeTrackpointZones,
  DEFAULT_TRAINING_ZONES,
  formatHrZoneRange,
  formatPaceInput,
  formatPaceSec,
  formatPaceZoneRange,
  formatZoneDuration,
  hrZonesFromLthr,
  hrZonesFromMaxHr,
  paceZonesFromThreshold,
  parsePaceInput,
} from "./zones";

describe("zone preset calculators", () => {
  it("computes monotonic HR and Pace boundaries", () => {
    expect(hrZonesFromMaxHr(200)).toEqual([120, 140, 160, 180]);
    expect(hrZonesFromLthr(170)).toEqual([138, 151, 160, 170]);
    const pace = paceZonesFromThreshold(270);
    expect(pace[0]).toBeGreaterThan(pace[1]);
    expect(pace[1]).toBeGreaterThan(pace[2]);
    expect(pace[2]).toBeGreaterThan(pace[3]);
  });
});

describe("computeTrackpointZones", () => {
  const pts: TrackPoint[] = [
    {
      timestamp: null,
      elapsed_s: 0,
      lat: null,
      lon: null,
      distance_m: 0,
      speed_mps: 2.8,
      altitude_m: null,
      hr: 130,
      cadence: null,
    },
    {
      timestamp: null,
      elapsed_s: 15,
      lat: null,
      lon: null,
      distance_m: 50,
      speed_mps: 3.8,
      altitude_m: null,
      hr: 175,
      cadence: null,
    },
  ];

  it("buckets HR and running pace seconds accurately", () => {
    const run = computeTrackpointZones(pts, "running", DEFAULT_TRAINING_ZONES);
    expect(run.hrSeconds).toEqual([10, 0, 0, 0, 15]);
    expect(run.paceSeconds).toEqual([10, 0, 0, 0, 15]);
  });

  it("skips pace zones on non-running sports", () => {
    const bike = computeTrackpointZones(pts, "cycling", DEFAULT_TRAINING_ZONES);
    expect(bike.hrSeconds).toEqual([10, 0, 0, 0, 15]);
    expect(bike.paceSeconds).toEqual([0, 0, 0, 0, 0]);
  });
});

describe("zone formatters and intensity split", () => {
  it("formats durations, paces, and ranges", () => {
    expect(formatZoneDuration(0)).toBe("0s");
    expect(formatZoneDuration(45)).toBe("45s");
    expect(formatZoneDuration(150)).toBe("2m 30s");
    expect(formatZoneDuration(3900)).toBe("1h 5m");

    expect(formatPaceInput(270, "km")).toBe("4:30");
    expect(formatPaceSec(270, "km")).toBe("4:30/km");
    expect(parsePaceInput("4:30", "km")).toBe(270);
    expect(parsePaceInput("7:15", "mi")).toBeCloseTo(270, 0);
    expect(parsePaceInput("bad", "km")).toBeNull();

    expect(formatHrZoneRange(0, [138, 151, 160, 170])).toBe("≤ 138 bpm");
    expect(formatHrZoneRange(2, [138, 151, 160, 170])).toBe("152–160 bpm");
    expect(formatHrZoneRange(4, [138, 151, 160, 170])).toBe("> 170 bpm");
    expect(formatPaceZoneRange(0, [346, 307, 284, 267], "km")).toBe("> 5:46/km");
    expect(formatPaceZoneRange(4, [346, 307, 284, 267], "km")).toBe("≤ 4:27/km");
  });

  it("computes Easy / Moderate / Hard percentages summing to 100%", () => {
    expect(computeIntensitySplit([0, 0, 0, 0, 0])).toBeNull();
    expect(computeIntensitySplit([200, 600, 100, 80, 20])).toEqual({
      easyPct: 80,
      moderatePct: 10,
      hardPct: 10,
    });
  });
});
