# WispSeek (轻觅) v0.3.0 — Preview Polish, Chinese Boundary Precision, Persistent Local Vector Hybrid Search & Spotlight Quick Launcher

**License**: MIT OR Apache-2.0 (zero GPL/LGPL static dependencies, zero Electron/WebView2)

---

## Highlights in `v0.3.0`

### 1. Preview & Reading Experience Polish
- **`Ctrl + Mouse Wheel` Preview Font Zoom + Persistence**: zoom preview font smoothly between `8–28 pt` (`Ctrl+Wheel`, `Ctrl+=/-`, `Ctrl+0` reset), automatically remembered in `ui.preview_font_pt` without losing reading scroll position.
- **Multi-Keyword Distinct Highlight Colors (5-Color Optical Palette)**: multi-term queries (e.g. `预算 合同`) automatically highlight each keyword in a distinct optical color (Warm Amber, Soft Cyan, Soft Mint, Soft Rose, Soft Lavender) across left-pane result cards, RichEdit full-text & matches summary views, and PDF visual page boxes.
- **Excel / CSV True Column-Aligned Table View**: calculates East-Asian display width per column, formats sheets with ` │ ` separators and `───┼───` header rules, and switches aligned spreadsheets (`.xlsx`/`.xls`/`.xlsb`/`.ods`/`.et`/`.csv`/`.tsv`) to fixed-width 2:1 `NSimSun` with horizontal scrolling so columns stay razor-straight.
- **PDF In-Page Match Bounding-Box Highlights**: dynamically invokes `pdfium.dll` (`FPDFText_LoadPage`, `FPDFText_FindStart`, `FPDFText_GetRect`, `FPDF_PageToDevice`) to paint translucent color-coded match boxes directly onto rendered PDF pages in `原页预览`.

### 2. True Contentless FTS5, Index-Time Chinese Precision & Async Local Vector Search
- **True Contentless FTS5 (`content='', contentless_delete=1`)**: eliminates the duplicated `docs_content` shadow table completely while preserving native row deletions and automatic migration from legacy DBs — dramatically shrinking disk footprint on large full-disk indexes.
- **Index-Time Chinese Word-Boundary Segmentation (`nfkc-cjk-seg-v2`, `src/cjk_seg.rs`)**: static `.rodata` Chinese lexicon + Bidirectional Maximum Matching (BiMM) eliminates bigram cross-word-boundary glue tokens (`联合作业` no longer falsely emits `合作`) directly at index time with 100% accurate pagination and 0 B idle heap RAM.
- **Non-Blocking Asynchronous Persistent Vector Recall (`doc_vectors`)**: stores L2-normalized document embeddings inside `index.db` via strictly loopback-only local servers (Ollama `/api/embed` or `llama.cpp` `/v1/embeddings`); GUI displays instant BM25 results immediately and merges vector recall asynchronously off the UI thread (`WM_SEMANTIC_READY`) so slow embedding models never freeze typing.
- **Memory Tuning & Tray Idle Trimming**: lowered SQLite `mmap_size` (32 MB) and `cache_size` (4 MB), plus automatic `PRAGMA shrink_memory` + working-set trim when hidden to the system tray.

### 3. Efficiency & Workflow Linkage
- **Spotlight / Listary-Style Quick Launcher (`Alt+Q`)**: frameless Win11 rounded floating search bar centered on the active monitor with 90 ms debounce (`Enter` open, `Ctrl+Enter` reveal folder, `Tab` expand seamlessly to full workbench, `Esc` / click-outside instant hide).
- **Overwrite-Safe Windows Open/Save File Dialog Linkage**: pressing `Alt+Q` while any Windows `#32770` Open/Save dialog is active automatically links to it — **Open dialogs** fill the file path directly, while **Save/Export dialogs** automatically navigate to the parent folder only to prevent accidental file overwrites!
- **Copy File (`CF_HDROP`), Markdown Citation & Copy for AI**: right-click any hit to copy the actual file object (`Ctrl+V` straight into WeChat / WPS / Explorer), copy a clickable Markdown citation (`复制为 Markdown 引用`), or copy a structured Secret-Firewall-redacted excerpt (`整理为「发给 AI」摘录`).

---

## Downloads & SHA256 Checksums (Windows x64)

| Artifact | Size | SHA256 | Notes |
|---|---:|---|---|
| **`WispSeek-Setup-0.3.0-x64-Full.exe`** | 7.25 MB | `fad9c0d2665cde4132d1f08987cf1dd5bead4efa62421eb766c1b2a105a3b58e` | Recommended Windows installer (bundles dynamic Apache-2.0 `pdfium.dll`) |
| **`WispSeek-Setup-0.3.0-x64-Lite.exe`** | 4.50 MB | `af68f788e91a0e55ff9482dc62bf7f5502a2fa9cc5e61a6d8a0c28d571fdf9ce` | Zero external DLLs (`lopdf` + WinRT scanned PDF OCR) |
| **`WispSeek-0.3.0-windows-x64-full-pdfium.zip`** | 9.04 MB | `a161272361f56335d6d182593412f1e9e50526515e7f74b1db65f55a09cf5340` | Portable Full PDFium edition |
| **`WispSeek-0.3.0-windows-x64-portable.zip`** | 5.24 MB | `ff451b4bc7de262e3783b5a4e4c9ae697b8000252f8c094fe142ca067e1f7fc1` | Portable Lite edition |
