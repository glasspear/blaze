import { useEffect, useMemo, useState } from "react";
import {
  Area,
  AreaChart,
  Line,
  LineChart,
  ReferenceArea,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import { X } from "lucide-react";
import type { TrackPoint } from "../types";
import {
  buildTelemetrySamples,
  computeSliceStats,
  formatElevationShort,
  isRunningSportName,
} from "../utils/activityStats";
import { formatDistance, formatDurationMs, formatPace } from "../utils/format";

type PrimaryChartMode = "hr" | "pace" | "cadence" | "elevation";

interface ActivityChartsProps {
  trackpoints: TrackPoint[];
  sport: string;
  units: "km" | "mi";
  accentHex: string;
  sliceRange: [number, number] | null;
  onHoverIndex: (tpIndex: number | null) => void;
  onSliceRangeChange: (range: [number, number] | null) => void;
}

const TOOLTIP_STYLE = {
  background: "var(--tooltip-bg)",
  border: "1px solid var(--border)",
  borderRadius: 8,
  color: "var(--text)",
};

function readTooltipIndex(state: unknown): number | null {
  if (!state || typeof state !== "object") return null;
  const idx = (state as { activeTooltipIndex?: unknown }).activeTooltipIndex;
  return typeof idx === "number" && Number.isFinite(idx) ? idx : null;
}

export function ActivityCharts({
  trackpoints,
  sport,
  units,
  accentHex,
  sliceRange,
  onHoverIndex,
  onSliceRangeChange,
}: ActivityChartsProps) {
  const [mode, setMode] = useState<PrimaryChartMode>("hr");
  const [dragAnchor, setDragAnchor] = useState<number | null>(null);
  const [dragCurrent, setDragCurrent] = useState<number | null>(null);

  const samples = useMemo(
    () => buildTelemetrySamples(trackpoints, units, sport, 240),
    [trackpoints, units, sport]
  );

  const hasHr = useMemo(() => samples.some((s) => s.hr !== null), [samples]);
  const hasPace = useMemo(() => samples.some((s) => s.pace !== null), [samples]);
  const hasCadence = useMemo(() => samples.some((s) => s.cadence !== null), [samples]);
  const hasElevation = useMemo(() => samples.some((s) => s.altitude !== null), [samples]);

  useEffect(() => {
    setDragAnchor(null);
    setDragCurrent(null);
  }, [trackpoints]);

  useEffect(() => {
    if (mode === "hr" && !hasHr) {
      setMode(hasPace ? "pace" : hasElevation ? "elevation" : "cadence");
    } else if (mode === "pace" && !hasPace) {
      setMode(hasHr ? "hr" : hasElevation ? "elevation" : "cadence");
    } else if (mode === "cadence" && !hasCadence) {
      setMode(hasHr ? "hr" : hasPace ? "pace" : "elevation");
    } else if (mode === "elevation" && !hasElevation) {
      setMode(hasHr ? "hr" : hasPace ? "pace" : "cadence");
    }
  }, [mode, hasHr, hasPace, hasCadence, hasElevation]);

  const activeXRange = useMemo<[number, number] | null>(() => {
    if (dragAnchor !== null && dragCurrent !== null) {
      const a = samples[Math.max(0, Math.min(samples.length - 1, dragAnchor))];
      const b = samples[Math.max(0, Math.min(samples.length - 1, dragCurrent))];
      if (a && b && a.min !== b.min) {
        return [Math.min(a.min, b.min), Math.max(a.min, b.min)];
      }
    }
    if (sliceRange) {
      const lo = Math.max(0, Math.min(trackpoints.length - 1, Math.min(sliceRange[0], sliceRange[1])));
      const hi = Math.max(0, Math.min(trackpoints.length - 1, Math.max(sliceRange[0], sliceRange[1])));
      const x1 = Number((trackpoints[lo].elapsed_s / 60).toFixed(2));
      const x2 = Number((trackpoints[hi].elapsed_s / 60).toFixed(2));
      if (x2 > x1) return [x1, x2];
    }
    return null;
  }, [dragAnchor, dragCurrent, samples, sliceRange, trackpoints]);

  const sliceStats = useMemo(() => {
    if (!sliceRange) return null;
    return computeSliceStats(trackpoints, sliceRange[0], sliceRange[1], sport);
  }, [trackpoints, sliceRange, sport]);

  if (samples.length < 2 || (!hasHr && !hasPace && !hasCadence && !hasElevation)) {
    return null;
  }

  const handleMouseDown = (state: unknown) => {
    const idx = readTooltipIndex(state);
    if (idx === null || !samples[idx]) return;
    setDragAnchor(idx);
    setDragCurrent(idx);
    onHoverIndex(samples[idx].tpIndex);
  };

  const handleMouseMove = (state: unknown) => {
    const idx = readTooltipIndex(state);
    if (idx === null || !samples[idx]) return;
    onHoverIndex(samples[idx].tpIndex);
    if (dragAnchor !== null) {
      setDragCurrent(idx);
    }
  };

  const finishDrag = () => {
    if (dragAnchor !== null && dragCurrent !== null) {
      const lo = Math.min(dragAnchor, dragCurrent);
      const hi = Math.max(dragAnchor, dragCurrent);
      if (hi - lo >= 2 && samples[lo] && samples[hi]) {
        onSliceRangeChange([samples[lo].tpIndex, samples[hi].tpIndex]);
      } else if (hi === lo) {
        onSliceRangeChange(null);
      }
    }
    setDragAnchor(null);
    setDragCurrent(null);
  };

  const handleMouseLeave = () => {
    if (dragAnchor !== null) {
      finishDrag();
    }
    onHoverIndex(null);
  };

  const cadenceUnit = isRunningSportName(sport) ? "spm" : "rpm";
  const altUnit = units === "mi" ? "ft" : "m";

  const chartTitle =
    mode === "hr"
      ? "Heart Rate (bpm)"
      : mode === "pace"
      ? `Pace (min/${units})`
      : mode === "cadence"
      ? `Cadence (${cadenceUnit})`
      : `Elevation (${altUnit})`;

  const chartColor =
    mode === "hr"
      ? "#ef4444"
      : mode === "pace"
      ? accentHex
      : mode === "cadence"
      ? "#8b5cf6"
      : "#14b8a6";

  const showPairedElevation = hasElevation && mode !== "elevation";

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
        <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
          <strong style={{ fontSize: 13 }}>{chartTitle}</strong>
          <span className="chart-hint">
            Hover to inspect on map · Drag across chart to analyze an interval
          </span>
        </div>
        <div className="tabs">
          {hasHr && (
            <button
              type="button"
              className={`tab ${mode === "hr" ? "active" : ""}`}
              onClick={() => setMode("hr")}
            >
              HR
            </button>
          )}
          {hasPace && (
            <button
              type="button"
              className={`tab ${mode === "pace" ? "active" : ""}`}
              onClick={() => setMode("pace")}
            >
              Pace
            </button>
          )}
          {hasCadence && (
            <button
              type="button"
              className={`tab ${mode === "cadence" ? "active" : ""}`}
              onClick={() => setMode("cadence")}
            >
              Cadence
            </button>
          )}
          {hasElevation && (
            <button
              type="button"
              className={`tab ${mode === "elevation" ? "active" : ""}`}
              onClick={() => setMode("elevation")}
            >
              Elevation
            </button>
          )}
        </div>
      </div>

      <div
        style={{ width: "100%", height: 175, userSelect: "none", cursor: "crosshair" }}
        onMouseUp={finishDrag}
      >
        <ResponsiveContainer>
          {mode === "elevation" ? (
            <AreaChart
              data={samples}
              syncId="activity-telemetry"
              onMouseDown={handleMouseDown}
              onMouseMove={handleMouseMove}
              onMouseUp={finishDrag}
              onMouseLeave={handleMouseLeave}
            >
              <XAxis dataKey="min" stroke="var(--muted)" fontSize={11} unit="m" />
              <YAxis stroke="var(--muted)" fontSize={11} domain={["auto", "auto"]} />
              <Tooltip
                cursor={{ stroke: "var(--border-hover)", strokeDasharray: "3 3" }}
                contentStyle={TOOLTIP_STYLE}
              />
              {activeXRange && (
                <ReferenceArea
                  x1={activeXRange[0]}
                  x2={activeXRange[1]}
                  fill={accentHex}
                  fillOpacity={0.2}
                  stroke={accentHex}
                  strokeOpacity={0.65}
                />
              )}
              <Area
                type="monotone"
                dataKey="altitude"
                stroke="#14b8a6"
                fill="#14b8a6"
                fillOpacity={0.18}
                strokeWidth={2}
                name={`Elevation (${altUnit})`}
                isAnimationActive={false}
                connectNulls
              />
            </AreaChart>
          ) : (
            <LineChart
              data={samples}
              syncId="activity-telemetry"
              onMouseDown={handleMouseDown}
              onMouseMove={handleMouseMove}
              onMouseUp={finishDrag}
              onMouseLeave={handleMouseLeave}
            >
              <XAxis dataKey="min" stroke="var(--muted)" fontSize={11} unit="m" />
              <YAxis
                stroke="var(--muted)"
                fontSize={11}
                reversed={mode === "pace"}
                domain={["auto", "auto"]}
              />
              <Tooltip
                cursor={{ stroke: "var(--border-hover)", strokeDasharray: "3 3" }}
                contentStyle={TOOLTIP_STYLE}
              />
              {activeXRange && (
                <ReferenceArea
                  x1={activeXRange[0]}
                  x2={activeXRange[1]}
                  fill={accentHex}
                  fillOpacity={0.2}
                  stroke={accentHex}
                  strokeOpacity={0.65}
                />
              )}
              <Line
                type="monotone"
                dataKey={mode}
                stroke={chartColor}
                dot={false}
                strokeWidth={2}
                name={chartTitle}
                isAnimationActive={false}
                connectNulls
              />
            </LineChart>
          )}
        </ResponsiveContainer>
      </div>

      {showPairedElevation && (
        <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
          <strong style={{ fontSize: 12, color: "var(--muted)" }}>
            Elevation Profile ({altUnit})
          </strong>
          <div
            style={{ width: "100%", height: 96, userSelect: "none", cursor: "crosshair" }}
            onMouseUp={finishDrag}
          >
            <ResponsiveContainer>
              <AreaChart
                data={samples}
                syncId="activity-telemetry"
                onMouseDown={handleMouseDown}
                onMouseMove={handleMouseMove}
                onMouseUp={finishDrag}
                onMouseLeave={handleMouseLeave}
              >
                <XAxis dataKey="min" stroke="var(--muted)" fontSize={10} unit="m" />
                <YAxis
                  stroke="var(--muted)"
                  fontSize={10}
                  width={42}
                  domain={["auto", "auto"]}
                />
                <Tooltip
                  cursor={{ stroke: "var(--border-hover)", strokeDasharray: "3 3" }}
                  contentStyle={TOOLTIP_STYLE}
                />
                {activeXRange && (
                  <ReferenceArea
                    x1={activeXRange[0]}
                    x2={activeXRange[1]}
                    fill={accentHex}
                    fillOpacity={0.22}
                    stroke={accentHex}
                    strokeOpacity={0.65}
                  />
                )}
                <Area
                  type="monotone"
                  dataKey="altitude"
                  stroke="#14b8a6"
                  fill="#14b8a6"
                  fillOpacity={0.18}
                  strokeWidth={1.6}
                  name={`Elevation (${altUnit})`}
                  isAnimationActive={false}
                  connectNulls
                />
              </AreaChart>
            </ResponsiveContainer>
          </div>
        </div>
      )}

      {sliceStats && (
        <div className="slice-stats-card">
          <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
            <div className="row" style={{ gap: 8 }}>
              <strong style={{ fontSize: 12 }}>Selected Interval</strong>
              <span className="pill accent tabular">
                {formatDurationMs(sliceStats.startElapsedS * 1000)} to{" "}
                {formatDurationMs(sliceStats.endElapsedS * 1000)}
              </span>
            </div>
            <button
              type="button"
              className="btn sm"
              onClick={() => onSliceRangeChange(null)}
            >
              <X size={12} /> Clear
            </button>
          </div>
          <div className="kpi-grid tabular">
            <div className="kpi">
              <label>Distance</label>
              <strong>{formatDistance(sliceStats.distanceM, units)}</strong>
            </div>
            <div className="kpi">
              <label>Duration</label>
              <strong>{formatDurationMs(sliceStats.durationS * 1000)}</strong>
            </div>
            <div className="kpi">
              <label>Avg Pace</label>
              <strong>{formatPace(sliceStats.avgSpeedMps, units)}</strong>
            </div>
            <div className="kpi">
              <label>Avg / Max HR</label>
              <strong>
                {sliceStats.avgHr ?? "--"} / {sliceStats.maxHr ?? "--"}
              </strong>
            </div>
            <div className="kpi">
              <label>Elev + / -</label>
              <strong>
                {formatElevationShort(sliceStats.ascentM, units)} /{" "}
                {formatElevationShort(sliceStats.descentM, units)}
                {sliceStats.avgGradePct !== null ? ` (${sliceStats.avgGradePct}%)` : ""}
              </strong>
            </div>
            {sliceStats.avgCadence !== null && (
              <div className="kpi">
                <label>Avg Cadence</label>
                <strong>
                  {sliceStats.avgCadence} {sliceStats.cadenceUnit}
                </strong>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
