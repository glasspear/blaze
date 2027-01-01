//! Configurable Blaze Sundial watch face (`/Apps/SharedData/face.json`).
//!
//! Uses explicit error handling throughout (no panicking unwraps).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::archive::ArchiveStore;
use crate::error::{BlazeError, Result};
use crate::transport::WatchTransport;

pub const WATCH_FACE_WATCH_PATH: &str = "/Apps/SharedData/face.json";
pub const MAX_FACE_JSON_BYTES: usize = 2048;

pub const ALLOWED_STYLES: &[&str] = &["sundial", "peak", "minimal", "trail", "analog"];
pub const ALLOWED_ACCENTS: &[&str] = &["amber", "teal", "cyan", "green", "red", "white"];
pub const ALLOWED_SLOTS: &[&str] = &[
    "none",
    "date",
    "steps",
    "active_min",
    "hr",
    "battery",
    "day_progress",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFaceSlots {
    pub top: String,
    pub left: String,
    pub right: String,
    pub bottom: String,
    pub sub: String,
}

impl Default for WatchFaceSlots {
    fn default() -> Self {
        Self {
            top: "date".into(),
            left: "steps".into(),
            right: "battery".into(),
            bottom: "hr".into(),
            sub: "active_min".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFaceConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub style: String,
    pub light_theme: bool,
    #[serde(default)]
    pub solar_palette: bool,
    #[serde(default)]
    pub auto_theme: bool,
    #[serde(default = "default_true")]
    pub peak_icons: bool,
    pub accent: String,
    pub show_step_arc: bool,
    pub show_activity_arc: bool,
    pub hr_enabled: bool,
    pub cuckoo_chime: bool,
    pub cuckoo_vibrate: bool,
    pub cuckoo_start_hour: u8,
    pub cuckoo_end_hour: u8,
    #[serde(default)]
    pub slots: WatchFaceSlots,
}

fn default_schema_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

pub fn default_watch_face_config() -> WatchFaceConfig {
    WatchFaceConfig {
        schema_version: 1,
        style: "sundial".into(),
        light_theme: false,
        solar_palette: false,
        auto_theme: false,
        peak_icons: true,
        accent: "amber".into(),
        show_step_arc: true,
        show_activity_arc: true,
        hr_enabled: true,
        cuckoo_chime: false,
        cuckoo_vibrate: false,
        cuckoo_start_hour: 8,
        cuckoo_end_hour: 21,
        slots: WatchFaceSlots::default(),
    }
}

fn normalize_enum(val: &str, allowed: &[&str], fallback: &str) -> String {
    let lower = val.trim().to_ascii_lowercase();
    if allowed.iter().any(|&a| a == lower) {
        lower
    } else {
        fallback.to_string()
    }
}

pub fn normalize_watch_face_config(input: &WatchFaceConfig) -> WatchFaceConfig {
    WatchFaceConfig {
        schema_version: 1,
        style: normalize_enum(&input.style, ALLOWED_STYLES, "sundial"),
        light_theme: input.light_theme,
        solar_palette: input.solar_palette,
        auto_theme: input.auto_theme,
        peak_icons: input.peak_icons,
        accent: normalize_enum(&input.accent, ALLOWED_ACCENTS, "amber"),
        show_step_arc: input.show_step_arc,
        show_activity_arc: input.show_activity_arc,
        hr_enabled: input.hr_enabled,
        cuckoo_chime: input.cuckoo_chime,
        cuckoo_vibrate: input.cuckoo_vibrate,
        cuckoo_start_hour: input.cuckoo_start_hour.min(23),
        cuckoo_end_hour: input.cuckoo_end_hour.min(23),
        slots: WatchFaceSlots {
            top: normalize_enum(&input.slots.top, ALLOWED_SLOTS, "date"),
            left: normalize_enum(&input.slots.left, ALLOWED_SLOTS, "steps"),
            right: normalize_enum(&input.slots.right, ALLOWED_SLOTS, "battery"),
            bottom: normalize_enum(&input.slots.bottom, ALLOWED_SLOTS, "hr"),
            sub: normalize_enum(&input.slots.sub, ALLOWED_SLOTS, "active_min"),
        },
    }
}

pub fn serialize_face_json(cfg: &WatchFaceConfig) -> Result<String> {
    let norm = normalize_watch_face_config(cfg);
    let json = serde_json::to_string_pretty(&norm)?;
    if json.len() > MAX_FACE_JSON_BYTES {
        return Err(BlazeError::Command(format!(
            "face.json exceeds watch limit ({} > {MAX_FACE_JSON_BYTES} bytes)",
            json.len()
        )));
    }
    Ok(json)
}

pub fn serialize_app_config_json(cfg: &WatchFaceConfig) -> Result<String> {
    let norm = normalize_watch_face_config(cfg);
    let envelope = serde_json::json!({
        "schema": 1,
        "values": {
            "faceStyle": norm.style,
            "lightTheme": norm.light_theme,
            "solarPalette": norm.solar_palette,
            "autoTheme": norm.auto_theme,
            "peakIcons": norm.peak_icons,
            "cuckooChime": norm.cuckoo_chime,
            "cuckooStartHour": norm.cuckoo_start_hour,
            "cuckooEndHour": norm.cuckoo_end_hour,
        }
    });
    Ok(serde_json::to_string_pretty(&envelope)?)
}

pub fn watch_face_config_hash(cfg: &WatchFaceConfig) -> String {
    let norm = normalize_watch_face_config(cfg);
    let payload = serde_json::to_string(&norm).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(payload.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn sync_watch_face_to_watch(
    store: &ArchiveStore,
    transport: &dyn WatchTransport,
) -> Result<bool> {
    let Some(cfg) = store.get_watch_face_config()? else {
        return Ok(false);
    };
    let json = serialize_face_json(&cfg)?;
    let hash = watch_face_config_hash(&cfg);
    let face_bytes = json.as_bytes();
    let face_len = face_bytes.len() as u64;
    let face_crc = crc32fast::hash(face_bytes);
    if transport.digest_crc32(WATCH_FACE_WATCH_PATH).ok() != Some((face_len, face_crc)) {
        transport.write_file(WATCH_FACE_WATCH_PATH, face_bytes)?;
    }

    // Mirror shared keys into app_config.json inside Sundial's sandbox folder so
    // phone preferences and desktop syncs stay in sync without timestamp guessing.
    if let Ok(entries) = transport.list_dir("/Apps") {
        let app_cfg_json = serialize_app_config_json(&cfg)?;
        let app_cfg_bytes = app_cfg_json.as_bytes();
        let app_cfg_len = app_cfg_bytes.len() as u64;
        let app_cfg_crc = crc32fast::hash(app_cfg_bytes);
        for entry in entries {
            if !entry.is_dir {
                continue;
            }
            if entry.name.eq_ignore_ascii_case("496A28ADB1C8A978")
                || entry.name.eq_ignore_ascii_case("BlazeSundial")
            {
                let target = format!("/Apps/{}/app_config.json", entry.name);
                if transport.digest_crc32(&target).ok() != Some((app_cfg_len, app_cfg_crc)) {
                    let _ = transport.write_file(&target, app_cfg_bytes);
                }
            }
        }
    }

    let label = format!("Blaze Sundial ({})", cfg.style);
    store.set_watch_sync_checkpoint("watch_face", "face.json", &hash, &label)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_serializes_within_limit_and_roundtrips() {
        let cfg = default_watch_face_config();
        let Ok(json) = serialize_face_json(&cfg) else {
            panic!("default face.json failed to serialize");
        };
        assert!(json.len() <= MAX_FACE_JSON_BYTES);
        let Ok(parsed) = serde_json::from_str::<WatchFaceConfig>(&json) else {
            panic!("default face.json failed to deserialize");
        };
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn normalizes_unknown_fields_and_clamps_hours() {
        let dirty = WatchFaceConfig {
            schema_version: 9,
            style: "UNKNOWN".into(),
            light_theme: true,
            solar_palette: true,
            auto_theme: false,
            peak_icons: false,
            accent: "purple".into(),
            show_step_arc: false,
            show_activity_arc: true,
            hr_enabled: false,
            cuckoo_chime: true,
            cuckoo_vibrate: true,
            cuckoo_start_hour: 99,
            cuckoo_end_hour: 42,
            slots: WatchFaceSlots {
                top: "BAD".into(),
                left: "STEPS".into(),
                right: "battery".into(),
                bottom: "hr".into(),
                sub: "weird".into(),
            },
        };
        let norm = normalize_watch_face_config(&dirty);
        assert_eq!(norm.schema_version, 1);
        assert_eq!(norm.style, "sundial");
        assert_eq!(norm.accent, "amber");
        assert_eq!(norm.cuckoo_start_hour, 23);
        assert_eq!(norm.cuckoo_end_hour, 23);
        assert_eq!(norm.slots.top, "date");
        assert_eq!(norm.slots.left, "steps");
        assert_eq!(norm.slots.sub, "active_min");
    }

    #[test]
    fn hash_is_stable_across_normalization() {
        let a = default_watch_face_config();
        let mut b = a.clone();
        b.style = "SUNDIAL".into();
        b.accent = "AMBER".into();
        assert_eq!(watch_face_config_hash(&a), watch_face_config_hash(&b));
    }

    #[test]
    fn accepts_peak_style_and_solar_flags() {
        let mut cfg = default_watch_face_config();
        cfg.style = "PEAK".into();
        cfg.solar_palette = true;
        cfg.auto_theme = true;
        cfg.peak_icons = false;
        let norm = normalize_watch_face_config(&cfg);
        assert_eq!(norm.style, "peak");
        assert!(norm.solar_palette);
        assert!(norm.auto_theme);
        assert!(!norm.peak_icons);
    }

    #[test]
    fn serializes_app_config_envelope_with_all_shared_keys() {
        let mut cfg = default_watch_face_config();
        cfg.style = "peak".into();
        cfg.solar_palette = true;
        let Ok(json) = serialize_app_config_json(&cfg) else {
            panic!("app_config.json failed to serialize");
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&json) else {
            panic!("app_config.json failed to parse");
        };
        assert_eq!(val["schema"], 1);
        let values = &val["values"];
        assert_eq!(values["faceStyle"], "peak");
        assert_eq!(values["lightTheme"], false);
        assert_eq!(values["solarPalette"], true);
        assert_eq!(values["autoTheme"], false);
        assert_eq!(values["peakIcons"], true);
        assert_eq!(values["cuckooChime"], false);
        assert_eq!(values["cuckooStartHour"], 8);
        assert_eq!(values["cuckooEndHour"], 21);
    }
}
