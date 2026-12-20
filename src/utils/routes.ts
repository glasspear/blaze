import type { TurnType } from "../types";

export function turnTypeLabel(type: TurnType): string {
  switch (type) {
    case "straight":
      return "Straight";
    case "slight_left":
      return "Slight Left";
    case "left":
      return "Left";
    case "sharp_left":
      return "Sharp Left";
    case "slight_right":
      return "Slight Right";
    case "right":
      return "Right";
    case "sharp_right":
      return "Sharp Right";
    case "u_turn":
      return "U-Turn";
    case "summit":
      return "Summit";
    case "water":
      return "Water";
    case "finish":
      return "Finish";
    default:
      return "Note";
  }
}

export function osmStatusLabel(osmStatus: string, segmentCount: number): string {
  if (osmStatus === "cached" && segmentCount > 0) {
    return `${segmentCount} roads`;
  }
  if (osmStatus === "offline") {
    return "Offline (breadcrumb)";
  }
  return "Breadcrumb only";
}

export function formatCueDistance(distM: number, units: "km" | "mi"): string {
  if (units === "mi") {
    const miles = distM / 1609.344;
    return `${miles.toFixed(miles < 10 ? 2 : 1)} mi`;
  }
  const km = distM / 1000;
  return `${km.toFixed(km < 10 ? 2 : 1)} km`;
}
