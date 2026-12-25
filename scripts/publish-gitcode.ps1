<#
.SYNOPSIS
  Signs dist\SHA256SUMS.txt with the local Ed25519 release key and publishes the
  WispSeek release assets to the domestic GitCode mirror (honix/wispseek).

.EXAMPLE
  $env:GITCODE_TOKEN = "your_gitcode_personal_access_token"
  .\scripts\publish-gitcode.ps1 -Tag v0.3.4
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Tag,
    [string]$Repo = "honix/wispseek",
    [string]$KeyFile = "$env:USERPROFILE\.wispseek-signing\release.key"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "dist"
$ver = $Tag.TrimStart('v', 'V')

$cli = Join-Path $root "target\release\wispseek.exe"
$dbgCli = Join-Path $root "target\debug\wispseek.exe"
$distCli = Join-Path $dist "wispseek.exe"
if ((Test-Path $dbgCli) -and ((-not (Test-Path $cli)) -or ((Get-Item $dbgCli).LastWriteTimeUtc -gt (Get-Item $cli).LastWriteTimeUtc))) {
    $cli = $dbgCli
}
if (-not (Test-Path $cli)) { $cli = $distCli }
if (-not (Test-Path $cli)) { throw "wispseek.exe not found in target\release\, target\debug\, or dist\" }

$sums = Join-Path $dist "SHA256SUMS.txt"
$sig = Join-Path $dist "SHA256SUMS.txt.sig"
if (-not (Test-Path $sums)) { throw "Missing $sums" }
if (-not (Test-Path $KeyFile)) { throw "Missing Ed25519 private signing key at $KeyFile" }

Write-Output "1) Signing $sums with Ed25519 key..."
& $cli sign --key $KeyFile $sums --out $sig
if ($LASTEXITCODE -ne 0) { throw "Ed25519 sign failed" }

Write-Output "2) Verifying signature against built-in public key..."
& $cli sign --verify $sums $sig
if ($LASTEXITCODE -ne 0) { throw "Ed25519 verify failed! Ensure RELEASE_VERIFY_PUBKEY matches $KeyFile" }

$token = $env:GITCODE_TOKEN
if ([string]::IsNullOrWhiteSpace($token)) {
    $token = [Environment]::GetEnvironmentVariable("GITCODE_TOKEN", "User")
}
if ([string]::IsNullOrWhiteSpace($token)) {
    Write-Output ""
    Write-Output "SIGNED_OK: $sig is ready."
    Write-Output "Tip: Set `$env:GITCODE_TOKEN (GitCode Personal Access Token) to upload automatically,"
    Write-Output "or manually upload these 6 files from dist\ to https://gitcode.com/$Repo/releases/new ($Tag):"
    Write-Output "  - WispSeek-Setup-$ver-x64-Full.exe"
    Write-Output "  - WispSeek-Setup-$ver-x64-Lite.exe"
    Write-Output "  - WispSeek-$ver-windows-x64-full-pdfium.zip"
    Write-Output "  - WispSeek-$ver-windows-x64-portable.zip"
    Write-Output "  - SHA256SUMS.txt"
    Write-Output "  - SHA256SUMS.txt.sig"
    exit 0
}

$notesPath = Join-Path $root "RELEASE_NOTES_$Tag.md"
$notes = if (Test-Path $notesPath) {
    [System.IO.File]::ReadAllText($notesPath, [System.Text.Encoding]::UTF8)
} else {
    "WispSeek $Tag domestic mirror release (Ed25519 signed)."
}

$headers = @{
    "Authorization" = "Bearer $token"
    "PRIVATE-TOKEN" = $token
    "User-Agent" = "WispSeek-Release-Sync"
    "Accept" = "application/json"
}

Write-Output "3) Creating GitCode Release $Tag on $Repo..."
$createUrl = "https://api.gitcode.com/api/v5/repos/$Repo/releases"
$bodyObj = @{
    tag_name = $Tag
    name = "WispSeek $Tag"
    body = $notes
    prerelease = $false
    target_commitish = "main"
}
$bodyBytes = [System.Text.Encoding]::UTF8.GetBytes(($bodyObj | ConvertTo-Json -Depth 4))
try {
    $null = Invoke-RestMethod -Method Post -Uri $createUrl -Headers $headers -ContentType "application/json; charset=utf-8" -Body $bodyBytes
    Write-Output "   Release $Tag created."
} catch {
    Write-Output "   Release $Tag may already exist, continuing to attach files..."
}

$assets = @(
    "WispSeek-Setup-$ver-x64-Full.exe",
    "WispSeek-Setup-$ver-x64-Lite.exe",
    "WispSeek-$ver-windows-x64-full-pdfium.zip",
    "WispSeek-$ver-windows-x64-portable.zip",
    "SHA256SUMS.txt",
    "SHA256SUMS.txt.sig"
)

foreach ($a in $assets) {
    $fp = Join-Path $dist $a
    if (-not (Test-Path $fp)) { throw "Missing asset: $fp" }
    Write-Output "4) Uploading $a to GitCode..."
    $upUrl = "https://api.gitcode.com/api/v5/repos/$Repo/releases/$Tag/upload_url?file_name=$([uri]::EscapeDataString($a))"
    $meta = Invoke-RestMethod -Method Get -Uri $upUrl -Headers $headers
    $putUrl = $meta.url
    if (-not $putUrl) { throw "GitCode upload_url did not return presigned URL for $a" }
    $putHeaders = @{}
    if ($meta.headers) {
        $meta.headers.PSObject.Properties | ForEach-Object { $putHeaders[$_.Name] = $_.Value }
    }
    $bytes = [System.IO.File]::ReadAllBytes($fp)
    $null = Invoke-RestMethod -Method Put -Uri $putUrl -Headers $putHeaders -Body $bytes
    Write-Output "   Uploaded $a ($($bytes.Length) bytes)"
}

Write-Output "GITCODE_RELEASE_SYNC_OK: https://gitcode.com/$Repo/releases/tag/$Tag"
