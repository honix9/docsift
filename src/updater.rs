//! Privacy-first, zero-bloat self-updater for WispSeek.
//!
//! - Uses Windows native `WinHTTP` (`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`) so system
//!   proxies / VPNs work out of the box with zero extra HTTP/TLS crate bloat.
//! - Enforces a strict HTTPS host allowlist on both the initial request and every
//!   HTTP redirect hop (`api.github.com`, `github.com`, `*.githubusercontent.com`).
//! - Verifies every downloaded package against `SHA256SUMS.txt` using pure-Rust SHA-256
//!   before executing an Inno Setup silent upgrade or atomic portable `.old` swap.
//! - Never connects to the network unless explicitly requested by the user or enabled
//!   via the opt-in `update.auto_check` setting.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::Deserialize;

/// GitHub repository `owner/repo` hosting official WispSeek releases.
pub const GITHUB_REPO: &str = "honix9/wispseek";
/// Latest release API endpoint on GitHub.
pub const RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/honix9/wispseek/releases/latest";
/// Zero-rate-limit web redirect endpoint used automatically when `api.github.com`
/// returns HTTP 403/429 (common on shared VPN/proxy exit IPs).
pub const RELEASES_LATEST_WEB: &str = "https://github.com/honix9/wispseek/releases/latest";
/// Public browser-facing GitHub releases URL for fallback links.
pub const RELEASES_PAGE_URL: &str = "https://github.com/honix9/wispseek/releases";

/// Official domestic mirror repository on GitCode (fast direct access in mainland China).
pub const GITCODE_REPO: &str = "honix/wispseek";
/// GitCode Releases API endpoint (anonymous public JSON array).
pub const GITCODE_RELEASES_API: &str =
    "https://api.gitcode.com/api/v5/repos/honix/wispseek/releases";
/// Browser-facing GitCode releases page.
pub const GITCODE_RELEASES_PAGE: &str = "https://gitcode.com/honix/wispseek/releases";

/// Official Ed25519 release-signing public key (32 bytes, hex `5ae9b1d3...dfb1e7f`) embedded into WispSeek.
/// Every domestic mirror download MUST pass strict Ed25519 verification of `SHA256SUMS.txt.sig`
/// against this key before checking package SHA-256 or applying the update.
pub const RELEASE_VERIFY_PUBKEY: [u8; 32] = [
    0x5a, 0xe9, 0xb1, 0xd3, 0xb1, 0xe7, 0x6e, 0xe2, 0x55, 0x6d, 0x91, 0x11, 0x4d, 0xfb, 0x5e, 0x11,
    0x4d, 0xd1, 0x49, 0x53, 0x6b, 0x86, 0x10, 0x6f, 0xcd, 0x2b, 0x6e, 0x1a, 0x1d, 0xfb, 0x1e, 0x7f,
];

/// Minimum interval (seconds) between automatic background update checks (24h).
pub const AUTO_CHECK_INTERVAL_SECS: i64 = 86_400;

/// User preference controlling which update source is queried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateSourcePref {
    /// Prefer domestic GitCode mirror (4s fast failover), then automatically fall back to GitHub.
    #[default]
    Auto,
    /// Query GitCode domestic mirror only (requires valid Ed25519 signature).
    GitCode,
    /// Query GitHub official Releases only.
    GitHub,
}

impl UpdateSourcePref {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("github") => Self::GitHub,
            Some("gitcode") | Some("mirror") | Some("cn") => Self::GitCode,
            _ => Self::Auto,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::GitCode => "gitcode",
            Self::GitHub => "github",
        }
    }

    pub fn display_label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Auto, false) => "更新源：国内镜像优先（自动回退）",
            (Self::GitCode, false) => "更新源：仅 GitCode 国内镜像",
            (Self::GitHub, false) => "更新源：仅 GitHub 官方",
            (Self::Auto, true) => "Source: CN Mirror + GitHub Fallback",
            (Self::GitCode, true) => "Source: GitCode CN Mirror Only",
            (Self::GitHub, true) => "Source: GitHub Official Only",
        }
    }
}

/// Which upstream host served the matched [`ReleaseInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseSource {
    /// Domestic GitCode mirror (`honix/wispseek`) — Ed25519 signature MANDATORY.
    GitCode,
    /// Official GitHub Releases (`honix9/wispseek`) — Ed25519 verified whenever `.sig` is present.
    GitHub,
}

impl ReleaseSource {
    pub fn display_label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::GitCode, false) => "GitCode 国内镜像（Ed25519 离线验签）",
            (Self::GitHub, false) => "GitHub 官方源",
            (Self::GitCode, true) => "GitCode CN Mirror (Ed25519 Signed)",
            (Self::GitHub, true) => "GitHub Official",
        }
    }
}

/// Distribution edition detected from the running executable directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallEdition {
    /// Inno Setup installation with bundled `pdfium.dll`.
    InstalledFull,
    /// Inno Setup installation without `pdfium.dll`.
    InstalledLite,
    /// Portable ZIP directory with bundled `pdfium.dll`.
    PortableFull,
    /// Portable ZIP directory without `pdfium.dll`.
    PortableLite,
}

impl InstallEdition {
    /// Returns the exact release asset filename for `version` (without leading `v`).
    pub fn expected_asset_name(self, version: &str) -> String {
        let v = version.trim_start_matches(['v', 'V']);
        match self {
            Self::InstalledFull => format!("WispSeek-Setup-{v}-x64-Full.exe"),
            Self::InstalledLite => format!("WispSeek-Setup-{v}-x64-Lite.exe"),
            Self::PortableFull => format!("WispSeek-{v}-windows-x64-full-pdfium.zip"),
            Self::PortableLite => format!("WispSeek-{v}-windows-x64-portable.zip"),
        }
    }

    /// Whether this edition uses the Inno Setup installer.
    pub fn is_installer(self) -> bool {
        matches!(self, Self::InstalledFull | Self::InstalledLite)
    }

    /// Human-readable label for UI display.
    pub fn display_label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::InstalledFull, false) => "安装版 (Full · 含 PDFium)",
            (Self::InstalledLite, false) => "安装版 (Lite · 精简版)",
            (Self::PortableFull, false) => "便携版 (Full · 含 PDFium)",
            (Self::PortableLite, false) => "便携版 (Lite · 精简版)",
            (Self::InstalledFull, true) => "Installer (Full · PDFium)",
            (Self::InstalledLite, true) => "Installer (Lite)",
            (Self::PortableFull, true) => "Portable ZIP (Full · PDFium)",
            (Self::PortableLite, true) => "Portable ZIP (Lite)",
        }
    }
}

