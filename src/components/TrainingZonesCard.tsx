import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Download } from "lucide-react";
import type { TrainingZones } from "../types";
import {
  formatHrZoneRange,
  formatPaceInput,
  formatPaceZoneRange,
  hrZonesFromLthr,
  hrZonesFromMaxHr,
  paceZonesFromThreshold,
  parsePaceInput,
} from "../utils/zones";

interface TrainingZonesCardProps {
  zones: TrainingZones;
  units: "km" | "mi";
  hasIntervalsKey: boolean;
  onSaveZones: (next: TrainingZones, toastMsg: string) => Promise<void>;
  onToast: (kind: "ok" | "err", text: string) => void;
}

export function TrainingZonesCard({
  zones,
  units,
  hasIntervalsKey,
  onSaveZones,
  onToast,
}: TrainingZonesCardProps) {
  const [draft, setDraft] = useState<TrainingZones>(zones);
  const [thresholdPaceText, setThresholdPaceText] = useState<string>(
    formatPaceInput(zones.threshold_pace_sec_per_km, units)
  );
  const [paceTexts, setPaceTexts] = useState<string[]>(
    zones.pace_zones_sec_per_km.map((s) => formatPaceInput(s, units))
  );
  const [pulling, setPulling] = useState(false);

  useEffect(() => {
    setDraft(zones);
    setThresholdPaceText(formatPaceInput(zones.threshold_pace_sec_per_km, units));
    setPaceTexts(zones.pace_zones_sec_per_km.map((s) => formatPaceInput(s, units)));
  }, [zones, units]);

  const applyMaxHrPreset = () => {
    setDraft((prev) => ({
      ...prev,
      hr_zones: hrZonesFromMaxHr(prev.hr_max),
    }));
  };

  const applyLthrPreset = () => {
    setDraft((prev) => ({
      ...prev,
      hr_zones: hrZonesFromLthr(prev.hr_lthr),
    }));
  };

  const applyPacePreset = () => {
    const parsed = parsePaceInput(thresholdPaceText, units);
    if (parsed === null) {
      onToast("err", `Enter threshold pace as mm:ss (per ${units}).`);
      return;
    }
    const nextPace = paceZonesFromThreshold(parsed);
    setDraft((prev) => ({
      ...prev,
      threshold_pace_sec_per_km: parsed,
      pace_zones_sec_per_km: nextPace,
    }));
    setPaceTexts(nextPace.map((s) => formatPaceInput(s, units)));
  };

  const handlePullIntervals = async () => {
    setPulling(true);
    try {
      const pulled = await invoke<TrainingZones>("pull_intervals_zones");
      setDraft(pulled);
      setThresholdPaceText(formatPaceInput(pulled.threshold_pace_sec_per_km, units));
      setPaceTexts(pulled.pace_zones_sec_per_km.map((s) => formatPaceInput(s, units)));
      await onSaveZones(pulled, "Pulled training zones from Intervals.icu.");
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setPulling(false);
    }
  };

  const handleSave = async () => {
    const parsedThreshold =
      parsePaceInput(thresholdPaceText, units) ?? draft.threshold_pace_sec_per_km;
    const nextPace: [number, number, number, number] = [
      draft.pace_zones_sec_per_km[0],
      draft.pace_zones_sec_per_km[1],
      draft.pace_zones_sec_per_km[2],
      draft.pace_zones_sec_per_km[3],
    ];
    for (let i = 0; i < 4; i++) {
      const p = parsePaceInput(paceTexts[i], units);
      if (p === null) {
        onToast("err", `Enter a valid pace (mm:ss/${units}) for Z${i + 1}/Z${i + 2}.`);
        return;
      }
      nextPace[i] = p;
    }
    await onSaveZones(
      {
        ...draft,
        threshold_pace_sec_per_km: parsedThreshold,
        pace_zones_sec_per_km: nextPace,
      },
      "Training zones saved."
    );
  };

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <div>
          <h3 style={{ margin: 0 }}>Training Zones (HR &amp; Pace)</h3>
          <p className="muted" style={{ margin: "2px 0 0" }}>
            Used for Activity time-in-zone bars and 7d / 30d / 90d intensity distribution.
          </p>
        </div>
        <button
          className="btn"
          disabled={!hasIntervalsKey || pulling}
          onClick={handlePullIntervals}
          title={
            hasIntervalsKey
              ? "Import HR and Pace zones from your Intervals.icu athlete profile"
              : "Configure an Intervals.icu API key first"
          }
        >
          <Download size={14} /> {pulling ? "Pulling..." : "Pull from Intervals.icu"}
        </button>
      </div>

      {/* HR Zones */}
      <div className="zone-settings-section">
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
          <strong style={{ fontSize: 13.5 }}>Heart Rate Zones (bpm)</strong>
          <div className="row" style={{ gap: 8 }}>
            <input
              type="number"
              className="inline-input sm"
              style={{ width: 68 }}
              min={100}
              max={240}
              aria-label="Max HR"
              value={draft.hr_max}
              onChange={(e) =>
                setDraft({ ...draft, hr_max: Number(e.target.value) || draft.hr_max })
              }
            />
            <button className="btn sm" onClick={applyMaxHrPreset}>
              Max HR %
            </button>
            <input
              type="number"
              className="inline-input sm"
              style={{ width: 68 }}
              min={80}
              max={230}
              aria-label="Lactate Threshold HR"
              value={draft.hr_lthr}
              onChange={(e) =>
                setDraft({ ...draft, hr_lthr: Number(e.target.value) || draft.hr_lthr })
              }
            />
            <button className="btn sm" onClick={applyLthrPreset}>
              LTHR %
            </button>
          </div>
        </div>

        <div className="zone-settings-grid">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="field">
              <label>{`Z${i + 1} max bpm`}</label>
              <input
                type="number"
                min={60}
                max={240}
                value={draft.hr_zones[i]}
                onChange={(e) => {
                  const val = Number(e.target.value) || draft.hr_zones[i];
                  const next: [number, number, number, number] = [...draft.hr_zones];
                  next[i] = val;
                  setDraft({ ...draft, hr_zones: next });
                }}
              />
            </div>
          ))}
        </div>
        <div className="zone-preview-strip tabular">
          {[0, 1, 2, 3, 4].map((idx) => (
            <span key={idx} className={`zone-badge z${idx + 1}`}>
              Z{idx + 1} {formatHrZoneRange(idx, draft.hr_zones)}
            </span>
          ))}
        </div>
      </div>

      {/* Pace Zones */}
      <div className="zone-settings-section">
        <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
          <strong style={{ fontSize: 13.5 }}>
            Pace Zones (Running, min/{units})
          </strong>
          <div className="row" style={{ gap: 8 }}>
            <input
              type="text"
              className="inline-input sm"
              style={{ width: 78 }}
              placeholder={units === "mi" ? "7:15" : "4:30"}
              aria-label="Threshold pace"
              value={thresholdPaceText}
              onChange={(e) => setThresholdPaceText(e.target.value)}
            />
            <button className="btn sm" onClick={applyPacePreset}>
              Apply Threshold
            </button>
          </div>
        </div>

        <div className="zone-settings-grid">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="field">
              <label>{`Z${i + 1}/Z${i + 2} (/${units})`}</label>
              <input
                type="text"
                placeholder={formatPaceInput(draft.pace_zones_sec_per_km[i], units)}
                value={paceTexts[i] ?? ""}
                onChange={(e) => {
                  const next = [...paceTexts];
                  next[i] = e.target.value;
                  setPaceTexts(next);
                }}
              />
            </div>
          ))}
        </div>
        <div className="zone-preview-strip tabular">
          {[0, 1, 2, 3, 4].map((idx) => (
            <span key={idx} className={`zone-badge z${idx + 1}`}>
              Z{idx + 1} {formatPaceZoneRange(idx, draft.pace_zones_sec_per_km, units)}
            </span>
          ))}
        </div>
      </div>

      <div className="row">
        <button className="btn primary" onClick={handleSave}>
          Save Training Zones
        </button>
      </div>
    </div>
  );
}
