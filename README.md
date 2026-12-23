<p align="center">
  <img src="assets/wispseek-logo-256.png" width="96" alt="WispSeek Logo" />
</p>

<h1 align="center">WispSeek</h1>

<p align="center">
  <strong>Lightweight, local-only full-text document search for Windows (with CLI/MCP across platforms)</strong><br/>
  Rust + SQLite FTS5 + native Win32 UI · Chinese Pinyin &amp; WPS/OFD · Built-in Secret Firewall &amp; Offline MCP · MIT OR Apache-2.0
</p>

<p align="center">
  <a href="README_ZH.md">中文文档 (README_ZH.md)</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="FAQ.md">FAQ</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="THIRD_PARTY.md">Third-Party Licenses</a>
</p>

> **Status (`v0.3.0`)**: Pure-local Windows desktop search workbench + offline CLI/MCP. Features true contentless FTS5 (`content='', contentless_delete=1`), index-time Chinese word segmentation, multi-color optical highlights, aligned Excel/CSV grid view, PDF in-page highlight boxes, Spotlight Quick Launcher with overwrite-safe file dialog sync, and optional local loopback vector search.

---

## Screenshots

| Light Mode | Dark Mode |
|---|---|
| ![WispSeek Light Mode](assets/screenshot-light.png) | ![WispSeek Dark Mode](assets/screenshot-dark.png) |

---

## What WispSeek Does

WispSeek focuses on a practical combination that is rarely found in a single permissive open-source tool:

- **Small footprint & low idle memory**: Pure Rust core (`rusqlite` bundled SQLite FTS5) + native Win32 UI (no Electron or WebView2). Installers weigh **~4.5 MB (Lite)** or **~7.2 MB (Full with dynamic `pdfium.dll`)**; tray-idle memory trims automatically via `PRAGMA shrink_memory` + working-set trim (~5–15 MB on standard folders; ~25–55 MB PrivateBytes when actively browsing 230,000+ full-disk entries).
- **Disk-friendly indexing**:
  - Whitelist root folders only (no unsolicited full-drive crawling) and per-directory `.wispseekignore` rules.
  - Contentless FTS5 design — does not duplicate raw document bodies in a separate `bodies` table; snippets are read on demand when displaying hits.
  - Two-lane incremental scan (Fast lane for text/Office/OFD/ebooks/small PDFs; Slow lane for image OCR & `>= 4 MiB` files), battery-aware deferral on laptops, and `wispseek optimize` (`FTS5 optimize` + WAL truncate + `VACUUM`).
- **Practical Chinese & Office format coverage** (binary parsers run inside isolated `--extract-worker` subprocesses with timeouts and Windows Job Object memory caps):
  - Office & WPS/OFD: `.docx`, `.xlsx`, `.pptx`, `.doc`, `.xls`, `.xlsb`, `.ppt`, `.wps`, `.et`, `.dps`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`
  - PDF & OCR: Dynamic Apache-2.0 `pdfium.dll` (Full edition) or pure-Rust `lopdf` (Lite) + Windows built-in WinRT OCR for scanned PDFs and images (`.png`, `.jpg`, `.bmp`, `.tif`, `.gif`, `.webp` with EXIF)
  - Ebooks, Email & Dev Data: `.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`, `.eml`, `.msg`, `.ipynb`, `.sqlite`/`.sqlite3` (with self-index guard), plus source code/Markdown/CSV/JSON/logs (UTF-8/UTF-16/GB18030 detection)
  - Archives: `.zip` (including nested documents), `.7z`, `.tar`, `.tar.gz`, plus optional external `7z.exe`/`unrar.exe` subprocess lookup for `.rar`
  - Chinese search helpers: Pinyin full-spelling & initials filename recall (`cwbb` → `财务报表.xlsx`) and Traditional↔Simplified normalization
- **Secret Firewall (for local search & MCP safety)**:
  - Automatically skips sensitive credential files (`.env`, `.env.*` except `.env.example`/`.sample`/`.template`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa`, `id_ed25519`, `credentials.json`, `service-account*.json`, etc.) during scanning and blocks them in MCP `wispseek_read_excerpt`.
  - Redacts high-confidence inline secrets (PEM private keys, GitHub PATs, AWS keys, API keys, Slack/Google tokens, DB URLs with passwords) before FTS5 tokenization, in search snippets, and in MCP outputs.
