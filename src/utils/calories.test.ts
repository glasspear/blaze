import { describe, expect, it } from "vitest";
import {
  cmToFeetInches,
  computeBmrKcal,
  computeDailyEnergySummary,
  estimateActivityCalories,
  feetInchesToCm,
} from "./calories";
import type { ActivitySummary } from "../types";

describe("calories", () => {
  it("prefers recorded FIT calories over estimates", () => {
    const res = estimateActivityCalories({
      recorded: 480,
      sport: "running",
      durationMs: 1_800_000,
      distanceM: 5_000,
      avgHr: 155,
      weightKg: 70,
      birthYear: 1990,
      sex: "male",
      currentYear: 2026,
    });
    expect(res?.kcal).toBe(480);
    expect(res?.estimated).toBe(false);
    expect(res?.method).toBe("recorded");
  });

  it("estimates via Keytel HR and falls back to distance/MET", () => {
    const hrEst = estimateActivityCalories({
      recorded: null,
      sport: "running",
      durationMs: 1_800_000,
      distanceM: 5_000,
      avgHr: 155,
      weightKg: 70,
      birthYear: 1990,
      sex: "male",
      currentYear: 2026,
    });
    expect(hrEst?.estimated).toBe(true);
    expect(hrEst?.method).toBe("hr_keytel");
    expect(hrEst?.kcal).toBeGreaterThan(250);

    const distEst = estimateActivityCalories({
      recorded: null,
      sport: "running",
      durationMs: 3_000_000,
      distanceM: 10_000,
      avgHr: null,
      weightKg: 70,
      currentYear: 2026,
    });
    expect(distEst?.method).toBe("distance");
    expect(distEst?.kcal).toBe(725);
  });

  it("computes BMR and daily TDEE with wellness weight and intake", () => {
    const bmr = computeBmrKcal(70, 175, 1990, "male", 2026);
    expect(bmr).toBeCloseTo(1618.75, 1);

    const acts: ActivitySummary[] = [
      {
        id: "a1",
        sha256: "s1",
        started_at: "2026-12-26T12:00:00Z",
        name: "Morning Run",
        sport: "running",
        subsport: "generic",
        duration_ms: 1_800_000,
        elapsed_ms: 1_800_000,
        distance_m: 5_000,
        avg_hr: null,
        max_hr: null,
        avg_speed_mps: null,
        ascent_m: null,
        descent_m: null,
        calories: 350,
        has_gps: true,
        has_workout: false,
        raw_format: "fit",
        gear_id: null,
        exclude_from_pr: false,
        uploaded_intervals: false,
        uploaded_smashrun: false,
      },
    ];
    const summary = computeDailyEnergySummary({
      todayIso: "2026-12-26",
      activities: acts,
      wellnessDays: [
        {
          day_iso: "2026-12-26",
          weight_kg: 70,
          body_fat_pct: null,
          resting_hr: null,
          hrv_rmssd: null,
          sleep_secs: null,
          steps: null,
          spo2_pct: null,
          respiratory_rate: null,
          kcal_consumed: 2300,
          protein_g: null,
          carbs_g: null,
          fat_g: null,
          hydration_ml: null,
          source: "Test",
          pushed_intervals_at: null,
          updated_at: "",
        },
      ],
      athlete: {
        weight_kg: null,
        height_cm: 175,
        birth_year: 1990,
        sex: "male",
        activity_level: "lightly_active",
        sync_weight_from_wellness: true,
      },
    });
    expect(summary).not.toBeNull();
    expect(summary!.activityKcal).toBe(350);
    expect(summary!.baselineKcal).toBe(Math.round(1618.75 * 1.3));
    expect(summary!.tdeeKcal).toBe(summary!.baselineKcal + 350);
    expect(summary!.netBalanceKcal).toBe(2300 - summary!.tdeeKcal);
  });

  it("converts height between cm and ft/in cleanly", () => {
    expect(cmToFeetInches(177.8)).toEqual({ feet: 5, inches: 10 });
    expect(feetInchesToCm(5, 10)).toBeCloseTo(177.8, 1);
    expect(cmToFeetInches(182.9)).toEqual({ feet: 6, inches: 0 });
    expect(feetInchesToCm(6, 0)).toBeCloseTo(182.9, 1);
  });
});
