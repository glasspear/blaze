import { describe, expect, it } from "vitest";
import type { WorkoutProgram } from "../types";
import {
  buildMonthWeeks,
  buildSingleWeek,
  classifySport,
  computeProgramTotals,
  formatCompactHours,
  formatProviderName,
  formatRangeHeading,
  formatShortDistance,
  startOfWeek,
} from "./calendar";

describe("startOfWeek & buildMonthWeeks", () => {
  it("aligns weeks to Monday or Sunday correctly across Dec 2026 -> Jan 2027", () => {
    // 2026-12-01 is a Tuesday
    expect(startOfWeek("2026-12-01", "monday")).toBe("2026-11-30");
    expect(startOfWeek("2026-12-01", "sunday")).toBe("2026-11-29");

    const monGrid = buildMonthWeeks("2026-12-19", "monday");
    expect(monGrid[0][0]).toBe("2026-11-30");
    expect(monGrid[monGrid.length - 1][6]).toBe("2027-01-03");
    expect(monGrid.every((row) => row.length === 7)).toBe(true);

    const sunGrid = buildMonthWeeks("2026-12-19", "sunday");
    expect(sunGrid[0][0]).toBe("2026-11-29");
    expect(sunGrid[sunGrid.length - 1][6]).toBe("2027-01-02");
  });

  it("includes leap day Feb 29, 2024", () => {
    const leapGrid = buildMonthWeeks("2024-02-15", "monday");
    const flat = leapGrid.flat();
    expect(flat).toContain("2024-02-29");
  });

  it("builds a single 7-day week starting on configured day", () => {
    const week = buildSingleWeek("2026-12-19", "monday");
    expect(week).toHaveLength(1);
    expect(week[0][0]).toBe("2026-12-14");
    expect(week[0][6]).toBe("2026-12-20");
  });
});

describe("classifySport", () => {
  it("classifies sports into calendar filter buckets", () => {
    expect(classifySport("running", "generic")).toBe("running");
    expect(classifySport("running", "trail")).toBe("trail");
    expect(classifySport("hiking")).toBe("trail");
    expect(classifySport("cycling", "indoor_cycling")).toBe("cycling");
    expect(classifySport("training", "strength")).toBe("training");
    expect(classifySport("rowing")).toBe("other");
  });
});

describe("computeProgramTotals", () => {
  it("expands repeat blocks and sums distance steps", () => {
    const program: WorkoutProgram = {
      name: "Threshold 3x10m",
      description: "",
      sport: "running",
      sub_sport: "generic",
      degraded: false,
      steps: [
        {
          index: 0,
          name: "Warmup",
          notes: "",
          end: { kind: "time_ms", ms: 900_000 }, // 15m
          target: { kind: "open" },
          intensity: "warmup",
          degraded: false,
        },
        {
          index: 1,
          name: "Work",
          notes: "",
          end: { kind: "time_ms", ms: 600_000 }, // 10m
          target: { kind: "heart_rate_zone", zone: 4 },
          intensity: "active",
          degraded: false,
        },
        {
          index: 2,
          name: "Float",
          notes: "",
          end: { kind: "time_ms", ms: 120_000 }, // 2m
          target: { kind: "open" },
          intensity: "recovery",
          degraded: false,
        },
        {
          index: 3,
          name: "Repeat",
          notes: "",
          end: { kind: "repeat", from_index: 1, count: 3 },
          target: { kind: "open" },
          intensity: "active",
          degraded: false,
        },
        {
          index: 4,
          name: "Cooldown",
          notes: "",
          end: { kind: "time_ms", ms: 600_000 }, // 10m
          target: { kind: "open" },
          intensity: "cooldown",
          degraded: false,
        },
        {
          index: 5,
          name: "Strides",
          notes: "",
          end: { kind: "distance_cm", cm: 40_000 }, // 400m
          target: { kind: "open" },
          intensity: "active",
          degraded: false,
        },
      ],
    };

    const totals = computeProgramTotals(program);
    // 15 + 3*(10+2) + 10 = 61 min = 3,660,000 ms
    expect(totals.timeMs).toBe(3_660_000);
    expect(totals.distM).toBe(400);
  });
});

describe("calendar formatters", () => {
  it("formats short distances, compact hours, providers, and headings", () => {
    expect(formatShortDistance(0, "km")).toBe("0");
    expect(formatShortDistance(5120, "km")).toBe("5.12 km");
    expect(formatShortDistance(12_340, "km")).toBe("12.3 km");
    expect(formatShortDistance(1609.344, "mi")).toBe("1.00 mi");

    expect(formatCompactHours(0)).toBe("0m");
    expect(formatCompactHours(45 * 60_000)).toBe("45m");
    expect(formatCompactHours(120 * 60_000)).toBe("2h");
    expect(formatCompactHours(135 * 60_000)).toBe("2h 15m");

    expect(formatProviderName("intervals_icu")).toBe("Intervals.icu");
    expect(formatProviderName("trainasone")).toBe("TrainAsONE");
    expect(formatProviderName("watch")).toBe("On Watch");

    const sameMonth = buildSingleWeek("2026-12-16", "monday");
    expect(formatRangeHeading("week", "2026-12-16", sameMonth)).toContain("14–20");

    const crossYear = buildSingleWeek("2026-12-30", "monday");
    expect(formatRangeHeading("week", "2026-12-30", crossYear)).toContain("2026");
    expect(formatRangeHeading("week", "2026-12-30", crossYear)).toContain("2027");

    expect(formatRangeHeading("month", "2026-12-15", buildMonthWeeks("2026-12-15", "monday"))).toContain(
      "2026"
    );
  });
});
