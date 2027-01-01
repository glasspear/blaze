//! Installable Blaze Apps catalog (built-in + private user `custom_apps.json`),
//! live watch install-status inspection, GitHub Releases lookup, and safe one-click install.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{BlazeError, Result};
use crate::transport::usb_serial::InstallResult;
use crate::transport::{TransportKind, WatchTransport};

const CUSTOM_APPS_FILENAME: &str = "custom_apps.json";

/// An installable UNA Watch `.uapp` entry in the Blaze Apps catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppCatalogEntry {
    /// Stable slug identifier (e.g. `"blaze-run"`).
    pub id: String,
    /// Human-readable display name (e.g. `"Blaze Run"`).
    pub name: String,
    /// 16-hex UNA Watch App ID (e.g. `"C50AB15D9FDC197B"`).
    pub app_id: String,
    /// Folder name under `/Apps/<watch_folder>/` on the watch.
    pub watch_folder: String,
    /// `"Activity"`, `"Utility"`, `"Clockface"`, or `"Glance"`.
    pub app_type: String,
    /// Short user-facing description.
    pub description: String,
    /// Optional GitHub repository (`"owner/repo"`) publishing `.uapp` release assets.
    pub github_repo: Option<String>,
    /// Optional filename prefix filter for `.uapp` assets in a release.
    pub asset_prefix: Option<String>,
    /// Optional local `.uapp` file path or directory (picks newest `*.uapp` inside).
    pub local_uapp_path: Option<String>,
    /// True when loaded from the user's private `custom_apps.json`.
    #[serde(default)]
    pub is_private: bool,
}

/// Catalog entry enriched with live watch install status and available update info.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogAppView {
    pub entry: AppCatalogEntry,
    /// `"installed"`, `"update_available"`, `"not_installed"`, or `"watch_disconnected"`.
    pub status: String,
    pub installed_file: Option<String>,
    pub installed_version: Option<String>,
    pub installed_crc32: Option<u32>,
    /// `"local"`, `"github"`, or `"none"`.
    pub available_source: String,
    pub available_version: Option<String>,
    pub available_file: Option<String>,
    pub available_download_url: Option<String>,
    pub available_crc32: Option<u32>,
}

/// Public built-in Blaze Apps catalog shipped to all users.
pub fn builtin_catalog() -> Vec<AppCatalogEntry> {
    vec![
        AppCatalogEntry {
            id: "blaze-run".to_string(),
            name: "Blaze Run".to_string(),
            app_id: "C50AB15D9FDC197B".to_string(),
            watch_folder: "BlazeRun".to_string(),
            app_type: "Activity".to_string(),
            description:
                "Offline .uroute corridor maps, heading-up turn cues, off-course alerts, and silent-by-default haptics."
                    .to_string(),
            github_repo: Some("glasspear/blaze-run".to_string()),
            asset_prefix: Some("BlazeRun".to_string()),
            local_uapp_path: None,
            is_private: false,
        },
        AppCatalogEntry {
            id: "blaze-workout".to_string(),
            name: "Blaze Workout".to_string(),
            app_id: "354103FD0F33AA9C".to_string(),
            watch_folder: "BlazeWorkout".to_string(),
            app_type: "Activity".to_string(),
            description:
                "Garmin-style strength and circuit workouts with synced supersets, one-press set completion, automatic rest countdowns, and HR recording."
                    .to_string(),
            github_repo: Some("glasspear/blaze-workout".to_string()),
            asset_prefix: Some("BlazeWorkout".to_string()),
            local_uapp_path: None,
            is_private: false,
        },
        AppCatalogEntry {
            id: "blaze-sundial".to_string(),
            name: "Blaze Sundial".to_string(),
            app_id: "496A28ADB1C8A978".to_string(),
            watch_folder: "BlazeSundial".to_string(),
            app_type: "Clockface".to_string(),
            description:
                "Data-driven watch face with sundial, minimal, trail, and analog styles, dark/daylight themes, guarded HR, and an optional classic hourly cuckoo chime."
                    .to_string(),
            github_repo: Some("glasspear/blaze-sundial".to_string()),
            asset_prefix: Some("BlazeSundial".to_string()),
            local_uapp_path: None,
            is_private: false,
        },
    ]
}

/// Path to the user's private app catalog JSON inside Blaze's data directory.
pub fn custom_apps_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CUSTOM_APPS_FILENAME)
}

