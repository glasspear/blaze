import { describe, expect, it } from "vitest";
import { quantizeAbgr2222Hex, resizeScreenLayout, RUN_METRICS } from "./runProfiles";

describe("runProfiles", () => {
  it("exposes all 17 supported watch metrics", () => {
    expect(RUN_METRICS.length).toBe(17);
  });

  it("quantizes colors to UNA ABGR2222 2-bit levels", () => {
    expect(quantizeAbgr2222Hex("#FFFFFF")).toBe("#C0C0C0");
    expect(quantizeAbgr2222Hex("#000000")).toBe("#000000");
    expect(quantizeAbgr2222Hex("#FF0000")).toBe("#C00000");
    expect(quantizeAbgr2222Hex("#10B981")).toBe("#00C080");
  });

  it("resizes screen layouts while preserving existing slots", () => {
    const base = { layout: 2 as const, fields: ["hr", "cadence"] };
    expect(resizeScreenLayout(base, 4)).toEqual({
      layout: 4,
      fields: ["hr", "cadence", "timer", "hr"],
    });
    expect(resizeScreenLayout(base, 1)).toEqual({
      layout: 1,
      fields: ["hr"],
    });
  });
});
