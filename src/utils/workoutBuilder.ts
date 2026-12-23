import type { StepEnd, StepTarget, WorkoutProgram, WorkoutStep } from "../types";

export type BuilderIntensity = "warmup" | "active" | "recovery" | "rest" | "cooldown";
export type BuilderEndKind = "time" | "distance" | "open";
export type BuilderTargetKind = "open" | "hr_zone" | "hr_bpm" | "pace";

export interface BuilderStep {
  id: string;
  name: string;
  intensity: BuilderIntensity;
  endKind: BuilderEndKind;
  durationSec: number;
  distanceM: number;
  targetKind: BuilderTargetKind;
  hrZone: number;
  hrLow: number;
  hrHigh: number;
  paceSlowSecPerUnit: number;
  paceFastSecPerUnit: number;
  notes: string;
}

export type BuilderNode =
  | { kind: "step"; step: BuilderStep }
  | { kind: "repeat"; id: string; count: number; steps: BuilderStep[] };

let nextUid = 1;
export function newBuilderId(prefix = "wb"): string {
  return `${prefix}_${nextUid++}_${Date.now().toString(36)}`;
}

export function defaultStep(intensity: BuilderIntensity, name?: string): BuilderStep {
  const defaults: Record<BuilderIntensity, { name: string; durationSec: number; hrZone: number }> = {
    warmup: { name: "Warm Up", durationSec: 600, hrZone: 2 },
    active: { name: "Active", durationSec: 300, hrZone: 4 },
    recovery: { name: "Recovery", durationSec: 120, hrZone: 2 },
    rest: { name: "Rest", durationSec: 60, hrZone: 1 },
    cooldown: { name: "Cool Down", durationSec: 600, hrZone: 1 },
  };
  const d = defaults[intensity];
  return {
    id: newBuilderId("s"),
    name: name ?? d.name,
    intensity,
    endKind: "time",
    durationSec: d.durationSec,
    distanceM: 1000,
    targetKind: "open",
    hrZone: d.hrZone,
    hrLow: 140,
    hrHigh: 155,
    paceSlowSecPerUnit: 300,
    paceFastSecPerUnit: 270,
    notes: "",
  };
}

function buildStepEnd(step: BuilderStep): StepEnd {
  if (step.endKind === "distance") {
    return { kind: "distance_cm", cm: Math.max(100, Math.round(step.distanceM * 100)) };
  }
  if (step.endKind === "open") {
    return { kind: "open" };
  }
  return { kind: "time_ms", ms: Math.max(1000, Math.round(step.durationSec * 1000)) };
}

function buildStepTarget(step: BuilderStep, units: "km" | "mi"): StepTarget {
  switch (step.targetKind) {
    case "hr_zone":
      return { kind: "heart_rate_zone", zone: Math.max(1, Math.min(5, Math.round(step.hrZone))) };
    case "hr_bpm": {
      const lo = Math.max(40, Math.min(230, Math.round(Math.min(step.hrLow, step.hrHigh))));
      const hi = Math.max(lo, Math.min(230, Math.round(Math.max(step.hrLow, step.hrHigh))));
      return { kind: "heart_rate_bpm", low: lo, high: hi };
    }
    case "pace": {
      const unitM = units === "mi" ? 1609.344 : 1000;
      const slowSec = Math.max(120, Math.max(step.paceSlowSecPerUnit, step.paceFastSecPerUnit));
      const fastSec = Math.max(120, Math.min(step.paceSlowSecPerUnit, step.paceFastSecPerUnit));
      const lowMmps = Math.round((unitM / slowSec) * 1000);
      const highMmps = Math.round((unitM / fastSec) * 1000);
      return { kind: "speed_mmps", low: Math.min(lowMmps, highMmps), high: Math.max(lowMmps, highMmps) };
    }
    default:
      return { kind: "open" };
  }
}

