//! Declarative App Routine Builder model, validation, serialization, and watch sync (#48).

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::apps::manifest::{validate_and_resolve_stream_path, RoutineBuilderSpec};
use crate::archive::ArchiveStore;
use crate::error::{BlazeError, Result};
use crate::transport::WatchTransport;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineStep {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub duration_s: Option<u32>,
    #[serde(default)]
    pub sets: Option<u32>,
    #[serde(default)]
    pub reps: Option<u32>,
    #[serde(default)]
    pub rest_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hr_zone: Option<u8>,
    #[serde(default)]
    pub bilateral: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineNode {
    Step {
        step: RoutineStep,
    },
    RepeatBlock {
        #[serde(default)]
        label: Option<String>,
        rounds: u32,
        #[serde(default)]
        rest_between_rounds_s: Option<u32>,
        steps: Vec<RoutineStep>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedAppRoutine {
    pub id: String,
    pub app_id: String,
    pub name: String,
    pub nodes: Vec<RoutineNode>,
    #[serde(default)]
    pub active_on_watch: bool,
    #[serde(default)]
    pub sort_order: i32,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineSyncReport {
    pub app_id: String,
    pub output_path: String,
    pub routines_synced: usize,
    pub bytes_written: usize,
    pub removed: bool,
}

/// Count logical steps in a routine (each step in a repeat block counts once).
pub fn count_routine_steps(nodes: &[RoutineNode]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            RoutineNode::Step { .. } => 1,
            RoutineNode::RepeatBlock { steps, .. } => steps.len(),
        })
        .sum()
}

/// Flatten all steps in a routine in order (expanding repeat blocks by `rounds`).
fn flatten_steps_expanded(nodes: &[RoutineNode]) -> Vec<&RoutineStep> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            RoutineNode::Step { step } => out.push(step),
            RoutineNode::RepeatBlock { rounds, steps, .. } => {
                let r = (*rounds).clamp(1, 20);
                for _ in 0..r {
                    for s in steps {
                        out.push(s);
                    }
                }
            }
        }
    }
    out
}

fn clamp_duration(spec: &RoutineBuilderSpec, raw: u32) -> u32 {
    let lo = spec.min_duration_s.unwrap_or(1);
    let hi = spec.max_duration_s.unwrap_or(3600).max(lo);
    raw.clamp(lo, hi)
}

/// Serialize active routines for the target watch app using its declared output format and limits.
pub fn serialize_routines_for_watch(
    spec: &RoutineBuilderSpec,
    active: &[SavedAppRoutine],
) -> Result<Vec<u8>> {
    if active.len() > spec.max_routines {
        return Err(BlazeError::InvalidPath(format!(
            "Too many active routines ({} > max {})",
            active.len(),
            spec.max_routines
        )));
    }

    let bytes = match spec.output_format.as_str() {
        "flat_items_id_sec" => {
            if active.is_empty() {
                return Ok(Vec::new());
            }
            let r = &active[0];
            let expanded = flatten_steps_expanded(&r.nodes);
            if expanded.len() > spec.max_items_per_routine {
                return Err(BlazeError::InvalidPath(format!(
                    "Routine '{}' has {} items (max {})",
                    r.name,
                    expanded.len(),
                    spec.max_items_per_routine
                )));
            }
            let mut items = Vec::with_capacity(expanded.len());
            for step in expanded {
                let sec = clamp_duration(spec, step.duration_s.unwrap_or(30));
                if let Ok(numeric_id) = step.id.parse::<u32>() {
                    items.push(json!({ "id": numeric_id, "sec": sec }));
                } else if spec.allow_custom_items {
                    let ascii_name: String = step
                        .name
                        .trim()
                        .chars()
                        .filter(|c| c.is_ascii() && !c.is_ascii_control())
                        .take(27)
                        .collect();
                    let ascii_name = ascii_name.trim();
                    if ascii_name.is_empty() {
                        return Err(BlazeError::InvalidPath(format!(
                            "Custom step '{}' has no ASCII name for flat_items_id_sec",
                            step.id
                        )));
                    }
                    items.push(json!({
                        "name": ascii_name,
                        "sec": sec,
                        "bilateral": step.bilateral,
                    }));
                } else {
                    return Err(BlazeError::InvalidPath(format!(
                        "Step id '{}' must be numeric for flat_items_id_sec",
                        step.id
                    )));
                }
            }
            serde_json::to_vec(&json!({ "items": items }))?
        }
        "routines_v1" => {
            let mut routines_json = Vec::with_capacity(active.len());
            for r in active {
                let count = count_routine_steps(&r.nodes);
                if count > spec.max_items_per_routine {
                    return Err(BlazeError::InvalidPath(format!(
                        "Routine '{}' has {} items (max {})",
                        r.name, count, spec.max_items_per_routine
                    )));
                }
                routines_json.push(json!({
                    "name": r.name,
                    "nodes": r.nodes,
                }));
            }
            serde_json::to_vec(&json!({
                "version": 1,
                "routines": routines_json,
            }))?
        }
        other => {
            return Err(BlazeError::InvalidPath(format!(
                "Unsupported routine output_format: {other}"
            )));
        }
    };

    if bytes.len() > spec.max_bytes {
        return Err(BlazeError::InvalidPath(format!(
            "Serialized routine output is {} bytes (max {})",
            bytes.len(),
            spec.max_bytes
        )));
    }

    Ok(bytes)
}

