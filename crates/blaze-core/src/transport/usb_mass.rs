use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::time::UNIX_EPOCH;

use crate::error::{BlazeError, Result};
use crate::transport::{TransportKind, WatchEntry, WatchTransport};

/// Detect a mounted UNA Watch USB drive on macOS, Linux, or Windows.
pub fn detect_watch_volume() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let exact = PathBuf::from("/Volumes/UNA WATCH");
        if exact.is_dir() && exact.join("Apps").is_dir() {
            return Some(exact);
        }
        if let Ok(entries) = fs::read_dir("/Volumes") {
            for entry in entries.flatten() {
                let p = entry.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    let lower = name.to_lowercase();
                    if lower.contains("una") && p.is_dir() && p.join("Apps").is_dir() {
                        return Some(p);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut bases = vec![PathBuf::from("/media"), PathBuf::from("/run/media")];
        if let Ok(user) = std::env::var("USER") {
            bases.push(PathBuf::from(format!("/media/{user}")));
            bases.push(PathBuf::from(format!("/run/media/{user}")));
        }
        for base in bases {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() && p.join("Apps").is_dir() {
                        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if name.to_lowercase().contains("una") {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        for letter in b'D'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", letter as char));
            if p.is_dir() && p.join("Apps").is_dir() {
                return Some(p);
            }
        }
    }

    None
}

/// Safely eject a mounted UNA Watch USB volume to avoid exFAT stalls/corruption.
pub fn eject_volume(root: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let sync_bin = if Path::new("/bin/sync").exists() {
            "/bin/sync"
        } else {
            "sync"
        };
        let _ = Command::new(sync_bin).status();
    }

    #[cfg(target_os = "macos")]
    {
        let diskutil = if Path::new("/usr/sbin/diskutil").exists() {
            "/usr/sbin/diskutil"
        } else {
            "diskutil"
        };

        let run_diskutil = |sub: &str| -> std::result::Result<(), String> {
            let out = Command::new(diskutil)
                .arg(sub)
                .arg(root)
                .output()
                .map_err(|e| format!("Failed to run diskutil {sub}: {e}"))?;
            if out.status.success() || !root.exists() {
                return Ok(());
            }
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let msg = match (stdout.is_empty(), stderr.is_empty()) {
                (false, false) => format!("{stdout} ({stderr})"),
                (false, true) => stdout,
                (true, false) => stderr,
                (true, true) => format!("exit status {}", out.status),
            };
            Err(format!("diskutil {sub} failed: {msg}"))
        };

        if run_diskutil("eject").is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        match run_diskutil("unmount") {
            Ok(()) => Ok(()),
            Err(e) => Err(BlazeError::Command(e)),
        }
    }

    #[cfg(target_os = "linux")]
    {
        let gio = Command::new("gio").args(["mount", "-u"]).arg(root).output();
        if let Ok(out) = gio {
            if out.status.success() {
                return Ok(());
            }
        }
        let umount = Command::new("umount")
            .arg(root)
            .output()
            .map_err(|e| BlazeError::Command(format!("Failed to unmount watch: {e}")))?;
        if !umount.status.success() {
            return Err(BlazeError::Command(format!(
                "umount failed: {}",
                String::from_utf8_lossy(&umount.stderr).trim()
            )));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let _ = root;
        Ok(())
    }
}

pub struct UsbMassStorageTransport {
    root: PathBuf,
}

impl UsbMassStorageTransport {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a watch-absolute path (e.g. `/Workouts/Schedule/2026-12-19.fit`)
    /// safely inside `self.root`, rejecting any `..` traversal.
    pub fn resolve(&self, abs_path: &str) -> Result<PathBuf> {
        let trimmed = abs_path
            .trim()
            .trim_start_matches(":/")
            .trim_start_matches('/');
        if trimmed.is_empty() {
            return Ok(self.root.clone());
        }
        let mut out = self.root.clone();
        for comp in Path::new(trimmed).components() {
            match comp {
                Component::Normal(seg) => out.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(BlazeError::InvalidPath(format!(
                        "Path escapes watch root: {abs_path}"
                    )));
                }
            }
        }
        Ok(out)
    }

    fn remove_apple_double(file_path: &Path) {
        if let (Some(parent), Some(name)) = (file_path.parent(), file_path.file_name()) {
            let sidecar =
                parent.join(format!("._ {}", name.to_string_lossy()).replace("._ ", "._"));
            if sidecar.exists() {
                let _ = fs::remove_file(sidecar);
            }
        }
    }
}

impl WatchTransport for UsbMassStorageTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::UsbMassStorage
    }

    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>> {
        let dir = self.resolve(abs_path)?;
        if !dir.exists() {
            return Ok(Vec::new());
        }
        let base_norm = abs_path
            .trim()
            .trim_start_matches(':')
            .trim_end_matches('/');
        let base_prefix = if base_norm.is_empty() { "" } else { base_norm };

        let mut entries = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let name = item.file_name().to_string_lossy().to_string();
            // Skip macOS AppleDouble junk and hidden metadata files.
            if name.starts_with("._") || name == ".DS_Store" || name == ".Spotlight-V100" {
                continue;
            }
            let meta = item.metadata()?;
            let modified_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64);
            let child_path = format!("{base_prefix}/{name}");
            entries.push(WatchEntry {
                name,
                path: child_path,
                is_dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified_ns,
            });
        }
        entries.sort_by_key(|a| a.name.to_lowercase());
        Ok(entries)
    }

    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        let path = self.resolve(abs_path)?;
        Ok(fs::read(path)?)
    }

    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        let path = self.resolve(abs_path)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        // Write bytes directly (avoiding macOS copyfile extended attributes / ._ files)
        {
            let mut f = fs::File::create(&path)?;
            f.write_all(data)?;
            f.sync_all()?;
        }

        Self::remove_apple_double(&path);

        // Verify read-back CRC32
        let expected_crc = crc32fast::hash(data);
        let read_back = fs::read(&path)?;
        let actual_crc = crc32fast::hash(&read_back);
        if expected_crc != actual_crc {
            return Err(BlazeError::CrcMismatch {
                path: abs_path.to_string(),
                expected: expected_crc,
                actual: actual_crc,
            });
        }
        Ok(())
    }

    fn delete_file(&self, abs_path: &str) -> Result<()> {
        let path = self.resolve(abs_path)?;
        if path.exists() {
            fs::remove_file(&path)?;
            Self::remove_apple_double(&path);
        }
        Ok(())
    }

    fn mkdir_all(&self, abs_path: &str) -> Result<()> {
        let path = self.resolve(abs_path)?;
        fs::create_dir_all(path)?;
        Ok(())
    }

    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let data = self.read_file(abs_path)?;
        let len = data.len() as u64;
        let crc = crc32fast::hash(&data);
        Ok((len, crc))
    }
}
