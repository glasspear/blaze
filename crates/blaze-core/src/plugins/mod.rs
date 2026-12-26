//! Calibre-style Desktop Plugin Host v1 (JSON-over-stdio + declarative widgets).
//!
//! See `docs/PLUGINS.md` for the full contract. Built-in plugins share the same
//! `PluginManifest` / `PluginState` model as external `<data_dir>/plugins/<id>/` plugins.

pub mod health_connect;
pub mod weather_wear;

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::archive::ArchiveStore;
use crate::error::{BlazeError, Result};

const MAX_MANIFEST_BYTES: usize = 32 * 1024;
const MAX_STDOUT_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSettingField {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub runtime: String,
    #[serde(default)]
    pub entrypoint: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub file_extensions: Vec<String>,
    #[serde(default)]
    pub settings: Vec<PluginSettingField>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginState {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub config: Value,
    pub is_builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRequest {
    pub protocol_version: u32,
    pub action: String,
    pub config: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_range: Option<Value>,
    #[serde(default)]
    pub context: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginResponse {
    pub ok: bool,
    #[serde(default)]
    pub streams: Value,
    #[serde(default)]
    pub snapshots: Value,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub error: Option<String>,
}

fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn has_unsafe_path_component(arg: &str) -> bool {
    if arg.contains('\0') {
        return true;
    }
    let p = Path::new(arg);
    if p.is_absolute() {
        return true;
    }
    p.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    })
}

/// Validate an external plugin manifest against security and path-traversal rules.
pub fn validate_plugin_manifest(manifest: &PluginManifest, plugin_dir: &Path) -> Result<()> {
    if manifest.schema_version != 1 {
        return Err(BlazeError::InvalidPath(format!(
            "Unsupported plugin schema_version {}",
            manifest.schema_version
        )));
    }
    if !is_valid_plugin_id(&manifest.id) {
        return Err(BlazeError::InvalidPath(format!(
            "Invalid plugin id '{}'",
            manifest.id
        )));
    }
    if manifest.runtime != "stdio" {
        return Err(BlazeError::InvalidPath(format!(
            "Unsupported external plugin runtime '{}'",
            manifest.runtime
        )));
    }
    if manifest.entrypoint.is_empty() {
        return Err(BlazeError::InvalidPath(
            "Plugin entrypoint cannot be empty".into(),
        ));
    }
    // Reject traversal/absolute paths for script arguments inside the plugin dir.
    for arg in manifest.entrypoint.iter().skip(1) {
        if has_unsafe_path_component(arg) {
            return Err(BlazeError::InvalidPath(format!(
                "Unsafe plugin entrypoint path argument '{arg}'"
            )));
        }
        let candidate = plugin_dir.join(arg);
        if arg.contains('/') || arg.contains('\\') {
            let norm = candidate.canonicalize().ok();
            let base = plugin_dir.canonicalize().ok();
            if let (Some(n), Some(b)) = (norm, base) {
                if !n.starts_with(&b) {
                    return Err(BlazeError::InvalidPath(format!(
                        "Plugin entrypoint escapes plugin directory: '{arg}'"
                    )));
                }
            }
        }
    }
    // First token may be a well-known interpreter name or a relative file inside plugin_dir.
    let bin = &manifest.entrypoint[0];
    if (bin.contains('/') || bin.contains('\\')) && has_unsafe_path_component(bin) {
        return Err(BlazeError::InvalidPath(format!(
            "Unsafe plugin executable path '{bin}'"
        )));
    }
    Ok(())
}

/// Discover built-in and valid external `<data_dir>/plugins/<id>/plugin.json` plugins.
pub fn list_plugins(data_dir: &Path, store: &ArchiveStore) -> Vec<PluginState> {
    let mut out: Vec<PluginState> = Vec::new();

    // Built-in: Weather & Run Kit (#52)
    let ww = weather_wear::weather_wear_manifest();
    let (ww_enabled, ww_cfg) = store
        .get_plugin_config(&ww.id)
        .ok()
        .flatten()
        .unwrap_or((true, serde_json::json!({})));
    out.push(PluginState {
        manifest: ww,
        enabled: ww_enabled,
        config: ww_cfg,
        is_builtin: true,
    });

    // Built-in: Wellness & Health Connect (#53 + #54)
    let hc = health_connect::health_connect_manifest();
    let (hc_enabled, hc_cfg) = store
        .get_plugin_config(&hc.id)
        .ok()
        .flatten()
        .unwrap_or((true, serde_json::json!({})));
    out.push(PluginState {
        manifest: hc,
        enabled: hc_enabled,
        config: hc_cfg,
        is_builtin: true,
    });

    // External stdio plugins
    let plugins_dir = data_dir.join("plugins");
    let Ok(entries) = fs::read_dir(&plugins_dir) else {
        return out;
    };
    let mut ext_paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| p.is_dir())
        .collect();
    ext_paths.sort();

    for dir in ext_paths {
        let mf_path = dir.join("plugin.json");
        let Ok(bytes) = fs::read(&mf_path) else {
            continue;
        };
        if bytes.len() > MAX_MANIFEST_BYTES {
            continue;
        }
        let Ok(manifest) = serde_json::from_slice::<PluginManifest>(&bytes) else {
            continue;
        };
        if validate_plugin_manifest(&manifest, &dir).is_err() {
            continue;
        }
        let (enabled, config) = store
            .get_plugin_config(&manifest.id)
            .ok()
            .flatten()
            .unwrap_or((false, serde_json::json!({})));
        out.push(PluginState {
            manifest,
            enabled,
            config,
            is_builtin: false,
        });
    }

    out
}

