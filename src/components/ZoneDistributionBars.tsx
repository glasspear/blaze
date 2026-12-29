import type { TrainingZones } from "../types";
import {
  computeIntensitySplit,
  formatHrZoneRange,
  formatPaceZoneRange,
  formatZoneDuration,
  ZONE_META,
} from "../utils/zones";

interface ZoneDistributionBarsProps {
  mode: "hr" | "pace";
  seconds: number[];
  zones: TrainingZones;
  units: "km" | "mi";
  showIntensitySplit?: boolean;
  emptyMessage?: string;
}

export function ZoneDistributionBars({
  mode,
  seconds,
  zones,
  units,
  showIntensitySplit = false,
  emptyMessage = "No zone samples available for this selection.",
}: ZoneDistributionBarsProps) {
  const total = seconds.reduce((acc, v) => acc + Math.max(0, v), 0);
  if (total <= 0) {
    return (
      <p className="muted" style={{ margin: 0 }}>
        {emptyMessage}
      </p>
    );
  }

  const split = showIntensitySplit ? computeIntensitySplit(seconds) : null;

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
      {split && (
        <div className="intensity-split-wrap">
          <div className="intensity-split-bar" aria-label="Easy, Moderate, Hard intensity balance">
            {split.easyPct > 0 && (
              <div className="intensity-seg easy" style={{ width: `${split.easyPct}%` }} />
            )}
            {split.moderatePct > 0 && (
              <div className="intensity-seg moderate" style={{ width: `${split.moderatePct}%` }} />
            )}
            {split.hardPct > 0 && (
              <div className="intensity-seg hard" style={{ width: `${split.hardPct}%` }} />
            )}
          </div>
          <div className="row tabular" style={{ gap: 12, fontSize: 12 }}>
            <span className="intensity-legend-item">
              <span className="intensity-dot easy" />
              Easy (Z1 to Z2) <strong>{split.easyPct}%</strong>
            </span>
            <span className="intensity-legend-item">
              <span className="intensity-dot moderate" />
              Moderate (Z3) <strong>{split.moderatePct}%</strong>
            </span>
            <span className="intensity-legend-item">
              <span className="intensity-dot hard" />
              Hard (Z4 to Z5) <strong>{split.hardPct}%</strong>
            </span>
          </div>
        </div>
      )}

      <div className="zone-rows tabular">
        {ZONE_META.map((meta, idx) => {
          const sec = Math.max(0, seconds[idx] ?? 0);
          const pct = (sec / total) * 100;
          const rangeLabel =
            mode === "hr"
              ? formatHrZoneRange(idx, zones.hr_zones)
              : formatPaceZoneRange(idx, zones.pace_zones_sec_per_km, units);

          return (
            <div key={meta.key} className="zone-row">
              <span className={`zone-badge ${meta.key}`}>{meta.badge}</span>
              <div className="zone-meta">
                <strong>{meta.label}</strong>
                <span className="muted">{rangeLabel}</span>
              </div>
              <div className="zone-bar-track">
                <div
                  className={`zone-bar-fill ${meta.key}`}
                  style={{ width: `${Math.min(100, pct).toFixed(1)}%` }}
                />
              </div>
              <span className="zone-dur">{formatZoneDuration(sec)}</span>
              <span className="zone-pct muted">{Math.round(pct)}%</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
