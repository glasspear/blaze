export type WatchFaceStyle = "sundial" | "minimal" | "trail" | "analog";
export type WatchFaceAccent = "amber" | "teal" | "cyan" | "green" | "red" | "white";
export type WatchFaceSlotMetric =
  | "none"
  | "date"
  | "steps"
  | "active_min"
  | "hr"
  | "battery"
  | "day_progress";

export interface WatchFaceSlots {
  top: WatchFaceSlotMetric;
  left: WatchFaceSlotMetric;
  right: WatchFaceSlotMetric;
  bottom: WatchFaceSlotMetric;
  sub: WatchFaceSlotMetric;
}

export interface WatchFaceConfig {
  schema_version: number;
  style: WatchFaceStyle;
  light_theme: boolean;
  accent: WatchFaceAccent;
  show_step_arc: boolean;
  show_activity_arc: boolean;
  hr_enabled: boolean;
  cuckoo_chime: boolean;
  cuckoo_vibrate: boolean;
  cuckoo_start_hour: number;
  cuckoo_end_hour: number;
  slots: WatchFaceSlots;
}

export const WATCH_FACE_STYLES: { id: WatchFaceStyle; label: string; desc: string }[] = [
  { id: "sundial", label: "Sundial", desc: "Solar arc + horizon rules" },
  { id: "minimal", label: "Minimal", desc: "Time + two quiet slots" },
  { id: "trail", label: "Trail", desc: "Athletic 3-column telemetry" },
  { id: "analog", label: "Analog", desc: "12-hour dial + hands" },
];

export const WATCH_FACE_SLOTS: { id: WatchFaceSlotMetric; label: string; sample: string }[] = [
  { id: "none", label: "Empty", sample: "" },
  { id: "date", label: "Date", sample: "MON 28 DEC" },
  { id: "steps", label: "Steps", sample: "6,420" },
  { id: "active_min", label: "Active Min", sample: "38 MIN" },
  { id: "hr", label: "Heart Rate", sample: "58 BPM" },
  { id: "battery", label: "Battery", sample: "84%" },
  { id: "day_progress", label: "Day Progress", sample: "DAY 42%" },
];

// Exact 6-bit ABGR2222 MIP display palette approximations (0x00, 0x40, 0x80, 0xC0 levels).
export const MIP_ACCENT_HEX: Record<WatchFaceAccent, { dark: string; light: string; label: string }> = {
  amber: { dark: "#C08000", light: "#C08000", label: "Amber" },
  teal: { dark: "#008080", light: "#004040", label: "Teal" },
  cyan: { dark: "#80C0C0", light: "#004040", label: "Cyan" },
  green: { dark: "#00C000", light: "#008000", label: "Green" },
  red: { dark: "#C00000", light: "#C00000", label: "Red" },
  white: { dark: "#C0C0C0", light: "#000000", label: "Mono" },
};

export const DEFAULT_WATCH_FACE: WatchFaceConfig = {
  schema_version: 1,
  style: "sundial",
  light_theme: false,
  accent: "amber",
  show_step_arc: true,
  show_activity_arc: true,
  hr_enabled: true,
  cuckoo_chime: false,
  cuckoo_vibrate: false,
  cuckoo_start_hour: 8,
  cuckoo_end_hour: 21,
  slots: {
    top: "date",
    left: "steps",
    right: "battery",
    bottom: "hr",
    sub: "active_min",
  },
};

export const WATCH_FACE_PRESETS: { id: string; label: string; config: WatchFaceConfig }[] = [
  { id: "alpine", label: "Alpine Sundial", config: DEFAULT_WATCH_FACE },
  {
    id: "paper",
    label: "Daylight Paper",
    config: {
      ...DEFAULT_WATCH_FACE,
      style: "sundial",
      light_theme: true,
      accent: "teal",
    },
  },
  {
    id: "trail",
    label: "Trail Telemetry",
    config: {
      ...DEFAULT_WATCH_FACE,
      style: "trail",
      light_theme: false,
      accent: "cyan",
      slots: {
        top: "date",
        left: "steps",
        right: "battery",
        bottom: "hr",
        sub: "day_progress",
      },
    },
  },
  {
    id: "analog",
    label: "Classic Analog",
    config: {
      ...DEFAULT_WATCH_FACE,
      style: "analog",
      light_theme: false,
      accent: "amber",
      slots: {
        top: "date",
        left: "steps",
        right: "battery",
        bottom: "hr",
        sub: "none",
      },
    },
  },
];

export function usesHeartRateSlot(cfg: WatchFaceConfig): boolean {
  if (!cfg.hr_enabled) return false;
  const s = cfg.slots;
  return (
    s.top === "hr" ||
    s.left === "hr" ||
    s.right === "hr" ||
    s.bottom === "hr" ||
    s.sub === "hr"
  );
}

export function clampHour(val: number): number {
  if (!Number.isFinite(val)) return 0;
  return Math.max(0, Math.min(23, Math.round(val)));
}

export function matchingPresetId(cfg: WatchFaceConfig): string | null {
  for (const p of WATCH_FACE_PRESETS) {
    const c = p.config;
    if (
      cfg.style === c.style &&
      cfg.light_theme === c.light_theme &&
      cfg.accent === c.accent &&
      cfg.show_step_arc === c.show_step_arc &&
      cfg.show_activity_arc === c.show_activity_arc &&
      cfg.slots.top === c.slots.top &&
      cfg.slots.left === c.slots.left &&
      cfg.slots.right === c.slots.right &&
      cfg.slots.bottom === c.slots.bottom &&
      cfg.slots.sub === c.slots.sub
    ) {
      return p.id;
    }
  }
  return null;
}

export function slotSampleText(metric: WatchFaceSlotMetric, hrEnabled: boolean): string {
  if (metric === "hr" && !hrEnabled) return "-- BPM";
  return WATCH_FACE_SLOTS.find((s) => s.id === metric)?.sample ?? "";
}

/** Gentle Web Audio API preview of the classic minor-third cuckoo chime (784 Hz -> 659 Hz). */
export function playCuckooPreview(): void {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;

    const playTone = (freq: number, start: number, dur: number) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "triangle";
      osc.frequency.setValueAtTime(freq, start);
      gain.gain.setValueAtTime(0.001, start);
      gain.gain.exponentialRampToValueAtTime(0.14, start + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.001, start + dur);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(start);
      osc.stop(start + dur + 0.02);
    };

    playTone(784, now, 0.15);
    playTone(659, now + 0.22, 0.26);
    window.setTimeout(() => {
      void ctx.close().catch(() => {});
    }, 700);
  } catch {
    // Ignore audio context errors in restricted environments.
  }
}
