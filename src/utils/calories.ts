import type { ActivitySummary, AthleteProfile, WellnessDay } from "../types";
import { addDays, getActivityLocalDay } from "./calendar";

export const DEFAULT_ATHLETE_PROFILE: AthleteProfile = {
  weight_kg: null,
  height_cm: null,
  birth_year: null,
  sex: "unspecified",
  activity_level: "lightly_active",
  sync_weight_from_wellness: true,
};

export interface CalorieEstimate {
  kcal: number;
  estimated: boolean;
  method: "recorded" | "hr_keytel" | "distance" | "met";
  label: string;
}

export function cmToFeetInches(cm: number): { feet: number; inches: number } {
  const totalIn = Math.round(cm / 2.54);
  return { feet: Math.floor(totalIn / 12), inches: totalIn % 12 };
}

export function feetInchesToCm(feet: number, inches: number): number {
  return Number(((feet * 12 + inches) * 2.54).toFixed(1));
}

export function resolveEffectiveWeightKg(
  athlete: AthleteProfile | undefined,
  latestWellnessWeightKg: number | null | undefined
): { weightKg: number | null; source: "wellness" | "profile" | null } {
  const profile = athlete ?? DEFAULT_ATHLETE_PROFILE;
  if (
    profile.sync_weight_from_wellness &&
    latestWellnessWeightKg != null &&
    latestWellnessWeightKg >= 20 &&
    latestWellnessWeightKg <= 300
  ) {
    return { weightKg: latestWellnessWeightKg, source: "wellness" };
  }
  if (profile.weight_kg != null && profile.weight_kg >= 20 && profile.weight_kg <= 300) {
    return { weightKg: profile.weight_kg, source: "profile" };
  }
  if (
    latestWellnessWeightKg != null &&
    latestWellnessWeightKg >= 20 &&
    latestWellnessWeightKg <= 300
  ) {
    return { weightKg: latestWellnessWeightKg, source: "wellness" };
  }
  return { weightKg: null, source: null };
}

export function baselineMultiplier(activityLevel: string | undefined): number {
  switch ((activityLevel ?? "").trim().toLowerCase()) {
    case "sedentary":
      return 1.2;
    case "active":
      return 1.4;
    case "very_active":
      return 1.5;
    default:
      return 1.3;
  }
}

export function computeBmrKcal(
  weightKg: number,
  heightCm: number | null | undefined,
  birthYear: number | null | undefined,
  sex: string | undefined,
  currentYear: number = new Date().getFullYear()
): number {
  const h = heightCm != null && heightCm >= 100 && heightCm <= 250 ? heightCm : 172;
  const age =
    birthYear != null ? Math.min(100, Math.max(12, currentYear - birthYear)) : 35;
  const base = 10 * weightKg + 6.25 * h - 5 * age;
  const s = (sex ?? "").trim().toLowerCase();
  if (s === "male") return base + 5;
  if (s === "female") return base - 161;
  return base - 78;
}

export function estimateActivityCalories(params: {
  recorded: number | null | undefined;
  sport: string;
  durationMs: number;
  distanceM: number;
  avgHr: number | null | undefined;
  weightKg: number | null | undefined;
  birthYear?: number | null;
  sex?: string;
  currentYear?: number;
}): CalorieEstimate | null {
  if (params.recorded != null && params.recorded > 0) {
    return {
      kcal: Math.round(params.recorded),
      estimated: false,
      method: "recorded",
      label: "Recorded by device",
    };
  }
  const kg = params.weightKg;
  if (kg == null || kg < 20 || kg > 300) return null;
  const minutes = params.durationMs / 60_000;
  if (minutes <= 0) return null;
  const currentYear = params.currentYear ?? new Date().getFullYear();

  if (params.avgHr != null && params.avgHr >= 70 && params.durationMs >= 60_000) {
    const age =
      params.birthYear != null
        ? Math.min(100, Math.max(12, currentYear - params.birthYear))
        : 35;
    const hr = params.avgHr;
    const maleKj = -55.0969 + 0.6309 * hr + 0.1988 * kg + 0.2017 * age;
    const femaleKj = -20.4022 + 0.4472 * hr - 0.1263 * kg + 0.074 * age;
    const s = (params.sex ?? "").trim().toLowerCase();
    const kjPerMin = s === "male" ? maleKj : s === "female" ? femaleKj : (maleKj + femaleKj) * 0.5;
    const kcal = (kjPerMin / 4.184) * minutes;
    if (Number.isFinite(kcal) && kcal >= 5) {
      return {
        kcal: Math.round(kcal),
        estimated: true,
        method: "hr_keytel",
        label: `Estimated via HR (${kg.toFixed(1)} kg)`,
      };
    }
  }

  const sport = params.sport.trim().toLowerCase();
  const isRun =
    sport.includes("run") || sport === "treadmill" || sport === "track" || sport === "street";
  const isCycle = sport.includes("cycl") || sport.includes("bik") || sport.includes("ride");

  if (isRun && params.distanceM >= 200) {
    const kcal = 1.036 * kg * (params.distanceM / 1000);
    return {
      kcal: Math.round(kcal),
      estimated: true,
      method: "distance",
      label: `Estimated via distance (${kg.toFixed(1)} kg)`,
    };
  }
  if (isCycle && params.distanceM >= 500) {
    const kcal = 0.45 * kg * (params.distanceM / 1000);
    return {
      kcal: Math.round(kcal),
      estimated: true,
      method: "distance",
      label: `Estimated via distance (${kg.toFixed(1)} kg)`,
    };
  }

  const met =
    sport.includes("strength") || sport.includes("weight")
      ? 5.0
      : sport.includes("stretch") || sport.includes("yoga") || sport.includes("flexib")
      ? 2.5
      : sport.includes("hik")
      ? 6.0
      : sport.includes("walk")
      ? 3.5
      : isCycle
      ? 7.5
      : isRun
      ? 9.8
      : 4.5;
  const kcal = met * kg * (minutes / 60);
  if (Number.isFinite(kcal) && kcal >= 1) {
    return {
      kcal: Math.round(kcal),
      estimated: true,
      method: "met",
      label: `Estimated via MET (${kg.toFixed(1)} kg)`,
    };
  }
  return null;
}

