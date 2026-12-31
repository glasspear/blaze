import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Plus, RefreshCw, RotateCcw, Save, Trash2 } from "lucide-react";
import type { RunDataScreen, RunProfile, RunProfilesConfig } from "../types";
import {
  METRIC_CATEGORIES,
  METRIC_MAP,
  quantizeAbgr2222Hex,
  resizeScreenLayout,
  RUN_METRICS,
} from "../utils/runProfiles";

interface RunProfileDesignerProps {
  units: "km" | "mi";
  watchConnected: boolean;
  onPendingChanged?: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

const MAX_PROFILES = 6;
const MAX_SCREENS = 4;

interface DragState {
  metricId: string;
  label: string;
  startX: number;
  startY: number;
  x: number;
  y: number;
  active: boolean;
}

export function RunProfileDesigner({
  units,
  watchConnected,
  onPendingChanged,
  onToast,
}: RunProfileDesignerProps) {
  const [config, setConfig] = useState<RunProfilesConfig | null>(null);
  const [savedConfig, setSavedConfig] = useState<RunProfilesConfig | null>(null);
  const [selectedProfileIdx, setSelectedProfileIdx] = useState(0);
  const [selectedScreenIdx, setSelectedScreenIdx] = useState(0);
  const [selectedSlotIdx, setSelectedSlotIdx] = useState(0);
  const [dragState, setDragState] = useState<DragState | null>(null);
  const [hoveredSlotIdx, setHoveredSlotIdx] = useState<number | null>(null);
  const suppressNextClickRef = useRef(false);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);

  useEffect(() => {
    invoke<RunProfilesConfig>("get_run_profiles")
      .then((cfg) => {
        setConfig(cfg);
        setSavedConfig(structuredClone(cfg));
        setSelectedProfileIdx(Math.min(cfg.active_profile, Math.max(0, cfg.profiles.length - 1)));
      })
      .catch((e) => onToast("err", String(e)));
  }, [onToast]);

