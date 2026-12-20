import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Archive,
  ArchiveRestore,
  Bike,
  Footprints,
  Package,
  Pencil,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import type { GearInput, GearItem, GearKind, GearSport } from "../types";
import { formatDistance } from "../utils/format";
import {
  distanceInputToMeters,
  formatGearSportLabel,
  GEAR_SPORT_OPTIONS,
  gearDisplayName,
  gearRemainingMeters,
  gearWearPercent,
  gearWearStatus,
  metersToDistanceInput,
} from "../utils/gear";

interface GearViewProps {
  gear: GearItem[];
  units: "km" | "mi";
  onChanged: () => Promise<void>;
  onToast: (kind: "ok" | "err", text: string) => void;
}

type GearFilter = "active" | "retired" | "all";

interface GearFormState {
  id: string | null;
  kind: GearKind;
  nickname: string;
  brand: string;
  model: string;
  defaultSport: GearSport | "";
  initialDist: string;
  maxDist: string;
  retired: boolean;
  notes: string;
}

function emptyForm(): GearFormState {
  return {
    id: null,
    kind: "shoes",
    nickname: "",
    brand: "",
    model: "",
    defaultSport: "",
    initialDist: "",
    maxDist: "",
    retired: false,
    notes: "",
  };
}

function itemToForm(g: GearItem, units: "km" | "mi"): GearFormState {
  return {
    id: g.id,
    kind: g.kind,
    nickname: g.nickname,
    brand: g.brand,
    model: g.model,
    defaultSport: g.default_sport ?? "",
    initialDist: metersToDistanceInput(g.initial_distance_m, units),
    maxDist: metersToDistanceInput(g.max_distance_m, units),
    retired: g.retired,
    notes: g.notes,
  };
}

function GearIcon({ kind }: { kind: GearKind }) {
  switch (kind) {
    case "bike":
      return <Bike size={18} />;
    case "other":
      return <Package size={18} />;
    default:
      return <Footprints size={18} />;
  }
}