/// Detects whether the current executable belongs to an Installed/Portable Full/Lite build.
pub fn detect_edition(exe_dir: &Path) -> InstallEdition {
    let has_pdfium = exe_dir.join("pdfium.dll").is_file();
    let has_unins =
        exe_dir.join("unins000.exe").is_file() || exe_dir.join("unins001.exe").is_file();
    match (has_unins, has_pdfium) {
        (true, true) => InstallEdition::InstalledFull,
        (true, false) => InstallEdition::InstalledLite,
        (false, true) => InstallEdition::PortableFull,
        (false, false) => InstallEdition::PortableLite,
    }
}

/// Semantic version triple (`major.minor.patch`) with optional pre-release flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl SemVer {
    /// Parses `"v0.3.0"`, `"0.3.1"`, or `"0.3.1-rc.1"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match trimmed.split_once('-') {
            Some((c, p)) => (c, Some(p.split('+').next().unwrap_or(p).to_string())),
            None => (trimmed.split('+').next().unwrap_or(trimmed), None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts
            .next()
            .map(|s| s.parse::<u64>().ok())
            .unwrap_or(Some(0))?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            prerelease: pre.filter(|s| !s.is_empty()),
        })
    }

    /// Returns `true` when `self` is strictly newer than `other` under SemVer ordering.
    pub fn is_newer_than(&self, other: &Self) -> bool {
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => match (&self.prerelease, &other.prerelease) {
                // Stable release is newer than a prerelease of the same triple.
                (None, Some(_)) => true,
                (Some(_), None) => false,
                (None, None) => false,
                (Some(a), Some(b)) => a > b,
            },
        }
    }
}

/// Verified metadata for an available release (from domestic mirror or GitHub).
#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sha256sums_url: Option<String>,
    pub sha256sums_sig_url: Option<String>,
    pub source: ReleaseSource,
    pub edition: InstallEdition,
}

/// Outcome of checking GitHub for updates.
#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    UpToDate { current: String, latest: String },
    UpdateAvailable(ReleaseInfo),
}

/// Downloaded and SHA-256 verified update package ready to apply.
#[derive(Debug, Clone)]
pub struct VerifiedPackage {
    pub path: PathBuf,
    pub sha256_hex: String,
    pub version: String,
    pub edition: InstallEdition,
}

/// Outcome after applying a verified update package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Silent Inno Setup installer spawned; caller should exit immediately.
    InstallerLaunched,
    /// Portable files atomically swapped and new executable launched; caller should exit.
    PortableSwapped,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Parsed HTTPS URL components validated against the strict update host allowlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedHttpsUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

/// Validates that `url` is a clean `https://` URL pointing exclusively to trusted
/// GitHub release hosts (blocking `http://`, userinfo spoofing, non-443 ports, and
/// arbitrary third-party hosts).
pub fn validate_update_url(url: &str) -> Result<ValidatedHttpsUrl, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("无效的更新 URL".to_string());
    }
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| "出于安全限制，更新仅允许 HTTPS 链接".to_string())?;
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("更新 URL 包含非法主机或凭据字段".to_string());
    }
    let (host_raw, port) = match authority.split_once(':') {
        Some((h, p)) => {
            let port = p
                .parse::<u16>()
                .map_err(|_| "更新 URL 端口无效".to_string())?;
            if port != 443 {
                return Err("更新 URL 仅允许标准 443 端口".to_string());
            }
            (h, port)
        }
        None => (authority, 443u16),
    };
    let host = host_raw.to_ascii_lowercase();
    if !is_allowed_update_host(&host) {
        return Err(format!("拒绝访问未授权的更新主机：{host}"));
    }
    Ok(ValidatedHttpsUrl {
        host,
        port,
        path_and_query: path_and_query.to_string(),
    })
}

fn is_allowed_update_host(host: &str) -> bool {
    if host.is_empty()
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return false;
    }
    matches!(
        host,
        "api.github.com"
            | "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
            | "api.gitcode.com"
            | "gitcode.com"
            | "raw.gitcode.com"
    ) || host.ends_with(".githubusercontent.com")
        || host.ends_with(".gitcode.com")
        || host.ends_with(".gitcode.net")
        || host.ends_with(".myhuaweicloud.com")
}

/// Parses `SHA256SUMS.txt` into a map of `asset_filename -> lowercase 64-hex sha256`.
pub fn parse_sha256sums(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash_raw) = parts.next() else {
            continue;
        };
        let Some(file_raw) = parts.next() else {
            continue;
        };
        let hash = hash_raw.to_ascii_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let cleaned = file_raw.trim_start_matches('*');
        let file_name = cleaned.rsplit(['/', '\\']).next().unwrap_or(cleaned).trim();
        if !file_name.is_empty() {
            map.insert(file_name.to_string(), hash);
        }
    }
    map
}

/// Parses a GitHub release JSON response against `current_version` and `edition`.
pub fn evaluate_release_json(
    json_bytes: &[u8],
    current_version: &str,
    edition: InstallEdition,
) -> Result<UpdateCheckOutcome, String> {
    let rel: GhRelease = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("解析 GitHub Release 元数据失败：{e}"))?;
    if rel.draft || rel.prerelease {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: current_version.trim_start_matches(['v', 'V']).to_string(),
            latest: current_version.trim_start_matches(['v', 'V']).to_string(),
        });
    }
    let cur = SemVer::parse(current_version)
        .ok_or_else(|| format!("当前版本号格式异常：{current_version}"))?;
    let latest_ver = SemVer::parse(&rel.tag_name)
        .ok_or_else(|| format!("远程版本号格式异常：{}", rel.tag_name))?;
    let norm_latest = rel.tag_name.trim_start_matches(['v', 'V']).to_string();
    let norm_cur = current_version.trim_start_matches(['v', 'V']).to_string();

    if !latest_ver.is_newer_than(&cur) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: norm_cur,
            latest: norm_latest,
        });
    }

    let expected_name = edition.expected_asset_name(&norm_latest);
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected_name))
        .ok_or_else(|| {
            format!(
                "新版本 v{norm_latest} 已发布，但尚未包含当前版本对应的安装包（{expected_name}）"
            )
        })?;
    // Validate download URL early so UI never holds an untrusted URL.
    validate_update_url(&asset.browser_download_url)?;

    let sha_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());
    if let Some(ref u) = sha_url {
        validate_update_url(u)?;
    }

    let sig_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt.sig"))
        .map(|a| a.browser_download_url.clone());
    if let Some(ref u) = sig_url {
        validate_update_url(u)?;
    }

    let html_url = rel
        .html_url
        .filter(|u| validate_update_url(u).is_ok())
        .unwrap_or_else(|| format!("{RELEASES_PAGE_URL}/tag/{}", rel.tag_name));

    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: norm_latest,
        tag_name: rel.tag_name,
        name: rel.name.unwrap_or_default(),
        body: rel.body.unwrap_or_default(),
        html_url,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        sha256sums_url: sha_url,
        sha256sums_sig_url: sig_url,
        source: ReleaseSource::GitHub,
        edition,
    }))
}

