use std::process::Command;

use tempfile::TempDir;

#[test]
fn cli_help_lists_core_subcommands() {
    let out = Command::new(env!("CARGO_BIN_EXE_blaze"))
        .arg("--help")
        .output()
        .expect("failed to run blaze --help");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    for sub in ["archive", "sync", "smashrun", "apps"] {
        assert!(
            stdout.contains(sub),
            "expected '{sub}' in --help output:\n{stdout}"
        );
    }
}

#[test]
fn cli_workouts_on_empty_drive_exits_zero() {
    let dir = TempDir::new().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_blaze"))
        .args(["workouts", "--drive", &dir.path().to_string_lossy()])
        .output()
        .expect("failed to run blaze workouts");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("No workouts on watch."),
        "unexpected stdout: {stdout}"
    );
}

#[test]
fn cli_archive_import_missing_path_exits_nonzero() {
    let dir = TempDir::new().unwrap();
    let missing = dir.path().join("does-not-exist.fit");
    let out = Command::new(env!("CARGO_BIN_EXE_blaze"))
        .args(["archive", "import", &missing.to_string_lossy()])
        .output()
        .expect("failed to run blaze archive import");
    assert!(
        !out.status.success(),
        "expected non-zero exit for missing file"
    );
}
