# WispSeek (轻觅) v0.3.3 — 跨格式文档一键对比、10 秒极速上手与阅读效率升级

WispSeek **v0.3.3** 推出面向中文高密办公场景的王牌杀手锏——**跨格式多版本文档一键对比（Document Diff）**，并同步落地 10 秒零门槛冷启动引导、侧栏智能筛片（Smart Facets）与预览区页内 `Ctrl+F` 二次查找。保持纯本地 Rust + 原生 Win32/GDI+ 轻量化架构（零 Electron、零云端上传），已安装 **v0.3.1 / v0.3.2** 的用户可通过内置自动更新一键升级！

---

## 本版核心更新 / What's New in v0.3.3

### 1. 跨格式多版本文档一键对比（Cross-Format Document Diff）
- **跨格式纯离线互比**：直接对比任意两份本地文档正文（如 `方案_初稿.docx` vs `方案_终稿.pdf`、`合同_v1.wps` vs `合同_审定版.docx`、`公文.ofd` vs `定稿.pdf`、`表格.xlsx` vs `清单.csv`、`文档.md` vs `纯文本.txt`），复用 WispSeek 隔离子进程提取引擎，全程 100% 本地离线。
- **Apple HIG 原生双栏/合并工作台**：
  - 支持 **左右对照（Split）** 与 **上下合并（Unified）** Apple 凹槽分段切换、**仅看差异**（自动折叠长段相同正文）、**忽略空白排版**（默认过滤跨格式转换产生的多余空行与空格噪音）、**⇄ 一键互换基准与对比版本**。
  - **行内字词 + 完整数字边界高亮**：Myers 差异算法叠加修改行智能配对，金额/日期等数字修改整词高亮（如 `120` → `158`、`85` → `98`），一眼锁死关键改动。
  - 支持 **直接拖拽文件** 至左右区替换对比、**`F7` / `Shift+F7`** 逐处跳转、**`Ctrl + 滚轮`** 平滑缩放字号、浅色/深色主题实时同步，以及 **一键复制 Markdown 差异报告**（含相似度与增删改统计，直接粘贴微信/WPS/纪要）。
- **疑似版本自动配对与多处直达入口**：
  - 自动剥离 `_初稿 / _终稿 / _审定版 / _修订版 / _v2 / (2) / 日期` 等版本后缀，右键单份文件即可浮现「**一键对比疑似版本：「xxx」**」。
  - 结果列表多选 2 份文档右键一键对比、右侧预览顶栏 `对比` 按钮、`...` 更多菜单、全局快捷键 **`Ctrl+D`**，以及命令行 **`wispseek diff <左> <右> [--json] [--markdown]`** / **`wispseek-gui --diff <左> <右>`**。

### 2. 10 秒极速上手引导（10-Second Quick-Start Onboarding）
- 首次启动空态提供 Apple System Blue 主按钮 **「极速开始（桌面 + 文档 + 下载）」**，自动识别常规路径及 Windows 11 OneDrive 重定向目录，一键启动索引；保留「自选目录 / 全盘...」入口。
- 设置窗口将 Ollama / 本地向量配置降级为 **「高级 · 可选本地向量搜索（普通办公可忽略）」**，降低首次配置心智负担。

### 3. 侧栏智能结果筛片（Smart Result Facets）
- 搜索结果较多（`>= 6` 条）时，左侧结果栏顶部自动聚合 **Top-3 扩展名 + Top-2 高频目录** 为可点击圆角筛片（如 `PDF (12)`、`DOCX (8)`、`招投标 (6)`），不污染搜索框词条，一键过滤与清除。

### 4. 预览区页内 `Ctrl+F` 二次查找
- 支持在已打开的长文档/合同预览区内按 **`Ctrl+F`**（焦点在预览区）、全局 **`Ctrl+Shift+F`** 或点击模式栏 **`页内查找`** 唤出独立页内查找条，实时显示 `当前 / 总数`、`Enter / Shift+Enter` 跳转、`Esc` 关闭并恢复全局多色高亮。

### 5. 开源可信分发文档
- 新增 [CODE_SIGNING.md](CODE_SIGNING.md)（SignPath Foundation 开源免费代码签名策略）与 [docs/DISTRIBUTION_GUIDE.md](docs/DISTRIBUTION_GUIDE.md)（SignPath / Winget / Scoop 分发指南）。

---

## Downloads & SHA-256 Verification

| File | Size | SHA-256 |
|---|---:|---|
| `WispSeek-Setup-0.3.3-x64-Full.exe` *(Recommended · Full PDFium Installer)* | 7.42 MB | `b4ef1dd402624a3ecffd3003fcf23b3580d79ce00445eb41ddb2851ed0020033` |
| `WispSeek-Setup-0.3.3-x64-Lite.exe` *(Lite Installer)* | 4.67 MB | `2eebc96bab2a48abc34725c1ff90c30ae2f74188d0807bb11cfeff7f6c504561` |
| `WispSeek-0.3.3-windows-x64-full-pdfium.zip` *(Portable · Full PDFium)* | 9.74 MB | `f0340f525905e058d8d5b44be73cf8c16db94e257cd6860ef819b91ecc139406` |
| `WispSeek-0.3.3-windows-x64-portable.zip` *(Portable · Lite)* | 5.94 MB | `5622a03fc1d88a98d087c31d9efd55e54007ae79f4562de705905a9af3e4c1ab` |
| `SHA256SUMS.txt` | 415 B | Checksum manifest |