/// Parses a GitCode Releases JSON array (`/api/v5/repos/:owner/:repo/releases`) against
/// `current_version` and `edition`.
///
/// Security: requires BOTH `SHA256SUMS.txt` and `SHA256SUMS.txt.sig` on the mirror so
/// domestic mirror downloads are always Ed25519-verified offline against `RELEASE_VERIFY_PUBKEY`.
pub fn evaluate_gitcode_releases_json(
    json_bytes: &[u8],
    current_version: &str,
    edition: InstallEdition,
) -> Result<UpdateCheckOutcome, String> {
    let releases: Vec<GhRelease> = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("解析 GitCode 镜像元数据失败：{e}"))?;
    let cur = SemVer::parse(current_version)
        .ok_or_else(|| format!("当前版本号格式异常：{current_version}"))?;
    let norm_cur = current_version.trim_start_matches(['v', 'V']).to_string();

    // Pick the newest non-draft, non-prerelease entry by SemVer.
    let mut best: Option<(SemVer, &GhRelease)> = None;
    for rel in &releases {
        if rel.draft || rel.prerelease {
            continue;
        }
        let Some(ver) = SemVer::parse(&rel.tag_name) else {
            continue;
        };
        if best.as_ref().is_none_or(|(bv, _)| ver.is_newer_than(bv)) {
            best = Some((ver, rel));
        }
    }

    let Some((latest_ver, rel)) = best else {
        return Err("GitCode 镜像仓库暂未发布正式版本".to_string());
    };
    let norm_latest = rel.tag_name.trim_start_matches(['v', 'V']).to_string();
    if !latest_ver.is_newer_than(&cur) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: norm_cur,
            latest: norm_latest,
        });
    }

    let expected_name = edition.expected_asset_name(&norm_latest);
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected_name))
        .ok_or_else(|| format!("GitCode 镜像 v{norm_latest} 暂未上传 {expected_name}"))?;
    validate_update_url(&asset.browser_download_url)?;

    let sha_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone())
        .ok_or_else(|| "GitCode 镜像缺少 SHA256SUMS.txt，已拒绝并回退".to_string())?;
    validate_update_url(&sha_url)?;

    let sig_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt.sig"))
        .map(|a| a.browser_download_url.clone())
        .ok_or_else(|| {
            "GitCode 镜像缺少 Ed25519 签名文件 SHA256SUMS.txt.sig，已拒绝并回退".to_string()
        })?;
    validate_update_url(&sig_url)?;

    let html_url = format!("{GITCODE_RELEASES_PAGE}/tag/{}", rel.tag_name);
    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: norm_latest,
        tag_name: rel.tag_name.clone(),
        name: rel.name.clone().unwrap_or_default(),
        body: rel.body.clone().unwrap_or_default(),
        html_url,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        sha256sums_url: Some(sha_url),
        sha256sums_sig_url: Some(sig_url),
        source: ReleaseSource::GitCode,
        edition,
    }))
}

/// Evaluates a `https://github.com/<repo>/releases/tag/<tag>` redirect URL when
/// the JSON API is rate-limited (HTTP 403/429) on shared proxy/VPN IPs.
pub fn evaluate_release_tag_fallback(
    redirect_url: &str,
    current_version: &str,
    edition: InstallEdition,
) -> Result<UpdateCheckOutcome, String> {
    validate_update_url(redirect_url)?;
    let (_, after) = redirect_url
        .split_once("/releases/tag/")
        .ok_or_else(|| "未能从 GitHub 重定向链接解析最新版本号".to_string())?;
    let tag_name = after
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if tag_name.is_empty() {
        return Err("GitHub 重定向标签为空".to_string());
    }
    let cur = SemVer::parse(current_version)
        .ok_or_else(|| format!("当前版本号格式异常：{current_version}"))?;
    let latest_ver =
        SemVer::parse(&tag_name).ok_or_else(|| format!("远程版本号格式异常：{tag_name}"))?;
    let norm_latest = tag_name.trim_start_matches(['v', 'V']).to_string();
    let norm_cur = current_version.trim_start_matches(['v', 'V']).to_string();
    if !latest_ver.is_newer_than(&cur) {
        return Ok(UpdateCheckOutcome::UpToDate {
            current: norm_cur,
            latest: norm_latest,
        });
    }
    let asset_name = edition.expected_asset_name(&norm_latest);
    let asset_url =
        format!("https://github.com/{GITHUB_REPO}/releases/download/{tag_name}/{asset_name}");
    let sha_url =
        format!("https://github.com/{GITHUB_REPO}/releases/download/{tag_name}/SHA256SUMS.txt");
    validate_update_url(&asset_url)?;
    validate_update_url(&sha_url)?;
    Ok(UpdateCheckOutcome::UpdateAvailable(ReleaseInfo {
        version: norm_latest,
        tag_name: tag_name.clone(),
        name: format!("WispSeek {tag_name}"),
        body: "当前出口 IP 已触发 GitHub API 匿名限流，已自动通过无限制通道检测到新版本。\n\n点击「去 GitHub 查看」可浏览完整更新日志；点击「立即下载并更新」仍会自动核对 SHA256SUMS.txt 完整性。".to_string(),
        html_url: redirect_url.to_string(),
        asset_name,
        asset_url,
        asset_size: 0,
        sha256sums_url: Some(sha_url),
        sha256sums_sig_url: None,
        source: ReleaseSource::GitHub,
        edition,
    }))
}

fn check_github_update(
    current_version: &str,
    edition: InstallEdition,
) -> Result<UpdateCheckOutcome, String> {
    match http_get_bytes(
        RELEASES_LATEST_API,
        "application/vnd.github+json",
        current_version,
        8_000,
    ) {
        Ok(bytes) => evaluate_release_json(&bytes, current_version, edition),
        Err(api_err) if api_err.contains("HTTP 403") || api_err.contains("HTTP 429") => {
            let loc =
                transport::probe_redirect_location(RELEASES_LATEST_WEB, current_version, 8_000)?;
            evaluate_release_tag_fallback(&loc, current_version, edition)
        }
        Err(api_err) => Err(api_err),
    }
}

fn check_gitcode_update(
    current_version: &str,
    edition: InstallEdition,
) -> Result<UpdateCheckOutcome, String> {
    let bytes = http_get_bytes(
        GITCODE_RELEASES_API,
        "application/json",
        current_version,
        4_000,
    )?;
    evaluate_gitcode_releases_json(&bytes, current_version, edition)
}

