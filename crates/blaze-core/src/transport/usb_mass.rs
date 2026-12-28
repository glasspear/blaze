use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::time::UNIX_EPOCH;

use crate::error::{BlazeError, Result};
use crate::transport::{TransportKind, WatchEntry, WatchTransport};

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn find_watch_volume_in_bases(bases: &[PathBuf]) -> Option<PathBuf> {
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
    None
}

#[cfg(any(target_os = "linux", test))]
fn unescape_proc_mount_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let oct = &raw[i + 1..i + 4];
            if oct.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
                if let Ok(val) = u8::from_str_radix(oct, 8) {
                    out.push(val as char);
                    i += 4;
                    continue;
                }
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_mounts_entries(content: &str) -> Vec<(String, PathBuf, String)> {
    content
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let device = parts.next()?.to_string();
            let mount_point = PathBuf::from(unescape_proc_mount_path(parts.next()?));
            let fs_type = parts.next()?.to_string();
            Some((device, mount_point, fs_type))
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn find_watch_volume_in_proc_mounts(content: &str) -> Option<PathBuf> {
    let entries = parse_proc_mounts_entries(content);
    // First pass: mount point whose basename contains "una" and has Apps/
    for (_, p, _) in &entries {
        if p.is_dir() && p.join("Apps").is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.to_lowercase().contains("una") {
                return Some(p.clone());
            }
        }
    }
    // Second pass: removable FAT/exFAT mount containing Apps/ + (Activity/ or Workouts/)
    for (_, p, fs_type) in &entries {
        let is_fat = matches!(fs_type.as_str(), "exfat" | "vfat" | "fuseblk");
        if is_fat
            && p.is_dir()
            && p.join("Apps").is_dir()
            && (p.join("Activity").is_dir() || p.join("Workouts").is_dir())
        {
            return Some(p.clone());
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn find_block_device_for_mount(content: &str, root: &Path) -> Option<String> {
    parse_proc_mounts_entries(content)
        .into_iter()
        .find(|(dev, mp, _)| dev.starts_with("/dev/") && mp == root)
        .map(|(dev, _, _)| dev)
}

/// Detect a mounted UNA Watch USB drive on macOS, Linux, or Windows.
pub fn detect_watch_volume() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let exact = PathBuf::from("/Volumes/UNA WATCH");
        if exact.is_dir() && exact.join("Apps").is_dir() {
            return Some(exact);
        }
        if let Some(found) = find_watch_volume_in_bases(&[PathBuf::from("/Volumes")]) {
            return Some(found);
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut bases = vec![
            PathBuf::from("/media"),
            PathBuf::from("/run/media"),
            PathBuf::from("/mnt"),
        ];
        if let Some(user) = std::env::var("USER")
            .ok()
            .filter(|u| !u.is_empty())
            .or_else(|| std::env::var("LOGNAME").ok().filter(|u| !u.is_empty()))
        {
            bases.push(PathBuf::from(format!("/media/{user}")));
            bases.push(PathBuf::from(format!("/run/media/{user}")));
        }
        if let Some(found) = find_watch_volume_in_bases(&bases) {
            return Some(found);
        }
        if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
            if let Some(found) = find_watch_volume_in_proc_mounts(&mounts) {
                return Some(found);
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
        if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
            if let Some(dev) = find_block_device_for_mount(&mounts, root) {
                let udisks = Command::new("udisksctl")
                    .args(["unmount", "-b", &dev, "--no-user-interaction"])
                    .output();
                if let Ok(out) = udisks {
                    if out.status.success() || !root.exists() {
                        return Ok(());
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescapes_proc_mount_octal_sequences() {
        assert_eq!(
            unescape_proc_mount_path("/run/media/alex/UNA\\040WATCH"),
            "/run/media/alex/UNA WATCH"
        );
        assert_eq!(
            unescape_proc_mount_path("/mnt/a\\011b\\134c"),
            "/mnt/a\tb\\c"
        );
    }

    #[test]
    fn finds_watch_volume_in_base_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let non_watch = tmp.path().join("UNA_BACKUP");
        fs::create_dir_all(&non_watch).unwrap();
        let watch = tmp.path().join("UNA WATCH");
        fs::create_dir_all(watch.join("Apps")).unwrap();

        let found = find_watch_volume_in_bases(&[tmp.path().to_path_buf()]);
        assert_eq!(found, Some(watch));
    }

    #[test]
    fn finds_watch_volume_and_device_from_proc_mounts() {
        let tmp = tempfile::tempdir().unwrap();
        let una_dir = tmp.path().join("UNA WATCH");
        fs::create_dir_all(una_dir.join("Apps")).unwrap();
        let escaped = una_dir.to_string_lossy().replace(' ', "\\040");
        let mounts = format!("/dev/sdb1 {escaped} exfat rw,relatime 0 0\n");

        assert_eq!(
            find_watch_volume_in_proc_mounts(&mounts),
            Some(una_dir.clone())
        );
        assert_eq!(
            find_block_device_for_mount(&mounts, &una_dir),
            Some("/dev/sdb1".to_string())
        );

        let custom_dir = tmp.path().join("watch");
        fs::create_dir_all(custom_dir.join("Apps")).unwrap();
        fs::create_dir_all(custom_dir.join("Workouts")).unwrap();
        let custom_mounts = format!(
            "/dev/sdc1 {} vfat rw,relatime 0 0\n",
            custom_dir.to_string_lossy()
        );
        assert_eq!(
            find_watch_volume_in_proc_mounts(&custom_mounts),
            Some(custom_dir)
        );
    }
}
