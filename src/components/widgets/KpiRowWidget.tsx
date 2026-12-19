import type { KpiItemSpec } from "../../types";
import { formatMetricValue } from "../../utils/format";
import { resolveWidgetColor } from "./widgetPalette";

interface Props {
  title?: string | null;
  items: KpiItemSpec[];
  snapshots: Record<string, Record<string, unknown>>;
  streams: Record<string, Record<string, unknown>[]>;
  theme: "dark" | "light";
  accentHex: string;
}

export function KpiRowWidget({ title, items, snapshots, streams, theme, accentHex }: Props) {
  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      {title && <h3 style={{ margin: 0, fontSize: 14 }}>{title}</h3>}
      <div className="kpi-grid tabular">
        {items.map((item, idx) => {
          const snap = snapshots[item.stream];
          const streamRows = streams[item.stream];
          const latest = streamRows && streamRows.length > 0 ? streamRows[streamRows.length - 1] : undefined;
          const raw = snap?.[item.field] ?? latest?.[item.field];
          const value = formatMetricValue(raw, item.format, item.unit, item.labels);
          const color = resolveWidgetColor(item.color, theme, accentHex, idx);
          return (
            <div key={`${item.stream}-${item.field}-${idx}`} className="kpi">
              <label>{item.label}</label>
              <strong style={{ color: item.color ? color : undefined }}>{value}</strong>
            </div>
          );
        })}
      </div>
    </div>
  );
}
