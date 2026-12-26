<p align="center">
  <img src="assets/wispseek-logo-256.png" width="96" alt="WispSeek Logo" />
</p>

<h1 align="center">WispSeek</h1>

<p align="center">
  <strong>Lightweight, local-only full-text document search for Windows (~9 MB private RAM, native Rust + Win32)</strong><br/>
  SQLite FTS5 · Office / WPS / OFD / PDF / OCR · Cross-Format Document Diff · Built-in Secret Firewall &amp; Offline MCP · MIT OR Apache-2.0
</p>

<p align="center">
  <a href="README_ZH.md">中文文档 (README_ZH.md)</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="FAQ.md">FAQ</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="CODE_SIGNING.md">Code Signing &amp; Verification</a> ·
  <a href="THIRD_PARTY.md">Third-Party Licenses</a>
</p>

> **Current Release (`v0.3.7`)**: Pure-local Windows desktop document search workbench + offline CLI/MCP. Built on true contentless FTS5 (`content='', contentless_delete=1`), persistent isolated extraction workers (`--extract-worker-batch`), 4-lane priority indexing, non-blocking async search, cross-format document diff, Chinese whole-word boundary + code identifier precision, and Ed25519-verified opt-in updates.

---

## Screenshots

| Light Mode | Dark Mode |
|---|---|
| ![WispSeek Light Mode](assets/screenshot-light.png) | ![WispSeek Dark Mode](assets/screenshot-dark.png) |

---

## What WispSeek Does

- **Small footprint (~9 MB private RAM measured on Windows 11 x64)**: Pure Rust core (`rusqlite` bundled SQLite FTS5) + native Win32 UI (no Electron or WebView2). Installers weigh **4.8 MB (Lite)** or **7.5 MB (Full with dynamic `pdfium.dll`)**.
- **Disk-friendly 4-lane indexing & non-blocking search**:
  - Whitelist root folders (plus optional one-click drive selection) and per-directory `.wispseekignore` rules;
  - Contentless FTS5 design — does not duplicate raw document bodies in a separate table; snippets hydrate lazily for visible rows;
  - 4-lane priority scheduling (filename-only fallback → pure text/code → Office/WPS/OFD/PDF via persistent isolated worker pool → heavy `>= 4 MiB` & OCR), periodic non-blocking WAL checkpoints, battery-aware deferral, sleep/wake watcher recovery, and `wispseek optimize`.
- **Cross-Format Multi-Version Document Diff**:
  - Compare any two local documents across formats (`.docx` vs `.pdf`, `.wps` vs `.docx`, `.ofd` vs `.pdf`, `.md` vs `.txt`, etc.) completely offline with inline character & complete-number highlights, sibling version auto-suggestion, and one-click Markdown report copy.