export function GearView({ gear, units, onChanged, onToast }: GearViewProps) {
  const [filter, setFilter] = useState<GearFilter>("active");
  const [form, setForm] = useState<GearFormState | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const activeGear = useMemo(() => gear.filter((g) => !g.retired), [gear]);
  const retiredGear = useMemo(() => gear.filter((g) => g.retired), [gear]);

  const visibleGear = useMemo(() => {
    if (filter === "active") return activeGear;
    if (filter === "retired") return retiredGear;
    return gear;
  }, [filter, activeGear, retiredGear, gear]);

  const activeStats = useMemo(() => {
    let totalDistanceM = 0;
    let warnCount = 0;
    let dueCount = 0;
    for (const g of activeGear) {
      totalDistanceM += g.total_distance_m;
      const st = gearWearStatus(g.total_distance_m, g.max_distance_m);
      if (st === "due") dueCount += 1;
      else if (st === "warn") warnCount += 1;
    }
    return { totalDistanceM, warnCount, dueCount };
  }, [activeGear]);

  const handleSave = async () => {
    if (!form) return;
    const nick = form.nickname.trim();
    const brand = form.brand.trim();
    const model = form.model.trim();
    if (!nick && !brand && !model) {
      onToast("err", "Enter a nickname or brand/model for the gear item.");
      return;
    }

    const initialM = distanceInputToMeters(form.initialDist, units) ?? 0;
    const maxM = form.maxDist.trim() ? distanceInputToMeters(form.maxDist, units) : null;
    if (form.maxDist.trim() && (maxM === null || maxM <= 0)) {
      onToast("err", `Enter a valid max distance target in ${units}.`);
      return;
    }

    const payload: GearInput = {
      id: form.id,
      kind: form.kind,
      brand,
      model,
      nickname: nick,
      initial_distance_m: initialM,
      max_distance_m: maxM,
      default_sport: form.retired || !form.defaultSport ? null : form.defaultSport,
      retired: form.retired,
      notes: form.notes.trim(),
    };

    setSaving(true);
    try {
      await invoke("save_gear", { input: payload });
      await onChanged();
      setForm(null);
      onToast("ok", form.id ? "Gear updated." : "Gear added.");
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setSaving(false);
    }
  };

  const handleToggleRetired = async (g: GearItem) => {
    try {
      await invoke("set_gear_retired", { id: g.id, retired: !g.retired });
      await onChanged();
      onToast("ok", g.retired ? "Gear reactivated." : "Gear retired.");
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await invoke("delete_gear", { id });
      setConfirmDeleteId(null);
      if (form?.id === id) setForm(null);
      await onChanged();
      onToast("ok", "Gear removed (activities kept).");
    } catch (e) {
      onToast("err", String(e));
    }
  };

  return (
    <>
      <div className="page-header">
        <div>
          <h2>Gear</h2>
          <p>Track shoe and bike mileage, default sport assignments, and wear targets.</p>
        </div>
        <div className="row">
          <button className="btn primary" onClick={() => setForm(emptyForm())}>
            <Plus size={14} /> Add Gear
          </button>
        </div>
      </div>

      <div className="kpi-grid tabular">
        <div className="kpi">
          <label>Active Gear</label>
          <strong>{activeGear.length}</strong>
        </div>
        <div className="kpi">
          <label>Active Mileage</label>
          <strong>{formatDistance(activeStats.totalDistanceM, units)}</strong>
        </div>
        <div className="kpi">
          <label>Approaching Limit</label>
          <strong style={activeStats.warnCount > 0 ? { color: "var(--warn-text, #f59e0b)" } : undefined}>
            {activeStats.warnCount}
          </strong>
        </div>
        <div className="kpi">
          <label>Due for Retirement</label>
          <strong style={activeStats.dueCount > 0 ? { color: "var(--err-text)" } : undefined}>
            {activeStats.dueCount}
          </strong>
        </div>
      </div>

      {form && (
        <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div className="row" style={{ justifyContent: "space-between" }}>
            <h3 style={{ margin: 0 }}>{form.id ? "Edit Gear" : "Add Gear"}</h3>
            <button
              type="button"
              className="toast-close"
              onClick={() => setForm(null)}
              aria-label="Close gear form"
            >
              <X size={16} />
            </button>
          </div>

          <div className="gear-form-grid">
            <div className="field">
              <label>Type</label>
              <select
                value={form.kind}
                onChange={(e) => setForm({ ...form, kind: e.target.value as GearKind })}
              >
                <option value="shoes">Shoes</option>
                <option value="bike">Bike</option>
                <option value="other">Other</option>
              </select>
            </div>
            <div className="field">
              <label>Nickname</label>
              <input
                placeholder="e.g., Daily Trainers"
                value={form.nickname}
                onChange={(e) => setForm({ ...form, nickname: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Brand</label>
              <input
                placeholder="e.g., Saucony"
                value={form.brand}
                onChange={(e) => setForm({ ...form, brand: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Model</label>
              <input
                placeholder="e.g., Peregrine 15"
                value={form.model}
                onChange={(e) => setForm({ ...form, model: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Default for Sport</label>
              <select
                value={form.defaultSport}
                disabled={form.retired}
                onChange={(e) =>
                  setForm({ ...form, defaultSport: e.target.value as GearSport | "" })
                }
              >
                <option value="">None (manual only)</option>
                {GEAR_SPORT_OPTIONS.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="field">
              <label>Initial Distance ({units})</label>
              <input
                type="number"
                min="0"
                step="0.1"
                placeholder="0"
                value={form.initialDist}
                onChange={(e) => setForm({ ...form, initialDist: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Max Distance Target ({units})</label>
              <input
                type="number"
                min="1"
                step="10"
                placeholder={units === "mi" ? "375" : "600"}
                value={form.maxDist}
                onChange={(e) => setForm({ ...form, maxDist: e.target.value })}
              />
            </div>
            <div className="field" style={{ gridColumn: "1 / -1" }}>
              <label>Notes</label>
              <input
                placeholder="Optional fit, rotation, or purchase notes"
                value={form.notes}
                onChange={(e) => setForm({ ...form, notes: e.target.value })}
              />
            </div>
          </div>

          <div className="row">
            <button className="btn primary" disabled={saving} onClick={handleSave}>
              {saving ? "Saving..." : form.id ? "Save Changes" : "Create Gear"}
            </button>
            <button className="btn" onClick={() => setForm(null)}>
              Cancel
            </button>
          </div>
        </div>
      )}

      <div className="tabs" role="tablist" aria-label="Gear status filter">
        <button
          className={`tab ${filter === "active" ? "active" : ""}`}
          onClick={() => setFilter("active")}
        >
          Active ({activeGear.length})
        </button>
        <button
          className={`tab ${filter === "retired" ? "active" : ""}`}
          onClick={() => setFilter("retired")}
        >
          Retired ({retiredGear.length})
        </button>
        <button
          className={`tab ${filter === "all" ? "active" : ""}`}
          onClick={() => setFilter("all")}
        >
          All ({gear.length})
        </button>
      </div>

      {visibleGear.length === 0 ? (
        <div className="card">
          <p className="muted" style={{ margin: 0 }}>
            {gear.length === 0
              ? "No gear tracked yet. Click Add Gear to set up your shoes or bikes and auto-assign them to new activities."
              : `No ${filter} gear items.`}
          </p>
        </div>
      ) : (
        <div className="gear-grid">
          {visibleGear.map((g) => {
            const pct = gearWearPercent(g.total_distance_m, g.max_distance_m);
            const status = gearWearStatus(g.total_distance_m, g.max_distance_m);
            const remM = gearRemainingMeters(g.total_distance_m, g.max_distance_m);
            const subtitle = [g.brand, g.model].filter(Boolean).join(" ");
            const showSubtitle = g.nickname.trim().length > 0 && subtitle.length > 0;

            return (
              <div key={g.id} className={`card gear-card ${g.retired ? "retired" : ""}`}>
                <div className="gear-card-head">
                  <div className="gear-title-group">
                    <span className="gear-icon-badge">
                      <GearIcon kind={g.kind} />
                    </span>
                    <div style={{ minWidth: 0 }}>
                      <strong className="gear-name">{gearDisplayName(g)}</strong>
                      {showSubtitle && <div className="muted">{subtitle}</div>}
                    </div>
                  </div>
                  <div className="gear-pill-group">
                    {g.retired && <span className="pill">Retired</span>}
                    {!g.retired && g.default_sport && (
                      <span className="pill accent">
                        Default · {formatGearSportLabel(g.default_sport)}
                      </span>
                    )}
                    {!g.retired && status === "due" && (
                      <span className="pill err">Due for retirement</span>
                    )}
                    {!g.retired && status === "warn" && (
                      <span className="pill warn">Approaching limit</span>
                    )}
                  </div>
                </div>

                <div className="gear-metrics tabular">
                  <div>
                    <span className="muted">Total</span>
                    <strong>{formatDistance(g.total_distance_m, units)}</strong>
                    {g.initial_distance_m > 0 && (
                      <span className="muted" style={{ fontSize: 11 }}>
                        {formatDistance(g.tracked_distance_m, units)} tracked +{" "}
                        {formatDistance(g.initial_distance_m, units)} initial
                      </span>
                    )}
                  </div>
                  <div>
                    <span className="muted">Remaining</span>
                    <strong>
                      {remM === null
                        ? "No limit"
                        : remM >= 0
                        ? formatDistance(remM, units)
                        : `${formatDistance(Math.abs(remM), units)} over`}
                    </strong>
                    {g.max_distance_m !== null && (
                      <span className="muted" style={{ fontSize: 11 }}>
                        Target {formatDistance(g.max_distance_m, units)}
                      </span>
                    )}
                  </div>
                  <div>
                    <span className="muted">Activities</span>
                    <strong>{g.activity_count}</strong>
                  </div>
                </div>

                {pct !== null && (
                  <div className="gear-progress-wrap">
                    <div className="gear-bar-track">
                      <div
                        className={`gear-bar-fill ${status}`}
                        style={{ width: `${Math.min(100, Math.max(0, pct)).toFixed(1)}%` }}
                      />
                    </div>
                    <span className="muted tabular" style={{ fontSize: 11.5 }}>
                      {Math.round(pct)}%
                    </span>
                  </div>
                )}

                {g.notes && <div className="muted" style={{ fontSize: 12 }}>{g.notes}</div>}

                <div className="row" style={{ gap: 6, marginTop: "auto" }}>
                  <button
                    className="btn sm"
                    onClick={() => setForm(itemToForm(g, units))}
                  >
                    <Pencil size={12} /> Edit
                  </button>
                  <button className="btn sm" onClick={() => handleToggleRetired(g)}>
                    {g.retired ? (
                      <>
                        <ArchiveRestore size={12} /> Reactivate
                      </>
                    ) : (
                      <>
                        <Archive size={12} /> Retire
                      </>
                    )}
                  </button>
                  {confirmDeleteId === g.id ? (
                    <>
                      <button
                        className="btn sm"
                        style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                        onClick={() => handleDelete(g.id)}
                      >
                        Confirm Delete
                      </button>
                      <button className="btn sm" onClick={() => setConfirmDeleteId(null)}>
                        Cancel
                      </button>
                    </>
                  ) : (
                    <button
                      className="btn sm"
                      style={{ marginLeft: "auto" }}
                      onClick={() => setConfirmDeleteId(g.id)}
                    >
                      <Trash2 size={12} /> Delete
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </>
  );
}
