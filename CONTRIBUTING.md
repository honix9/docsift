# Contributing to WispSeek

Thank you for your interest in contributing to **WispSeek**!

## Core Engineering Guardrails

WispSeek is intentionally engineered to stay **tiny, fast, disk-friendly, and 100% local**. Please keep these non-negotiable constraints in mind for all pull requests:

1. **Zero Bloat / Low Memory**:
   - No Electron, WebView2, CEF, or bundled multi-hundred-megabyte LLM runtimes.
   - Keep `wispseek-gui.exe` idle resident memory **< 5 MB PrivateBytes**.
2. **Permissive Licensing Only (`MIT OR Apache-2.0`)**:
   - No GPL/LGPL/AGPL crates or statically linked libraries.
   - Optional dynamic plugins (such as `pdfium.dll` Apache-2.0 or user-installed `7z.exe`) must always be loaded dynamically with graceful fallback.
3. **Zero Outbound Telemetry**:
   - WispSeek never phones home. Optional semantic reranking strictly enforces loopback-only (`127.0.0.1` / `[::1]` / `localhost`) endpoints.
4. **Disk-Friendly Design**:
   - Never duplicate full extracted text in SQLite (`bodies` tables are forbidden; use FTS5 `content=''` contentless index + metadata-only `files` table).
   - Default to explicit whitelist roots and honor `.wispseekignore` + battery-aware scheduling.

## Local Development & Verification

```powershell
# Format check
cargo fmt --all -- --check

# Lint (zero warnings enforced)
cargo clippy --all-targets -- -D warnings

# Full unit + integration test suite
cargo test --verbose

# Or run the full Windows CI script:
powershell -ExecutionPolicy Bypass -File scripts/ci.ps1
```

## Pull Request Checklist

- [ ] Concise docstrings on all new public items.
- [ ] Errors classified cleanly; no `TODO` or `FIXME` left in source.
- [ ] Unit or integration test covering the new behavior or bug fix.
- [ ] `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` all pass.
- [ ] Any architectural trade-off documented in [DECISIONS.md](DECISIONS.md).