export interface DailyEnergySummary {
  dayIso: string;
  weightKg: number;
  weightSource: "wellness" | "profile";
  bmrKcal: number;
  baselineKcal: number;
  activityKcal: number;
  activityEstimated: boolean;
  tdeeKcal: number;
  intakeKcal: number | null;
  netBalanceKcal: number | null;
  avg7dTdeeKcal: number;
}

export function computeDailyEnergySummary(params: {
  todayIso: string;
  activities: ActivitySummary[];
  wellnessDays: WellnessDay[];
  athlete: AthleteProfile | undefined;
}): DailyEnergySummary | null {
  const latestWeightRow = params.wellnessDays.find((d) => d.weight_kg != null && d.weight_kg > 20);
  const { weightKg, source } = resolveEffectiveWeightKg(
    params.athlete,
    latestWeightRow?.weight_kg ?? null
  );
  if (weightKg == null || source == null) return null;

  const profile = params.athlete ?? DEFAULT_ATHLETE_PROFILE;
  const currentYear = Number(params.todayIso.slice(0, 4)) || new Date().getFullYear();
  const bmrKcal = computeBmrKcal(
    weightKg,
    profile.height_cm,
    profile.birth_year,
    profile.sex,
    currentYear
  );
  const baselineKcal = Math.round(bmrKcal * baselineMultiplier(profile.activity_level));

  const burnByDay = new Map<string, { kcal: number; anyEst: boolean }>();
  const start7Iso = addDays(params.todayIso, -6);

  for (const act of params.activities) {
    const day = getActivityLocalDay(act.started_at);
    if (!day || day < start7Iso || day > params.todayIso) continue;
    const est = estimateActivityCalories({
      recorded: act.calories,
      sport: act.sport,
      durationMs: act.duration_ms,
      distanceM: act.distance_m,
      avgHr: act.avg_hr,
      weightKg,
      birthYear: profile.birth_year,
      sex: profile.sex,
      currentYear,
    });
    if (!est) continue;
    const prev = burnByDay.get(day) ?? { kcal: 0, anyEst: false };
    burnByDay.set(day, { kcal: prev.kcal + est.kcal, anyEst: prev.anyEst || est.estimated });
  }

  const todayBurn = burnByDay.get(params.todayIso) ?? { kcal: 0, anyEst: false };
  const tdeeKcal = baselineKcal + todayBurn.kcal;

  let sum7Tdee = 0;
  for (let i = 0; i < 7; i++) {
    const d = addDays(params.todayIso, -i);
    sum7Tdee += baselineKcal + (burnByDay.get(d)?.kcal ?? 0);
  }

  const todayWellness = params.wellnessDays.find((d) => d.day_iso === params.todayIso);
  const intakeKcal =
    todayWellness?.kcal_consumed != null ? Math.round(todayWellness.kcal_consumed) : null;
  const netBalanceKcal = intakeKcal != null ? intakeKcal - tdeeKcal : null;

  return {
    dayIso: params.todayIso,
    weightKg,
    weightSource: source,
    bmrKcal: Math.round(bmrKcal),
    baselineKcal,
    activityKcal: todayBurn.kcal,
    activityEstimated: todayBurn.anyEst,
    tdeeKcal,
    intakeKcal,
    netBalanceKcal,
    avg7dTdeeKcal: Math.round(sum7Tdee / 7),
  };
}
