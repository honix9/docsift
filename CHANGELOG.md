# Changelog

All notable changes to **WispSeek** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Semantic Versioning.

---

## [0.3.7] — 2026-12-26 (Code Identifier Recall, Watcher Pruning, Golden Baseline & Open-Source Benchmark)

### Added
- **`camelCase` / `PascalCase` / `Acronym` / `snake_case` Identifier Recall (`src/tokenizer.rs`, `src/query.rs`)**:
  - Splits mixed-case code identifiers at case and acronym boundaries (`getUserProfile` → `get user profile`, `HTTPTimeoutMs` → `http timeout ms`, `OrderController` → `order controller`) while keeping the compound token intact and avoiding bloat on normal prose or `ISO27001`/`f001`.
  - Uses backward-compatible query expansion (`("userprofile" OR "user profile")`) so existing index databases never require a forced rebuild and cross-convention queries (`UserProfile` ↔ `user_profile`, `HTTPTimeout` ↔ `HTTP_TIMEOUT_MS`) work immediately.
- **Deterministic Golden Baseline Regression Suite (`tests/golden_baseline.rs`) & 3-OS Green CI (`.github/workflows/ci.yml`, `release.yml`)**:
  - Added programmatic synthetic DOCX/WPS/XLSX/OFD/PDF/MD/TXT/Code corpus testing 22 fixed queries (Chinese phrase recall, pinyin, Traditional→Simplified, 4 anti-noise traps, code identifiers), incremental update idempotency, and rename/move/delete convergence.
  - Added blocking CI verification gate before release builds; verified all-green across `ubuntu-latest`, `macos-latest`, and `windows-latest`.
- **Open-Source Reproducible Benchmark (`benchmarks/run_benchmark.ps1`) & Multi-File Winget Manifest**:
  - Published zero-dependency PowerShell benchmark script generating real multi-format documents and reporting honest live host RAM alongside Windows Search / AnyTXT if present.
  - Added `winget validate`-verified multi-file Winget community manifests (`en-US` + `zh-CN`).

### Fixed
- **Watcher Event Coalescing, `mtime/size` Pruning & Deleted-Directory Cleanup (`src/watcher.rs`, `src/index.rs`)**:
  - Added `(size, mtime, inode, fast_hash)` unchanged pruning inside `upsert_or_remove_path` to eliminate redundant Office/PDF re-extraction on spurious OS touch events.
  - Filtered read-only `Access` events and transient Office/WPS lock & browser partial files (`~$*`, `~WRL*.tmp`, `*.tmp`, `*.crdownload`, `*.part`), added `max_coalesce` cap to prevent log-write starvation, and added immediate prefix cleanup when a watched directory is deleted or moved away.
- **Credibility & License Alignment (`CODE_SIGNING.md`, `LICENSE-APACHE`, `LICENSE-MIT`, `README*.md`)**:
  - Aligned GitHub SPDX license detection (`Apache-2.0` / `MIT OR Apache-2.0`), unified documentation claims with measured numbers (`~9 MB` private RAM), and explicitly documented unsigned SmartScreen guidance and Ed25519 verification.

---

## [0.3.6] — 2026-12-25 (Engineering Floor Hardening: Persistent Worker Pool, 4-Lane Indexing, Instant Diff & Smooth Alt+Q)

### Added
- **Persistent Isolated Extractor Worker Pool (`src/subproc.rs`, `src/cli.rs`, `src/index.rs`)**:
  - Added `--extract-worker-batch` framed stdio protocol and `PersistentWorker` reusing up to 4 isolated worker processes across bulk Office/WPS/OFD/PDF/Archive indexing—eliminating tens of thousands of per-file `CreateProcessW` and `pdfium.dll` reload overheads (**1,042 DOCX/s** measured in release) while preserving full OS crash isolation, 1 GiB Windows Job Object memory caps, per-file hard timeouts, automatic crash/hang respawn, and proactive 250-task hygiene recycling.
- **Parallel Directory Scanner & Zero-Waste Syscalls (`src/scanner.rs`)**:
  - Eliminated 3 redundant `.wispseekignore` pre-stat syscalls per directory and cached Windows cloud-placeholder flags directly from directory-walk metadata (eliminating hundreds of thousands of `symlink_metadata` calls on large drives).
  - Added bounded 4-thread parallel subtree traversal with streaming discovery progress.