  useEffect(() => {
    if (!dragState) return;
    const findSlotUnderPointer = (x: number, y: number): number | null => {
      const els = document.elementsFromPoint(x, y);
      for (const el of els) {
        const slotEl = (el as HTMLElement).closest?.("[data-slot-idx]") as HTMLElement | null;
        if (slotEl?.dataset.slotIdx !== undefined) {
          const parsed = Number(slotEl.dataset.slotIdx);
          if (Number.isInteger(parsed)) return parsed;
        }
      }
      return null;
    };
    const onMove = (e: PointerEvent) => {
      const dist = Math.hypot(e.clientX - dragState.startX, e.clientY - dragState.startY);
      const active = dragState.active || dist > 6;
      setDragState((prev) =>
        prev ? { ...prev, x: e.clientX, y: e.clientY, active } : null
      );
      if (active) {
        setHoveredSlotIdx(findSlotUnderPointer(e.clientX, e.clientY));
      }
    };
    const onUp = (e: PointerEvent) => {
      const dist = Math.hypot(e.clientX - dragState.startX, e.clientY - dragState.startY);
      const wasDragging = dragState.active || dist > 6;
      if (wasDragging) {
        suppressNextClickRef.current = true;
        const target = findSlotUnderPointer(e.clientX, e.clientY);
        if (target !== null) {
          setConfig((prev) => {
            if (!prev) return prev;
            const prof = prev.profiles[selectedProfileIdx] ?? prev.profiles[0];
            const scr = prof.screens[selectedScreenIdx] ?? prof.screens[0];
            if (target < 0 || target >= scr.layout) return prev;
            const fields = [...scr.fields];
            fields[target] = dragState.metricId;
            const profiles = prev.profiles.map((p, pi) =>
              pi === selectedProfileIdx
                ? {
                    ...p,
                    screens: p.screens.map((s, si) =>
                      si === selectedScreenIdx ? { ...s, fields } : s
                    ),
                  }
                : p
            );
            return { ...prev, profiles };
          });
          setDirty(true);
          setSelectedSlotIdx(target);
        }
      }
      setHoveredSlotIdx(null);
      setDragState(null);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
  }, [dragState, selectedProfileIdx, selectedScreenIdx]);

  if (!config) {
    return (
      <div className="card muted" style={{ padding: 24 }}>
        Loading Blaze Run profiles...
      </div>
    );
  }

  const profile: RunProfile = config.profiles[selectedProfileIdx] ?? config.profiles[0];
  const screen: RunDataScreen = profile.screens[selectedScreenIdx] ?? profile.screens[0];
  const savedProfileMatch = savedConfig?.profiles.find((p) => p.id === profile.id) ?? null;
  const profileDirty =
    savedProfileMatch !== null &&
    JSON.stringify(profile) !== JSON.stringify(savedProfileMatch);

  const updateConfig = (fn: (prev: RunProfilesConfig) => RunProfilesConfig) => {
    setConfig((prev) => (prev ? fn(prev) : prev));
    setDirty(true);
  };

  const updateProfile = (patch: Partial<RunProfile>) => {
    updateConfig((prev) => {
      const profiles = prev.profiles.map((p, i) =>
        i === selectedProfileIdx ? { ...p, ...patch } : p
      );
      return { ...prev, profiles };
    });
  };

  const updateScreen = (nextScreen: RunDataScreen) => {
    updateProfile({
      screens: profile.screens.map((s, i) => (i === selectedScreenIdx ? nextScreen : s)),
    });
  };

  const assignMetricToSlot = (slotIdx: number, metricId: string) => {
    if (slotIdx < 0 || slotIdx >= screen.layout) return;
    const fields = [...screen.fields];
    fields[slotIdx] = metricId;
    updateScreen({ ...screen, fields });
    setSelectedSlotIdx(slotIdx);
  };

  const handleSave = async (): Promise<boolean> => {
    setSaving(true);
    try {
      const saved = await invoke<RunProfilesConfig>("save_run_profiles", { config });
      setConfig(saved);
      setSavedConfig(structuredClone(saved));
      setDirty(false);
      onPendingChanged?.();
      onToast("ok", "Saved Blaze Run data screens.");
      return true;
    } catch (e) {
      onToast("err", String(e));
      return false;
    } finally {
      setSaving(false);
    }
  };

  const handleSync = async () => {
    if (dirty) {
      const ok = await handleSave();
      if (!ok) return;
    }
    setSyncing(true);
    try {
      await invoke<boolean>("sync_run_profiles_now");
      onPendingChanged?.();
      onToast("ok", "Synced run_profiles.json to Blaze Run.");
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setSyncing(false);
    }
  };

  const addProfile = () => {
    if (config.profiles.length >= MAX_PROFILES) return;
    const id = `profile_${Date.now().toString(36)}`;
    const next: RunProfile = {
      id,
      name: `Profile ${config.profiles.length + 1}`,
      run_type: "road",
      show_map: true,
      screens: [{ layout: 3, fields: ["pace", "distance", "timer"] }],
    };
    updateConfig((prev) => ({ ...prev, profiles: [...prev.profiles, next] }));
    setSelectedProfileIdx(config.profiles.length);
    setSelectedScreenIdx(0);
    setSelectedSlotIdx(0);
  };

  const deleteProfile = () => {
    if (config.profiles.length <= 1) return;
    updateConfig((prev) => {
      const profiles = prev.profiles.filter((_, i) => i !== selectedProfileIdx);
      const active_profile = prev.active_profile >= profiles.length ? 0 : prev.active_profile;
      return { ...prev, profiles, active_profile };
    });
    setSelectedProfileIdx(0);
    setSelectedScreenIdx(0);
    setSelectedSlotIdx(0);
  };

  const addScreen = () => {
    if (profile.screens.length >= MAX_SCREENS) return;
    updateProfile({
      screens: [...profile.screens, { layout: 3, fields: ["hr", "avg_pace", "timer"] }],
    });
    setSelectedScreenIdx(profile.screens.length);
    setSelectedSlotIdx(0);
  };

  const deleteScreen = () => {
    if (profile.screens.length <= 1) return;
    updateProfile({
      screens: profile.screens.filter((_, i) => i !== selectedScreenIdx),
    });
    setSelectedScreenIdx(0);
    setSelectedSlotIdx(0);
  };

  const renderSlot = (slotIdx: number, size: "hero" | "lg" | "md" | "sm") => {
    const metricId = screen.fields[slotIdx] ?? "timer";
    const meta = METRIC_MAP.get(metricId) ?? RUN_METRICS[0];
    const value = units === "mi" ? meta.sampleMi : meta.sampleKm;
    const unit = units === "mi" ? meta.unitMi : meta.unitKm;
    const color = quantizeAbgr2222Hex(meta.accentHex ?? "#C0C0C0");
    const isSelected = selectedSlotIdx === slotIdx;

    return (
      <button
        key={slotIdx}
        type="button"
        data-slot-idx={slotIdx}
        className={`watch-slot ${size} ${isSelected ? "selected" : ""}`}
        style={
          hoveredSlotIdx === slotIdx
            ? { outline: "2px solid var(--accent)", outlineOffset: -2 }
            : undefined
        }
        onClick={() => setSelectedSlotIdx(slotIdx)}
        title={`Slot ${slotIdx + 1}: ${meta.label}. Drag a metric here or click to select.`}
      >
        <span className="watch-slot-label">{meta.label}</span>
        <span className="watch-slot-value" style={{ color }}>
          {value}
        </span>
        {unit && <span className="watch-slot-unit">{unit}</span>}
      </button>
    );
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
      {/* Profile Tabs + Save/Sync */}
      <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
        <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
          <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
            {config.profiles.map((p, idx) => (
              <button
                key={p.id}
                type="button"
                className={`tab ${idx === selectedProfileIdx ? "active" : ""}`}
                onClick={() => {
                  setSelectedProfileIdx(idx);
                  setSelectedScreenIdx(0);
                  setSelectedSlotIdx(0);
                }}
              >
                {p.name}
                {idx === config.active_profile ? " ★" : ""}
              </button>
            ))}
            {config.profiles.length < MAX_PROFILES && (
              <button type="button" className="btn sm" onClick={addProfile}>
                <Plus size={12} /> New
              </button>
            )}
          </div>
          <div className="row" style={{ gap: 8 }}>
            <button
              type="button"
              className="btn sm"
              disabled={saving}
              onClick={handleSave}
            >
              <Save size={13} /> {saving ? "Saving..." : dirty ? "Save*" : "Save"}
            </button>
            <button
              type="button"
              className="btn primary sm"
              disabled={!watchConnected || syncing}
              onClick={handleSync}
              title={
                watchConnected
                  ? "Write run_profiles.json to Blaze Run"
                  : "Save changes to queue for next watch sync"
              }
            >
              <RefreshCw size={13} className={syncing ? "spin" : ""} />
              {syncing ? "Syncing..." : "Sync to Watch"}
            </button>
          </div>
        </div>

        <div
          style={{
            borderTop: "1px solid var(--border)",
            paddingTop: 12,
            display: "flex",
            flexWrap: "wrap",
            alignItems: "flex-end",
            gap: 14,
          }}
        >
          <div className="field" style={{ minWidth: 180 }}>
            <label>Profile Name</label>
            <input
              className="inline-input"
              maxLength={20}
              value={profile.name}
              onChange={(e) => updateProfile({ name: e.target.value })}
            />
          </div>
          <div className="field" style={{ minWidth: 165 }}>
            <label>Run Type</label>
            <select
              className="inline-input"
              value={profile.run_type ?? "road"}
              onChange={(e) => {
                const rt = e.target.value as "road" | "trail" | "track" | "treadmill" | "indoor_track";
                const gpsOff = rt === "treadmill" || rt === "indoor_track";
                updateProfile(
                  gpsOff
                    ? { run_type: rt, show_map: false }
                    : { run_type: rt }
                );
              }}
            >
              <option value="road">Road</option>
              <option value="trail">Trail</option>
              <option value="track">Track</option>
              <option value="indoor_track">Indoor Track (GPS off)</option>
              <option value="treadmill">Treadmill (GPS off)</option>
            </select>
          </div>
          <label className="row" style={{ gap: 6, fontSize: 13, height: 32 }}>
            <input
              type="checkbox"
              checked={config.active_profile === selectedProfileIdx}
              onChange={(e) => {
                if (e.target.checked) {
                  updateConfig((prev) => ({ ...prev, active_profile: selectedProfileIdx }));
                }
              }}
            />
            Default on watch
          </label>
          <label className="row" style={{ gap: 6, fontSize: 13, height: 32 }}>
            <input
              type="checkbox"
              checked={
                profile.run_type === "treadmill" || profile.run_type === "indoor_track"
                  ? false
                  : profile.show_map
              }
              disabled={profile.run_type === "treadmill" || profile.run_type === "indoor_track"}
              onChange={(e) => updateProfile({ show_map: e.target.checked })}
            />
            {profile.run_type === "treadmill" || profile.run_type === "indoor_track"
              ? "Nav Map off (GPS off)"
              : "Nav Map"}
          </label>
          <div className="row" style={{ gap: 6, marginLeft: "auto" }}>
            <button
              type="button"
              className="btn sm"
              disabled={!profileDirty || saving}
              title="Revert only this profile to its last saved state"
              onClick={() => {
                if (!savedProfileMatch) return;
                updateConfig((prev) => ({
                  ...prev,
                  profiles: prev.profiles.map((p, i) =>
                    i === selectedProfileIdx ? structuredClone(savedProfileMatch) : p
                  ),
                }));
                setSelectedScreenIdx(0);
                setSelectedSlotIdx(0);
                onToast("ok", `Reverted "${savedProfileMatch.name}".`);
              }}
            >
              <RotateCcw size={12} /> Revert Profile
            </button>
            {config.profiles.length > 1 && (
              <button
                type="button"
                className="btn sm"
                onClick={deleteProfile}
              >
                <Trash2 size={12} /> Delete
              </button>
            )}
          </div>
        </div>

        <div
          className="row between"
          style={{
            borderTop: "1px solid var(--border)",
            paddingTop: 8,
            fontSize: 12,
          }}
        >
          <span className="muted">Up to 20 characters per name, max {MAX_PROFILES} profiles.</span>
          <button
            type="button"
            className="btn sm"
            disabled={saving}
            title="Load all 5 default profiles (Road, Trail, Track, Treadmill, Race). Click Save to keep."
            onClick={async () => {
              try {
                const defs = await invoke<RunProfilesConfig>("get_default_run_profiles");
                setConfig(defs);
                setSelectedProfileIdx(0);
                setSelectedScreenIdx(0);
                setSelectedSlotIdx(0);
                setDirty(true);
                onToast("ok", "Loaded default profiles. Click Save to keep.");
              } catch (e) {
                onToast("err", String(e));
              }
            }}
          >
            Restore Default Profiles
          </button>
        </div>
      </div>

      {/* Visual Designer Grid */}
      <div className="run-designer-grid">
        {/* Left: 240x240 Round Watch Preview */}
        <div className="card" style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 12 }}>
          <div className="row between" style={{ width: "100%", flexWrap: "wrap", gap: 6 }}>
            <div className="row" style={{ gap: 4 }}>
              {profile.screens.map((_, i) => (
                <button
                  key={i}
                  type="button"
                  className={`pill ${i === selectedScreenIdx ? "accent" : ""}`}
                  style={{ border: "none", cursor: "pointer" }}
                  onClick={() => {
                    setSelectedScreenIdx(i);
                    setSelectedSlotIdx(0);
                  }}
                >
                  Screen {i + 1}
                </button>
              ))}
              {profile.screens.length < MAX_SCREENS && (
                <button type="button" className="btn sm" onClick={addScreen}>
                  <Plus size={12} />
                </button>
              )}
              {profile.screens.length > 1 && (
                <button type="button" className="btn sm" onClick={deleteScreen} title="Delete screen">
                  <Trash2 size={12} />
                </button>
              )}
            </div>
            <div className="row" style={{ gap: 4 }}>
              {([1, 2, 3, 4] as const).map((lay) => (
                <button
                  key={lay}
                  type="button"
                  className={`pill ${screen.layout === lay ? "ok" : ""}`}
                  style={{ border: "none", cursor: "pointer" }}
                  onClick={() => {
                    updateScreen(resizeScreenLayout(screen, lay));
                    if (selectedSlotIdx >= lay) setSelectedSlotIdx(0);
                  }}
                >
                  {lay}F
                </button>
              ))}
            </div>
          </div>

