# WispSeek (轻觅) v0.3.1 — Privacy-First Native Auto-Updater

WispSeek **v0.3.1** adds a zero-bloat, privacy-respecting native auto-updater for Windows (Installed Full/Lite and Portable Full/Lite), while keeping every local search improvement from v0.3.0 intact.

---

## What's New in v0.3.1

### 1. Native WinHTTP Auto-Updater (Zero Heavy Dependencies)
- Built directly on Windows `WinHTTP` (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`), automatically inheriting Windows system proxy, PAC, and TLS certificates with only ~42 KB CLI overhead.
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
| `WispSeek-Setup-0.3.1-x64-Full.exe` *(Recommended · Full PDFium Installer)* | 7.31 MB | `1947eb9c77808a4a3f3c056920611b8028e68b3e1af19bda2b82a87ceb80f7a2` |
| `WispSeek-Setup-0.3.1-x64-Lite.exe` *(Lite Installer)* | 4.56 MB | `e4266b1869e87ea758df73d5a8d1a1cb4be5c89c0a3d7db93b07e0f4cd0c97b1` |
| `WispSeek-0.3.1-windows-x64-full-pdfium.zip` *(Portable · Full PDFium)* | 9.20 MB | `61a31ea7fcaec53e53cfb19a685ae8b1fda847ecdfa3754fadcf3d417302cd6e` |
| `WispSeek-0.3.1-windows-x64-portable.zip` *(Portable · Lite)* | 5.40 MB | `22a9ba4870b40dba41484e9d4d0d4b35c7d2f5461dbb6b5767334198dd4459b7` |
| `SHA256SUMS.txt` | 415 B | Checksum manifest |