- **4-Lane Priority Indexing & Periodic Non-Blocking WAL Checkpoints (`src/index.rs`)**:
  - Split scanning into **Lane 0 (filename-only fallback, 2,000 rows/batch)** → **Lane 1 (pure text/code, 512 rows/batch)** → **Lane 2 (persistent worker pool Office/PDF/Archive, 64 rows/batch)** → **Lane 3 (heavy ≥4 MiB & OCR)**, so full-disk filename/pinyin search becomes usable within seconds before heavy docs finish.
  - Added periodic `PRAGMA wal_checkpoint(PASSIVE)` every 5,000 committed rows to prevent WAL bloat during massive full-disk scans.
- **Windows Sleep / Wake Self-Healing (`src/bin/wispseek-gui/main.rs`)**:
  - Handles `WM_POWERBROADCAST` resume events by quietly restarting directory watchers and running an incremental reconcile after a 5-second settle delay.

### Fixed
- **Instant Cross-Format Diff Window Launch (`src/diff.rs`, `src/bin/wispseek-gui/diff_ui.rs`, `main.rs`)**:
  - Eliminated multi-second stall when clicking「对比」by moving sibling version suggestion off the UI thread, replacing 200 redundant `Path::is_file()` syscalls with cached `DirEntry::file_type()`, reusing a process-cached `Gdip` instance, extracting both documents in parallel (`thread::scope`), and computing diffs off the UI thread.
- **Zero-Stutter `Alt+Q` Quick Launcher Chinese Typing (`src/bin/wispseek-gui/launcher.rs`)**:
  - Removed keystroke 90 ms synchronous debounce search that stuttered during Chinese IME input; switched to explicit **Enter to search (async WAL reader + `skip_heavy_snippets: true`) → Enter again to open / fill file dialog**, with live searching / empty status rows.

---

## [0.3.5] — 2026-12-25 (Domestic GitCode Mirror Auto-Fallback & Ed25519 Offline Signature Verification)

### Added
- **Domestic China Update Mirror + Automatic GitHub Fallback (`src/updater.rs`, `src/cli.rs`, `update_ui.rs`, `main.rs`)**:
  - Added official domestic mirror support (`https://gitcode.com/honix/wispseek`) with 4-second fast failover to official GitHub Releases (`honix9/wispseek`). Users on corporate/office networks in China can check and download updates directly at multi-MB/s without proxy or GitHub timeouts.
  - Added Settings toggle (`更新源：国内镜像优先（自动回退）` / `仅 GitCode 国内镜像` / `仅 GitHub 官方`) persisted under `update.source`, plus CLI flag `wispseek update --source auto|gitcode|github`.
  - Update dialog displays active mirror & offline verification badge (`GitCode 国内镜像（Ed25519 离线验签）` / `GitHub 官方源`).
- **Mandatory Ed25519 Offline Release Signature Verification (`src/updater.rs`, `src/cli.rs`)**:
  - Embedded official 32-byte Ed25519 verifying public key (`RELEASE_VERIFY_PUBKEY`) into WispSeek (`ed25519-dalek` strict RFC 8032 verification).
  - Every release now publishes `SHA256SUMS.txt.sig` alongside `SHA256SUMS.txt`. All domestic mirror downloads **must** pass offline Ed25519 verification before verifying package SHA-256 and applying updates—guaranteeing mirror security identical to GitHub official releases.
  - Added `wispseek sign --pubkey|--key|--verify` CLI utilities and `scripts/publish-gitcode.ps1` dual-publish automation.

### Fixed
- **Tray-Safe Silent Installer Upgrades (`installer/wispseek.iss`, `installer/wispseek-full.iss`)**:
  - Added `PrepareToInstall` cleanup so upgrading over a tray-minimized `wispseek-gui.exe` never stalls on locked executables.

---

## [0.3.4] — 2026-12-25 (Non-Blocking Async Two-Phase Search, Explicit Search Button & Chinese Whole-Word Precision)

### Added
- **Explicit Apple System Blue「搜索」Primary Button (`main.rs`)**:
  - Replaced auto-search-on-keystroke debounce with an explicit blue `搜索` button beside the search capsule (press `Enter` or click `搜索` to execute; clearing input returns immediately to the welcome screen; clicking category/filter/facet controls re-runs the active search). Friendly for deliberate / slow Chinese IME typing without premature mid-word searches.
