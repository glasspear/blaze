import {
  CartesianGrid,
  ReferenceLine,
  ResponsiveContainer,
  Scatter,
  ScatterChart,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import type { QuadrantLabelsSpec } from "../../types";

interface Props {
  title: string;
  xField: string;
  yField: string;
  xLabel: string;
  yLabel: string;
  xMid: number;
  yMid: number;
  labels?: QuadrantLabelsSpec | null;
  rows: Record<string, unknown>[];
  accentHex: string;
}

export function QuadrantWidget({
  title,
  xField,
  yField,
  xLabel,
  yLabel,
  xMid,
  yMid,
  labels,
  rows,
  accentHex,
}: Props) {
  const points = rows
    .map((r, idx) => {
      const x = Number(r[xField]);
      const y = Number(r[yField]);
      if (!Number.isFinite(x) || !Number.isFinite(y)) return null;
      return {
        x,
        y,
        day: typeof r.day === "string" ? r.day : `#${idx + 1}`,
      };
    })
    .filter((p): p is { x: number; y: number; day: string } => p !== null);

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <h3 style={{ margin: 0, fontSize: 15 }}>{title}</h3>
      {points.length === 0 ? (
        <div className="empty-inline muted">Not enough records to plot quadrant trajectory.</div>
      ) : (
        <div style={{ position: "relative", width: "100%", height: 240 }}>
          {labels && (
            <>
              <span className="quad-label tl">{labels.top_left}</span>
              <span className="quad-label tr">{labels.top_right}</span>
              <span className="quad-label bl">{labels.bottom_left}</span>
              <span className="quad-label br">{labels.bottom_right}</span>
            </>
          )}
          <ResponsiveContainer>
            <ScatterChart margin={{ top: 18, right: 18, bottom: 18, left: 6 }}>
              <CartesianGrid stroke="var(--border)" strokeDasharray="3 3" />
              <XAxis
                type="number"
                dataKey="x"
                name={xLabel}
                domain={[0, 100]}
                stroke="var(--muted)"
                fontSize={11}
              />
              <YAxis
                type="number"
                dataKey="y"
                name={yLabel}
                domain={[0, 100]}
                stroke="var(--muted)"
                fontSize={11}
                width={38}
              />
              <ReferenceLine x={xMid} stroke="var(--border-hover)" strokeDasharray="4 4" />
              <ReferenceLine y={yMid} stroke="var(--border-hover)" strokeDasharray="4 4" />
              <Tooltip
                cursor={{ stroke: "var(--border-hover)", strokeDasharray: "3 3" }}
                contentStyle={{
                  background: "var(--tooltip-bg)",
                  border: "1px solid var(--border)",
                  borderRadius: 8,
                  color: "var(--text)",
                }}
                itemStyle={{ color: "var(--text)", fontSize: 12 }}
                labelStyle={{ color: "var(--muted)", fontSize: 11 }}
              />
              <Scatter name={title} data={points} fill={accentHex} />
            </ScatterChart>
          </ResponsiveContainer>
        </div>
      )}
    </div>
  );
}
