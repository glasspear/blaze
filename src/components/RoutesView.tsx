import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowUp,
  ArrowUpLeft,
  ArrowUpRight,
  CalendarPlus,
  CornerUpLeft,
  CornerUpRight,
  Flag,
  Info,
  MapPin,
  Mountain,
  RefreshCw,
  Search,
  Trash2,
  Undo2,
  Upload,
  Waves,
} from "lucide-react";
import type {
  RouteSyncReport,
  StoredRouteDetail,
  StoredRouteSummary,
  TurnType,
} from "../types";
import { formatDistance } from "../utils/format";
import { formatCueDistance, osmStatusLabel, turnTypeLabel } from "../utils/routes";
import { RoutePreviewMap } from "./RoutePreviewMap";
import { CoursePacingPanel } from "./CoursePacingPanel";

interface Props {
  units: "km" | "mi";
  theme: "dark" | "light";
  accentHex: string;
  watchConnected: boolean;
  onScheduleRoute?: (route: StoredRouteSummary, dateIso: string) => Promise<void>;
  onPendingChanged?: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

function TurnIcon({ type }: { type: TurnType }) {
  const size = 14;
  switch (type) {
    case "slight_left":
      return <ArrowUpLeft size={size} />;
    case "left":
    case "sharp_left":
      return <CornerUpLeft size={size} />;
    case "slight_right":
      return <ArrowUpRight size={size} />;
    case "right":
    case "sharp_right":
      return <CornerUpRight size={size} />;
    case "u_turn":
      return <Undo2 size={size} />;
    case "summit":
      return <Mountain size={size} />;
    case "water":
      return <Waves size={size} />;
    case "finish":
      return <Flag size={size} />;
    case "straight":
      return <ArrowUp size={size} />;
    default:
      return <Info size={size} />;
  }
}

export function RoutesView({
  units,
  theme,
  accentHex,
  watchConnected,
  onScheduleRoute,
  onPendingChanged,
  onToast,
}: Props) {
  const [scheduleOpen, setScheduleOpen] = useState(false);
  const [scheduleDate, setScheduleDate] = useState(() => {
    const d = new Date();
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  });
  const [routes, setRoutes] = useState<StoredRouteSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<StoredRouteDetail | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [importing, setImporting] = useState(false);
  const [refreshingOsm, setRefreshingOsm] = useState(false);
  const [syncingRoutes, setSyncingRoutes] = useState(false);
  const [search, setSearch] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const onToastRef = useRef(onToast);
  onToastRef.current = onToast;

  const loadRoutes = async (preferId?: string | null) => {
    try {
      const list = await invoke<StoredRouteSummary[]>("list_routes");
      setRoutes(list);
      const target =
        preferId && list.some((r) => r.id === preferId)
          ? preferId
          : selectedId && list.some((r) => r.id === selectedId)
          ? selectedId
          : list[0]?.id ?? null;
      setSelectedId(target);
      if (!target) {
        setDetail(null);
      }
    } catch (e) {
      onToast("err", String(e));
    }
  };

  useEffect(() => {
    void loadRoutes();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!selectedId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    invoke<StoredRouteDetail>("get_route_detail", { id: selectedId })
      .then((d) => {
        if (!cancelled) setDetail(d);
      })
      .catch((e) => {
        if (!cancelled) onToastRef.current("err", String(e));
      })
      .finally(() => {
        if (!cancelled) setLoadingDetail(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedId]);

  const filteredRoutes = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return routes;
    return routes.filter(
      (r) =>
        r.name.toLowerCase().includes(q) ||
        r.source_format.toLowerCase().includes(q) ||
        r.slug.toLowerCase().includes(q)
    );
  }, [routes, search]);

  const handleImport = async () => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Routes (TCX / GPX)", extensions: ["tcx", "gpx"] }],
    });
    if (!picked || typeof picked !== "string") return;
    setImporting(true);
    try {
      const created = await invoke<StoredRouteDetail>("import_route_file", {
        path: picked,
      });
      await loadRoutes(created.summary.id);
      setDetail(created);
      onPendingChanged?.();
      const osmMsg =
        created.summary.osm_status === "cached"
          ? `${created.summary.road_segment_count} OSM roads cached.`
          : "Saved as breadcrumb-only (OSM offline or empty).";
      onToast(
        "ok",
        `Imported "${created.summary.name}" (${created.summary.cue_count} cues). ${osmMsg}`
      );
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setImporting(false);
    }
  };

  const handleRefreshOsm = async () => {
    if (!detail) return;
    setRefreshingOsm(true);
    try {
      const updated = await invoke<StoredRouteDetail>("refresh_route_osm", {
        id: detail.summary.id,
      });
      setDetail(updated);
      setRoutes((prev) =>
        prev.map((r) => (r.id === updated.summary.id ? updated.summary : r))
      );
      onPendingChanged?.();
      onToast(
        "ok",
        `Updated OSM corridor: ${updated.summary.road_segment_count} roads, ${updated.summary.cue_count} cues.`
      );
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setRefreshingOsm(false);
    }
  };

  const handleToggleSync = async (route: StoredRouteSummary, nextVal: boolean) => {
    try {
      await invoke("set_route_sync", { id: route.id, syncToWatch: nextVal });
      setRoutes((prev) =>
        prev.map((r) => (r.id === route.id ? { ...r, sync_to_watch: nextVal } : r))
      );
      setDetail((prev) =>
        prev && prev.summary.id === route.id
          ? { ...prev, summary: { ...prev.summary, sync_to_watch: nextVal } }
          : prev
      );
      onPendingChanged?.();
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await invoke("delete_route", { id });
      setConfirmDeleteId(null);
      await loadRoutes(null);
      onPendingChanged?.();
      onToast("ok", "Route deleted.");
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleSyncRoutesNow = async () => {
    setSyncingRoutes(true);
    try {
      const rep = await invoke<RouteSyncReport>("sync_routes_now");
      onPendingChanged?.();
      const summary = `Routes synced: ${rep.pushed} pushed, ${rep.unchanged} unchanged, ${rep.removed} removed.`;
      onToast(rep.warnings.length > 0 ? "err" : "ok", summary);
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setSyncingRoutes(false);
    }
  };

  const syncedCount = routes.filter((r) => r.sync_to_watch).length;

  return (
    <>
      <div className="page-header">
        <div>
          <h2>Routes</h2>
          <p>
            Import RunGo TCX or GPX courses, cache OSM road corridors, and sync{" "}
            <code>.uroute</code> files to Blaze Run.
          </p>
        </div>
        <div className="row" style={{ gap: 8, flexShrink: 0, flexWrap: "nowrap" }}>
          <span className="pill">{syncedCount} synced</span>
          <button
            type="button"
            className="btn sm"
            disabled={importing}
            onClick={() => void handleImport()}
          >
            <Upload size={13} /> {importing ? "Importing..." : "Import TCX / GPX"}
          </button>
          <button
            type="button"
            className="btn sm primary"
            disabled={!watchConnected || syncingRoutes}
            onClick={() => void handleSyncRoutesNow()}
            title={watchConnected ? "Sync enabled routes to watch" : "Connect watch first"}
          >
            <RefreshCw size={13} className={syncingRoutes ? "spin" : ""} />{" "}
            {syncingRoutes ? "Syncing..." : "Sync Routes"}
          </button>
        </div>
      </div>

      <div className="split-grid">
        <div className="list split-list-scroll">
          {routes.length > 0 && (
            <div className="search-box">
              <Search size={14} className="muted" />
              <input
                aria-label="Filter routes"
                placeholder="Search routes..."
                value={search}
                onChange={(e) => setSearch(e.target.value)}
              />
            </div>
          )}

          {routes.length === 0 && (
            <div className="card empty-state">
              <MapPin size={24} className="muted" />
              <strong>No routes saved yet</strong>
              <p className="muted">
                Import a RunGo TCX (preserves custom turn prompts) or a plain GPX route.
              </p>
              <button
                type="button"
                className="btn sm"
                disabled={importing}
                onClick={() => void handleImport()}
              >
                <Upload size={13} /> Import TCX / GPX
              </button>
            </div>
          )}

          {routes.length > 0 && filteredRoutes.length === 0 && (
            <div className="card muted">No routes match &ldquo;{search}&rdquo;.</div>
          )}

          {filteredRoutes.map((r) => (
            <div
              key={r.id}
              className={`list-item ${selectedId === r.id ? "selected" : ""}`}
              role="button"
              tabIndex={0}
              onClick={() => setSelectedId(r.id)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  setSelectedId(r.id);
                }
              }}
              style={{ cursor: "pointer" }}
            >
              <div className="row" style={{ justifyContent: "space-between", width: "100%" }}>
                <strong>{r.name}</strong>
                <div className="row" style={{ gap: 4 }}>
                  <span className="pill">{r.source_format.toUpperCase()}</span>
                  {r.has_course_points && <span className="pill accent">RunGo</span>}
                </div>
              </div>
              <span className="muted tabular">
                {formatDistance(r.distance_m, units)} · +{Math.round(r.ascent_m)} m ·{" "}
                {r.cue_count} cues
              </span>
              <div
                className="row"
                style={{ justifyContent: "space-between", width: "100%", marginTop: 4 }}
              >
                <span className="muted" style={{ fontSize: 12 }}>
                  {osmStatusLabel(r.osm_status, r.road_segment_count)}
                </span>
                <label
                  className="row"
                  style={{ gap: 5, fontSize: 12, cursor: "pointer" }}
                  onClick={(e) => e.stopPropagation()}
                >
                  <input
                    type="checkbox"
                    checked={r.sync_to_watch}
                    onChange={(e) => void handleToggleSync(r, e.target.checked)}
                  />
                  Sync
                </label>
              </div>
            </div>
          ))}
        </div>

        <div className="card split-detail-sticky">
          {loadingDetail ? (
            <p className="muted">Loading route...</p>
          ) : !detail ? (
            <p className="muted">
              Select a route to preview its OSM road corridor and turn-by-turn cues.
            </p>
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
              <div
                className="row"
                style={{ justifyContent: "space-between", alignItems: "flex-start", gap: 10 }}
              >
                <div>
                  <h3 style={{ margin: 0 }}>{detail.summary.name}</h3>
                  <span className="muted tabular">
                    {formatDistance(detail.summary.distance_m, units)} · +
                    {Math.round(detail.summary.ascent_m)} m / -
                    {Math.round(detail.summary.descent_m)} m ·{" "}
                    {osmStatusLabel(
                      detail.summary.osm_status,
                      detail.summary.road_segment_count
                    )}
                  </span>
                </div>
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  {onScheduleRoute && (
                    scheduleOpen ? (
                      <>
                        <input
                          type="date"
                          className="rb-input"
                          style={{ width: 138, padding: "4px 6px", fontSize: 12 }}
                          value={scheduleDate}
                          onChange={(e) => setScheduleDate(e.target.value)}
                        />
                        <button
                          type="button"
                          className="btn sm primary"
                          onClick={async () => {
                            await onScheduleRoute(detail.summary, scheduleDate);
                            setScheduleOpen(false);
                          }}
                        >
                          Add
                        </button>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => setScheduleOpen(false)}
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="btn sm"
                        onClick={() => setScheduleOpen(true)}
                      >
                        <CalendarPlus size={13} /> Schedule
                      </button>
                    )
                  )}
                  <button
                    type="button"
                    className="btn sm"
                    disabled={refreshingOsm}
                    onClick={() => void handleRefreshOsm()}
                  >
                    <RefreshCw size={13} className={refreshingOsm ? "spin" : ""} />{" "}
                    {refreshingOsm ? "Fetching..." : "Refresh Roads"}
                  </button>
                  {confirmDeleteId === detail.summary.id ? (
                    <>
                      <button
                        type="button"
                        className="btn sm"
                        style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                        onClick={() => void handleDelete(detail.summary.id)}
                      >
                        Confirm Delete
                      </button>
                      <button
                        type="button"
                        className="btn sm"
                        onClick={() => setConfirmDeleteId(null)}
                      >
                        Cancel
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      className="btn sm"
                      onClick={() => setConfirmDeleteId(detail.summary.id)}
                    >
                      <Trash2 size={13} /> Delete
                    </button>
                  )}
                </div>
              </div>

              <RoutePreviewMap
                points={detail.points}
                cues={detail.cues}
                roads={detail.roads}
                theme={theme}
                accentHex={accentHex}
                units={units}
              />

              <CoursePacingPanel
                detail={detail}
                units={units}
                onDetailUpdated={setDetail}
                onPendingChanged={onPendingChanged}
                onToast={onToast}
              />

              <div>
                <div className="row" style={{ justifyContent: "space-between", marginBottom: 6 }}>
                  <strong>Turn Cues ({detail.cues.length})</strong>
                  <span className="muted" style={{ fontSize: 12 }}>
                    {detail.summary.has_course_points
                      ? "Preserved from RunGo CoursePoints"
                      : "Auto-generated from route geometry & OSM roads"}
                  </span>
                </div>
                {detail.cues.length === 0 ? (
                  <p className="muted">No turn cues detected for this route.</p>
                ) : (
                  <div style={{ maxHeight: 280, overflowY: "auto" }}>
                    <table className="table">
                      <thead>
                        <tr>
                          <th>Distance</th>
                          <th>Turn</th>
                          <th>Prompt</th>
                          <th>Source</th>
                        </tr>
                      </thead>
                      <tbody>
                        {detail.cues.map((cue, idx) => (
                          <tr key={`${cue.track_idx}-${idx}`}>
                            <td className="tabular">{formatCueDistance(cue.dist_m, units)}</td>
                            <td>
                              <span className="row" style={{ gap: 5 }}>
                                <TurnIcon type={cue.turn_type} />
                                {turnTypeLabel(cue.turn_type)}
                              </span>
                            </td>
                            <td>{cue.text}</td>
                            <td>
                              <span
                                className={`pill ${cue.from_course_point ? "accent" : ""}`}
                              >
                                {cue.from_course_point ? "RunGo" : "Auto"}
                              </span>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
    </>
  );
}
