//! Configurable Blaze Run data screen profiles (`/Apps/SharedData/run_profiles.json`).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::archive::ArchiveStore;
use crate::error::{BlazeError, Result};
use crate::transport::WatchTransport;

pub const RUN_PROFILES_WATCH_PATH: &str = "/Apps/SharedData/run_profiles.json";
pub const MAX_PROFILES: usize = 6;
pub const MAX_SCREENS_PER_PROFILE: usize = 4;
pub const MAX_FIELDS_PER_SCREEN: usize = 4;
pub const MAX_PROFILE_NAME_LEN: usize = 20;

pub const ALLOWED_METRIC_IDS: &[&str] = &[
    "timer",
    "distance",
    "pace",
    "avg_pace",
    "lap_pace",
    "lap_dist",
    "lap_time",
    "hr",
    "hr_zone",
    "cadence",
    "elevation",
    "elev_gain",
    "grade",
    "speed",
    "calories",
    "clock",
    "battery",
    "laps",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunDataScreen {
    pub layout: u8,
    pub fields: Vec<String>,
}

pub const ALLOWED_RUN_TYPES: &[&str] = &["road", "trail", "track", "treadmill", "indoor_track"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunProfile {
    pub id: String,
    pub name: String,
    #[serde(default = "default_run_type")]
    pub run_type: String,
    #[serde(default = "default_true")]
    pub show_map: bool,
    pub screens: Vec<RunDataScreen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunProfilesConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub active_profile: usize,
    #[serde(default)]
    pub weight_kg: Option<f64>,
    pub profiles: Vec<RunProfile>,
}

fn default_true() -> bool {
    true
}

fn default_run_type() -> String {
    "road".into()
}

fn default_schema_version() -> u32 {
    1
}

pub fn default_run_profiles(weight_kg: Option<f64>) -> RunProfilesConfig {
    RunProfilesConfig {
        schema_version: 1,
        active_profile: 0,
        weight_kg,
        profiles: vec![
            RunProfile {
                id: "road".into(),
                name: "Road Run".into(),
                run_type: "road".into(),
                show_map: true,
                screens: vec![
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["pace".into(), "distance".into(), "timer".into()],
                    },
                    RunDataScreen {
                        layout: 4,
                        fields: vec![
                            "hr".into(),
                            "lap_pace".into(),
                            "lap_dist".into(),
                            "lap_time".into(),
                        ],
                    },
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["distance".into(), "avg_pace".into(), "cadence".into()],
                    },
                ],
            },
            RunProfile {
                id: "trail".into(),
                name: "Trail Run".into(),
                run_type: "trail".into(),
                show_map: true,
                screens: vec![
                    RunDataScreen {
                        layout: 4,
                        fields: vec![
                            "pace".into(),
                            "elev_gain".into(),
                            "grade".into(),
                            "distance".into(),
                        ],
                    },
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["hr".into(), "elevation".into(), "timer".into()],
                    },
                ],
            },
            RunProfile {
                id: "track".into(),
                name: "Track".into(),
                run_type: "track".into(),
                show_map: false,
                screens: vec![
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["lap_pace".into(), "lap_dist".into(), "lap_time".into()],
                    },
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["pace".into(), "hr".into(), "timer".into()],
                    },
                ],
            },
            RunProfile {
                id: "indoor_track".into(),
                name: "Indoor Track".into(),
                run_type: "indoor_track".into(),
                show_map: false,
                screens: vec![
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["laps".into(), "lap_time".into(), "timer".into()],
                    },
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["pace".into(), "hr".into(), "cadence".into()],
                    },
                ],
            },
            RunProfile {
                id: "treadmill".into(),
                name: "Treadmill".into(),
                run_type: "treadmill".into(),
                show_map: false,
                screens: vec![
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["timer".into(), "hr".into(), "cadence".into()],
                    },
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["hr_zone".into(), "calories".into(), "clock".into()],
                    },
                ],
            },
            RunProfile {
                id: "race".into(),
                name: "Race".into(),
                run_type: "road".into(),
                show_map: false,
                screens: vec![
                    RunDataScreen {
                        layout: 3,
                        fields: vec!["avg_pace".into(), "distance".into(), "timer".into()],
                    },
                    RunDataScreen {
                        layout: 2,
                        fields: vec!["pace".into(), "hr".into()],
                    },
                ],
            },
        ],
    }
}

fn sanitize_ascii_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii() && !c.is_ascii_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_PROFILE_NAME_LEN)
        .collect();
    if cleaned.is_empty() {
        "Run".into()
    } else {
        cleaned
    }
}

