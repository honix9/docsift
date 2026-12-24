# WispSeek (轻觅) v0.3.1 — Privacy-First Native Auto-Updater

WispSeek **v0.3.1** adds a zero-bloat, privacy-respecting native auto-updater for Windows (Installed Full/Lite and Portable Full/Lite), while keeping every local search improvement from v0.3.0 intact.

---

## What's New in v0.3.1

### 1. Native WinHTTP Auto-Updater (Zero Heavy Dependencies)
- Built directly on Windows `WinHTTP` (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`), automatically inheriting Windows system proxy, PAC, and TLS certificates with only ~42 KB CLI overhead.
- **Zero-Rate-Limit Fallback**: automatically falls back to `github.com/.../releases/latest` `302` redirect detection whenever `api.github.com` returns HTTP 403/429 (common on shared VPN/proxy exit IPs).
- **Strict Security**:
  - Enforces HTTPS-only and a strict GitHub host allowlist (`api.github.com`, `github.com`, `*.githubusercontent.com`) across both initial requests and every manual redirect hop.
  - Verifies every downloaded package against `SHA256SUMS.txt` using pure-Rust FIPS 180-4 SHA-256 before executing; mismatches are rejected and deleted automatically.
- **Edition-Aware Seamless Upgrade**:
  - Auto-detects `Installed Full` / `Installed Lite` / `Portable Full` / `Portable Lite` so Full (PDFium) editions never downgrade to Lite.
  - **Installed Editions**: runs UAC-free silent Inno Setup upgrade (`/VERYSILENT /CLOSEAPPLICATIONS /WISPSEEK_AUTOUPDATE=1`) and automatically relaunches the updated GUI while preserving `%LOCALAPPDATA%\WispSeek\index.db`.
  - **Portable Editions**: validates ZIP entries against path traversal, performs atomic `.old` binary replacement (with automatic rollback on failure), relaunches with `--cleanup-old`, and cleans up `.old` leftovers cleanly with zero console flashes.

### 2. Privacy-First UX & CLI Entry
- **Auto-check OFF by default**: respects WispSeek's offline-first promise — zero background network calls unless you enable **「启动时自动检查新版本」** in Settings (throttled to at most once every 24h, GitHub Releases API only, zero telemetry).
- **Non-Intrusive Update Notification**: available updates appear as a clickable footer pill (`↑ 新版本 vX.Y.Z`) without modal popups interrupting search.
- **Dedicated Native Update Dialog**: displays Release Notes, edition & size info, live download progress & cancel, skip-version persistence, and direct GitHub page fallback.
- **Multiple Entry Points**: `...` menu, system tray menu, Settings footer button, and CLI `wispseek update [--check] [--json]`.

---

## Downloads & SHA-256 Verification

| File | Size | SHA-256 |
|---|---:|---|
| `WispSeek-Setup-0.3.1-x64-Full.exe` *(Recommended · Full PDFium Installer)* | 7.31 MB | `58fcfb6432c3b2b0fb5009ad14d53b7494d6cced785e7e1d62f661d19a9695de` |
| `WispSeek-Setup-0.3.1-x64-Lite.exe` *(Lite Installer)* | 4.56 MB | `badf2f79a62184d9bd535e1b712f14773caf3add90261a2624764a72f821ef48` |
| `WispSeek-0.3.1-windows-x64-full-pdfium.zip` *(Portable · Full PDFium)* | 9.20 MB | `901228480b53d172147ec13263cda1ca10f1ad42a8d679e42bdd9ebaae3dd4dd` |
| `WispSeek-0.3.1-windows-x64-portable.zip` *(Portable · Lite)* | 5.40 MB | `af4410c7e87bd641435cf13c5f827c59bed3c4e2c375feb9dde2d22b3780fe05` |
| `SHA256SUMS.txt` | 415 B | Checksum manifest |
