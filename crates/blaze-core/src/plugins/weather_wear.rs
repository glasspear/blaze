//! Weather & "What to Wear on My Run" plugin (#52).
//!
//! Ported from `glasspear/weewx-frostline` (`frostline/wear.html.tmpl` and
//! `frostline/data/current.json.tmpl`) with selectable weather sources:
//! - Open-Meteo (free, no API key — Now + 7-day hourly forecast)
//! - Local WeeWX / Frostline `current.json` URL (live backyard obs)
//! - Hybrid (Local station for Now + Open-Meteo for future hourly slots)

use std::time::Duration;

use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{BlazeError, Result};
use crate::plugins::{PluginManifest, PluginSettingField};

pub const WEATHER_WEAR_PLUGIN_ID: &str = "weather-wear";

pub fn weather_wear_manifest() -> PluginManifest {
    PluginManifest {
        schema_version: 1,
        id: WEATHER_WEAR_PLUGIN_ID.into(),
        name: "Weather & Run Kit".into(),
        version: "0.1.0".into(),
        description:
            "Live conditions, 7-day hourly forecast, and 'What to Wear on My Run' guidance (Open-Meteo or local weather station JSON)."
                .into(),
        runtime: "builtin".into(),
        entrypoint: vec![],
        capabilities: vec!["dashboard".into()],
        file_extensions: vec![],
        settings: vec![
            PluginSettingField {
                id: "source".into(),
                label: "Weather Source".into(),
                field_type: "string".into(),
                default: Some(Value::String("open_meteo".into())),
                secret: false,
            },
            PluginSettingField {
                id: "station_url".into(),
                label: "Local Weather Station JSON URL".into(),
                field_type: "string".into(),
                default: Some(Value::String(String::new())),
                secret: false,
            },
        ],
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherPluginConfig {
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default, alias = "frostline_url")]
    pub station_url: String,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub thermal_offset_c: f64,
    #[serde(default)]
    pub effort_offset_c: f64,
}

fn default_source() -> String {
    "open_meteo".into()
}

