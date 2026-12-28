import { describe, expect, it } from "vitest";
import {
  clampHour,
  DEFAULT_WATCH_FACE,
  effectiveLightTheme,
  matchingPresetId,
  slotSampleText,
  solarPaletteForHour,
  solarPhaseForHour,
  usesHeartRateSlot,
  WATCH_FACE_PRESETS,
} from "./watchFace";

describe("watchFace helpers", () => {
  it("detects when HR sensor subscription is needed", () => {
    expect(usesHeartRateSlot(DEFAULT_WATCH_FACE)).toBe(true);
    expect(usesHeartRateSlot({ ...DEFAULT_WATCH_FACE, hr_enabled: false })).toBe(false);
    expect(
      usesHeartRateSlot({
        ...DEFAULT_WATCH_FACE,
        slots: { ...DEFAULT_WATCH_FACE.slots, bottom: "steps" },
      })
    ).toBe(false);
  });

  it("clamps cuckoo quiet hours into 0..23", () => {
    expect(clampHour(-4)).toBe(0);
    expect(clampHour(12.6)).toBe(13);
    expect(clampHour(29)).toBe(23);
    expect(clampHour(Number.NaN)).toBe(0);
  });

  it("provides cohesive presets and hides HR value when disabled", () => {
    expect(WATCH_FACE_PRESETS.length).toBeGreaterThanOrEqual(4);
    expect(slotSampleText("hr", true)).toBe("58 BPM");
    expect(slotSampleText("hr", false)).toBe("-- BPM");
  });

  it("matches active preset id and returns null for custom tweaks", () => {
    expect(matchingPresetId(DEFAULT_WATCH_FACE)).toBe("alpine");
    expect(matchingPresetId(WATCH_FACE_PRESETS[1].config)).toBe("peak");
    expect(matchingPresetId({ ...WATCH_FACE_PRESETS[1].config, peak_icons: false })).toBeNull();
    expect(matchingPresetId(WATCH_FACE_PRESETS[3].config)).toBe("trail");
    expect(matchingPresetId({ ...DEFAULT_WATCH_FACE, accent: "green" })).toBeNull();
  });

  it("maps hours to solar phases and auto day/night theme", () => {
    expect(solarPhaseForHour(6)).toBe("dawn");
    expect(solarPhaseForHour(10)).toBe("morning");
    expect(solarPhaseForHour(14)).toBe("midday");
    expect(solarPhaseForHour(18)).toBe("sunset");
    expect(solarPhaseForHour(22)).toBe("night");

    const dawn = solarPaletteForHour(6, false);
    const midday = solarPaletteForHour(14, false);
    expect(dawn.primary).not.toBe(midday.primary);

    const autoCfg = { ...DEFAULT_WATCH_FACE, auto_theme: true, light_theme: false };
    expect(effectiveLightTheme(autoCfg, 6)).toBe(false);
    expect(effectiveLightTheme(autoCfg, 10)).toBe(true);
    expect(effectiveLightTheme(autoCfg, 20)).toBe(false);
  });
});
