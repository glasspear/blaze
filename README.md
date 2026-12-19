# Blaze

Cross-platform companion app for the **UNA Watch** running stock firmware (no firmware flashing required).

Built with **Rust + Tauri v2 + React/TypeScript**.

## What P0 Includes

- **USB Mass Storage Sync** (`WatchTransport` abstraction, ready for BLE FTS `0xFEBB` in P1)
  - Pulls completed `/Apps/*/Activity/**/*.fit` files into a permanent local vault + SQLite index
  - Pushes structured workouts from **Intervals.icu** to `/Workouts/Schedule/YYYY-MM-DD.fit` and `/Workouts/`
  - Clean macOS exFAT handling (strips `._*` AppleDouble files, IEEE CRC32 verification, `sync` + `diskutil eject`)
- **Completed Activity Archive & Viewer**
  - Weekly totals, GPS route map (Leaflet), HR & pace charts (Recharts)
  - Metric/Imperial splits, laps, and per-step workout target compliance (on/above/below target)
  - Export to FIT / GPX / TCX and import FIT / TCX
- **USB Serial Dev Tools**
  - Pure Rust implementation of UNA's `dev` console protocol (`VID 0x0483`, `PID 0x52A4`, `115200 8N1`)
  - Installed app list with Launch / Stop, `dev mem` heap & task-stack viewer, live log stream, and safe `.uapp` sideloader
- **Pluggable Provider Architecture**
  - `TrainingProvider` trait with **Intervals.icu** implemented in P0 and **TrainAsONE** stubbed for P1

## Layout

- `crates/blaze-core` — Pure Rust sync engine, transports, FIT reader/writer, exporters, archive store, Intervals.icu client
- `crates/blaze-cli` — Headless CLI for scripting and testing
- `src-tauri` — Tauri v2 desktop bridge + macOS Keychain integration (`keyring`)
- `src` — React + TypeScript + Vite frontend

## Quick Start

```bash
# Run core tests
cargo test --workspace

# CLI
cargo run -p blaze-cli -- status
cargo run -p blaze-cli -- sync

# Desktop UI (dev)
npm install
npm run tauri dev
```

See [docs/ROADMAP.md](docs/ROADMAP.md) for P1–P4 plans.
