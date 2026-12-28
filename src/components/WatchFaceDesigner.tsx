import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Bell, HeartPulse, Save, Upload } from "lucide-react";
import {
  clampHour,
  DEFAULT_WATCH_FACE,
  matchingPresetId,
  MIP_ACCENT_HEX,
  playCuckooPreview,
  slotSampleText,
  usesHeartRateSlot,
  WATCH_FACE_PRESETS,
  WATCH_FACE_SLOTS,
  WATCH_FACE_STYLES,
  type WatchFaceAccent,
  type WatchFaceConfig,
  type WatchFaceSlotMetric,
  type WatchFaceSlots,
} from "../utils/watchFace";

interface WatchFaceDesignerProps {
  watchConnected: boolean;
  onToast: (kind: "ok" | "err", text: string) => void;
  onPendingChanged?: () => void;
}

function WatchPreviewSvg({
  cfg,
  onDialTap,
  onToggleChime,
}: {
  cfg: WatchFaceConfig;
  onDialTap: () => void;
  onToggleChime: () => void;
}) {
  const light = cfg.light_theme;
  const bg = light ? "#C0C0C0" : "#000000";
  const fg = light ? "#000000" : "#C0C0C0";
  const muted = light ? "#404040" : "#808080";
  const track = light ? "#808080" : "#404040";
  const teal = light ? "#004040" : "#008080";
  const accent = light ? MIP_ACCENT_HEX[cfg.accent].light : MIP_ACCENT_HEX[cfg.accent].dark;

  const isSundial = cfg.style === "sundial";
  const isMinimal = cfg.style === "minimal";
  const isTrail = cfg.style === "trail";
  const isAnalog = cfg.style === "analog";
  const showArcs = !isMinimal;

  const topText = slotSampleText(cfg.slots.top, cfg.hr_enabled);
  const leftText = slotSampleText(cfg.slots.left, cfg.hr_enabled);
  const rightText = slotSampleText(cfg.slots.right, cfg.hr_enabled);
  const botText = slotSampleText(cfg.slots.bottom, cfg.hr_enabled);
  const subText =
    cfg.slots.sub === "none" && cfg.cuckoo_chime
      ? "CUCKOO"
      : slotSampleText(cfg.slots.sub, cfg.hr_enabled);

  // Sun position for preview (10:09 AM on 06:00..20:00 solar arc)
  const sunDeg = 202 + ((10.15 - 6) / 14) * 136;
  const sunRad = (sunDeg * Math.PI) / 180;
  const sunX = 120 + 97.5 * Math.cos(sunRad);
  const sunY = 120 + 97.5 * Math.sin(sunRad);

  const ticks = Array.from({ length: 12 }, (_, i) => {
    const a = (i * Math.PI) / 6 - Math.PI / 2;
    const card = i % 3 === 0;
    const rIn = card ? 94 : 100;
    const rOut = 108;
    return {
      i,
      card,
      x1: 120 + rIn * Math.cos(a),
      y1: 120 + rIn * Math.sin(a),
      x2: 120 + rOut * Math.cos(a),
      y2: 120 + rOut * Math.sin(a),
    };
  });

  // Analog hands at 10:09
  const hAngle = (10 + 9 / 60) * (Math.PI / 6) - Math.PI / 2;
  const mAngle = (9 / 60) * (2 * Math.PI) - Math.PI / 2;

  return (
    <div
      style={{
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        gap: 10,
      }}
    >
      <div
        role="button"
        tabIndex={0}
        title="Knock 3 times..."
        onClick={onDialTap}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onDialTap();
          }
        }}
        style={{
          width: 256,
          height: 256,
          borderRadius: "50%",
          padding: 8,
          background: "#1c2026",
          boxShadow: "0 10px 28px rgba(0,0,0,0.45)",
          cursor: "pointer",
        }}
      >
        <svg viewBox="0 0 240 240" width={240} height={240} style={{ borderRadius: "50%", display: "block" }}>
          <circle cx={120} cy={120} r={120} fill={bg} />

          {/* Left steps rim arc */}
          {showArcs && cfg.show_step_arc && (
            <>
              <path
                d="M 48 197 A 110 110 0 0 1 48 43"
                fill="none"
                stroke={track}
                strokeWidth={5}
                strokeLinecap="round"
              />
              <path
                d="M 48 197 A 110 110 0 0 1 22 92"
                fill="none"
                stroke={accent}
                strokeWidth={5}
                strokeLinecap="round"
              />
            </>
          )}

          {/* Right active-minutes rim arc */}
          {showArcs && cfg.show_activity_arc && (
            <>
              <path
                d="M 192 43 A 110 110 0 0 1 192 197"
                fill="none"
                stroke={track}
                strokeWidth={5}
                strokeLinecap="round"
              />
              <path
                d="M 192 43 A 110 110 0 0 1 224 128"
                fill="none"
                stroke={teal}
                strokeWidth={5}
                strokeLinecap="round"
              />
            </>
          )}

          {/* Sundial solar daylight arc */}
          {isSundial && (
            <>
              <path
                d="M 30 83 A 97.5 97.5 0 0 1 210 83"
                fill="none"
                stroke={track}
                strokeWidth={3}
                strokeLinecap="round"
              />
              <path
                d={`M 30 83 A 97.5 97.5 0 0 1 ${sunX.toFixed(1)} ${sunY.toFixed(1)}`}
                fill="none"
                stroke={accent}
                strokeWidth={3}
                strokeLinecap="round"
              />
              <circle cx={sunX} cy={sunY} r={6} fill={accent} />
            </>
          )}

          {/* Analog dial */}
          {isAnalog && (
            <>
              {ticks.map((t) => (
                <line
                  key={t.i}
                  x1={t.x1}
                  y1={t.y1}
                  x2={t.x2}
                  y2={t.y2}
                  stroke={t.card ? accent : muted}
                  strokeWidth={t.card ? 4 : 2}
                  strokeLinecap="round"
                />
              ))}
              <text x={120} y={66} textAnchor="middle" fill={muted} fontSize={14} fontWeight={500}>
                {topText}
              </text>
              <text x={58} y={125} textAnchor="middle" fill={fg} fontSize={13}>
                {leftText}
              </text>
              <text x={182} y={125} textAnchor="middle" fill={fg} fontSize={13}>
                {rightText}
              </text>
              <text x={120} y={175} textAnchor="middle" fill={accent} fontSize={16} fontWeight={600}>
                {botText}
              </text>
              {subText && (
                <text x={120} y={197} textAnchor="middle" fill={muted} fontSize={11}>
                  {subText}
                </text>
              )}
              <line
                x1={120}
                y1={120}
                x2={120 + 54 * Math.cos(hAngle)}
                y2={120 + 54 * Math.sin(hAngle)}
                stroke={fg}
                strokeWidth={6}
                strokeLinecap="round"
              />
              <line
                x1={120}
                y1={120}
                x2={120 + 82 * Math.cos(mAngle)}
                y2={120 + 82 * Math.sin(mAngle)}
                stroke={accent}
                strokeWidth={4}
                strokeLinecap="round"
              />
              <circle cx={120} cy={120} r={6} fill={accent} />
            </>
          )}

          {/* Sundial digital layout */}
          {isSundial && (
            <>
              <text x={120} y={56} textAnchor="middle" fill={muted} fontSize={14} fontWeight={500}>
                {topText}
              </text>
              <rect x={52} y={68} width={136} height={1} fill={track} />
              <text x={120} y={122} textAnchor="middle" fill={fg} fontSize={50} fontWeight={600}>
                10:09
              </text>
              <rect x={40} y={136} width={160} height={1} fill={track} />
              <text x={72} y={160} textAnchor="middle" fill={fg} fontSize={14}>
                {leftText}
              </text>
              <text x={168} y={160} textAnchor="middle" fill={fg} fontSize={14}>
                {rightText}
              </text>
              <text x={120} y={187} textAnchor="middle" fill={accent} fontSize={17} fontWeight={600}>
                {botText}
              </text>
              {subText && (
                <text x={120} y={208} textAnchor="middle" fill={muted} fontSize={12}>
                  {subText}
                </text>
              )}
            </>
          )}

          {/* Minimal digital layout */}
          {isMinimal && (
            <>
              <text x={120} y={70} textAnchor="middle" fill={muted} fontSize={15} fontWeight={500}>
                {topText}
              </text>
              <text x={120} y={132} textAnchor="middle" fill={fg} fontSize={52} fontWeight={600}>
                10:09
              </text>
              <text x={120} y={178} textAnchor="middle" fill={accent} fontSize={18} fontWeight={600}>
                {botText}
              </text>
            </>
          )}

          {/* Trail athletic digital layout */}
          {isTrail && (
            <>
              <text x={120} y={48} textAnchor="middle" fill={muted} fontSize={14} fontWeight={500}>
                {topText}
              </text>
              <rect x={38} y={62} width={164} height={2} fill={accent} />
              <text x={120} y={122} textAnchor="middle" fill={fg} fontSize={50} fontWeight={600}>
                10:09
              </text>
              <rect x={32} y={136} width={176} height={2} fill={accent} />
              <text x={54} y={166} textAnchor="middle" fill={fg} fontSize={13}>
                {leftText}
              </text>
              <text x={120} y={166} textAnchor="middle" fill={accent} fontSize={16} fontWeight={600}>
                {botText}
              </text>
              <text x={186} y={166} textAnchor="middle" fill={fg} fontSize={13}>
                {rightText}
              </text>
              {subText && (
                <text x={120} y={200} textAnchor="middle" fill={muted} fontSize={12}>
                  {subText}
                </text>
              )}
            </>
          )}
        </svg>
      </div>
      <div className="row" style={{ gap: 8, alignItems: "center" }}>
        <span className="muted" style={{ fontSize: 12 }}>
          240×240 ABGR2222 preview · {cfg.light_theme ? "Daylight" : "Dark"} ·{" "}
          {usesHeartRateSlot(cfg) ? "HR active" : "HR off (battery saver)"}
        </span>
        <button
          type="button"
          aria-label="Hourly Chime"
          title="Hourly Chime"
          onClick={onToggleChime}
          style={{
            background: "transparent",
            border: "none",
            padding: 2,
            cursor: "pointer",
            color: "var(--muted)",
            opacity: cfg.cuckoo_chime ? 0.9 : 0.35,
            display: "inline-flex",
            alignItems: "center",
          }}
        >
          <Bell size={13} />
        </button>
      </div>
    </div>
  );
}

