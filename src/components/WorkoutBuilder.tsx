import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { ArrowDown, ArrowUp, Download, Plus, Repeat, Upload, X } from "lucide-react";
import { formatDistance, formatDurationMs } from "../utils/format";
import {
  compileBuilderToProgram,
  defaultStep,
  estimateBuilderTotals,
  expandBuilderSteps,
  formatSecMMSS,
  newBuilderId,
  parseMMSSToSec,
  WORKOUT_TEMPLATES,
  type BuilderEndKind,
  type BuilderIntensity,
  type BuilderNode,
  type BuilderStep,
  type BuilderTargetKind,
} from "../utils/workoutBuilder";

interface WorkoutBuilderProps {
  units: "km" | "mi";
  watchConnected: boolean;
  onPushed: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

const SPORT_OPTIONS: { label: string; sport: string; subSport: string }[] = [
  { label: "Running", sport: "running", subSport: "generic" },
  { label: "Trail Run", sport: "running", subSport: "trail" },
  { label: "Track", sport: "running", subSport: "track" },
  { label: "Treadmill", sport: "running", subSport: "treadmill" },
  { label: "Cycling", sport: "cycling", subSport: "generic" },
];

const INTENSITY_COLOR: Record<BuilderIntensity, string> = {
  warmup: "var(--warn)",
  active: "var(--accent)",
  recovery: "var(--ok)",
  rest: "var(--muted)",
  cooldown: "var(--blue)",
};

export function WorkoutBuilder({
  units,
  watchConnected,
  onPushed,
  onToast,
}: WorkoutBuilderProps) {
  const [name, setName] = useState("5x1K Threshold");
  const [sportKey, setSportKey] = useState("running:generic");
  const [scheduledDate, setScheduledDate] = useState("");
  const [nodes, setNodes] = useState<BuilderNode[]>(() => WORKOUT_TEMPLATES[1].build());
  const [pushing, setPushing] = useState(false);

  const [sport, subSport] = sportKey.split(":");
  const totals = useMemo(() => estimateBuilderTotals(nodes), [nodes]);
  const expanded = useMemo(() => expandBuilderSteps(nodes), [nodes]);
  const overSteps = totals.fitStepCount > 100;

  const weightOf = (s: BuilderStep): number => {
    if (s.endKind === "time") return Math.max(20, s.durationSec);
    if (s.endKind === "distance") return Math.max(20, s.distanceM / 3.0);
    return 90;
  };
  const totalWeight = Math.max(1, expanded.reduce((acc, s) => acc + weightOf(s), 0));

  const addTopStep = (intensity: BuilderIntensity) => {
    setNodes((prev) => [...prev, { kind: "step", step: defaultStep(intensity) }]);
  };

  const addRepeatBlock = () => {
    setNodes((prev) => [
      ...prev,
      {
        kind: "repeat",
        id: newBuilderId("rep"),
        count: 4,
        steps: [
          { ...defaultStep("active", "Effort"), durationSec: 180, targetKind: "hr_zone", hrZone: 4 },
          { ...defaultStep("recovery", "Recover"), durationSec: 90, targetKind: "hr_zone", hrZone: 2 },
        ],
      },
    ]);
  };

  const moveNode = (idx: number, dir: -1 | 1) => {
    setNodes((prev) => {
      const j = idx + dir;
      if (j < 0 || j >= prev.length) return prev;
      const next = [...prev];
      [next[idx], next[j]] = [next[j], next[idx]];
      return next;
    });
  };

  const handlePush = async () => {
    if (totals.fitStepCount === 0) {
      onToast("err", "Add at least one workout step first.");
      return;
    }
    if (overSteps) {
      onToast("err", "Workout exceeds 100 FIT step limit.");
      return;
    }
    setPushing(true);
    try {
      const program = compileBuilderToProgram(name, "", sport, subSport, nodes, units);
      if (watchConnected) {
        const path = await invoke<string>("push_workout_program", {
          program,
          scheduledDate: scheduledDate || null,
        });
        onToast("ok", `Pushed workout to ${path}`);
      } else {
        await invoke<string>("queue_workout_program", {
          program,
          scheduledDate: scheduledDate || null,
        });
        onToast("ok", `Queued "${program.name}" for next watch sync.`);
      }
      onPushed();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setPushing(false);
    }
  };

  const handleExport = async () => {
    if (totals.fitStepCount === 0) {
      onToast("err", "Add at least one workout step first.");
      return;
    }
    const slug = name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_|_$/g, "") || "workout";
    const dest = await save({
      defaultPath: `${slug}.fit`,
      filters: [{ name: "FIT Workout", extensions: ["fit"] }],
    });
    if (!dest) return;
    try {
      const program = compileBuilderToProgram(name, "", sport, subSport, nodes, units);
      const bytes = await invoke<number>("export_workout_program_fit", {
        program,
        destPath: dest,
      });
      onToast("ok", `Exported ${bytes} bytes to ${dest}`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const renderStepRow = (
    step: BuilderStep,
    onPatch: (patch: Partial<BuilderStep>) => void,
    controls: React.ReactNode
  ) => (
    <div className="wb-step-row" style={{ borderLeftColor: INTENSITY_COLOR[step.intensity] }}>
      <div className="wb-step-main">
        <select
          className="rb-input wb-select-sm"
          value={step.intensity}
          onChange={(e) => onPatch({ intensity: e.target.value as BuilderIntensity })}
          aria-label="Step intensity"
        >
          <option value="warmup">Warmup</option>
          <option value="active">Active</option>
          <option value="recovery">Recovery</option>
          <option value="rest">Rest</option>
          <option value="cooldown">Cooldown</option>
        </select>

        <input
          type="text"
          className="rb-input wb-name-input"
          value={step.name}
          onChange={(e) => onPatch({ name: e.target.value })}
          placeholder="Step name"
        />

        <select
          className="rb-input wb-select-sm"
          value={step.endKind}
          onChange={(e) => onPatch({ endKind: e.target.value as BuilderEndKind })}
          aria-label="Step duration type"
        >
          <option value="time">Time</option>
          <option value="distance">Distance</option>
          <option value="open">Open (Lap)</option>
        </select>

        {step.endKind === "time" && (
          <input
            type="text"
            className="rb-input wb-tiny tabular"
            defaultValue={formatSecMMSS(step.durationSec)}
            key={`${step.id}-t-${step.durationSec}`}
            onBlur={(e) => onPatch({ durationSec: parseMMSSToSec(e.target.value, step.durationSec) })}
            title="mm:ss"
            placeholder="5:00"
          />
        )}
        {step.endKind === "distance" && (
          <div className="row" style={{ gap: 4 }}>
            <input
              type="number"
              className="rb-input wb-tiny tabular"
              min={50}
              step={100}
              value={step.distanceM}
              onChange={(e) => onPatch({ distanceM: Math.max(50, Number(e.target.value) || 0) })}
            />
            <span className="muted" style={{ fontSize: 11 }}>m</span>
          </div>
        )}

        <select
          className="rb-input wb-select-sm"
          value={step.targetKind}
          onChange={(e) => onPatch({ targetKind: e.target.value as BuilderTargetKind })}
          aria-label="Step target type"
        >
          <option value="open">No Target</option>
          <option value="hr_zone">HR Zone</option>
          <option value="hr_bpm">HR BPM</option>
          <option value="pace">Pace ({units === "mi" ? "/mi" : "/km"})</option>
        </select>

        {step.targetKind === "hr_zone" && (
          <select
            className="rb-input wb-tiny"
            value={step.hrZone}
            onChange={(e) => onPatch({ hrZone: Number(e.target.value) })}
          >
            {[1, 2, 3, 4, 5].map((z) => (
              <option key={z} value={z}>Z{z}</option>
            ))}
          </select>
        )}

        {step.targetKind === "hr_bpm" && (
          <div className="row tabular" style={{ gap: 4 }}>
            <input
              type="number"
              className="rb-input wb-tiny"
              value={step.hrLow}
              onChange={(e) => onPatch({ hrLow: Number(e.target.value) || 120 })}
            />
            <span className="muted">-</span>
            <input
              type="number"
              className="rb-input wb-tiny"
              value={step.hrHigh}
              onChange={(e) => onPatch({ hrHigh: Number(e.target.value) || 160 })}
            />
          </div>
        )}

        {step.targetKind === "pace" && (
          <div className="row tabular" style={{ gap: 4 }}>
            <input
              type="text"
              className="rb-input wb-tiny"
              defaultValue={formatSecMMSS(step.paceFastSecPerUnit)}
              key={`${step.id}-pf-${step.paceFastSecPerUnit}`}
              onBlur={(e) =>
                onPatch({
                  paceFastSecPerUnit: parseMMSSToSec(e.target.value, step.paceFastSecPerUnit),
                })
              }
              title="Fastest pace mm:ss"
            />
            <span className="muted">-</span>
            <input
              type="text"
              className="rb-input wb-tiny"
              defaultValue={formatSecMMSS(step.paceSlowSecPerUnit)}
              key={`${step.id}-ps-${step.paceSlowSecPerUnit}`}
              onBlur={(e) =>
                onPatch({
                  paceSlowSecPerUnit: parseMMSSToSec(e.target.value, step.paceSlowSecPerUnit),
                })
              }
              title="Slowest pace mm:ss"
            />
          </div>
        )}
      </div>
      <div className="row" style={{ gap: 4 }}>{controls}</div>
    </div>
  );

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
      {/* Header / Meta */}
      <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
        <div className="row between" style={{ flexWrap: "wrap", gap: 10 }}>
          <div className="row" style={{ gap: 8, flexWrap: "wrap", flex: 1 }}>
            <input
              type="text"
              className="rb-input"
              style={{ maxWidth: 260, fontWeight: 600 }}
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Workout name"
            />
            <select
              className="rb-input"
              style={{ width: 135 }}
              value={sportKey}
              onChange={(e) => setSportKey(e.target.value)}
            >
              {SPORT_OPTIONS.map((o) => (
                <option key={`${o.sport}:${o.subSport}`} value={`${o.sport}:${o.subSport}`}>
                  {o.label}
                </option>
              ))}
            </select>
            <input
              type="date"
              className="rb-input"
              style={{ width: 155 }}
              value={scheduledDate}
              onChange={(e) => setScheduledDate(e.target.value)}
              title="Optional schedule date (blank = watch library)"
            />
          </div>
          <div className="row" style={{ gap: 6 }}>
            <button type="button" className="btn sm" onClick={handleExport} disabled={overSteps}>
              <Download size={13} /> Export .fit
            </button>
            <button
              type="button"
              className="btn primary sm"
              disabled={pushing || overSteps}
              onClick={handlePush}
              title={
                watchConnected
                  ? "Encode FIT and push to watch"
                  : "Queue workout to sync automatically next time you connect your watch"
              }
            >
              <Upload size={13} />{" "}
              {pushing
                ? watchConnected
                  ? "Pushing..."
                  : "Queueing..."
                : watchConnected
                ? "Push to Watch"
                : "Queue for Watch"}
            </button>
          </div>
        </div>

        {/* Starter Templates */}
        <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
          <span className="muted" style={{ fontSize: 12 }}>Templates:</span>
          {WORKOUT_TEMPLATES.map((tpl) => (
            <button
              key={tpl.id}
              type="button"
              className="tab"
              onClick={() => {
                setName(tpl.name);
                setSportKey(`${tpl.sport}:${tpl.subSport}`);
                setNodes(tpl.build());
              }}
            >
              {tpl.label}
            </button>
          ))}
        </div>

        {/* Visual Timeline */}
        <div className="wb-timeline" aria-label="Workout visual timeline">
          {expanded.map((s, i) => (
            <div
              key={`${s.id}-${i}`}
              className="wb-timeline-seg"
              style={{
                flexGrow: weightOf(s) / totalWeight,
                background: INTENSITY_COLOR[s.intensity],
                opacity: s.intensity === "active" ? 0.95 : 0.72,
              }}
              title={`${i + 1}. ${s.name} (${s.intensity})`}
            />
          ))}
        </div>

        {/* Totals */}
        <div className="row between muted tabular" style={{ fontSize: 12, flexWrap: "wrap", gap: 8 }}>
          <span>
            Est. Time: <strong>{formatDurationMs(totals.totalTimeMs)}</strong>
            {totals.totalDistM > 0 ? (
              <> · Distance: <strong>{formatDistance(totals.totalDistM, units)}</strong></>
            ) : null}
            {" "}· Expanded steps: <strong>{totals.stepInstances}</strong>
          </span>
          <span style={{ color: overSteps ? "var(--err-text)" : undefined }}>
            FIT steps: <strong>{totals.fitStepCount} / 100</strong>
          </span>
        </div>
      </div>

      {/* Add Buttons */}
      <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
        <button type="button" className="btn sm" onClick={() => addTopStep("warmup")}>
          <Plus size={12} /> Warmup
        </button>
        <button type="button" className="btn sm" onClick={() => addTopStep("active")}>
          <Plus size={12} /> Active
        </button>
        <button type="button" className="btn sm" onClick={() => addTopStep("recovery")}>
          <Plus size={12} /> Recovery
        </button>
        <button type="button" className="btn sm" onClick={() => addTopStep("cooldown")}>
          <Plus size={12} /> Cooldown
        </button>
        <button type="button" className="btn sm" onClick={addRepeatBlock}>
          <Repeat size={12} /> Repeat Block
        </button>
      </div>

      {/* Steps List */}
      <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
        {nodes.length === 0 ? (
          <div className="rb-empty muted">
            Add a step or pick a template above to build your workout.
          </div>
        ) : (
          nodes.map((node, idx) =>
            node.kind === "step" ? (
              <div key={node.step.id}>
                {renderStepRow(
                  node.step,
                  (patch) =>
                    setNodes((prev) => {
                      const next = [...prev];
                      next[idx] = { kind: "step", step: { ...node.step, ...patch } };
                      return next;
                    }),
                  <>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      disabled={idx === 0}
                      onClick={() => moveNode(idx, -1)}
                    >
                      <ArrowUp size={12} />
                    </button>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      disabled={idx === nodes.length - 1}
                      onClick={() => moveNode(idx, 1)}
                    >
                      <ArrowDown size={12} />
                    </button>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      onClick={() => setNodes((prev) => prev.filter((_, i) => i !== idx))}
                    >
                      <X size={12} />
                    </button>
                  </>
                )}
              </div>
            ) : (
              <div key={node.id} className="rb-block">
                <div className="row between" style={{ flexWrap: "wrap", gap: 6 }}>
                  <div className="row" style={{ gap: 8 }}>
                    <Repeat size={13} />
                    <strong style={{ fontSize: 13 }}>Repeat</strong>
                    <div className="rb-stepper">
                      <button
                        type="button"
                        onClick={() =>
                          setNodes((prev) => {
                            const next = [...prev];
                            next[idx] = { ...node, count: Math.max(1, node.count - 1) };
                            return next;
                          })
                        }
                      >
                        -
                      </button>
                      <span className="tabular">{node.count}x</span>
                      <button
                        type="button"
                        onClick={() =>
                          setNodes((prev) => {
                            const next = [...prev];
                            next[idx] = { ...node, count: Math.min(99, node.count + 1) };
                            return next;
                          })
                        }
                      >
                        +
                      </button>
                    </div>
                  </div>
                  <div className="row" style={{ gap: 4 }}>
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() =>
                        setNodes((prev) => {
                          const next = [...prev];
                          next[idx] = {
                            ...node,
                            steps: [...node.steps, defaultStep("active", "Interval")],
                          };
                          return next;
                        })
                      }
                    >
                      <Plus size={12} /> Step
                    </button>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      disabled={idx === 0}
                      onClick={() => moveNode(idx, -1)}
                    >
                      <ArrowUp size={12} />
                    </button>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      disabled={idx === nodes.length - 1}
                      onClick={() => moveNode(idx, 1)}
                    >
                      <ArrowDown size={12} />
                    </button>
                    <button
                      type="button"
                      className="rb-icon-btn"
                      onClick={() => setNodes((prev) => prev.filter((_, i) => i !== idx))}
                    >
                      <X size={12} />
                    </button>
                  </div>
                </div>
                <div className="rb-block-steps">
                  {node.steps.map((s, si) => (
                    <div key={s.id}>
                      {renderStepRow(
                        s,
                        (patch) =>
                          setNodes((prev) => {
                            const next = [...prev];
                            const nextSteps = [...node.steps];
                            nextSteps[si] = { ...s, ...patch };
                            next[idx] = { ...node, steps: nextSteps };
                            return next;
                          }),
                        <button
                          type="button"
                          className="rb-icon-btn"
                          onClick={() =>
                            setNodes((prev) => {
                              const next = [...prev];
                              next[idx] = {
                                ...node,
                                steps: node.steps.filter((_, k) => k !== si),
                              };
                              return next;
                            })
                          }
                        >
                          <X size={12} />
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            )
          )
        )}
      </div>
    </div>
  );
}
