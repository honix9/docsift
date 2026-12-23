# WispSeek FAQ —— 常见问题排查

## 1. 为什么某个文件搜不到？

WispSeek 遵循“任何跳过或失败都必须可查原因”的原则。可按以下顺序排查：

1. **目录被护盘默认规则排除**
   为避免高频写盘与隐私泄露，默认排除 `Windows`、`AppData`、`Program Files`、`node_modules`、`.git`、`target`、`dist`、`build`、`.ssh`、`.gnupg`、`.aws` 等目录。请将文档放在常规资料目录，或在 CLI 中显式指定目标根目录。
2. **文件未处于已添加的根目录内**
   运行 `wispseek status --db <索引路径>` 查看已配置的 `roots` 列表。
3. **文件被标记为 `skipped` 或 `error`**
   可在 SQLite 索引库中直接查询该路径的 `status`、`error_kind` 与 `error_msg`：
   - `error_kind = unsupported`：扩展名不在支持列表、文件头含 NUL 字节（二进制文件）、图片体积低于 8 KB 图标过滤阈值，或 `.zip` 触发防炸弹保护（压缩比 >100）。
   - `error_kind = no_text`：扫描型纯图片 PDF，或图片中未识别到可读文字。
   - `error_kind = parse`：损坏的 Office（`.docx`/`.xlsx`/`.pptx`）或损坏的 PDF 文件。
   - `error_kind = timeout`：单个文件解析超过默认 30 秒上限，子进程已被安全终止。
   - `error_kind = io`：文件无读取权限或被其他程序独占锁死。
4. **符号链接**
   为防止目录死循环和越权遍历，默认不跟随符号链接（文件或目录链接）。

## 2. 为什么单个中文字符搜不到？

默认分词器采用 **NFKC + CJK bigram**：任意 2 个及以上连续汉字的子串均可直接命中（例如在“机器学习”中搜“学习”或“器学”）。单个独立汉字（前后无紧邻汉字）可直接命中。

## 3. 索引会伤 SSD 吗？

WispSeek 针对硬盘寿命做了 5 项专门设计：
- 不默认全盘扫描，仅监控用户选定的资料目录；
- 不在 SQLite 中冗余复制整份文档原文（相比冗余存原文减少约 60%–80% 写入与占用）；
- 实时监听使用防抖攒批落盘，避免每次保存都写数据库；
- 桌面端后台同步使用 Windows 低 I/O 优先级（`THREAD_MODE_BACKGROUND_BEGIN`）；
- 临时目录可用 `wispseek direct` 进行 0 写盘流式直搜。

## 4. 如何彻底清空索引或卸载？

- **清空索引**：退出 WispSeek，删除 `%LOCALAPPDATA%\WispSeek\index.db`（及同名 `-wal`/`-shm`/`.token` 文件）即可。
- **彻底卸载**：运行卸载程序（开始菜单 → Uninstall WispSeek），将自动清理程序目录、快捷方式、自启动注册表项以及 `%LOCALAPPDATA%\WispSeek` 数据目录，不留残留。