fn validate_safe_folder(folder: &str) -> Result<()> {
    let trimmed = folder.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(BlazeError::InvalidPath(format!(
            "Invalid watch folder name: '{folder}'"
        )));
    }
    Ok(())
}

fn validate_uapp_crc(bytes: &[u8]) -> Result<u32> {
    if bytes.len() < 8 {
        return Err(BlazeError::Command("Invalid .uapp file (too short)".into()));
    }
    let payload = &bytes[..bytes.len() - 4];
    let tail = &bytes[bytes.len() - 4..];
    let expected = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let actual = crc32fast::hash(payload);
    if expected != actual {
        return Err(BlazeError::CrcMismatch {
            path: ".uapp".into(),
            expected,
            actual,
        });
    }
    Ok(actual)
}

fn read_custom_apps_file(data_dir: &Path) -> Result<Vec<AppCatalogEntry>> {
    let path = custom_apps_path(data_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)?;
    let list: Vec<AppCatalogEntry> = serde_json::from_str(&raw)?;
    Ok(list)
}

fn write_custom_apps_file(data_dir: &Path, list: &[AppCatalogEntry]) -> Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = custom_apps_path(data_dir);
    let json = serde_json::to_string_pretty(list)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Load built-in apps merged with the user's private `custom_apps.json`.
/// Matching `id`s override/augment built-in entries (e.g. setting `local_uapp_path`);
/// new `id`s are appended with `is_private = true`.
pub fn load_merged_catalog(data_dir: &Path) -> Result<Vec<AppCatalogEntry>> {
    let mut catalog = builtin_catalog();
    let custom = read_custom_apps_file(data_dir).unwrap_or_default();

    for mut c in custom {
        if let Some(existing) = catalog.iter_mut().find(|e| e.id == c.id) {
            if !c.name.trim().is_empty() {
                existing.name = c.name;
            }
            if !c.app_id.trim().is_empty() {
                existing.app_id = c.app_id;
            }
            if !c.watch_folder.trim().is_empty() {
                existing.watch_folder = c.watch_folder;
            }
            if !c.app_type.trim().is_empty() {
                existing.app_type = c.app_type;
            }
            if !c.description.trim().is_empty() {
                existing.description = c.description;
            }
            if c.github_repo.is_some() {
                existing.github_repo = c.github_repo;
            }
            if c.asset_prefix.is_some() {
                existing.asset_prefix = c.asset_prefix;
            }
            if c.local_uapp_path.is_some() {
                existing.local_uapp_path = c.local_uapp_path;
            }
        } else {
            c.is_private = true;
            catalog.push(c);
        }
    }

    Ok(catalog)
}

/// Add or update an entry in the user's private `custom_apps.json`.
pub fn upsert_custom_app(
    data_dir: &Path,
    mut entry: AppCatalogEntry,
) -> Result<Vec<AppCatalogEntry>> {
    entry.id = entry.id.trim().to_string();
    if entry.id.is_empty() {
        return Err(BlazeError::Command("App id cannot be empty.".into()));
    }
    entry.watch_folder = entry.watch_folder.trim().to_string();
    validate_safe_folder(&entry.watch_folder)?;
    entry.name = entry.name.trim().to_string();
    entry.app_id = entry.app_id.trim().to_ascii_uppercase();
    entry.app_type = if entry.app_type.trim().is_empty() {
        "Activity".to_string()
    } else {
        entry.app_type.trim().to_string()
    };
    entry.local_uapp_path = entry
        .local_uapp_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    entry.github_repo = entry
        .github_repo
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    entry.asset_prefix = entry
        .asset_prefix
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let is_builtin = builtin_catalog().iter().any(|b| b.id == entry.id);
    entry.is_private = !is_builtin;

    let mut custom = read_custom_apps_file(data_dir).unwrap_or_default();
    if let Some(pos) = custom.iter().position(|c| c.id == entry.id) {
        custom[pos] = entry;
    } else {
        custom.push(entry);
    }
    write_custom_apps_file(data_dir, &custom)?;
    load_merged_catalog(data_dir)
}

/// Remove an entry from the user's private `custom_apps.json`.
pub fn delete_custom_app(data_dir: &Path, id: &str) -> Result<Vec<AppCatalogEntry>> {
    let mut custom = read_custom_apps_file(data_dir).unwrap_or_default();
    custom.retain(|c| c.id != id);
    write_custom_apps_file(data_dir, &custom)?;
    load_merged_catalog(data_dir)
}