- **Two-Phase Non-Blocking Async Search & Scroll-Driven Snippet Hydration (`src/index.rs`, `main.rs`)**:
  - Moved `perform_search()` and `load_more_hits()` completely off the Win32 UI thread onto dedicated SQLite WAL reader connections with generation-based cancellation (`search_gen`), eliminating UI freezes and `(未响应)` even while full-disk indexing writes concurrently.
  - Added `SearchFilter.skip_heavy_snippets` so Stage-A FTS5 lookup returns ranked Top-200 hits in **milliseconds** instead of spawning 200 sequential PDF/Office subprocesses synchronously.
  - Added Stage-B viewport-first 3-worker concurrent snippet hydration with a bounded 64-entry / 4 MiB `(path, mtime)` LRU cache, live per-row repaint (`LVM_REDRAWITEMS`), and on-demand hydration when scrolling directly to rows 65..200+.
- **Live Searching Status & Dynamic Unclipped Result Telemetry (`main.rs`)**:
  - Displays Apple Blue `搜索中...` inside the search capsule and `正在检索「xxx」...` in the empty stage while a search is running, plus `正在提取命中片段...` on pending result cards.
  - Replaced the hardcoded `108 dip` telemetry width with dynamic `GetTextExtentPoint32W` measurement synced with the search edit box right margin, and smart `ms` / `s` units so large hit counts (`12,345 项 · 42 ms`) are never clipped even at minimum window width (840px).

### Fixed
- **Chinese Whole-Word Precision & Highlight Purity (`src/tokenizer.rs`, `src/query.rs`, `src/index.rs`)**:
  - Fixed `collect_highlight_terms` to preserve whole user-entered phrases (`年会`, `丹东港`) instead of pushing split single CJK characters into multi-color highlight slots—eliminating single-character rainbow confetti and unrelated lone-character snippet highlights.
  - Added a lightweight CJK clause-break barrier (`xbk`) in `fts_tokens` / `filename_fts_tokens` whenever CJK runs are separated by punctuation, brackets, whitespace, or newlines, preventing false phrase bridges such as `2025年，会上` matching `年会`.
  - Enabled trailing FTS5 prefix on 3+ char CJK proper nouns ending in an unmerged single char (`丹东港` → `"丹 东 港*"`) so compound continuations like `丹东港口有限公司` recall cleanly without matching unrelated `辽宁港口`.
  - Preserved `TOKENIZER_VERSION = "nfkc-cjk-seg-v2"` so large existing indexes are **not** forced to rebuild on upgrade, while Stage-B `SnippetHydration::FalsePositive` automatically filters legacy cross-punctuation noise rows on the fly.

---

## [0.3.3] — 2026-12-25 (Cross-Format Document Diff, 10-Second Onboarding, Facet Chips & Preview Ctrl+F)

### Added
- **Cross-Format Multi-Version Document Diff (`src/diff.rs`, `src/bin/wispseek-gui/diff_ui.rs`)**:
  - Compare any two local documents across **different formats** (`.docx` vs `.pdf`, `.wps` vs `.docx`, `.ofd` vs `.pdf`, `.xlsx` vs `.csv`, `.md` vs `.txt`, etc.) completely offline using WispSeek's isolated extraction pipeline.
  - **Apple HIG Native Diff Workbench**: Side-by-Side (`左右对照`) and Unified (`上下合并`) views, `仅看差异` folding of unchanged blocks, `忽略空白排版` cross-format normalization, Myers line diff + adjacent modified-line pairing with **inline character & complete-number boundary highlights** (e.g. `120` → `158`), `⇄` swap, `F7`/`Shift+F7` hunk navigation, `Ctrl+Wheel` zoom, drag-and-drop files onto Left/Right sides, real-time Light/Dark theme sync, and one-click **Copy Markdown Diff Report**.
  - **Smart Sibling Version Discovery**: strips Chinese/English draft/final suffixes (`_初稿`, `_终稿`, `_审定版`, `_v2`, `(2)`, dates) to suggest likely counterpart versions right in the results context menu (`一键对比疑似版本：「xxx」`).
  - **Multiple Frictionless Entrypoints**: multi-select 2 hits → right-click `一键对比选中的 2 份文档`; Preview header `对比` button; `...` menu; global `Ctrl+D`; CLI `wispseek diff <left> <right> [--json] [--markdown] [--exact-ws]`; GUI launch flag `wispseek-gui --diff <left> <right>`.