/// Checks for a newer WispSeek release using the configured source preference.
///
/// In [`UpdateSourcePref::Auto`] mode (default), queries the fast domestic GitCode mirror
/// first (4s timeout) and seamlessly falls back to official GitHub Releases if the mirror
/// is unavailable, unsigned, or behind.
pub fn check_for_update_with_source(
    current_version: &str,
    exe_dir: &Path,
    pref: UpdateSourcePref,
) -> Result<UpdateCheckOutcome, String> {
    let edition = detect_edition(exe_dir);
    match pref {
        UpdateSourcePref::GitHub => check_github_update(current_version, edition),
        UpdateSourcePref::GitCode => check_gitcode_update(current_version, edition),
        UpdateSourcePref::Auto => match check_gitcode_update(current_version, edition) {
            Ok(UpdateCheckOutcome::UpdateAvailable(info)) => {
                Ok(UpdateCheckOutcome::UpdateAvailable(info))
            }
            Ok(up_to_date) => {
                // Mirror says up-to-date; quickly check GitHub in case a brand-new release
                // hasn't synced yet, but return mirror's UpToDate smoothly if GitHub is slow/blocked.
                match check_github_update(current_version, edition) {
                    Ok(UpdateCheckOutcome::UpdateAvailable(gh)) => {
                        Ok(UpdateCheckOutcome::UpdateAvailable(gh))
                    }
                    _ => Ok(up_to_date),
                }
            }
            Err(_) => check_github_update(current_version, edition),
        },
    }
}

/// Checks for a newer version matching the running edition using `UpdateSourcePref::Auto`.
pub fn check_for_update(
    current_version: &str,
    exe_dir: &Path,
) -> Result<UpdateCheckOutcome, String> {
    check_for_update_with_source(current_version, exe_dir, UpdateSourcePref::Auto)
}

/// Downloads `info.sha256sums_url` (and `SHA256SUMS.txt.sig` for Ed25519 offline verification)
/// plus `info.asset_url`, verifies signature & SHA-256 strictly, and returns the verified
/// local package path in `%TEMP%\WispSeek-Update`.
pub fn download_and_verify_update<F>(
    info: &ReleaseInfo,
    current_version: &str,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<VerifiedPackage, String>
where
    F: FnMut(u64, Option<u64>),
{
    let sha_url = info.sha256sums_url.as_deref().ok_or_else(|| {
        "该 Release 缺少 SHA256SUMS.txt 校验文件，为确保安全已中止自动更新，请前往官网手动确认。"
            .to_string()
    })?;

    if cancel.load(Ordering::Relaxed) {
        return Err("已取消下载".to_string());
    }

    let sums_bytes = http_get_bytes(sha_url, "text/plain", current_version, 10_000)?;

    // Mandatory Ed25519 signature verification for domestic mirror (and whenever `.sig` is present on GitHub).
    let must_verify_sig =
        info.source == ReleaseSource::GitCode || info.sha256sums_sig_url.is_some();
    if must_verify_sig {
        let sig_url = info.sha256sums_sig_url.as_deref().ok_or_else(|| {
            "国内镜像缺少 Ed25519 签名文件（SHA256SUMS.txt.sig），出于安全策略已拒绝更新。"
                .to_string()
        })?;
        let sig_bytes = http_get_bytes(sig_url, "text/plain", current_version, 10_000)?;
        let sig_text = String::from_utf8_lossy(&sig_bytes);
        let sig_raw = parse_sig_hex(&sig_text)?;
        ed25519_verify_bytes(&RELEASE_VERIFY_PUBKEY, &sums_bytes, &sig_raw)?;
    }

    let sums_text = String::from_utf8_lossy(&sums_bytes);
    let sums = parse_sha256sums(&sums_text);
    let expected_hash = sums
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(&info.asset_name))
        .map(|(_, v)| v.clone())
        .ok_or_else(|| {
            format!(
                "SHA256SUMS.txt 中未找到 {} 的校验值，已中止自动更新。",
                info.asset_name
            )
        })?;

    let update_dir = std::env::temp_dir().join("WispSeek-Update");
    fs::create_dir_all(&update_dir).map_err(|e| format!("创建临时更新目录失败：{e}"))?;
    let safe_name = Path::new(&info.asset_name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "安装包文件名无效".to_string())?;
    let part_path = update_dir.join(format!("{safe_name}.part"));
    let final_path = update_dir.join(safe_name);
    let _ = fs::remove_file(&part_path);
    let _ = fs::remove_file(&final_path);

    let dl_res = http_download_to_file(
        &info.asset_url,
        current_version,
        &part_path,
        cancel,
        &mut on_progress,
    );
    if let Err(err) = dl_res {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    let actual_hash = sha256_file(&part_path)?;
    if actual_hash != expected_hash {
        let _ = fs::remove_file(&part_path);
        return Err(format!(
            "安装包 SHA-256 校验失败，文件可能损坏或被篡改，已自动删除。\n预期：{expected_hash}\n实际：{actual_hash}"
        ));
    }

    fs::rename(&part_path, &final_path).map_err(|e| format!("保存已校验安装包失败：{e}"))?;

    Ok(VerifiedPackage {
        path: final_path,
        sha256_hex: actual_hash,
        version: info.version.clone(),
        edition: info.edition,
    })
}

/// Applies a SHA-256 verified package:
/// - Installed editions launch Inno Setup silently (`/VERYSILENT /WISPSEEK_AUTOUPDATE=1`).
/// - Portable editions atomically swap binaries via `.old` rename and launch the new GUI.
pub fn apply_verified_update(
    pkg: &VerifiedPackage,
    exe_dir: &Path,
) -> Result<ApplyOutcome, String> {
    if pkg.edition.is_installer() {
        launch_silent_installer(&pkg.path)?;
        Ok(ApplyOutcome::InstallerLaunched)
    } else {
        apply_portable_zip_swap(&pkg.path, exe_dir)?;
        launch_restarted_portable_gui(exe_dir)?;
        Ok(ApplyOutcome::PortableSwapped)
    }
}

/// Cleans up leftover `*.old` files from a prior portable swap and stale temp files.
/// Safe to run on every GUI startup; retries briefly in case the exiting old process
/// is still releasing its file lock.
pub fn cleanup_old_binaries(exe_dir: &Path) {
    for attempt in 0..8 {
        let mut remaining = 0usize;
        if let Ok(rd) = fs::read_dir(exe_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("old"))
                    && fs::remove_file(&p).is_err()
                {
                    remaining += 1;
                }
            }
        }
        // Remove any leftover staging directory.
        let staging = exe_dir.join("_wispseek_update_staging");
        if staging.exists() {
            let _ = fs::remove_dir_all(&staging);
        }
        if remaining == 0 {
            break;
        }
        if attempt < 7 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    // Best-effort cleanup of temp update installers older than current launch.
    let temp_dir = std::env::temp_dir().join("WispSeek-Update");
    if temp_dir.is_dir() {
        let _ = fs::remove_dir_all(&temp_dir);
    }
}

