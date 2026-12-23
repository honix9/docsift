# Changelog

All notable changes to **WispSeek** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Semantic Versioning.

---

## [0.2.0] — 2026-12-23 (Aesthetic Overhaul, Master-Detail Reader & Smart Full-Disk Dual-Layer Index)

### Added
- **Native Aesthetic Overhaul ("Archival Vellum & Prussian Ink" / "Darkroom Loupe & Cobalt Blueprint")**:
  - Anti-aliased GDI+ vector chrome (`gfx.rs`), double-buffered `WM_PAINT`, cohesive Light & Dark theme token system (`theme.rs`), custom-drawn virtual ListView headers & rows, micro file-type badges (`PDF`/`DOC`/`XLS`/`PPT`/`MD`/`SRC`/`IMG`/`VID`/`AUD`/`CAD`/`APP`/`FILE`), and redesigned Settings dialog.
- **AnyTXT-Inspired Side-by-Side Master-Detail Workbench & 3-Mode Document Reader**:
  - Default **Left-Right Split Workbench** with rich multi-line result cards (badge + filename + size, 2-line highlighted snippet, parent path + date) and resizable vertical splitter, plus one-click toggle (`上下分栏` / `左右分栏`) to switch back to classic 5-column stack anytime.
  - **2-Line Document Dossier Header** (`打开文件` / `目录` / `复制` + full path/metadata) and **3-Mode Reading Strip**:
    - **`全文预览`**: automatic word wrap (`EM_SETTARGETDEVICE`), styled `--- [...] ---` section/page/sheet banners, warm optical highlights, and 32-bit `EM_EXLINEFROMCHAR` auto-scroll positioning the first match ~3 lines below top.
    - **`命中汇总 (N)`**: stacked all-matches context overview (±2 surrounding lines, coalesced windows, clickable navigation).
    - **`原页预览`**: full-pane high-resolution PDF page (`pdfium.dll`) & Image (`gdiplus.dll`) viewer with page controls and auto page sync.
  - Structured preview extraction for Excel (`calamine` sheet tables with `--- [工作表: ...] ---` & `  |  ` columns), natural-sorted PPT slides, OFD pages, and DOCX tables.
- **Smart Full-Disk Dual-Layer Indexing (Plan B — Full-Disk Filename Fallback + Full-Text Docs)**:
  - **All-files filename & pinyin fallback** (`index_all_filenames`, default ON): non-text files (`.mp4`, `.dwg`, `.psd`, `.exe`, images with OCR off) are indexed by filename & pinyin with zero body reads on the fast lane, paired with archival file dossier previews.
  - **Local Drive Discovery & One-Click Full-Disk (`src/disks.rs`)**: native Win32 fixed drive checkboxes + one-click **`一键全盘`** in Settings.
  - **Anti-Storm System Drive Watching & Windows Special-Dir Skipping**: `C:\` watch targets automatically expand to non-excluded user folders (`Desktop`, `Documents`, `Downloads`, etc.) and custom top-level folders, skipping `Windows`, `Program Files`, `AppData`, NTFS junctions (`ReparsePoint`), `Hidden+System` OS dirs, dot-prefixed tool caches, and cloud-only placeholders (OneDrive/WPS Cloud).
- **P0 Core Desktop UX Upgrades**:
  - Non-blocking async document preview (`WM_PREVIEW_READY`) + 16-entry / 3 MiB LRU cache.
  - Search-box `↑` / `↓` / `Enter` / `Shift+Enter` navigation without losing typing focus.
  - Native Windows Shell OLE `CF_HDROP` drag-and-drop (`src/bin/wispseek-gui/drag.rs`).
  - Virtual infinite scroll pagination (`WM_LOAD_MORE_HITS`, up to 10,000 hits).
  - Clickable in-document match jump popover (`N / M`) + zero-console-flash subprocess spawning (`CREATE_NO_WINDOW`).

### Fixed
- **Zero-Freeze Concurrency**: Isolated background scans, file watcher writes, and periodic reconciles onto dedicated SQLite WAL writer connections so GUI search and interaction stay 100% responsive during 100,000+ file full-disk scans; moved watcher restarts off the UI thread.
- **Concurrent Upsert Safety**: Replaced plain `INSERT INTO files` with idempotent `ON CONFLICT(path) DO UPDATE ... RETURNING id` + deduplication and 30s WAL `busy_timeout`, eliminating `UNIQUE constraint failed: files.path` errors under concurrent full-disk scanning.
- **Safe Script Opening**: Opening `.js` / `.mjs` / `.vbs` / `.ps1` / `.bat` / `.cmd` / `.sh` files from search now opens in VS Code / Cursor / Notepad++ / Notepad instead of executing via Windows Script Host.

---

## [0.1.0] — 2026-12-20 (First Public Preview)

### Added
- **Core Local Full-Text Search Engine (Rust + SQLite FTS5)**:
  - Contentless FTS5 index (no duplicated raw `bodies` table; snippets read on demand), whitelist root directories, per-directory `.wispseekignore`, and zero-write `wispseek direct` mode.
  - Two-lane incremental indexing (Fast lane for text/Office/OFD/ebooks/small PDFs; Slow lane for image OCR & `>= 4 MiB` files), safe mid-scan cancellation, battery-aware deferral, optional NTFS USN change check, `wispseek optimize`, and `wispseek doctor` self-diagnostics.
- **Secret Firewall (`src/secrets.rs`)**:
  - Automatically skips sensitive credential/key files (`.env`, `.env.*` except `.example`/`.sample`/`.template`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa`, `id_ed25519`, `credentials.json`, `service-account*.json`, etc.) during scanning and blocks them in MCP `wispseek_read_excerpt`.
  - Redacts high-confidence inline secrets (PEM private keys, GitHub PATs, AWS keys, API keys, Slack/Google tokens, DB URLs with passwords) before FTS5 indexing, in search snippets, in `wispseek direct`, and in MCP outputs.
