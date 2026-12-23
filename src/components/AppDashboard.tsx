import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { Download } from "lucide-react";
import { ActionMenu } from "./ActionMenu";
import type { AppDashboardData } from "../types";
import { HeatmapWidget } from "./widgets/HeatmapWidget";
import { KpiRowWidget } from "./widgets/KpiRowWidget";
import { QuadrantWidget } from "./widgets/QuadrantWidget";
import { RoutineBuilder } from "./RoutineBuilder";
import { StateStripWidget } from "./widgets/StateStripWidget";
import { TableWidget } from "./widgets/TableWidget";
import { TrendChartWidget } from "./widgets/TrendChartWidget";
import { resolveAppIcon, resolveWidgetColor } from "./widgets/widgetPalette";

interface Props {
  data: AppDashboardData;
  daysBack: number;
  onChangeDaysBack: (days: number) => void;
  theme: "dark" | "light";
  accentHex: string;
  watchConnected: boolean;
  onToast: (kind: "ok" | "err", text: string) => void;
}

const RANGE_OPTIONS = [
  { label: "7d", value: 7 },
  { label: "30d", value: 30 },
  { label: "90d", value: 90 },
  { label: "1y", value: 365 },
  { label: "All", value: 0 },
];

export function AppDashboard({
  data,
  daysBack,
  onChangeDaysBack,
  theme,
  accentHex,
  watchConnected,
  onToast,
}: Props) {
  const jsonlStreams = data.manifest.streams.filter((s) => s.kind === "jsonl");
  const routineSpec = data.manifest.routine_builder ?? null;
  const hasWidgets = data.manifest.widgets.length > 0;
  const [exportStream, setExportStream] = useState<string>(jsonlStreams[0]?.id ?? "");
  const [activeTab, setActiveTab] = useState<"insights" | "routines">(
    hasWidgets ? "insights" : "routines"
  );
  const Icon = resolveAppIcon(data.summary.icon);
  const appAccent = resolveWidgetColor(data.summary.accent, theme, accentHex, 0);

  const handleExport = async (format: "csv" | "json") => {
    const streamId = exportStream || jsonlStreams[0]?.id;
    if (!streamId) return;
    const dest = await save({
      defaultPath: `${data.summary.name.toLowerCase().replace(/\s+/g, "_")}_${streamId}.${format}`,
      filters: [{ name: format.toUpperCase(), extensions: [format] }],
    });
    if (!dest) return;
    try {
      const count = await invoke<number>("export_app_data", {
        appId: data.summary.app_id,
        streamId,
        format,
        destPath: dest,
        daysBack: daysBack > 0 ? daysBack : null,
      });
      onToast("ok", `Exported ${count} ${streamId} records to ${format.toUpperCase()}.`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="page-header">
        <div className="row" style={{ gap: 12 }}>
          <div className="app-hero-icon" style={{ color: appAccent }}>
            <Icon size={22} />
          </div>
          <div>
            <div className="row" style={{ gap: 8 }}>
              <h2 style={{ margin: 0 }}>{data.summary.name}</h2>
              <span className="pill">{data.summary.category}</span>
            </div>
            <p>
              {data.summary.total_records.toLocaleString()} archived records
              {data.summary.latest_day ? ` · latest ${data.summary.latest_day}` : ""}
            </p>
          </div>
        </div>
        <div className="row">
          {routineSpec && hasWidgets && (
            <div className="tabs" role="tablist" aria-label="App section">
              <button
                type="button"
                className={`tab ${activeTab === "insights" ? "active" : ""}`}
                onClick={() => setActiveTab("insights")}
              >
                Insights
              </button>
              <button
                type="button"
                className={`tab ${activeTab === "routines" ? "active" : ""}`}
                onClick={() => setActiveTab("routines")}
              >
                Routines
              </button>
            </div>
          )}
          {activeTab === "insights" && hasWidgets && (
            <div className="tabs" role="group" aria-label="Date range">
              {RANGE_OPTIONS.map((opt) => (
                <button
                  key={opt.value}
                  className={`tab ${daysBack === opt.value ? "active" : ""}`}
                  onClick={() => onChangeDaysBack(opt.value)}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          )}
          {activeTab === "insights" && jsonlStreams.length > 0 && (
            <ActionMenu label="Export" icon={<Download size={14} />} width={230}>
              {(close) => (
                <>
                  {jsonlStreams.length > 1 && (
                    <div className="action-menu-form" style={{ paddingBottom: 6 }}>
                      <div className="field">
                        <label>Data Stream</label>
                        <select
                          className="inline-input"
                          aria-label="Stream to export"
                          value={exportStream}
                          onChange={(e) => setExportStream(e.target.value)}
                        >
                          {jsonlStreams.map((s) => (
                            <option key={s.id} value={s.id}>
                              {s.id}
                            </option>
                          ))}
                        </select>
                      </div>
                    </div>
                  )}
                  <div className="action-menu-section">Format</div>
                  <button
                    type="button"
                    className="action-menu-item"
                    onClick={() => {
                      close();
                      handleExport("csv");
                    }}
                  >
                    <span className="action-menu-item-main">Export CSV</span>
                    <span className="action-menu-sub">Spreadsheet</span>
                  </button>
                  <button
                    type="button"
                    className="action-menu-item"
                    onClick={() => {
                      close();
                      handleExport("json");
                    }}
                  >
                    <span className="action-menu-item-main">Export JSON</span>
                    <span className="action-menu-sub">Raw records</span>
                  </button>
                </>
              )}
            </ActionMenu>
          )}
        </div>
      </div>

      {activeTab === "routines" && routineSpec ? (
        <RoutineBuilder
          appId={data.summary.app_id}
          appName={data.summary.name}
          spec={routineSpec}
          watchConnected={watchConnected}
          onToast={onToast}
        />
      ) : (
      <div className="widget-grid">
        {data.manifest.widgets.map((w, idx) => {
          switch (w.type) {
            case "kpi_row":
              return (
                <div key={idx} className="widget-span-full">
                  <KpiRowWidget
                    title={w.title}
                    items={w.items}
                    snapshots={data.snapshots}
                    streams={data.streams}
                    theme={theme}
                    accentHex={appAccent}
                  />
                </div>
              );
            case "state_strip":
              return (
                <div key={idx} className="widget-span-full">
                  <StateStripWidget
                    title={w.title}
                    tsField={w.ts_field}
                    valueField={w.value_field}
                    stateField={w.state_field}
                    valueLabel={w.value_label}
                    states={w.states}
                    rows={data.streams[w.stream] ?? []}
                    theme={theme}
                    accentHex={appAccent}
                  />
                </div>
              );
            case "line_chart":
              return (
                <TrendChartWidget
                  key={idx}
                  kind="line"
                  title={w.title}
                  xField={w.x_field}
                  series={w.series}
                  yUnit={w.y_unit}
                  rows={data.streams[w.stream] ?? []}
                  theme={theme}
                  accentHex={appAccent}
                />
              );
            case "bar_chart":
              return (
                <TrendChartWidget
                  key={idx}
                  kind="bar"
                  title={w.title}
                  xField={w.x_field}
                  series={w.series}
                  stacked={w.stacked}
                  yUnit={w.y_unit}
                  rows={data.streams[w.stream] ?? []}
                  theme={theme}
                  accentHex={appAccent}
                />
              );
            case "quadrant":
              return (
                <QuadrantWidget
                  key={idx}
                  title={w.title}
                  xField={w.x_field}
                  yField={w.y_field}
                  xLabel={w.x_label}
                  yLabel={w.y_label}
                  xMid={w.x_mid}
                  yMid={w.y_mid}
                  labels={w.labels}
                  rows={data.streams[w.stream] ?? []}
                  accentHex={appAccent}
                />
              );
            case "calendar_heatmap":
              return (
                <HeatmapWidget
                  key={idx}
                  title={w.title}
                  dayField={w.day_field}
                  valueField={w.value_field}
                  color={w.color}
                  rows={data.streams[w.stream] ?? []}
                  theme={theme}
                  accentHex={appAccent}
                />
              );
            case "table":
              return (
                <div key={idx} className="widget-span-full">
                  <TableWidget
                    title={w.title}
                    columns={w.columns}
                    rows={data.streams[w.stream] ?? []}
                  />
                </div>
              );
          }
        })}
      </div>
      )}
    </div>
  );
}