fn launch_silent_installer(installer_path: &Path) -> Result<(), String> {
    std::process::Command::new(installer_path)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
            "/RESTARTAPPLICATIONS",
            "/WISPSEEK_AUTOUPDATE=1",
        ])
        .spawn()
        .map_err(|e| format!("启动静默更新安装程序失败：{e}"))?;
    Ok(())
}

fn launch_restarted_portable_gui(exe_dir: &Path) -> Result<(), String> {
    let gui_exe = exe_dir.join("wispseek-gui.exe");
    std::process::Command::new(&gui_exe)
        .arg("--cleanup-old")
        .current_dir(exe_dir)
        .spawn()
        .map_err(|e| format!("重启新版 WispSeek 失败：{e}"))?;
    Ok(())
}

/// Extracts a verified portable ZIP into a staging directory inside `exe_dir`, validates
/// every path, and atomically swaps files using `.old` renames (with automatic rollback
/// if any move fails).
pub fn apply_portable_zip_swap(zip_path: &Path, exe_dir: &Path) -> Result<(), String> {
    let staging = exe_dir.join("_wispseek_update_staging");
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging).map_err(|e| format!("创建更新暂存目录失败：{e}"))?;

    let extract_res = extract_zip_safely(zip_path, &staging);
    if let Err(err) = extract_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    // Support both flat ZIPs and single-top-folder-wrapped ZIPs.
    let source_root = detect_extracted_root(&staging);
    if !source_root.join("wispseek-gui.exe").is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err("更新压缩包结构异常：未找到 wispseek-gui.exe".to_string());
    }

    let mut files = Vec::new();
    collect_relative_files(&source_root, &source_root, &mut files)?;

    // Track (target_path, backup_old_path_if_existed) for rollback on error.
    let mut swapped: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for rel in files {
        let src = source_root.join(&rel);
        let dst = exe_dir.join(&rel);
        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                rollback_swap(&swapped);
                let _ = fs::remove_dir_all(&staging);
                return Err(format!("创建目标子目录失败：{e}"));
            }
        }
        let backup = if dst.exists() {
            let old_path = append_old_extension(&dst);
            let _ = fs::remove_file(&old_path);
            if let Err(e) = fs::rename(&dst, &old_path) {
                rollback_swap(&swapped);
                let _ = fs::remove_dir_all(&staging);
                return Err(format!("备份旧文件 {} 失败：{e}", dst.display()));
            }
            Some(old_path)
        } else {
            None
        };

        if let Err(e) = fs::rename(&src, &dst) {
            // Put back the current file's backup too before rolling back earlier ones.
            if let Some(ref b) = backup {
                let _ = fs::rename(b, &dst);
            }
            rollback_swap(&swapped);
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("写入新文件 {} 失败：{e}", dst.display()));
        }
        swapped.push((dst, backup));
    }

    let _ = fs::remove_dir_all(&staging);
    Ok(())
}

fn append_old_extension(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".old");
    PathBuf::from(os)
}

fn rollback_swap(swapped: &[(PathBuf, Option<PathBuf>)]) {
    for (dst, backup) in swapped.iter().rev() {
        let _ = fs::remove_file(dst);
        if let Some(old) = backup {
            let _ = fs::rename(old, dst);
        }
    }
}

fn detect_extracted_root(staging: &Path) -> PathBuf {
    if staging.join("wispseek-gui.exe").is_file() {
        return staging.to_path_buf();
    }
    if let Ok(rd) = fs::read_dir(staging) {
        let dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        if dirs.len() == 1 && dirs[0].join("wispseek-gui.exe").is_file() {
            return dirs[0].clone();
        }
    }
    staging.to_path_buf()
}

fn collect_relative_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("读取暂存目录失败：{e}"))?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_relative_files(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| format!("解析相对路径失败：{e}"))?;
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

fn extract_zip_safely(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let f = File::open(zip_path).map_err(|e| format!("打开更新压缩包失败：{e}"))?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| format!("解析更新压缩包失败：{e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包条目失败：{e}"))?;
        let rel = sanitize_zip_entry_path(entry.name())?;
        let out_path = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("创建解压目录失败：{e}"))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建解压父目录失败：{e}"))?;
            }
            let mut out = File::create(&out_path).map_err(|e| format!("创建解压文件失败：{e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("解压文件失败：{e}"))?;
        }
    }
    Ok(())
}

fn sanitize_zip_entry_path(raw: &str) -> Result<PathBuf, String> {
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("拒绝解压包含非法路径的压缩包条目：{raw}"));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("压缩包条目路径为空".to_string());
    }
    Ok(clean)
}

// ============================================================================
// Pure-Rust Ed25519 Offline Release Signing & Verification (RFC 8032)
// ============================================================================

fn parse_fixed_hex<const N: usize>(raw: &str, label: &str) -> Result<[u8; N], String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if cleaned.len() != N * 2 {
        return Err(format!(
            "{label} 十六进制长度无效（期望 {} 字符，实际 {}）",
            N * 2,
            cleaned.len()
        ));
    }
    let mut out = [0u8; N];
    let bytes = cleaned.as_bytes();
    for i in 0..N {
        let hi = (bytes[i * 2] as char)
            .to_digit(16)
            .ok_or_else(|| format!("{label} 包含非法十六进制字符"))?;
        let lo = (bytes[i * 2 + 1] as char)
            .to_digit(16)
            .ok_or_else(|| format!("{label} 包含非法十六进制字符"))?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Ok(out)
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Parses a 64-byte Ed25519 signature from a 128-char hex string (e.g. `SHA256SUMS.txt.sig`).
pub fn parse_sig_hex(raw: &str) -> Result<[u8; 64], String> {
    parse_fixed_hex::<64>(raw, "Ed25519 签名")
}

/// Derives the 32-byte Ed25519 verifying public key from a 32-byte private seed.
pub fn ed25519_pubkey_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    let sk = SigningKey::from_bytes(seed);
    sk.verifying_key().to_bytes()
}

/// Signs `message` with a 32-byte Ed25519 private seed, returning the 64-byte signature.
pub fn ed25519_sign_bytes(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let sk = SigningKey::from_bytes(seed);
    sk.sign(message).to_bytes()
}

