# End-to-End Clean Install -> Auto DB Creation -> Initial Index -> Clean Uninstall Verification
param(
    [string]$SetupExe = ""
)
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($SetupExe)) {
    $SetupExe = Join-Path $repoRoot "dist\WispSeek-Setup-0.1.0-x64-Full.exe"
}
if (-not (Test-Path $SetupExe)) {
    throw "Installer not found: $SetupExe"
}
$isFull = $SetupExe -match "Full"

$installDir = Join-Path $env:TEMP ("WispSeek-CleanInstall-" + [guid]::NewGuid().ToString("N"))
$dataDir = Join-Path $env:LOCALAPPDATA "WispSeek"
$sampleDir = Join-Path $env:TEMP ("WispSeek-FirstIndex-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $sampleDir | Out-Null
Set-Content -Path (Join-Path $sampleDir "welcome.txt") -Value "WispSeek 安装验证 文档全文检索 2026" -Encoding UTF8

try {
    Write-Output "1) Silent install ($SetupExe) -> $installDir"
    $p = Start-Process -FilePath $SetupExe -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/DIR=`"$installDir`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Installer failed with code $($p.ExitCode)" }

    $cliExe = Join-Path $installDir "wispseek.exe"
    $guiExe = Join-Path $installDir "wispseek-gui.exe"
    $uninsExe = Join-Path $installDir "unins000.exe"
    if (-not (Test-Path $cliExe) -or -not (Test-Path $guiExe) -or -not (Test-Path $uninsExe)) {
        throw "Expected installed binaries missing in $installDir"
    }
    if ($isFull -and -not (Test-Path (Join-Path $installDir "pdfium.dll"))) {
        throw "Expected pdfium.dll missing in Full installation: $installDir"
    }

    Write-Output "2) Auto DB creation & initial index -> $dataDir\index.db"
    $dbPath = Join-Path $dataDir "index.db"
    & $cliExe index --db $dbPath --roots $sampleDir | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Initial index failed" }
    if (-not (Test-Path $dbPath)) { throw "Database file was not created at $dbPath" }

    Write-Output "3) Verify search hit on installed binary"
    $searchOut = & $cliExe search --db $dbPath "全文检索 & 2026"
    if ($LASTEXITCODE -ne 0) { throw "Search failed" }
    if (-not ($searchOut -match "welcome\.txt")) {
        throw "Expected hit welcome.txt not found in output: $searchOut"
    }

    Write-Output "4) Clean silent uninstall"
    $u = Start-Process -FilePath $uninsExe -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait -PassThru
    if ($u.ExitCode -ne 0) { throw "Uninstaller failed with code $($u.ExitCode)" }
    Start-Sleep -Milliseconds 1200

    Write-Output "5) Assert zero residue (install dir, data dir, registry Run & Shell keys)"
    $leftInstall = Test-Path $installDir
    $leftData = Test-Path $dataDir
    $regKey = Get-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "WispSeek" -ErrorAction SilentlyContinue
    $shellDir = Test-Path "HKCU:\Software\Classes\Directory\shell\WispSeekSearch"
    $shellBg = Test-Path "HKCU:\Software\Classes\Directory\Background\shell\WispSeekSearch"
    if ($leftInstall) { throw "Residue found in install dir: $installDir" }
    if ($leftData) { throw "Residue found in data dir: $dataDir" }
    if ($null -ne $regKey) { throw "Residue found in HKCU Run registry key" }
    if ($shellDir -or $shellBg) { throw "Residue found in Explorer context menu registry keys" }

    Write-Output "M6_1_INSTALL_UNINSTALL_PASS: edition=$(if($isFull){'Full'}else{'Lite'}) install=ok auto_db=ok search=ok uninstall_residue=0"
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $sampleDir
}
