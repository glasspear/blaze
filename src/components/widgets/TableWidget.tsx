import { useMemo, useState } from "react";
import type { TableColumnSpec } from "../../types";
import { formatMetricValue } from "../../utils/format";

interface Props {
  title: string;
  columns: TableColumnSpec[];
  rows: Record<string, unknown>[];
}

export function TableWidget({ title, columns, rows }: Props) {
  const [sortField, setSortField] = useState<string>(columns[0]?.field ?? "");
  const [sortAsc, setSortAsc] = useState<boolean>(false);

  const sorted = useMemo(() => {
    const copy = [...rows];
    if (!sortField) return copy;
    copy.sort((a, b) => {
      const av = a[sortField];
      const bv = b[sortField];
      const an = typeof av === "number" ? av : Number(av);
      const bn = typeof bv === "number" ? bv : Number(bv);
      const cmp =
        Number.isFinite(an) && Number.isFinite(bn)
          ? an - bn
          : String(av ?? "").localeCompare(String(bv ?? ""));
      return sortAsc ? cmp : -cmp;
    });
    return copy.slice(0, 100);
  }, [rows, sortField, sortAsc]);

  const toggleSort = (field: string) => {
    if (field === sortField) {
      setSortAsc(!sortAsc);
    } else {
      setSortField(field);
      setSortAsc(false);
    }
  };

  return (
    <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      <div className="row" style={{ justifyContent: "space-between" }}>
        <h3 style={{ margin: 0, fontSize: 15 }}>{title}</h3>
        <span className="muted tabular">{rows.length} rows</span>
      </div>
      {sorted.length === 0 ? (
        <div className="empty-inline muted">No history rows yet.</div>
      ) : (
        <div style={{ overflowX: "auto" }}>
          <table>
            <thead>
              <tr>
                {columns.map((c) => (
                  <th key={c.field}>
                    <button
                      type="button"
                      className="th-sort-btn"
                      onClick={() => toggleSort(c.field)}
                    >
                      {c.label}
                      {sortField === c.field ? (sortAsc ? " ▲" : " ▼") : ""}
                    </button>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody className="tabular">
              {sorted.map((r, idx) => (
                <tr key={idx}>
                  {columns.map((c) => (
                    <td key={c.field}>
                      {formatMetricValue(r[c.field], c.format, c.unit, c.labels)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
