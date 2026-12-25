# WispSeek 分发与信任体系上架指南（SignPath 免费代码签名 + Winget + Scoop）

为彻底消除 Windows SmartScreen 未签名拦截、并打通一行命令安装渠道，按以下三步完成官方分发：

---

## 一、申请 SignPath Foundation 免费开源代码签名（消除 SmartScreen 蓝屏警告）

> SignPath Foundation 为非商业开源项目提供**完全免费**的 Windows 代码签名证书与自动化签名流水线。

1. **前置条件（本仓库已全部就绪）**：
   - 公开 OSI 开源协议：`LICENSE-MIT` / `LICENSE-APACHE`；
   - 根目录代码签名政策文件：[CODE_SIGNING.md](../CODE_SIGNING.md)；
   - 公开 GitHub 仓库与 Releases：`https://github.com/honix9/wispseek`。
2. **提交申请**：
   - 访问 `https://signpath.org/projects/submit/`；
   - 填入仓库地址 `https://github.com/honix9/wispseek` 与政策链接 `https://github.com/honix9/wispseek/blob/main/CODE_SIGNING.md`；
   - 等待审核邮件（通常 3–7 个工作日）。
3. **接入 GitHub Actions 签名**：
   - 审核通过后在 GitHub Repo Settings → Secrets 添加 `SIGNPATH_API_TOKEN` 与 `SIGNPATH_ORG_ID`；
   - 在 Release Workflow 中调用 `signpath/github-action-submit-signing-request@v1` 对 `wispseek.exe`、`wispseek-gui.exe` 及 Inno Setup 安装包完成签名后再上传 GitHub Releases。

---

## 二、上架微软官方 Winget（`winget install WispSeek.WispSeek`）

本仓库已自动维护同步版本的 Winget 单文件清单：[packaging/winget/WispSeek.yaml](../packaging/winget/WispSeek.yaml)。

1. 安装微软官方提单工具：
   ```powershell
   winget install Microsoft.WingetCreate
   ```
2. 一键校验并向 `microsoft/winget-pkgs` 提交 PR：
   ```powershell
   wingetcreate submit --token <你的GitHubPAT> packaging\winget\WispSeek.yaml
   ```
   *(或首次建包运行 `wingetcreate new https://github.com/honix9/wispseek/releases/download/v0.3.3/WispSeek-Setup-0.3.3-x64-Full.exe` 自动生成多文件规范清单并提 PR)*。
3. 以后每次发新版只需一行同步更新：
   ```powershell
   wingetcreate update WispSeek.WispSeek -v 0.3.3 -u https://github.com/honix9/wispseek/releases/download/v0.3.3/WispSeek-Setup-0.3.3-x64-Full.exe -s
   ```

---

## 三、上架 Scoop（极客绿色便携渠道）

本仓库已内置标准 Scoop 清单：[packaging/scoop/wispseek.json](../packaging/scoop/wispseek.json)（已配置 `checkver: "github"` 与 `autoupdate`，后续版本自动跟随更新）。

- **独立 Bucket（立刻可用）**：用户可直接运行：
  ```powershell
  scoop install https://raw.githubusercontent.com/honix9/wispseek/main/packaging/scoop/wispseek.json
  ```
- **提交至官方 `ScoopInstaller/Extras`**：仓库达到 Scoop Extras 门槛（通常 ≥ 30 Stars）后，直接将 `packaging/scoop/wispseek.json` 提 PR 至 `ScoopInstaller/Extras` 的 `bucket/wispseek.json`。
