# DocSift v0.1.0 — First Public Preview

**License**: MIT OR Apache-2.0 (zero GPL/LGPL static dependencies)

**DocSift** is a lightweight, local-only full-text document search tool built in Rust + SQLite FTS5 + native Win32 UI (no Electron or WebView2), with Chinese Pinyin / WPS / OFD support, an offline MCP server (`docsift mcp`), and a built-in **Secret Firewall**.

---

## Highlights in `v0.1.0`

- **Secret Firewall (`src/secrets.rs`)**:
  - Automatically skips sensitive credential files (`.env`, `.env.*` except `.example`/`.sample`/`.template`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa`, `id_ed25519`, `credentials.json`, `service-account*.json`, etc.) during scanning and blocks them in MCP `docsift_read_excerpt`.
  - Redacts high-confidence inline secrets (PEM private keys, GitHub PATs, AWS keys, API keys, Slack/Google tokens, DB URLs with passwords) before FTS5 indexing, in search snippets, in `docsift direct`, and in MCP outputs.
- **Minimalist Native Win32 Fluent UI (`docsift-gui.exe`)**:
  - Clean 3-button hero bar (`Refresh` / `Folders` / `⋯`), one-click category tabs (`All`, `Docs`, `Text`, `Images`, `Archives`), Light & Dark themes, live Chinese/English switching, and lazy-loaded GDI+ image / PDFium Page-1 thumbnail previews.
- **Broad Local Format Support (Subprocess-Isolated)**:
  - Office/WPS/OFD/XMind, PDF (dynamic `pdfium.dll` in Full edition or pure-Rust `lopdf` in Lite + WinRT OCR for scanned PDFs), images (WinRT OCR + EXIF), ebooks (`.epub`/`.mobi`/`.azw3`/`.chm`), email (`.eml`/`.msg`), `.ipynb`, `.sqlite`, source code, and archives (`.zip`/`.7z`/`.tar.gz` + optional external `.rar`).
- **Disk-Friendly & Reproducible**:
  - Whitelist root folders, `.docsiftignore`, no duplicated raw `bodies` table, Fast/Slow lane indexing, `docsift optimize`, `docsift doctor`, and built-in `docsift bench --files 50000` so you can measure performance on your own hardware.

---

## Downloads & SHA256 Checksums (Windows x64)

| Artifact | Size | SHA256 | Notes |
|---|---:|---|---|
| **`DocSift-Setup-0.1.0-x64-Full.exe`** | 7.06 MB | `2f493ca37a8ac08e99b6a09992ce444d6bc26f66656e323ea2797da82702f250` | Recommended Windows installer (bundles dynamic Apache-2.0 `pdfium.dll`) |
| **`DocSift-Setup-0.1.0-x64-Lite.exe`** | 4.31 MB | `fdda051358bbc5524eba85d6c7b515ac4f72663987816ed3c528b9f12c3c048a` | Zero external DLLs (`lopdf` + WinRT scanned PDF OCR) |
| **`DocSift-0.1.0-windows-x64-full-pdfium.zip`** | 8.66 MB | `f436222336be3318a58f6a1486bf7b54e6431e3bca45d9ce39a8f55aecca4c9d` | Portable Full PDFium edition |
| **`DocSift-0.1.0-windows-x64-portable.zip`** | 4.86 MB | `7685701981de950bdbfab8862fb8c1ee9e0bb304fef9024d330044b760ba9426` | Portable Lite edition |

---

## Windows SmartScreen & Checksum Verification

Because this early open-source preview is unsigned (no commercial Authenticode certificate yet), Windows SmartScreen may show *"Windows protected your PC"* on first launch:

1. Verify the downloaded file against `SHA256SUMS.txt`:
   ```powershell
   Get-FileHash .\DocSift-Setup-0.1.0-x64-Full.exe -Algorithm SHA256
   ```
2. Click **More info → Run anyway** after verifying the hash, or build from source via `cargo build --release`.

---

## Next Up (`v0.2.0`)
- Evaluate low-memory on-demand Chinese word segmentation (`jieba-rs`, MIT) without bloating idle GUI RAM.
- Integrate `sqlite-vec` (MIT/Apache-2.0) for persistent local hybrid BM25 + vector search inside the existing `index.db`.