/// Strictly verifies `sig` over `message` against `pubkey` (RFC 8032, rejects malleable/zero keys).
pub fn ed25519_verify_bytes(
    pubkey: &[u8; 32],
    message: &[u8],
    sig: &[u8; 64],
) -> Result<(), String> {
    if pubkey.iter().all(|&b| b == 0) {
        return Err("内置 Ed25519 公钥尚未配置，已拒绝镜像验签".to_string());
    }
    let vk =
        VerifyingKey::from_bytes(pubkey).map_err(|_| "内置 Ed25519 公钥格式无效".to_string())?;
    let signature = Signature::from_bytes(sig);
    vk.verify_strict(message, &signature)
        .map_err(|_| "Ed25519 离线签名校验失败！校验清单可能已被篡改，已中止更新。".to_string())
}

/// Reads the 32-byte hex private seed from `key_path` and returns its 32-byte public key + hex.
pub fn read_pubkey_from_key_file(key_path: &Path) -> Result<([u8; 32], String), String> {
    let raw = fs::read_to_string(key_path)
        .map_err(|e| format!("读取签名私钥失败 ({}): {e}", key_path.display()))?;
    let seed = parse_fixed_hex::<32>(&raw, "Ed25519 私钥")?;
    let pk = ed25519_pubkey_from_seed(&seed);
    let hex = encode_hex_lower(&pk);
    Ok((pk, hex))
}

/// Signs `input_path` (e.g. `dist/SHA256SUMS.txt`) using the private seed in `key_path`
/// and writes a 128-char hex signature file to `sig_out_path`.
pub fn sign_file_with_key_file(
    key_path: &Path,
    input_path: &Path,
    sig_out_path: &Path,
) -> Result<String, String> {
    let raw_key = fs::read_to_string(key_path)
        .map_err(|e| format!("读取签名私钥失败 ({}): {e}", key_path.display()))?;
    let seed = parse_fixed_hex::<32>(&raw_key, "Ed25519 私钥")?;
    let msg = fs::read(input_path)
        .map_err(|e| format!("读取待签名文件失败 ({}): {e}", input_path.display()))?;
    let sig = ed25519_sign_bytes(&seed, &msg);
    let sig_hex = encode_hex_lower(&sig);
    fs::write(sig_out_path, format!("{sig_hex}\n"))
        .map_err(|e| format!("写入签名文件失败 ({}): {e}", sig_out_path.display()))?;
    Ok(sig_hex)
}

/// Verifies `input_path` against hex signature file `sig_path` using `pubkey`.
pub fn verify_file_signature(
    input_path: &Path,
    sig_path: &Path,
    pubkey: &[u8; 32],
) -> Result<(), String> {
    let msg = fs::read(input_path)
        .map_err(|e| format!("读取待验签文件失败 ({}): {e}", input_path.display()))?;
    let sig_raw = fs::read_to_string(sig_path)
        .map_err(|e| format!("读取签名文件失败 ({}): {e}", sig_path.display()))?;
    let sig = parse_sig_hex(&sig_raw)?;
    ed25519_verify_bytes(pubkey, &msg, &sig)
}

// ============================================================================
// Pure-Rust FIPS 180-4 SHA-256 (zero external crypto dependencies)
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming pure-Rust SHA-256 hasher.
pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize_hex(mut self) -> String {
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&self.total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{word:08x}");
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

/// Computes lowercase hex SHA-256 of a byte slice.
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}

/// Computes lowercase hex SHA-256 of a file using streaming 64 KB reads.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("读取待校验文件失败：{e}"))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("校验读取失败：{e}"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize_hex())
}

// ============================================================================
// Native Windows WinHTTP HTTPS transport (auto system proxy, zero bloat)
// ============================================================================

