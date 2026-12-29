import { describe, expect, it } from "vitest";
import {
  computeCoursePacing,
  formatClock,
  minettiCostRatio,
  parseGoalTimeSec,
} from "./pacing";
import type { RoutePoint } from "../types";

describe("course pacing", () => {
  it("increases energy cost on uphill gradients", () => {
    expect(minettiCostRatio(0)).toBeCloseTo(1.0, 2);
    expect(minettiCostRatio(0.1)).toBeGreaterThan(1.6);
    expect(minettiCostRatio(-0.08)).toBeLessThan(1.0);
  });

  it("parses and formats goal clock times", () => {
    expect(parseGoalTimeSec("2:30:00")).toBe(9000);
    expect(parseGoalTimeSec("45:10")).toBe(2710);
    expect(parseGoalTimeSec("bad")).toBeNull();
    expect(formatClock(9000)).toBe("2:30:00");
    expect(formatClock(315)).toBe("5:15");
  });

  it("sums split ETAs to exact goal time and slows uphill segments", () => {
    const pts: RoutePoint[] = [
      { lat: 45.0, lon: -64.5, ele_m: 100, cum_dist_m: 0 },
      { lat: 45.009, lon: -64.5, ele_m: 180, cum_dist_m: 1000 },
      { lat: 45.018, lon: -64.5, ele_m: 180, cum_dist_m: 2000 },
    ];
    const rows = computeCoursePacing(pts, [], [], 600, "km", "balanced", "even");
    expect(rows.length).toBe(2);
    expect(rows[0].targetPaceSecPerKm).toBeGreaterThan(rows[1].targetPaceSecPerKm);
    expect(rows[rows.length - 1].etaSec).toBeCloseTo(600, 1);
  });
});
