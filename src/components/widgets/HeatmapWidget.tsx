import { useMemo } from "react";
import { resolveWidgetColor } from "./widgetPalette";

interface Props {
  title: string;
  dayField: string;
  valueField: string;
  color?: string | null;
  rows: Record<string, unknown>[];
  theme: "dark" | "light";
  accentHex: string;
}

export function HeatmapWidget({
  title,
  dayField,
  valueField,
  color,
  rows,
  theme,
  accentHex,
}: Props) {
  const { items, maxVal } = useMemo(() => {
    const parsed = rows
      .map((r) => ({
        day: typeof r[dayField] === "string" ? String(r[dayField]) : "",
        value: Number(r[valueField]),
      }))
      .filter((x) => x.day && Number.isFinite(x.value));
    const max = parsed.reduce((acc, x) => Math.max(acc, x.value), 1);
    return { items: parsed.slice(-90), maxVal: max };
  }, [rows, dayField, valueField]);

  const fillHex = resolveWidgetColor(color, theme, accentHex, 0);

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <h3 style={{ margin: 0, fontSize: 15 }}>{title}</h3>
      {items.length === 0 ? (
        <div className="empty-inline muted">No daily records archived yet.</div>
      ) : (
        <div className="heatmap-grid" aria-label={title}>
          {items.map((item) => {
            const opacity = Math.max(0.18, Math.min(1, item.value / maxVal));
            return (
              <div
                key={item.day}
                className="heatmap-cell"
                style={{ background: fillHex, opacity }}
                title={`${item.day}: ${item.value}`}
              />
            );
          })}
        </div>
      )}
    </div>
  );
}