- **Format Extractors (Subprocess-Isolated)**:
  - Office/WPS/OFD/XMind (`.docx`, `.xlsx`, `.pptx`, `.doc`, `.xls`, `.xlsb`, `.ppt`, `.wps`, `.et`, `.dps`, `.odt`, `.ods`, `.odp`, `.rtf`, `.ofd`, `.xmind`), PDF (dynamic Apache-2.0 `pdfium.dll` + pure-Rust `lopdf` + WinRT scanned PDF OCR), images (WinRT offline OCR + EXIF), ebooks (`.epub`, `.mobi`, `.azw3`, `.prc`, `.chm`), email (`.eml`, `.msg`), `.ipynb`, `.sqlite`, source code (auto UTF-8/UTF-16/GB18030), and archives (`.zip` nested docs, `.7z`, `.tar`, `.tar.gz`, optional external `7z.exe`/`unrar.exe` for `.rar`).
- **Chinese & Power Search**:
  - Pinyin full-spelling and initials filename search, Traditional↔Simplified normalization with regional phrase mapping, boolean/phrase/prefix wildcard/linear-time regex, and inline operators (`ext:`, `path:`, `name:`, `size:`, `mtime:`, `/regex/`).
- **Minimalist Native Win32 Desktop GUI (`wispseek-gui.exe`)**:
  - Windows 11 ComCtl v6 Fluent UI (~3 MB idle PrivateBytes, zero Electron/WebView2), clean 3-button hero bar (`Refresh` / `Folders` / `⋯`), one-click category pill tabs, Light & Dark themes, live Chinese/English switching, native GDI+ image & PDFium Page-1 visual thumbnail previews, `Alt+Q` global hotkey, and Explorer folder context menu.
- **Offline MCP Server (`wispseek mcp`) & Loopback HTTP API (`wispseek serve`)**:
  - Stdio JSON-RPC 2.0 server with 5 tools + strictly loopback-only optional Hybrid BM25+RRF semantic reranker.
- **Hardening & Packaging**:
  - Adversarial malformed document fuzz tests (18 formats), query/ReDoS fuzz tests, legacy SQLite schema migration test, Lite & Full (PDFium) Inno Setup installers with zero-residue uninstall verification, Scoop & Winget manifest templates, and 3-OS GitHub Actions CI.
