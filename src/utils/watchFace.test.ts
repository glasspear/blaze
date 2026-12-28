import { describe, expect, it } from "vitest";
import {
  clampHour,
  DEFAULT_WATCH_FACE,
  matchingPresetId,
  slotSampleText,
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
    expect(matchingPresetId(WATCH_FACE_PRESETS[2].config)).toBe("trail");
    expect(matchingPresetId({ ...DEFAULT_WATCH_FACE, accent: "green" })).toBeNull();
  });
});