- **Offline MCP Server (`wispseek mcp`) & Loopback API**:
  - Stdio JSON-RPC 2.0 server exposing `wispseek_search`, `wispseek_read_excerpt`, `wispseek_recent_files`, `wispseek_index_status`, and `wispseek_issue_files` for local AI tools.
  - Optional semantic reranker strictly restricted to loopback endpoints (`127.0.0.1` / `localhost` / `[::1]`).

---

## Lite vs Full Edition (Windows)

| Edition | Installer | Portable Zip | PDF Engine & Preview |
|---|---:|---:|---|
| **Full (PDFium)** | ~7.0 MB | ~8.6 MB | Bundles dynamic `pdfium.dll` (Apache-2.0) for CJK/CID PDF extraction + native PDF Page-1 thumbnail preview |
| **Lite** | ~4.3 MB | ~4.8 MB | Zero external DLLs; uses pure-Rust `lopdf` + WinRT OCR for scanned PDFs (drop `pdfium.dll` next to exe anytime to upgrade) |

---

## Format Support Matrix & Known Limits

All binary parsers run inside isolated `--extract-worker` subprocesses (30s timeout + 1 GB Windows Job Object memory cap) so a malformed file never crashes the GUI or corrupts the index.

| Category | Formats | Support Depth | Known Limits |
|---|---|---|---|
| **Plain Text & Code** | `.txt`, `.md`, `.rs`, `.py`, `.js`, `.ts`, `.go`, `.java`, `.c`/`.h`, `.json`, `.yaml`, `.toml`, `.csv`, `.log`, `.html`, `.xml`, `.tex`, etc. | **Native** (UTF-8 / UTF-16 / GB18030 detection) | Binary files with NUL bytes skipped; credential files (`.env`, `*.pem`, `*.key`, etc.) blocked by Secret Firewall |
| **Modern Office, WPS & OFD** | `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`, `.wps`/`.et`/`.dps` (XML/ZIP) | **Native structured XML** | Password-encrypted documents are recorded as `encrypted` (cannot extract without key) |
| **Legacy OLE2 Office / WPS** | `.doc`, `.xls`, `.xlsb`, `.ppt`, legacy binary `.wps`/`.et`/`.dps` | **`.xls`/`.xlsb` native (`calamine`); `.doc`/`.ppt`/legacy `.wps` best-effort OLE2/CFB text recovery** | Complex legacy `.doc`/`.ppt` layouts or unusual encodings may have incomplete text compared to modern OOXML |
| **PDF** | `.pdf` | **Full**: dynamic Apache-2.0 `pdfium.dll` (CJK/CID + Page-1 thumbnail)<br>**Lite**: pure-Rust `lopdf`<br>**Scanned PDFs**: Windows WinRT OCR fallback | Scanned PDF OCR is capped at 30 pages/file by default; Lite `lopdf` has weaker CJK CID font coverage than Full PDFium |
| **Images (OCR & EXIF)** | `.png`, `.jpg`/`.jpeg`, `.bmp`, `.tif`/`.tiff`, `.gif`, `.webp` | **Windows WinRT offline OCR** + pure-Rust dimension/EXIF header parser (Linux/macOS falls back to `tesseract` if installed) | Skips tiny images `< 8 KB` by default; OCR accuracy depends on installed Windows OCR language packs |
| **Ebooks, Email & Dev Data** | `.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`, `.eml`, `.msg`, `.ipynb`, `.sqlite`/`.sqlite3` | **Native pure-Rust** (`.chm` optionally uses `7z.exe` if present; `.sqlite` skips self-index DBs) | DRM-encrypted ebooks and S/MIME-encrypted emails are not decrypted |
| **Archives** | `.zip` (including nested Office/text docs), `.7z`, `.tar`, `.tar.gz`/`.tgz`, `.rar` | **`.zip`/`.7z`/`.tar.gz` native**; **`.rar` via optional external `7z.exe`/`unrar.exe`** in `plugins/` or `PATH` | Zip-bomb decompression size cap enforced; `.rar` requires user-supplied `7z.exe` or `unrar.exe` |