/// Extract semantic version string like `"1.2.3"` or `"0.0.0-dev"` from a `.uapp` filename.
pub fn parse_uapp_version(file_name: &str) -> Option<String> {
    let stem = file_name
        .strip_suffix(".uapp")
        .or_else(|| file_name.strip_suffix(".UAPP"))?;
    let (_, ver) = stem.split_once('_')?;
    let v = ver.trim_start_matches('v');
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

/// Resolve a local `.uapp` file path from either a direct file or a directory (picking newest `*.uapp`).
pub fn resolve_local_uapp(path_str: &str) -> Option<PathBuf> {
    let path = Path::new(path_str);
    if path.is_file() {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        return if lower.ends_with(".uapp") {
            Some(path.to_path_buf())
        } else {
            None
        };
    }
    if !path.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(path).ok()?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for item in entries.flatten() {
        let p = item.path();
        if !p.is_file() {
            continue;
        }
        let lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !lower.ends_with(".uapp") || lower.starts_with("._") {
            continue;
        }
        let mtime = item
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| mtime >= *t).unwrap_or(true) {
            best = Some((mtime, p));
        }
    }
    best.map(|(_, p)| p)
}

#[derive(Debug, Clone)]
struct GithubAssetInfo {
    version: String,
    file_name: String,
    download_url: String,
}

async fn lookup_github_uapp_asset(
    repo: &str,
    asset_prefix: Option<&str>,
) -> Option<GithubAssetInfo> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=5");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("BlazeWatchCompanion/0.1")
        .build()
        .ok()?;
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let releases: Value = resp.json().await.ok()?;
    let arr = releases.as_array()?;
    let prefix_lower = asset_prefix.map(|p| p.to_ascii_lowercase());

    for rel in arr {
        let tag = rel
            .get("tag_name")
            .and_then(|v| v.as_str())
            .unwrap_or("latest");
        let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) else {
            continue;
        };
        for asset in assets {
            let Some(name) = asset.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".uapp") {
                continue;
            }
            if let Some(ref pfx) = prefix_lower {
                if !lower.starts_with(pfx) {
                    continue;
                }
            }
            let Some(dl) = asset.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            if !dl.starts_with("https://github.com/")
                && !dl.starts_with("https://objects.githubusercontent.com/")
            {
                continue;
            }
            let version =
                parse_uapp_version(name).unwrap_or_else(|| tag.trim_start_matches('v').to_string());
            return Some(GithubAssetInfo {
                version,
                file_name: name.to_string(),
                download_url: dl.to_string(),
            });
        }
    }
    None
}

