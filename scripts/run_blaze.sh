#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"

if [[ -d "/Applications/Blaze.app" ]]; then
    open /Applications/Blaze.app
else
    cd "$REPO_ROOT"
    exec npm run tauri dev
fi