impl Default for WeatherPluginConfig {
    fn default() -> Self {
        Self {
            source: default_source(),
            station_url: String::new(),
            lat: None,
            lon: None,
            thermal_offset_c: 0.0,
            effort_offset_c: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherSlot {
    pub time_iso: String,
    pub label: String,
    pub temp_c: f64,
    pub feels_c: f64,
    pub wind_kmh: f64,
    pub gust_kmh: Option<f64>,
    pub humidity_pct: Option<f64>,
    pub precip_mm: Option<f64>,
    pub precip_prob_pct: Option<f64>,
    pub uv_index: Option<f64>,
    pub weather_code: Option<i32>,
    pub condition: String,
    pub is_day: bool,
    pub is_sunny: bool,
    pub is_raining: bool,
    pub is_snowing: bool,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutfitItem {
    pub kind: String,
    pub slot: String,
    pub item: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunningOutfit {
    pub run_feel_c: f64,
    pub items: Vec<OutfitItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeatherForecastPayload {
    pub source_label: String,
    pub location_label: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub fetched_at: String,
    pub current: WeatherSlot,
    pub hourly: Vec<WeatherSlot>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn wmo_condition(code: i32) -> (&'static str, bool, bool, bool) {
    match code {
        0 => ("Clear", true, false, false),
        1 => ("Mostly clear", true, false, false),
        2 => ("Partly cloudy", true, false, false),
        3 => ("Overcast", false, false, false),
        45 | 48 => ("Fog", false, false, false),
        51 | 53 | 55 => ("Drizzle", false, true, false),
        56 | 57 => ("Freezing drizzle", false, true, true),
        61 | 63 | 65 => ("Rain", false, true, false),
        66 | 67 => ("Freezing rain", false, true, true),
        71 | 73 | 75 | 77 => ("Snow", false, false, true),
        80..=82 => ("Showers", false, true, false),
        85 | 86 => ("Snow showers", false, false, true),
        95 | 96 | 99 => ("Thunderstorm", false, true, false),
        _ => ("Cloudy", false, false, false),
    }
}

fn temp_to_c(val: f64, unit_type: &str) -> f64 {
    let u = unit_type.to_ascii_lowercase();
    if u.contains("fahrenheit") || u == "f" || u.contains("degree_f") {
        (val - 32.0) * 5.0 / 9.0
    } else {
        val
    }
}

fn wind_to_kmh(val: f64, unit_type: &str) -> f64 {
    let u = unit_type.to_ascii_lowercase();
    if u.contains("mph") || u.contains("mile_per_hour") {
        val * 1.60934
    } else if u.contains("knot") || u == "kn" || u == "kt" {
        val * 1.852
    } else if u.contains("meter_per_second") || u == "ms" || u == "m/s" {
        val * 3.6
    } else {
        val
    }
}

fn rain_to_mm(val: f64, unit_type: &str) -> f64 {
    let u = unit_type.to_ascii_lowercase();
    if u.contains("inch") || u == "in" {
        val * 25.4
    } else if u.contains("cm") {
        val * 10.0
    } else {
        val
    }
}

pub type FrostlineReading = (WeatherSlot, Option<(f64, f64)>, Option<String>);

/// Parse a `weewx-frostline` `data/current.json` payload into a normalized `WeatherSlot`.
pub fn parse_frostline_current_json(bytes: &[u8]) -> Result<FrostlineReading> {
    let v: Value = serde_json::from_slice(bytes)?;
    let cur = v
        .get("current")
        .ok_or_else(|| BlazeError::InvalidPath("Station JSON missing 'current' object".into()))?;
    let units = v.get("units");

    let temp_unit = units
        .and_then(|u| u.get("outTemp"))
        .and_then(|t| t.get("type").or_else(|| t.get("label")))
        .and_then(Value::as_str)
        .unwrap_or("degree_C");
    let wind_unit = units
        .and_then(|u| u.get("windSpeed"))
        .and_then(|t| t.get("type").or_else(|| t.get("label")))
        .and_then(Value::as_str)
        .unwrap_or("km_per_hour");
    let rr_unit = units
        .and_then(|u| u.get("rainRate"))
        .and_then(|t| t.get("type").or_else(|| t.get("label")))
        .and_then(Value::as_str)
        .unwrap_or("mm_per_hour");

    let raw_temp = cur
        .get("outTemp")
        .and_then(Value::as_f64)
        .ok_or_else(|| BlazeError::InvalidPath("Station JSON missing 'current.outTemp'".into()))?;
    let raw_feels = cur
        .get("feelsLike")
        .and_then(Value::as_f64)
        .unwrap_or(raw_temp);
    let raw_wind = cur.get("windSpeed").and_then(Value::as_f64).unwrap_or(0.0);
    let raw_gust = cur.get("windGust").and_then(Value::as_f64);
    let raw_rr = cur.get("rainRate").and_then(Value::as_f64).unwrap_or(0.0);

    let temp_c = temp_to_c(raw_temp, temp_unit);
    let feels_c = temp_to_c(raw_feels, temp_unit);
    let wind_kmh = wind_to_kmh(raw_wind, wind_unit);
    let gust_kmh = raw_gust.map(|g| wind_to_kmh(g, wind_unit));
    let precip_mm = rain_to_mm(raw_rr, rr_unit);
    let humidity_pct = cur.get("outHumidity").and_then(Value::as_f64);

    let is_precip = precip_mm > 0.1;
    let is_snowing = is_precip && temp_c <= 1.0;
    let is_raining = is_precip && !is_snowing;
    let condition = if is_snowing {
        "Snow (local)"
    } else if is_raining {
        "Rain (local)"
    } else {
        "Local station"
    };

    let station = v.get("station");
    let lat = station.and_then(|s| s.get("lat")).and_then(Value::as_f64);
    let lon = station.and_then(|s| s.get("lon")).and_then(Value::as_f64);
    let coords = match (lat, lon) {
        (Some(la), Some(lo)) if la.abs() > 0.001 || lo.abs() > 0.001 => Some((la, lo)),
        _ => None,
    };
    let loc_name = station
        .and_then(|s| s.get("location").or_else(|| s.get("code")))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned);

    let hour_now = Local::now()
        .format("%H")
        .to_string()
        .parse::<u32>()
        .unwrap_or(12);
    let is_day = (6..20).contains(&hour_now);

    let slot = WeatherSlot {
        time_iso: Utc::now().to_rfc3339(),
        label: "Now".into(),
        temp_c,
        feels_c,
        wind_kmh,
        gust_kmh,
        humidity_pct,
        precip_mm: Some(precip_mm),
        precip_prob_pct: if is_precip { Some(100.0) } else { None },
        uv_index: None,
        weather_code: None,
        condition: condition.into(),
        is_day,
        is_sunny: is_day && !is_precip,
        is_raining,
        is_snowing,
        source: "local_station".into(),
    };

    Ok((slot, coords, loc_name))
}

/// Parse an Open-Meteo `forecast` JSON payload into current + 7-day hourly `WeatherSlot`s.
pub fn parse_open_meteo_json(bytes: &[u8]) -> Result<(WeatherSlot, Vec<WeatherSlot>)> {
    let v: Value = serde_json::from_slice(bytes)?;
    let cur = v
        .get("current")
        .ok_or_else(|| BlazeError::InvalidPath("Open-Meteo response missing 'current'".into()))?;

    let c_temp = cur
        .get("temperature_2m")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let c_feels = cur
        .get("apparent_temperature")
        .and_then(Value::as_f64)
        .unwrap_or(c_temp);
    let c_wind = cur
        .get("wind_speed_10m")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let c_gust = cur.get("wind_gusts_10m").and_then(Value::as_f64);
    let c_hum = cur.get("relative_humidity_2m").and_then(Value::as_f64);
    let c_precip = cur.get("precipitation").and_then(Value::as_f64);
    let c_code = cur.get("weather_code").and_then(Value::as_i64).unwrap_or(0) as i32;
    let c_is_day = cur.get("is_day").and_then(Value::as_i64).unwrap_or(1) != 0;
    let (c_cond, c_sun, c_rain, c_snow) = wmo_condition(c_code);
    let c_time = cur
        .get("time")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let current = WeatherSlot {
        time_iso: c_time,
        label: "Now".into(),
        temp_c: c_temp,
        feels_c: c_feels,
        wind_kmh: c_wind,
        gust_kmh: c_gust,
        humidity_pct: c_hum,
        precip_mm: c_precip,
        precip_prob_pct: None,
        uv_index: None,
        weather_code: Some(c_code),
        condition: c_cond.into(),
        is_day: c_is_day,
        is_sunny: c_sun && c_is_day,
        is_raining: c_rain || c_precip.unwrap_or(0.0) > 0.2,
        is_snowing: c_snow,
        source: "open_meteo".into(),
    };

    let mut hourly = Vec::new();
    if let Some(h) = v.get("hourly") {
        let times = h.get("time").and_then(Value::as_array);
        let temps = h.get("temperature_2m").and_then(Value::as_array);
        let feels = h.get("apparent_temperature").and_then(Value::as_array);
        let winds = h.get("wind_speed_10m").and_then(Value::as_array);
        let gusts = h.get("wind_gusts_10m").and_then(Value::as_array);
        let hums = h.get("relative_humidity_2m").and_then(Value::as_array);
        let precips = h.get("precipitation").and_then(Value::as_array);
        let probs = h.get("precipitation_probability").and_then(Value::as_array);
        let uvs = h.get("uv_index").and_then(Value::as_array);
        let codes = h.get("weather_code").and_then(Value::as_array);
        let is_days = h.get("is_day").and_then(Value::as_array);

        if let (Some(ts), Some(tm)) = (times, temps) {
            let n = ts.len().min(tm.len());
            for i in 0..n {
                let Some(iso) = ts[i].as_str() else {
                    continue;
                };
                let temp_c = tm[i].as_f64().unwrap_or(0.0);
                let feels_c = feels
                    .and_then(|a| a.get(i))
                    .and_then(Value::as_f64)
                    .unwrap_or(temp_c);
                let wind_kmh = winds
                    .and_then(|a| a.get(i))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let gust_kmh = gusts.and_then(|a| a.get(i)).and_then(Value::as_f64);
                let humidity_pct = hums.and_then(|a| a.get(i)).and_then(Value::as_f64);
                let precip_mm = precips.and_then(|a| a.get(i)).and_then(Value::as_f64);
                let precip_prob_pct = probs.and_then(|a| a.get(i)).and_then(Value::as_f64);
                let uv_index = uvs.and_then(|a| a.get(i)).and_then(Value::as_f64);
                let code = codes
                    .and_then(|a| a.get(i))
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32;
                let is_day = is_days
                    .and_then(|a| a.get(i))
                    .and_then(Value::as_i64)
                    .unwrap_or(1)
                    != 0;
                let (cond, sun, rain, snow) = wmo_condition(code);
                let label = iso.split('T').nth(1).unwrap_or(iso).to_string();

                hourly.push(WeatherSlot {
                    time_iso: iso.to_string(),
                    label,
                    temp_c,
                    feels_c,
                    wind_kmh,
                    gust_kmh,
                    humidity_pct,
                    precip_mm,
                    precip_prob_pct,
                    uv_index,
                    weather_code: Some(code),
                    condition: cond.into(),
                    is_day,
                    is_sunny: sun && is_day,
                    is_raining: rain || precip_mm.unwrap_or(0.0) > 0.2,
                    is_snowing: snow,
                    source: "open_meteo".into(),
                });
            }
        }
    }

    Ok((current, hourly))
}

fn validate_http_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Ok(trimmed.to_string())
    } else {
        Err(BlazeError::InvalidPath(
            "Station URL must start with http:// or https://".into(),
        ))
    }
}

/// Fetch live & 7-day hourly forecast according to the plugin config.
pub async fn fetch_weather_forecast(
    config: &WeatherPluginConfig,
) -> Result<WeatherForecastPayload> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| BlazeError::InvalidPath(format!("HTTP client error: {e}")))?;

    let mut warnings: Vec<String> = Vec::new();
    let mut lat = config.lat;
    let mut lon = config.lon;
    let mut location_label = match (lat, lon) {
        (Some(la), Some(lo)) => format!("{la:.3}, {lo:.3}"),
        _ => "Unknown location".into(),
    };

    let is_local_only = config.source == "local_station" || config.source == "frostline";
    let want_local = is_local_only || config.source == "hybrid";
    let want_open_meteo = config.source == "open_meteo" || config.source == "hybrid";

    let mut local_slot: Option<WeatherSlot> = None;
    if want_local && !config.station_url.trim().is_empty() {
        let url = validate_http_url(&config.station_url)?;
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let bytes = resp.bytes().await.map_err(|e| {
                    BlazeError::InvalidPath(format!("Local station read error: {e}"))
                })?;
                match parse_frostline_current_json(&bytes) {
                    Ok((slot, coords, loc_name)) => {
                        if lat.is_none() || lon.is_none() {
                            if let Some((sla, slo)) = coords {
                                lat = Some(sla);
                                lon = Some(slo);
                            }
                        }
                        if let Some(name) = loc_name {
                            location_label = name;
                        }
                        local_slot = Some(slot);
                    }
                    Err(e) => warnings.push(format!("Local station parse warning: {e}")),
                }
            }
            Ok(resp) => warnings.push(format!("Local station HTTP {}", resp.status())),
            Err(e) => warnings.push(format!("Local station unreachable: {e}")),
        }
    }

