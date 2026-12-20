import type { GearItem, GearSport } from "../types";

const METERS_PER_MILE = 1609.344;
const METERS_PER_KM = 1000;

export const GEAR_SPORT_OPTIONS: { id: GearSport; label: string }[] = [
  { id: "road_run", label: "Road Running" },
  { id: "trail_run", label: "Trail Running" },
  { id: "cycling", label: "Cycling" },
  { id: "hiking", label: "Hiking / Walking" },
  { id: "other", label: "Other" },
];

export type GearWearStatus = "none" | "ok" | "warn" | "due";

export function gearDisplayName(g: Pick<GearItem, "nickname" | "brand" | "model">): string {
  const nick = g.nickname.trim();
  if (nick) return nick;
  const full = `${g.brand} ${g.model}`.trim();
  return full || "Unnamed Gear";
}

export function gearWearPercent(totalM: number, maxM: number | null): number | null {
  if (maxM === null || !Number.isFinite(maxM) || maxM <= 0) return null;
  return (Math.max(0, totalM) / maxM) * 100;
}

export function gearWearStatus(totalM: number, maxM: number | null): GearWearStatus {
  const pct = gearWearPercent(totalM, maxM);
  if (pct === null) return "none";
  if (pct >= 100) return "due";
  if (pct >= 80) return "warn";
  return "ok";
}

export function gearRemainingMeters(totalM: number, maxM: number | null): number | null {
  if (maxM === null || !Number.isFinite(maxM) || maxM <= 0) return null;
  return maxM - Math.max(0, totalM);
}

export function formatGearSportLabel(sport: string | null | undefined): string {
  switch (sport) {
    case "road_run":
      return "Road Running";
    case "trail_run":
      return "Trail Running";
    case "cycling":
      return "Cycling";
    case "hiking":
      return "Hiking / Walking";
    case "other":
      return "Other";
    default:
      return "None";
  }
}

export function distanceInputToMeters(val: string, units: "km" | "mi"): number | null {
  const trimmed = val.trim();
  if (!trimmed) return null;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed) || parsed < 0) return null;
  return parsed * (units === "mi" ? METERS_PER_MILE : METERS_PER_KM);
}

export function metersToDistanceInput(meters: number | null, units: "km" | "mi"): string {
  if (meters === null || !Number.isFinite(meters) || meters <= 0) return "";
  const factor = units === "mi" ? METERS_PER_MILE : METERS_PER_KM;
  const value = meters / factor;
  return Number.isInteger(value) ? String(value) : value.toFixed(1);
}