/// Inspect the merged catalog against the connected watch (if any) and optional GitHub Releases.
pub async fn inspect_catalog(
    data_dir: &Path,
    transport: Option<&dyn WatchTransport>,
    check_github: bool,
) -> Vec<CatalogAppView> {
    let entries = load_merged_catalog(data_dir).unwrap_or_else(|_| builtin_catalog());
    let mut views = Vec::with_capacity(entries.len());

    for entry in entries {
        // 1. Check installed `.uapp` on watch.
        let mut installed_file: Option<String> = None;
        let mut installed_version: Option<String> = None;
        let mut installed_crc32: Option<u32> = None;
        let mut installed_size: Option<u64> = None;
        let mut installed_path: Option<String> = None;

        if let Some(tr) = transport {
            let dir_path = format!("/Apps/{}", entry.watch_folder);
            if let Ok(items) = tr.list_dir(&dir_path) {
                if let Some(uapp) = items.into_iter().find(|it| {
                    !it.is_dir
                        && it.name.to_ascii_lowercase().ends_with(".uapp")
                        && !it.name.starts_with("._")
                }) {
                    installed_version = parse_uapp_version(&uapp.name);
                    installed_size = Some(uapp.size);
                    installed_path = Some(uapp.path.clone());
                    if let Ok((_sz, crc)) = tr.digest_crc32(&uapp.path) {
                        installed_crc32 = Some(crc);
                    }
                    installed_file = Some(uapp.name);
                }
            }
        }

        // 2. Check available source: local path first, then GitHub Releases (when requested).
        let mut available_source = "none".to_string();
        let mut available_version: Option<String> = None;
        let mut available_file: Option<String> = None;
        let mut available_download_url: Option<String> = None;
        let mut available_crc32: Option<u32> = None;
        let mut available_size: Option<u64> = None;

        if let Some(ref local_spec) = entry.local_uapp_path {
            if let Some(local_path) = resolve_local_uapp(local_spec) {
                if let Ok(bytes) = std::fs::read(&local_path) {
                    if let Ok(payload_crc) = validate_uapp_crc(&bytes) {
                        let fname = local_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string());
                        available_source = "local".to_string();
                        available_version = fname.as_deref().and_then(parse_uapp_version);
                        available_file = fname;
                        available_crc32 = Some(payload_crc);
                        available_size = Some(bytes.len() as u64);
                    }
                }
            }
        }

        if available_source == "none" && check_github {
            if let Some(ref repo) = entry.github_repo {
                if let Some(gh) =
                    lookup_github_uapp_asset(repo, entry.asset_prefix.as_deref()).await
                {
                    available_source = "github".to_string();
                    available_version = Some(gh.version);
                    available_file = Some(gh.file_name);
                    available_download_url = Some(gh.download_url);
                }
            }
        }

        // 3. Determine overall status.
        // Note: `crc32(payload || crc32_le(payload))` is always the constant residue
        // `0x2144DF1C`, so for local `.uapp` comparisons with the same filename & size
        // we compare the trailing payload CRC32 read from the installed binary.
        let status = if transport.is_none() {
            "watch_disconnected".to_string()
        } else if installed_file.is_some() {
            let local_differs = if available_source == "local" {
                if installed_file != available_file || installed_size != available_size {
                    true
                } else if let (Some(tr), Some(ref ipath), Some(avail_crc)) =
                    (transport, &installed_path, available_crc32)
                {
                    match tr.read_file(ipath) {
                        Ok(remote_bytes) => match validate_uapp_crc(&remote_bytes) {
                            Ok(remote_payload_crc) => {
                                installed_crc32 = Some(remote_payload_crc);
                                remote_payload_crc != avail_crc
                            }
                            Err(_) => true,
                        },
                        Err(_) => false,
                    }
                } else {
                    false
                }
            } else {
                false
            };
            let gh_differs = available_source == "github"
                && available_file.is_some()
                && installed_file != available_file;
            if local_differs || gh_differs {
                "update_available".to_string()
            } else {
                "installed".to_string()
            }
        } else {
            "not_installed".to_string()
        };

        views.push(CatalogAppView {
            entry,
            status,
            installed_file,
            installed_version,
            installed_crc32,
            available_source,
            available_version,
            available_file,
            available_download_url,
            available_crc32,
        });
    }

    views
}