- **Practical Chinese & Office format coverage** (binary parsers run inside isolated `--extract-worker-batch` subprocesses with 30s per-file timeout and 1 GB Windows Job Object memory cap):
  - Office & WPS/OFD: `.docx`, `.xlsx`, `.pptx`, `.doc`, `.xls`, `.xlsb`, `.ppt`, `.wps`, `.et`, `.dps`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`
  - PDF & OCR: Dynamic Apache-2.0 `pdfium.dll` (Full edition) or pure-Rust `lopdf` (Lite) + Windows built-in WinRT OCR for scanned PDFs and images (`.png`, `.jpg`, `.bmp`, `.tif`, `.gif`, `.webp` with EXIF)
  - Ebooks, Email & Dev Data: `.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`, `.eml`, `.msg`, `.ipynb`, `.sqlite`/`.sqlite3` (with self-index guard), plus source code/Markdown/CSV/JSON/logs (UTF-8/UTF-16/GB18030 detection)
  - Archives: `.zip` (including nested documents), `.7z`, `.tar`, `.tar.gz`, plus optional external `7z.exe`/`unrar.exe` lookup for `.rar`
  - Chinese search helpers: Pinyin full-spelling & initials filename recall (`cwbb` → `财务报表.xlsx`), Traditional↔Simplified normalization, CJK clause-break barrier, and whole-phrase multi-color highlights
- **Spotlight Quick Launcher (`Alt+Q`) & Secret Firewall**:
  - Frameless floating bar with Enter-to-search async query, Enter-to-open, and overwrite-safe Windows Open/Save file dialog path fill.
  - Automatically skips credential files (`.env`, `*.pem`, `*.key`, `id_rsa`, `credentials.json`, etc.) and redacts inline secrets before indexing, snippet display, or MCP responses.
- **Offline MCP Server (`wispseek mcp`) & Loopback API**:
  - Stdio JSON-RPC 2.0 server exposing `wispseek_search`, `wispseek_read_excerpt`, `wispseek_recent_files`, `wispseek_index_status`, and `wispseek_issue_files` for local AI tools.

---

## Lite vs Full Edition (Windows, `v0.3.7`)

| Edition | Installer | Portable Zip | PDF Engine & Preview |
|---|---:|---:|---|
| **Full (PDFium)** | 7.5 MB | 10.0 MB | Bundles dynamic `pdfium.dll` (Apache-2.0) for CJK/CID PDF extraction + native PDF page visual preview |
| **Lite** | 4.8 MB | 6.2 MB | Zero external DLLs; uses pure-Rust `lopdf` + WinRT OCR for scanned PDFs (drop `pdfium.dll` next to exe anytime to upgrade) |

---

## Format Support Matrix & Known Limits

All binary parsers run inside isolated worker subprocesses (30s timeout + 1 GB Windows Job Object memory cap) so a malformed file never crashes the GUI or corrupts the index.

| Category | Formats | Support Depth | Known Limits |
|---|---|---|---|
| **Plain Text & Code** | `.txt`, `.md`, `.rs`, `.py`, `.js`, `.ts`, `.go`, `.java`, `.c`/`.h`, `.json`, `.yaml`, `.toml`, `.csv`, `.log`, `.html`, `.xml`, `.tex`, etc. | **Native** (UTF-8 / UTF-16 / GB18030 detection) | Binary files with NUL bytes skipped; credential files (`.env`, `*.pem`, `*.key`, etc.) blocked by Secret Firewall |
| **Modern Office, WPS & OFD** | `.docx`, `.xlsx`, `.pptx`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`, `.wps`/`.et`/`.dps` (XML/ZIP) | **Native structured XML** | Password-encrypted documents are recorded as `encrypted` (cannot extract without key) |
| **Legacy OLE2 Office / WPS** | `.doc`, `.xls`, `.xlsb`, `.ppt`, legacy binary `.wps`/`.et`/`.dps` | **`.xls`/`.xlsb` native (`calamine`); `.doc`/`.ppt`/legacy `.wps` best-effort OLE2/CFB text recovery** | Complex legacy `.doc`/`.ppt` layouts or unusual encodings may have incomplete text compared to modern OOXML |
| **PDF** | `.pdf` | **Full**: dynamic Apache-2.0 `pdfium.dll` (CJK/CID + native page preview)<br>**Lite**: pure-Rust `lopdf`<br>**Scanned PDFs**: Windows WinRT OCR fallback | Scanned PDF OCR is capped at 30 pages/file by default; Lite `lopdf` has weaker CJK CID font coverage than Full PDFium |
| **Images (OCR & EXIF)** | `.png`, `.jpg`/`.jpeg`, `.bmp`, `.tif`/`.tiff`, `.gif`, `.webp` | **Windows WinRT offline OCR** + pure-Rust dimension/EXIF header parser (Linux/macOS falls back to `tesseract` if installed) | Skips tiny images `< 8 KB` by default; OCR accuracy depends on installed Windows OCR language packs |
| **Ebooks, Email & Dev Data** | `.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`, `.eml`, `.msg`, `.ipynb`, `.sqlite`/`.sqlite3` | **Native pure-Rust** (`.chm` optionally uses `7z.exe` if present; `.sqlite` skips self-index DBs) | DRM-encrypted ebooks and S/MIME-encrypted emails are not decrypted |
| **Archives** | `.zip` (including nested Office/text docs), `.7z`, `.tar`, `.tar.gz`/`.tgz`, `.rar` | **`.zip`/`.7z`/`.tar.gz` native**; **`.rar` via optional external `7z.exe`/`unrar.exe`** in `plugins/` or `PATH` | Zip-bomb decompression size cap enforced; `.rar` requires user-supplied `7z.exe` or `unrar.exe` |

