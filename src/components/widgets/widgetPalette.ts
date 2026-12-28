import {
  Activity,
  Bike,
  Dumbbell,
  Flame,
  Gauge,
  HeartPulse,
  LayoutGrid,
  Moon,
  Sparkles,
  Target,
  type LucideIcon,
} from "lucide-react";

const ICON_MAP: Record<string, LucideIcon> = {
  "heart-pulse": HeartPulse,
  activity: Activity,
  bike: Bike,
  dumbbell: Dumbbell,
  flame: Flame,
  target: Target,
  moon: Moon,
  sparkles: Sparkles,
  gauge: Gauge,
  "layout-grid": LayoutGrid,
};

export function resolveAppIcon(name?: string | null): LucideIcon {
  if (!name) return LayoutGrid;
  return ICON_MAP[name] ?? LayoutGrid;
}

const DARK_PALETTE: Record<string, string> = {
  emerald: "#10b981",
  sky: "#38bdf8",
  amber: "#f59e0b",
  rose: "#f43f5e",
  violet: "#a78bfa",
  slate: "#94a3b8",
};

const LIGHT_PALETTE: Record<string, string> = {
  emerald: "#059669",
  sky: "#0284c7",
  amber: "#d97706",
  rose: "#e11d48",
  violet: "#7c3aed",
  slate: "#64748b",
};

export function resolveWidgetColor(
  token: string | null | undefined,
  theme: "dark" | "light",
  accentHex: string,
  fallbackIndex = 0
): string {
  const palette = theme === "light" ? LIGHT_PALETTE : DARK_PALETTE;
  if (!token || token === "accent") {
    const order = [accentHex, palette.sky, palette.amber, palette.violet, palette.rose, palette.slate];
    return order[fallbackIndex % order.length];
  }
  return palette[token] ?? accentHex;
}

export function formatShortDay(val: unknown): string {
  if (typeof val !== "string") return String(val ?? "");
  if (val.length >= 10 && val[4] === "-" && val[7] === "-") {
    return val.slice(5, 10);
  }
  return val;
}
