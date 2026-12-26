import type { OutfitItem, RunningOutfit, WeatherSlot } from "../types";

export function formatTemp(tempC: number, units: "km" | "mi"): string {
  if (units === "mi") {
    return `${Math.round((tempC * 9) / 5 + 32)}°F`;
  }
  return `${Math.round(tempC)}°C`;
}

export function formatWind(windKmh: number, units: "km" | "mi"): string {
  if (units === "mi") {
    return `${Math.round(windKmh * 0.621371)} mph`;
  }
  return `${Math.round(windKmh)} km/h`;
}

export function formatHourLabel(iso: string): string {
  const timePart = iso.split("T")[1] ?? "";
  const hh = Number.parseInt(timePart.split(":")[0] ?? "", 10);
  if (!Number.isFinite(hh)) return timePart || iso;
  if (hh === 0) return "12a";
  if (hh < 12) return `${hh}a`;
  if (hh === 12) return "12p";
  return `${hh - 12}p`;
}

export interface WeatherDayGroup {
  dayIso: string;
  label: string;
  slots: WeatherSlot[];
}

export function groupHourlyByDay(hourly: WeatherSlot[]): WeatherDayGroup[] {
  const map = new Map<string, WeatherSlot[]>();
  for (const s of hourly) {
    const dayIso = s.time_iso.split("T")[0] ?? "";
    if (!dayIso) continue;
    const arr = map.get(dayIso) ?? [];
    arr.push(s);
    map.set(dayIso, arr);
  }
  const days = Array.from(map.entries()).sort(([a], [b]) => a.localeCompare(b));
  return days.map(([dayIso, slots], idx) => {
    let label = dayIso.slice(5);
    if (idx === 0) {
      label = "Today";
    } else if (idx === 1) {
      label = "Tomorrow";
    } else {
      const [y, m, d] = dayIso.split("-").map(Number);
      if (y && m && d) {
        const dt = new Date(y, m - 1, d);
        label = dt.toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" });
      }
    }
    return { dayIso, label, slots };
  });
}

/**
 * Port of `weewx-frostline`'s `buildRunningOutfit` layering model.
 * `thermalOffsetC`: positive = runner gets cold easily (dress warmer).
 * `effortOffsetC`: positive = faster/harder effort (dress lighter).
 */
