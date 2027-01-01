import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  FolderOpen,
  HeartPulse,
  Moon,
  Scale,
  Settings2,
  Smartphone,
  Upload,
  Utensils,
} from "lucide-react";
import { ActionMenu } from "./ActionMenu";
import {
  Bar,
  BarChart,
  CartesianGrid,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import type {
  PluginState,
  WellnessDay,
  WellnessImportReport,
  WellnessPushReport,
} from "../types";

interface WellnessViewProps {
  units: "km" | "mi";
  accentHex: string;
  hasIntervalsKey: boolean;
  bridgeConnected: boolean;
  plugin: PluginState;
  onPluginUpdated: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

type RangeKey = "30d" | "90d" | "1y" | "all";

function formatHours(secs: number | null | undefined): string {
  if (secs == null || secs <= 0) return "--";
  const h = Math.floor(secs / 3600);
  const m = Math.round((secs % 3600) / 60);
  return `${h}h ${m}m`;
}

function formatWeight(kg: number | null | undefined, units: "km" | "mi"): string {
  if (kg == null) return "--";
  if (units === "mi") return `${(kg * 2.20462).toFixed(1)} lb`;
  return `${kg.toFixed(1)} kg`;
}

function avgOf(values: (number | null | undefined)[]): number | null {
  const valid = values.filter((v): v is number => typeof v === "number" && Number.isFinite(v));
  if (valid.length === 0) return null;
  return valid.reduce((a, b) => a + b, 0) / valid.length;
}

const TOOLTIP_STYLE = {
  backgroundColor: "var(--bg-elevated)",
  border: "1px solid var(--border)",
  borderRadius: 8,
  color: "var(--text)",
  fontSize: 12,
};

export function WellnessView({
  units,
  accentHex,
  hasIntervalsKey,
  bridgeConnected,
  plugin,
  onPluginUpdated,
  onToast,
}: WellnessViewProps) {
  const initialCfg = plugin.config ?? {};
  const [watchedFolder, setWatchedFolder] = useState<string>(
    typeof initialCfg.watched_folder === "string" ? initialCfg.watched_folder : ""
  );
  const [autoScanOnSync, setAutoScanOnSync] = useState<boolean>(
    Boolean(initialCfg.auto_scan_on_sync)
  );
  const [pushProvider, setPushProvider] = useState<string>(
    initialCfg.push_provider === "intervals_icu" ? "intervals_icu" : "none"
  );
  const [autoPushOnImport, setAutoPushOnImport] = useState<boolean>(
    Boolean(initialCfg.auto_push_on_import)
  );
  const [pushWeight, setPushWeight] = useState<boolean>(initialCfg.push_weight !== false);
  const [pushSleep, setPushSleep] = useState<boolean>(initialCfg.push_sleep !== false);
  const [pushHrHrv, setPushHrHrv] = useState<boolean>(initialCfg.push_hr_hrv !== false);
  const [pushSteps, setPushSteps] = useState<boolean>(initialCfg.push_steps !== false);
  const [pushNutrition, setPushNutrition] = useState<boolean>(initialCfg.push_nutrition !== false);

  const [days, setDays] = useState<WellnessDay[]>([]);
  const [range, setRange] = useState<RangeKey>("90d");
  const [setupOpen, setSetupOpen] = useState(false);
  const [legacyOpen, setLegacyOpen] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [lastReport, setLastReport] = useState<WellnessImportReport | null>(null);

  const loadDays = useCallback(async () => {
    try {
      const list = await invoke<WellnessDay[]>("list_wellness_days", { limit: 1500 });
      setDays(list);
    } catch (e) {
      onToast("err", String(e));
    }
  }, [onToast]);

  useEffect(() => {
    loadDays();
  }, [loadDays]);

  const buildConfig = useCallback(
    (overrides?: Partial<Record<string, unknown>>) => ({
      ...(plugin.config ?? {}),
      watched_folder: watchedFolder.trim(),
      auto_scan_on_sync: autoScanOnSync,
      push_provider: pushProvider,
      auto_push_on_import: autoPushOnImport,
      push_weight: pushWeight,
      push_sleep: pushSleep,
      push_hr_hrv: pushHrHrv,
      push_steps: pushSteps,
      push_nutrition: pushNutrition,
      ...overrides,
    }),
    [
      plugin.config,
      watchedFolder,
      autoScanOnSync,
      pushProvider,
      autoPushOnImport,
      pushWeight,
      pushSleep,
      pushHrHrv,
      pushSteps,
      pushNutrition,
    ]
  );

  const saveConfig = async (overrides?: Partial<Record<string, unknown>>) => {
    try {
      await invoke("save_plugin_config", {
        pluginId: plugin.manifest.id,
        enabled: plugin.enabled,
        config: buildConfig(overrides),
      });
      onPluginUpdated();
      onToast("ok", "Saved wellness sync settings.");
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const maybeAutoPush = async () => {
    if (pushProvider === "intervals_icu" && autoPushOnImport && hasIntervalsKey) {
      try {
        const res = await invoke<WellnessPushReport>("push_wellness_to_provider", {
          daysBack: 90,
          force: false,
        });
        if (res.days_pushed > 0) {
          onToast("ok", `Pushed ${res.days_pushed} wellness day(s) to Intervals.icu.`);
        }
      } catch (e) {
        onToast("err", `Auto-push failed: ${String(e)}`);
      }
    }
  };

  const handleImportFile = async () => {
    const selected = await open({
      multiple: false,
      filters: [
        { name: "Wellness Exports (ZIP / DB / CSV)", extensions: ["zip", "db", "csv"] },
      ],
    });
    if (!selected || Array.isArray(selected)) return;
    setBusy("import");
    try {
      const report = await invoke<WellnessImportReport>("import_wellness_source", {
        path: selected,
      });
      setLastReport(report);
      onToast(
        "ok",
        `Imported ${report.days_imported} new, updated ${report.days_updated} day(s) (${report.metrics_summary}).`
      );
      await maybeAutoPush();
      await loadDays();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleImportFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (!selected || Array.isArray(selected)) return;
    setBusy("import");
    try {
      const report = await invoke<WellnessImportReport>("import_wellness_source", {
        path: selected,
      });
      setLastReport(report);
      onToast(
        "ok",
        `Imported ${report.days_imported} new, updated ${report.days_updated} day(s) (${report.metrics_summary}).`
      );
      await maybeAutoPush();
      await loadDays();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handlePickWatchedFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (!selected || Array.isArray(selected)) return;
    setWatchedFolder(selected);
    await saveConfig({ watched_folder: selected });
  };

  const handleSyncFromPhone = async () => {
    setBusy("scan");
    try {
      const report = await invoke<WellnessImportReport>("sync_phone_bridge_wellness", {
        daysBack: range === "30d" ? 30 : range === "90d" ? 90 : 365,
      });
      setLastReport(report);
      const warnSuffix = report.warnings.length > 0 ? ` (${report.warnings[0]})` : "";
      onToast(
        "ok",
        `Health Connect: ${report.days_imported} new, ${report.days_updated} updated (${report.metrics_summary})${warnSuffix}`
      );
      await maybeAutoPush();
      await loadDays();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleScanFolder = async () => {
    setBusy("scan");
    try {
      const report = await invoke<WellnessImportReport | null>("scan_wellness_watched_folder");
      if (!report) {
        onToast("ok", "No new export file found in watched folder.");
      } else {
        setLastReport(report);
        onToast(
          "ok",
          `Auto-imported ${report.days_imported} new, updated ${report.days_updated} day(s) (${report.metrics_summary}).`
        );
        await maybeAutoPush();
        await loadDays();
      }
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handlePushIntervals = async () => {
    setBusy("push");
    try {
      const res = await invoke<WellnessPushReport>("push_wellness_to_provider", {
        daysBack: range === "30d" ? 30 : range === "90d" ? 90 : 365,
        force: false,
      });
      if (res.errors.length > 0) {
        onToast(
          "err",
          `Pushed ${res.days_pushed}, skipped ${res.days_skipped}, ${res.errors.length} error(s): ${res.errors[0]}`
        );
      } else {
        onToast("ok", `Pushed ${res.days_pushed} wellness day(s) to Intervals.icu (${res.days_skipped} unchanged).`);
      }
      await loadDays();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const handlePullIntervals = async () => {
    setBusy("pull");
    try {
      const res = await invoke<WellnessImportReport>("pull_intervals_wellness", {
        daysBack: 90,
      });
      setLastReport(res);
      onToast("ok", `Pulled ${res.days_imported} new, updated ${res.days_updated} day(s) from Intervals.icu.`);
      await loadDays();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setBusy(null);
    }
  };

  const filteredDays = useMemo(() => {
    if (range === "all") return days;
    const count = range === "30d" ? 30 : range === "90d" ? 90 : 365;
    const cutoff = new Date();
    cutoff.setDate(cutoff.getDate() - count);
    const cutoffIso = cutoff.toISOString().slice(0, 10);
    return days.filter((d) => d.day_iso >= cutoffIso);
  }, [days, range]);

  const chartData = useMemo(() => {
    return [...filteredDays]
      .reverse()
      .map((d) => ({
        date: d.day_iso.slice(5),
        fullDate: d.day_iso,
        weight:
          d.weight_kg != null
            ? Number((units === "mi" ? d.weight_kg * 2.20462 : d.weight_kg).toFixed(1))
            : null,
        sleepHours: d.sleep_secs != null ? Number((d.sleep_secs / 3600).toFixed(2)) : null,
        rhr: d.resting_hr != null ? Math.round(d.resting_hr) : null,
        steps: d.steps ?? null,
      }));
  }, [filteredDays, units]);

  const latestWeight = days.find((d) => d.weight_kg != null) ?? null;
  const latestNutrition = days.find((d) => d.kcal_consumed != null) ?? null;
  const last7 = days.slice(0, 7);
  const avgSleep7 = avgOf(last7.map((d) => d.sleep_secs));
  const avgRhr7 = avgOf(last7.map((d) => d.resting_hr));
  const avgSteps7 = avgOf(last7.map((d) => d.steps));

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="page-header">
        <div>
          <h2>Wellness</h2>
          <p>
            Blaze is your local source of truth for weight, sleep, resting HR, steps, and
            nutrition. Import Health Connect, Google Takeout, or Cronometer CSVs and optionally
            push to Intervals.icu.
          </p>
        </div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          {bridgeConnected && (
            <button
              type="button"
              className="btn primary sm"
              disabled={busy !== null}
              onClick={handleSyncFromPhone}
            >
              <Smartphone size={13} /> {busy === "scan" ? "Syncing..." : "Sync from Phone"}
            </button>
          )}
          <ActionMenu label="Import" icon={<Upload size={13} />} size="sm" width={210}>
            {(close) => (
              <>
                <button
                  type="button"
                  className="action-menu-item"
                  disabled={busy !== null}
                  onClick={() => {
                    close();
                    void handleImportFile();
                  }}
                >
                  <span className="action-menu-item-main">Import File</span>
                  <span className="action-menu-sub">ZIP / DB / CSV</span>
                </button>
                <button
                  type="button"
                  className="action-menu-item"
                  disabled={busy !== null}
                  onClick={() => {
                    close();
                    void handleImportFolder();
                  }}
                >
                  <span className="action-menu-item-main">Import Folder</span>
                  <span className="action-menu-sub">Takeout / CSV</span>
                </button>
                {watchedFolder.trim() && (
                  <button
                    type="button"
                    className="action-menu-item"
                    disabled={busy !== null}
                    onClick={() => {
                      close();
                      void handleScanFolder();
                    }}
                  >
                    <span className="action-menu-item-main">Scan Watched Folder</span>
                  </button>
                )}
              </>
            )}
          </ActionMenu>
          {pushProvider === "intervals_icu" && (
            <button
              type="button"
              className="btn sm"
              disabled={busy !== null || !hasIntervalsKey}
              onClick={handlePushIntervals}
            >
              <Upload size={13} /> {busy === "push" ? "Pushing..." : "Push to Intervals.icu"}
            </button>
          )}
          <button
            type="button"
            className={`btn sm ${setupOpen ? "primary" : ""}`}
            onClick={() => setSetupOpen((v) => !v)}
          >
            <Settings2 size={13} /> Setup &amp; Sync
          </button>
        </div>
      </div>

      {setupOpen && (
        <div className="card" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="row between" style={{ gap: 8, flexWrap: "wrap" }}>
              <div>
                <strong style={{ fontSize: 14 }}>Health Connect via Phone Bridge</strong>
                <p className="muted" style={{ margin: "2px 0 0", fontSize: 12 }}>
                  {bridgeConnected
                    ? "Connected. Click Sync from Phone above to pull weight, sleep, resting HR, HRV, steps, and nutrition directly."
                    : "Connect Blaze Bridge from the Watch dock in the sidebar to pull Health Connect directly over Wi-Fi."}
                </p>
              </div>
              <span className={`pill ${bridgeConnected ? "ok" : ""}`}>
                {bridgeConnected ? "Connected" : "Offline"}
              </span>
            </div>

            <strong style={{ fontSize: 14, marginTop: 4 }}>Outbound Push Target</strong>
            <select
              className="inline-input"
              style={{ maxWidth: 320 }}
              value={pushProvider}
              onChange={(e) => setPushProvider(e.target.value)}
            >
              <option value="none">Local only (do not push externally)</option>
              <option value="intervals_icu">Intervals.icu</option>
            </select>

            {pushProvider === "intervals_icu" && (
              <>
                {!hasIntervalsKey && (
                  <span style={{ fontSize: 12, color: "var(--err-text)" }}>
                    Add your Intervals.icu API key in Settings first.
                  </span>
                )}
                <label className="row" style={{ gap: 8, fontSize: 13 }}>
                  <input
                    type="checkbox"
                    checked={autoPushOnImport}
                    onChange={(e) => setAutoPushOnImport(e.target.checked)}
                  />
                  Auto-push new/updated days after import
                </label>
                <div className="row" style={{ gap: 12, flexWrap: "wrap", fontSize: 12 }}>
                  <label className="row" style={{ gap: 4 }}>
                    <input
                      type="checkbox"
                      checked={pushWeight}
                      onChange={(e) => setPushWeight(e.target.checked)}
                    />
                    Weight / Body Fat
                  </label>
                  <label className="row" style={{ gap: 4 }}>
                    <input
                      type="checkbox"
                      checked={pushSleep}
                      onChange={(e) => setPushSleep(e.target.checked)}
                    />
                    Sleep
                  </label>
                  <label className="row" style={{ gap: 4 }}>
                    <input
                      type="checkbox"
                      checked={pushHrHrv}
                      onChange={(e) => setPushHrHrv(e.target.checked)}
                    />
                    RHR / HRV / SpO2
                  </label>
                  <label className="row" style={{ gap: 4 }}>
                    <input
                      type="checkbox"
                      checked={pushSteps}
                      onChange={(e) => setPushSteps(e.target.checked)}
                    />
                    Steps
                  </label>
                  <label className="row" style={{ gap: 4 }}>
                    <input
                      type="checkbox"
                      checked={pushNutrition}
                      onChange={(e) => setPushNutrition(e.target.checked)}
                    />
                    Nutrition
                  </label>
                </div>
              </>
            )}

            <div className="row" style={{ gap: 8, marginTop: 4 }}>
              <button type="button" className="btn primary sm" onClick={() => saveConfig()}>
                Save Settings
              </button>
              <button
                type="button"
                className="btn sm"
                disabled={busy !== null || !hasIntervalsKey}
                onClick={handlePullIntervals}
              >
                <Download size={13} /> {busy === "pull" ? "Pulling..." : "Pull 90d from Intervals.icu"}
              </button>
            </div>
          </div>

          <button
            type="button"
            className="disclosure-btn"
            onClick={() => setLegacyOpen((v) => !v)}
          >
            <span className="row" style={{ gap: 6 }}>
              <FolderOpen size={13} /> Manual / Legacy Import (ZIP / Drive / CSV)
            </span>
            {legacyOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
          </button>

          {legacyOpen && (
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 16 }}>
              <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                <strong style={{ fontSize: 13 }}>Watched Export Folder</strong>
                <p className="muted" style={{ margin: 0, fontSize: 12 }}>
                  Optional fallback folder for scheduled Android Health Connect <code>.zip</code> exports.
                </p>
                <div className="row" style={{ gap: 8 }}>
                  <input
                    className="inline-input"
                    style={{ flex: 1 }}
                    placeholder="No watched folder selected"
                    value={watchedFolder}
                    onChange={(e) => setWatchedFolder(e.target.value)}
                  />
                  <button type="button" className="btn sm" onClick={handlePickWatchedFolder}>
                    Browse
                  </button>
                </div>
                <label className="row" style={{ gap: 8, fontSize: 13 }}>
                  <input
                    type="checkbox"
                    checked={autoScanOnSync}
                    onChange={(e) => setAutoScanOnSync(e.target.checked)}
                  />
                  Auto-scan watched folder when syncing
                </label>
              </div>
              <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                <strong style={{ fontSize: 13 }}>Manual Export Notes</strong>
                <ol style={{ margin: 0, paddingLeft: 18, fontSize: 12, lineHeight: 1.55 }} className="muted">
                  <li>
                    <strong>Health Connect ZIP:</strong> Settings &gt; Health Connect &gt; Manage data &gt; Backup and restore &gt; Scheduled export.
                  </li>
                  <li>
                    <strong>Google Takeout:</strong> Select Google Health (and Fit for older history); download within 7 days.
                  </li>
                  <li>
                    <strong>Cronometer:</strong> Export <code>dailysummary.csv</code> / <code>biometrics.csv</code> from Account settings on the website.
                  </li>
                </ol>
              </div>
            </div>
          )}
        </div>
      )}

      {lastReport && (
        <div className="card" style={{ padding: "10px 14px", fontSize: 13 }}>
          <div className="row between" style={{ gap: 8 }}>
            <span>
              Last import (<strong>{lastReport.format}</strong>):{" "}
              {lastReport.days_imported} new, {lastReport.days_updated} updated ·{" "}
              {lastReport.metrics_summary}
            </span>
            <button type="button" className="btn sm" onClick={() => setLastReport(null)}>
              Dismiss
            </button>
          </div>
          {lastReport.warnings.length > 0 && (
            <div className="muted" style={{ fontSize: 12, marginTop: 4 }}>
              {lastReport.warnings.join(" · ")}
            </div>
          )}
        </div>
      )}

      <div className="kpi-grid tabular" style={{ gridTemplateColumns: "repeat(5, minmax(0, 1fr))" }}>
        <div className="kpi">
          <label className="row" style={{ gap: 4 }}>
            <Scale size={13} /> Latest Weight
          </label>
          <strong>{formatWeight(latestWeight?.weight_kg, units)}</strong>
          <span className="muted" style={{ fontSize: 11 }}>
            {latestWeight?.body_fat_pct != null
              ? `${latestWeight.body_fat_pct.toFixed(1)}% body fat`
              : latestWeight?.day_iso ?? "No data"}
          </span>
        </div>
        <div className="kpi">
          <label className="row" style={{ gap: 4 }}>
            <Moon size={13} /> 7d Avg Sleep
          </label>
          <strong>{formatHours(avgSleep7)}</strong>
          <span className="muted" style={{ fontSize: 11 }}>
            Last 7 logged days
          </span>
        </div>
        <div className="kpi">
          <label className="row" style={{ gap: 4 }}>
            <HeartPulse size={13} /> 7d Avg RHR
          </label>
          <strong>{avgRhr7 != null ? `${Math.round(avgRhr7)} bpm` : "--"}</strong>
          <span className="muted" style={{ fontSize: 11 }}>
            Resting heart rate
          </span>
        </div>
        <div className="kpi">
          <label className="row" style={{ gap: 4 }}>
            <Utensils size={13} /> Latest Nutrition
          </label>
          <strong>
            {latestNutrition?.kcal_consumed != null
              ? `${Math.round(latestNutrition.kcal_consumed)} kcal`
              : "--"}
          </strong>
          <span className="muted" style={{ fontSize: 11 }}>
            {latestNutrition
              ? `P ${Math.round(latestNutrition.protein_g ?? 0)}g · C ${Math.round(latestNutrition.carbs_g ?? 0)}g · F ${Math.round(latestNutrition.fat_g ?? 0)}g`
              : "Import Cronometer CSV"}
          </span>
        </div>
        <div className="kpi">
          <label className="row" style={{ gap: 4 }}>
            <Activity size={13} /> 7d Avg Steps
          </label>
          <strong>{avgSteps7 != null ? Math.round(avgSteps7).toLocaleString() : "--"}</strong>
          <span className="muted" style={{ fontSize: 11 }}>
            Deduplicated by source
          </span>
        </div>
      </div>

      <div className="row between">
        <strong style={{ fontSize: 14 }}>Trends ({filteredDays.length} days)</strong>
        <div className="segmented">
          {(["30d", "90d", "1y", "all"] as RangeKey[]).map((k) => (
            <button
              key={k}
              type="button"
              className={range === k ? "active" : ""}
              onClick={() => setRange(k)}
            >
              {k === "all" ? "All" : k}
            </button>
          ))}
        </div>
      </div>

      {filteredDays.length === 0 ? (
        <div className="card empty-state">
          <HeartPulse size={28} className="muted" />
          <strong>No wellness data yet</strong>
          <p className="muted">
            Click <strong>Import Folder</strong> for a Google Takeout export,{" "}
            <strong>Import File</strong> for a Health Connect <code>.zip</code> or Cronometer{" "}
            <code>.csv</code>, or open <strong>Setup &amp; Sync</strong> to pull from Intervals.icu.
          </p>
        </div>
      ) : (
        <>
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 16 }}>
            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <strong style={{ fontSize: 13 }}>Weight ({units === "mi" ? "lb" : "kg"})</strong>
              <div style={{ width: "100%", height: 190 }}>
                <ResponsiveContainer>
                  <LineChart data={chartData}>
                    <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" />
                    <XAxis dataKey="date" tick={{ fontSize: 11, fill: "var(--muted)" }} />
                    <YAxis
                      domain={["dataMin - 1", "dataMax + 1"]}
                      tick={{ fontSize: 11, fill: "var(--muted)" }}
                      width={40}
                    />
                    <Tooltip
                      contentStyle={TOOLTIP_STYLE}
                      itemStyle={{ color: "var(--text)" }}
                      labelStyle={{ color: "var(--muted)", marginBottom: 4 }}
                    />
                    <Line
                      type="monotone"
                      dataKey="weight"
                      name="Weight"
                      stroke={accentHex}
                      strokeWidth={2}
                      dot={{ r: 2.5 }}
                      connectNulls
                    />
                  </LineChart>
                </ResponsiveContainer>
              </div>
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <strong style={{ fontSize: 13 }}>Sleep (hours)</strong>
              <div style={{ width: "100%", height: 190 }}>
                <ResponsiveContainer>
                  <BarChart data={chartData}>
                    <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" />
                    <XAxis dataKey="date" tick={{ fontSize: 11, fill: "var(--muted)" }} />
                    <YAxis tick={{ fontSize: 11, fill: "var(--muted)" }} width={36} />
                    <Tooltip
                      contentStyle={TOOLTIP_STYLE}
                      itemStyle={{ color: "var(--text)" }}
                      labelStyle={{ color: "var(--muted)", marginBottom: 4 }}
                    />
                    <Bar dataKey="sleepHours" name="Sleep (h)" fill={accentHex} radius={[3, 3, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <strong style={{ fontSize: 13 }}>Resting Heart Rate (bpm)</strong>
              <div style={{ width: "100%", height: 190 }}>
                <ResponsiveContainer>
                  <LineChart data={chartData}>
                    <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" />
                    <XAxis dataKey="date" tick={{ fontSize: 11, fill: "var(--muted)" }} />
                    <YAxis
                      domain={["dataMin - 2", "dataMax + 2"]}
                      tick={{ fontSize: 11, fill: "var(--muted)" }}
                      width={36}
                    />
                    <Tooltip
                      contentStyle={TOOLTIP_STYLE}
                      itemStyle={{ color: "var(--text)" }}
                      labelStyle={{ color: "var(--muted)", marginBottom: 4 }}
                    />
                    <Line
                      type="monotone"
                      dataKey="rhr"
                      name="RHR (bpm)"
                      stroke="#f59e0b"
                      strokeWidth={2}
                      dot={{ r: 2 }}
                      connectNulls
                    />
                  </LineChart>
                </ResponsiveContainer>
              </div>
            </div>

            <div className="card" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <strong style={{ fontSize: 13 }}>Steps</strong>
              <div style={{ width: "100%", height: 190 }}>
                <ResponsiveContainer>
                  <BarChart data={chartData}>
                    <CartesianGrid strokeDasharray="3 3" stroke="var(--border)" />
                    <XAxis dataKey="date" tick={{ fontSize: 11, fill: "var(--muted)" }} />
                    <YAxis tick={{ fontSize: 11, fill: "var(--muted)" }} width={44} />
                    <Tooltip
                      contentStyle={TOOLTIP_STYLE}
                      itemStyle={{ color: "var(--text)" }}
                      labelStyle={{ color: "var(--muted)", marginBottom: 4 }}
                    />
                    <Bar dataKey="steps" name="Steps" fill="#3b82f6" radius={[3, 3, 0, 0]} />
                  </BarChart>
                </ResponsiveContainer>
              </div>
            </div>
          </div>

          <div className="card" style={{ overflowX: "auto" }}>
            <strong style={{ fontSize: 13, display: "block", marginBottom: 10 }}>
              Recent Days (showing {Math.min(filteredDays.length, 60)} of {filteredDays.length})
            </strong>
            <table style={{ width: "100%", borderCollapse: "collapse", fontSize: 12 }} className="tabular">
              <thead>
                <tr style={{ textAlign: "left", borderBottom: "1px solid var(--border)", color: "var(--muted)" }}>
                  <th style={{ padding: "6px 8px" }}>Date</th>
                  <th style={{ padding: "6px 8px" }}>Weight</th>
                  <th style={{ padding: "6px 8px" }}>Body Fat</th>
                  <th style={{ padding: "6px 8px" }}>Sleep</th>
                  <th style={{ padding: "6px 8px" }}>RHR</th>
                  <th style={{ padding: "6px 8px" }}>Steps</th>
                  <th style={{ padding: "6px 8px" }}>Nutrition</th>
                  <th style={{ padding: "6px 8px" }}>Sync</th>
                  <th style={{ padding: "6px 8px" }}>Source</th>
                </tr>
              </thead>
              <tbody>
                {filteredDays.slice(0, 60).map((d) => (
                  <tr key={d.day_iso} style={{ borderBottom: "1px solid var(--border)" }}>
                    <td style={{ padding: "6px 8px", fontWeight: 600 }}>{d.day_iso}</td>
                    <td style={{ padding: "6px 8px" }}>{formatWeight(d.weight_kg, units)}</td>
                    <td style={{ padding: "6px 8px" }}>
                      {d.body_fat_pct != null ? `${d.body_fat_pct.toFixed(1)}%` : "--"}
                    </td>
                    <td style={{ padding: "6px 8px" }}>{formatHours(d.sleep_secs)}</td>
                    <td style={{ padding: "6px 8px" }}>
                      {d.resting_hr != null ? `${Math.round(d.resting_hr)} bpm` : "--"}
                    </td>
                    <td style={{ padding: "6px 8px" }}>
                      {d.steps != null ? d.steps.toLocaleString() : "--"}
                    </td>
                    <td style={{ padding: "6px 8px" }}>
                      {d.kcal_consumed != null ? `${Math.round(d.kcal_consumed)} kcal` : "--"}
                    </td>
                    <td style={{ padding: "6px 8px" }}>
                      {d.pushed_intervals_at ? (
                        <span className="pill ok" style={{ gap: 4 }}>
                          <CheckCircle2 size={11} /> Intervals
                        </span>
                      ) : (
                        <span className="muted">-</span>
                      )}
                    </td>
                    <td style={{ padding: "6px 8px" }} className="muted">
                      {d.source || "--"}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </div>
  );
}