/// Execute an external `stdio` plugin with JSON request on stdin and JSON response on stdout.
pub fn run_stdio_plugin(
    plugin_dir: &Path,
    manifest: &PluginManifest,
    req: &PluginRequest,
    timeout_secs: Option<u64>,
) -> Result<PluginResponse> {
    validate_plugin_manifest(manifest, plugin_dir)?;
    let bin = &manifest.entrypoint[0];
    let args = &manifest.entrypoint[1..];
    let payload = serde_json::to_vec(req)?;

    let mut child = Command::new(bin)
        .args(args)
        .current_dir(plugin_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            BlazeError::InvalidPath(format!("Failed to launch plugin '{}': {e}", manifest.id))
        })?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&payload);
    }

    let deadline =
        Instant::now() + Duration::from_secs(timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS));
    loop {
        if let Some(_status) = child
            .try_wait()
            .map_err(|e| BlazeError::InvalidPath(format!("Plugin wait error: {e}")))?
        {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(BlazeError::InvalidPath(format!(
                "Plugin '{}' timed out",
                manifest.id
            )));
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let output = child
        .wait_with_output()
        .map_err(|e| BlazeError::InvalidPath(format!("Plugin output error: {e}")))?;

    if output.stdout.len() > MAX_STDOUT_BYTES {
        return Err(BlazeError::InvalidPath(format!(
            "Plugin '{}' output exceeded 16 MB limit",
            manifest.id
        )));
    }
    if !output.status.success() {
        let err_tail = String::from_utf8_lossy(&output.stderr);
        let msg = err_tail.trim().chars().take(500).collect::<String>();
        return Err(BlazeError::InvalidPath(format!(
            "Plugin '{}' exited with error: {}",
            manifest.id,
            if msg.is_empty() {
                "unknown error"
            } else {
                &msg
            }
        )));
    }

    let resp: PluginResponse = serde_json::from_slice(&output.stdout)?;
    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_bad_plugin_ids() {
        let tmp = tempfile::TempDir::new().unwrap();
        let bad_id = PluginManifest {
            schema_version: 1,
            id: "../evil".into(),
            name: "Evil".into(),
            version: "0.1.0".into(),
            description: String::new(),
            runtime: "stdio".into(),
            entrypoint: vec!["python3".into(), "run.py".into()],
            capabilities: vec!["importer".into()],
            file_extensions: vec!["csv".into()],
            settings: vec![],
        };
        assert!(validate_plugin_manifest(&bad_id, tmp.path()).is_err());

        let bad_entry = PluginManifest {
            id: "good-id".into(),
            entrypoint: vec!["python3".into(), "../../etc/passwd".into()],
            ..bad_id.clone()
        };
        assert!(validate_plugin_manifest(&bad_entry, tmp.path()).is_err());

        let ok = PluginManifest {
            id: "good-id".into(),
            entrypoint: vec!["python3".into(), "run.py".into()],
            ..bad_id
        };
        assert!(validate_plugin_manifest(&ok, tmp.path()).is_ok());
    }
}
