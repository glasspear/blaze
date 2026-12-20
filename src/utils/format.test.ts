import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatDistance,
  formatDurationMs,
  formatMetricValue,
  formatPace,
  formatStepEnd,
  formatStepTarget,
  localTodayIso,
} from "./format";

describe("formatDurationMs", () => {
  it("formats minutes and seconds under one hour", () => {
    expect(formatDurationMs(0)).toBe("0:00");
    expect(formatDurationMs(125_000)).toBe("2:05");
  });

  it("formats hours, minutes, and seconds at or over one hour", () => {
    expect(formatDurationMs(3_661_000)).toBe("1:01:01");
  });
});

describe("formatDistance", () => {
  it("formats metric and imperial distances", () => {
    expect(formatDistance(10_000, "km")).toBe("10.00 km");
    expect(formatDistance(1609.344, "mi")).toBe("1.00 mi");
  });
});

describe("formatPace", () => {
  it("returns placeholder for missing or zero speed", () => {
    expect(formatPace(null, "km")).toBe("--:--");
    expect(formatPace(0.05, "mi")).toBe("--:--");
  });

  it("formats running pace in km and mi", () => {
    expect(formatPace(1000 / 300, "km")).toBe("5:00/km");
    expect(formatPace(1609.344 / 480, "mi")).toBe("8:00/mi");
  });
});

describe("formatStepEnd & formatStepTarget", () => {
  it("formats all step end kinds", () => {
    expect(formatStepEnd({ kind: "time_ms", ms: 600_000 }, "km")).toBe("10:00");
    expect(formatStepEnd({ kind: "distance_cm", cm: 40_000 }, "km")).toBe("0.40 km");
    expect(formatStepEnd({ kind: "open" }, "km")).toBe("Lap button");
    expect(formatStepEnd({ kind: "repeat", from_index: 1, count: 4 }, "km")).toBe(
      "Repeat 4× (from #2)"
    );
  });

  it("formats all step target kinds", () => {
    expect(formatStepTarget({ kind: "open" }, "km")).toBe("Open");
    expect(formatStepTarget({ kind: "heart_rate_zone", zone: 2 }, "km")).toBe("HR Zone 2");
    expect(formatStepTarget({ kind: "heart_rate_bpm", low: 140, high: 155 }, "km")).toBe(
      "140–155 bpm"
    );
    expect(formatStepTarget({ kind: "heart_rate_pct_max", low: 70, high: 80 }, "km")).toBe(
      "70–80% max HR"
    );
    expect(formatStepTarget({ kind: "speed_mmps", low: 3333, high: 4000 }, "km")).toBe(
      "4:10/km – 5:00/km"
    );
  });
});

describe("formatBytes, formatMetricValue, localTodayIso", () => {
  it("formats byte sizes", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 KB");
    expect(formatBytes(2 * 1024 * 1024)).toBe("2.0 MB");
  });

  it("formats watch app metrics safely", () => {
    expect(formatMetricValue(null)).toBe("--");
    expect(formatMetricValue(82.4, "percent")).toBe("82%");
    expect(formatMetricValue(465, "duration_min")).toBe("7h 45m");
    expect(formatMetricValue(1, "enum_label", null, { "1": "Fresh" })).toBe("Fresh");
    expect(formatMetricValue(76.24, "number", "pts")).toBe("76.2 pts");
    expect(formatMetricValue(1200, "integer", "m")).toBe("1,200 m");
  });

  it("returns local YYYY-MM-DD", () => {
    expect(localTodayIso()).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });
});
