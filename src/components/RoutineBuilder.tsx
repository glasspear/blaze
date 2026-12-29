import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowDown,
  ArrowUp,
  CalendarPlus,
  Pencil,
  Plus,
  RefreshCw,
  Repeat,
  Save,
  Search,
  Trash2,
  Watch,
  X,
} from "lucide-react";
import type {
  RoutineBuilderSpec,
  RoutineCatalogItem,
  RoutineNode,
  RoutineStep,
  RoutineSyncReport,
  SavedAppRoutine,
} from "../types";

interface RoutineBuilderProps {
  appId: string;
  appName: string;
  spec: RoutineBuilderSpec;
  watchConnected: boolean;
  newRoutineNonce?: number;
  reloadNonce?: number;
  otherRoutineApps?: { appId: string; name: string; allowRepeatBlocks: boolean }[];
  onMovedToApp?: (targetAppId: string) => void;
  onScheduleRoutine?: (routine: SavedAppRoutine, dateIso: string) => Promise<void>;
  onPendingChanged?: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

function makeStepFromCatalog(spec: RoutineBuilderSpec, item: RoutineCatalogItem): RoutineStep {
  const fields = new Set(spec.step_fields);
  const supportsBoth = fields.has("reps") && fields.has("duration_s");
  const isIntervalZones = fields.has("hr_zone") && !fields.has("reps");
  const isHoldDefault = supportsBoth
    ? item.default_duration_s != null && item.default_reps == null
    : fields.has("duration_s");
  return {
    id: item.id,
    name: item.name,
    duration_s: isHoldDefault
      ? item.default_duration_s ?? (isIntervalZones ? 300 : spec.min_duration_s ?? 30)
      : null,
    sets: fields.has("sets") ? item.default_sets ?? 3 : null,
    reps: !isHoldDefault && fields.has("reps") ? item.default_reps ?? 10 : null,
    rest_s: fields.has("rest_s") ? item.default_rest_s ?? 60 : null,
    weight: null,
    weight_unit: "lb",
    hr_zone: fields.has("hr_zone") ? item.default_hr_zone ?? null : null,
    bilateral: isIntervalZones ? false : !!item.bilateral,
  };
}

function countSteps(nodes: RoutineNode[]): number {
  return nodes.reduce((acc, n) => acc + (n.kind === "step" ? 1 : n.steps.length), 0);
}

function countExpandedSteps(nodes: RoutineNode[]): number {
  return nodes.reduce(
    (acc, n) => acc + (n.kind === "step" ? 1 : n.steps.length * Math.max(1, n.rounds)),
    0
  );
}

function estimateDurationSec(spec: RoutineBuilderSpec, nodes: RoutineNode[]): number {
  const hasRestField = spec.step_fields.includes("rest_s");
  let total = 0;
  for (const n of nodes) {
    if (n.kind === "step") {
      if (n.step.duration_s != null) {
        total += (n.step.sets ?? 1) * n.step.duration_s + Math.max(0, (n.step.sets ?? 1) - 1) * (n.step.rest_s ?? 0);
      } else {
        total += (n.step.sets ?? 1) * (35 + (n.step.rest_s ?? 60));
      }
    } else {
      const rounds = Math.max(1, n.rounds);
      let roundSec = 0;
      for (const s of n.steps) {
        const rest = s.rest_s ?? (hasRestField ? 45 : 0);
        roundSec += (s.duration_s != null ? s.duration_s : 35) + rest;
      }
      total += rounds * roundSec + Math.max(0, rounds - 1) * (n.rest_between_rounds_s ?? 0);
    }
  }
  return total;
}

function formatMMSS(totalSec: number): string {
  const m = Math.floor(totalSec / 60);
  const s = Math.floor(totalSec % 60);
  return `${m}:${String(s).padStart(2, "0")}`;
}

function estimateSerializedBytes(spec: RoutineBuilderSpec, activeRoutines: SavedAppRoutine[]): number {
  if (spec.output_format === "flat_items_id_sec") {
    const r = activeRoutines[0];
    if (!r) return 0;
    const minSec = spec.min_duration_s ?? 5;
    const maxSec = spec.max_duration_s ?? 600;
    const clampSec = (val: number | null | undefined) =>
      Math.min(maxSec, Math.max(minSec, val ?? 30));
    const pushStep = (
      out: ({ id: number; sec: number } | { name: string; sec: number; bilateral: boolean })[],
      s: RoutineStep
    ) => {
      const sec = clampSec(s.duration_s);
      if (/^\d+$/.test(s.id)) {
        out.push({ id: Number(s.id), sec });
      } else if (spec.allow_custom_items) {
        const asciiName = s.name
          .trim()
          .replace(/[^\x20-\x7e]/g, "")
          .slice(0, 27)
          .trim();
        out.push({ name: asciiName, sec, bilateral: !!s.bilateral });
      } else {
        out.push({ id: 0, sec });
      }
    };
    const items: ({ id: number; sec: number } | { name: string; sec: number; bilateral: boolean })[] = [];
    for (const n of r.nodes) {
      if (n.kind === "step") {
        pushStep(items, n.step);
      } else {
        for (let i = 0; i < Math.max(1, n.rounds); i++) {
          for (const s of n.steps) {
            pushStep(items, s);
          }
        }
      }
    }
    return new TextEncoder().encode(JSON.stringify({ items })).length;
  }
  const payload = {
    version: 1,
    routines: activeRoutines.map((r) => ({ name: r.name, nodes: r.nodes })),
  };
  return new TextEncoder().encode(JSON.stringify(payload)).length;
}

function blankRoutine(appId: string, name: string, activeOnWatch: boolean): SavedAppRoutine {
  return {
    id: "",
    app_id: appId,
    name,
    nodes: [],
    active_on_watch: activeOnWatch,
    sort_order: 0,
    updated_at: "",
  };
}

export function RoutineBuilder({
  appId,
  appName,
  spec,
  watchConnected,
  newRoutineNonce,
  reloadNonce,
  otherRoutineApps = [],
  onMovedToApp,
  onScheduleRoutine,
  onPendingChanged,
  onToast,
}: RoutineBuilderProps) {
  const [routines, setRoutines] = useState<SavedAppRoutine[]>([]);
  const [learnedExercises, setLearnedExercises] = useState<RoutineCatalogItem[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [scheduleDate, setScheduleDate] = useState(() => {
    const d = new Date();
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  });
  const [draft, setDraft] = useState<SavedAppRoutine | null>(null);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("All");
  const [customName, setCustomName] = useState("");
  const [targetBlockIdx, setTargetBlockIdx] = useState<number | null>(null);
  const [editingExerciseId, setEditingExerciseId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState<{
    name: string;
    bilateral: boolean;
    mode: "reps" | "hold";
    reps: number;
    duration_s: number;
    rest_s: number;
    hr_zone: number | null;
  } | null>(null);

  const loadRoutines = async (preferId?: string | null) => {
    try {
      const [list, learned] = await Promise.all([
        invoke<SavedAppRoutine[]>("list_app_routines", { appId }),
        invoke<RoutineCatalogItem[]>("list_app_exercises", { appId }).catch(
          () => [] as RoutineCatalogItem[]
        ),
      ]);
      setRoutines(list);
      setLearnedExercises(learned);
      const pick =
        (preferId ? list.find((r) => r.id === preferId) : null) ??
        list.find((r) => r.active_on_watch) ??
        list[0] ??
        null;
      setSelectedId(pick?.id ?? null);
      setDraft(pick ? structuredClone(pick) : blankRoutine(appId, "Custom Routine", true));
      setDirty(false);
      setTargetBlockIdx(null);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  useEffect(() => {
    void loadRoutines();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [appId, reloadNonce]);

  useEffect(() => {
    if (!newRoutineNonce) return;
    setSelectedId(null);
    setDraft(
      blankRoutine(
        appId,
        `${appName} Routine`,
        routines.filter((r) => r.active_on_watch).length < spec.max_routines
      )
    );
    setDirty(true);
    setTargetBlockIdx(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [newRoutineNonce]);

  const hasRepeatBlocks = useMemo(
    () => !!draft?.nodes.some((n) => n.kind === "repeat_block"),
    [draft]
  );
  const moveTargetApp = useMemo(
    () => otherRoutineApps.find((a) => a.appId !== appId && a.allowRepeatBlocks) ?? null,
    [otherRoutineApps, appId]
  );

  const handleMoveToApp = async (targetApp: { appId: string; name: string }) => {
    if (!draft) return;
    setSaving(true);
    try {
      await invoke<SavedAppRoutine>("save_app_routine", {
        routine: {
          ...draft,
          id: "",
          app_id: targetApp.appId,
          active_on_watch: false,
        },
      });
      if (draft.id) {
        await invoke("delete_app_routine", { id: draft.id });
      }
      onToast("ok", `Moved "${draft.name}" to ${targetApp.name}.`);
      onMovedToApp?.(targetApp.appId);
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setSaving(false);
    }
  };

  const mergedCatalog = useMemo(() => {
    const learnedById = new Map<string, RoutineCatalogItem>();
    for (const item of learnedExercises) {
      learnedById.set(item.id.toLowerCase(), item);
    }
    const seenIds = new Set<string>();
    const out: (RoutineCatalogItem & { isBuiltin: boolean })[] = [];
    for (const item of spec.catalog) {
      const idKey = item.id.toLowerCase();
      seenIds.add(idKey);
      const ov = learnedById.get(idKey);
      if (ov?.hidden) continue;
      if (ov) {
        out.push({
          ...item,
          name: ov.name || item.name,
          default_duration_s: ov.default_duration_s ?? item.default_duration_s,
          default_sets: ov.default_sets ?? item.default_sets,
          default_reps: ov.default_reps ?? item.default_reps,
          default_rest_s: ov.default_rest_s ?? item.default_rest_s,
          default_hr_zone: ov.default_hr_zone ?? item.default_hr_zone,
          bilateral: ov.bilateral,
          isBuiltin: true,
        });
      } else {
        out.push({ ...item, isBuiltin: true });
      }
    }
    if (spec.allow_custom_items) {
      for (const item of learnedExercises) {
        const idKey = item.id.toLowerCase();
        if (seenIds.has(idKey) || item.hidden) continue;
        seenIds.add(idKey);
        out.push({ ...item, isBuiltin: false });
      }
    }
    out.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
    return out;
  }, [spec.catalog, spec.allow_custom_items, learnedExercises]);

  const startEditCatalogItem = (item: RoutineCatalogItem) => {
    const supportsBoth = fields.has("reps") && fields.has("duration_s");
    const isHold = supportsBoth
      ? item.default_duration_s != null && item.default_reps == null
      : fields.has("duration_s");
    setEditingExerciseId(item.id);
    setEditDraft({
      name: item.name,
      bilateral: !!item.bilateral,
      mode: isHold ? "hold" : "reps",
      reps: item.default_reps ?? 10,
      duration_s: item.default_duration_s ?? (isIntervalZones ? 300 : 30),
      rest_s: item.default_rest_s ?? 45,
      hr_zone: item.default_hr_zone ?? null,
    });
  };

  const handleSaveCatalogEdit = async (item: RoutineCatalogItem) => {
    if (!editDraft || !editDraft.name.trim()) {
      onToast("err", "Exercise name cannot be empty.");
      return;
    }
    try {
      await invoke("save_app_exercise", {
        appId,
        item: {
          id: item.id,
          name: editDraft.name.trim(),
          category: item.category ?? null,
          default_duration_s: editDraft.mode === "hold" ? editDraft.duration_s : null,
          default_sets: item.default_sets ?? null,
          default_reps: editDraft.mode === "reps" ? editDraft.reps : null,
          default_rest_s: fields.has("rest_s") ? editDraft.rest_s : null,
          default_hr_zone: fields.has("hr_zone") ? editDraft.hr_zone : null,
          bilateral: isIntervalZones ? false : editDraft.bilateral,
          hidden: false,
        },
      });
      const learned = await invoke<RoutineCatalogItem[]>("list_app_exercises", { appId });
      setLearnedExercises(learned);
      setEditingExerciseId(null);
      setEditDraft(null);
      onToast("ok", `Updated "${editDraft.name.trim()}".`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleRemoveCatalogItem = async (
    item: RoutineCatalogItem & { isBuiltin: boolean }
  ) => {
    try {
      await invoke("remove_app_exercise", {
        appId,
        exerciseId: item.id,
        name: item.name,
        isBuiltin: item.isBuiltin,
      });
      const learned = await invoke<RoutineCatalogItem[]>("list_app_exercises", { appId });
      setLearnedExercises(learned);
      if (editingExerciseId === item.id) {
        setEditingExerciseId(null);
        setEditDraft(null);
      }
      onToast("ok", `Removed "${item.name}" from catalog.`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const categories = useMemo(() => {
    const rest = new Set<string>();
    for (const item of mergedCatalog) {
      if (item.category) rest.add(item.category);
    }
    const sorted = Array.from(rest).sort((a, b) =>
      a.localeCompare(b, undefined, { sensitivity: "base" })
    );
    return ["All", ...sorted];
  }, [mergedCatalog]);

  const sortedRoutines = useMemo(
    () =>
      [...routines].sort((a, b) =>
        a.name.localeCompare(b.name, undefined, { sensitivity: "base" })
      ),
    [routines]
  );

  const filteredCatalog = useMemo(() => {
    const q = search.trim().toLowerCase();
    return mergedCatalog.filter((it) => {
      const catOk = category === "All" || it.category === category;
      const qOk =
        !q || it.name.toLowerCase().includes(q) || (it.category ?? "").toLowerCase().includes(q);
      return catOk && qOk;
    });
  }, [mergedCatalog, category, search]);

  const activeCount = useMemo(
    () => routines.filter((r) => r.active_on_watch).length,
    [routines]
  );

  const stepCount = draft
    ? spec.output_format === "flat_items_id_sec"
      ? countExpandedSteps(draft.nodes)
      : countSteps(draft.nodes)
    : 0;
  const estDuration = draft ? estimateDurationSec(spec, draft.nodes) : 0;

  const projectedActive = useMemo(() => {
    if (!draft) return routines.filter((r) => r.active_on_watch);
    const others = routines.filter((r) => r.id !== draft.id && r.active_on_watch);
    if (draft.active_on_watch) {
      return spec.max_routines <= 1 ? [draft] : [draft, ...others].slice(0, spec.max_routines);
    }
    return others;
  }, [draft, routines, spec.max_routines]);

  const estBytes = estimateSerializedBytes(spec, projectedActive);
  const atLimit = stepCount >= spec.max_items_per_routine;
  const overBytes = estBytes > spec.max_bytes;
  const fields = new Set(spec.step_fields);
  const isIntervalZones = fields.has("hr_zone") && !fields.has("reps");

  const updateDraft = (fn: (prev: SavedAppRoutine) => SavedAppRoutine) => {
    setDraft((prev) => (prev ? fn(prev) : prev));
    setDirty(true);
  };

  const handleAddStep = (step: RoutineStep) => {
    if (!draft) return;
    if (stepCount >= spec.max_items_per_routine) {
      onToast("err", `Limit reached: max ${spec.max_items_per_routine} items.`);
      return;
    }
    updateDraft((prev) => {
      const nodes = [...prev.nodes];
      if (
        targetBlockIdx !== null &&
        nodes[targetBlockIdx] &&
        nodes[targetBlockIdx].kind === "repeat_block"
      ) {
        const blk = nodes[targetBlockIdx];
        nodes[targetBlockIdx] = { ...blk, steps: [...blk.steps, step] };
      } else {
        nodes.push({ kind: "step", step });
      }
      return { ...prev, nodes };
    });
  };

  const handleAddRepeatBlock = () => {
    updateDraft((prev) => {
      const nextNodes: RoutineNode[] = [
        ...prev.nodes,
        isIntervalZones
          ? {
              kind: "repeat_block",
              label: "Interval Block",
              rounds: 4,
              rest_between_rounds_s: 0,
              steps: [],
            }
          : {
              kind: "repeat_block",
              label: "Circuit / Superset",
              rounds: 3,
              rest_between_rounds_s: 60,
              steps: [],
            },
      ];
      setTargetBlockIdx(nextNodes.length - 1);
      return { ...prev, nodes: nextNodes };
    });
  };

  const handleSave = async (): Promise<SavedAppRoutine | null> => {
    if (!draft) return null;
    if (!draft.name.trim()) {
      onToast("err", "Routine name cannot be empty.");
      return null;
    }
    if (overBytes) {
      onToast("err", `Routine output exceeds ${spec.max_bytes} byte watch limit.`);
      return null;
    }
    setSaving(true);
    try {
      const saved = await invoke<SavedAppRoutine>("save_app_routine", { routine: draft });
      await loadRoutines(saved.id);
      onPendingChanged?.();
      onToast("ok", `Saved "${saved.name}".`);
      return saved;
    } catch (e) {
      onToast("err", String(e));
      return null;
    } finally {
      setSaving(false);
    }
  };

  const handleSync = async () => {
    if (dirty) {
      const saved = await handleSave();
      if (!saved) return;
    }
    setSyncing(true);
    try {
      const rep = await invoke<RoutineSyncReport>("sync_app_routines", { appId });
      onPendingChanged?.();
      if (rep.removed) {
        onToast("ok", `Cleared active routine from ${appName}.`);
      } else {
        onToast(
          "ok",
          `Synced ${rep.routines_synced} routine(s) (${rep.bytes_written} B) to ${appName}.`
        );
      }
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setSyncing(false);
    }
  };

  const handleToggleActive = async (r: SavedAppRoutine) => {
    try {
      await invoke<SavedAppRoutine[]>("set_app_routine_active", {
        appId,
        routineId: r.id,
        active: !r.active_on_watch,
      });
      await loadRoutines(selectedId ?? r.id);
      onPendingChanged?.();
      onToast(
        "ok",
        !r.active_on_watch
          ? `"${r.name}" queued for watch.`
          : `"${r.name}" removed from watch slot.`
      );
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleDelete = async (r: SavedAppRoutine) => {
    try {
      await invoke("delete_app_routine", { appId, routineId: r.id });
      await loadRoutines(selectedId === r.id ? null : selectedId);
      onPendingChanged?.();
      onToast("ok", `Deleted "${r.name}".`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const moveNode = (idx: number, dir: -1 | 1) => {
    updateDraft((prev) => {
      const j = idx + dir;
      if (j < 0 || j >= prev.nodes.length) return prev;
      const next = [...prev.nodes];
      [next[idx], next[j]] = [next[j], next[idx]];
      return { ...prev, nodes: next };
    });
  };

  const moveBlockStep = (blockIdx: number, stepIdx: number, dir: -1 | 1) => {
    updateDraft((prev) => {
      const blk = prev.nodes[blockIdx];
      if (!blk || blk.kind !== "repeat_block") return prev;
      const j = stepIdx + dir;
      if (j < 0 || j >= blk.steps.length) return prev;
      const nextSteps = [...blk.steps];
      [nextSteps[stepIdx], nextSteps[j]] = [nextSteps[j], nextSteps[stepIdx]];
      const nextNodes = [...prev.nodes];
      nextNodes[blockIdx] = { ...blk, steps: nextSteps };
      return { ...prev, nodes: nextNodes };
    });
  };

  const updateStepFields = (
    step: RoutineStep,
    patch: Partial<RoutineStep>
  ): RoutineStep => {
    const next = { ...step, ...patch };
    if (next.duration_s != null) {
      const lo = spec.min_duration_s ?? 5;
      const hi = spec.max_duration_s ?? 3600;
      next.duration_s = Math.min(hi, Math.max(lo, next.duration_s));
    }
    return next;
  };

  const renderStepControls = (
    step: RoutineStep,
    onPatch: (patch: Partial<RoutineStep>) => void,
    inRepeatBlock = false
  ) => {
    const supportsBoth = fields.has("reps") && fields.has("duration_s");
    const isHold = supportsBoth
      ? step.duration_s != null && step.reps == null
      : fields.has("duration_s");
    const showSets = fields.has("sets") && (!inRepeatBlock || (step.sets ?? 1) > 1);
    const weightUnit = step.weight_unit === "kg" ? "kg" : "lb";

    return (
      <div className="rb-step-controls">
        {supportsBoth && (
          <div className="rb-mode-toggle" role="group" aria-label="Exercise mode">
            <button
              type="button"
              className={!isHold ? "active" : ""}
              onClick={() =>
                onPatch({
                  reps: step.reps ?? 10,
                  duration_s: null,
                })
              }
            >
              Reps
            </button>
            <button
              type="button"
              className={isHold ? "active" : ""}
              onClick={() =>
                onPatch({
                  duration_s: step.duration_s ?? spec.min_duration_s ?? 30,
                  reps: null,
                  weight: null,
                })
              }
            >
              Hold
            </button>
          </div>
        )}
        {isHold && (
          <div className="rb-stepper">
            <span className="muted">{isIntervalZones ? "Duration" : "Hold"}</span>
            <button
              type="button"
              onClick={() => {
                const cur = step.duration_s ?? (isIntervalZones ? 300 : 30);
                const delta = isIntervalZones ? (cur <= 60 ? 10 : 30) : 5;
                onPatch({ duration_s: cur - delta });
              }}
            >
              -
            </button>
            <span className="tabular">
              {isIntervalZones ? formatMMSS(step.duration_s ?? 300) : `${step.duration_s ?? 30}s`}
            </span>
            <button
              type="button"
              onClick={() => {
                const cur = step.duration_s ?? (isIntervalZones ? 300 : 30);
                const delta = isIntervalZones ? (cur < 60 ? 10 : 30) : 5;
                onPatch({ duration_s: cur + delta });
              }}
            >
              +
            </button>
          </div>
        )}
        {fields.has("hr_zone") && (
          <div className="rb-mode-toggle" role="group" aria-label="Target HR Zone">
            {([null, 1, 2, 3, 4, 5] as const).map((z) => {
              const active = (step.hr_zone ?? null) === z;
              return (
                <button
                  key={z === null ? "off" : `z${z}`}
                  type="button"
                  className={active ? "active" : ""}
                  onClick={() => onPatch({ hr_zone: z })}
                >
                  {z === null ? "Off" : `Z${z}`}
                </button>
              );
            })}
          </div>
        )}
        {!isHold && fields.has("reps") && (
          <div className="rb-stepper">
            <span className="muted">Reps</span>
            <button type="button" onClick={() => onPatch({ reps: Math.max(1, (step.reps ?? 10) - 1) })}>
              -
            </button>
            <span className="tabular">{step.reps ?? 10}</span>
            <button type="button" onClick={() => onPatch({ reps: Math.min(100, (step.reps ?? 10) + 1) })}>
              +
            </button>
          </div>
        )}
        {!isHold && fields.has("reps") && (
          <div className="rb-stepper">
            <span className="muted">Wt</span>
            <button
              type="button"
              onClick={() => {
                const next = Math.max(0, (step.weight ?? 0) - 5);
                onPatch({ weight: next === 0 ? null : next, weight_unit: weightUnit });
              }}
            >
              -
            </button>
            <input
              type="number"
              className="rb-weight-input tabular"
              min={0}
              max={999}
              placeholder="BW"
              value={step.weight ?? ""}
              onChange={(e) => {
                const raw = e.target.value.trim();
                if (!raw) {
                  onPatch({ weight: null, weight_unit: weightUnit });
                  return;
                }
                const n = Number.parseInt(raw, 10);
                if (Number.isFinite(n) && n >= 0 && n <= 999) {
                  onPatch({ weight: n === 0 ? null : n, weight_unit: weightUnit });
                }
              }}
              aria-label="Weight"
            />
            <button
              type="button"
              className="rb-unit-btn"
              title="Toggle lb / kg"
              onClick={() => onPatch({ weight_unit: weightUnit === "kg" ? "lb" : "kg" })}
            >
              {weightUnit}
            </button>
            <button
              type="button"
              onClick={() =>
                onPatch({
                  weight: Math.min(999, (step.weight ?? 0) + 5),
                  weight_unit: weightUnit,
                })
              }
            >
              +
            </button>
          </div>
        )}
        {showSets && (
          <div className="rb-stepper">
            <span className="muted">Sets</span>
            <button type="button" onClick={() => onPatch({ sets: Math.max(1, (step.sets ?? 3) - 1) })}>
              -
            </button>
            <span className="tabular">{step.sets ?? 3}</span>
            <button type="button" onClick={() => onPatch({ sets: Math.min(12, (step.sets ?? 3) + 1) })}>
              +
            </button>
          </div>
        )}
        {fields.has("rest_s") && (
          <div className="rb-stepper">
            <span className="muted">Rest</span>
            <button type="button" onClick={() => onPatch({ rest_s: Math.max(0, (step.rest_s ?? 60) - 15) })}>
              -
            </button>
            <span className="tabular">{step.rest_s ?? 60}s</span>
            <button type="button" onClick={() => onPatch({ rest_s: Math.min(300, (step.rest_s ?? 60) + 15) })}>
              +
            </button>
          </div>
        )}
        {!isIntervalZones && (
          <button
            type="button"
            className={`rb-toggle-pill ${step.bilateral ? "active" : ""}`}
            title="Toggle Left / Right (each side)"
            onClick={() => onPatch({ bilateral: !step.bilateral })}
          >
            L/R
          </button>
        )}
      </div>
    );
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
      {/* Library / Slot Rotation Bar */}
      <div className="card rb-library-bar">
        <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <strong style={{ fontSize: 13 }}>{appName} Library</strong>
            <span className="pill accent">
              {isIntervalZones
                ? "Intervals & HR Zones"
                : spec.allow_repeat_blocks
                ? "Supersets & Reps"
                : "Timed Mobility"}
            </span>
            <span className="pill tabular">
              <Watch size={11} /> {activeCount} / {spec.max_routines} on watch
            </span>
          </div>
          <div className="row" style={{ gap: 6 }}>
            <button
              type="button"
              className="btn sm"
              onClick={() => {
                setSelectedId(null);
                setDraft(
                  blankRoutine(
                    appId,
                    `Routine ${routines.length + 1}`,
                    activeCount < spec.max_routines
                  )
                );
                setDirty(true);
                setTargetBlockIdx(null);
              }}
            >
              <Plus size={13} /> New Routine
            </button>
            {onScheduleRoutine && draft && (
              <div className="row" style={{ gap: 4 }}>
                {scheduleOpen ? (
                  <>
                    <input
                      type="date"
                      className="rb-input"
                      style={{ width: 138, padding: "4px 6px", fontSize: 12 }}
                      value={scheduleDate}
                      onChange={(e) => setScheduleDate(e.target.value)}
                    />
                    <button
                      type="button"
                      className="btn sm primary"
                      disabled={saving}
                      onClick={async () => {
                        let target = draft;
                        if (dirty || !target.id) {
                          const saved = await handleSave();
                          if (!saved) return;
                          target = saved;
                        }
                        await onScheduleRoutine(target, scheduleDate);
                        setScheduleOpen(false);
                      }}
                    >
                      Add
                    </button>
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() => setScheduleOpen(false)}
                    >
                      Cancel
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => setScheduleOpen(true)}
                  >
                    <CalendarPlus size={13} /> Schedule
                  </button>
                )}
              </div>
            )}
            <button
              type="button"
              className="btn primary sm"
              disabled={!watchConnected || syncing || saving || overBytes}
              onClick={handleSync}
              title={watchConnected ? `Write to ${spec.output_path}` : "Connect watch to sync"}
            >
              <RefreshCw size={13} className={syncing ? "spin" : ""} />
              Sync to Watch
            </button>
          </div>
        </div>

        {sortedRoutines.length > 0 && (
          <div className="rb-routine-chips">
            {sortedRoutines.map((r) => (
              <div
                key={r.id}
                className={`rb-routine-chip ${selectedId === r.id ? "selected" : ""} ${
                  r.active_on_watch ? "active-watch" : ""
                }`}
              >
                <button
                  type="button"
                  className="rb-chip-select"
                  onClick={() => {
                    setSelectedId(r.id);
                    setDraft(structuredClone(r));
                    setDirty(false);
                    setTargetBlockIdx(null);
                  }}
                >
                  <span>{r.name}</span>
                  <span className="muted tabular">{countSteps(r.nodes)}</span>
                </button>
                <button
                  type="button"
                  className={`rb-chip-action ${r.active_on_watch ? "on" : ""}`}
                  title={r.active_on_watch ? "On watch (click to remove)" : "Send to watch slot"}
                  onClick={() => handleToggleActive(r)}
                >
                  <Watch size={12} />
                </button>
                <button
                  type="button"
                  className="rb-chip-action"
                  title="Delete routine"
                  onClick={() => handleDelete(r)}
                >
                  <Trash2 size={12} />
                </button>
              </div>
            ))}
          </div>
        )}
      </div>

      {draft && hasRepeatBlocks && !spec.allow_repeat_blocks && (
        <div
          className="card row between"
          style={{
            gap: 12,
            flexWrap: "wrap",
            borderColor: "rgba(245, 158, 11, 0.45)",
            background: "rgba(245, 158, 11, 0.08)",
            padding: "10px 14px",
          }}
        >
          <div style={{ fontSize: 12.5 }}>
            <strong>Contains supersets</strong> — built for strength apps, not timed mobility.
          </div>
          {moveTargetApp && (
            <button
              type="button"
              className="btn sm primary"
              disabled={saving}
              onClick={() => handleMoveToApp(moveTargetApp)}
            >
              Move to {moveTargetApp.name}
            </button>
          )}
        </div>
      )}

      {/* Main Two-Pane Builder */}
      <div className="rb-grid">
        {/* Catalog */}
        <section className="card rb-pane">
          <div className="row between">
            <strong style={{ fontSize: 13 }}>Catalog</strong>
            <span className="muted tabular" style={{ fontSize: 12 }}>
              {mergedCatalog.length} items
            </span>
          </div>

          <div className="search-box">
            <Search size={14} className="muted" />
            <input
              placeholder="Search items..."
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>

          {categories.length > 1 && (
            <div className="rb-cat-pills">
              {categories.map((cat) => (
                <button
                  key={cat}
                  type="button"
                  className={`tab ${category === cat ? "active" : ""}`}
                  onClick={() => setCategory(cat)}
                >
                  {cat}
                </button>
              ))}
            </div>
          )}

          {spec.allow_custom_items && (
            <div className="row" style={{ gap: 6 }}>
              <input
                type="text"
                className="rb-input"
                placeholder={isIntervalZones ? "Add custom interval..." : "Add custom exercise..."}
                value={customName}
                onChange={(e) => setCustomName(e.target.value)}
              />
              <button
                type="button"
                className="btn sm"
                onClick={() => {
                  const nm = customName.trim();
                  if (!nm) return;
                  const rawId = nm.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_|_$/g, "") || "custom";
                  const id = /^\d+$/.test(rawId) ? `custom_${rawId}` : rawId;
                  handleAddStep(
                    makeStepFromCatalog(spec, {
                      id,
                      name: nm,
                      default_duration_s: isIntervalZones ? 180 : 30,
                      default_sets: 3,
                      default_reps: 10,
                      default_rest_s: 60,
                      default_hr_zone: null,
                    })
                  );
                  setCustomName("");
                }}
              >
                <Plus size={12} /> Add
              </button>
            </div>
          )}

          <div className="rb-catalog-list">
            {filteredCatalog.map((item) => {
              const isEditing = editingExerciseId === item.id && editDraft !== null;
              return (
                <div key={item.id} className="rb-catalog-row" style={{ flexDirection: "column", alignItems: "stretch", gap: 6 }}>
                  <div className="row between" style={{ gap: 6, width: "100%" }}>
                    <div style={{ minWidth: 0 }}>
                      <div className="rb-truncate" style={{ fontSize: 13, fontWeight: 500 }}>
                        {item.name}
                      </div>
                      <div className="muted" style={{ fontSize: 11 }}>
                        {item.category ?? "General"}
                        {item.default_duration_s
                          ? ` · ${isIntervalZones ? formatMMSS(item.default_duration_s) : `${item.default_duration_s}s`}`
                          : ""}
                        {item.default_reps ? ` · ${item.default_reps} reps` : ""}
                        {fields.has("hr_zone") && item.default_hr_zone ? ` · Z${item.default_hr_zone}` : ""}
                        {!isIntervalZones && item.bilateral ? " · L/R" : ""}
                      </div>
                    </div>
                    <div className="rb-step-actions">
                      <button
                        type="button"
                        className="rb-icon-btn"
                        title="Edit exercise"
                        aria-label={`Edit ${item.name}`}
                        onClick={() =>
                          isEditing
                            ? (setEditingExerciseId(null), setEditDraft(null))
                            : startEditCatalogItem(item)
                        }
                      >
                        <Pencil size={11} />
                      </button>
                      <button
                        type="button"
                        className="rb-icon-btn"
                        title="Remove from catalog"
                        aria-label={`Remove ${item.name}`}
                        onClick={() => handleRemoveCatalogItem(item)}
                      >
                        <Trash2 size={11} />
                      </button>
                      <button
                        type="button"
                        className="btn sm"
                        disabled={atLimit}
                        onClick={() => handleAddStep(makeStepFromCatalog(spec, item))}
                      >
                        {atLimit ? "Full" : "Add"}
                      </button>
                    </div>
                  </div>
                  {isEditing && editDraft && (
                    <div className="rb-catalog-edit">
                      <input
                        type="text"
                        className="rb-input"
                        style={{ padding: "4px 6px", fontSize: 12 }}
                        value={editDraft.name}
                        onChange={(e) => setEditDraft({ ...editDraft, name: e.target.value })}
                        aria-label="Exercise name"
                      />
                      <div className="row" style={{ gap: 6, flexWrap: "wrap", fontSize: 11.5 }}>
                        {!isIntervalZones && (
                          <label className="dash-check-label" style={{ gap: 4 }}>
                            <input
                              type="checkbox"
                              checked={editDraft.bilateral}
                              onChange={(e) =>
                                setEditDraft({ ...editDraft, bilateral: e.target.checked })
                              }
                            />
                            <span>L/R (each side)</span>
                          </label>
                        )}
                        {fields.has("reps") && fields.has("duration_s") && (
                          <div className="rb-mode-toggle">
                            <button
                              type="button"
                              className={editDraft.mode === "reps" ? "active" : ""}
                              onClick={() => setEditDraft({ ...editDraft, mode: "reps" })}
                            >
                              Reps
                            </button>
                            <button
                              type="button"
                              className={editDraft.mode === "hold" ? "active" : ""}
                              onClick={() => setEditDraft({ ...editDraft, mode: "hold" })}
                            >
                              Hold
                            </button>
                          </div>
                        )}
                        {editDraft.mode === "hold" ? (
                          <label className="row" style={{ gap: 4 }}>
                            <span className="muted">Sec</span>
                            <input
                              type="number"
                              min={spec.min_duration_s ?? 5}
                              max={spec.max_duration_s ?? 600}
                              className="rb-input"
                              style={{ width: 58, padding: "2px 4px", fontSize: 12 }}
                              value={editDraft.duration_s}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  duration_s: Math.min(
                                    spec.max_duration_s ?? 600,
                                    Math.max(spec.min_duration_s ?? 5, Number(e.target.value) || 30)
                                  ),
                                })
                              }
                            />
                          </label>
                        ) : (
                          <label className="row" style={{ gap: 4 }}>
                            <span className="muted">Reps</span>
                            <input
                              type="number"
                              min={1}
                              max={100}
                              className="rb-input"
                              style={{ width: 48, padding: "2px 4px", fontSize: 12 }}
                              value={editDraft.reps}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  reps: Math.max(1, Number(e.target.value) || 10),
                                })
                              }
                            />
                          </label>
                        )}
                        {fields.has("hr_zone") && (
                          <div className="rb-mode-toggle" role="group" aria-label="Default HR Zone">
                            {([null, 1, 2, 3, 4, 5] as const).map((z) => (
                              <button
                                key={z === null ? "off" : `z${z}`}
                                type="button"
                                className={(editDraft.hr_zone ?? null) === z ? "active" : ""}
                                onClick={() => setEditDraft({ ...editDraft, hr_zone: z })}
                              >
                                {z === null ? "Off" : `Z${z}`}
                              </button>
                            ))}
                          </div>
                        )}
                        {fields.has("rest_s") && (
                          <label className="row" style={{ gap: 4 }}>
                            <span className="muted">Rest</span>
                            <input
                              type="number"
                              min={0}
                              max={300}
                              className="rb-input"
                              style={{ width: 48, padding: "2px 4px", fontSize: 12 }}
                              value={editDraft.rest_s}
                              onChange={(e) =>
                                setEditDraft({
                                  ...editDraft,
                                  rest_s: Math.max(0, Number(e.target.value) || 0),
                                })
                              }
                            />
                          </label>
                        )}
                      </div>
                      <div className="row" style={{ gap: 6, justifyContent: "flex-end" }}>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => {
                            setEditingExerciseId(null);
                            setEditDraft(null);
                          }}
                        >
                          Cancel
                        </button>
                        <button
                          type="button"
                          className="btn sm primary"
                          onClick={() => handleSaveCatalogEdit(item)}
                        >
                          Save
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </section>

        {/* Routine Editor */}
        <section className="card rb-pane">
          {draft && (
            <>
              <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
                <input
                  type="text"
                  className="rb-input"
                  style={{ fontWeight: 600, maxWidth: 260 }}
                  value={draft.name}
                  onChange={(e) => updateDraft((p) => ({ ...p, name: e.target.value }))}
                  aria-label="Routine name"
                />
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  {spec.allow_repeat_blocks && (
                    <button type="button" className="btn sm" onClick={handleAddRepeatBlock}>
                      <Repeat size={12} /> {isIntervalZones ? "Add Repeat Block" : "Add Circuit"}
                    </button>
                  )}
                  <label className="dash-check-label" style={{ fontSize: 12 }}>
                    <input
                      type="checkbox"
                      checked={draft.active_on_watch}
                      onChange={(e) =>
                        updateDraft((p) => ({ ...p, active_on_watch: e.target.checked }))
                      }
                    />
                    <span>On Watch</span>
                  </label>
                  <button
                    type="button"
                    className="btn primary sm"
                    disabled={saving || overBytes}
                    onClick={handleSave}
                  >
                    <Save size={13} /> {dirty ? "Save*" : "Save"}
                  </button>
                </div>
              </div>

              {/* Meters */}
              <div className="rb-meters">
                <div>
                  <div className="row between muted" style={{ fontSize: 11 }}>
                    <span>Steps</span>
                    <span className="tabular">
                      {stepCount} / {spec.max_items_per_routine}
                    </span>
                  </div>
                  <div className="rb-bar">
                    <div
                      style={{
                        width: `${Math.min(100, (stepCount / spec.max_items_per_routine) * 100)}%`,
                        background: atLimit ? "var(--warn)" : "var(--accent)",
                      }}
                    />
                  </div>
                </div>
                <div>
                  <div className="row between muted" style={{ fontSize: 11 }}>
                    <span>Est. Duration</span>
                    <span className="tabular">{formatMMSS(estDuration)}</span>
                  </div>
                  <div className="muted" style={{ fontSize: 11 }}>
                    {spec.output_path}
                  </div>
                </div>
                <div>
                  <div className="row between muted" style={{ fontSize: 11 }}>
                    <span>Watch Payload</span>
                    <span className="tabular">
                      {estBytes} / {spec.max_bytes} B
                    </span>
                  </div>
                  <div className="rb-bar">
                    <div
                      style={{
                        width: `${Math.min(100, (estBytes / spec.max_bytes) * 100)}%`,
                        background: overBytes ? "var(--err)" : "var(--ok)",
                      }}
                    />
                  </div>
                </div>
              </div>

              {/* Steps & Repeat Blocks */}
              <div className="rb-steps">
                {draft.nodes.length === 0 ? (
                  <div className="rb-empty muted">
                    Add items from the catalog on the left to build this routine.
                  </div>
                ) : (
                  draft.nodes.map((node, idx) =>
                    node.kind === "step" ? (
                      <div key={idx} className="rb-step-row">
                        <div className="rb-step-header">
                          <div className="row" style={{ gap: 8, minWidth: 0 }}>
                            <span className="rb-step-num tabular">{idx + 1}</span>
                            <div style={{ minWidth: 0 }}>
                              <div className="rb-truncate" style={{ fontSize: 13, fontWeight: 500 }}>
                                {node.step.name}
                              </div>
                              {node.step.bilateral && (
                                <span className="muted" style={{ fontSize: 11 }}>
                                  Left / Right
                                </span>
                              )}
                            </div>
                          </div>
                          <div className="rb-step-actions">
                            <button
                              type="button"
                              className="rb-icon-btn"
                              disabled={idx === 0}
                              onClick={() => moveNode(idx, -1)}
                              title="Move up"
                              aria-label="Move up"
                            >
                              <ArrowUp size={12} />
                            </button>
                            <button
                              type="button"
                              className="rb-icon-btn"
                              disabled={idx === draft.nodes.length - 1}
                              onClick={() => moveNode(idx, 1)}
                              title="Move down"
                              aria-label="Move down"
                            >
                              <ArrowDown size={12} />
                            </button>
                            <button
                              type="button"
                              className="rb-icon-btn"
                              onClick={() =>
                                updateDraft((p) => ({
                                  ...p,
                                  nodes: p.nodes.filter((_, i) => i !== idx),
                                }))
                              }
                              title="Remove exercise"
                              aria-label="Remove exercise"
                            >
                              <X size={12} />
                            </button>
                          </div>
                        </div>
                        {renderStepControls(
                          node.step,
                          (patch) =>
                            updateDraft((p) => {
                              const next = [...p.nodes];
                              next[idx] = {
                                kind: "step",
                                step: updateStepFields(node.step, patch),
                              };
                              return { ...p, nodes: next };
                            }),
                          false
                        )}
                      </div>
                    ) : (
                      <div
                        key={idx}
                        className={`rb-block ${targetBlockIdx === idx ? "targeting" : ""}`}
                      >
                        <div className="row between" style={{ flexWrap: "wrap", gap: 6 }}>
                          <div className="row" style={{ gap: 6 }}>
                            <Repeat size={13} />
                            <input
                              type="text"
                              className="rb-input"
                              style={{ width: 150, padding: "2px 6px", fontSize: 12 }}
                              value={node.label ?? "Circuit"}
                              onChange={(e) =>
                                updateDraft((p) => {
                                  const next = [...p.nodes];
                                  next[idx] = { ...node, label: e.target.value };
                                  return { ...p, nodes: next };
                                })
                              }
                            />
                            <div className="rb-stepper">
                              <span className="muted">Rounds</span>
                              <button
                                type="button"
                                onClick={() =>
                                  updateDraft((p) => {
                                    const next = [...p.nodes];
                                    next[idx] = { ...node, rounds: Math.max(1, node.rounds - 1) };
                                    return { ...p, nodes: next };
                                  })
                                }
                              >
                                -
                              </button>
                              <span className="tabular">{node.rounds}x</span>
                              <button
                                type="button"
                                onClick={() =>
                                  updateDraft((p) => {
                                    const next = [...p.nodes];
                                    next[idx] = { ...node, rounds: Math.min(12, node.rounds + 1) };
                                    return { ...p, nodes: next };
                                  })
                                }
                              >
                                +
                              </button>
                            </div>
                          </div>
                          <div className="rb-step-actions">
                            <button
                              type="button"
                              className={`btn sm ${targetBlockIdx === idx ? "primary" : ""}`}
                              onClick={() =>
                                setTargetBlockIdx(targetBlockIdx === idx ? null : idx)
                              }
                            >
                              {targetBlockIdx === idx ? "Adding here" : "Add items here"}
                            </button>
                            <button
                              type="button"
                              className="rb-icon-btn"
                              disabled={idx === 0}
                              onClick={() => moveNode(idx, -1)}
                              title="Move circuit up"
                              aria-label="Move circuit up"
                            >
                              <ArrowUp size={12} />
                            </button>
                            <button
                              type="button"
                              className="rb-icon-btn"
                              disabled={idx === draft.nodes.length - 1}
                              onClick={() => moveNode(idx, 1)}
                              title="Move circuit down"
                              aria-label="Move circuit down"
                            >
                              <ArrowDown size={12} />
                            </button>
                            <button
                              type="button"
                              className="rb-icon-btn"
                              onClick={() =>
                                updateDraft((p) => ({
                                  ...p,
                                  nodes: p.nodes.filter((_, i) => i !== idx),
                                }))
                              }
                              title="Remove circuit"
                              aria-label="Remove circuit"
                            >
                              <X size={12} />
                            </button>
                          </div>
                        </div>
                        <div className="rb-block-steps">
                          {node.steps.length === 0 ? (
                            <div className="muted" style={{ fontSize: 12 }}>
                              Click items in the catalog to add exercises to this circuit.
                            </div>
                          ) : (
                            node.steps.map((s, si) => (
                              <div key={si} className="rb-step-row">
                                <div className="rb-step-header">
                                  <div className="row" style={{ gap: 8, minWidth: 0 }}>
                                    <span className="rb-step-num tabular">{si + 1}</span>
                                    <div style={{ minWidth: 0 }}>
                                      <div className="rb-truncate" style={{ fontSize: 12.5, fontWeight: 500 }}>
                                        {s.name}
                                      </div>
                                      {s.bilateral && (
                                        <span className="muted" style={{ fontSize: 11 }}>
                                          Left / Right
                                        </span>
                                      )}
                                    </div>
                                  </div>
                                  <div className="rb-step-actions">
                                    <button
                                      type="button"
                                      className="rb-icon-btn"
                                      disabled={si === 0}
                                      onClick={() => moveBlockStep(idx, si, -1)}
                                      title="Move up"
                                      aria-label="Move up"
                                    >
                                      <ArrowUp size={12} />
                                    </button>
                                    <button
                                      type="button"
                                      className="rb-icon-btn"
                                      disabled={si === node.steps.length - 1}
                                      onClick={() => moveBlockStep(idx, si, 1)}
                                      title="Move down"
                                      aria-label="Move down"
                                    >
                                      <ArrowDown size={12} />
                                    </button>
                                    <button
                                      type="button"
                                      className="rb-icon-btn"
                                      onClick={() =>
                                        updateDraft((p) => {
                                          const next = [...p.nodes];
                                          next[idx] = {
                                            ...node,
                                            steps: node.steps.filter((_, k) => k !== si),
                                          };
                                          return { ...p, nodes: next };
                                        })
                                      }
                                      title="Remove exercise"
                                      aria-label="Remove exercise"
                                    >
                                      <X size={12} />
                                    </button>
                                  </div>
                                </div>
                                {renderStepControls(
                                  s,
                                  (patch) =>
                                    updateDraft((p) => {
                                      const next = [...p.nodes];
                                      const nextSteps = [...node.steps];
                                      nextSteps[si] = updateStepFields(s, patch);
                                      next[idx] = { ...node, steps: nextSteps };
                                      return { ...p, nodes: next };
                                    }),
                                  true
                                )}
                              </div>
                            ))
                          )}
                        </div>
                      </div>
                    )
                  )
                )}
              </div>
            </>
          )}
        </section>
      </div>
    </div>
  );
}
