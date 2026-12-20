//! Bulk historical archive importer supporting `.zip` (including Strava exports),
//! folders, and single `.fit` / `.tcx` / `.gpx` (optionally gzip-compressed `.gz`) files.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::archive::{ArchiveStore, IngestOutcome};
use crate::error::{BlazeError, Result};
use crate::fit::workout_reader::decode_workout;

const MAX_DECOMPRESSED_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOTAL_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;
const MAX_BULK_FILES: usize = 20_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BulkImportReport {
    pub scanned: usize,
    pub imported: usize,
    pub upgraded: usize,
    pub skipped_duplicates: usize,
    pub skipped_unsupported: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BulkImportProgress {
    pub processed: usize,
    pub total: usize,
    pub imported: usize,
    pub upgraded: usize,
    pub skipped_duplicates: usize,
    pub errors: usize,
    pub current_file: String,
}

fn detect_format_and_gzip(file_name: &str) -> Option<(&'static str, bool)> {
    let lower = file_name.to_lowercase();
    let (base, is_gz) = if let Some(b) = lower.strip_suffix(".gz") {
        (b, true)
    } else {
        (lower.as_str(), false)
    };
    if base.ends_with(".fit") {
        Some(("fit", is_gz))
    } else if base.ends_with(".tcx") {
        Some(("tcx", is_gz))
    } else if base.ends_with(".gpx") {
        Some(("gpx", is_gz))
    } else {
        None
    }
}

fn is_safe_archive_entry(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || name.contains('\\') || name.starts_with('/') {
        return false;
    }
    if name.starts_with("__MACOSX/") {
        return false;
    }
    for seg in name.split('/') {
        if seg == ".." {
            return false;
        }
        if seg.starts_with("._") {
            return false;
        }
    }
    true
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        match c {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    current.push('"');
                } else {
                    in_quotes = false;
                }
            }
            '"' => in_quotes = true,
            ',' if !in_quotes => {
                fields.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    fields.push(current.trim().to_string());
    fields
}

/// Parse a Strava `activities.csv` into a map of normalized filename -> human activity name.
pub fn parse_strava_titles_csv(csv_text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut lines = csv_text.lines();
    let Some(header_line) = lines.next() else {
        return map;
    };
    let headers = parse_csv_line(header_line);
    let file_idx = headers
        .iter()
        .position(|h| h.eq_ignore_ascii_case("filename"));
    let name_idx = headers
        .iter()
        .position(|h| h.eq_ignore_ascii_case("activity name"));
    let (Some(fi), Some(ni)) = (file_idx, name_idx) else {
        return map;
    };

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols = parse_csv_line(line);
        let (Some(fname), Some(aname)) = (cols.get(fi), cols.get(ni)) else {
            continue;
        };
        let fname = fname.trim();
        let aname = aname.trim();
        if fname.is_empty() || aname.is_empty() {
            continue;
        }
        let base = fname.rsplit('/').next().unwrap_or(fname).to_lowercase();
        map.insert(fname.to_lowercase(), aname.to_string());
        map.insert(base, aname.to_string());
    }
    map
}

fn read_capped<R: Read>(reader: R, max_bytes: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(BlazeError::Command(format!(
            "Entry exceeds maximum allowed size of {max_bytes} bytes"
        )));
    }
    Ok(buf)
}

fn decompress_if_needed(raw: &[u8], is_gz: bool) -> Result<Vec<u8>> {
    if is_gz {
        let dec = GzDecoder::new(raw);
        read_capped(dec, MAX_DECOMPRESSED_BYTES)
    } else if raw.len() > MAX_DECOMPRESSED_BYTES {
        Err(BlazeError::Command(format!(
            "File exceeds maximum allowed size of {MAX_DECOMPRESSED_BYTES} bytes"
        )))
    } else {
        Ok(raw.to_vec())
    }
}

fn fallback_title(rel_path: &str, titles: &HashMap<String, String>) -> String {
    let lower = rel_path.to_lowercase();
    if let Some(t) = titles.get(&lower) {
        return t.clone();
    }
    let base = rel_path.rsplit('/').next().unwrap_or(rel_path);
    if let Some(t) = titles.get(&base.to_lowercase()) {
        return t.clone();
    }
    base.trim_end_matches(".gz")
        .trim_end_matches(".GZ")
        .trim_end_matches(".fit")
        .trim_end_matches(".FIT")
        .trim_end_matches(".tcx")
        .trim_end_matches(".TCX")
        .trim_end_matches(".gpx")
        .trim_end_matches(".GPX")
        .to_string()
}

