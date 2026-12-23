import { describe, expect, it } from "vitest";
import {
  compileBuilderToProgram,
  defaultStep,
  estimateBuilderTotals,
  type BuilderNode,
} from "./workoutBuilder";

describe("workoutBuilder", () => {
  it("compiles repeat blocks with exact from_index and count", () => {
    const nodes: BuilderNode[] = [
      { kind: "step", step: { ...defaultStep("warmup"), durationSec: 300 } },
      {
        kind: "repeat",
        id: "r1",
        count: 5,
        steps: [
          { ...defaultStep("active", "1K Rep"), endKind: "distance", distanceM: 1000 },
          { ...defaultStep("recovery", "Jog"), endKind: "time", durationSec: 90 },
        ],
      },
      { kind: "step", step: { ...defaultStep("cooldown"), durationSec: 300 } },
    ];

    const prog = compileBuilderToProgram("5x1K", "", "running", "generic", nodes, "km");
    expect(prog.steps.length).toBe(5);
    expect(prog.steps[3].end).toEqual({ kind: "repeat", from_index: 1, count: 5 });
    expect(prog.steps.map((s) => s.index)).toEqual([0, 1, 2, 3, 4]);

    const totals = estimateBuilderTotals(nodes);
    expect(totals.totalTimeMs).toBe((300 + 5 * 90 + 300) * 1000);
    expect(totals.totalDistM).toBe(5000);
    expect(totals.stepInstances).toBe(12);
    expect(totals.fitStepCount).toBe(5);
  });

  it("converts pace targets to speed_mmps with low <= high", () => {
    const nodes: BuilderNode[] = [
      {
        kind: "step",
        step: {
          ...defaultStep("active"),
          targetKind: "pace",
          paceSlowSecPerUnit: 300, // 5:00/km -> 3333 mm/s
          paceFastSecPerUnit: 270, // 4:30/km -> 3704 mm/s
        },
      },
    ];
    const progKm = compileBuilderToProgram("Pace", "", "running", "generic", nodes, "km");
    expect(progKm.steps[0].target).toEqual({
      kind: "speed_mmps",
      low: 3333,
      high: 3704,
    });

    const progMi = compileBuilderToProgram("Pace Mi", "", "running", "generic", nodes, "mi");
    expect(progMi.steps[0].target.kind).toBe("speed_mmps");
    if (progMi.steps[0].target.kind === "speed_mmps") {
      expect(progMi.steps[0].target.low).toBeLessThanOrEqual(progMi.steps[0].target.high);
    }
  });
});
