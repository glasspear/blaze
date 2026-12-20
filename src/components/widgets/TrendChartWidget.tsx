import {
  Bar,
  BarChart,
  CartesianGrid,
  Legend,
  Line,
  LineChart,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import type { SeriesSpec } from "../../types";
import { formatShortDay, resolveWidgetColor } from "./widgetPalette";

interface Props {
  kind: "line" | "bar";
  title: string;
  xField: string;
  series: SeriesSpec[];
  stacked?: boolean;
  yUnit?: string | null;
  rows: Record<string, unknown>[];
  theme: "dark" | "light";
  accentHex: string;
}

export function TrendChartWidget({
  kind,
  title,
  xField,
  series,
  stacked,
  yUnit,
  rows,
  theme,
  accentHex,
}: Props) {
  const barCursorFill =
    theme === "light" ? "rgba(15, 23, 42, 0.06)" : "rgba(255, 255, 255, 0.06)";
  const lineCursorStroke =
    theme === "light" ? "rgba(15, 23, 42, 0.22)" : "rgba(255, 255, 255, 0.22)";

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <h3 style={{ margin: 0, fontSize: 15 }}>{title}</h3>
        {yUnit && <span className="muted">{yUnit}</span>}
      </div>
      {rows.length === 0 ? (
        <div className="empty-inline muted">No data in this date range yet.</div>
      ) : (
        <div style={{ width: "100%", height: 244 }}>
          <ResponsiveContainer>
            {kind === "line" ? (
              <LineChart data={rows} margin={{ top: 8, right: 12, bottom: 4, left: 0 }}>
                <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
                <XAxis
                  dataKey={xField}
                  tickFormatter={formatShortDay}
                  stroke="var(--muted)"
                  fontSize={11}
                />
                <YAxis stroke="var(--muted)" fontSize={11} width={44} />
                <Tooltip
                  cursor={{ stroke: lineCursorStroke, strokeDasharray: "3 3" }}
                  contentStyle={{
                    background: "var(--tooltip-bg)",
                    border: "1px solid var(--border)",
                    borderRadius: 8,
                    color: "var(--text)",
                  }}
                />
                <Legend height={28} wrapperStyle={{ fontSize: 12, paddingTop: 6 }} />
                {series.map((s, idx) => (
                  <Line
                    key={s.field}
                    type="monotone"
                    dataKey={s.field}
                    name={s.label}
                    stroke={resolveWidgetColor(s.color, theme, accentHex, idx)}
                    strokeWidth={2}
                    strokeDasharray={s.dashed ? "5 4" : undefined}
                    dot={rows.length <= 24 ? { r: 2.5 } : false}
                    connectNulls
                  />
                ))}
              </LineChart>
            ) : (
              <BarChart data={rows} margin={{ top: 8, right: 12, bottom: 4, left: 0 }}>
                <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" vertical={false} />
                <XAxis
                  dataKey={xField}
                  tickFormatter={formatShortDay}
                  stroke="var(--muted)"
                  fontSize={11}
                />
                <YAxis stroke="var(--muted)" fontSize={11} width={44} />
                <Tooltip
                  cursor={{ fill: barCursorFill, radius: 6 }}
                  contentStyle={{
                    background: "var(--tooltip-bg)",
                    border: "1px solid var(--border)",
                    borderRadius: 8,
                    color: "var(--text)",
                  }}
                />
                <Legend height={28} wrapperStyle={{ fontSize: 12, paddingTop: 6 }} />
                {series.map((s, idx) => (
                  <Bar
                    key={s.field}
                    dataKey={s.field}
                    name={s.label}
                    stackId={stacked ? "stack" : undefined}
                    fill={resolveWidgetColor(s.color, theme, accentHex, idx)}
                    radius={stacked ? [0, 0, 0, 0] : [4, 4, 0, 0]}
                    maxBarSize={42}
                  />
                ))}
              </BarChart>
            )}
          </ResponsiveContainer>
        </div>
      )}
    </div>
  );
}
