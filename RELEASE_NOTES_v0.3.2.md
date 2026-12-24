# WispSeek (轻觅) v0.3.2 — Apple HIG macOS Finder & Notes Workbench Redesign

WispSeek **v0.3.2** brings a complete native visual redesign guided by Apple Human Interface Guidelines (macOS Finder / Notes Clarity), while staying 100% pure Rust + Win32/GDI+ (~5.8 MB GUI, zero Electron/WebView2). Users on **v0.3.1** can upgrade seamlessly in one click via the built-in auto-updater!

---

## What's New in v0.3.2

### Apple HIG Main Workbench Redesign (Light & Dark Mode)
- **Apple Semantic Light & Dark Palettes (WCAG AA >= 4.5:1)**:
  - **Light**: `#F5F5F7` soft macOS sidebar & toolbar + `#FFFFFF` pure archival reading paper + `#007AFF` / `#0071EC` Apple System Blue (`#34C759` live monitor green).
  - **Dark**: `#1C1C1E` elevated sidebar/toolbar + `#141416` calm dark reading surface + `#0A84FF` / `#0974DF` Dark System Blue.
- **Full-Pill Spotlight Search Capsule & Borderless Toolbar**:
  - Recessed `#E9E9EE` resting search capsule elevates smoothly to pure `#FFFFFF` with a subtle drop shadow and crisp `2px` Apple Blue focus ring when active, paired with a circular Apple inline clear badge.
  - Quiet borderless rounded pills for secondary toolbar actions (`索引目录`, `...`) and filter controls.
- **Authentic Apple Recessed Segmented Controls (`NSSegmentedControl`)**:
  - Both the Category Scope Bar (`全部 / 办公文档 / 纯文本 / 图片 / 压缩包`) and the Reading Mode Bar (`全文预览 / 命中汇总 / 原页预览`) feature recessed tracks (`#E5E5EA` / `#2C2C2E`), floating shadow-lifted active capsules, and vertical micro-dividers.
- **macOS Finder / Notes Inset Result Cards & 1px Thin Split Divider**:
  - Left results rail moves onto a calm sidebar tone with `8px`-inset `10px`-radius soft-blue selection pills and inset hairline separators.
  - Vertical split divider adopts Apple HIG's 1px thin style (preserving a wide invisible drag hit-target) and unifies the right document header + reader onto one clean paper surface.
- **Synchronous Theme Repaint**: `apply_theme` flushes all child controls immediately (`RedrawWindow(..., RDW_ALLCHILDREN | RDW_UPDATENOW)`) for zero half-painted buttons when toggling Light/Dark mode.

---

## Downloads & SHA-256 Verification

| File | Size | SHA-256 |
|---|---:|---|
| `WispSeek-Setup-0.3.2-x64-Full.exe` *(Recommended · Full PDFium Installer)* | 7.32 MB | `a4e42d334373a5679d019372baf650c671a98b0b03e4e39f3f4909d853a74add` |
| `WispSeek-Setup-0.3.2-x64-Lite.exe` *(Lite Installer)* | 4.57 MB | `a65264dbf33256c6f6650f0d8c4d7b0049b2195b35dc71c4ae3958bd7aceebf0` |
| `WispSeek-0.3.2-windows-x64-full-pdfium.zip` *(Portable · Full PDFium)* | 9.20 MB | `e20a486e3f48c63d44506e0c52b7dac0545b84408d475b60d8897d91ed0e3889` |
| `WispSeek-0.3.2-windows-x64-portable.zip` *(Portable · Lite)* | 5.40 MB | `75a1b549ad104102cea7a5557498f2b124a3e9cd0fa8b2a74fa00b1137b4ef0b` |
| `SHA256SUMS.txt` | 415 B | Checksum manifest |
