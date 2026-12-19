# Security Policy

## Reporting a Vulnerability

If you discover a security issue in Blaze, please open a private security advisory on GitHub (or avoid posting sensitive details in public issues).

## Security Design Notes

- **API keys:** Training platform API keys (e.g., Intervals.icu) are stored in the operating system's native credential store via `keyring` (macOS Keychain, Windows Credential Manager, Linux Secret Service) — never in plaintext config files or logs.
- **No telemetry:** Blaze sends zero analytics or usage telemetry. Network calls go only to training providers you explicitly configure and map tile servers when viewing GPS routes.
- **Path safety:** Watch file transfers reject `..` path traversal and verify CRC32 read-back integrity on writes.
