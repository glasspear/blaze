# Contributing to Blaze

Thanks for your interest in contributing to Blaze!

## Prerequisites

- **Rust** (stable, via `rustup`)
- **Node.js** 20+ and `npm`
- **Linux only:** `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libudev-dev`, `pkg-config`, `libssl-dev`

## Development Workflow

```bash
npm install
npm run tauri dev
```

## Checks Before Opening a PR

```bash
npm run build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Please keep commits focused, avoid committing generated build artifacts or personal watch data/API keys, and follow the existing modular crate structure (`blaze-core`, `blaze-cli`, `src-tauri`, `src`).
