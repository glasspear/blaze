# Blaze

Open-source, cross-platform companion app for the **UNA Watch** running stock firmware (no firmware flashing required).

Built with **Rust + Tauri v2 + React/TypeScript**.

> **Disclaimer:** Blaze is an independent community project licensed under the [MIT License](LICENSE). It is not affiliated with, endorsed by, or supported by UNA Watch, Intervals.icu, Smashrun, RunGo, or TrainAsONE.

<p align="center">
  <img src="docs/screenshots/activities-dark.png" alt="Blaze Activities view in Dark Pine Green mode with GPS route map, weekly volume, and heart-rate chart" width="100%" />
</p>

## Screenshots

| Light Mode & Topo Map | Structured Workouts & Sync |
| :---: | :---: |
| ![Blaze Activities Light Mode](docs/screenshots/activities-light.png) | ![Blaze Workouts View](docs/screenshots/workouts.png) |

<details>
<summary><strong>Watch App Dashboards (Blaze Companion Protocol v1 — e.g. Mend Recovery)</strong></summary>
<br />
<img src="docs/screenshots/apps-mend.png" alt="Blaze Watch Apps dashboard showing Mend recovery trends, 24h energy strip, and energy balance" width="100%" />
</details>

## Inspiration & Acknowledgements

Blaze was inspired by **Steve Jones ([RUN SDJ](https://www.youtube.com/@RunSDJ))** and his video [*I Let Claude LOOSE on this GPS Sports Watch! UNA Watch Experiment*](https://www.youtube.com/watch?v=yMroOMRpXGE), which demonstrated how much more capable the UNA Watch becomes with a dedicated desktop companion app.

Blaze is an independent, clean-room open-source implementation focused on working cleanly on **stock UNA Watch firmware** with zero firmware flashing required.

## Features

- **USB Mass Storage & Wireless BLE FTS (`0xFEBB`) Sync**
  - Pulls completed `.fit` activity files from the watch into a permanent local vault + SQLite index (skipping workout FIT files)
  - Pushes planned & recent past structured workouts from **Intervals.icu** to `/Workouts/Schedule/YYYY-MM-DD.fit` and `/Workouts/`
  - Clean macOS exFAT handling (strips `._*` AppleDouble files, IEEE CRC32 verification, `sync` + `diskutil eject`)
- **Completed Activity Archive, Maps & Bulk Import**
  - Weekly volume totals, keyless Esri ArcGIS route maps (Leaflet), HR & pace charts (Recharts), splits, laps, and per-step workout compliance
  - Smart **Intervals.icu** & **Smashrun** history pull and activity upload (automatically upgrades summary-only stubs when full GPS/FIT/GPX/TCX data arrives)
  - Bulk import from Strava `.zip` archives, folders, or individual `.fit` / `.tcx` / `.gpx` / `.gz` files, plus export to FIT / GPX / TCX
- **Extensible Watch App Dashboards ([Blaze Companion Protocol v1](docs/BLAZE_APP_PROTOCOL.md))**
  - Auto-discovers third-party UNA Watch apps that emit a `blaze-manifest.json` + JSONL/snapshot telemetry and renders trend dashboards, KPIs, and CSV/JSON exports automatically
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
cargo run -p blaze-cli -- intervals inspect --days 30
cargo run -p blaze-cli -- archive pull-intervals --days 90
```

## Troubleshooting

- **Missing past activities from Intervals.icu (Strava restriction):** Strava's API Terms of Service prohibit third-party apps like Intervals.icu from redistributing Strava-sourced activities over the API. Those appear as `_note: "STRAVA activities are not available via the API"` stubs — Blaze detects and reports them instead of creating blank entries. Sync your watch directly over USB (or connect your watch ecosystem directly to Intervals.icu) to archive original `.fit` files.
- **macOS Gatekeeper note:** Community GitHub releases built without an Apple Developer certificate are unsigned. On first launch, right-click `Blaze.app` → **Open**, or run `xattr -cr /Applications/Blaze.app`.
- **Linux notes:** Prebuilt `.deb`, `.rpm`, and `.AppImage` packages are attached to every release (Ubuntu 22.04+ requires `libfuse2` to run `.AppImage`). USB mass-storage drives are auto-detected under `/media`, `/run/media`, `/mnt`, and `/proc/mounts` (with `gio` / `udisksctl` / `umount` safe eject). For USB serial dev-console access, ensure your user belongs to the `dialout` (Debian/Ubuntu/Fedora) or `uucp` (Arch) group.

## Downloads & Release Channels

- **`dev` (rolling pre-release):** Automatically rebuilt on every push to `main` for macOS (Apple Silicon & Intel), Linux (`.deb`/`.rpm`/`.AppImage`), Windows (`.msi`/`.exe`), and `blaze-cli` archives.
- **`v*-beta.*` / `v*-rc.*` (beta pre-release):** Immutable pre-release published when a matching tag is pushed.
- **`v*` (stable release):** Production release published when a version tag (e.g. `v0.1.0`) is pushed.

## Layout

- `crates/blaze-core` — Pure Rust sync engine, transports, FIT reader/writer, exporters, archive store, Intervals.icu client
- `crates/blaze-cli` — Headless CLI for scripting and testing
- `src-tauri` — Tauri v2 desktop bridge + owner-only local `SecretStore` + autostart plugin
- `src` — React + TypeScript + Vite frontend
- `assets` — Master vector icon (`blaze-icon.svg`) & 1024px PNG

See [docs/ROADMAP.md](docs/ROADMAP.md) for P1–P4 plans, [CONTRIBUTING.md](CONTRIBUTING.md) to contribute, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
