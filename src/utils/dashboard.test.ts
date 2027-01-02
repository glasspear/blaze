import { describe, expect, it } from "vitest";
import type {
  ActivitySummary,
  AppDashboardData,
  PlannedWorkout,
  WatchWorkoutItem,
  WorkoutProgram,
} from "../types";
import {
  computeTrainingLoadRamp,
  computeWeekComparison,
  extractWatchAppGlanceMetrics,
  findGridDropTarget,
  moveCardId,
  reorderCardIds,
  resolveDashboardCardOrder,
  selectUpcomingWorkouts,
} from "./dashboard";

const EMPTY_PROGRAM: WorkoutProgram = {
  name: "Easy Run",
  description: "",
  sport: "running",
  sub_sport: "generic",
  steps: [],
  degraded: false,
};

function makeActivity(overrides: Partial<ActivitySummary>): ActivitySummary {
  return {
    id: overrides.id ?? "a1",
    sha256: "sha",
    started_at: overrides.started_at ?? "2026-12-20T10:00:00",
    name: overrides.name ?? "Run",
    sport: overrides.sport ?? "running",
    subsport: "generic",
    duration_ms: overrides.duration_ms ?? 1_800_000,
    elapsed_ms: overrides.elapsed_ms ?? 1_800_000,
    distance_m: overrides.distance_m ?? 5_000,
    avg_hr: 145,
    max_hr: 165,
    avg_speed_mps: 3.0,
    ascent_m: overrides.ascent_m ?? 40,
    descent_m: 40,
    calories: 350,
    has_gps: true,
    has_workout: false,
    raw_format: "fit",
    uploaded_intervals: false,
    uploaded_smashrun: false,
    gear_id: null,
  };
}

describe("computeWeekComparison", () => {
  it("groups activities by monday week and calculates delta percentage", () => {
    const acts = [
      makeActivity({ id: "t1", started_at: "2026-12-14T08:00:00", distance_m: 10_000, ascent_m: 50 }),
      makeActivity({ id: "t2", started_at: "2026-12-20T09:00:00", distance_m: 5_000, ascent_m: 30 }),
      makeActivity({ id: "l1", started_at: "2026-12-10T09:00:00", distance_m: 10_000 }),
    ];

    const res = computeWeekComparison(acts, "2026-12-20", "monday");
    expect(res.weekStart).toBe("2026-12-14");
    expect(res.weekEnd).toBe("2026-12-20");
    expect(res.thisWeek.distanceM).toBe(15_000);
    expect(res.thisWeek.count).toBe(2);
    expect(res.thisWeek.ascentM).toBe(80);
    expect(res.lastWeek.distanceM).toBe(10_000);
    expect(res.distanceDeltaPct).toBe(50);
    expect(res.days.find((d) => d.dayIso === "2026-12-20")?.isToday).toBe(true);
    expect(res.days.find((d) => d.dayIso === "2026-12-14")?.distanceM).toBe(10_000);
  });

  it("handles sunday week start and null delta when last week is empty", () => {
    const acts = [
      makeActivity({ id: "t1", started_at: "2026-12-20T09:00:00", distance_m: 6_000 }),
    ];
    const res = computeWeekComparison(acts, "2026-12-20", "sunday");
    expect(res.weekStart).toBe("2026-12-20");
    expect(res.weekEnd).toBe("2026-12-26");
    expect(res.thisWeek.distanceM).toBe(6_000);
    expect(res.distanceDeltaPct).toBeNull();
  });
});

describe("computeTrainingLoadRamp", () => {
  it("flags high ramp spike vs 28-day weekly average and steady otherwise", () => {
    const steadyActs = [
      makeActivity({ id: "w1", started_at: "2026-12-20T09:00:00", distance_m: 20_000, ascent_m: 200 }),
      makeActivity({ id: "w2", started_at: "2026-12-13T09:00:00", distance_m: 20_000, ascent_m: 200 }),
      makeActivity({ id: "w3", started_at: "2026-12-06T09:00:00", distance_m: 20_000, ascent_m: 200 }),
      makeActivity({ id: "w4", started_at: "2026-11-29T09:00:00", distance_m: 20_000, ascent_m: 200 }),
    ];
    const steady = computeTrainingLoadRamp(steadyActs, "2026-12-22");
    expect(steady.distRampPct).toBe(0);
    expect(steady.vertRampPct).toBe(0);
    expect(steady.status).toBe("steady");

    const spikeActs = [
      makeActivity({ id: "s1", started_at: "2026-12-20T09:00:00", distance_m: 40_000, ascent_m: 600 }),
      makeActivity({ id: "s2", started_at: "2026-12-13T09:00:00", distance_m: 15_000, ascent_m: 150 }),
      makeActivity({ id: "s3", started_at: "2026-12-06T09:00:00", distance_m: 15_000, ascent_m: 150 }),
      makeActivity({ id: "s4", started_at: "2026-11-29T09:00:00", distance_m: 15_000, ascent_m: 150 }),
    ];
    const spike = computeTrainingLoadRamp(spikeActs, "2026-12-22");
    expect(spike.distRampPct!).toBeGreaterThan(15);
    expect(spike.status).toBe("high");
  });
});