/// Sync all `active_on_watch` routines for `app_id` to the watch at the manifest's declared `output_path`.
pub fn sync_app_routines_to_watch(
    store: &ArchiveStore,
    transport: &dyn WatchTransport,
    app_id: &str,
) -> Result<RoutineSyncReport> {
    let (manifest, watch_dir) = store.get_watch_app_manifest_and_dir(app_id)?;
    let spec = manifest.routine_builder.ok_or_else(|| {
        BlazeError::NotFound(format!("App '{}' does not declare routine_builder", app_id))
    })?;
    let abs_path = validate_and_resolve_stream_path(&watch_dir, &spec.output_path)?;

    let active: Vec<SavedAppRoutine> = store
        .list_app_routines(app_id)?
        .into_iter()
        .filter(|r| r.active_on_watch)
        .take(spec.max_routines)
        .collect();

    if active.is_empty() && spec.output_format == "flat_items_id_sec" {
        if transport.digest_crc32(&abs_path).is_ok() {
            let _ = transport.delete_file(&abs_path);
        }
        let _ = store.set_watch_sync_checkpoint(
            "routine_app",
            &manifest.app_id,
            "EMPTY",
            &manifest.name,
        );
        return Ok(RoutineSyncReport {
            app_id: manifest.app_id,
            output_path: abs_path,
            routines_synced: 0,
            bytes_written: 0,
            removed: true,
        });
    }

    let bytes = serialize_routines_for_watch(&spec, &active)?;
    let local_len = bytes.len() as u64;
    let local_crc = crc32fast::hash(&bytes);
    if transport.digest_crc32(&abs_path).ok() != Some((local_len, local_crc)) {
        transport.write_file(&abs_path, &bytes)?;
    }
    {
        use sha2::{Digest, Sha256};
        let hash = if active.is_empty() {
            "EMPTY".to_string()
        } else {
            format!("{:x}", Sha256::digest(&bytes))
        };
        let _ =
            store.set_watch_sync_checkpoint("routine_app", &manifest.app_id, &hash, &manifest.name);
    }

    Ok(RoutineSyncReport {
        app_id: manifest.app_id,
        output_path: abs_path,
        routines_synced: active.len(),
        bytes_written: bytes.len(),
        removed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stretch_spec() -> RoutineBuilderSpec {
        RoutineBuilderSpec {
            output_path: "custom_routine.json".into(),
            output_format: "flat_items_id_sec".into(),
            max_routines: 1,
            max_items_per_routine: 20,
            max_bytes: 1000,
            min_duration_s: Some(10),
            max_duration_s: Some(180),
            allow_custom_items: false,
            allow_repeat_blocks: false,
            step_fields: vec!["duration_s".into()],
            catalog: vec![],
        }
    }

    #[test]
    fn serializes_flat_items_id_sec_and_clamps() {
        let spec = stretch_spec();
        let active = vec![SavedAppRoutine {
            id: "r1".into(),
            app_id: "E47E63DFE06748CA".into(),
            name: "Post Run".into(),
            nodes: vec![
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "0".into(),
                        name: "Wall Calf".into(),
                        duration_s: Some(30),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: true,
                    },
                },
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "3".into(),
                        name: "Hip Flexor".into(),
                        duration_s: Some(5), // below min 10 -> clamped to 10
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: true,
                    },
                },
            ],
            active_on_watch: true,
            sort_order: 0,
            updated_at: String::new(),
        }];

        let bytes = serialize_routines_for_watch(&spec, &active).expect("serialize flat items");
        let json: serde_json::Value = serde_json::from_slice(&bytes).expect("parse json");
        assert_eq!(
            json,
            json!({ "items": [{ "id": 0, "sec": 30 }, { "id": 3, "sec": 10 }] })
        );
    }

    #[test]
    fn serializes_flat_items_id_sec_with_custom_items() {
        let mut spec = stretch_spec();
        spec.allow_custom_items = true;
        spec.min_duration_s = Some(15);
        spec.max_bytes = 2048;

        let active = vec![SavedAppRoutine {
            id: "r1".into(),
            app_id: "E47E63DFE06748CA".into(),
            name: "Mixed Custom".into(),
            nodes: vec![
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "0".into(),
                        name: "Wall Calf (Straight)".into(),
                        duration_s: Some(30),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: true,
                    },
                },
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "frog_stretch".into(),
                        name: "Frog Stretch — Deep Hold Extra Long".into(),
                        duration_s: Some(5), // below min 15 -> clamped to 15
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: true,
                    },
                },
            ],
            active_on_watch: true,
            sort_order: 0,
            updated_at: String::new(),
        }];

        let bytes = serialize_routines_for_watch(&spec, &active).expect("serialize custom items");
        let val: serde_json::Value = serde_json::from_slice(&bytes).expect("parse json");
        assert_eq!(val["items"][0], json!({ "id": 0, "sec": 30 }));
        assert_eq!(val["items"][1]["sec"], 15);
        assert_eq!(val["items"][1]["bilateral"], true);
        let name = val["items"][1]["name"].as_str().expect("name string");
        assert!(name.is_ascii());
        assert!(name.len() <= 27);
        assert!(name.starts_with("Frog Stretch"));

        // When allow_custom_items is false, non-numeric IDs must still be rejected.
        spec.allow_custom_items = false;
        assert!(serialize_routines_for_watch(&spec, &active).is_err());
    }

    #[test]
    fn enforces_max_items_and_max_bytes() {
        let mut spec = stretch_spec();
        spec.max_items_per_routine = 1;
        let active = vec![SavedAppRoutine {
            id: "r1".into(),
            app_id: "E47E63DFE06748CA".into(),
            name: "Too Long".into(),
            nodes: vec![
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "0".into(),
                        name: "A".into(),
                        duration_s: Some(30),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: false,
                    },
                },
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "1".into(),
                        name: "B".into(),
                        duration_s: Some(30),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: false,
                    },
                },
            ],
            active_on_watch: true,
            sort_order: 0,
            updated_at: String::new(),
        }];
        assert!(serialize_routines_for_watch(&spec, &active).is_err());

        spec.max_items_per_routine = 20;
        spec.max_bytes = 12;
        assert!(serialize_routines_for_watch(&spec, &active).is_err());
    }

    #[test]
    fn serializes_routines_v1_with_repeat_blocks() {
        let spec = RoutineBuilderSpec {
            output_path: "routines.json".into(),
            output_format: "routines_v1".into(),
            max_routines: 5,
            max_items_per_routine: 16,
            max_bytes: 4096,
            min_duration_s: None,
            max_duration_s: None,
            allow_custom_items: true,
            allow_repeat_blocks: true,
            step_fields: vec!["sets".into(), "reps".into(), "rest_s".into()],
            catalog: vec![],
        };
        let active = vec![SavedAppRoutine {
            id: "s1".into(),
            app_id: "1122334455667788".into(),
            name: "Everfit Lower A".into(),
            nodes: vec![RoutineNode::RepeatBlock {
                label: Some("Main Circuit".into()),
                rounds: 3,
                rest_between_rounds_s: Some(90),
                steps: vec![
                    RoutineStep {
                        id: "goblet_squat".into(),
                        name: "Goblet Squat".into(),
                        duration_s: None,
                        sets: Some(1),
                        reps: Some(10),
                        rest_s: Some(45),
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: false,
                    },
                    RoutineStep {
                        id: "rdl".into(),
                        name: "DB RDL".into(),
                        duration_s: None,
                        sets: Some(1),
                        reps: Some(10),
                        rest_s: Some(45),
                        weight: None,
                        weight_unit: None,
                        hr_zone: None,
                        bilateral: false,
                    },
                ],
            }],
            active_on_watch: true,
            sort_order: 0,
            updated_at: String::new(),
        }];

        let bytes = serialize_routines_for_watch(&spec, &active).expect("serialize routines_v1");
        let val: serde_json::Value = serde_json::from_slice(&bytes).expect("parse json");
        assert_eq!(val["version"], 1);
        assert_eq!(val["routines"][0]["nodes"][0]["kind"], "repeat_block");
        assert_eq!(val["routines"][0]["nodes"][0]["rounds"], 3);
        assert!(val["routines"][0]["nodes"][0]["steps"][0]
            .get("hr_zone")
            .is_none());
    }

    #[test]
    fn serializes_indoor_ride_routines_v1_with_hr_zones() {
        let spec = RoutineBuilderSpec {
            output_path: "routines.json".into(),
            output_format: "routines_v1".into(),
            max_routines: 8,
            max_items_per_routine: 32,
            max_bytes: 8192,
            min_duration_s: Some(10),
            max_duration_s: Some(3600),
            allow_custom_items: true,
            allow_repeat_blocks: true,
            step_fields: vec!["duration_s".into(), "hr_zone".into()],
            catalog: vec![],
        };
        let active = vec![SavedAppRoutine {
            id: "ride1".into(),
            app_id: "9E24947B7C5CF7D7".into(),
            name: "4x4 VO2".into(),
            nodes: vec![
                RoutineNode::Step {
                    step: RoutineStep {
                        id: "warmup".into(),
                        name: "Warmup".into(),
                        duration_s: Some(300),
                        sets: None,
                        reps: None,
                        rest_s: None,
                        weight: None,
                        weight_unit: None,
                        hr_zone: Some(1),
                        bilateral: false,
                    },
                },
                RoutineNode::RepeatBlock {
                    label: Some("VO2 Block".into()),
                    rounds: 4,
                    rest_between_rounds_s: Some(0),
                    steps: vec![
                        RoutineStep {
                            id: "vo2_max".into(),
                            name: "VO2 Max".into(),
                            duration_s: Some(240),
                            sets: None,
                            reps: None,
                            rest_s: None,
                            weight: None,
                            weight_unit: None,
                            hr_zone: Some(5),
                            bilateral: false,
                        },
                        RoutineStep {
                            id: "recovery_spin".into(),
                            name: "Recovery Spin".into(),
                            duration_s: Some(180),
                            sets: None,
                            reps: None,
                            rest_s: None,
                            weight: None,
                            weight_unit: None,
                            hr_zone: Some(1),
                            bilateral: false,
                        },
                    ],
                },
            ],
            active_on_watch: true,
            sort_order: 0,
            updated_at: String::new(),
        }];

        let bytes = serialize_routines_for_watch(&spec, &active).expect("serialize indoor ride");
        let val: serde_json::Value = serde_json::from_slice(&bytes).expect("parse json");
        assert_eq!(val["version"], 1);
        assert_eq!(val["routines"][0]["nodes"][0]["step"]["hr_zone"], 1);
        assert_eq!(val["routines"][0]["nodes"][1]["kind"], "repeat_block");
        assert_eq!(val["routines"][0]["nodes"][1]["steps"][0]["hr_zone"], 5);
        assert_eq!(val["routines"][0]["nodes"][1]["steps"][1]["hr_zone"], 1);
    }
}
