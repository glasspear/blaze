import { describe, expect, it } from "vitest";
import {
  distanceInputToMeters,
  formatGearSportLabel,
  gearDisplayName,
  gearRemainingMeters,
  gearWearPercent,
  gearWearStatus,
  metersToDistanceInput,
} from "./gear";

describe("gearDisplayName", () => {
  it("prefers nickname, falls back to brand + model, then default", () => {
    expect(gearDisplayName({ nickname: "Daily", brand: "Hoka", model: "Clifton" })).toBe("Daily");
    expect(gearDisplayName({ nickname: "  ", brand: "Hoka", model: "Clifton" })).toBe(
      "Hoka Clifton"
    );
    expect(gearDisplayName({ nickname: "", brand: "", model: "" })).toBe("Unnamed Gear");
  });
});

describe("gear wear calculations", () => {
  it("returns null/none when no target is set", () => {
    expect(gearWearPercent(200_000, null)).toBeNull();
    expect(gearWearStatus(200_000, null)).toBe("none");
    expect(gearRemainingMeters(200_000, null)).toBeNull();
  });

  it("classifies ok, warn (80%), and due (100%+)", () => {
    expect(gearWearStatus(300_000, 600_000)).toBe("ok");
    expect(gearWearPercent(480_000, 600_000)).toBeCloseTo(80);
    expect(gearWearStatus(480_000, 600_000)).toBe("warn");
    expect(gearWearStatus(600_000, 600_000)).toBe("due");
    expect(gearRemainingMeters(650_000, 600_000)).toBe(-50_000);
  });
});

describe("gear distance and sport helpers", () => {
  it("converts user inputs cleanly in km and mi", () => {
    expect(distanceInputToMeters("", "km")).toBeNull();
    expect(distanceInputToMeters("-5", "km")).toBeNull();
    expect(distanceInputToMeters("600", "km")).toBe(600_000);
    expect(distanceInputToMeters("10", "mi")).toBeCloseTo(16_093.44);
    expect(metersToDistanceInput(600_000, "km")).toBe("600");
    expect(metersToDistanceInput(16_093.44, "mi")).toBe("10");
    expect(metersToDistanceInput(0, "km")).toBe("");
  });

  it("formats granular sport labels", () => {
    expect(formatGearSportLabel("road_run")).toBe("Road Running");
    expect(formatGearSportLabel("trail_run")).toBe("Trail Running");
    expect(formatGearSportLabel("cycling")).toBe("Cycling");
    expect(formatGearSportLabel("hiking")).toBe("Hiking / Walking");
    expect(formatGearSportLabel(null)).toBe("None");
  });
});