- **10-Second Quick-Start Onboarding (`src/disks.rs`, `main.rs`)**:
  - Empty-state primary Apple Blue pill `极速开始（桌面 + 文档 + 下载）` automatically resolves direct & OneDrive-redirected user folders and starts indexing in one click, alongside `自选目录 / 全盘...`.
  - Demoted Settings local vector/Ollama panel to an optional advanced section (`高级 · 可选本地向量搜索（普通办公可忽略）`).
- **Sidebar Smart Result Facet Chips (`src/bin/wispseek-gui/facets.rs`)**:
  - Automatically summarizes Top-3 file extensions + Top-2 parent folders as clickable Apple rounded filter pills above search results (`hits >= 6` or facet active) without mutating query text.
- **Preview In-Document Find Bar (`src/bin/wispseek-gui/preview_find.rs`)**:
  - Dedicated `Ctrl+F` (inside preview) / `Ctrl+Shift+F` (global) / Mode Bar `页内查找` secondary search bar with live match counter (`current / total`), `Enter`/`Shift+Enter` navigation, and `Esc` close restoring global multi-color highlights.
- **Open-Source Trust & Distribution Docs (`CODE_SIGNING.md`, `docs/DISTRIBUTION_GUIDE.md`)**:
  - Added SignPath Foundation code-signing policy and step-by-step Winget / Scoop / SignPath distribution documentation.

---

## [0.3.2] — 2026-12-24 (Apple HIG macOS Finder & Notes Workbench Redesign)

### Changed
- **Apple HIG Visual Redesign (`theme.rs`, `gfx.rs`, `main.rs`)**:
  - **Semantic Light & Dark Palettes (WCAG AA >= 4.5:1)**: `#F5F5F7` soft macOS sidebar/toolbar + `#FFFFFF` pure archival reading sheet + `#007AFF`/`#0071EC` Apple System Blue in Light Mode; `#1C1C1E` elevated sidebar/chrome + `#141416` calm dark paper + `#0A84FF`/`#0974DF` Dark System Blue in Dark Mode.
  - **Full-Pill Spotlight Search Capsule & Borderless Toolbar**: recessed `#E9E9EE` resting search capsule elevating to pure `#FFFFFF` with soft drop shadow and crisp `2px` Apple Blue focus ring when active; borderless quiet toolbar pills (`索引目录`, `...`, and right-side filters).
  - **Authentic Apple Recessed Segmented Controls (`NSSegmentedControl`)**: both Category Scope Bar (`全部 / 办公文档 / 纯文本 / 图片 / 压缩包`) and Preview Mode Bar (`全文预览 / 命中汇总 / 原页预览`) upgraded from underline tabs to recessed tracks (`#E5E5EA` / `#2C2C2E`) with floating shadow-lifted active capsules and vertical micro-dividers.
  - **Finder / Notes Inset Rounded Result Cards & 1px Thin Split Divider**: left results list moves onto calm sidebar tone with `8px`-inset `10px`-radius soft-blue selection pills and inset hairline separators; vertical split divider refined to Apple HIG 1px thin style with full invisible drag hit-target; unified pure-paper right reading pane.
  - **Instant Child Repaint on Theme Toggle**: `apply_theme` invokes `RedrawWindow(..., RDW_ALLCHILDREN | RDW_UPDATENOW)` so all owner-drawn controls repaint synchronously when switching Light/Dark appearance.

---

## [0.3.1] — 2026-12-24 (Privacy-First Native Auto-Updater)

