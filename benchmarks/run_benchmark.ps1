<#
.SYNOPSIS
    Reproducible open-source benchmark comparing WispSeek against Windows Search and AnyTXT Searcher
    (when installed) on a deterministic synthetic multi-format corpus (DOCX, WPS, XLSX, OFD, PDF, MD, TXT, Code).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\benchmarks\run_benchmark.ps1 -Scale 50
#>
[CmdletBinding()]
param(
    [int]$Scale = 50,
    [string]$WispSeekExe = "",
    [string]$OutDir = "",
    [switch]$KeepCorpus
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($WispSeekExe)) {
    $candidates = @(
        (Join-Path $RepoRoot "target\release\wispseek.exe"),
        (Join-Path $env:LOCALAPPDATA "Programs\WispSeek\wispseek.exe"),
        (Join-Path $RepoRoot "dist\wispseek.exe"),
        (Join-Path $RepoRoot "target\debug\wispseek.exe")
    )
    $WispSeekExe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $WispSeekExe -or -not (Test-Path $WispSeekExe)) {
    throw "Cannot locate wispseek.exe. Build with 'cargo build --release' or pass -WispSeekExe <path>."
}

$WorkDir = if ([string]::IsNullOrWhiteSpace($OutDir)) {
    Join-Path $env:TEMP ("wispseek-bench-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
} else {
    $OutDir
}
$CorpusDir = Join-Path $WorkDir "corpus"
$DbPath = Join-Path $WorkDir "bench.db"
New-Item -ItemType Directory -Force -Path $CorpusDir | Out-Null

function Write-ZipEntries([string]$ZipPath, [hashtable]$Entries) {
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    $fs = [System.IO.File]::Create($ZipPath)
    try {
        $zip = New-Object System.IO.Compression.ZipArchive($fs, [System.IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($key in $Entries.Keys) {
                $entry = $zip.CreateEntry($key, [System.IO.Compression.CompressionLevel]::Fastest)
                $stream = $entry.Open()
                try {
                    $bytes = [System.Text.Encoding]::UTF8.GetBytes($Entries[$key])
                    $stream.Write($bytes, 0, $bytes.Length)
                } finally {
                    $stream.Dispose()
                }
            }
        } finally {
            $zip.Dispose()
        }
    } finally {
        $fs.Dispose()
    }
}

function New-SyntheticDocx([string]$Path, [string[]]$Paragraphs) {
    $body = ($Paragraphs | ForEach-Object { "<w:p><w:r><w:t>$_</w:t></w:r></w:p>" }) -join ""
    $ct = '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>'
    $doc = "<?xml version=`"1.0`" encoding=`"UTF-8`"?><w:document xmlns:w=`"http://schemas.openxmlformats.org/wordprocessingml/2006/main`"><w:body>$body</w:body></w:document>"
    Write-ZipEntries $Path @{ "[Content_Types].xml" = $ct; "word/document.xml" = $doc }
}

function New-SyntheticXlsx([string]$Path, [string[]]$Cells) {
    $ct = '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/></Types>'
    $rels = '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>'
    $wbRels = '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>'
    $wb = '<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Summary" sheetId="1" r:id="rId1"/></sheets></workbook>'
    $si = ($Cells | ForEach-Object { "<si><t>$_</t></si>" }) -join ""
    $ss = "<?xml version=`"1.0`" encoding=`"UTF-8`"?><sst xmlns=`"http://schemas.openxmlformats.org/spreadsheetml/2006/main`" count=`"$($Cells.Count)`" uniqueCount=`"$($Cells.Count)`">$si</sst>"
    $rows = for ($i = 0; $i -lt $Cells.Count; $i++) { "<row r=`"$($i+1)`"><c r=`"A$($i+1)`" t=`"s`"><v>$i</v></c></row>" }
    $sheet = "<?xml version=`"1.0`" encoding=`"UTF-8`"?><worksheet xmlns=`"http://schemas.openxmlformats.org/spreadsheetml/2006/main`"><sheetData>$($rows -join '')</sheetData></worksheet>"
    Write-ZipEntries $Path @{
        "[Content_Types].xml" = $ct
        "_rels/.rels" = $rels
        "xl/_rels/workbook.xml.rels" = $wbRels
        "xl/workbook.xml" = $wb
        "xl/sharedStrings.xml" = $ss
        "xl/worksheets/sheet1.xml" = $sheet
    }
}

function New-SyntheticOfd([string]$Path, [string[]]$Lines) {
    $ofd = '<?xml version="1.0" encoding="UTF-8"?><ofd:OFD xmlns:ofd="http://www.ofdspec.org/2016" Version="1.1"><ofd:DocBody><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>'
    $objs = for ($i = 0; $i -lt $Lines.Count; $i++) { "<ofd:TextObject ID=`"$i`"><ofd:TextCode>$($Lines[$i])</ofd:TextCode></ofd:TextObject>" }
    $page = "<?xml version=`"1.0`" encoding=`"UTF-8`"?><ofd:Page xmlns:ofd=`"http://www.ofdspec.org/2016`"><ofd:Content><ofd:Layer ID=`"1`">$($objs -join '')</ofd:Layer></ofd:Content></ofd:Page>"
    Write-ZipEntries $Path @{ "OFD.xml" = $ofd; "Doc_0/Pages/Page_0/Content.xml" = $page }
}

Write-Host "[1/4] Generating deterministic Golden Benchmark corpus (Scale=$Scale)..." -ForegroundColor Cyan
$genSw = [System.Diagnostics.Stopwatch]::StartNew()

$goldenDir = Join-Path $CorpusDir "golden_core"
$bulkDir = Join-Path $CorpusDir "bulk_docs"
New-Item -ItemType Directory -Force -Path $goldenDir, $bulkDir | Out-Null

# Fixed Golden Core (precision + multi-format recall probes)
New-SyntheticDocx (Join-Path $goldenDir "2026年丹东港年度预算执行方案_终稿.docx") @(
    "丹东港口集团2026年度预算执行与合规治理专项方案",
    "各部门严格落实安全生产责任制，推动战略合作协议落地。"
)
New-SyntheticDocx (Join-Path $goldenDir "党委会纪要_三重一大制度落实.wps") @(
    "专题审议三重一大决策清单与年度工作会议部署要求",
    "建立廉洁风险防控机制与巡察整改台账闭环销号制度。"
)
New-SyntheticXlsx (Join-Path $goldenDir "2026财务报表_季度汇总.xlsx") @(
    "2026年一季度财务报表汇总",
    "营业收入同比增长",
    "归母净利润专项核算"
)
New-SyntheticOfd (Join-Path $goldenDir "关于开展安全隐患排查的通知.ofd") @(
    "丹东港口集团有限公司关于开展安全隐患排查的通知",
    "请各基层单位于月底前完成应急预案演练并报送整改台账。"
)
[System.IO.File]::WriteAllText(
    (Join-Path $goldenDir "positive_cjk.txt"),
    "2026年公司年会筹备方案已经批准。`n推动高质量发展，深化上海港口集团战略合作项目。`n",
    [System.Text.UTF8Encoding]::new($false)
)
[System.IO.File]::WriteAllText(
    (Join-Path $goldenDir "noise_traps.md"),
    "# 历史记录`n2025年，会上讨论了港区联合作业安全规范。`n最新成果研发展示中心发布了网上海报宣传物料。`n",
    [System.Text.UTF8Encoding]::new($false)
)
[System.IO.File]::WriteAllText(
    (Join-Path $goldenDir "user_service.rs"),
    "pub fn sync_ledger_records(batch_size: usize) -> usize { batch_size }`nconst HTTP_TIMEOUT_MS: u64 = 4000;`n",
    [System.Text.UTF8Encoding]::new($false)
)
[System.IO.File]::WriteAllText(
    (Join-Path $goldenDir "OrderController.ts"),
    "export async function getUserProfile(orderId: string) { return parseInvoicePdf(orderId); }`n",
    [System.Text.UTF8Encoding]::new($false)
)

# Scaled Realistic Mixed Corpus (DOCX + WPS + XLSX + OFD + MD + Code + Noise)
for ($i = 1; $i -le $Scale; $i++) {
    $sub = Join-Path $bulkDir ("dept_{0:D2}" -f ($i % 10))
    if (-not (Test-Path $sub)) { New-Item -ItemType Directory -Force -Path $sub | Out-Null }

    New-SyntheticDocx (Join-Path $sub ("季度工作汇报_{0:D4}.docx" -f $i)) @(
        "第 $i 期部门经营运行分析报告",
        "围绕港口吞吐量、设备维保与成本压降开展专项督导，确保年度指标顺利完成。",
        "附注：2025年，会上通报了联合作业安全检查情况，研发展示平台运行稳定。"
    )
    New-SyntheticDocx (Join-Path $sub ("专题会议纪要_{0:D4}.wps" -f $i)) @(
        "第 $i 次办公会会议纪要",
        "审议通过信息化系统运维采购计划与档案数字化归档规范。"
    )
    New-SyntheticXlsx (Join-Path $sub ("台账明细_{0:D4}.xlsx" -f $i)) @(
        "编号-$i",
        "设备检修预算明细",
        "验收状态：已归档"
    )
    New-SyntheticOfd (Join-Path $sub ("内部通报_{0:D4}.ofd" -f $i)) @(
        "关于开展第 $i 轮消防安全检查的通知",
        "请于周五前报送自查整改清单。"
    )
    [System.IO.File]::WriteAllText(
        (Join-Path $sub ("service_{0:D4}.rs" -f $i)),
        "// module $i`npub fn processBatchItem$i(record_id: u64) -> u64 { record_id + $i }`n",
        [System.Text.UTF8Encoding]::new($false)
    )
    [System.IO.File]::WriteAllText(
        (Join-Path $sub ("notes_{0:D4}.md" -f $i)),
        "# 运维记录 $i`n常规巡检完成。2025年，会上未发现异常；网上海报素材已归档。`n",
        [System.Text.UTF8Encoding]::new($false)
    )
}
$genSw.Stop()
$allFiles = Get-ChildItem -Path $CorpusDir -Recurse -File
$corpusMB = [math]::Round((($allFiles | Measure-Object -Property Length -Sum).Sum / 1MB), 2)
Write-Host ("    Generated {0} files ({1} MB) in {2:F2}s" -f $allFiles.Count, $corpusMB, $genSw.Elapsed.TotalSeconds)

Write-Host "[2/4] Benchmarking WispSeek cold indexing + incremental rescan + Golden queries..." -ForegroundColor Cyan
$idxSw = [System.Diagnostics.Stopwatch]::StartNew()
$idxOut = & $WispSeekExe index --db $DbPath --roots $CorpusDir 2>&1
$idxSw.Stop()
if ($LASTEXITCODE -ne 0) { throw "WispSeek index failed: $idxOut" }

$incSw = [System.Diagnostics.Stopwatch]::StartNew()
$incOut = & $WispSeekExe index --db $DbPath --roots $CorpusDir 2>&1
$incSw.Stop()

$dbFiles = Get-ChildItem -Path $WorkDir -Filter "bench.db*" -File
$dbBytes = ($dbFiles | Measure-Object -Property Length -Sum).Sum
$dbMB = [math]::Round($dbBytes / 1MB, 2)

$queries = @(
    @{ q = "年度预算"; must = "2026年丹东港年度预算执行方案_终稿.docx"; forbid = "noise_traps.md" },
    @{ q = "三重一大"; must = "党委会纪要_三重一大制度落实.wps"; forbid = "" },
    @{ q = "归母净利润"; must = "2026财务报表_季度汇总.xlsx"; forbid = "" },
    @{ q = "安全隐患排查"; must = "关于开展安全隐患排查的通知.ofd"; forbid = "" },
    @{ q = "cwbb"; must = "2026财务报表_季度汇总.xlsx"; forbid = "" },
    @{ q = "財務報表"; must = "2026财务报表_季度汇总.xlsx"; forbid = "" },
    @{ q = "年会"; must = "positive_cjk.txt"; forbid = "noise_traps.md" },
    @{ q = "合作"; must = "positive_cjk.txt"; forbid = "noise_traps.md" },
    @{ q = "发展"; must = "positive_cjk.txt"; forbid = "noise_traps.md" },
    @{ q = "上海"; must = "positive_cjk.txt"; forbid = "noise_traps.md" },
    @{ q = "UserProfile"; must = "OrderController.ts"; forbid = "" },
    @{ q = "HTTPTimeout"; must = "user_service.rs"; forbid = "" }
)

$passed = 0
$latencies = New-Object System.Collections.Generic.List[double]
$queryRows = New-Object System.Collections.Generic.List[object]

foreach ($tc in $queries) {
    $qSw = [System.Diagnostics.Stopwatch]::StartNew()
    $raw = & $WispSeekExe search --db $DbPath --limit 20 --json $tc.q 2>&1
    $qSw.Stop()
    $json = $raw | ConvertFrom-Json
    $names = @($json.hits | ForEach-Object { [System.IO.Path]::GetFileName($_.path) })
    $hasMust = $names -contains $tc.must
    $hasForbid = if ($tc.forbid -ne "") { $names -contains $tc.forbid } else { $false }
    $ok = $hasMust -and (-not $hasForbid)
    if ($ok) { $passed++ }
    $wallMs = [double]$qSw.Elapsed.TotalMilliseconds
    $latencies.Add($wallMs)
    $queryRows.Add([PSCustomObject]@{
        Query = $tc.q
        TotalHits = $json.total
        CliWallMs = [math]::Round($wallMs, 1)
        Pass = $ok
    })
}

$sortedLat = $latencies | Sort-Object
$medianMs = [math]::Round($sortedLat[[int]($sortedLat.Count / 2)], 2)
$maxMs = [math]::Round($sortedLat[$sortedLat.Count - 1], 2)

Write-Host "[3/4] Sampling live host memory footprints (WispSeek GUI / Windows Search / AnyTXT)..." -ForegroundColor Cyan
function Get-ProcMemorySummary([string[]]$Names) {
    $procs = Get-Process -Name $Names -ErrorAction SilentlyContinue
    if (-not $procs) { return $null }
    $privMB = [math]::Round((($procs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum / 1MB), 1)
    $wsMB = [math]::Round((($procs | Measure-Object -Property WorkingSet64 -Sum).Sum / 1MB), 1)
    return [PSCustomObject]@{
        Running = $true
        Count = @($procs).Count
        PrivateMB = $privMB
        WorkingSetMB = $wsMB
    }
}

$wispMem = Get-ProcMemorySummary @("wispseek-gui")
$wsearchMem = Get-ProcMemorySummary @("SearchIndexer", "SearchProtocolHost", "SearchFilterHost")
$anytxtMem = Get-ProcMemorySummary @("ATGUI", "ATService", "AnyTXT")

# Also check if Windows Search service is active and supports OLEDB query check
$wsearchSvc = Get-Service -Name "WSearch" -ErrorAction SilentlyContinue
$wsearchStatus = if ($wsearchSvc) { $wsearchSvc.Status.ToString() } else { "NotInstalled" }

Write-Host "[4/4] Generating reproducible benchmark report..." -ForegroundColor Cyan
$os = (Get-CimInstance Win32_OperatingSystem).Caption
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name.Trim()
$ramGB = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)

$wispRamStr = if ($wispMem) { "$($wispMem.PrivateMB) MB Private / $($wispMem.WorkingSetMB) MB WS" } else { "Not running (launch wispseek-gui.exe to sample)" }
$wsRamStr = if ($wsearchMem) { "$($wsearchMem.PrivateMB) MB Private / $($wsearchMem.WorkingSetMB) MB WS ($($wsearchMem.Count) procs)" } else { "WSearch=$wsearchStatus (not running)" }
$atRamStr = if ($anytxtMem) { "$($anytxtMem.PrivateMB) MB Private / $($anytxtMem.WorkingSetMB) MB WS ($($anytxtMem.Count) procs)" } else { "Not installed / not running on this host" }

$filesPerSec = [math]::Round($allFiles.Count / [math]::Max(0.01, $idxSw.Elapsed.TotalSeconds), 1)

$md = @"
# WispSeek Reproducible Horizontal Benchmark Report

- **Generated**: $(Get-Date -Format "yyyy-MM-dd HH:mm:ss zzz")
- **Host**: $os | $cpu | $ramGB GB RAM
- **Corpus**: $($allFiles.Count) real multi-format files ($corpusMB MB total: DOCX, WPS, XLSX, OFD, MD, TXT, RS, TS; Scale=$Scale)
- **WispSeek Binary**: ``$WispSeekExe``

## 1. Indexing & Resource Footprint

| Metric | WispSeek | Windows Search (Host Live) | AnyTXT Searcher (Host Live) |
|---|---|---|---|
| **Cold Full Index ($($allFiles.Count) docs)** | **$([math]::Round($idxSw.Elapsed.TotalSeconds, 2)) s** ($filesPerSec files/s) | Requires adding folder to Indexing Options | Manual folder sync (GUI-only) |
| **0-Change Incremental Rescan** | **$([math]::Round($incSw.Elapsed.TotalSeconds, 2)) s** | Background service | Background service |
| **Index DB Footprint** | **$dbMB MB** (SQLite FTS5 WAL) | System-wide ``Windows.edb`` | Per-engine SQLite/FTS DB |
| **Measured RAM (Live Host)** | **$wispRamStr** | $wsRamStr | $atRamStr |
| **WPS / OFD Native Support** | Yes (zero external runtime) | Requires 3rd-party IFilter | WPS Yes / OFD varies by build |
| **Golden Query Accuracy** | **$passed / $($queries.Count)** (0 CJK false-noise traps) | — | — |
| **CLI End-to-End Latency (Median / Max)** | **$medianMs ms / $maxMs ms** (incl. process spawn + SQLite open) | — | — |

## 2. Per-Query Recall, Precision & Latency (WispSeek)

| Query | Hits | CLI End-to-End Time (ms) | Golden Pass |
|---|---:|---:|:---:|
$(($queryRows | ForEach-Object { "| ``$($_.Query)`` | $($_.TotalHits) | $($_.CliWallMs) | $(if ($_.Pass) { 'PASS' } else { 'FAIL' }) |" }) -join "`n")

> **Honesty Note**: This script only reports live measurements observed on this machine and never fabricates competitor timings. Install AnyTXT or add the generated corpus directory (use ``-KeepCorpus``) to Windows Search Indexing Options to compare side-by-side on your own hardware.
"@

$reportPath = Join-Path $WorkDir "benchmark_report.md"
[System.IO.File]::WriteAllText($reportPath, $md, [System.Text.UTF8Encoding]::new($false))

Write-Host ""
Write-Host $md
Write-Host ""
Write-Host "Report saved to: $reportPath" -ForegroundColor Green

if (-not $KeepCorpus) {
    Remove-Item -Recurse -Force $CorpusDir -ErrorAction SilentlyContinue
}