    if is_local_only {
        let cur = local_slot.ok_or_else(|| {
            BlazeError::InvalidPath(
                warnings
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Set a local weather station JSON URL first.".into()),
            )
        })?;
        return Ok(WeatherForecastPayload {
            source_label: "Local Weather Station".into(),
            location_label,
            lat,
            lon,
            fetched_at: Utc::now().to_rfc3339(),
            current: cur,
            hourly: vec![],
            warnings,
        });
    }

    if want_open_meteo {
        let (la, lo) = match (lat, lon) {
            (Some(a), Some(b)) => (a, b),
            _ => {
                return Err(BlazeError::InvalidPath(
                    "Set latitude/longitude (or record a GPS run) to fetch Open-Meteo forecasts."
                        .into(),
                ));
            }
        };
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={la:.5}&longitude={lo:.5}&current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,precipitation,weather_code,wind_speed_10m,wind_gusts_10m&hourly=temperature_2m,relative_humidity_2m,apparent_temperature,precipitation_probability,precipitation,weather_code,wind_speed_10m,wind_gusts_10m,uv_index,is_day&timezone=auto&forecast_days=7"
        );
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| BlazeError::InvalidPath(format!("Open-Meteo request failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(BlazeError::InvalidPath(format!(
                "Open-Meteo HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| BlazeError::InvalidPath(format!("Open-Meteo read error: {e}")))?;
        let (om_cur, hourly) = parse_open_meteo_json(&bytes)?;

        let (current, source_label) = match local_slot {
            Some(ls) => (ls, "Hybrid (Local Now + Open-Meteo)".into()),
            None => (om_cur, "Open-Meteo".into()),
        };

        return Ok(WeatherForecastPayload {
            source_label,
            location_label,
            lat: Some(la),
            lon: Some(lo),
            fetched_at: Utc::now().to_rfc3339(),
            current,
            hourly,
            warnings,
        });
    }

    Err(BlazeError::InvalidPath(
        "Invalid weather source configured.".into(),
    ))
}

/// Port of `weewx-frostline`'s `buildRunningOutfit` layering model.
pub fn build_running_outfit(
    slot: &WeatherSlot,
    thermal_offset_c: f64,
    effort_offset_c: f64,
) -> RunningOutfit {
    let sun_bonus = if slot.is_sunny && slot.is_day {
        1.5
    } else {
        0.0
    };
    let wind_penalty = if slot.wind_kmh >= 25.0 { -1.5 } else { 0.0 };
    let rain_penalty = if slot.is_raining { -1.5 } else { 0.0 };
    let run_feel_c = slot.feels_c + 10.0 + sun_bonus + wind_penalty + rain_penalty
        - thermal_offset_c
        + effort_offset_c;

    let mut items = Vec::with_capacity(5);

    // Head & Ears
    let (head_item, head_note) = if run_feel_c <= 2.0 {
        (
            "Thermal Running Beanie + Buff",
            "Protect ears and warm inhaled air on frigid miles.",
        )
    } else if run_feel_c <= 10.0 {
        (
            "Fleece Ear Warmer or Thin Beanie",
            "Ears chill even after your core warms up.",
        )
    } else if slot.is_raining {
        (
            "Brimmed Running Cap",
            "Keeps rain off your eyes and glasses.",
        )
    } else if slot.is_sunny && slot.is_day {
        (
            "Running Cap / Visor + Sunglasses",
            "Sweatband and glare protection.",
        )
    } else {
        (
            "Bare Head (or Light Sweatband)",
            "Maximum heat dissipation once moving.",
        )
    };
    items.push(OutfitItem {
        kind: "head".into(),
        slot: "Head & Ears".into(),
        item: head_item.into(),
        note: head_note.into(),
    });

    // Torso
    let (torso_item, torso_note) = if run_feel_c <= 1.0 {
        (
            "Merino Base + Thermal Half-Zip + Wind Shell",
            "Three technical layers to block sub-zero wind chill.",
        )
    } else if run_feel_c <= 10.0 {
        if slot.is_raining {
            (
                "Long-Sleeve Tech Shirt + Waterproof Shell",
                "Start slightly chilly so you don't overheat.",
            )
        } else {
            (
                "Thermal Long-Sleeve + Wind Vest or Jacket",
                "Start slightly chilly for the first 5 minutes.",
            )
        }
    } else if run_feel_c <= 18.0 {
        if slot.is_raining {
            (
                "Short-Sleeve Tee + Water-Resistant Shell",
                "Blocks rain without trapping too much heat.",
            )
        } else {
            (
                "Long-Sleeve Technical Running Shirt",
                "Roll sleeves up once you warm up.",
            )
        }
    } else if run_feel_c <= 25.0 {
        (
            "Short-Sleeve Technical T-Shirt",
            "Classic moisture-wicking tee.",
        )
    } else {
        (
            "Running Singlet / Ultralight Tank",
            "Prioritize airflow and sweat evaporation.",
        )
    };
    items.push(OutfitItem {
        kind: "torso".into(),
        slot: "Torso".into(),
        item: torso_item.into(),
        note: torso_note.into(),
    });

    // Bottoms
    let (bot_item, bot_note) = if run_feel_c <= 3.0 {
        (
            "Thermal Brushed Tights (Wind-Block Front)",
            "Keeps hamstrings and knees warm against cold wind.",
        )
    } else if run_feel_c <= 13.0 {
        (
            "Full-Length Running Tights",
            "Snug technical tights for crisp air.",
        )
    } else if run_feel_c <= 17.0 {
        (
            "Running Shorts or Half-Tights",
            "Transition zone; legs generate heat fast.",
        )
    } else if run_feel_c <= 26.0 {
        ("5\"-7\" Running Shorts", "Sweet-spot shorts weather.")
    } else {
        (
            "Split Shorts / Ultralight 3\"-5\"",
            "Maximum ventilation for warm miles.",
        )
    };
    items.push(OutfitItem {
        kind: "bottoms".into(),
        slot: "Bottoms".into(),
        item: bot_item.into(),
        note: bot_note.into(),
    });

    // Hands
    let (hand_item, hand_note) = if run_feel_c <= 5.0 {
        (
            "Thermal Windproof Gloves or Mittens",
            "Fingers are the last to warm up.",
        )
    } else if run_feel_c <= 14.0 {
        ("Lightweight Liner Gloves", "Easy to tuck away mid-run.")
    } else {
        ("No Gloves Needed", "Hands stay comfortable from the start.")
    };
    items.push(OutfitItem {
        kind: "hands".into(),
        slot: "Hands".into(),
        item: hand_item.into(),
        note: hand_note.into(),
    });

    // Feet & Visibility
    let (foot_item, foot_note) = if slot.is_snowing || slot.feels_c <= -3.0 {
        (
            "Trail / Gore-Tex Shoes + Merino Socks",
            if !slot.is_day {
                "Add reflective vest and headlamp for dark winter roads."
            } else {
                "Watch for black ice on shaded shoulders."
            },
        )
    } else if slot.is_raining {
        (
            "Grippy Road Shoes + Wool/Synthetic Socks",
            "Avoid cotton socks that blister when wet.",
        )
    } else {
        (
            "Standard Road Trainers + Light Tech Socks",
            if !slot.is_day {
                "Wear high-vis gear or a clip light after sunset."
            } else {
                "Great footing on dry pavement."
            },
        )
    };
    items.push(OutfitItem {
        kind: "footwear".into(),
        slot: "Feet & Visibility".into(),
        item: foot_item.into(),
        note: foot_note.into(),
    });

    RunningOutfit { run_feel_c, items }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frostline_imperial_and_normalizes_to_metric() {
        let sample = br#"{
            "station": { "location": "Backyard", "lat": 45.13, "lon": -64.52 },
            "units": {
                "outTemp": { "type": "degree_F", "label": "F" },
                "windSpeed": { "type": "mile_per_hour", "label": "mph" },
                "rainRate": { "type": "inch_per_hour", "label": "in/h" }
            },
            "current": {
                "outTemp": 32.0,
                "feelsLike": 23.0,
                "windSpeed": 10.0,
                "windGust": 15.0,
                "outHumidity": 70.0,
                "rainRate": 0.1
            }
        }"#;

        let (slot, coords, loc) = parse_frostline_current_json(sample).unwrap();
        assert!((slot.temp_c - 0.0).abs() < 0.05);
        assert!((slot.feels_c - (-5.0)).abs() < 0.05);
        assert!((slot.wind_kmh - 16.09).abs() < 0.2);
        assert!(slot.is_snowing);
        assert_eq!(coords, Some((45.13, -64.52)));
        assert_eq!(loc.as_deref(), Some("Backyard"));
    }

