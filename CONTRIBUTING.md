# Contributing to Blaze

Thank you for helping improve **Blaze**! Contributions of bug fixes, docs, new training providers, transports, and UI polish are welcome.

## Prerequisites

- **Rust** (stable, via `rustup`)
- **Node.js** 20+ and `npm`
- **Linux only:** `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libudev-dev`, `pkg-config`, `libssl-dev`

## Project Architecture

```text
blaze/
├── crates/blaze-core/   # Pure Rust core (zero UI dependencies)
│   ├── transport/       # WatchTransport trait (USB Mass Storage, USB Serial, BLE FTS stub)
│   ├── fit/             # FIT CRC, workout encoder/decoder, activity parser, GPX/TCX
│   ├── providers/       # TrainingProvider trait (Intervals.icu, TrainAsONE stub)
│   ├── archive/         # Raw .fit vault + SQLite index & settings
│   └── sync_engine.rs   # Bidirectional sync, backfill, and workout preview
├── crates/blaze-cli/    # Thin CLI wrapper over blaze-core
├── src-tauri/           # Tauri v2 commands, OS keychain, autostart, watch watcher
└── src/                 # React + TypeScript + Vite UI (Dark/Light + 6 accent schemes)
```

## Extending Blaze

### Adding a New `TrainingProvider` (e.g., TrainAsONE)
1. Implement `TrainingProvider` in `crates/blaze-core/src/providers/<name>.rs`.
2. Store credentials in the OS keychain via `keyring` (never plaintext files or logs).
3. Wire settings/test commands in `src-tauri/src/lib.rs` and a card in `src/App.tsx`.
4. Add unit tests covering API JSON parsing and fallback handling.

### Adding a New `WatchTransport` (e.g., BLE FTS `0xFEBB`)
1. Implement `WatchTransport` in `crates/blaze-core/src/transport/<name>.rs`.
2. Verify CRC32 integrity on writes and reject `..` path traversal.
3. Because `sync_engine.rs` only uses `&dyn WatchTransport`, workout sync and activity pull work automatically.

## Development Workflow

```bash
npm install
npm run tauri dev
```

## Checks Before Opening a Pull Request

```bash
npm run build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

- When modifying FIT workout encoding (`crates/blaze-core/src/fit/workout_writer.rs`), also verify generated `.fit` files against UNA SDK's `SDK::Fit::FitWorkoutReader` if you have `una-sdk` locally.
- Never commit build artifacts (`target/`, `dist/`, `node_modules/`, `*.db`), API keys, or personal watch data.

## Commit & Release Conventions

- Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `chore:`, `test:`).
- Releases are automated via GitHub Actions:
  - `vX.Y.Z-beta.N` / `vX.Y.Z-rc.N` → GitHub **pre-release**
  - `vX.Y.Z` → GitHub **production release**

Please follow our [Code of Conduct](CODE_OF_CONDUCT.md) in all interactions.