describe("selectUpcomingWorkouts", () => {
  it("filters past dates, deduplicates planned & watch workouts, and marks onWatch", () => {
    const planned: PlannedWorkout[] = [
      {
        provider_id: "intervals_icu",
        external_event_id: "old",
        date: "2026-12-19",
        name: "Past Run",
        description: "",
        sport: "running",
        program: EMPTY_PROGRAM,
        degraded_notes: [],
      },
      {
        provider_id: "intervals_icu",
        external_event_id: "today",
        date: "2026-12-20",
        name: "Tempo 30m",
        description: "",
        sport: "running",
        program: EMPTY_PROGRAM,
        degraded_notes: [],
      },
      {
        provider_id: "intervals_icu",
        external_event_id: "next",
        date: "2026-12-22",
        name: "Intervals",
        description: "",
        sport: "running",
        program: EMPTY_PROGRAM,
        degraded_notes: [],
      },
    ];
    const watchWorkouts: WatchWorkoutItem[] = [
      {
        watch_path: "/Workouts/Schedule/2026-12-20.fit",
        file_name: "2026-12-20.fit",
        scheduled_date: "2026-12-20",
        name: "tempo 30m",
        sport: "running",
        total_time_ms: 1_800_000,
        total_dist_cm: 0,
        step_count: 1,
        step_instances: 1,
        degraded: false,
        program: EMPTY_PROGRAM,
      },
      {
        watch_path: "/Workouts/Schedule/2026-12-24.fit",
        file_name: "2026-12-24.fit",
        scheduled_date: "2026-12-24",
        name: "Shakeout",
        sport: "running",
        total_time_ms: 1_200_000,
        total_dist_cm: 0,
        step_count: 1,
        step_instances: 1,
        degraded: false,
        program: EMPTY_PROGRAM,
      },
    ];

    const res = selectUpcomingWorkouts(planned, watchWorkouts, "2026-12-20", 4);
    expect(res.today).toHaveLength(1);
    expect(res.today[0].name).toBe("Tempo 30m");
    expect(res.today[0].onWatch).toBe(true);
    expect(res.upcoming.map((u) => u.name)).toEqual(["Intervals", "Shakeout"]);
    expect(res.upcoming[0].onWatch).toBe(false);
    expect(res.upcoming[1].onWatch).toBe(true);
  });
});

describe("extractWatchAppGlanceMetrics", () => {
  it("extracts formatted KPI values from snapshots and stream fallback up to maxItems", () => {
    const data: AppDashboardData = {
      summary: {
        app_id: "mend",
        name: "Mend",
        category: "Recovery",
        icon: "battery",
        accent: "teal",
        last_synced_at: "2026-12-20T08:00:00Z",
        total_records: 42,
        latest_day: "2026-12-20",
      },
      manifest: {
        schema_version: 1,
        app_id: "mend",
        name: "Mend",
        category: "Recovery",
        icon: "battery",
        accent: "teal",
        streams: [],
        widgets: [
          {
            type: "kpi_row",
            items: [
              { label: "Battery", stream: "live", field: "battery", unit: "%", color: "teal" },
              { label: "Stress", stream: "daily", field: "stress", unit: "" },
              { label: "Third", stream: "live", field: "third" },
            ],
          },
        ],
      },
      snapshots: {
        live: { battery: 78, third: 5 },
      },
      streams: {
        daily: [{ stress: 21 }, { stress: 34 }],
      },
      stream_counts: {
        daily: 2,
      },
    };

    const metrics = extractWatchAppGlanceMetrics(data, "dark", "#10B981", 2);
    expect(metrics).toHaveLength(2);
    expect(metrics[0].label).toBe("Battery");
    expect(metrics[0].value).toContain("78");
    expect(metrics[1].label).toBe("Stress");
    expect(metrics[1].value).toContain("34");
  });
});

