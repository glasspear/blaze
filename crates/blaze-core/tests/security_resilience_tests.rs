use std::fs::{self, File};
use std::io::Write;

use blaze_core::apps::BlazeAppManifest;
use blaze_core::archive::{import_from_path, ArchiveStore};
use blaze_core::fit::activity_reader::parse_activity_fit;
use blaze_core::fit::exporters::{import_gpx, import_tcx};
use blaze_core::fit::workout_reader::decode_workout;
use flate2::write::GzEncoder;
use flate2::Compression;
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

#[test]
fn corrupt_inputs_return_errors_without_panicking() {
    let cases: &[&[u8]] = &[
        b"",
        b"\x0e\x10\x00\x00", // truncated FIT header
        b"\xff\xfe\xfd\x00\x01\x02\x03\x04garbage",
        b"<gpx><trk><trkseg><trkpt lat=\"not-a-number\"",
        b"{{{invalid json",
    ];

    for bytes in cases {
        let _ = parse_activity_fit(bytes, "Corrupt");
        let _ = decode_workout(bytes);
        let _ = BlazeAppManifest::parse_and_validate(bytes, "TestApp");
        if let Ok(text) = std::str::from_utf8(bytes) {
            let _ = import_gpx(text, "Corrupt");
            let _ = import_tcx(text, "Corrupt");
        }
    }

    assert!(parse_activity_fit(b"", "Empty").is_err());
    assert!(decode_workout(b"").is_err());
    assert!(parse_activity_fit(b"\x0e\x10\x00\x00", "Short").is_err());
    assert!(BlazeAppManifest::parse_and_validate(b"{}", "TestApp").is_err());
}

#[test]
fn gzip_bomb_is_rejected_by_decompression_cap() {
    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().join("data")).unwrap();

    let gz_path = dir.path().join("bomb.fit.gz");
    {
        let file = File::create(&gz_path).unwrap();
        let mut enc = GzEncoder::new(file, Compression::fast());
        let chunk = vec![0u8; 1024 * 1024];
        for _ in 0..33 {
            enc.write_all(&chunk).unwrap();
        }
        enc.finish().unwrap();
    }

    let err = import_from_path(&store, &gz_path).expect_err("33 MiB gzip should be rejected");
    assert!(
        err.to_string().contains("exceeds maximum allowed size"),
        "unexpected error: {err}"
    );
}

#[test]
fn zip_bomb_entry_is_rejected_cleanly() {
    let dir = TempDir::new().unwrap();
    let store = ArchiveStore::open_at(dir.path().join("data")).unwrap();

    let zip_path = dir.path().join("bomb.zip");
    {
        let file = File::create(&zip_path).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("huge.fit", opts).unwrap();
        let chunk = vec![0u8; 1024 * 1024];
        for _ in 0..33 {
            zw.write_all(&chunk).unwrap();
        }
        zw.finish().unwrap();
    }

    let rep = import_from_path(&store, &zip_path).unwrap();
    assert_eq!(rep.imported, 0);
    assert!(
        rep.errors
            .iter()
            .any(|e| e.contains("exceeds maximum allowed size")),
        "expected size cap error, got: {:?}",
        rep.errors
    );
    let _ = fs::remove_file(&zip_path);
}
