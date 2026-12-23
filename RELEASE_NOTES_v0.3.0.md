# WispSeek (轻觅) v0.3.0 — Preview Polish, Chinese Boundary Precision, Persistent Local Vector Hybrid Search & Spotlight Quick Launcher

**License**: MIT OR Apache-2.0 (zero GPL/LGPL static dependencies, zero Electron/WebView2)

---

## Highlights in `v0.3.0`

### 1. Preview & Reading Experience Polish
- **`Ctrl + Mouse Wheel` Preview Font Zoom + Persistence**: zoom preview font smoothly between `8–28 pt` (`Ctrl+Wheel`, `Ctrl+=/-`, `Ctrl+0` reset), automatically remembered in `ui.preview_font_pt` without losing reading scroll position.
- **Multi-Keyword Distinct Highlight Colors (5-Color Optical Palette)**: multi-term queries (e.g. `预算 合同`) automatically highlight each keyword in a distinct optical color (Warm Amber, Soft Cyan, Soft Mint, Soft Rose, Soft Lavender) across left-pane result cards, RichEdit full-text & matches summary views, and PDF visual page boxes.
- **Excel / CSV True Column-Aligned Table View**: calculates East-Asian display width per column, formats sheets with ` │ ` separators and `───┼───` header rules, and switches aligned spreadsheets (`.xlsx`/`.xls`/`.xlsb`/`.ods`/`.et`/`.csv`/`.tsv`) to fixed-width 2:1 `NSimSun` with horizontal scrolling so columns stay razor-straight.
- **PDF In-Page Match Bounding-Box Highlights**: dynamically invokes `pdfium.dll` (`FPDFText_LoadPage`, `FPDFText_FindStart`, `FPDFText_GetRect`, `FPDF_PageToDevice`) to paint translucent color-coded match boxes directly onto rendered PDF pages in `原页预览`.

### 2. Chinese Precision & True Offline Persistent Vector Search
- **Zero-Idle-RAM On-Demand Chinese Segmentation (`src/cjk_seg.rs`)**: static `.rodata` Chinese lexicon + Bidirectional Maximum Matching (BiMM) filters bigram cross-word-boundary false hits (e.g. searching `合作` no longer falsely matches `联合|作业`) with 0 B heap allocation at idle (`cjk_boundary_filter`, ON by default).
- **Persistent Local SQLite Vector Store (`doc_vectors`) & True Hybrid Retrieval**: stores L2-normalized document embeddings inside `index.db` via strictly loopback-only local servers (Ollama `/api/embed` or `llama.cpp` `/v1/embeddings`), fusing BM25 + streamed SQLite vector recall via RRF so zero-keyword-overlap conceptual queries (e.g. `报销流程` → `费用审批办法`) work 100% offline.
- **One-Click Settings & CLI**: added `探测连接` (live local Ollama/OpenAI model discovery), `构建向量库` background builder in Settings, and `wispseek embed` CLI command.

### 3. Efficiency & Workflow Linkage
- **Spotlight / Listary-Style Quick Launcher (`Alt+Q`)**: frameless Win11 rounded floating search bar centered on the active monitor (`Enter` open, `Ctrl+Enter` reveal folder, `Tab` expand seamlessly to full workbench, `Esc` / click-outside instant hide).
- **Windows Open/Save File Dialog Linkage**: pressing `Alt+Q` while any Windows `#32770` Open/Save dialog is active automatically links to that dialog; pressing `Enter` fills the chosen file path straight into the dialog.
- **Copy File (`CF_HDROP`), Markdown Citation & Copy for AI**: right-click any hit to copy the actual file object (`Ctrl+V` straight into WeChat / WPS / Explorer), copy a clickable Markdown citation (`复制为 Markdown 引用`), or copy a structured Secret-Firewall-redacted excerpt (`整理为「发给 AI」摘录`).

---

## Downloads & SHA256 Checksums (Windows x64)

| Artifact | Size | SHA256 | Notes |
|---|---:|---|---|
| **`WispSeek-Setup-0.3.0-x64-Full.exe`** | 7.24 MB | `4f4b0d74c6c40c2fe12358c904bcb63ca930391c42a0a73daf2d9594894e8768` | Recommended Windows installer (bundles dynamic Apache-2.0 `pdfium.dll`) |
| **`WispSeek-Setup-0.3.0-x64-Lite.exe`** | 4.49 MB | `67e8e0fb5f5b5423bb7e1d6d6ac76720a09d6342e395e6da06917b6370a3168f` | Zero external DLLs (`lopdf` + WinRT scanned PDF OCR) |
| **`WispSeek-0.3.0-windows-x64-full-pdfium.zip`** | 9.03 MB | `16759d31de1981e3e400401031f9498e6afe3e2545995302d058d89d113c90b7` | Portable Full PDFium edition |
| **`WispSeek-0.3.0-windows-x64-portable.zip`** | 5.23 MB | `e1cdbaeba7c63ffd383d93364b559902b00fe2c14d02b57f92dc98a0e99e2436` | Portable Lite edition |