#[cfg(windows)]
mod transport {
    use super::*;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
        WINHTTP_QUERY_STATUS_CODE,
    };

    const MAX_REDIRECTS: usize = 5;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct HInternet(*mut core::ffi::c_void);
    impl Drop for HInternet {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    unsafe fn query_header_string(req: *mut core::ffi::c_void, info_level: u32) -> Option<String> {
        let mut byte_len: u32 = 0;
        WinHttpQueryHeaders(
            req,
            info_level,
            null(),
            null_mut(),
            &mut byte_len,
            null_mut(),
        );
        if byte_len == 0 {
            return None;
        }
        let u16_len = (byte_len as usize).div_ceil(2) + 1;
        let mut buf = vec![0u16; u16_len];
        let ok = WinHttpQueryHeaders(
            req,
            info_level,
            null(),
            buf.as_mut_ptr().cast(),
            &mut byte_len,
            null_mut(),
        );
        if ok == 0 {
            return None;
        }
        let chars = (byte_len as usize) / 2;
        let slice = &buf[..chars.min(buf.len())];
        let trimmed = slice.split(|&c| c == 0).next().unwrap_or(slice);
        Some(String::from_utf16_lossy(trimmed))
    }

    pub fn fetch_streaming<W, F>(
        initial_url: &str,
        accept: &str,
        current_version: &str,
        timeout_ms: i32,
        cancel: Option<&AtomicBool>,
        mut writer: W,
        mut on_progress: F,
    ) -> Result<u64, String>
    where
        W: FnMut(&[u8]) -> Result<(), String>,
        F: FnMut(u64, Option<u64>),
    {
        let ua = to_wide(&format!("WispSeek/{current_version}"));
        let session = unsafe {
            let mut h = WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            );
            if h.is_null() {
                h = WinHttpOpen(
                    ua.as_ptr(),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    null(),
                    null(),
                    0,
                );
            }
            if h.is_null() {
                return Err(format!("初始化 WinHTTP 失败（错误码 {}）", GetLastError()));
            }
            WinHttpSetTimeouts(h, timeout_ms, timeout_ms, timeout_ms, timeout_ms * 3);
            HInternet(h)
        };

        let mut current_url = initial_url.to_string();
        let method = to_wide("GET");
        let extra_headers = to_wide(&format!(
            "Accept: {accept}\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
        ));

        for _hop in 0..=MAX_REDIRECTS {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err("已取消下载".to_string());
            }
            let parsed = validate_update_url(&current_url)?;
            let host_w = to_wide(&parsed.host);
            let path_w = to_wide(&parsed.path_and_query);

            let conn = unsafe {
                let h = WinHttpConnect(session.0, host_w.as_ptr(), parsed.port, 0);
                if h.is_null() {
                    return Err(format!(
                        "连接 {} 失败（错误码 {}）",
                        parsed.host,
                        GetLastError()
                    ));
                }
                HInternet(h)
            };

            let req = unsafe {
                let h = WinHttpOpenRequest(
                    conn.0,
                    method.as_ptr(),
                    path_w.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                );
                if h.is_null() {
                    return Err(format!("创建 HTTPS 请求失败（错误码 {}）", GetLastError()));
                }
                let mut policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
                WinHttpSetOption(
                    h,
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    (&mut policy as *mut u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
                HInternet(h)
            };

            unsafe {
                let sent = WinHttpSendRequest(
                    req.0,
                    extra_headers.as_ptr(),
                    (extra_headers.len() - 1) as u32,
                    null_mut(),
                    0,
                    0,
                    0,
                );
                if sent == 0 {
                    return Err(format!(
                        "无法连接 GitHub（错误码 {}）。若当前网络无法直连 GitHub，请检查系统代理或前往 GitHub 手动下载。",
                        GetLastError()
                    ));
                }
                if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
                    return Err(format!(
                        "等待 GitHub 响应超时或失败（错误码 {}）。",
                        GetLastError()
                    ));
                }

                let mut status_code: u32 = 0;
                let mut status_len = std::mem::size_of::<u32>() as u32;
                if WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&mut status_code as *mut u32).cast(),
                    &mut status_len,
                    null_mut(),
                ) == 0
                {
                    return Err("读取 HTTP 状态码失败".to_string());
                }

                if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
                    let loc = query_header_string(req.0, WINHTTP_QUERY_LOCATION)
                        .ok_or_else(|| "收到重定向但缺少 Location 头".to_string())?;
                    current_url = loc;
                    continue;
                }

                if status_code != 200 {
                    return Err(format!("GitHub 返回 HTTP {status_code}"));
                }

                let total_len = query_header_string(req.0, WINHTTP_QUERY_CONTENT_LENGTH)
                    .and_then(|s| s.trim().parse::<u64>().ok());

                let mut downloaded: u64 = 0;
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                        return Err("已取消下载".to_string());
                    }
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 {
                        return Err(format!("读取响应流失败（错误码 {}）", GetLastError()));
                    }
                    if avail == 0 {
                        break;
                    }
                    let to_read = (avail as usize).min(buf.len()) as u32;
                    let mut read_now: u32 = 0;
                    if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), to_read, &mut read_now) == 0
                    {
                        return Err(format!("下载数据中断（错误码 {}）", GetLastError()));
                    }
                    if read_now == 0 {
                        break;
                    }
                    writer(&buf[..read_now as usize])?;
                    downloaded = downloaded.saturating_add(read_now as u64);
                    on_progress(downloaded, total_len);
                }

                return Ok(downloaded);
            }
        }

        Err("HTTPS 重定向次数超过上限".to_string())
    }

    pub fn probe_redirect_location(
        url: &str,
        current_version: &str,
        timeout_ms: i32,
    ) -> Result<String, String> {
        let parsed = validate_update_url(url)?;
        let ua = to_wide(&format!("WispSeek/{current_version}"));
        let session = unsafe {
            let mut h = WinHttpOpen(
                ua.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            );
            if h.is_null() {
                h = WinHttpOpen(
                    ua.as_ptr(),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    null(),
                    null(),
                    0,
                );
            }
            if h.is_null() {
                return Err(format!("初始化 WinHTTP 失败（错误码 {}）", GetLastError()));
            }
            WinHttpSetTimeouts(h, timeout_ms, timeout_ms, timeout_ms, timeout_ms * 2);
            HInternet(h)
        };
        let host_w = to_wide(&parsed.host);
        let path_w = to_wide(&parsed.path_and_query);
        let method = to_wide("HEAD");

        let conn = unsafe {
            let h = WinHttpConnect(session.0, host_w.as_ptr(), parsed.port, 0);
            if h.is_null() {
                return Err(format!(
                    "连接 {} 失败（错误码 {}）",
                    parsed.host,
                    GetLastError()
                ));
            }
            HInternet(h)
        };
        let req = unsafe {
            let h = WinHttpOpenRequest(
                conn.0,
                method.as_ptr(),
                path_w.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            );
            if h.is_null() {
                return Err(format!("创建 HTTPS 请求失败（错误码 {}）", GetLastError()));
            }
            let mut policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            WinHttpSetOption(
                h,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&mut policy as *mut u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
            HInternet(h)
        };
        unsafe {
            if WinHttpSendRequest(req.0, null(), 0, null_mut(), 0, 0, 0) == 0 {
                return Err(format!("无法连接 GitHub（错误码 {}）", GetLastError()));
            }
            if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
                return Err(format!("等待 GitHub 响应失败（错误码 {}）", GetLastError()));
            }
            let mut status_code: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status_code as *mut u32).cast(),
                &mut status_len,
                null_mut(),
            );
            if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
                let loc = query_header_string(req.0, WINHTTP_QUERY_LOCATION)
                    .ok_or_else(|| "GitHub 重定向缺少 Location 头".to_string())?;
                validate_update_url(&loc)?;
                Ok(loc)
            } else {
                Err(format!("GitHub 返回非预期状态 HTTP {status_code}"))
            }
        }
    }
}

#[cfg(not(windows))]
mod transport {
    use super::*;

    pub fn probe_redirect_location(
        _url: &str,
        _current_version: &str,
        _timeout_ms: i32,
    ) -> Result<String, String> {
        Err("内置自动更新网络传输目前仅在 Windows 上启用".to_string())
    }

    pub fn fetch_streaming<W, F>(
        _initial_url: &str,
        _accept: &str,
        _current_version: &str,
        _timeout_ms: i32,
        _cancel: Option<&AtomicBool>,
        _writer: W,
        _on_progress: F,
    ) -> Result<u64, String>
    where
        W: FnMut(&[u8]) -> Result<(), String>,
        F: FnMut(u64, Option<u64>),
    {
        Err("内置自动更新网络传输目前仅在 Windows 上启用".to_string())
    }
}

fn http_get_bytes(
    url: &str,
    accept: &str,
    current_version: &str,
    timeout_ms: i32,
) -> Result<Vec<u8>, String> {
    const MAX_META_BYTES: usize = 4 * 1024 * 1024;
    let mut out = Vec::new();
    transport::fetch_streaming(
        url,
        accept,
        current_version,
        timeout_ms,
        None,
        |chunk| {
            if out.len().saturating_add(chunk.len()) > MAX_META_BYTES {
                return Err("远程元数据超出安全大小上限".to_string());
            }
            out.extend_from_slice(chunk);
            Ok(())
        },
        |_, _| {},
    )?;
    Ok(out)
}