describe("dashboard card ordering", () => {
  it("resolves saved order, filters hidden cards, and places new app cards after gear", () => {
    const saved = ["recent", "thisWeek", "hiddenCard", "gear", "zones", "recent"];
    const visible = ["weather", "thisWeek", "recent", "gear", "app:mend", "zones"];
    const result = resolveDashboardCardOrder(saved, visible);
    expect(result).toEqual(["weather", "recent", "thisWeek", "gear", "app:mend", "zones"]);
  });

  it("places new app card before zones when gear is hidden", () => {
    const result = resolveDashboardCardOrder(
      ["thisWeek", "zones"],
      ["thisWeek", "zones", "app:mend"]
    );
    expect(result).toEqual(["thisWeek", "app:mend", "zones"]);
  });

  it("reorders cards forward and backward and ignores missing or identical ids", () => {
    const base = ["a", "b", "c", "d"];
    expect(reorderCardIds(base, "a", "c")).toEqual(["b", "c", "a", "d"]);
    expect(reorderCardIds(base, "d", "b")).toEqual(["a", "d", "b", "c"]);
    expect(reorderCardIds(base, "b", "b")).toEqual(base);
    expect(reorderCardIds(base, "missing", "b")).toEqual(base);
  });

  it("moves cards up and down with edge clamping", () => {
    const base = ["a", "b", "c"];
    expect(moveCardId(base, "a", -1)).toEqual(["a", "b", "c"]);
    expect(moveCardId(base, "a", 1)).toEqual(["b", "a", "c"]);
    expect(moveCardId(base, "c", -1)).toEqual(["a", "c", "b"]);
    expect(moveCardId(base, "c", 1)).toEqual(["a", "b", "c"]);
    expect(moveCardId(base, "missing", 1)).toEqual(base);
  });

  it("swaps short card down over tall card without oscillating back", () => {
    const beforeRects = [
      { id: "short", left: 0, top: 0, right: 400, bottom: 120, width: 400, height: 120 },
      { id: "tall", left: 0, top: 136, right: 400, bottom: 536, width: 400, height: 400 },
    ];
    expect(
      findGridDropTarget({
        order: ["short", "tall"],
        dragId: "short",
        rects: beforeRects,
        pointerX: 200,
        pointerY: 200,
        dx: 0,
        dy: 12,
      })
    ).toBe("tall");

    // After swapping, moving further downward inside the tall card must not swap back.
    const afterRects = [
      { id: "tall", left: 0, top: 0, right: 400, bottom: 400, width: 400, height: 400 },
      { id: "short", left: 0, top: 416, right: 400, bottom: 536, width: 400, height: 120 },
    ];
    expect(
      findGridDropTarget({
        order: ["tall", "short"],
        dragId: "short",
        rects: afterRects,
        pointerX: 200,
        pointerY: 240,
        dx: 0,
        dy: 12,
      })
    ).toBeNull();
  });

  it("swaps horizontally across same-row 2-column cards", () => {
    const rects = [
      { id: "left", left: 0, top: 0, right: 300, bottom: 180, width: 300, height: 180 },
      { id: "right", left: 316, top: 0, right: 616, bottom: 180, width: 300, height: 180 },
    ];
    expect(
      findGridDropTarget({
        order: ["left", "right"],
        dragId: "left",
        rects,
        pointerX: 380,
        pointerY: 40,
        dx: 10,
        dy: 0,
      })
    ).toBe("right");
    expect(
      findGridDropTarget({
        order: ["left", "right"],
        dragId: "right",
        rects,
        pointerX: 240,
        pointerY: 40,
        dx: -10,
        dy: 0,
      })
    ).toBe("left");
  });

  it("stays stable in the 16px grid gap and swaps once past threshold", () => {
    const rects = [
      { id: "top", left: 0, top: 0, right: 300, bottom: 180, width: 300, height: 180 },
      { id: "right", left: 316, top: 0, right: 616, bottom: 180, width: 300, height: 180 },
    ];
    expect(
      findGridDropTarget({
        order: ["top", "right"],
        dragId: "top",
        rects,
        pointerX: 308,
        pointerY: 90,
        dx: 8,
        dy: 0,
      })
    ).toBeNull();
    expect(
      findGridDropTarget({
        order: ["top", "right"],
        dragId: "top",
        rects,
        pointerX: 360,
        pointerY: 90,
        dx: 10,
        dy: 0,
      })
    ).toBe("right");
    expect(
      findGridDropTarget({
        order: ["top", "right"],
        dragId: "top",
        rects,
        pointerX: 360,
        pointerY: 90,
        dx: -8,
        dy: 0,
      })
    ).toBeNull();
  });
});