export function buildRunningOutfit(
  slot: WeatherSlot,
  thermalOffsetC = 0,
  effortOffsetC = 0
): RunningOutfit {
  const sunBonus = slot.is_sunny && slot.is_day ? 1.5 : 0;
  const windPenalty = slot.wind_kmh >= 25 ? -1.5 : 0;
  const rainPenalty = slot.is_raining ? -1.5 : 0;
  const runFeelC =
    slot.feels_c + 10 + sunBonus + windPenalty + rainPenalty - thermalOffsetC + effortOffsetC;

  const items: OutfitItem[] = [];

  if (runFeelC <= 2) {
    items.push({
      kind: "head",
      slot: "Head & Ears",
      item: "Thermal Running Beanie + Buff",
      note: "Protect ears and warm inhaled air on frigid miles.",
    });
  } else if (runFeelC <= 10) {
    items.push({
      kind: "head",
      slot: "Head & Ears",
      item: "Fleece Ear Warmer or Thin Beanie",
      note: "Ears chill even after your core warms up.",
    });
  } else if (slot.is_raining) {
    items.push({
      kind: "head",
      slot: "Head & Ears",
      item: "Brimmed Running Cap",
      note: "Keeps rain off your eyes and glasses.",
    });
  } else if (slot.is_sunny && slot.is_day) {
    items.push({
      kind: "head",
      slot: "Head & Ears",
      item: "Running Cap / Visor + Sunglasses",
      note: "Sweatband and glare protection.",
    });
  } else {
    items.push({
      kind: "head",
      slot: "Head & Ears",
      item: "Bare Head (or Light Sweatband)",
      note: "Maximum heat dissipation once moving.",
    });
  }

  if (runFeelC <= 1) {
    items.push({
      kind: "torso",
      slot: "Torso",
      item: "Merino Base + Thermal Half-Zip + Wind Shell",
      note: "Three technical layers to block sub-zero wind chill.",
    });
  } else if (runFeelC <= 10) {
    items.push({
      kind: "torso",
      slot: "Torso",
      item: slot.is_raining
        ? "Long-Sleeve Tech Shirt + Waterproof Shell"
        : "Thermal Long-Sleeve + Wind Vest or Jacket",
      note: "Start slightly chilly so you don't overheat.",
    });
  } else if (runFeelC <= 18) {
    items.push({
      kind: "torso",
      slot: "Torso",
      item: slot.is_raining
        ? "Short-Sleeve Tee + Water-Resistant Shell"
        : "Long-Sleeve Technical Running Shirt",
      note: "Roll sleeves up once you warm up.",
    });
  } else if (runFeelC <= 25) {
    items.push({
      kind: "torso",
      slot: "Torso",
      item: "Short-Sleeve Technical T-Shirt",
      note: "Classic moisture-wicking tee.",
    });
  } else {
    items.push({
      kind: "torso",
      slot: "Torso",
      item: "Running Singlet / Ultralight Tank",
      note: "Prioritize airflow and sweat evaporation.",
    });
  }

  if (runFeelC <= 3) {
    items.push({
      kind: "bottoms",
      slot: "Bottoms",
      item: "Thermal Brushed Tights (Wind-Block Front)",
      note: "Keeps hamstrings and knees warm against cold wind.",
    });
  } else if (runFeelC <= 13) {
    items.push({
      kind: "bottoms",
      slot: "Bottoms",
      item: "Full-Length Running Tights",
      note: "Snug technical tights for crisp air.",
    });
  } else if (runFeelC <= 17) {
    items.push({
      kind: "bottoms",
      slot: "Bottoms",
      item: "Running Shorts or Half-Tights",
      note: "Transition zone; legs generate heat fast.",
    });
  } else if (runFeelC <= 26) {
    items.push({
      kind: "bottoms",
      slot: "Bottoms",
      item: '5"-7" Running Shorts',
      note: "Sweet-spot shorts weather.",
    });
  } else {
    items.push({
      kind: "bottoms",
      slot: "Bottoms",
      item: 'Split Shorts / Ultralight 3"-5"',
      note: "Maximum ventilation for warm miles.",
    });
  }

  if (runFeelC <= 5) {
    items.push({
      kind: "hands",
      slot: "Hands",
      item: "Thermal Windproof Gloves or Mittens",
      note: "Fingers are the last to warm up.",
    });
  } else if (runFeelC <= 14) {
    items.push({
      kind: "hands",
      slot: "Hands",
      item: "Lightweight Liner Gloves",
      note: "Easy to tuck away mid-run.",
    });
  } else {
    items.push({
      kind: "hands",
      slot: "Hands",
      item: "No Gloves Needed",
      note: "Hands stay comfortable from the start.",
    });
  }

  if (slot.is_snowing || slot.feels_c <= -3) {
    items.push({
      kind: "footwear",
      slot: "Feet & Visibility",
      item: "Trail / Gore-Tex Shoes + Merino Socks",
      note: !slot.is_day
        ? "Add reflective vest and headlamp for dark winter roads."
        : "Watch for black ice on shaded shoulders.",
    });
  } else if (slot.is_raining) {
    items.push({
      kind: "footwear",
      slot: "Feet & Visibility",
      item: "Grippy Road Shoes + Wool/Synthetic Socks",
      note: "Avoid cotton socks that blister when wet.",
    });
  } else {
    items.push({
      kind: "footwear",
      slot: "Feet & Visibility",
      item: "Standard Road Trainers + Light Tech Socks",
      note: !slot.is_day
        ? "Wear high-vis gear or a clip light after sunset."
        : "Great footing on dry pavement.",
    });
  }

  return { run_feel_c: runFeelC, items };
}