export function compileBuilderToProgram(
  name: string,
  description: string,
  sport: string,
  subSport: string,
  nodes: BuilderNode[],
  units: "km" | "mi"
): WorkoutProgram {
  const steps: WorkoutStep[] = [];

  for (const node of nodes) {
    if (node.kind === "step") {
      steps.push({
        index: steps.length,
        name: node.step.name.trim() || node.step.intensity,
        notes: node.step.notes.trim(),
        end: buildStepEnd(node.step),
        target: buildStepTarget(node.step, units),
        intensity: node.step.intensity,
        degraded: false,
      });
    } else if (node.steps.length > 0) {
      const fromIndex = steps.length;
      for (const s of node.steps) {
        steps.push({
          index: steps.length,
          name: s.name.trim() || s.intensity,
          notes: s.notes.trim(),
          end: buildStepEnd(s),
          target: buildStepTarget(s, units),
          intensity: s.intensity,
          degraded: false,
        });
      }
      steps.push({
        index: steps.length,
        name: `Repeat ${node.count}x`,
        notes: "",
        end: { kind: "repeat", from_index: fromIndex, count: Math.max(1, Math.min(99, Math.round(node.count))) },
        target: { kind: "open" },
        intensity: "active",
        degraded: false,
      });
    }
  }

  return {
    name: name.trim() || "Custom Workout",
    description: description.trim(),
    sport,
    sub_sport: subSport,
    steps,
    degraded: false,
  };
}

export function expandBuilderSteps(nodes: BuilderNode[]): BuilderStep[] {
  const out: BuilderStep[] = [];
  for (const node of nodes) {
    if (node.kind === "step") {
      out.push(node.step);
    } else {
      const count = Math.max(1, Math.min(99, Math.round(node.count)));
      for (let i = 0; i < count; i++) {
        for (const s of node.steps) out.push(s);
      }
    }
  }
  return out;
}

export function estimateBuilderTotals(nodes: BuilderNode[]): {
  totalTimeMs: number;
  totalDistM: number;
  stepInstances: number;
  fitStepCount: number;
} {
  let totalTimeMs = 0;
  let totalDistM = 0;
  let stepInstances = 0;
  let fitStepCount = 0;

  for (const node of nodes) {
    if (node.kind === "step") {
      fitStepCount += 1;
      stepInstances += 1;
      if (node.step.endKind === "time") totalTimeMs += node.step.durationSec * 1000;
      if (node.step.endKind === "distance") totalDistM += node.step.distanceM;
    } else if (node.steps.length > 0) {
      const count = Math.max(1, Math.min(99, Math.round(node.count)));
      fitStepCount += node.steps.length + 1;
      stepInstances += node.steps.length * count;
      for (const s of node.steps) {
        if (s.endKind === "time") totalTimeMs += s.durationSec * 1000 * count;
        if (s.endKind === "distance") totalDistM += s.distanceM * count;
      }
    }
  }

  return { totalTimeMs, totalDistM, stepInstances, fitStepCount };
}

