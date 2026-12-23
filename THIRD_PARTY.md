# THIRD_PARTY —— 第三方依赖与许可证清单

WispSeek 主程序采用 **MIT OR Apache-2.0** 双许可。所有直接编译进入主二进制的依赖均属于 **MIT / Apache-2.0 / BSD / CC0 / Public Domain** 白名单，**不含任何 GPL/LGPL 代码**。

## 直接依赖（`Cargo.toml`）

| 依赖 | 用途 | 许可证 |
|---|---|---|
| `rusqlite`（含 bundled SQLite + FTS5） | 本地 SQLite FTS5 全文索引存储 | MIT（SQLite 核心为 Public Domain） |
| `encoding_rs` | UTF-8 / UTF-16 / GB18030 / CP1252 编码探测与解码 | Apache-2.0 OR MIT |
| `unicode-normalization` | Unicode NFKC 归一化（全角/半角统一） | MIT OR Apache-2.0 |
| `serde` / `serde_json` | HTTP JSON API 与子进程协议序列化 | MIT OR Apache-2.0 |
| `notify` | 跨平台系统文件变更监控（Windows `ReadDirectoryChangesW` / Linux `inotify` / macOS `FSEvents`） | CC0-1.0 |
| `pinyin` | 中文文件名全拼与拼音首字母索引（编译期查表，零外置词典文件） | MIT |
| `regex` | 线性时间正则表达式引擎（支持索引正则模式、`direct --regex` 与预览正则高亮） | MIT OR Apache-2.0 |
| `calamine` | 旧版 `.xls` / `.xlsb` / `.et` 表格解析（隔离运行于子进程） | MIT |
| `cfb` | OLE2 复合文档容器解析（`.doc`/`.wps`/`.ppt`/`.dps`/`.msg`，隔离运行于子进程） | MIT |
| `sevenz-rust` / `tar` / `flate2` | `.7z` / `.tar` / `.tar.gz` 压缩包解析（隔离运行于子进程） | Apache-2.0 / MIT |
| `zip` | Office OOXML、OFD、XMind、EPUB 与 `.zip` 归档解析（隔离运行于子进程） | MIT |
| `quick-xml` | OOXML XML 流式文本提取（隔离运行于子进程） | MIT |
| `lopdf` | 纯 Rust PDF 文本提取（隔离运行于子进程） | MIT |
| `windows`（仅 Windows） | 调用 Windows 原生离线 `Windows.Media.Ocr` 与 `Windows.Data.Pdf` 扫描件自动 OCR（隔离运行于子进程） | MIT OR Apache-2.0 |
| `windows-sys`（仅 Windows） | 原生 Win32 轻量 GUI、系统托盘、`Alt+Q` 热键、后台低 I/O 优先级 | MIT OR Apache-2.0 |

## 安装包构建工具（构建期工具，不进入主程序源码）

- Inno Setup 6（Modified BSD-like License）：仅用于打包 Windows 安装/卸载向导。

## 可选动态组件与外部插件边界（不静态链接）

- **`pdfium.dll`（Apache-2.0，来自 `bblanchon/pdfium-binaries`）**：仅随 **WispSeek Full PDFium Edition** 分发，主程序在运行时通过 Win32 `LoadLibraryW` 动态加载（提取阶段隔离在 `--extract-worker` 子进程内，预览阶段按需懒加载渲染 PDF 首页缩略图），不静态链接进主程序；移除或使用 Lite 版时自动回退至纯 Rust `lopdf` + WinRT 扫描 OCR。
- **外部 CLI 插件（如 `.rar` 用用户本机已安装的 `7z.exe` / `unrar.exe`，或非 Windows 平台的 `tesseract`）**：严格以**独立可执行子进程**方式调用（进程边界即许可边界），绝不静态链接进主程序。