/// Safely install a `.uapp` into `/Apps/<watch_folder>/`, removing stale `.uapp` binaries
/// while preserving runtime data/config/`Activity/` files, and verifying CRC32 after write.
pub fn write_uapp_to_transport(
    transport: &dyn WatchTransport,
    watch_folder: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<InstallResult> {
    validate_safe_folder(watch_folder)?;
    if !file_name.to_ascii_lowercase().ends_with(".uapp")
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
    {
        return Err(BlazeError::InvalidPath(format!(
            "Invalid .uapp filename: '{file_name}'"
        )));
    }

    let payload_crc = validate_uapp_crc(bytes)?;
    let full_crc = crc32fast::hash(bytes);
    let dir_path = format!("/Apps/{watch_folder}");
    transport.mkdir_all(&dir_path)?;

    // Clean stale `.uapp` / `._*` AppleDouble files while preserving app data & config.
    if let Ok(existing) = transport.list_dir(&dir_path) {
        for item in existing {
            if item.is_dir {
                continue;
            }
            let lower = item.name.to_ascii_lowercase();
            if lower.ends_with(".uapp") || item.name.starts_with("._") {
                let _ = transport.delete_file(&item.path);
            }
        }
    }

    let dest_path = format!("{dir_path}/{file_name}");
    transport.write_file(&dest_path, bytes)?;

    if let Some(manifest_json) = crate::apps::builtin_manifest_for_folder(watch_folder) {
        let manifest_path = format!("{dir_path}/blaze_manifest.json");
        if transport.read_file(&manifest_path).is_err() {
            let _ = transport.write_file(&manifest_path, manifest_json.as_bytes());
        }
    }

    let (remote_len, remote_crc) = transport.digest_crc32(&dest_path)?;
    if remote_len != bytes.len() as u64 || remote_crc != full_crc {
        return Err(BlazeError::CrcMismatch {
            path: dest_path,
            expected: full_crc,
            actual: remote_crc,
        });
    }

    let message = match transport.kind() {
        TransportKind::UsbMassStorage => {
            format!("Installed {file_name} (CRC OK). Eject and power-cycle the watch to load.")
        }
        TransportKind::BleFts => {
            format!("Installed {file_name} over Bluetooth (CRC OK). Power-cycle watch to load.")
        }
        TransportKind::LanBridge => {
            format!("Installed {file_name} over phone bridge (CRC OK). Power-cycle watch to load.")
        }
    };

    Ok(InstallResult {
        dest_path,
        size_bytes: bytes.len() as u64,
        crc32: payload_crc,
        restarted: false,
        message,
    })
}

/// Resolve and install a catalog app (from explicit override, local path, or GitHub Releases).
pub async fn install_catalog_app(
    data_dir: &Path,
    transport: &dyn WatchTransport,
    id: &str,
    local_override: Option<&str>,
) -> Result<InstallResult> {
    let entries = load_merged_catalog(data_dir)?;
    let entry = entries
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| BlazeError::NotFound(format!("Catalog app '{id}' not found")))?;

    // 1. Explicit override or configured local path.
    let local_spec = local_override.or(entry.local_uapp_path.as_deref());
    if let Some(spec) = local_spec {
        if let Some(path) = resolve_local_uapp(spec) {
            let bytes = std::fs::read(&path)?;
            let fname = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .ok_or_else(|| BlazeError::InvalidPath("Invalid .uapp filename".into()))?;
            return write_uapp_to_transport(transport, &entry.watch_folder, &fname, &bytes);
        }
        if local_override.is_some() {
            return Err(BlazeError::NotFound(format!(
                "No .uapp file found at '{spec}'"
            )));
        }
    }

    // 2. Fallback to GitHub Releases.
    let Some(ref repo) = entry.github_repo else {
        return Err(BlazeError::NotFound(format!(
            "No local .uapp or GitHub repo configured for '{}'",
            entry.name
        )));
    };
    let asset = lookup_github_uapp_asset(repo, entry.asset_prefix.as_deref())
        .await
        .ok_or_else(|| {
            BlazeError::NotFound(format!(
                "No .uapp release asset found in GitHub repo '{repo}'."
            ))
        })?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent("BlazeWatchCompanion/0.1")
        .build()?;
    let resp = client.get(&asset.download_url).send().await?;
    if !resp.status().is_success() {
        return Err(BlazeError::Command(format!(
            "Download failed with HTTP {}",
            resp.status()
        )));
    }
    let bytes = resp.bytes().await?.to_vec();
    write_uapp_to_transport(transport, &entry.watch_folder, &asset.file_name, &bytes)
}

pub const BLAZE_STABLE_UPDATER_URL: &str =
    "https://github.com/glasspear/blaze/releases/latest/download/latest.json";

/// Resolve the Tauri updater `latest.json` URL for the requested channel (`"stable"` or `"beta"`).
/// For `"beta"`, picks the newest non-draft GitHub release that publishes a `latest.json` asset;
/// falls back to the stable URL if offline or none is found.
pub async fn resolve_blaze_update_manifest_url(channel: &str) -> String {
    if channel.trim().eq_ignore_ascii_case("stable") {
        return BLAZE_STABLE_UPDATER_URL.to_string();
    }
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .user_agent("BlazeWatchCompanion/0.2")
        .build()
    {
        Ok(c) => c,
        Err(_) => return BLAZE_STABLE_UPDATER_URL.to_string(),
    };
    let resp = match client
        .get("https://api.github.com/repos/glasspear/blaze/releases?per_page=10")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return BLAZE_STABLE_UPDATER_URL.to_string(),
    };
    let releases: Value = match resp.json().await {
        Ok(v) => v,
        Err(_) => return BLAZE_STABLE_UPDATER_URL.to_string(),
    };
    let Some(arr) = releases.as_array() else {
        return BLAZE_STABLE_UPDATER_URL.to_string();
    };
    for rel in arr {
        if rel.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) else {
            continue;
        };
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name != "latest.json" {
                continue;
            }
            if let Some(dl) = asset.get("browser_download_url").and_then(|v| v.as_str()) {
                if dl.starts_with("https://github.com/glasspear/blaze/")
                    || dl.starts_with("https://objects.githubusercontent.com/")
                {
                    return dl.to_string();
                }
            }
        }
    }
    BLAZE_STABLE_UPDATER_URL.to_string()
}
