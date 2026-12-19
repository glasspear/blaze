#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

if [[ "${1:-}" != "--skip-checks" ]]; then
    echo "Running readability & security quality gate..."
    "$REPO_ROOT/scripts/quality_check.sh"
fi

echo "Building Blaze.app (release)..."
npm run tauri build -- --bundles app

APP_BUNDLE="$REPO_ROOT/target/release/bundle/macos/Blaze.app"
if [[ ! -d "$APP_BUNDLE" ]]; then
    echo "Error: expected bundle not found at $APP_BUNDLE" >&2
    exit 1
fi

echo "Installing to /Applications/Blaze.app..."
rm -rf /Applications/Blaze.app
cp -R "$APP_BUNDLE" /Applications/Blaze.app

echo "Launching Blaze..."
open /Applications/Blaze.app
