#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

MODE="standard"
case "${1:-}" in
    --fast)
        MODE="fast"
        ;;
    --release)
        MODE="release"
        ;;
    "")
        MODE="standard"
        ;;
    *)
        echo "Usage: $0 [--fast | --release]" >&2
        exit 2
        ;;
esac

run_static_checks() {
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

    # Block bloat regressions: full tokio feature bundle or suppressed dead_code
    if grep -rnE 'tokio\s*=\s*\{[^}]*"full"' Cargo.toml crates/*/Cargo.toml src-tauri/Cargo.toml; then
        echo "ERROR: Forbidden tokio 'full' feature bundle detected — use minimal features." >&2
        exit 1
    fi

    if grep -rnE '#\[allow\(dead_code\)\]' crates/ src-tauri/src/; then
        echo "ERROR: Forbidden #[allow(dead_code)] detected — remove unused code instead." >&2
        exit 1
    fi
}

check_js_chunk_budget() {
    local max_bytes=614400 # 600 KB
    local found=0
    for f in dist/assets/*.js; do
        [ -f "$f" ] || continue
        found=1
        local size
        size="$(wc -c < "$f" | tr -d '[:space:]')"
        if [ "$size" -gt "$max_bytes" ]; then
            echo "ERROR: JS bundle chunk $f is ${size} bytes (exceeds ${max_bytes} byte budget)." >&2
            exit 1
        fi
    done
    if [ "$found" -eq 0 ]; then
        echo "ERROR: No built JS assets found in dist/assets/." >&2
        exit 1
    fi
    echo "Bundle chunk budget check PASSED (all JS chunks <= 600 KB)."
}

if [ "$MODE" = "fast" ]; then
    echo "[1/4] Checking Rust formatting (cargo fmt)..."
    cargo fmt --all -- --check

    echo "[2/4] Running static security & bloat checks..."
    run_static_checks

    echo "[3/4] Running frontend unit tests & type-check..."
    npm test
    npx tsc --noEmit

    echo "[4/4] Running fast Rust core unit tests..."
    cargo test -p blaze-core --lib --test core_tests --test app_protocol_tests --test ble_protocol_tests

    echo "FAST dev checks PASSED."
    exit 0
fi

echo "[1/6] Checking Rust formatting (cargo fmt)..."
cargo fmt --all -- --check

echo "[2/6] Running static security & bloat checks..."
run_static_checks

echo "[3/6] Running Clippy (-D warnings)..."
cargo clippy --workspace --all-targets -- -D warnings

echo "[4/6] Running full Rust workspace tests..."
cargo test --workspace

echo "[5/6] Running frontend unit tests, type-check, and production build..."
npm test
npm run build

echo "[6/6] Running runtime npm dependency audit..."
npm audit --omit=dev --audit-level=high

if [ "$MODE" = "release" ]; then
    echo "[Release 1/3] Running full npm dependency audit (including devDependencies)..."
    npm audit --audit-level=high

    echo "[Release 2/3] Checking JS bundle chunk size budget (<= 600 KB)..."
    check_js_chunk_budget

    echo "[Release 3/3] Checking Rust security advisories (cargo-audit)..."
    if command -v cargo-audit >/dev/null 2>&1; then
        cargo audit
    elif [ "${CI:-false}" = "true" ]; then
        echo "ERROR: cargo-audit is required in CI release mode." >&2
        exit 1
    else
        echo "NOTE: cargo-audit not installed locally — install with 'cargo install cargo-audit' (enforced automatically in CI)."
    fi

    echo "RELEASE gate checks PASSED."
    exit 0
fi

echo "All readability, security, lint, test, and build checks PASSED."
