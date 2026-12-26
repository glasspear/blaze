import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  CloudRain,
  CloudSun,
  Compass,
  Droplets,
  Footprints,
  Hand,
  MapPin,
  RefreshCw,
  Settings2,
  Shirt,
  Sun,
  Thermometer,
  Wind,
} from "lucide-react";
import type { PluginState, WeatherForecastPayload, WeatherSlot } from "../types";
import {
  buildRunningOutfit,
  formatHourLabel,
  formatTemp,
  formatWind,
  groupHourlyByDay,
} from "../utils/weatherWear";

interface WeatherWearViewProps {
  units: "km" | "mi";
  plugin: PluginState;
  onPluginUpdated: () => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

type WeatherSource = "open_meteo" | "local_station" | "hybrid";

function slotIcon(kind: string) {
  switch (kind) {
    case "head":
      return <Sun size={16} />;
    case "torso":
      return <Shirt size={16} />;
    case "bottoms":
      return <Compass size={16} />;
    case "hands":
      return <Hand size={16} />;
    default:
      return <Footprints size={16} />;
  }
}

export function WeatherWearView({
  units,
  plugin,
  onPluginUpdated,
  onToast,
}: WeatherWearViewProps) {
  const initialCfg = plugin.config ?? {};
  const [source, setSource] = useState<WeatherSource>(
    initialCfg.source === "local_station" || initialCfg.source === "frostline"
      ? "local_station"
      : initialCfg.source === "hybrid"
      ? "hybrid"
      : "open_meteo"
  );
  const [stationUrl, setStationUrl] = useState<string>(
    typeof initialCfg.station_url === "string"
      ? initialCfg.station_url
      : typeof initialCfg.frostline_url === "string"
      ? initialCfg.frostline_url
      : ""
  );
  const [latStr, setLatStr] = useState<string>(
    typeof initialCfg.lat === "number" ? String(initialCfg.lat) : ""
  );
  const [lonStr, setLonStr] = useState<string>(
    typeof initialCfg.lon === "number" ? String(initialCfg.lon) : ""
  );
  const [thermalOffsetC, setThermalOffsetC] = useState<number>(
    typeof initialCfg.thermal_offset_c === "number" ? initialCfg.thermal_offset_c : 0
  );
  const [effortOffsetC, setEffortOffsetC] = useState<number>(
    typeof initialCfg.effort_offset_c === "number" ? initialCfg.effort_offset_c : 0
  );

  const [configOpen, setConfigOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [forecast, setForecast] = useState<WeatherForecastPayload | null>(null);
  const [selectedDayIdx, setSelectedDayIdx] = useState<number | "now">("now");
  const [selectedTimeIso, setSelectedTimeIso] = useState<string | null>(null);

  const buildConfigObj = (overrides?: Partial<Record<string, unknown>>) => {
    const la = latStr.trim() ? Number(latStr.trim()) : null;
    const lo = lonStr.trim() ? Number(lonStr.trim()) : null;
    return {
      source,
      station_url: stationUrl.trim(),
      lat: la !== null && Number.isFinite(la) ? la : null,
      lon: lo !== null && Number.isFinite(lo) ? lo : null,
      thermal_offset_c: thermalOffsetC,
      effort_offset_c: effortOffsetC,
      ...overrides,
    };
  };

  const loadForecast = async (cfgOverride?: Record<string, unknown>) => {
    setLoading(true);
    setErrorMsg(null);
    try {
      const data = await invoke<WeatherForecastPayload>("fetch_weather_forecast", {
        configOverride: cfgOverride ?? buildConfigObj(),
      });
      setForecast(data);
    } catch (e) {
      const msg = String(e);
      setErrorMsg(msg);
      setForecast(null);
    } finally {
      setLoading(false);
    }
  };

  const persistConfig = async (nextCfg: Record<string, unknown>, refetch = false) => {
    try {
      await invoke("save_plugin_config", {
        pluginId: plugin.manifest.id,
        enabled: plugin.enabled,
        config: nextCfg,
      });
      onPluginUpdated();
      if (refetch) {
        await loadForecast(nextCfg);
      }
    } catch (e) {
      onToast("err", String(e));
    }
  };

  useEffect(() => {
    void loadForecast();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const dayGroups = useMemo(
    () => (forecast?.hourly ? groupHourlyByDay(forecast.hourly) : []),
    [forecast]
  );

  const activeDaySlots = useMemo(() => {
    if (selectedDayIdx === "now" || !dayGroups[selectedDayIdx]) return [];
    return dayGroups[selectedDayIdx].slots;
  }, [dayGroups, selectedDayIdx]);

  const activeSlot: WeatherSlot | null = useMemo(() => {
    if (!forecast) return null;
    if (selectedDayIdx === "now") return forecast.current;
    if (selectedTimeIso) {
      const found = forecast.hourly.find((s) => s.time_iso === selectedTimeIso);
      if (found) return found;
    }
    return activeDaySlots[0] ?? forecast.current;
  }, [forecast, selectedDayIdx, selectedTimeIso, activeDaySlots]);

  const outfit = useMemo(
    () => (activeSlot ? buildRunningOutfit(activeSlot, thermalOffsetC, effortOffsetC) : null),
    [activeSlot, thermalOffsetC, effortOffsetC]
  );

  const handleUseLatestGps = async () => {
    try {
      const coords = await invoke<[number, number] | null>("detect_home_coordinates");
      if (!coords) {
        onToast("err", "No GPS activities found yet.");
        return;
      }
      setLatStr(coords[0].toFixed(4));
      setLonStr(coords[1].toFixed(4));
      onToast("ok", `Detected ${coords[0].toFixed(3)}, ${coords[1].toFixed(3)} from latest run.`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
      <div className="page-header">
        <div>
          <h2>Run Weather</h2>
          <p>
            Live conditions, hourly forecast, and clothing picks for your run.
          </p>
        </div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          {forecast && <span className="pill accent">{forecast.source_label}</span>}
          <button
            type="button"
            className="btn sm"
            onClick={() => setConfigOpen((v) => !v)}
          >
            <Settings2 size={13} /> Source
          </button>
          <button
            type="button"
            className="btn sm primary"
            disabled={loading}
            onClick={() => void loadForecast()}
          >
            <RefreshCw size={13} className={loading ? "spin" : ""} /> Refresh
          </button>
        </div>
      </div>

      {configOpen && (
        <div className="card ww-config-card">
          <div className="ww-config-grid">
            <label className="field">
              <span>Weather Source</span>
              <select
                className="inline-input"
                value={source}
                onChange={(e) => setSource(e.target.value as WeatherSource)}
              >
                <option value="open_meteo">Open-Meteo (Free 7-day forecast)</option>
                <option value="local_station">Local Weather Station JSON (Now only)</option>
                <option value="hybrid">Hybrid (Local Now + Open-Meteo Hourly)</option>
              </select>
            </label>

            {(source === "local_station" || source === "hybrid") && (
              <label className="field">
                <span>Local Station JSON URL</span>
                <input
                  type="text"
                  className="inline-input"
                  placeholder="http://weather.local/data/current.json"
                  value={stationUrl}
                  onChange={(e) => setStationUrl(e.target.value)}
                />
              </label>
            )}

            <label className="field">
              <span>Latitude</span>
              <input
                type="text"
                className="inline-input"
                placeholder="Auto from latest run"
                value={latStr}
                onChange={(e) => setLatStr(e.target.value)}
              />
            </label>

            <label className="field">
              <span>Longitude</span>
              <input
                type="text"
                className="inline-input"
                placeholder="Auto from latest run"
                value={lonStr}
                onChange={(e) => setLonStr(e.target.value)}
              />
            </label>
          </div>
          <div className="row between" style={{ gap: 8, flexWrap: "wrap" }}>
            <button type="button" className="btn sm" onClick={() => void handleUseLatestGps()}>
              <MapPin size={13} /> Use Latest Run Location
            </button>
            <div className="row" style={{ gap: 6 }}>
              <button type="button" className="btn sm" onClick={() => setConfigOpen(false)}>
                Close
              </button>
              <button
                type="button"
                className="btn sm primary"
                disabled={loading}
                onClick={async () => {
                  await persistConfig(buildConfigObj(), true);
                  setConfigOpen(false);
                }}
              >
                Save & Refresh
              </button>
            </div>
          </div>
        </div>
      )}

      {forecast?.warnings?.length ? (
        <div
          className="card"
          style={{
            padding: "8px 12px",
            borderColor: "rgba(245, 158, 11, 0.45)",
            background: "rgba(245, 158, 11, 0.1)",
            fontSize: 12.5,
          }}
        >
          {forecast.warnings.join(" · ")}
        </div>
      ) : null}

      {errorMsg && (
        <div className="card empty-state" style={{ padding: 24 }}>
          <CloudSun size={24} className="muted" />
          <strong>Could not load weather</strong>
          <p className="muted" style={{ maxWidth: 460 }}>
            {errorMsg}
          </p>
          <button type="button" className="btn sm" onClick={() => setConfigOpen(true)}>
            <Settings2 size={13} /> Configure Source
          </button>
        </div>
      )}

      {forecast && activeSlot && outfit && (
        <>
          {/* Time selector: Now + Day pills + Hourly strip */}
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
              <button
                type="button"
                className={`tab ${selectedDayIdx === "now" ? "active" : ""}`}
                onClick={() => {
                  setSelectedDayIdx("now");
                  setSelectedTimeIso(null);
                }}
              >
                Now
              </button>
              {dayGroups.map((dg, idx) => (
                <button
                  key={dg.dayIso}
                  type="button"
                  className={`tab ${selectedDayIdx === idx ? "active" : ""}`}
                  onClick={() => {
                    setSelectedDayIdx(idx);
                    const noon = dg.slots.find((s) => s.time_iso.includes("T12:")) ?? dg.slots[0];
                    setSelectedTimeIso(noon?.time_iso ?? null);
                  }}
                >
                  {dg.label}
                </button>
              ))}
            </div>

            {selectedDayIdx !== "now" && activeDaySlots.length > 0 && (
              <div className="ww-hourly-strip">
                {activeDaySlots.map((slot) => {
                  const selected = activeSlot.time_iso === slot.time_iso;
                  return (
                    <button
                      key={slot.time_iso}
                      type="button"
                      className={`ww-hour-pill ${selected ? "selected" : ""}`}
                      onClick={() => setSelectedTimeIso(slot.time_iso)}
                    >
                      <span className="ww-hour-time">{formatHourLabel(slot.time_iso)}</span>
                      <strong className="tabular">{formatTemp(slot.temp_c, units)}</strong>
                      <span className="muted tabular" style={{ fontSize: 10.5 }}>
                        {slot.precip_prob_pct != null && slot.precip_prob_pct > 0
                          ? `${Math.round(slot.precip_prob_pct)}%`
                          : formatWind(slot.wind_kmh, units)}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* Conditions KPIs & Runner Offset Controls */}
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="row between" style={{ flexWrap: "wrap", gap: 8 }}>
              <div className="row" style={{ gap: 8 }}>
                <CloudSun size={18} />
                <div>
                  <strong style={{ fontSize: 15 }}>
                    {activeSlot.condition} · {forecast.location_label}
                  </strong>
                  <div className="muted" style={{ fontSize: 12 }}>
                    {selectedDayIdx === "now"
                      ? `Live (${activeSlot.source === "local_station" || activeSlot.source === "frostline" ? "Local station" : "Open-Meteo"})`
                      : activeSlot.time_iso.replace("T", " ")}
                  </div>
                </div>
              </div>
              <div className="row" style={{ gap: 12, flexWrap: "wrap" }}>
                <div className="row" style={{ gap: 4 }}>
                  <span className="muted" style={{ fontSize: 11.5 }}>Warmth</span>
                  <div className="rb-mode-toggle">
                    {[
                      { label: "Cold", val: 3 },
                      { label: "Neutral", val: 0 },
                      { label: "Warm", val: -3 },
                    ].map((opt) => (
                      <button
                        key={opt.label}
                        type="button"
                        className={thermalOffsetC === opt.val ? "active" : ""}
                        onClick={() => {
                          setThermalOffsetC(opt.val);
                          void persistConfig(buildConfigObj({ thermal_offset_c: opt.val }));
                        }}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>
                <div className="row" style={{ gap: 4 }}>
                  <span className="muted" style={{ fontSize: 11.5 }}>Effort</span>
                  <div className="rb-mode-toggle">
                    {[
                      { label: "Easy", val: 0 },
                      { label: "Long", val: -1 },
                      { label: "Tempo", val: 2 },
                      { label: "Race", val: 4 },
                    ].map((opt) => (
                      <button
                        key={opt.label}
                        type="button"
                        className={effortOffsetC === opt.val ? "active" : ""}
                        onClick={() => {
                          setEffortOffsetC(opt.val);
                          void persistConfig(buildConfigObj({ effort_offset_c: opt.val }));
                        }}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            </div>

            <div className="kpi-grid tabular">
              <div className="kpi">
                <label>Temp / Feels Like</label>
                <strong>
                  {formatTemp(activeSlot.temp_c, units)} / {formatTemp(activeSlot.feels_c, units)}
                </strong>
              </div>
              <div className="kpi">
                <label>
                  <Thermometer size={11} style={{ verticalAlign: -1, marginRight: 3 }} />
                  Run Feel
                </label>
                <strong>{formatTemp(outfit.run_feel_c, units)}</strong>
              </div>
              <div className="kpi">
                <label>
                  <Wind size={11} style={{ verticalAlign: -1, marginRight: 3 }} />
                  Wind
                </label>
                <strong>
                  {formatWind(activeSlot.wind_kmh, units)}
                  {activeSlot.gust_kmh ? ` (${formatWind(activeSlot.gust_kmh, units)})` : ""}
                </strong>
              </div>
              <div className="kpi">
                <label>
                  {activeSlot.precip_prob_pct != null ? (
                    <CloudRain size={11} style={{ verticalAlign: -1, marginRight: 3 }} />
                  ) : (
                    <Droplets size={11} style={{ verticalAlign: -1, marginRight: 3 }} />
                  )}
                  {activeSlot.precip_prob_pct != null ? "Precip Chance" : "Humidity"}
                </label>
                <strong>
                  {activeSlot.precip_prob_pct != null
                    ? `${Math.round(activeSlot.precip_prob_pct)}%`
                    : activeSlot.humidity_pct != null
                    ? `${Math.round(activeSlot.humidity_pct)}%`
                    : "--"}
                </strong>
              </div>
            </div>
          </div>

          {/* What to Wear 5-Slot Kit Grid */}
          <div className="card" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="row between">
              <strong style={{ fontSize: 14 }}>What to Wear on My Run</strong>
              <span className="muted" style={{ fontSize: 11.5 }}>
                {activeSlot.is_day ? "Daylight" : "Dark / Low light"}
              </span>
            </div>
            <div className="ww-kit-grid">
              {outfit.items.map((item) => (
                <div key={item.slot} className="ww-kit-card">
                  <div className="ww-kit-icon">{slotIcon(item.kind)}</div>
                  <div style={{ minWidth: 0 }}>
                    <div className="muted" style={{ fontSize: 11, fontWeight: 600 }}>
                      {item.slot}
                    </div>
                    <div style={{ fontSize: 13.5, fontWeight: 600, marginTop: 1 }}>
                      {item.item}
                    </div>
                    <div className="muted" style={{ fontSize: 12, marginTop: 2 }}>
                      {item.note}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          </div>
        </>
      )}
    </div>
  );
}