pub fn validate_and_normalize_profiles(cfg: &RunProfilesConfig) -> Result<RunProfilesConfig> {
    if cfg.profiles.is_empty() {
        return Err(BlazeError::InvalidPath(
            "At least one run profile is required.".into(),
        ));
    }
    if cfg.profiles.len() > MAX_PROFILES {
        return Err(BlazeError::InvalidPath(format!(
            "Maximum {MAX_PROFILES} run profiles supported."
        )));
    }
    let mut profiles = Vec::with_capacity(cfg.profiles.len());
    for p in &cfg.profiles {
        if p.screens.is_empty() {
            return Err(BlazeError::InvalidPath(format!(
                "Profile '{}' must have at least one data screen.",
                p.name
            )));
        }
        if p.screens.len() > MAX_SCREENS_PER_PROFILE {
            return Err(BlazeError::InvalidPath(format!(
                "Profile '{}' exceeds max {MAX_SCREENS_PER_PROFILE} data screens.",
                p.name
            )));
        }
        let mut screens = Vec::with_capacity(p.screens.len());
        for s in &p.screens {
            let layout = s.layout.clamp(1, MAX_FIELDS_PER_SCREEN as u8);
            let mut fields = Vec::with_capacity(layout as usize);
            for idx in 0..(layout as usize) {
                let raw = s.fields.get(idx).map(String::as_str).unwrap_or("timer");
                let normalized = if ALLOWED_METRIC_IDS.contains(&raw) {
                    raw.to_string()
                } else {
                    "timer".to_string()
                };
                fields.push(normalized);
            }
            screens.push(RunDataScreen { layout, fields });
        }
        let id_clean: String =
            p.id.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(24)
                .collect();
        let rt_raw = p.run_type.trim().to_ascii_lowercase();
        let run_type = if ALLOWED_RUN_TYPES.contains(&rt_raw.as_str()) {
            rt_raw
        } else {
            "road".into()
        };
        let show_map = if run_type == "treadmill" {
            false
        } else {
            p.show_map
        };
        profiles.push(RunProfile {
            id: if id_clean.is_empty() {
                "profile".into()
            } else {
                id_clean
            },
            name: sanitize_ascii_name(&p.name),
            run_type,
            show_map,
            screens,
        });
    }
    let active_profile = if cfg.active_profile < profiles.len() {
        cfg.active_profile
    } else {
        0
    };
    let weight_kg = cfg.weight_kg.filter(|w| *w >= 20.0 && *w <= 300.0);
    Ok(RunProfilesConfig {
        schema_version: 1,
        active_profile,
        weight_kg,
        profiles,
    })
}

pub fn serialize_profiles_json(cfg: &RunProfilesConfig) -> Result<Vec<u8>> {
    let norm = validate_and_normalize_profiles(cfg)?;
    let bytes = serde_json::to_vec(&norm)?;
    if bytes.len() > 4096 {
        return Err(BlazeError::InvalidPath(format!(
            "Serialized run_profiles.json is {} bytes (max 4096).",
            bytes.len()
        )));
    }
    Ok(bytes)
}

pub fn profiles_content_hash(cfg: &RunProfilesConfig) -> Result<String> {
    let bytes = serialize_profiles_json(cfg)?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

/// Write `/Apps/SharedData/run_profiles.json` to the watch and record its sync checkpoint.
pub fn sync_run_profiles_to_watch(
    store: &ArchiveStore,
    transport: &dyn WatchTransport,
) -> Result<bool> {
    let Some(mut cfg) = store.get_run_profiles()? else {
        return Ok(false);
    };
    if cfg.weight_kg.is_none() {
        if let Ok(Some((_, w))) = store.latest_wellness_weight_kg() {
            cfg.weight_kg = Some(w);
        } else if let Ok(settings) = store.get_settings() {
            cfg.weight_kg = settings.athlete.weight_kg;
        }
    }
    let bytes = serialize_profiles_json(&cfg)?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    transport.mkdir_all("/Apps/SharedData")?;
    transport.write_file(RUN_PROFILES_WATCH_PATH, &bytes)?;
    store.set_watch_sync_checkpoint(
        "run_profiles",
        "blaze-run",
        &hash,
        "Blaze Run Data Screens",
    )?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profiles_validate_and_serialize_under_limit() -> Result<()> {
        let cfg = default_run_profiles(Some(72.5));
        let bytes = serialize_profiles_json(&cfg)?;
        assert!(bytes.len() < 4096);
        let parsed: RunProfilesConfig = serde_json::from_slice(&bytes)?;
        assert_eq!(parsed.profiles.len(), 6);
        assert!(parsed.profiles.iter().any(|p| p.run_type == "track"));
        assert!(parsed.profiles.iter().any(|p| p.run_type == "indoor_track"));
        assert!(parsed.profiles.iter().any(|p| p.run_type == "treadmill"));
        assert_eq!(parsed.weight_kg, Some(72.5));
        Ok(())
    }

    #[test]
    fn normalizes_unknown_metrics_and_non_ascii_names() -> Result<()> {
        let cfg = RunProfilesConfig {
            schema_version: 1,
            active_profile: 9,
            weight_kg: Some(70.0),
            profiles: vec![RunProfile {
                id: "my run!".into(),
                name: "Trail — Fast".into(),
                run_type: "invalid_type".into(),
                show_map: true,
                screens: vec![RunDataScreen {
                    layout: 2,
                    fields: vec!["pace".into(), "bogus_metric".into()],
                }],
            }],
        };
        let norm = validate_and_normalize_profiles(&cfg)?;
        assert_eq!(norm.active_profile, 0);
        assert_eq!(norm.profiles[0].id, "myrun");
        assert_eq!(norm.profiles[0].run_type, "road");
        assert!(norm.profiles[0].name.is_ascii());
        assert_eq!(norm.profiles[0].screens[0].fields, vec!["pace", "timer"]);

        let tm = default_run_profiles(None);
        let treadmill = tm
            .profiles
            .iter()
            .find(|p| p.run_type == "treadmill")
            .expect("treadmill preset");
        assert!(!treadmill.show_map);

        let indoor = RunProfilesConfig {
            schema_version: 1,
            active_profile: 0,
            weight_kg: Some(70.0),
            profiles: vec![RunProfile {
                id: "indoor".into(),
                name: "Indoor Track".into(),
                run_type: "indoor_track".into(),
                show_map: false,
                screens: vec![RunDataScreen {
                    layout: 2,
                    fields: vec!["laps".into(), "timer".into()],
                }],
            }],
        };
        let norm_in = validate_and_normalize_profiles(&indoor)?;
        assert_eq!(norm_in.profiles[0].run_type, "indoor_track");
        assert_eq!(norm_in.profiles[0].screens[0].fields, vec!["laps", "timer"]);
        Ok(())
    }
}
