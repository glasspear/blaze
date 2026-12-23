import { useState } from "react";
import { Award, Mountain, Route, Trophy } from "lucide-react";
import type { PersonalRecordEntry, PersonalRecordsSummary } from "../types";
import { formatDate, formatDistance, formatDurationMs, formatPace } from "../utils/format";

const DISTANCE_SLOTS: { kind: string; label: string }[] = [
  { kind: "1k", label: "1 km" },
  { kind: "1mi", label: "1 mi" },
  { kind: "5k", label: "5K" },
  { kind: "10k", label: "10K" },
  { kind: "half", label: "Half Marathon" },
  { kind: "marathon", label: "Marathon" },
];

interface PersonalRecordsCardProps {
  records: PersonalRecordsSummary | null;
  loading?: boolean;
  units: "km" | "mi";
  compact?: boolean;
  onOpenRecord: (entry: PersonalRecordEntry) => void;
}

function formatElevation(ascentM: number, units: "km" | "mi"): string {
  if (units === "mi") {
    return `${Math.round(ascentM * 3.28084).toLocaleString()} ft`;
  }
  return `${Math.round(ascentM).toLocaleString()} m`;
}

export function PersonalRecordsCard({
  records,
  loading = false,
  units,
  compact = false,
  onOpenRecord,
}: PersonalRecordsCardProps) {
  const [scope, setScope] = useState<"all_time" | "year">("all_time");

  const board = records ? (scope === "all_time" ? records.all_time : records.current_year) : null;
  const effortMap = new Map<string, PersonalRecordEntry>();
  if (board) {
    for (const e of board.efforts) {
      effortMap.set(e.kind, e);
    }
  }

  const longest = board?.longest_run ?? null;
  const climb = board?.biggest_climb ?? null;
  const isAllTime = scope === "all_time";

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
      <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
        <div className="row" style={{ gap: 8 }}>
          {isAllTime ? (
            <Trophy size={15} className="pr-icon-gold" />
          ) : (
            <Award size={15} className="pr-icon-silver" />
          )}
          <span className="muted tabular" style={{ fontSize: 12 }}>
            {records ? `${records.scanned_count} running activities scanned` : "Best efforts"}
          </span>
        </div>
        <div className="tabs">
          <button
            type="button"
            className={`tab ${scope === "all_time" ? "active" : ""}`}
            onClick={() => setScope("all_time")}
          >
            All-Time
          </button>
          <button
            type="button"
            className={`tab ${scope === "year" ? "active" : ""}`}
            onClick={() => setScope("year")}
          >
            {records?.year ?? new Date().getFullYear()}
          </button>
        </div>
      </div>

      {loading && !records ? (
        <div className="muted" style={{ fontSize: 13 }}>
          Scanning archived runs for personal records...
        </div>
      ) : (
        <div className={`pr-grid ${compact ? "compact" : ""}`}>
          {DISTANCE_SLOTS.map(({ kind, label }) => {
            const entry = effortMap.get(kind);
            if (!entry) {
              return (
                <div key={kind} className="pr-card empty">
                  <div className="pr-card-top">
                    <span className="pr-card-label">{label}</span>
                  </div>
                  <div className="pr-card-value muted">--</div>
                  <div className="pr-card-meta muted">Not yet recorded</div>
                </div>
              );
            }
            return (
              <button
                key={kind}
                type="button"
                className={`pr-card ${isAllTime ? "all-time" : "year"}`}
                onClick={() => onOpenRecord(entry)}
                title={`Open ${entry.activity_name} and highlight this ${label} effort`}
              >
                <div className="pr-card-top">
                  <span className="pr-card-label">{label}</span>
                  {isAllTime ? (
                    <Trophy size={13} className="pr-icon-gold" />
                  ) : (
                    <Award size={13} className="pr-icon-silver" />
                  )}
                </div>
                <div className="pr-card-value tabular">
                  {formatDurationMs((entry.duration_s ?? entry.value) * 1000)}
                </div>
                <div className="pr-card-meta tabular">
                  {entry.avg_speed_mps ? formatPace(entry.avg_speed_mps, units) : "--"}
                  {entry.started_at ? ` · ${formatDate(entry.started_at)}` : ""}
                </div>
                {!compact && <div className="pr-card-name">{entry.activity_name}</div>}
              </button>
            );
          })}

          {longest ? (
            <button
              type="button"
              className={`pr-card ${isAllTime ? "all-time" : "year"}`}
              onClick={() => onOpenRecord(longest)}
              title={`Open ${longest.activity_name}`}
            >
              <div className="pr-card-top">
                <span className="pr-card-label">Longest Run</span>
                <Route size={13} className={isAllTime ? "pr-icon-gold" : "pr-icon-silver"} />
              </div>
              <div className="pr-card-value tabular">{formatDistance(longest.value, units)}</div>
              <div className="pr-card-meta tabular">
                {longest.duration_s ? formatDurationMs(longest.duration_s * 1000) : "--"}
                {longest.started_at ? ` · ${formatDate(longest.started_at)}` : ""}
              </div>
              {!compact && <div className="pr-card-name">{longest.activity_name}</div>}
            </button>
          ) : (
            <div className="pr-card empty">
              <div className="pr-card-top">
                <span className="pr-card-label">Longest Run</span>
              </div>
              <div className="pr-card-value muted">--</div>
              <div className="pr-card-meta muted">Not yet recorded</div>
            </div>
          )}

          {climb ? (
            <button
              type="button"
              className={`pr-card ${isAllTime ? "all-time" : "year"}`}
              onClick={() => onOpenRecord(climb)}
              title={`Open ${climb.activity_name}`}
            >
              <div className="pr-card-top">
                <span className="pr-card-label">Biggest Climb</span>
                <Mountain size={13} className={isAllTime ? "pr-icon-gold" : "pr-icon-silver"} />
              </div>
              <div className="pr-card-value tabular">{formatElevation(climb.value, units)}</div>
              <div className="pr-card-meta tabular">
                {climb.distance_m ? formatDistance(climb.distance_m, units) : "--"}
                {climb.started_at ? ` · ${formatDate(climb.started_at)}` : ""}
              </div>
              {!compact && <div className="pr-card-name">{climb.activity_name}</div>}
            </button>
          ) : (
            <div className="pr-card empty">
              <div className="pr-card-top">
                <span className="pr-card-label">Biggest Climb</span>
              </div>
              <div className="pr-card-value muted">--</div>
              <div className="pr-card-meta muted">Not yet recorded</div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