### Added
- **Zero-Bloat Native Auto-Updater (`src/updater.rs`, `src/bin/wispseek-gui/update_ui.rs`)**:
  - Uses Windows native `WinHTTP` (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`) to automatically inherit system proxy/PAC/TLS settings with near-zero binary overhead (~42 KB CLI).
  - **Strict Security**: enforces HTTPS-only + GitHub host allowlist (`api.github.com`, `github.com`, `*.githubusercontent.com`) across the initial request and every manual redirect hop, plus mandatory pure-Rust FIPS 180-4 SHA-256 verification against `SHA256SUMS.txt` before applying any package.
  - **Edition-Aware Seamless Upgrade**: auto-detects Installed/Portable & Full/Lite builds so Full (PDFium) users never downgrade to Lite. Installed builds run UAC-free silent Inno Setup upgrade with automatic relaunch (`/WISPSEEK_AUTOUPDATE=1`); Portable builds perform path-traversal-checked ZIP extraction and `.old` atomic binary swap with automatic rollback and `--cleanup-old` startup cleanup.
  - **Privacy-First UX**: opt-in background startup check (`update.auto_check`, **OFF by default**, 24-hour throttle, zero telemetry); non-intrusive clickable footer badge (`↑ 新版本 vX.Y.Z`); manual check entries in `...` menu, tray menu, Settings footer, and CLI (`wispseek update [--check] [--json]`); dedicated native Update Dialog with release notes, live download progress/cancel, skip-version, and GitHub browser fallback.

---

## [0.3.0] — 2026-12-23 (Preview Reading Polish, Chinese Precision & Persistent Local Vector Hybrid Search, Quick Launcher & File Dialog Sync)

### Added
- **Preview & Reading Experience Polish**:
  - **`Ctrl + Mouse Wheel` Preview Font Zoom** (`Ctrl+0` reset, `Ctrl+=/-` step, 8–28 pt) persisted via `ui.preview_font_pt` without losing reading scroll position.
  - **Multi-Keyword Distinct Highlight Colors (5-Color Optical Palette)**: distinct keywords (e.g. `预算 合同`) are color-coded (Warm Amber, Soft Cyan, Soft Mint, Soft Rose, Soft Lavender) consistently across result cards, RichEdit full-text/matches summary previews, and PDF visual page boxes.
  - **Excel / CSV True Column-Aligned Grid View**: East-Asian display-width column alignment (` │ ` separators + `───┼───` header dividers) rendered in fixed-width 2:1 `NSimSun` with horizontal scroll enabled strictly for aligned spreadsheets (`.xlsx`/`.xls`/`.xlsb`/`.ods`/`.et`/`.csv`/`.tsv`).
  - **PDF In-Page Match Bounding-Box Highlights**: dynamically invokes PDFium `FPDFText_LoadPage` / `FPDFText_FindStart` / `FPDFText_GetRect` / `FPDF_PageToDevice` to alpha-blend translucent color-coded match boxes directly onto rendered PDF pages.
- **Chinese Precision & True Offline Hybrid Vector Search**:
  - **Zero-Idle-RAM On-Demand Chinese Segmentation (`src/cjk_seg.rs`)**: static `.rodata` Chinese lexicon + Bidirectional Maximum Matching (BiMM) filters bigram cross-word-boundary false hits (e.g. searching `合作` no longer falsely hits `联合|作业`) with 0 B heap allocation at idle (`cjk_boundary_filter`, ON by default).
  - **Persistent Local SQLite Vector Store (`doc_vectors`) & True Hybrid Recall**: stores L2-normalized document embeddings inside `index.db` via strictly loopback-only local servers (Ollama `/api/embed` or `llama.cpp` `/v1/embeddings`); fuses BM25 + streamed SQLite vector recall via RRF so zero-keyword-overlap conceptual queries (e.g. `报销流程` → `费用审批办法`) work 100% offline. Added `wispseek embed` CLI, one-click `构建向量库` in Settings, and live Ollama/OpenAI model discovery in `探测连接`.
- **Spotlight Quick Launcher & Workflow Integration**:
  - **Global Spotlight / Listary Quick Launcher (`src/bin/wispseek-gui/launcher.rs`)**: `Alt+Q` opens a frameless Win11 rounded floating search bar centered on the active monitor (`Enter` open, `Ctrl+Enter` folder, `Tab` expand seamlessly to full workbench, `Esc` or click-outside instant hide).
  - **Windows Open/Save File Dialog Linkage**: pressing `Alt+Q` inside any standard Windows `#32770` Open/Save dialog automatically links to it; hitting `Enter` fills the chosen file path directly into the dialog!
  - **Copy File (`CF_HDROP`), Markdown Citation & Copy for AI**: right-click context menu adds native `CF_HDROP` file copy (paste straight into WeChat / WPS / Explorer), `复制为 Markdown 引用`, and `整理为「发给 AI」摘录` (automatically passed through Secret Firewall redaction).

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