---

## Windows SmartScreen & Integrity Verification

WispSeek release binaries are **currently unsigned** (Authenticode certificate application planned; see [CODE_SIGNING.md](CODE_SIGNING.md)). Windows Defender SmartScreen may display *"Windows protected your PC"* on first run.

1. **Verify integrity before running** against `SHA256SUMS.txt` and `SHA256SUMS.txt.sig` from the release:
   ```powershell
   Get-FileHash .\WispSeek-Setup-0.3.7-x64-Full.exe -Algorithm SHA256
   ```
2. **Proceed in SmartScreen**: click **More info** → **Run anyway**.
3. **Prefer building yourself?** Compile directly from source: `cargo build --release`.

---

## Reproducible Local Benchmarks

WispSeek ships a built-in benchmark subcommand so you can measure throughput and query latency directly on your own hardware:

```powershell
# Generates a synthetic corpus, indexes it, rescans with 0 changes, and runs 1,000 queries
wispseek bench --files 50000
wispseek bench --files 100000
```

Reference run on Windows 11 x64 (NVMe SSD, Release build):
- Synthetic text (`wispseek bench --files 50000`): initial index **5.55 s** (~9,009 files/s), 0-change rescan **2.33 s**, 1,000 queries **P50 3.69 ms / P95 10.20 ms**.
- Real isolated DOCX batch (`v0.3.6` persistent worker pool, 100 `.docx` files): **0.07 s** (~1,042 docs/s).
- Open-source multi-format golden benchmark ([`benchmarks/run_benchmark.ps1`](benchmarks/run_benchmark.ps1), 1,208 DOCX/WPS/XLSX/OFD/MD/Code files): cold index **0.24 s** (~4,998 docs/s), 0-change rescan **0.02 s**, DB **0.7 MB**, Golden queries **12/12 PASS**.

*Note: Real-world mixed corpora containing heavy PDFs and OCR images will index slower than plain text; 4-lane scheduling ensures filenames and standard documents become searchable before slow OCR/large files finish.*

---

## Quick Start

```powershell
# Index specific folders (whitelist mode)
wispseek index --db "%LOCALAPPDATA%\WispSeek\index.db" --roots "D:\Documents" "D:\Projects"

# Search with boolean operators or inline filters
wispseek search --db "%LOCALAPPDATA%\WispSeek\index.db" "ext:pdf,docx contract & 2026"

# Cross-format document diff
wispseek diff "D:\draft_v1.docx" "D:\final_v2.pdf" --markdown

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

## Experimental Features & Known Limitations

- **Experimental — Local Loopback Vector Search (`wispseek embed`)**: Optional semantic reranking and persistent vector storage backed by a user-supplied local loopback embedding endpoint (`Ollama` / `llama.cpp` on `127.0.0.1` / `localhost` / `::1`). Disabled by default.
- **Experimental — NTFS USN Volume Probe**: In elevated Windows sessions, WispSeek checks the NTFS USN Journal cursor to skip completely unmodified volumes; full USN record-level delta sync is not yet implemented, and non-admin sessions use standard parallel incremental scanning.
- **Cross-Platform GUI**: The native desktop GUI (`wispseek-gui`) currently targets Windows (Win32). Linux and macOS are supported via CLI, HTTP API (`wispseek serve`), and MCP (`wispseek mcp`).

---

## License

Dual-licensed under either of:

- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)
- **MIT License** ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option. All statically linked Rust crates are strictly permissive (MIT / Apache-2.0 / BSD / CC0 / Public Domain) with zero GPL/LGPL dependencies. See [THIRD_PARTY.md](THIRD_PARTY.md).
