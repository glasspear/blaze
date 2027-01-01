#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_BUNDLE="${ROOT_DIR}/target/release/bundle/macos/Blaze.app"
DEST="/Applications/Blaze.app"

cd "${ROOT_DIR}"
echo "Building Blaze.app bundle..."
if ! npm run tauri build -- --bundles app; then
  if [[ ! -d "${APP_BUNDLE}" ]]; then
    echo "Build failed and ${APP_BUNDLE} was not produced." >&2
    exit 1
  fi
  echo "Note: updater signing step skipped (no TAURI_SIGNING_PRIVATE_KEY set locally)."
fi

echo "Quitting any running Blaze instance..."
osascript -e 'tell application "Blaze" to quit' 2>/dev/null || true
sleep 1

echo "Installing to ${DEST}..."
rm -rf "${DEST}"
cp -R "${APP_BUNDLE}" "${DEST}"

echo "Re-signing bundle so macOS binds Info.plist and Local Network permission..."
codesign --force --deep --sign - "${DEST}"
codesign -dv --requirements - "${DEST}" 2>&1 | grep -E "Identifier=|flags=|Info\.plist"
echo "Done: ${DEST}"