    #[test]
    fn parses_open_meteo_current_and_hourly() {
        let sample = br#"{
            "current": {
                "time": "2026-12-26T09:00",
                "temperature_2m": -2.0,
                "apparent_temperature": -6.0,
                "relative_humidity_2m": 65,
                "is_day": 1,
                "precipitation": 0.0,
                "weather_code": 2,
                "wind_speed_10m": 18.0
            },
            "hourly": {
                "time": ["2026-12-26T09:00", "2026-12-26T10:00"],
                "temperature_2m": [-2.0, 0.5],
                "apparent_temperature": [-6.0, -3.0],
                "relative_humidity_2m": [65, 60],
                "precipitation_probability": [10, 40],
                "precipitation": [0.0, 0.4],
                "weather_code": [2, 61],
                "wind_speed_10m": [18.0, 22.0],
                "uv_index": [1.0, 1.5],
                "is_day": [1, 1]
            }
        }"#;

        let (cur, hourly) = parse_open_meteo_json(sample).unwrap();
        assert_eq!(cur.condition, "Partly cloudy");
        assert!(cur.is_sunny);
        assert_eq!(hourly.len(), 2);
        assert!(hourly[1].is_raining);
        assert_eq!(hourly[1].precip_prob_pct, Some(40.0));
    }

    #[test]
    fn running_outfit_scales_from_freezing_to_hot() {
        let cold = WeatherSlot {
            time_iso: "".into(),
            label: "Now".into(),
            temp_c: -8.0,
            feels_c: -14.0,
            wind_kmh: 30.0,
            gust_kmh: Some(45.0),
            humidity_pct: Some(55.0),
            precip_mm: Some(0.0),
            precip_prob_pct: Some(0.0),
            uv_index: Some(0.0),
            weather_code: Some(3),
            condition: "Overcast".into(),
            is_day: false,
            is_sunny: false,
            is_raining: false,
            is_snowing: false,
            source: "open_meteo".into(),
        };
        let cold_kit = build_running_outfit(&cold, 0.0, 0.0);
        assert_eq!(cold_kit.items.len(), 5);
        assert!(cold_kit.items[0].item.contains("Beanie"));
        assert!(cold_kit.items[4].note.contains("headlamp"));

        let hot = WeatherSlot {
            temp_c: 26.0,
            feels_c: 27.0,
            wind_kmh: 6.0,
            is_day: true,
            is_sunny: true,
            ..cold
        };
        let hot_kit = build_running_outfit(&hot, 0.0, 0.0);
        assert!(hot_kit.items[1].item.contains("Singlet"));
        assert!(hot_kit.items[3].item.contains("No Gloves"));
    }
}
