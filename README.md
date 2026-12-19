# Blaze

Open-source, cross-platform companion app for the **UNA Watch** running stock firmware (no firmware flashing required).

Built with **Rust + Tauri v2 + React/TypeScript**.

> **Disclaimer:** Blaze is an independent community project licensed under the [MIT License](LICENSE). It is not affiliated with, endorsed by, or supported by UNA Watch, Intervals.icu, RunGo, or TrainAsONE.

## Features (P0)

- **USB Mass Storage Sync** (`WatchTransport` abstraction, ready for BLE FTS `0xFEBB` in P1)
  - Pulls completed `/Apps/*/Activity/**/*.fit` files into a permanent local vault + SQLite index
  - Pushes planned & recent past structured workouts from **Intervals.icu** to `/Workouts/Schedule/YYYY-MM-DD.fit` and `/Workouts/`
  - Pulls historical completed activities from **Intervals.icu** (raw FIT when available, summary fallback otherwise)
  - Clean macOS exFAT handling (strips `._*` AppleDouble files, IEEE CRC32 verification, `sync` + `diskutil eject`)
- **Completed Activity Archive & Viewer**
  - Weekly totals, GPS route map (Leaflet), HR & pace charts (Recharts)
  - Metric/Imperial splits (with Haversine distance fallback when per-second FIT distance is absent), laps, and per-step workout target compliance
  - Export to FIT / GPX / TCX and import FIT / TCX
- **Themes & Automation**
  - **System / Dark / Light** mode with 6 accent color schemes (**Pine Green** default, Alpine Blue, Deep Violet, Nordic Teal, Blaze Orange, Crimson Red)
  - Optional **auto-sync on USB plug-in** and **Launch at Login**
- **USB Serial Dev Tools**
  - Pure Rust implementation of UNA's `dev` console protocol (`VID 0x0483`, `PID 0x52A4`, `115200 8N1`)
  - Installed app list with Launch / Stop, `dev mem` heap & task-stack viewer, live log stream, and safe `.uapp` sideloader

## Quick Start

```bash
# Install dependencies & run in dev mode
npm install
npm run tauri dev

# Or build & install Blaze.app to /Applications on macOS
./scripts/install_macos.sh

# Or launch installed Blaze.app (falls back to dev mode)
./scripts/run_blaze.sh

# CLI
cargo run -p blaze-cli -- status
cargo run -p blaze-cli -- sync
cargo run -p blaze-cli -- archive pull-intervals --days 30
```

> **macOS Gatekeeper note:** Community GitHub releases built without an Apple Developer certificate are unsigned. On first launch, right-click `Blaze.app` → **Open**, or run `xattr -cr /Applications/Blaze.app`.

## Releases (CI/CD)

- Push a **beta** tag (`v0.1.0-beta.1`, `v0.1.0-rc.1`) to publish a GitHub **pre-release**.
- Push a **production** tag (`v0.1.0`) to publish a full GitHub **release** with macOS, Windows, and Linux bundles + `blaze-cli` binaries.

## Layout

- `crates/blaze-core` — Pure Rust sync engine, transports, FIT reader/writer, exporters, archive store, Intervals.icu client
- `crates/blaze-cli` — Headless CLI for scripting and testing
- `src-tauri` — Tauri v2 desktop bridge + OS keychain (`keyring`) + autostart plugin
- `src` — React + TypeScript + Vite frontend
- `assets` — Master vector icon (`blaze-icon.svg`) & 1024px PNG

See [docs/ROADMAP.md](docs/ROADMAP.md) for P1–P4 plans and [CONTRIBUTING.md](CONTRIBUTING.md) to contribute.