          <div className="watch-bezel-240" aria-label="240x240 watch preview">
            <div className={`watch-face-240 layout-${screen.layout}`}>
              {screen.layout === 1 && renderSlot(0, "hero")}
              {screen.layout === 2 && (
                <>
                  {renderSlot(0, "lg")}
                  <div className="watch-divider-h" />
                  {renderSlot(1, "lg")}
                </>
              )}
              {screen.layout === 3 && (
                <>
                  {renderSlot(0, "md")}
                  <div className="watch-divider-h" />
                  {renderSlot(1, "md")}
                  <div className="watch-divider-h" />
                  {renderSlot(2, "md")}
                </>
              )}
              {screen.layout === 4 && (
                <>
                  {renderSlot(0, "md")}
                  <div className="watch-divider-h" />
                  <div className="watch-row-2">
                    {renderSlot(1, "sm")}
                    <div className="watch-divider-v" />
                    {renderSlot(2, "sm")}
                  </div>
                  <div className="watch-divider-h" />
                  {renderSlot(3, "md")}
                </>
              )}
            </div>
          </div>

          <div className="muted" style={{ fontSize: 11, textAlign: "center" }}>
            240x240 preview. Drag a metric onto a slot, or click a slot then pick a metric.
          </div>
        </div>

        {/* Right: Metric Palette */}
        <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div className="row between">
            <strong style={{ fontSize: 13 }}>
              Metrics (Slot {selectedSlotIdx + 1})
            </strong>
          </div>
          {METRIC_CATEGORIES.map((cat) => (
            <div key={cat} style={{ display: "flex", flexDirection: "column", gap: 6 }}>
              <span className="muted" style={{ fontSize: 11, fontWeight: 600 }}>
                {cat.toUpperCase()}
              </span>
              <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                {RUN_METRICS.filter((m) => m.category === cat).map((m) => {
                  const active = screen.fields[selectedSlotIdx] === m.id;
                  return (
                    <button
                      key={m.id}
                      type="button"
                      onPointerDown={(e) => {
                        if (e.button !== 0) return;
                        suppressNextClickRef.current = false;
                        setDragState({
                          metricId: m.id,
                          label: m.label,
                          startX: e.clientX,
                          startY: e.clientY,
                          x: e.clientX,
                          y: e.clientY,
                          active: false,
                        });
                      }}
                      onClick={() => {
                        if (suppressNextClickRef.current) {
                          suppressNextClickRef.current = false;
                          return;
                        }
                        assignMetricToSlot(selectedSlotIdx, m.id);
                      }}
                      style={{ touchAction: "none", cursor: "grab" }}
                      className={`metric-chip ${active ? "active" : ""}`}
                    >
                      {m.label}
                    </button>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
      </div>

      {dragState?.active && (
        <div
          className="metric-chip active"
          style={{
            position: "fixed",
            left: dragState.x + 12,
            top: dragState.y + 12,
            pointerEvents: "none",
            zIndex: 9999,
            opacity: 0.92,
            boxShadow: "0 6px 18px rgba(0, 0, 0, 0.35)",
          }}
        >
          {dragState.label}
        </div>
      )}
    </div>
  );
}
