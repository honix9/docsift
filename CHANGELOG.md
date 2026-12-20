# Changelog

All notable changes to **DocSift** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Semantic Versioning.

---

## [0.1.0] — 2026-12-20 (First Public Preview)

### Added
- **Core Local Full-Text Search Engine (Rust + SQLite FTS5)**:
  - Contentless FTS5 index (no duplicated raw `bodies` table; snippets read on demand), whitelist root directories, per-directory `.docsiftignore`, and zero-write `docsift direct` mode.
  - Two-lane incremental indexing (Fast lane for text/Office/OFD/ebooks/small PDFs; Slow lane for image OCR & `>= 4 MiB` files), safe mid-scan cancellation, battery-aware deferral, optional NTFS USN change check, `docsift optimize`, and `docsift doctor` self-diagnostics.
- **Secret Firewall (`src/secrets.rs`)**:
  - Automatically skips sensitive credential/key files (`.env`, `.env.*` except `.example`/`.sample`/`.template`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa`, `id_ed25519`, `credentials.json`, `service-account*.json`, etc.) during scanning and blocks them in MCP `docsift_read_excerpt`.
  - Redacts high-confidence inline secrets (PEM private keys, GitHub PATs, AWS keys, API keys, Slack/Google tokens, DB URLs with passwords) before FTS5 indexing, in search snippets, in `docsift direct`, and in MCP outputs.
- **Format Extractors (Subprocess-Isolated)**:
  - Office/WPS/OFD/XMind (`.docx`, `.xlsx`, `.pptx`, `.doc`, `.xls`, `.xlsb`, `.ppt`, `.wps`, `.et`, `.dps`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`), PDF (dynamic Apache-2.0 `pdfium.dll` + pure-Rust `lopdf` + WinRT scanned PDF OCR), images (WinRT offline OCR + EXIF), ebooks (`.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`), email (`.eml`, `.msg`), `.ipynb`, `.sqlite`, source code (auto UTF-8/UTF-16/GB18030), and archives (`.zip` nested docs, `.7z`, `.tar`, `.tar.gz`, optional external `7z.exe`/`unrar.exe` for `.rar`).
- **Chinese & Power Search**:
  - Pinyin full-spelling and initials filename search, Traditional↔Simplified normalization with regional phrase mapping, boolean/phrase/prefix wildcard/linear-time regex, and inline operators (`ext:`, `path:`, `name:`, `size:`, `mtime:`, `/regex/`).
- **Minimalist Native Win32 Desktop GUI (`docsift-gui.exe`)**:
  - Windows 11 ComCtl v6 Fluent UI (~3 MB idle PrivateBytes, zero Electron/WebView2), clean 3-button hero bar (`Refresh` / `Folders` / `⋯`), one-click category pill tabs, Light & Dark themes, live Chinese/English switching, native GDI+ image & PDFium Page-1 visual thumbnail previews, `Alt+Q` global hotkey, and Explorer folder context menu.
- **Offline MCP Server (`docsift mcp`) & Loopback HTTP API (`docsift serve`)**:
  - Stdio JSON-RPC 2.0 server with 5 tools + strictly loopback-only optional Hybrid BM25+RRF semantic reranker.
- **Hardening & Packaging**:
  - Adversarial malformed document fuzz tests (18 formats), query/ReDoS fuzz tests, legacy SQLite schema migration test, Lite & Full (PDFium) Inno Setup installers with zero-residue uninstall verification, Scoop & Winget manifest templates, and 3-OS GitHub Actions CI.
