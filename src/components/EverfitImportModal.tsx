import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { FileUp, Repeat, Upload, X } from "lucide-react";
import type { AppDashboardData, EverfitParsedWorkout, SavedAppRoutine } from "../types";

interface EverfitImportModalProps {
  watchConnected: boolean;
  routineApps: AppDashboardData[];
  onClose: () => void;
  onPushed: () => void;
  onSaved?: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

export function EverfitImportModal({
  watchConnected,
  routineApps,
  onClose,
  onPushed,
  onSaved,
  onToast,
}: EverfitImportModalProps) {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);
  const [rawText, setRawText] = useState("");
  const [parsed, setParsed] = useState<EverfitParsedWorkout | null>(null);
  const [scheduledDate, setScheduledDate] = useState("");
  const strengthApps = routineApps.filter(
    (ra) =>
      ra.manifest.routine_builder?.allow_repeat_blocks &&
      ra.manifest.routine_builder?.step_fields.includes("reps")
  );
  const [targetAppId, setTargetAppId] = useState(
    strengthApps[0]?.summary.app_id ?? ""
  );
  const [busy, setBusy] = useState(false);

  const handlePickPdf = async () => {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Everfit PDF", extensions: ["pdf"] }],
    });
    if (!picked || typeof picked !== "string") return;
    setBusy(true);
    try {
      const res = await invoke<EverfitParsedWorkout>("import_everfit_pdf", {
        filePath: picked,
      });
      setParsed(res);
      onToast("ok", `Parsed "${res.name}" from PDF.`);
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleParseText = async () => {
    if (!rawText.trim()) return;
    setBusy(true);
    try {
      const res = await invoke<EverfitParsedWorkout>("parse_everfit_workout_text", {
        rawText,
      });
      setParsed(res);
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handlePushFit = async () => {
    if (!parsed) return;
    setBusy(true);
    try {
      const dest = await invoke<string>("push_everfit_as_training_fit", {
        parsed,
        scheduledDate: scheduledDate || null,
      });
      onToast("ok", `Pushed Everfit workout to ${dest}`);
      onPushed();
      onClose();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleSaveToRoutineApp = async () => {
    if (!parsed || !targetAppId) return;
    setBusy(true);
    try {
      const targetApp = routineApps.find((r) => r.summary.app_id === targetAppId);
      const maxSlots = targetApp?.manifest.routine_builder?.max_routines ?? 1;
      const existing = await invoke<SavedAppRoutine[]>("list_app_routines", {
        appId: targetAppId,
      }).catch(() => [] as SavedAppRoutine[]);
      const hasFreeSlot = existing.filter((r) => r.active_on_watch).length < maxSlots;

      const routine: SavedAppRoutine = {
        id: "",
        app_id: targetAppId,
        name: parsed.name,
        nodes: parsed.nodes,
        active_on_watch: hasFreeSlot,
        sort_order: 0,
        updated_at: "",
      };
      await invoke("save_app_routine", { routine });
      onToast(
        "ok",
        hasFreeSlot
          ? `Saved "${parsed.name}" and queued for watch sync.`
          : `Saved "${parsed.name}" to App Routines library.`
      );
      onSaved?.();
      onClose();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      style={{
        position: "fixed",
        inset: 0,
        background: "rgba(0, 0, 0, 0.55)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        zIndex: 100,
        padding: 16,
      }}
    >
      <div
        className="card"
        style={{
          width: "100%",
          maxWidth: 680,
          maxHeight: "88vh",
          overflowY: "auto",
          display: "flex",
          flexDirection: "column",
          gap: 14,
        }}
      >
        <div className="row between">
          <div>
            <h3 style={{ margin: 0 }}>Import Everfit Workout</h3>
            <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
              Upload an Everfit PDF export or paste workout text. One-way import, no login required.
            </p>
          </div>
          <button type="button" className="btn sm" onClick={onClose} aria-label="Close">
            <X size={14} /> Close
          </button>
        </div>

        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <button type="button" className="btn primary sm" disabled={busy} onClick={handlePickPdf}>
            <FileUp size={13} /> Choose Everfit PDF
          </button>
          <span className="muted" style={{ fontSize: 12 }}>
            or paste workout text below
          </span>
        </div>

        {!parsed && (
          <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
            <textarea
              className="rb-input"
              rows={7}
              placeholder={"RUN|STRENGTH (540)\nEquipment: Dumbbell, Resistance Band\nSUPERSET — 3 Sets\n1. Dumbbell Seated Military Press 12 lb x 12\nEach side\nREST 30s"}
              value={rawText}
              onChange={(e) => setRawText(e.target.value)}
            />
            <div className="row" style={{ justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn sm" onClick={onClose}>
                Cancel
              </button>
              <button
                type="button"
                className="btn sm primary"
                disabled={busy || !rawText.trim()}
                onClick={handleParseText}
              >
                Parse Text
              </button>
            </div>
          </div>
        )}

        {parsed && (
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
              <input
                type="text"
                className="rb-input"
                style={{ fontWeight: 600, maxWidth: 320 }}
                value={parsed.name}
                onChange={(e) => setParsed({ ...parsed, name: e.target.value })}
              />
              <button type="button" className="btn sm" onClick={() => setParsed(null)}>
                Parse Another
              </button>
            </div>

            {parsed.equipment.length > 0 && (
              <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                <span className="muted" style={{ fontSize: 11 }}>Equipment:</span>
                {parsed.equipment.map((eq) => (
                  <span key={eq} className="pill">{eq}</span>
                ))}
              </div>
            )}

            {parsed.warnings.map((w, i) => (
              <div key={i} className="banner">{w}</div>
            ))}

            <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              {parsed.nodes.map((node, i) =>
                node.kind === "repeat_block" ? (
                  <div key={i} className="rb-block">
                    <div className="row" style={{ gap: 6 }}>
                      <Repeat size={13} />
                      <strong style={{ fontSize: 12 }}>
                        {node.label ?? "Superset"} — {node.rounds}x rounds
                      </strong>
                    </div>
                    <div className="rb-block-steps">
                      {node.steps.map((s, si) => (
                        <div key={si} className="row between" style={{ fontSize: 12 }}>
                          <span>
                            {s.name}
                            {s.bilateral ? <span className="muted"> · Each side</span> : null}
                          </span>
                          <span className="muted tabular">
                            {s.duration_s ? `${s.duration_s}s` : `${s.reps ?? 10} reps`}
                            {s.rest_s ? ` · ${s.rest_s}s rest` : ""}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                ) : (
                  <div key={i} className="rb-step-row">
                    <span style={{ fontSize: 12, fontWeight: 500 }}>
                      {node.step.name}
                      {node.step.bilateral ? <span className="muted"> · Each side</span> : null}
                    </span>
                    <span className="muted tabular" style={{ fontSize: 12 }}>
                      {node.step.duration_s ? `${node.step.duration_s}s` : `${node.step.reps ?? 10} reps`}
                      {node.step.rest_s ? ` · ${node.step.rest_s}s rest` : ""}
                    </span>
                  </div>
                )
              )}
            </div>

            <div
              className="row between"
              style={{ flexWrap: "wrap", gap: 8, paddingTop: 8, borderTop: "1px solid var(--border)" }}
            >
              <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                <input
                  type="date"
                  className="rb-input"
                  style={{ width: 150 }}
                  value={scheduledDate}
                  onChange={(e) => setScheduledDate(e.target.value)}
                  title="Optional schedule date for FIT Training workout"
                />
                <button
                  type="button"
                  className="btn primary sm"
                  disabled={!watchConnected || busy}
                  onClick={handlePushFit}
                  title={watchConnected ? "Push as Training .fit workout" : "Connect watch to push"}
                >
                  <Upload size={13} /> Push Training FIT
                </button>
              </div>
              {strengthApps.length > 0 ? (
                <div className="row" style={{ gap: 6 }}>
                  {strengthApps.length > 1 && (
                    <select
                      className="rb-input"
                      style={{ width: 140 }}
                      value={targetAppId}
                      onChange={(e) => setTargetAppId(e.target.value)}
                    >
                      {strengthApps.map((ra) => (
                        <option key={ra.summary.app_id} value={ra.summary.app_id}>
                          {ra.summary.name}
                        </option>
                      ))}
                    </select>
                  )}
                  <button
                    type="button"
                    className="btn sm"
                    disabled={busy || !targetAppId}
                    onClick={handleSaveToRoutineApp}
                  >
                    Save to {strengthApps.find((a) => a.summary.app_id === targetAppId)?.summary.name ?? "App Routines"}
                  </button>
                  <button type="button" className="btn sm" onClick={onClose}>
                    Cancel
                  </button>
                </div>
              ) : (
                <div className="row" style={{ gap: 8 }}>
                  <span className="muted" style={{ fontSize: 11.5 }}>
                    Install &amp; sync Blaze Workout to save supersets to App Routines.
                  </span>
                  <button type="button" className="btn sm" onClick={onClose}>
                    Cancel
                  </button>
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