export function formatSecMMSS(sec: number): string {
  const clamped = Math.max(0, Math.round(sec));
  const m = Math.floor(clamped / 60);
  const s = clamped % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

export function parseMMSSToSec(input: string, fallback: number): number {
  const trimmed = input.trim();
  if (!trimmed) return fallback;
  if (trimmed.includes(":")) {
    const [mStr, sStr] = trimmed.split(":");
    const m = Number(mStr);
    const s = Number(sStr);
    if (Number.isFinite(m) && Number.isFinite(s) && m >= 0 && s >= 0) {
      return Math.max(1, Math.round(m * 60 + s));
    }
    return fallback;
  }
  const n = Number(trimmed);
  return Number.isFinite(n) && n > 0 ? Math.round(n) : fallback;
}

export interface WorkoutTemplate {
  id: string;
  label: string;
  name: string;
  sport: string;
  subSport: string;
  build: () => BuilderNode[];
}

export const WORKOUT_TEMPLATES: WorkoutTemplate[] = [
  {
    id: "easy_run",
    label: "Easy Run",
    name: "Easy Run 40m",
    sport: "running",
    subSport: "generic",
    build: () => [
      { kind: "step", step: { ...defaultStep("warmup", "Easy Warm Up"), durationSec: 300, targetKind: "hr_zone", hrZone: 2 } },
      { kind: "step", step: { ...defaultStep("active", "Steady Easy"), durationSec: 1800, targetKind: "hr_zone", hrZone: 2 } },
      { kind: "step", step: { ...defaultStep("cooldown", "Cool Down"), durationSec: 300, targetKind: "hr_zone", hrZone: 1 } },
    ],
  },
  {
    id: "5x1k",
    label: "5x1K Threshold",
    name: "5x1K Threshold",
    sport: "running",
    subSport: "generic",
    build: () => [
      { kind: "step", step: { ...defaultStep("warmup", "Warm Up"), durationSec: 600, targetKind: "hr_zone", hrZone: 2 } },
      {
        kind: "repeat",
        id: newBuilderId("rep"),
        count: 5,
        steps: [
          { ...defaultStep("active", "1K Threshold"), endKind: "distance", distanceM: 1000, targetKind: "hr_zone", hrZone: 4 },
          { ...defaultStep("recovery", "Easy Jog"), endKind: "time", durationSec: 90, targetKind: "hr_zone", hrZone: 2 },
        ],
      },
      { kind: "step", step: { ...defaultStep("cooldown", "Cool Down"), durationSec: 600, targetKind: "hr_zone", hrZone: 1 } },
    ],
  },
  {
    id: "30_30",
    label: "30/30 Intervals",
    name: "10x 30/30 Intervals",
    sport: "running",
    subSport: "track",
    build: () => [
      { kind: "step", step: { ...defaultStep("warmup", "Warm Up"), durationSec: 600, targetKind: "hr_zone", hrZone: 2 } },
      {
        kind: "repeat",
        id: newBuilderId("rep"),
        count: 10,
        steps: [
          { ...defaultStep("active", "Hard Surge"), durationSec: 30, targetKind: "hr_zone", hrZone: 5 },
          { ...defaultStep("recovery", "Float"), durationSec: 30, targetKind: "open" },
        ],
      },
      { kind: "step", step: { ...defaultStep("cooldown", "Cool Down"), durationSec: 600, targetKind: "hr_zone", hrZone: 1 } },
    ],
  },
  {
    id: "tempo",
    label: "Progressive Tempo",
    name: "Progressive Tempo",
    sport: "running",
    subSport: "generic",
    build: () => [
      { kind: "step", step: { ...defaultStep("warmup", "Warm Up"), durationSec: 600, targetKind: "hr_zone", hrZone: 2 } },
      { kind: "step", step: { ...defaultStep("active", "Steady Z3"), durationSec: 600, targetKind: "hr_zone", hrZone: 3 } },
      { kind: "step", step: { ...defaultStep("active", "Tempo Z4"), durationSec: 600, targetKind: "hr_zone", hrZone: 4 } },
      { kind: "step", step: { ...defaultStep("cooldown", "Cool Down"), durationSec: 600, targetKind: "hr_zone", hrZone: 1 } },
    ],
  },
  {
    id: "hills",
    label: "Trail Hill Repeats",
    name: "6x Hill Repeats",
    sport: "running",
    subSport: "trail",
    build: () => [
      { kind: "step", step: { ...defaultStep("warmup", "Easy Trail WU"), durationSec: 600, targetKind: "hr_zone", hrZone: 2 } },
      {
        kind: "repeat",
        id: newBuilderId("rep"),
        count: 6,
        steps: [
          { ...defaultStep("active", "Uphill Effort"), durationSec: 60, targetKind: "hr_zone", hrZone: 4 },
          { ...defaultStep("recovery", "Downhill Walk/Jog"), durationSec: 90, targetKind: "hr_zone", hrZone: 2 },
        ],
      },
      { kind: "step", step: { ...defaultStep("cooldown", "Cool Down"), durationSec: 600, targetKind: "hr_zone", hrZone: 1 } },
    ],
  },
];
