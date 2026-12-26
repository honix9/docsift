# WispSeek v0.3.7 — 代码标识符精准召回、监听剪枝加固、黄金基线与开源基准

## 核心更新

### 1. 代码与混合文本 `camelCase` / `snake_case` 精准召回（免重建旧库）
- 索引分词新增驼峰/缩写边界拆分：`getUserProfile`、`OrderController`、`HTTPTimeoutMs`、`parseInvoicePdf` 等标识符在保留原词的同时自动建立子词索引，且不对普通英文与 `ISO27001`/`f001` 制造索引膨胀。
- 查询侧采用向后兼容展开，**保留 `nfkc-cjk-seg-v2` 不触发旧库重建**，并支持跨命名规范检索（搜 `UserProfile` / `user_profile` / `Controller` / `HTTPTimeout` / `ledger` 均精准命中）。

### 2. 目录监听合并加固与零冗余剪枝
- `upsert_or_remove_path` 增加 `(size, mtime, inode, fast_hash)` 未变更剪枝，消除操作系统属性轻触导致的 PDF/Office 重复提取。
- 过滤只读 `Access` 事件与 Word/WPS 临时锁文件（`~$*`、`~WRL*.tmp`、`*.tmp`、`*.crdownload`）；新增 `max_coalesce` 防饿死上限；删除或移出目录时按前缀即时清理子文件幽灵条目。

### 3. 三端 CI 全绿、黄金回归基线与开源基准脚本
- 新增程序化多格式黄金测试集 `tests/golden_baseline.rs`（DOCX/WPS/XLSX/OFD/PDF/MD/TXT/Code，22 条固定召回/去噪/增量/改名删档回归），并接入 `ubuntu-latest` / `macos-latest` / `windows-latest` 三端全绿 CI 与发布阻断门禁。
- 开源可复现基准脚本 `benchmarks/run_benchmark.ps1`（1,208 份真实多格式文档实测冷建库 `0.24 s` / `4,998 份/秒`、零变更复扫 `0.02 s`、DB `0.7 MB`、黄金集 `12/12` 全过）。
- 新增通过 `winget validate` 校验的多文件社区清单（`en-US` + `zh-CN`）。

---

## 安装包选择与安全说明（重要）
- **推荐下载**：`WispSeek-Setup-0.3.7-x64-Full.exe`（约 7.5 MB，内置 Apache-2.0 `pdfium.dll`，完整支持中文 PDF 解析与原页预览）；免安装用户可选 `WispSeek-0.3.7-windows-x64-full-pdfium.zip`。
- **SmartScreen 提示说明**：本版本尚未取得商业/SignPath Authenticode 代码签名证书，首次运行若弹出「Windows 已保护你的电脑」，请核对 `SHA256SUMS.txt` 与离线 Ed25519 签名 `SHA256SUMS.txt.sig` 后，点击 **更多信息 → 仍要运行**。
- **国内用户直连镜像**：`https://gitcode.com/honix/wispseek/releases/tag/v0.3.7`（已内置自动更新优先走国内镜像 + 强制 Ed25519 离线验签）。
