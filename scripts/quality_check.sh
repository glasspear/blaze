#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

echo "[1/6] Checking Rust formatting (cargo fmt)..."
cargo fmt --all -- --check

echo "[2/6] Running static readability & security checks..."
# Block dangerous dynamic HTML / eval patterns in frontend source
if grep -rnE "dangerouslySetInnerHTML|innerHTML|\beval\(|new Function" src/; then
    echo "ERROR: Forbidden unsafe JS/DOM pattern detected in src/." >&2
    exit 1
fi

# Block hardcoded personal paths or private key headers in tracked source
if grep -rnE "/Users/|BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY" src/ crates/ src-tauri/src/ docs/ scripts/ --exclude="quality_check.sh"; then
    echo "ERROR: Hardcoded local path or private key header detected." >&2
    exit 1
fi

# Block .unwrap() in production security-critical modules
if grep -rnE "\.unwrap\(\)" crates/blaze-core/src/apps/ crates/blaze-core/src/providers/smashrun.rs crates/blaze-core/src/archive/bulk_import.rs crates/blaze-core/src/archive/secrets.rs; then
    echo "ERROR: Forbidden .unwrap() found in production modules." >&2
    exit 1
fi

echo "[3/6] Running Clippy (-D warnings)..."
cargo clippy --workspace --all-targets -- -D warnings

echo "[4/6] Running Rust workspace tests..."
cargo test --workspace

echo "[5/6] Type-checking and building frontend..."
npm run build

echo "[6/6] Running runtime npm dependency audit..."
npm audit --omit=dev --audit-level=high

echo "All readability, security, lint, test, and build checks PASSED."
