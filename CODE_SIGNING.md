# Code Signing & Verification Policy

## Current Status: Unsigned (Application Planned)

WispSeek release binaries are **currently unsigned** (no Windows Authenticode code-signing certificate has been issued yet; an open-source signing application with the SignPath Foundation is planned).

Because the installer is currently unsigned, Windows Defender SmartScreen may display *"Windows protected your PC"* on first run:
1. Verify the file checksum and Ed25519 signature below before running.
2. In the SmartScreen prompt, click **More info** → **Run anyway**（中文界面：**更多信息** → **仍要运行**）.
3. Or build directly from source with `cargo build --release`.

## Integrity & Offline Signature Verification

Every official release (`v0.3.5+`) publishes both:
- `SHA256SUMS.txt` — SHA-256 hashes of all installers and portable ZIP archives.
- `SHA256SUMS.txt.sig` — offline Ed25519 signature over `SHA256SUMS.txt` verifiable against WispSeek's embedded 32-byte release public key (`5ae9b1d3b1e76ee2556d91114dfb5e114dd149536b86106fcd2b6e1a1dfb1e7f`).

```powershell
# Verify installer SHA-256 against SHA256SUMS.txt
Get-FileHash .\WispSeek-Setup-0.3.7-x64-Full.exe -Algorithm SHA256

# Verify SHA256SUMS.txt against SHA256SUMS.txt.sig using WispSeek CLI
wispseek sign --verify .\SHA256SUMS.txt .\SHA256SUMS.txt.sig
```

## Maintainers & Release Workflow
- **Maintainers**: Repository owners of [`honix9/wispseek`](https://github.com/honix9/wispseek) who review changes and publish tagged releases from `main`.
- **Signing Key Hygiene**: The Ed25519 release private key is stored offline outside the repository; future Authenticode signing (once approved) will only sign tagged builds produced by reproducible CI pipelines.

## SignPath Foundation Application Readiness (Non-Blocking)
Checklist aligned with the [SignPath Open Source requirements](https://signpath.org/open-source):
- [x] Public repository with OSI-approved license (`MIT OR Apache-2.0`, GitHub SPDX verified).
- [x] Public signing & privacy policy published in [`CODE_SIGNING.md`](CODE_SIGNING.md).
- [x] Reproducible 3-OS GitHub Actions CI (`ci.yml`) and gated release pipeline (`release.yml`).
- [ ] Submit application form at `https://signpath.org/open-source` (pending approval — does not block releases).

## Privacy Policy
WispSeek is a **100% local, offline-first desktop document search engine**:
- **Zero Telemetry**: WispSeek does not collect, store, or transmit analytics, crash dumps, search queries, document contents, or hardware identifiers.
- **Strictly Opt-In Network Access**:
  - Automatic update checks are **disabled by default** (`update.auto_check = false`). When manually triggered or opted in, WispSeek only contacts HTTPS 443 allowlisted release endpoints (domestic GitCode mirror `honix/wispseek` with mandatory Ed25519 verification, or official GitHub Releases `honix9/wispseek`) and strictly checks `SHA256SUMS.txt` before applying any update.
  - Optional experimental local semantic reranking strictly enforces loopback-only addresses (`127.0.0.1`, `localhost`, `::1`).
- **Secret Firewall**: Credential files (`.env`, `.pem`, `.key`, etc.) are never indexed, and inline secrets are redacted before FTS5 tokenization, snippet display, or local MCP responses.
