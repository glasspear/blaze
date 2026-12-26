import { describe, expect, it } from "vitest";
import type { WeatherSlot } from "../types";
import { buildRunningOutfit, formatHourLabel, formatTemp, formatWind, groupHourlyByDay } from "./weatherWear";

const baseSlot: WeatherSlot = {
  time_iso: "2026-12-26T09:00",
  label: "09:00",
  temp_c: 5,
  feels_c: 3,
  wind_kmh: 12,
  gust_kmh: 18,
  humidity_pct: 60,
  precip_mm: 0,
  precip_prob_pct: 10,
  uv_index: 1,
  weather_code: 2,
  condition: "Partly cloudy",
  is_day: true,
  is_sunny: true,
  is_raining: false,
  is_snowing: false,
  source: "open_meteo",
};

describe("weatherWear", () => {
  it("recommends thermal winter layers & headlamp in dark freezing weather", () => {
    const kit = buildRunningOutfit({
      ...baseSlot,
      temp_c: -8,
      feels_c: -14,
      wind_kmh: 30,
      is_day: false,
      is_sunny: false,
    });
    expect(kit.items).toHaveLength(5);
    expect(kit.items[0].item).toContain("Beanie");
    expect(kit.items[1].item).toContain("Merino Base");
    expect(kit.items[2].item).toContain("Thermal Brushed Tights");
    expect(kit.items[3].item).toContain("Thermal Windproof Gloves");
    expect(kit.items[4].note).toContain("headlamp");
  });

  it("recommends brimmed cap and rain shell in mild rain", () => {
    const kit = buildRunningOutfit({
      ...baseSlot,
      temp_c: 6,
      feels_c: 4,
      is_sunny: false,
      is_raining: true,
    });
    expect(kit.items[0].item).toContain("Brimmed");
    expect(kit.items[1].item).toContain("Shell");
    expect(kit.items[4].item).toContain("Grippy Road Shoes");
  });

  it("recommends singlet and split shorts in hot weather", () => {
    const kit = buildRunningOutfit({
      ...baseSlot,
      temp_c: 26,
      feels_c: 27,
      wind_kmh: 5,
    });
    expect(kit.items[1].item).toContain("Singlet");
    expect(kit.items[2].item).toContain("Split Shorts");
    expect(kit.items[3].item).toContain("No Gloves");
  });

  it("formats units and groups hourly slots by day", () => {
    expect(formatTemp(0, "km")).toBe("0°C");
    expect(formatTemp(0, "mi")).toBe("32°F");
    expect(formatWind(10, "km")).toBe("10 km/h");
    expect(formatWind(16.0934, "mi")).toBe("10 mph");
    expect(formatHourLabel("2026-12-26T00:00")).toBe("12a");
    expect(formatHourLabel("2026-12-26T15:00")).toBe("3p");

    const groups = groupHourlyByDay([
      baseSlot,
      { ...baseSlot, time_iso: "2026-12-27T08:00" },
    ]);
    expect(groups).toHaveLength(2);
    expect(groups[0].label).toBe("Today");
    expect(groups[1].label).toBe("Tomorrow");
  });
});