fn http_download_to_file<F>(
    url: &str,
    current_version: &str,
    dest_path: &Path,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<u64, String>
where
    F: FnMut(u64, Option<u64>),
{
    let mut f = File::create(dest_path).map_err(|e| format!("创建临时下载文件失败：{e}"))?;
    let total = transport::fetch_streaming(
        url,
        "application/octet-stream",
        current_version,
        15_000,
        Some(cancel),
        |chunk| {
            f.write_all(chunk)
                .map_err(|e| format!("写入下载文件失败：{e}"))
        },
        on_progress,
    )?;
    f.flush().map_err(|e| format!("刷新下载文件失败：{e}"))?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn semver_ordering_and_parsing() {
        let v030 = SemVer::parse("v0.3.0").unwrap();
        let v031 = SemVer::parse("0.3.1").unwrap();
        let v031_rc = SemVer::parse("v0.3.1-rc.1").unwrap();
        let v040 = SemVer::parse("v0.4.0").unwrap();
        assert!(v031.is_newer_than(&v030));
        assert!(!v030.is_newer_than(&v031));
        assert!(!v030.is_newer_than(&v030));
        assert!(v031.is_newer_than(&v031_rc));
        assert!(!v031_rc.is_newer_than(&v031));
        assert!(v040.is_newer_than(&v031));
    }

    #[test]
    fn url_allowlist_blocks_spoofing_and_http() {
        assert!(validate_update_url(RELEASES_LATEST_API).is_ok());
        assert!(validate_update_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/abc"
        )
        .is_ok());
        assert!(
            validate_update_url("http://api.github.com/repos/honix9/wispseek/releases/latest")
                .is_err()
        );
        assert!(validate_update_url("https://evil.example.com/wispseek.exe").is_err());
        assert!(validate_update_url("https://github.com.evil.org/wispseek.exe").is_err());
        assert!(validate_update_url("https://api.github.com@evil.com/x").is_err());
        assert!(validate_update_url("https://api.github.com:8443/repos").is_err());
    }

    #[test]
    fn parse_sha256sums_handles_standard_and_prefixed_lines() {
        let sample = "\
fad9c0d2665cde4132d1f08987cf1dd5bead4efa62421eb766c1b2a105a3b58e  WispSeek-Setup-0.3.0-x64-Full.exe
AF68F788E91A0E55FF9482DC62BF7F5502A2FA9CC5E61A6D8A0C28D571FDF9CE *dist/WispSeek-Setup-0.3.0-x64-Lite.exe
# comment
short  broken.exe
";
        let map = parse_sha256sums(sample);
        assert_eq!(map.len(), 2);
        assert_eq!(
            map.get("WispSeek-Setup-0.3.0-x64-Full.exe").unwrap(),
            "fad9c0d2665cde4132d1f08987cf1dd5bead4efa62421eb766c1b2a105a3b58e"
        );
        assert_eq!(
            map.get("WispSeek-Setup-0.3.0-x64-Lite.exe").unwrap(),
            "af68f788e91a0e55ff9482dc62bf7f5502a2fa9cc5e61a6d8a0c28d571fdf9ce"
        );
    }

    #[test]
    fn edition_detection_and_release_matching() {
        let tmp = std::env::temp_dir().join(format!("wispseek_ed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        assert_eq!(detect_edition(&tmp), InstallEdition::PortableLite);
        fs::write(tmp.join("pdfium.dll"), b"dll").unwrap();
        assert_eq!(detect_edition(&tmp), InstallEdition::PortableFull);
        fs::write(tmp.join("unins000.exe"), b"unins").unwrap();
        assert_eq!(detect_edition(&tmp), InstallEdition::InstalledFull);
        fs::remove_file(tmp.join("pdfium.dll")).unwrap();
        assert_eq!(detect_edition(&tmp), InstallEdition::InstalledLite);
        let _ = fs::remove_dir_all(&tmp);

        let json = br#"{
            "tag_name": "v0.3.1",
            "name": "WispSeek v0.3.1",
            "body": "Bug fixes",
            "html_url": "https://github.com/honix9/wispseek/releases/tag/v0.3.1",
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "WispSeek-Setup-0.3.1-x64-Full.exe",
                    "browser_download_url": "https://github.com/honix9/wispseek/releases/download/v0.3.1/WispSeek-Setup-0.3.1-x64-Full.exe",
                    "size": 7600000
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/honix9/wispseek/releases/download/v0.3.1/SHA256SUMS.txt",
                    "size": 420
                }
            ]
        }"#;
        let out = evaluate_release_json(json, "0.3.0", InstallEdition::InstalledFull).unwrap();
        match out {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "0.3.1");
                assert_eq!(info.asset_name, "WispSeek-Setup-0.3.1-x64-Full.exe");
                assert!(info.sha256sums_url.is_some());
            }
            _ => panic!("expected UpdateAvailable"),
        }
        let up_to_date =
            evaluate_release_json(json, "0.3.1", InstallEdition::InstalledFull).unwrap();
        assert!(matches!(up_to_date, UpdateCheckOutcome::UpToDate { .. }));

        // Verify zero-rate-limit 302 redirect fallback parser
        let fb = evaluate_release_tag_fallback(
            "https://github.com/honix9/wispseek/releases/tag/v0.3.2",
            "0.3.1",
            InstallEdition::InstalledFull,
        )
        .unwrap();
        match fb {
            UpdateCheckOutcome::UpdateAvailable(info) => {
                assert_eq!(info.version, "0.3.2");
                assert_eq!(info.asset_name, "WispSeek-Setup-0.3.2-x64-Full.exe");
                assert!(info
                    .sha256sums_url
                    .unwrap()
                    .ends_with("/v0.3.2/SHA256SUMS.txt"));
            }
            _ => panic!("expected UpdateAvailable from redirect fallback"),
        }
        let fb_same = evaluate_release_tag_fallback(
            "https://github.com/honix9/wispseek/releases/tag/v0.3.1",
            "0.3.1",
            InstallEdition::InstalledFull,
        )
        .unwrap();
        assert!(matches!(fb_same, UpdateCheckOutcome::UpToDate { .. }));
    }

    #[test]
    fn portable_zip_swap_and_cleanup() {
        let base = std::env::temp_dir().join(format!("wispseek_swap_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let app_dir = base.join("app");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(app_dir.join("wispseek-gui.exe"), b"old-gui").unwrap();
        fs::write(app_dir.join("wispseek.exe"), b"old-cli").unwrap();

        let zip_path = base.join("update.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("wispseek-gui.exe", opts).unwrap();
            zw.write_all(b"new-gui-v031").unwrap();
            zw.start_file("wispseek.exe", opts).unwrap();
            zw.write_all(b"new-cli-v031").unwrap();
            zw.finish().unwrap();
        }

        apply_portable_zip_swap(&zip_path, &app_dir).unwrap();
        assert_eq!(
            fs::read(app_dir.join("wispseek-gui.exe")).unwrap(),
            b"new-gui-v031"
        );
        assert_eq!(
            fs::read(app_dir.join("wispseek-gui.exe.old")).unwrap(),
            b"old-gui"
        );

        cleanup_old_binaries(&app_dir);
        assert!(!app_dir.join("wispseek-gui.exe.old").exists());
        assert!(!app_dir.join("wispseek.exe.old").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
