# DocSift v0.2.0 — Aesthetic Overhaul, Master-Detail Reader & Smart Full-Disk Dual-Layer Index

**License**: MIT OR Apache-2.0 (zero GPL/LGPL static dependencies, zero Electron/WebView2)

**DocSift** is a pure-Rust + SQLite FTS5 + native Win32/GDI+ local full-text document search engine with ~4 MB idle RAM, Chinese Pinyin / WPS / OFD / PDFium support, offline MCP server (`docsift mcp`), and built-in **Secret Firewall**.

---

## Highlights in `v0.2.0`

- **Native Aesthetic Redesign ("Archival Vellum & Prussian Ink" / "Darkroom Loupe & Cobalt Blueprint")**:
  - Anti-aliased GDI+ vector chrome, double-buffered rendering, cohesive Light & Dark themes, custom-drawn virtual ListView headers & rows, micro file-type badges (`PDF`/`DOC`/`XLS`/`PPT`/`MD`/`SRC`/`IMG`/`VID`/`AUD`/`CAD`/`APP`/`FILE`), and redesigned Settings dialog.
- **AnyTXT-Inspired Side-by-Side Master-Detail Workbench & 3-Mode Document Reader**:
  - Default **Left-Right Split Workbench** with rich multi-line result cards (2-line highlighted snippet + metadata) and resizable vertical splitter, plus one-click toggle (`上下分栏` / `左右分栏`) to switch back to classic 5-column stack anytime.
  - **2-Line Document Dossier Header** + **3-Mode Reading Strip**:
    - **`全文预览` (Full Text)**: automatic word wrap, styled `--- [...] ---` section/page/sheet banners, warm optical match highlights, and 32-bit `EM_EXLINEFROMCHAR` auto-scroll positioning the first match ~3 lines below the top edge.
    - **`命中汇总 (N)` (Matches Summary)**: stacked all-matches context overview (±2 surrounding lines, coalesced blocks) for scanning every match in a document at a glance.
    - **`原页预览` (Page View)**: full-pane high-resolution PDF page (`pdfium.dll`) and Image (`gdiplus.dll`) viewer synced to the active match page with page navigation.
  - Structured preview extractors for Excel (`calamine` sheet tables with `--- [工作表: ...] ---` & `  |  ` columns), natural-sorted PPT slides, OFD pages, and DOCX tables.
- **Smart Full-Disk Dual-Layer Indexing (Filename Fallback + Full-Text Docs)**:
  - **All-files filename & pinyin fallback** (`index_all_filenames`, default ON): non-text files (`.mp4`, `.dwg`, `.psd`, `.exe`, images with OCR off) are indexed by filename and pinyin with zero body reads on the fast lane, paired with clean archival dossier cards.
  - **One-Click Local Drives & Smart Full-Disk**: native Win32 drive checkboxes + one-click **`一键全盘`** in Settings.
  - **Anti-Storm C: Watching & Special-Dir Skipping**: `C:\` automatically expands watch targets to non-excluded user profile folders and custom top-level folders, skipping `Windows`, `Program Files`, `AppData`, NTFS junctions (`ReparsePoint`), `Hidden+System` OS dirs, dot-prefixed tool caches, and cloud-only placeholders (OneDrive/WPS Cloud).
- **Zero-Freeze Concurrency & P0 Desktop UX**:
  - Dedicated SQLite WAL writer connections for background scans, file watcher writes, and periodic reconciles; async watcher restarts; idempotent `ON CONFLICT(path) DO UPDATE` upserts (`UNIQUE constraint` free).
  - Non-blocking async previews (`WM_PREVIEW_READY`) with 16-entry / 3 MiB LRU cache, search-box `↑`/`↓`/`Enter`/`Shift+Enter` navigation, native Windows Shell OLE drag-and-drop (`CF_HDROP`), virtual infinite scroll (up to 10,000 hits), clickable match-jump popover, zero-console-flash subprocesses (`CREATE_NO_WINDOW`), and safe script opening (opens `.js`/`.ps1`/`.bat`/`.vbs` in VS Code / Notepad instead of executing via Windows Script Host).

---

## Downloads & SHA256 Checksums (Windows x64)

| Artifact | Size | SHA256 | Notes |
|---|---:|---|---|
| **`DocSift-Setup-0.2.0-x64-Full.exe`** | 7.13 MB | `e92e2e9c6771df60f2e44d73a636703dc6fb589f021d1aba7b10c3995ddfbaa7` | Recommended Windows installer (bundles dynamic Apache-2.0 `pdfium.dll`) |
| **`DocSift-Setup-0.2.0-x64-Lite.exe`** | 4.38 MB | `c959c42d64b8cbf9d3a805fcb75648344061aeebe74c81aba91a0622c14880f0` | Zero external DLLs (`lopdf` + WinRT scanned PDF OCR) |
| **`DocSift-0.2.0-windows-x64-full-pdfium.zip`** | 8.76 MB | `c543ede19f1a97e5f537e277af4bf2813758b8c5d96a8ff5d64f5c76f7718d64` | Portable Full PDFium edition |
| **`DocSift-0.2.0-windows-x64-portable.zip`** | 4.97 MB | `d4b5aaa485c91e3b87e9e84a881c07b13f7034bbb361a0428f0eff7cde9301df` | Portable Lite edition |

---

## Windows SmartScreen & Checksum Verification

Because this open-source release is unsigned (no commercial Authenticode certificate yet), Windows SmartScreen may show *"Windows protected your PC"* on first launch:

1. Verify the downloaded file against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\DocSift-Setup-0.2.0-x64-Full.exe -Algorithm SHA256
   ```
2. Click **More info → Run anyway** after verifying the hash, or build from source via `cargo build --release`.
