import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Copy, Mountain, Plus } from "lucide-react";
import type { StoredRouteDetail, TurnType } from "../types";
import { formatDistance } from "../utils/format";
import {
  computeCoursePacing,
  formatClock,
  parseGoalTimeSec,
  type ClimbEffort,
  type SplitStrategy,
} from "../utils/pacing";

interface CoursePacingPanelProps {
  detail: StoredRouteDetail;
  units: "km" | "mi";
  onDetailUpdated: (next: StoredRouteDetail) => void;
  onPendingChanged?: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

export function CoursePacingPanel({
  detail,
  units,
  onDetailUpdated,
  onPendingChanged,
  onToast,
}: CoursePacingPanelProps) {
  const defaultGoal = useMemo(() => {
    const baseSec = (detail.summary.distance_m / 1000) * 360 + detail.summary.ascent_m * 0.6;
    return formatClock(Math.max(300, baseSec));
  }, [detail.summary.id, detail.summary.distance_m, detail.summary.ascent_m]);

  const [goalText, setGoalText] = useState(defaultGoal);
  const [effort, setEffort] = useState<ClimbEffort>("balanced");
  const [strategy, setStrategy] = useState<SplitStrategy>("even");
  const [cpName, setCpName] = useState("");
  const [cpDist, setCpDist] = useState("");
  const [cpType, setCpType] = useState<TurnType>("water");
  const [addingCp, setAddingCp] = useState(false);

  const climbs = detail.climbs ?? [];
  const goalSec = parseGoalTimeSec(goalText) ?? 0;

  const rows = useMemo(
    () =>
      computeCoursePacing(
        detail.points,
        detail.cues,
        climbs,
        goalSec,
        units,
        effort,
        strategy
      ),
    [detail.points, detail.cues, climbs, goalSec, units, effort, strategy]
  );

  const handleAddCheckpoint = async () => {
    const name = cpName.trim();
    const rawDist = Number(cpDist);
    if (!name || !Number.isFinite(rawDist) || rawDist < 0) {
      onToast("err", "Enter a checkpoint name and valid distance.");
      return;
    }
    const distM = units === "mi" ? rawDist * 1609.344 : rawDist * 1000;
    setAddingCp(true);
    try {
      const updated = await invoke<StoredRouteDetail>("add_route_checkpoint", {
        id: detail.summary.id,
        checkpoint: { name, dist_m: distM, turn_type: cpType },
      });
      onDetailUpdated(updated);
      onPendingChanged?.();
      setCpName("");
      setCpDist("");
      onToast("ok", `Added "${name}" to route cues.`);
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setAddingCp(false);
    }
  };

  const handleCopyBand = async () => {
    const unitLabel = units === "mi" ? "/mi" : "/km";
    const lines = [
      `${detail.summary.name} - Goal ${goalText}`,
      ...rows.map((r) => {
        const pace =
          units === "mi" ? r.targetPaceSecPerKm * 1.609344 : r.targetPaceSecPerKm;
        return `${r.label}: ${formatClock(pace)}${unitLabel} | ETA ${formatClock(r.etaSec)}`;
      }),
    ];
    try {
      await navigator.clipboard.writeText(lines.join("\n"));
      onToast("ok", "Copied pacing band.");
    } catch {
      onToast("err", "Could not copy to clipboard.");
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      {climbs.length > 0 && (
        <div>
          <div className="row" style={{ gap: 6, marginBottom: 6 }}>
            <Mountain size={14} />
            <strong>Detected Climbs ({climbs.length})</strong>
          </div>
          <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
            {climbs.map((c, idx) => (
              <span key={idx} className="pill">
                Climb {idx + 1}: {formatDistance(c.end_dist_m - c.start_dist_m, units)}, +{c.gain_m} m ({c.avg_grade_pct.toFixed(1)}%)
              </span>
            ))}
          </div>
        </div>
      )}

      <div
        style={{
          borderTop: "1px solid var(--border)",
          paddingTop: 10,
          display: "flex",
          flexDirection: "column",
          gap: 10,
        }}
      >
        <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
          <strong>Course Pacing & Aid Stations</strong>
          <button
            type="button"
            className="btn sm"
            disabled={rows.length === 0}
            onClick={handleCopyBand}
          >
            <Copy size={12} /> Copy Band
          </button>
        </div>

        <div className="row" style={{ flexWrap: "wrap", gap: 10, alignItems: "flex-end" }}>
          <div className="field" style={{ width: 120 }}>
            <label>Goal Time</label>
            <input
              className="inline-input tabular"
              value={goalText}
              onChange={(e) => setGoalText(e.target.value)}
              placeholder="2:30:00"
            />
          </div>
          <div className="field" style={{ width: 140 }}>
            <label>Climb Effort</label>
            <select
              className="inline-input"
              value={effort}
              onChange={(e) => setEffort(e.target.value as ClimbEffort)}
            >
              <option value="conservative">Conservative</option>
              <option value="balanced">Balanced</option>
              <option value="aggressive">Aggressive</option>
            </select>
          </div>
          <div className="field" style={{ width: 125 }}>
            <label>Splits</label>
            <select
              className="inline-input"
              value={strategy}
              onChange={(e) => setStrategy(e.target.value as SplitStrategy)}
            >
              <option value="even">Even</option>
              <option value="negative">Negative</option>
            </select>
          </div>
        </div>

        <div className="row" style={{ flexWrap: "wrap", gap: 8, alignItems: "flex-end" }}>
          <div className="field" style={{ minWidth: 150, flex: 1 }}>
            <label>Add Aid Station / Checkpoint</label>
            <input
              className="inline-input"
              value={cpName}
              onChange={(e) => setCpName(e.target.value)}
              placeholder="Aid 1 - Water"
              maxLength={40}
            />
          </div>
          <div className="field" style={{ width: 95 }}>
            <label>Dist ({units})</label>
            <input
              className="inline-input tabular"
              type="number"
              step="0.1"
              min="0"
              value={cpDist}
              onChange={(e) => setCpDist(e.target.value)}
              placeholder="5.0"
            />
          </div>
          <div className="field" style={{ width: 110 }}>
            <label>Type</label>
            <select
              className="inline-input"
              value={cpType}
              onChange={(e) => setCpType(e.target.value as TurnType)}
            >
              <option value="water">Water</option>
              <option value="summit">Summit</option>
              <option value="info">Note</option>
            </select>
          </div>
          <button
            type="button"
            className="btn sm"
            disabled={addingCp}
            onClick={handleAddCheckpoint}
          >
            <Plus size={12} /> Add
          </button>
        </div>

        {rows.length > 0 && (
          <div style={{ maxHeight: 240, overflowY: "auto" }}>
            <table className="table">
              <thead>
                <tr>
                  <th>Point</th>
                  <th>Dist</th>
                  <th>Grade</th>
                  <th>Target Pace</th>
                  <th>ETA</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r, i) => {
                  const paceSec =
                    units === "mi"
                      ? r.targetPaceSecPerKm * 1.609344
                      : r.targetPaceSecPerKm;
                  return (
                    <tr key={`${r.kind}-${i}`}>
                      <td>
                        <span
                          className={
                            r.kind === "aid"
                              ? "pill accent"
                              : r.kind === "climb"
                              ? "pill"
                              : undefined
                          }
                        >
                          {r.label}
                        </span>
                      </td>
                      <td className="tabular">{formatDistance(r.distM, units)}</td>
                      <td className="tabular">{r.avgGradePct.toFixed(1)}%</td>
                      <td className="tabular">
                        {formatClock(paceSec)}/{units}
                      </td>
                      <td className="tabular">{formatClock(r.etaSec)}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </div>
  );
}
