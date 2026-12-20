import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import type { StateStyleSpec } from "../../types";
import { resolveWidgetColor } from "./widgetPalette";

interface Props {
  title: string;
  tsField: string;
  valueField: string;
  stateField: string;
  valueLabel?: string | null;
  states: StateStyleSpec[];
  rows: Record<string, unknown>[];
  theme: "dark" | "light";
  accentHex: string;
}

function dayFromEpochSec(ts: number): string {
  const d = new Date(ts * 1000);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

function timeFromEpochSec(ts: number): string {
  const d = new Date(ts * 1000);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

export function StateStripWidget({
  title,
  tsField,
  valueField,
  stateField,
  valueLabel,
  states,
  rows,
  theme,
  accentHex,
}: Props) {
  const { days, byDay } = useMemo(() => {
    const map = new Map<string, Record<string, unknown>[]>();
    for (const r of rows) {
      const ts = Number(r[tsField]);
      if (!Number.isFinite(ts) || ts <= 0) continue;
      const day = dayFromEpochSec(ts);
      const bucket = map.get(day) ?? [];
      bucket.push(r);
      map.set(day, bucket);
    }
    const sortedDays = Array.from(map.keys()).sort();
    return { days: sortedDays, byDay: map };
  }, [rows, tsField]);

  const [selectedDay, setSelectedDay] = useState<string | null>(null);
  const activeDay =
    selectedDay && days.includes(selectedDay) ? selectedDay : days[days.length - 1] ?? null;
  const activeIdx = activeDay ? days.indexOf(activeDay) : -1;

  const stateMap = useMemo(() => {
    const m = new Map<number, { label: string; color: string }>();
    states.forEach((s, idx) => {
      m.set(s.value, {
        label: s.label,
        color: resolveWidgetColor(s.color, theme, accentHex, idx),
      });
    });
    return m;
  }, [states, theme, accentHex]);

  const chartPoints = useMemo(() => {
    if (!activeDay) return [];
    const list = byDay.get(activeDay) ?? [];
    return list
      .map((r) => {
        const ts = Number(r[tsField]);
        const val = Number(r[valueField]);
        const st = Number(r[stateField]);
        return {
          ts,
          time: timeFromEpochSec(ts),
          value: Number.isFinite(val) ? val : null,
          state: Number.isFinite(st) ? st : 0,
        };
      })
      .sort((a, b) => a.ts - b.ts);
  }, [activeDay, byDay, tsField, valueField, stateField]);

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <h3 style={{ margin: 0, fontSize: 15 }}>{title}</h3>
        {days.length > 0 && (
          <div className="row" style={{ gap: 4 }}>
            <button
              className="btn sm"
              aria-label="Previous day"
              disabled={activeIdx <= 0}
              onClick={() => setSelectedDay(days[activeIdx - 1])}
            >
              <ChevronLeft size={14} />
            </button>
            <span className="pill tabular">{activeDay}</span>
            <button
              className="btn sm"
              aria-label="Next day"
              disabled={activeIdx < 0 || activeIdx >= days.length - 1}
              onClick={() => setSelectedDay(days[activeIdx + 1])}
            >
              <ChevronRight size={14} />
            </button>
          </div>
        )}
      </div>

      {chartPoints.length === 0 ? (
        <div className="empty-inline muted">No intraday samples archived yet.</div>
      ) : (
        <>
          <div style={{ width: "100%", height: 190 }}>
            <ResponsiveContainer>
              <AreaChart data={chartPoints}>
                <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
                <XAxis dataKey="time" stroke="var(--muted)" fontSize={11} />
                <YAxis stroke="var(--muted)" fontSize={11} width={40} />
                <Tooltip
                  cursor={{ stroke: "var(--border-hover)", strokeDasharray: "3 3" }}
                  contentStyle={{
                    background: "var(--tooltip-bg)",
                    border: "1px solid var(--border)",
                    borderRadius: 8,
                    color: "var(--text)",
                  }}
                />
                <Area
                  type="monotone"
                  dataKey="value"
                  name={valueLabel ?? valueField}
                  stroke={accentHex}
                  fill={accentHex}
                  fillOpacity={0.18}
                  strokeWidth={2}
                />
              </AreaChart>
            </ResponsiveContainer>
          </div>

          <div className="state-strip-bar" aria-label="Intraday state timeline">
            {chartPoints.map((pt, i) => {
              const info = stateMap.get(pt.state) ?? {
                label: `State ${pt.state}`,
                color: "var(--muted)",
              };
              return (
                <div
                  key={`${pt.ts}-${i}`}
                  className="state-strip-cell"
                  style={{ background: info.color }}
                  title={`${pt.time} — ${info.label}${pt.value !== null ? ` (${pt.value})` : ""}`}
                />
              );
            })}
          </div>

          {states.length > 0 && (
            <div className="row" style={{ gap: 12 }}>
              {states.map((s, idx) => (
                <span key={s.value} className="row muted" style={{ gap: 5, fontSize: 11.5 }}>
                  <span
                    className="swatch-dot"
                    style={{
                      width: 9,
                      height: 9,
                      background: resolveWidgetColor(s.color, theme, accentHex, idx),
                    }}
                  />
                  {s.label}
                </span>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}
