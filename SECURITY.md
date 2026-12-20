# Security Policy

## Reporting a Vulnerability

If you discover a security issue in Blaze, please report it privately via GitHub Security Advisories on `glasspear/blaze` rather than opening a public issue.

## Security Model

Blaze is a **local-only desktop and CLI companion** for UNA Watch running stock firmware. It runs no cloud backend, collects zero telemetry, and opens no persistent listening ports.

- **Local credentials:** Training provider API keys and tokens (Intervals.icu, Smashrun) are stored locally in Blaze's application data directory (`secrets.json`) with owner-only `0600` file permissions on Unix systems. They are never logged, transmitted to third parties, or written into exported files.
- **WebView Content Security Policy (CSP):** The Tauri desktop window enforces a strict CSP restricting scripts to local bundled assets (`'self'`), blocking object/frame embeds, and permitting external image fetches only from Esri ArcGIS map tile servers for GPS route rendering.
- **Untrusted file & archive limits:**
  - Watch transfers and Companion Protocol manifests strictly reject `..` path traversal, absolute paths, and non-ASCII manifests, and enforce size/line caps.
  - Bulk imports (`.zip`, `.gz`, `.fit`, `.tcx`, `.gpx`) enforce both per-entry (`32 MiB`) and cumulative archive (`512 MiB`) decompression budgets to guard against zip/gzip bombs.
  - Watch App CSV exports neutralize spreadsheet formula prefixes (`=`, `+`, `-`, `@`).
- **Supply chain & release verification:** Runtime npm dependencies (`npm audit`), Rust advisories (`cargo-audit`), static unsafe-DOM/secret checks, and `CODEOWNERS`-enforced PR review run in CI. Releases publish `SHA256SUMS.txt` checksums for verifying downloaded installers and CLI archives.