---

## Windows SmartScreen & SHA256 Verification

Because WispSeek is an independent open-source project without a paid commercial Authenticode code-signing certificate yet, Windows Defender SmartScreen may display *"Windows protected your PC"* on first run.

1. **Verify integrity before running** against `SHA256SUMS.txt` from the GitHub Release:
   ```powershell
   Get-FileHash .\WispSeek-Setup-0.1.0-x64-Full.exe -Algorithm SHA256
   ```
2. **Proceed in SmartScreen**: click **More info** → **Run anyway**.
3. **Prefer building yourself?** Compile directly from source with zero external build scripts: `cargo build --release`.

---

## Reproducible Local Benchmarks

Rather than relying on synthetic marketing claims, WispSeek ships a built-in benchmark subcommand so you can measure throughput and query latency directly on your own hardware:

```powershell
# Generates a synthetic corpus, indexes it, rescans with 0 changes, and runs 1,000 queries
wispseek bench --files 50000
wispseek bench --files 100000
```

Reference run on our dev machine (Windows 11 x64, NVMe SSD, Release build, synthetic UTF-8 text corpus):
- `wispseek bench --files 50000`: initial index **5.55 s** (~9,009 files/s), 0-change rescan **2.33 s**, cold start **13.9 ms**, 1,000 queries **P50 3.69 ms / P95 10.20 ms**.
- `wispseek bench --files 100000`: initial index **11.19 s** (~8,935 files/s), 0-change rescan **4.46 s**, cold start **18.4 ms**, 1,000 queries **P50 4.17 ms / P95 13.21 ms**.

*Note: Real-world mixed corpora containing heavy PDFs, Office files, and OCR images will index slower than plain synthetic text; Fast/Slow lane scheduling ensures text and Office files become searchable before slow OCR/large files finish.*

---

## Quick Start

```powershell
# Index specific folders (whitelist mode)
wispseek index --db "%LOCALAPPDATA%\WispSeek\index.db" --roots "D:\Documents" "D:\Projects"

# Search with boolean operators or inline filters
wispseek search --db "%LOCALAPPDATA%\WispSeek\index.db" "ext:pdf,docx contract & 2026"

# Zero-write direct search (no index DB created)
wispseek direct "HT-\d{4}" --roots "D:\Temp" --regex

# Self-diagnostics (SQLite quick_check, PDFium/OCR availability, missing roots)
wispseek doctor --db "%LOCALAPPDATA%\WispSeek\index.db"

# Compact FTS5 index & reclaim space
wispseek optimize --db "%LOCALAPPDATA%\WispSeek\index.db"

# Start offline MCP server over stdio
wispseek mcp --db "%LOCALAPPDATA%\WispSeek\index.db"
```

### Build from Source

```powershell
cargo build --release
# Windows builds target/release/wispseek.exe and target/release/wispseek-gui.exe
# Linux/macOS builds target/release/wispseek (CLI, HTTP API, MCP server)
```

---

## Known Limitations & Roadmap

- **CJK Tokenization**: Currently uses CJK character bigrams + Traditional/Simplified normalization (fast and tiny memory footprint, occasionally higher false positives on very short 2-char overlaps). Planned for `v0.2.0`: evaluate lazy/on-demand `jieba-rs` (MIT) segmentation while preserving `< 5 MB` GUI idle RAM.
- **Local Semantic Search**: Currently performs on-the-fly RRF reranking via an optional local loopback embedding server (`Ollama` / `llama.cpp`). Planned for `v0.2.0`: persistent in-DB vector indexing via `sqlite-vec` (MIT/Apache-2.0).
- **Cross-Platform GUI**: The native desktop GUI (`wispseek-gui`) currently targets Windows (Win32). Linux and macOS are supported via CLI, HTTP API (`wispseek serve`), and MCP (`wispseek mcp`).

---

## License

Dual-licensed under either of:

- **MIT License** ([LICENSE-MIT](LICENSE-MIT))
- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE))

at your option. All statically linked Rust crates are strictly permissive (MIT / Apache-2.0 / BSD / CC0 / Public Domain) with zero GPL/LGPL dependencies. See [THIRD_PARTY.md](THIRD_PARTY.md).