export function WatchFaceDesigner({
  watchConnected,
  onToast,
  onPendingChanged,
}: WatchFaceDesignerProps) {
  const [cfg, setCfg] = useState<WatchFaceConfig>(DEFAULT_WATCH_FACE);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [chimeUnlocked, setChimeUnlocked] = useState(false);
  const [dialTaps, setDialTaps] = useState(0);

  useEffect(() => {
    void invoke<WatchFaceConfig>("get_watch_face_config")
      .then((loaded) => {
        setCfg(loaded);
        if (loaded.cuckoo_chime) setChimeUnlocked(true);
      })
      .catch((err) => onToast("err", String(err)))
      .finally(() => setLoading(false));
  }, [onToast]);

  const activePresetId = matchingPresetId(cfg);

  const handleDialTap = () => {
    const next = dialTaps + 1;
    if (next >= 3) {
      setDialTaps(0);
      playCuckooPreview();
      if (!chimeUnlocked) {
        setChimeUnlocked(true);
        onToast("ok", "Cuckoo! Hourly chime unlocked.");
      }
    } else {
      setDialTaps(next);
    }
  };

  const updateSlot = (slot: keyof WatchFaceSlots, val: WatchFaceSlotMetric) => {
    setCfg((prev) => ({ ...prev, slots: { ...prev.slots, [slot]: val } }));
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const saved = await invoke<WatchFaceConfig>("save_watch_face_config", { config: cfg });
      setCfg(saved);
      onPendingChanged?.();
      onToast("ok", "Watch face saved & queued for next watch sync.");
    } catch (err) {
      onToast("err", String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleSyncNow = async () => {
    setSyncing(true);
    try {
      const saved = await invoke<WatchFaceConfig>("save_watch_face_config", { config: cfg });
      setCfg(saved);
      await invoke<boolean>("sync_watch_face_now");
      onPendingChanged?.();
      onToast("ok", "Synced face.json to Blaze Sundial.");
    } catch (err) {
      onToast("err", String(err));
    } finally {
      setSyncing(false);
    }
  };

  if (loading) {
    return (
      <div className="card">
        <p className="muted" style={{ margin: 0 }}>
          Loading Blaze Sundial watch face configuration...
        </p>
      </div>
    );
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="card" style={{ display: "flex", flexWrap: "wrap", gap: 24, alignItems: "flex-start" }}>
        <WatchPreviewSvg
          cfg={cfg}
          onDialTap={handleDialTap}
          onToggleChime={() => setChimeUnlocked((v) => !v)}
        />

        <div style={{ flex: 1, minWidth: 280, display: "flex", flexDirection: "column", gap: 14 }}>
          <div className="field">
            <div className="row" style={{ justifyContent: "space-between", alignItems: "center" }}>
              <label style={{ margin: 0 }}>Preset</label>
              {activePresetId === null && (
                <span className="pill" style={{ fontSize: 11, padding: "1px 8px" }}>
                  Custom
                </span>
              )}
            </div>
            <div className="tabs" style={{ flexWrap: "wrap" }}>
              {WATCH_FACE_PRESETS.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  className={`tab ${activePresetId === p.id ? "active" : ""}`}
                  onClick={() => setCfg((prev) => ({ ...p.config, cuckoo_chime: prev.cuckoo_chime, cuckoo_vibrate: prev.cuckoo_vibrate, cuckoo_start_hour: prev.cuckoo_start_hour, cuckoo_end_hour: prev.cuckoo_end_hour }))}
                >
                  {p.label}
                </button>
              ))}
            </div>
          </div>

          <div className="field">
            <label>Style</label>
            <div className="tabs">
              {WATCH_FACE_STYLES.map((st) => (
                <button
                  key={st.id}
                  type="button"
                  className={`tab ${cfg.style === st.id ? "active" : ""}`}
                  title={st.desc}
                  onClick={() => setCfg((prev) => ({ ...prev, style: st.id }))}
                >
                  {st.label}
                </button>
              ))}
            </div>
          </div>

          <div className="row" style={{ gap: 16, flexWrap: "wrap" }}>
            <div className="field">
              <label>Theme</label>
              <div className="tabs">
                <button
                  type="button"
                  className={`tab ${!cfg.light_theme ? "active" : ""}`}
                  onClick={() => setCfg((prev) => ({ ...prev, light_theme: false }))}
                >
                  Dark
                </button>
                <button
                  type="button"
                  className={`tab ${cfg.light_theme ? "active" : ""}`}
                  onClick={() => setCfg((prev) => ({ ...prev, light_theme: true }))}
                >
                  Daylight
                </button>
              </div>
            </div>

            <div className="field">
              <label>Accent</label>
              <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                {(Object.keys(MIP_ACCENT_HEX) as WatchFaceAccent[]).map((acc) => (
                  <button
                    key={acc}
                    type="button"
                    className={`swatch-btn ${cfg.accent === acc ? "active" : ""}`}
                    onClick={() => setCfg((prev) => ({ ...prev, accent: acc }))}
                  >
                    <span
                      className="swatch-dot"
                      style={{
                        background: cfg.light_theme
                          ? MIP_ACCENT_HEX[acc].light
                          : MIP_ACCENT_HEX[acc].dark,
                      }}
                    />
                    {MIP_ACCENT_HEX[acc].label}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div className="row" style={{ gap: 14, flexWrap: "wrap", fontSize: 13 }}>
            <label className="row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={cfg.show_step_arc}
                onChange={(e) => setCfg((prev) => ({ ...prev, show_step_arc: e.target.checked }))}
              />
              Steps rim arc
            </label>
            <label className="row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={cfg.show_activity_arc}
                onChange={(e) =>
                  setCfg((prev) => ({ ...prev, show_activity_arc: e.target.checked }))
                }
              />
              Active min arc
            </label>
            <label className="row" style={{ gap: 6 }}>
              <input
                type="checkbox"
                checked={cfg.hr_enabled}
                onChange={(e) => setCfg((prev) => ({ ...prev, hr_enabled: e.target.checked }))}
              />
              <HeartPulse size={14} />
              Allow HR sensor
            </label>
          </div>

          <div className="row" style={{ gap: 8, flexWrap: "wrap", marginTop: 4 }}>
            <button type="button" className="btn" disabled={saving} onClick={handleSave}>
              <Save size={14} />
              {saving ? "Saving..." : "Save & Queue"}
            </button>
            <button
              type="button"
              className="btn primary"
              disabled={!watchConnected || syncing}
              onClick={handleSyncNow}
            >
              <Upload size={14} />
              {syncing ? "Syncing..." : "Sync to Watch Now"}
            </button>
          </div>
        </div>
      </div>

      <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
        <div>
          <h3 style={{ margin: 0 }}>Data Fields</h3>
          <p className="muted" style={{ margin: "4px 0 0", fontSize: 13 }}>
            Choose what appears in each spot on the watch face.
          </p>
        </div>
        <div
          style={{
            display: "grid",
            gridTemplateColumns: "repeat(auto-fit, minmax(150px, 1fr))",
            gap: 12,
          }}
        >
          {(
            [
              ["top", "Top"],
              ["left", "Left"],
              ["right", "Right"],
              ["bottom", "Bottom (accent)"],
              ["sub", "Footer"],
            ] as [keyof WatchFaceSlots, string][]
          ).map(([key, label]) => (
            <div className="field" key={key}>
              <label>{label}</label>
              <select
                value={cfg.slots[key]}
                onChange={(e) => updateSlot(key, e.target.value as WatchFaceSlotMetric)}
              >
                {WATCH_FACE_SLOTS.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </div>
          ))}
        </div>
      </div>

      {(chimeUnlocked || cfg.cuckoo_chime) && (
        <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap" }}>
            <div className="row" style={{ gap: 8 }}>
              <Bell size={16} />
              <h3 style={{ margin: 0 }}>Hourly Chime</h3>
            </div>
            <button
              type="button"
              className="btn ghost"
              style={{ fontSize: 12 }}
              onClick={playCuckooPreview}
            >
              Preview Chime
            </button>
          </div>
          <p className="muted" style={{ margin: 0, fontSize: 13 }}>
            Plays a classic two-tone cuckoo chirp on the hour during your daytime window (and a
            double call at noon). Silent by default.
          </p>
          <div className="row" style={{ gap: 16, flexWrap: "wrap", alignItems: "flex-end" }}>
            <label className="row" style={{ gap: 6, fontSize: 13, marginBottom: 6 }}>
              <input
                type="checkbox"
                checked={cfg.cuckoo_chime}
                onChange={(e) => setCfg((prev) => ({ ...prev, cuckoo_chime: e.target.checked }))}
              />
              Enable hourly chime
            </label>
            <label className="row" style={{ gap: 6, fontSize: 13, marginBottom: 6 }}>
              <input
                type="checkbox"
                checked={cfg.cuckoo_vibrate}
                onChange={(e) => setCfg((prev) => ({ ...prev, cuckoo_vibrate: e.target.checked }))}
              />
              Double-buzz on the hour
            </label>
            <div className="field">
              <label>Start hour (0-23)</label>
              <input
                type="number"
                min={0}
                max={23}
                style={{ width: 80 }}
                value={cfg.cuckoo_start_hour}
                onChange={(e) =>
                  setCfg((prev) => ({ ...prev, cuckoo_start_hour: clampHour(Number(e.target.value)) }))
                }
              />
            </div>
            <div className="field">
              <label>End hour (0-23)</label>
              <input
                type="number"
                min={0}
                max={23}
                style={{ width: 80 }}
                value={cfg.cuckoo_end_hour}
                onChange={(e) =>
                  setCfg((prev) => ({ ...prev, cuckoo_end_hour: clampHour(Number(e.target.value)) }))
                }
              />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