fn ingest_one(
    store: &ArchiveStore,
    raw_format: &str,
    bytes: &[u8],
    source_path: &str,
    title: &str,
    report: &mut BulkImportReport,
) {
    if raw_format == "fit" && decode_workout(bytes).is_ok() {
        report.skipped_unsupported += 1;
        return;
    }
    match store.ingest_activity_smart(raw_format, bytes, source_path, title) {
        Ok(IngestOutcome::Added(_)) => report.imported += 1,
        Ok(IngestOutcome::Upgraded(_)) => report.upgraded += 1,
        Ok(IngestOutcome::Duplicate) => report.skipped_duplicates += 1,
        Err(e) => report.errors.push(format!("{source_path}: {e}")),
    }
}

fn emit_progress<F: FnMut(&BulkImportProgress)>(
    on_progress: &mut F,
    processed: usize,
    total: usize,
    report: &BulkImportReport,
    current_file: &str,
) {
    on_progress(&BulkImportProgress {
        processed,
        total,
        imported: report.imported,
        upgraded: report.upgraded,
        skipped_duplicates: report.skipped_duplicates,
        errors: report.errors.len(),
        current_file: current_file.to_string(),
    });
}

fn import_zip<F: FnMut(&BulkImportProgress)>(
    store: &ArchiveStore,
    path: &Path,
    on_progress: &mut F,
) -> Result<BulkImportReport> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| BlazeError::Command(format!("Failed to open zip archive: {e}")))?;

    let mut report = BulkImportReport::default();
    let mut titles = HashMap::new();
    let mut total_activity_entries: usize = 0;

    // First pass: check for Strava activities.csv and count matching activity entries.
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(name_cow) = entry.name() else {
            continue;
        };
        let name = name_cow.into_owned();
        if entry.is_dir() || !is_safe_archive_entry(&name) {
            continue;
        }
        let base = name.rsplit('/').next().unwrap_or(&name);
        if base.eq_ignore_ascii_case("activities.csv") {
            if let Ok(bytes) = read_capped(entry, MAX_DECOMPRESSED_BYTES) {
                titles = parse_strava_titles_csv(&String::from_utf8_lossy(&bytes));
            }
        } else if detect_format_and_gzip(&name).is_some() {
            total_activity_entries += 1;
        }
    }

    emit_progress(
        on_progress,
        0,
        total_activity_entries,
        &report,
        "Starting import...",
    );

    // Second pass: import activity entries with cumulative decompression budget
    let mut cumulative_bytes: usize = 0;
    for i in 0..archive.len() {
        if report.scanned >= MAX_BULK_FILES {
            report
                .errors
                .push(format!("Reached max {MAX_BULK_FILES} files limit"));
            break;
        }
        if cumulative_bytes >= MAX_TOTAL_ARCHIVE_BYTES {
            report.errors.push(format!(
                "Reached max cumulative decompressed archive budget ({MAX_TOTAL_ARCHIVE_BYTES} bytes)"
            ));
            break;
        }
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(e) => {
                report.errors.push(format!("Zip entry #{i}: {e}"));
                continue;
            }
        };
        let name = match entry.name() {
            Ok(n) => n.into_owned(),
            Err(e) => {
                report.errors.push(format!("Zip entry #{i} name: {e}"));
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        if !is_safe_archive_entry(&name) {
            report.skipped_unsupported += 1;
            continue;
        }
        let Some((fmt, is_gz)) = detect_format_and_gzip(&name) else {
            report.skipped_unsupported += 1;
            continue;
        };
        report.scanned += 1;
        let remaining_budget = MAX_TOTAL_ARCHIVE_BYTES.saturating_sub(cumulative_bytes);
        let entry_cap = MAX_DECOMPRESSED_BYTES.min(remaining_budget);
        let raw = match read_capped(entry, entry_cap) {
            Ok(b) => b,
            Err(e) => {
                report.errors.push(format!("{name}: {e}"));
                if report.scanned == 1 || report.scanned.is_multiple_of(5) {
                    emit_progress(
                        on_progress,
                        report.scanned,
                        total_activity_entries,
                        &report,
                        &name,
                    );
                }
                continue;
            }
        };
        let bytes = match decompress_if_needed(&raw, is_gz) {
            Ok(b) => b,
            Err(e) => {
                report.errors.push(format!("{name}: {e}"));
                if report.scanned == 1 || report.scanned.is_multiple_of(5) {
                    emit_progress(
                        on_progress,
                        report.scanned,
                        total_activity_entries,
                        &report,
                        &name,
                    );
                }
                continue;
            }
        };
        cumulative_bytes = cumulative_bytes.saturating_add(bytes.len());
        if cumulative_bytes > MAX_TOTAL_ARCHIVE_BYTES {
            report.errors.push(format!(
                "{name}: Archive exceeds max cumulative decompressed size ({MAX_TOTAL_ARCHIVE_BYTES} bytes)"
            ));
            break;
        }
        let title = fallback_title(&name, &titles);
        let source = format!("zip://{}#{name}", path.display());
        ingest_one(store, fmt, &bytes, &source, &title, &mut report);
        if report.scanned == 1
            || report.scanned.is_multiple_of(5)
            || report.scanned == total_activity_entries
        {
            let short = name.rsplit('/').next().unwrap_or(&name);
            emit_progress(
                on_progress,
                report.scanned,
                total_activity_entries,
                &report,
                short,
            );
        }
    }

    emit_progress(
        on_progress,
        report.scanned,
        total_activity_entries.max(report.scanned),
        &report,
        "Done",
    );
    Ok(report)
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        if out.len() >= MAX_BULK_FILES {
            break;
        }
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

fn import_directory<F: FnMut(&BulkImportProgress)>(
    store: &ArchiveStore,
    root: &Path,
    on_progress: &mut F,
) -> Result<BulkImportReport> {
    let mut report = BulkImportReport::default();
    let mut titles = HashMap::new();
    let csv_path = root.join("activities.csv");
    if csv_path.is_file() {
        if let Ok(file) = File::open(&csv_path) {
            if let Ok(bytes) = read_capped(file, MAX_DECOMPRESSED_BYTES) {
                titles = parse_strava_titles_csv(&String::from_utf8_lossy(&bytes));
            }
        }
    }

    let mut files = Vec::new();
    collect_files_recursive(root, &mut files)?;
    let total_files = files.len();
    emit_progress(on_progress, 0, total_files, &report, "Scanning folder...");

    for fpath in files {
        let rel = fpath
            .strip_prefix(root)
            .unwrap_or(&fpath)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.starts_with("__MACOSX/") || rel.contains("/._") {
            report.skipped_unsupported += 1;
            continue;
        }
        let Some((fmt, is_gz)) = detect_format_and_gzip(&rel) else {
            report.skipped_unsupported += 1;
            continue;
        };
        report.scanned += 1;
        let raw = match File::open(&fpath)
            .map_err(BlazeError::from)
            .and_then(|f| read_capped(f, MAX_DECOMPRESSED_BYTES))
        {
            Ok(b) => b,
            Err(e) => {
                report.errors.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let bytes = match decompress_if_needed(&raw, is_gz) {
            Ok(b) => b,
            Err(e) => {
                report.errors.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let title = fallback_title(&rel, &titles);
        let source = fpath.display().to_string();
        ingest_one(store, fmt, &bytes, &source, &title, &mut report);
        if report.scanned == 1 || report.scanned.is_multiple_of(5) {
            let short = rel.rsplit('/').next().unwrap_or(&rel);
            emit_progress(on_progress, report.scanned, total_files, &report, short);
        }
    }

    emit_progress(
        on_progress,
        report.scanned,
        report.scanned.max(total_files),
        &report,
        "Done",
    );
    Ok(report)
}

/// Import a single activity file (`.fit`/`.tcx`/`.gpx`/`.gz`), a `.zip` archive
/// (including Strava exports with `activities.csv`), or a directory recursively.
pub fn import_from_path(store: &ArchiveStore, path: &Path) -> Result<BulkImportReport> {
    import_from_path_with_progress(store, path, |_| {})
}

/// Same as `import_from_path`, invoking `on_progress` periodically while importing.
pub fn import_from_path_with_progress<F: FnMut(&BulkImportProgress)>(
    store: &ArchiveStore,
    path: &Path,
    mut on_progress: F,
) -> Result<BulkImportReport> {
    if path.is_dir() {
        return import_directory(store, path, &mut on_progress);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if ext == "zip" {
        return import_zip(store, path, &mut on_progress);
    }

    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("activity");
    let Some((fmt, is_gz)) = detect_format_and_gzip(name) else {
        return Err(BlazeError::Command(format!(
            "Unsupported file type: {name} (expected .fit, .tcx, .gpx, .gz, or .zip)"
        )));
    };
    let mut report = BulkImportReport {
        scanned: 1,
        ..Default::default()
    };
    emit_progress(&mut on_progress, 0, 1, &report, name);
    let raw = read_capped(File::open(path)?, MAX_DECOMPRESSED_BYTES)?;
    let bytes = decompress_if_needed(&raw, is_gz)?;
    let title = fallback_title(name, &HashMap::new());
    ingest_one(
        store,
        fmt,
        &bytes,
        &path.display().to_string(),
        &title,
        &mut report,
    );
    emit_progress(&mut on_progress, 1, 1, &report, "Done");
    Ok(report)
}
