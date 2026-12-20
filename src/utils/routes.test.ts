import { describe, expect, it } from "vitest";
import { formatCueDistance, osmStatusLabel, turnTypeLabel } from "./routes";

describe("routes utils", () => {
  it("formats turn type labels", () => {
    expect(turnTypeLabel("sharp_left")).toBe("Sharp Left");
    expect(turnTypeLabel("u_turn")).toBe("U-Turn");
    expect(turnTypeLabel("finish")).toBe("Finish");
    expect(turnTypeLabel("info")).toBe("Note");
  });

  it("formats OSM status badges", () => {
    expect(osmStatusLabel("cached", 42)).toBe("42 roads");
    expect(osmStatusLabel("cached", 0)).toBe("Breadcrumb only");
    expect(osmStatusLabel("offline", 0)).toBe("Offline (breadcrumb)");
    expect(osmStatusLabel("none", 0)).toBe("Breadcrumb only");
  });

  it("formats cue distances in metric and imperial", () => {
    expect(formatCueDistance(1250, "km")).toBe("1.25 km");
    expect(formatCueDistance(12500, "km")).toBe("12.5 km");
    expect(formatCueDistance(1609.344, "mi")).toBe("1.00 mi");
  });
});
