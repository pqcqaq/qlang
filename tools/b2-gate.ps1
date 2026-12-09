#requires -Version 7.0
<#
.SYNOPSIS
  B2 S3 双跑门禁：一条命令判定 stage1 == oracle、qlf 输出确定性、stage1/stage2 .ll
  等值，以及 golden 基线的生成与复跑比对。

.DESCRIPTION
  本脚本是 B2 阶段的收口（gate）工具，只做"跑既有工具 + 判据 + 出报告"，不实现
  新差分逻辑，也不编译 Rust 代码（frontend-diff 自身的 oracle 解析契约见下）。

  步骤（执行顺序 A -> D -> B -> C，报告按任务书顺序 a-e 输出）：
    A. oracle 等值：调用 tools/frontend-diff.ps1（-OracleMode auto）。全量要求
       3668/3668 且 diff=0（known/updated 也必须为 0）。报告与摘要复制进 -OutDir。
    D. golden 基线：harness 的 golden flat 名只由文件相对路径决定、不含 stage，
       因此每个 stage 必须独立 golden 目录（<OutDir>/golden/<stage>/）。生成时用
       -OracleMode golden -UpdateGolden -ConfirmUpdate 逐 stage 冻结 qlf 输出，
       并与步骤 A 的 oracle sha 逐项交叉核对；复跑时逐 stage 做 golden compare。
       golden 模式默认「有基线就比对、没有就生成」；-RefreshGolden 强制重建。
    B. 确定性：对 DetTier 子集（默认 T0，含 4 个 stage）独立跑 Repeat 次 harness，
       比较每一项（file|stage）的 oracleSha / qlangSha / status 是否完全一致。
    C. 双跑 .ll 等值：对 selfhost/frontend 包分别以 --frontend=rust 与
       --frontend=selfhost --qlf <qlf> 做 package 默认构建，产物
       selfhost/frontend/target/ql/debug/main.ll 复制到报告目录后逐字节比较；
       不一致时给出首差字节偏移、两侧 hex 窗口与所在行文本。package 构建单元会把
       包内被 use 的 sibling 模块内联进同一个编译单元，因此一个 .ll 覆盖全部模块。
       注：`ql build ... --emit llvm-ir -o <file>` 不支持 package（多 target 时
       --output 报错），因此步骤 C 用默认构建 + 复制产物（report 缺口 1）。

  退出码：0 = 全部判据通过（显式 skipped 不视为失败）；1 = 任一判据 fail/error；
           2 = 用法或基础设施错误（缺 harness 等）。

  报告产物（-OutDir 下）：
    report.json          机读报告（schema=b2-gate-report/1，步骤/数字/耗时/verdict）
    summary.csv          步骤汇总（长表，便于 diff）
    logs/                总 log + 每个子步骤的完整 stdout/stderr
    oracle-report.json   frontend-diff 的原始报告（步骤 A 的权威证据）
    golden/manifest.json golden 基线清单（版本/时间/每文件 sha256/来源）
    harness/...          frontend-diff 各次运行的 report.json / report.md

.PARAMETER Tier
  传给 frontend-diff 的 tier：all|T0|T1|T2|T3|T4，默认 all。

.PARAMETER Stage
  传给 frontend-diff 的 stage：all|tokens|span|ast|hir，默认 all。
  golden 生成只允许全量（Tier=all、Stage=all、Limit=0）。

.PARAMETER Repeat
  确定性步骤的独立运行次数，默认 2（>=2 才启用）。1 表示跳过该步骤。

.PARAMETER OracleMode
  golden = 全量门禁：已有基线则逐 stage 复跑比对，没有则生成（需先通过步骤 A）；
  compare = 只复跑比对，基线缺失即失败。

.PARAMETER OutDir
  产物目录，默认 target/b2-gate（相对仓库根）。

.PARAMETER QlfExe
  stage2（Qlang 自举前端）可执行文件。缺省顺序：-QlfExe > 步骤 A 报告里的
  qlang.exe > golden manifest 记录 > frontend-diff 的默认搜索列表。

.PARAMETER QlExe
  ql 可执行文件。缺省：target/debug/ql.exe、target/release/ql.exe、PATH 里的 ql。

.PARAMETER Frontend
  selfhost = 完整双跑比较（默认，验收模式）；rust = 只构建 rust 侧 .ll 作为调试证据，
  跳过逐字节比较（步骤 C 记为 skipped，报告标注验收不完整）。

.PARAMETER Limit
  传给 frontend-diff 的文件数上限（0 = 不限）。用于本地冒烟；非 0 时报告标注
  fullScale=false，golden 生成被禁用。

.PARAMETER ExpectedItems
  全量判据的 item 数（文件 x stage），默认 3668。语料变化时需与 tester 同步该值。

.PARAMETER ExpectModules
  selfhost 前端源码模块数下限，默认 13（计划 §4.2 的 13 个模块；B2 S1 新增
  wire.ql 后当前为 14）。双跑 .ll 要求至少这么多个 .ql 模块被 package 构建覆盖。

.PARAMETER IrMode
  package = 对 selfhost/frontend 包各构建一次 .ll（默认，权威判据）；
  per-file = 逐 .ql 直接构建后比较（实验性：单文件构建不做包内 import 解析，
  多数模块会构建失败，仅用于诊断，不进入验收路径）。

.PARAMETER DetTier
  确定性步骤使用的 tier，默认 T0（32 文件 x 4 stage = 128 项）。all 表示全量。

.PARAMETER HarnessOracleMode
  传给 frontend-diff 步骤 A 的 -OracleMode，默认 auto。若 oracle 二进制缺失，
  auto 会通过 `cargo run` 构建 dev-only crate（frontend-diff 既有契约）；要求
  严格不编译时先构建 oracle 再传 exe。

.PARAMETER RefreshGolden
  忽略已有 golden 基线并强制重建（生成前仍要求步骤 A 通过）。

.PARAMETER TimeoutSec
  单次 harness 子进程超时秒数，默认 1800。

.PARAMETER Jobs
  传给 frontend-diff 的并行度（0 = harness 自行决定）。

.PARAMETER KeepWork
  保留 harness 的 work 目录（默认由 harness 清理）与本脚本自测临时目录。

.PARAMETER DryRun
  只打印路径解析结果与将执行的命令，不写报告、不启动任何子进程。

.PARAMETER WhatIf
  -DryRun 的同义参数（便于按任务书示例直接调用）。

.PARAMETER SelfTest
  运行脚本内建自测（子进程封装、首差比较、hex/文本定位、flat 名与 CSV 转义），
  不触碰仓库、不编译、不运行 harness；全部通过 exit 0。

.EXAMPLE
  pwsh -NoProfile -File tools/b2-gate.ps1 -DryRun

.EXAMPLE
  pwsh -NoProfile -File tools/b2-gate.ps1 -Tier all -Stage all -Repeat 2

.EXAMPLE
  pwsh -NoProfile -File tools/b2-gate.ps1 -Tier T0 -Limit 20 -Repeat 1
#>
[CmdletBinding()]
param(
    [ValidateSet('all', 'T0', 'T1', 'T2', 'T3', 'T4')]
    [string]$Tier = 'all',

    [ValidateSet('all', 'tokens', 'span', 'ast', 'hir')]
    [string]$Stage = 'all',

    [ValidateRange(1, 10)]
    [int]$Repeat = 2,

    [ValidateSet('golden', 'compare')]
    [string]$OracleMode = 'golden',

    [string]$OutDir = 'target/b2-gate',

    [string]$QlfExe = '',

    [string]$QlExe = '',

    [ValidateSet('selfhost', 'rust')]
    [string]$Frontend = 'selfhost',

    [ValidateRange(0, 1000000)]
    [int]$Limit = 0,

    [ValidateRange(1, 1000000)]
    [int]$ExpectedItems = 3668,

    [ValidateRange(0, 10000)]
    [int]$ExpectModules = 13,

    [ValidateSet('package', 'per-file')]
    [string]$IrMode = 'package',

    [ValidateSet('T0', 'T1', 'T2', 'T3', 'T4', 'all')]
    [string]$DetTier = 'T0',

    [ValidateSet('auto', 'exe', 'cargo')]
    [string]$HarnessOracleMode = 'auto',

    [ValidateRange(30, 100000)]
    [int]$TimeoutSec = 1800,

    [ValidateRange(0, 256)]
    [int]$Jobs = 0,

    [switch]$RefreshGolden,

    [switch]$KeepWork,

    [switch]$DryRun,

    [switch]$WhatIf,

    [switch]$SelfTest
)

# ---------------------------------------------------------------------------
# 常量与全局状态
# ---------------------------------------------------------------------------
$ErrorActionPreference = 'Stop'

$script:ScriptDir = $PSScriptRoot
if (-not $script:ScriptDir) {
    $script:ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
}
$script:Root = Split-Path -Parent $script:ScriptDir
$script:HarnessPath = Join-Path $script:ScriptDir 'frontend-diff.ps1'
$script:GateVersion = '1.0.0'
$script:ReportSchema = 'b2-gate-report/1'
$script:GoldenSchema = 'b2-gate-golden/1'
$script:RunStartedUtc = [DateTime]::UtcNow
$script:RunWatch = [System.Diagnostics.Stopwatch]::StartNew()
$script:LogLines = New-Object System.Collections.Generic.List[string]
$script:Steps = New-Object System.Collections.Generic.List[object]
$script:Failures = New-Object System.Collections.Generic.List[object]
$script:UnexpectedError = $null
$script:OracleReport = $null
$script:OracleShaByKey = @{}
$script:ExpectedByStage = @{}
$script:GoldenManifest = $null
$script:GoldenMode = ''
$script:QlfInfo = $null
$script:QlInfo = $null
$script:MainLogPath = $null

# 任务书的步骤编号 a-e 与执行顺序不同（golden 依赖 A、确定性依赖 A，故执行 A->D->B->C）。
$script:GoldenStages = @('tokens', 'span', 'ast', 'hir')

# ---------------------------------------------------------------------------
# 基础工具
# ---------------------------------------------------------------------------
function Get-UtcStamp {
    return [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
}

function Write-GateLog {
    param(
        [string]$Message,
        [ValidateSet('info', 'warn', 'error', 'step', 'debug')]
        [string]$Kind = 'info'
    )
    $line = '[' + (Get-UtcStamp) + '] [' + $Kind.ToUpperInvariant() + '] ' + $Message
    $script:LogLines.Add($line)
    switch ($Kind) {
        'error' { Write-Host $line -ForegroundColor Red }
        'warn' { Write-Host $line -ForegroundColor Yellow }
        'step' { Write-Host ''; Write-Host $line -ForegroundColor Cyan }
        'debug' { Write-Host $line -ForegroundColor DarkGray }
        default { Write-Host $line }
    }
}

function Save-TextLf {
    param(
        [string]$Path,
        [string]$Text
    )
    $dir = Split-Path -Parent $Path
    if ($dir -and -not (Test-Path -LiteralPath $dir)) {
        $null = New-Item -ItemType Directory -Path $dir -Force
    }
    $normalized = $Text -replace "`r`n", "`n"
    $normalized = $normalized -replace "`r", "`n"
    if (-not $normalized.EndsWith("`n")) { $normalized += "`n" }
    $enc = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText($Path, $normalized, $enc)
}

function Save-LinesLf {
    param(
        [string]$Path,
        [string[]]$Lines
    )
    Save-TextLf -Path $Path -Text (($Lines -join "`n") + "`n")
}

function Read-JsonFile {
    param([string]$Path)
    $raw = Get-Content -LiteralPath $Path -Raw -Encoding utf8
    if ([string]::IsNullOrWhiteSpace($raw)) { throw "JSON 文件为空: $Path" }
    return ($raw | ConvertFrom-Json)
}

function Get-Sha256Hex {
    param([string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-FileByteLength {
    param([string]$Path)
    return [int64](Get-Item -LiteralPath $Path).Length
}

function Resolve-GatePath {
    param([string]$Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return $null }
    if ([System.IO.Path]::IsPathRooted($Path)) { return $Path }
    return (Join-Path $script:Root $Path)
}

function Quote-Token {
    param([string]$Value)
    if ($null -eq $Value) { return '""' }
    if ($Value -match '[\s"]') {
        return '"' + ($Value -replace '"', '\"') + '"'
    }
    return $Value
}

function Format-CommandLine {
    param(
        [string]$Exe,
        [string[]]$Arguments
    )
    $parts = New-Object System.Collections.Generic.List[string]
    $parts.Add((Quote-Token $Exe))
    if ($Arguments) {
        foreach ($a in $Arguments) { $parts.Add((Quote-Token ([string]$a))) }
    }
    return ($parts -join ' ')
}

function Get-RowField {
    param(
        $Row,
        [string]$Name
    )
    if ($null -eq $Row) { return $null }
    $prop = $Row.PSObject.Properties[$Name]
    if ($null -eq $prop) { return $null }
    return $prop.Value
}

function Get-TailLines {
    param(
        [string]$Text,
        [int]$Count = 20
    )
    if ([string]::IsNullOrWhiteSpace($Text)) { return '' }
    $lines = $Text -split "`r?`n"
    $start = [Math]::Max(0, $lines.Count - $Count)
    return (($lines[$start..($lines.Count - 1)]) -join "`n").Trim()
}

function Get-GoldenFlatName {
    param([string]$RelPath)
    return ((($RelPath -replace '\\', '/') -replace '/', '_') + '.qlfe')
}

function Get-MetricValue {
    param(
        $Metrics,
        [string]$Name
    )
    if ($null -eq $Metrics) { return $null }
    if ($Metrics -is [System.Collections.IDictionary]) {
        if ($Metrics.Contains($Name)) { return $Metrics[$Name] }
        return $null
    }
    return $null
}

function Csv-Field {
    param($Value)
    if ($null -eq $Value) { return '' }
    $s = [string]$Value
    if ($s -match '[",\r\n]') {
        return '"' + ($s -replace '"', '""') + '"'
    }
    return $s
}

# ---------------------------------------------------------------------------
# 子进程封装
# ---------------------------------------------------------------------------
function Invoke-Child {
    param(
        [string]$Exe,
        [string[]]$Arguments = @(),
        [string]$WorkingDir = $script:Root,
        [int]$TimeoutSec = 1800,
        [string]$LogPath = ''
    )
    $argumentsCopy = @($Arguments)
    $startedAt = Get-UtcStamp
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $stdout = ''
    $stderr = ''
    $code = 127
    $timedOut = $false
    $invocation = 'process'
    try {
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $Exe
        $psi.WorkingDirectory = $WorkingDir
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        foreach ($arg in $argumentsCopy) {
            [void]$psi.ArgumentList.Add([string]$arg)
        }
        $proc = [System.Diagnostics.Process]::new()
        $proc.StartInfo = $psi
        if (-not $proc.Start()) { throw '子进程 Start() 返回 false' }
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $limitMs = [int]([Math]::Min([int64]2147483647, ([int64]$TimeoutSec * 1000)))
        if (-not $proc.WaitForExit($limitMs)) {
            $timedOut = $true
            try { $proc.Kill($true) } catch { }
            try { $null = $proc.WaitForExit(5000) } catch { }
            $code = 124
        }
        else {
            $code = $proc.ExitCode
        }
        try { $stdout = $outTask.GetAwaiter().GetResult() } catch { $stdout = '' }
        try {
            $errText = $errTask.GetAwaiter().GetResult()
            if ($errText) { $stderr = $errText }
        }
        catch { }
        if ($timedOut) {
            $stderr = ("TIMEOUT: 超过 " + $TimeoutSec + " 秒") + "`n" + $stderr
        }
    }
    catch {
        # 受限语言模式等异常时回退到 PowerShell 直接调用；此时无法强制超时。
        $invocation = 'powershell-fallback'
        try {
            Push-Location -LiteralPath $WorkingDir
            try {
                $combined = & $Exe @argumentsCopy 2>&1 | Out-String
                if ($null -eq $LASTEXITCODE) { $code = 0 } else { $code = [int]$LASTEXITCODE }
                $stdout = $combined
            }
            finally {
                Pop-Location
            }
        }
        catch {
            $code = 127
            $stderr = $_.Exception.Message
        }
    }
    finally {
        $sw.Stop()
    }

    $result = [ordered]@{}
    $result['exe'] = $Exe
    $result['args'] = $argumentsCopy
    $result['command'] = (Format-CommandLine -Exe $Exe -Arguments $argumentsCopy)
    $result['workingDir'] = $WorkingDir
    $result['exitCode'] = [int]$code
    $result['timedOut'] = [bool]$timedOut
    $result['startedAtUtc'] = $startedAt
    $result['elapsedMs'] = [int]$sw.ElapsedMilliseconds
    $result['stdout'] = $stdout
    $result['stderr'] = $stderr
    $result['invocation'] = $invocation

    if ($LogPath) {
        $lines = New-Object System.Collections.Generic.List[string]
        $lines.Add('# ' + $result['command'])
        $lines.Add('# cwd: ' + $WorkingDir)
        $lines.Add('# exit: ' + $code + ' timedOut=' + $timedOut + ' elapsedMs=' + $result['elapsedMs'])
        $lines.Add('# --- stdout ---')
        $lines.Add(([string]$stdout).TrimEnd())
        $lines.Add('# --- stderr ---')
        $lines.Add(([string]$stderr).TrimEnd())
        Save-LinesLf -Path $LogPath -Lines $lines.ToArray()
    }

    return [pscustomobject]$result
}

# ---------------------------------------------------------------------------
# 工具解析
# ---------------------------------------------------------------------------
function Resolve-QlBinary {
    param([string]$Override)
    if ($Override) {
        $path = Resolve-GatePath -Path $Override
        return [pscustomobject]@{ path = $path; source = '-QlExe' }
    }
    foreach ($rel in @('target/debug/ql.exe', 'target/release/ql.exe')) {
        $path = Join-Path $script:Root $rel
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            return [pscustomobject]@{ path = $path; source = $rel }
        }
    }
    $cmd = Get-Command ql -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd) {
        return [pscustomobject]@{ path = [string]$cmd.Source; source = 'PATH' }
    }
    return $null
}

function Resolve-QlfBinary {
    param(
        [string]$Override,
        [string]$FromReport,
        [string]$FromManifest
    )
    if ($Override) {
        $path = Resolve-GatePath -Path $Override
        return [pscustomobject]@{ path = $path; source = '-QlfExe' }
    }
    if ($FromReport -and (Test-Path -LiteralPath $FromReport -PathType Leaf)) {
        return [pscustomobject]@{ path = $FromReport; source = 'step-a-report' }
    }
    if ($FromManifest -and (Test-Path -LiteralPath $FromManifest -PathType Leaf)) {
        return [pscustomobject]@{ path = $FromManifest; source = 'golden-manifest' }
    }
    # 与 tools/frontend-diff.ps1 的默认搜索顺序保持一致（README §6）。
    $direct = @(
        'selfhost/frontend/target/ql/debug/main.exe',
        'selfhost/frontend/target/ql/release/main.exe'
    )
    foreach ($rel in $direct) {
        $path = Join-Path $script:Root $rel
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            return [pscustomobject]@{ path = $path; source = $rel }
        }
    }
    foreach ($rel in @('selfhost/frontend/target/ql/debug', 'selfhost/frontend/target/ql/release')) {
        $dir = Join-Path $script:Root $rel
        if (Test-Path -LiteralPath $dir -PathType Container) {
            $exe = Get-ChildItem -LiteralPath $dir -Filter '*.exe' -File -ErrorAction SilentlyContinue |
                Sort-Object LastWriteTime -Descending | Select-Object -First 1
            if ($exe) {
                return [pscustomobject]@{ path = $exe.FullName; source = $rel + '/latest.exe' }
            }
        }
    }
    $fallback = @(
        'target/ql/release/selfhost/frontend/qlf.exe',
        'target/release/qlf.exe',
        'target/debug/qlf.exe',
        'target/ql/debug/selfhost/frontend/qlf.exe'
    )
    foreach ($rel in $fallback) {
        $path = Join-Path $script:Root $rel
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            return [pscustomobject]@{ path = $path; source = $rel }
        }
    }
    return $null
}

# ---------------------------------------------------------------------------
# harness 参数构造
# ---------------------------------------------------------------------------
function New-HarnessArgs {
    param(
        [string]$Mode,
        [string]$OutRoot,
        [string]$GoldenDir = '',
        [switch]$UpdateGolden,
        [string]$TierValue = 'all',
        [string]$StageValue = 'all',
        [int]$LimitValue = 0,
        [int]$JobsValue = 0,
        [int]$Timeout = 1800
    )
    $list = New-Object System.Collections.Generic.List[string]
    $list.Add('-Tier'); $list.Add($TierValue)
    $list.Add('-Stage'); $list.Add($StageValue)
    $list.Add('-OracleMode'); $list.Add($Mode)
    $list.Add('-OutRoot'); $list.Add($OutRoot)
    $list.Add('-TimeoutSec'); $list.Add([string]$Timeout)
    if ($GoldenDir) {
        $list.Add('-GoldenDir'); $list.Add($GoldenDir)
    }
    if ($UpdateGolden) {
        $list.Add('-UpdateGolden')
        $list.Add('-ConfirmUpdate')
    }
    if ($JobsValue -gt 0) {
        $list.Add('-Jobs'); $list.Add([string]$JobsValue)
    }
    if ($LimitValue -gt 0) {
        $list.Add('-Limit'); $list.Add([string]$LimitValue)
    }
    return , $list.ToArray()
}

# ---------------------------------------------------------------------------
# 字节级比较（首差偏移 / hex 窗口 / 文本行）
# ---------------------------------------------------------------------------
function Test-PrefixEqual {
    param(
        [byte[]]$Left,
        [byte[]]$Right,
        [int]$Length,
        $Sha
    )
    if ($Length -le 0) { return $true }
    $leftHash = $Sha.ComputeHash($Left, 0, $Length)
    $rightHash = $Sha.ComputeHash($Right, 0, $Length)
    for ($i = 0; $i -lt $leftHash.Length; $i++) {
        if ($leftHash[$i] -ne $rightHash[$i]) { return $false }
    }
    return $true
}

function Get-HexWindow {
    param(
        [byte[]]$Bytes,
        [int]$Offset,
        [int]$Before = 24,
        [int]$After = 40
    )
    if ($Bytes.Length -eq 0) { return '' }
    $start = [Math]::Max(0, $Offset - $Before)
    $end = [Math]::Min($Bytes.Length - 1, $Offset + $After - 1)
    $sb = New-Object System.Text.StringBuilder
    for ($i = $start; $i -le $end; $i++) {
        if ($i -eq $Offset) { [void]$sb.Append('|') }
        [void]$sb.Append($Bytes[$i].ToString('x2'))
        [void]$sb.Append(' ')
    }
    return $sb.ToString().TrimEnd()
}

function Get-TextContext {
    param(
        [byte[]]$Bytes,
        [int]$Offset,
        [int]$ContextLines = 3
    )
    $text = [System.Text.Encoding]::UTF8.GetString($Bytes)
    $lines = $text -split "`n"
    $cumulative = 0
    $target = -1
    for ($i = 0; $i -lt $lines.Length; $i++) {
        $lineBytes = [System.Text.Encoding]::UTF8.GetByteCount($lines[$i]) + 1
        if ($cumulative + $lineBytes -gt $Offset) { $target = $i; break }
        $cumulative += $lineBytes
    }
    if ($target -lt 0) { $target = [Math]::Max(0, $lines.Length - 1) }
    $from = [Math]::Max(0, $target - $ContextLines)
    $to = [Math]::Min($lines.Length - 1, $target + $ContextLines)
    $out = New-Object System.Collections.Generic.List[string]
    for ($i = $from; $i -le $to; $i++) {
        $mark = if ($i -eq $target) { '> ' } else { '  ' }
        $out.Add(('{0}L{1}: {2}' -f $mark, ($i + 1), $lines[$i]))
    }
    return ($out -join "`n")
}

function Compare-BinaryFiles {
    param(
        [string]$LeftPath,
        [string]$RightPath
    )
    $left = [System.IO.File]::ReadAllBytes($LeftPath)
    $right = [System.IO.File]::ReadAllBytes($RightPath)
    $result = [ordered]@{}
    $result['equal'] = $false
    $result['firstDiffOffset'] = -1
    $result['leftSize'] = $left.Length
    $result['rightSize'] = $right.Length
    $result['leftSha256'] = ''
    $result['rightSha256'] = ''
    $result['leftHex'] = ''
    $result['rightHex'] = ''
    $result['leftContext'] = ''
    $result['rightContext'] = ''
    $result['note'] = ''

    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $result['leftSha256'] = (Get-Sha256Hex -Path $LeftPath)
        $result['rightSha256'] = (Get-Sha256Hex -Path $RightPath)
        if ($left.Length -eq $right.Length -and $left.Length -eq 0) {
            $result['equal'] = $true
            $result['note'] = '两侧均为空文件'
            return [pscustomobject]$result
        }
        $min = [Math]::Min($left.Length, $right.Length)
        $lo = 0
        $hi = $min
        while ($lo -lt $hi) {
            $mid = [int](($lo + $hi + 1) / 2)
            if (Test-PrefixEqual -Left $left -Right $right -Length $mid -Sha $sha) {
                $lo = $mid
            }
            else {
                $hi = $mid - 1
            }
        }
        $offset = $lo
        $sizesDiffer = ($left.Length -ne $right.Length)
        if ($offset -ge $min -and -not $sizesDiffer) {
            $result['equal'] = $true
            $result['leftSha256'] = $result['rightSha256']
            $result['note'] = '长度与内容完全一致'
            return [pscustomobject]$result
        }
        $result['firstDiffOffset'] = [int]$offset
        if ($offset -ge $min -and $sizesDiffer) {
            $result['note'] = '短文件是长文件的前缀（长度不同）'
        }
        else {
            $result['leftHex'] = Get-HexWindow -Bytes $left -Offset $offset
            $result['rightHex'] = Get-HexWindow -Bytes $right -Offset $offset
            $result['leftContext'] = Get-TextContext -Bytes $left -Offset $offset
            $result['rightContext'] = Get-TextContext -Bytes $right -Offset $offset
        }
    }
    finally {
        $sha.Dispose()
    }
    return [pscustomobject]$result
}

# ---------------------------------------------------------------------------
# 步骤记录
# ---------------------------------------------------------------------------
function Add-Step {
    param(
        [string]$Id,
        [string]$Title,
        [string]$Status,
        [string]$Detail = '',
        $Metrics = $null,
        [string]$StartedAtUtc = '',
        [int]$ElapsedMs = 0
    )
    $row = [ordered]@{}
    $row['id'] = $Id
    $row['title'] = $Title
    $row['status'] = $Status
    $row['startedAtUtc'] = $StartedAtUtc
    $row['elapsedMs'] = $ElapsedMs
    $row['detail'] = $Detail
    $row['metrics'] = $Metrics
    $script:Steps.Add([pscustomobject]$row)
    $kind = switch ($Status) {
        'fail' { 'error' }
        'error' { 'error' }
        'skipped' { 'warn' }
        default { 'info' }
    }
    Write-GateLog ('步骤 ' + $Id + ' [' + $Status + '] ' + $Detail) $kind
    if ($Status -eq 'fail' -or $Status -eq 'error') {
        $failureRow = [ordered]@{}
        $failureRow['step'] = $Id
        $failureRow['title'] = $Title
        $failureRow['detail'] = $Detail
        $script:Failures.Add([pscustomobject]$failureRow)
    }
}

# ---------------------------------------------------------------------------
# 参数校验与 dry-run
# ---------------------------------------------------------------------------
$effectiveDryRun = [bool]($DryRun -or $WhatIf)
$fullScale = ($Tier -eq 'all' -and $Stage -eq 'all' -and $Limit -eq 0)
$stagesToRun = if ($Stage -eq 'all') { $script:GoldenStages } else { @($Stage) }

$outRoot = Resolve-GatePath -Path $OutDir
$logsDir = Join-Path $outRoot 'logs'
$goldenRoot = Join-Path $outRoot 'golden'
$harnessOutRoot = Join-Path $outRoot 'harness'
$irRoot = Join-Path $outRoot 'ir'

$harnessArgsForDryRun = New-HarnessArgs -Mode $HarnessOracleMode -OutRoot (Join-Path $harnessOutRoot 'oracle') `
    -TierValue $Tier -StageValue $Stage -LimitValue $Limit -JobsValue $Jobs -Timeout $TimeoutSec
$goldenStageArgDry = New-HarnessArgs -Mode 'golden' -OutRoot (Join-Path $harnessOutRoot 'golden-update') `
    -GoldenDir (Join-Path $goldenRoot 'tokens') -UpdateGolden -TierValue $Tier -StageValue 'tokens' `
    -JobsValue $Jobs -Timeout $TimeoutSec

if (-not [System.IO.Path]::IsPathRooted($OutDir) -and [string]::IsNullOrWhiteSpace($OutDir)) {
    Write-Host 'ERROR: -OutDir 不能为空' -ForegroundColor Red
    exit 2
}

if ($effectiveDryRun) {
    $dryLines = New-Object System.Collections.Generic.List[string]
    $dryLines.Add('== B2 gate dry-run（只打印解析结果与将执行命令，不写报告、不启动子进程） ==')
    $dryLines.Add('repoRoot     = ' + $script:Root)
    $dryLines.Add('harness      = ' + $script:HarnessPath + '  (存在=' + (Test-Path -LiteralPath $script:HarnessPath -PathType Leaf) + ')')
    $dryLines.Add('outDir       = ' + $outRoot)
    $dryLines.Add('goldenRoot   = ' + $goldenRoot + '   (每 stage 独立子目录: ' + ($script:GoldenStages -join ',') + ')')
    $dryLines.Add('irRoot       = ' + $irRoot)
    $dryLines.Add('scale        = tier=' + $Tier + ' stage=' + $Stage + ' limit=' + $Limit + ' repeat=' + $Repeat + ' fullScale=' + $fullScale)
    $dryLines.Add('expected     = items=' + $ExpectedItems + ' modules>=' + $ExpectModules + ' (当前 src 模块数=' + (@(Get-ChildItem -LiteralPath (Join-Path $script:Root 'selfhost/frontend/src') -Filter '*.ql' -File -ErrorAction SilentlyContinue).Count) + ')')
    $dryLines.Add('oracleMode   = ' + $OracleMode + '  refreshGolden=' + [bool]$RefreshGolden + ' harnessOracle=' + $HarnessOracleMode)
    $qlDry = Resolve-QlBinary -Override $QlExe
    if ($null -eq $qlDry) {
        $dryLines.Add('ql           = MISSING（搜索 target/debug/ql.exe、target/release/ql.exe、PATH；运行时步骤 C 会失败）')
    }
    else {
        $dryLines.Add('ql           = ' + $qlDry.path + '  (来源 ' + $qlDry.source + ', 存在=' + (Test-Path -LiteralPath $qlDry.path -PathType Leaf) + ')')
    }
    $qlfDry = Resolve-QlfBinary -Override $QlfExe
    if ($null -eq $qlfDry) {
        $dryLines.Add('qlf          = MISSING（运行时先复用步骤 A 报告里的 qlang.exe；再回退 golden manifest；最后默认搜索）')
    }
    else {
        $dryLines.Add('qlf          = ' + $qlfDry.path + '  (来源 ' + $qlfDry.source + ', 存在=' + (Test-Path -LiteralPath $qlfDry.path -PathType Leaf) + ')')
    }
    $dryLines.Add('')
    $dryLines.Add('[A] ' + (Format-CommandLine -Exe 'pwsh' -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $harnessArgsForDryRun)))
    $dryLines.Add('[D] golden 生成（仅当 fullScale 且步骤 A 通过）:')
    foreach ($stageName in $script:GoldenStages) {
        $stageArgs = New-HarnessArgs -Mode 'golden' -OutRoot (Join-Path $harnessOutRoot ('golden-' + $stageName)) `
            -GoldenDir (Join-Path $goldenRoot $stageName) -UpdateGolden -TierValue 'all' -StageValue $stageName `
            -JobsValue $Jobs -Timeout $TimeoutSec
        $dryLines.Add('    ' + (Format-CommandLine -Exe 'pwsh' -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $stageArgs)))
    }
    $dryLines.Add('[D] golden 复跑比对（每 stage）: 同上但去掉 -UpdateGolden/-ConfirmUpdate')
    if ($Repeat -ge 2) {
        for ($i = 1; $i -le $Repeat; $i++) {
            $detArgs = New-HarnessArgs -Mode $HarnessOracleMode -OutRoot (Join-Path $harnessOutRoot ('determinism/run' + $i)) `
                -TierValue $DetTier -StageValue $Stage -LimitValue $Limit -JobsValue $Jobs -Timeout $TimeoutSec
            $dryLines.Add('[B] ' + (Format-CommandLine -Exe 'pwsh' -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $detArgs)))
        }
    }
    else {
        $dryLines.Add('[B] skipped（-Repeat 1）')
    }
    if ($Frontend -eq 'rust') {
        $dryLines.Add('[C] 仅构建 rust 侧 .ll，跳过比较')
    }
    else {
        $pkgArg = 'selfhost/frontend'
        $rustLlDry = Join-Path $irRoot 'rust/selfhost-frontend.ll'
        $selfLlDry = Join-Path $irRoot 'selfhost/selfhost-frontend.ll'
        $pkgIrDry = 'selfhost/frontend/target/ql/debug/main.ll'
        $rustArgs = @('build', $pkgArg, '--frontend=rust')
        $qlfExeDry = if ($null -ne $qlfDry) { $qlfDry.path } else { '<qlf.exe MISSING>' }
        $selfArgs = @('build', $pkgArg, '--frontend=selfhost', '--qlf', $qlfExeDry)
        $qlExeDry = if ($null -ne $qlDry) { $qlDry.path } else { '<ql.exe MISSING>' }
        $dryLines.Add('[C] ' + (Format-CommandLine -Exe $qlExeDry -Arguments $rustArgs))
        $dryLines.Add('    复制 ' + $pkgIrDry + ' -> ' + $rustLlDry)
        $dryLines.Add('[C] ' + (Format-CommandLine -Exe $qlExeDry -Arguments $selfArgs))
        $dryLines.Add('    复制 ' + $pkgIrDry + ' -> ' + $selfLlDry)
        $dryLines.Add('    逐字节比较 ' + $rustLlDry + ' vs ' + $selfLlDry)
    }
    $dryLines.Add('')
    $dryLines.Add('退出码：0（dry-run 不做实际判定）')
    foreach ($line in $dryLines) { Write-Host $line }
    exit 0
}

if (-not (Test-Path -LiteralPath $script:HarnessPath -PathType Leaf)) {
    Write-Host ('ERROR: 找不到 frontend-diff harness: ' + $script:HarnessPath) -ForegroundColor Red
    exit 2
}

# 内建自测（不触碰仓库、不编译、不运行 harness）
if ($SelfTest) {
    $selfTestDir = Join-Path ([System.IO.Path]::GetTempPath()) ('b2-gate-selftest-' + [guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $selfTestDir -Force
    $selfTestFailures = New-Object System.Collections.Generic.List[string]
    try {
        $okExit = Invoke-Child -Exe 'pwsh' -Arguments @('-NoProfile', '-Command', 'exit 0') -WorkingDir $selfTestDir -TimeoutSec 120
        if ($okExit.exitCode -ne 0) { $selfTestFailures.Add('Invoke-Child 退出码应为 0，实际 ' + $okExit.exitCode) }
        $badExit = Invoke-Child -Exe 'pwsh' -Arguments @('-NoProfile', '-Command', 'exit 3') -WorkingDir $selfTestDir -TimeoutSec 120
        if ($badExit.exitCode -ne 3) { $selfTestFailures.Add('Invoke-Child 退出码应为 3，实际 ' + $badExit.exitCode) }
        $missingExit = Invoke-Child -Exe (Join-Path $selfTestDir 'no-such-binary-xyz.exe') -Arguments @() -WorkingDir $selfTestDir -TimeoutSec 60
        if ($missingExit.exitCode -eq 0) { $selfTestFailures.Add('不存在的可执行文件应返回非 0（实际 0）') }

        $leftPath = Join-Path $selfTestDir 'left.ll'
        $rightPath = Join-Path $selfTestDir 'right.ll'
        $prefix = "define i32 @main() {`n  ret i32 0`n}`n"
        $suffixA = "!source = !{`"a.ql`"}`n"
        $suffixB = "!source = !{`"b.ql`"}`n"
        Save-TextLf -Path $leftPath -Text ($prefix + $suffixA)
        Save-TextLf -Path $rightPath -Text ($prefix + $suffixB)
        $cmp = Compare-BinaryFiles -LeftPath $leftPath -RightPath $rightPath
        if ($cmp.equal) { $selfTestFailures.Add('Compare-BinaryFiles 应判定不同，实际 equal') }
        $expectedOffset = [System.Text.Encoding]::UTF8.GetByteCount($prefix) + [System.Text.Encoding]::UTF8.GetByteCount('!source = !{"')
        if ($cmp.firstDiffOffset -ne $expectedOffset) {
            $selfTestFailures.Add('首差偏移应为 ' + $expectedOffset + '，实际 ' + $cmp.firstDiffOffset)
        }
        if ($cmp.leftContext -notmatch 'L4' -and $cmp.leftContext -notmatch 'L3') {
            $selfTestFailures.Add('文本上下文未定位到 diff 所在行')
        }
        if ($cmp.leftHex -notmatch '\|') { $selfTestFailures.Add('hex 窗口缺少首差标记 |') }

        $samePath = Join-Path $selfTestDir 'same.ll'
        Save-TextLf -Path $samePath -Text ($prefix + $suffixA)
        $cmpSame = Compare-BinaryFiles -LeftPath $leftPath -RightPath $samePath
        if (-not $cmpSame.equal) { $selfTestFailures.Add('相同内容应判为一致') }
        $shortPath = Join-Path $selfTestDir 'short.ll'
        Save-TextLf -Path $shortPath -Text $prefix
        $cmpPrefix = Compare-BinaryFiles -LeftPath $leftPath -RightPath $shortPath
        if ($cmpPrefix.equal) { $selfTestFailures.Add('短文件为前缀（长度不同）应判为不一致') }
        if ($cmpPrefix.note -notmatch '前缀') { $selfTestFailures.Add('前缀差异应给出说明，实际: ' + $cmpPrefix.note) }

        $flat = Get-GoldenFlatName -RelPath 'selfhost/frontend/src/ast.ql'
        if ($flat -ne 'selfhost_frontend_src_ast.ql.qlfe') {
            $selfTestFailures.Add('golden flat 名不符: ' + $flat)
        }
        $csv = Csv-Field -Value 'a,b"c'
        if ($csv -ne '"a,b""c"') { $selfTestFailures.Add('CSV 转义不符: ' + $csv) }

        if ($selfTestFailures.Count -eq 0) {
            Write-Host 'SELFTEST PASS: 子进程封装/退出码、首差偏移、hex+文本定位、flat 名、CSV 转义'
        }
        else {
            Write-Host 'SELFTEST FAIL:' -ForegroundColor Red
            foreach ($f in $selfTestFailures) { Write-Host ('  - ' + $f) -ForegroundColor Red }
        }
    }
    finally {
        if (-not $KeepWork -and (Test-Path -LiteralPath $selfTestDir)) {
            Remove-Item -LiteralPath $selfTestDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    if ($selfTestFailures.Count -eq 0) { exit 0 }
    exit 1
}

# ---------------------------------------------------------------------------
# 主流程
# ---------------------------------------------------------------------------
try {
    Write-GateLog '=== B2 双跑门禁开始 ===' 'step'
    Write-GateLog ('repo=' + $script:Root + ' outDir=' + $outRoot + ' version=' + $script:GateVersion)
    $null = New-Item -ItemType Directory -Path $outRoot -Force
    $null = New-Item -ItemType Directory -Path $logsDir -Force
    $script:MainLogPath = Join-Path $logsDir 'b2-gate.log'

    $repoHead = ''
    $repoBranch = ''
    $repoDirty = $false
    try {
        $repoHead = ((& git -C $script:Root rev-parse HEAD 2>$null) | Out-String).Trim()
        $repoBranch = ((& git -C $script:Root rev-parse --abbrev-ref HEAD 2>$null) | Out-String).Trim()
        $porcelain = ((& git -C $script:Root status --porcelain 2>$null) | Out-String).Trim()
        $repoDirty = -not [string]::IsNullOrWhiteSpace($porcelain)
    }
    catch { }
    $corpusPath = Join-Path $script:ScriptDir 'frontend-corpus.txt'
    $corpusSha = ''
    $corpusLines = 0
    if (Test-Path -LiteralPath $corpusPath -PathType Leaf) {
        $corpusSha = Get-Sha256Hex -Path $corpusPath
        $corpusLines = @(Get-Content -LiteralPath $corpusPath).Count
    }

    $script:QlInfo = Resolve-QlBinary -Override $QlExe
    $oracleExe = ''
    $oracleSha = ''
    $stepAOk = $false

    # =====================================================================
    # 步骤 A：oracle 等值
    # =====================================================================
    Write-GateLog '--- 步骤 A：oracle 等值（frontend-diff -Tier all -Stage all） ---' 'step'
    $startedA = Get-UtcStamp
    $swA = [System.Diagnostics.Stopwatch]::StartNew()
    $oracleOutRoot = Join-Path $harnessOutRoot 'oracle'
    if (Test-Path -LiteralPath $oracleOutRoot) {
        Remove-Item -LiteralPath $oracleOutRoot -Recurse -Force
    }
    $runA = Invoke-Child -Exe 'pwsh' -TimeoutSec ($TimeoutSec + 120) `
        -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $harnessArgsForDryRun) `
        -LogPath (Join-Path $logsDir 'step-a-oracle.log')
    $swA.Stop()
    $metricsA = [ordered]@{}
    $metricsA['command'] = $runA.command
    $metricsA['harnessExit'] = $runA.exitCode
    $metricsA['harnessElapsedMs'] = $runA.elapsedMs
    $reportAPath = Join-Path $oracleOutRoot 'report.json'
    $reportBPresent = Test-Path -LiteralPath $reportAPath -PathType Leaf
    if ($runA.exitCode -ne 0) {
        $detail = 'frontend-diff 退出码 ' + $runA.exitCode
        if ($runA.exitCode -eq 1) { $detail += '（存在字节差异，见 oracle-report.json failures）' }
        elseif ($runA.exitCode -eq 2) { $detail += '（用法/基础设施/完整性错误，常见原因：oracle 未构建、语料锁漂移）' }
        Add-Step -Id 'a' -Title 'oracle 等值' -Status 'fail' -Detail $detail -Metrics $metricsA `
            -StartedAtUtc $startedA -ElapsedMs ([int]$swA.ElapsedMilliseconds)
        Write-GateLog ('harness stderr: ' + (Get-TailLines -Text $runA.stderr -Count 15)) 'error'
    }
    elseif (-not $reportBPresent) {
        Add-Step -Id 'a' -Title 'oracle 等值' -Status 'error' -Detail 'harness 退出 0 但未生成 report.json' `
            -Metrics $metricsA -StartedAtUtc $startedA -ElapsedMs ([int]$swA.ElapsedMilliseconds)
    }
    else {
        $repA = Read-JsonFile -Path $reportAPath
        if ((Get-RowField $repA 'schema') -ne 'qlfe-diff-report/2') {
            Add-Step -Id 'a' -Title 'oracle 等值' -Status 'error' `
                -Detail ('report schema 非预期: ' + (Get-RowField $repA 'schema')) -Metrics $metricsA `
                -StartedAtUtc $startedA -ElapsedMs ([int]$swA.ElapsedMilliseconds)
        }
        else {
            $summaryA = $repA.summary
            $itemsA = [int](Get-RowField $summaryA 'items')
            $passA = [int](Get-RowField $summaryA 'pass')
            $diffA = [int](Get-RowField $summaryA 'diff')
            $knownA = [int](Get-RowField $summaryA 'known')
            $updatedA = [int](Get-RowField $summaryA 'updated')
            $errorA = [int](Get-RowField $summaryA 'error')
            $abortedA = [bool](Get-RowField $summaryA 'aborted')
            $oracleExe = [string](Get-RowField $repA.oracle 'exe')
            $oracleSha = [string](Get-RowField $repA.oracle 'sha256')
            $metricsA['oracleMode'] = [string](Get-RowField $repA.oracle 'mode')
            $metricsA['oracleExe'] = $oracleExe
            $metricsA['oracleSha256'] = $oracleSha
            $metricsA['items'] = $itemsA
            $metricsA['pass'] = $passA
            $metricsA['diff'] = $diffA
            $metricsA['known'] = $knownA
            $metricsA['updated'] = $updatedA
            $metricsA['error'] = $errorA
            $metricsA['qlfExe'] = [string](Get-RowField $repA.qlang 'exe')
            $metricsA['qlfSha256'] = [string](Get-RowField $repA.qlang 'sha256')
            $metricsA['corpusSha256'] = [string](Get-RowField $repA.corpus 'sha256')
            $metricsA['corpusLines'] = [int](Get-RowField $repA.corpus 'lines')
            $metricsA['fullScale'] = $fullScale

            $problemsA = New-Object System.Collections.Generic.List[string]
            if ($abortedA) { $problemsA.Add('harness 标记 aborted') }
            if ($diffA -ne 0) { $problemsA.Add('diff=' + $diffA) }
            if ($errorA -ne 0) { $problemsA.Add('error=' + $errorA) }
            if ($knownA -ne 0) { $problemsA.Add('known=' + $knownA + '（B2 要求 known-diff 为空）') }
            if ($updatedA -ne 0) { $problemsA.Add('updated=' + $updatedA) }
            if ($fullScale) {
                if ($itemsA -ne $ExpectedItems) {
                    $problemsA.Add('items=' + $itemsA + ' != ExpectedItems=' + $ExpectedItems + '（语料变化需同步 -ExpectedItems）')
                }
                if ($passA -ne $itemsA) { $problemsA.Add('pass=' + $passA + ' != items=' + $itemsA) }
            }
            elseif ($itemsA -le 0) {
                $problemsA.Add('选择为空（items=0）')
            }
            $integrityOk = [bool](Get-RowField $repA.integrity 'ok')
            if (-not $integrityOk) {
                $problemsA.Add('integrity.ok=false（语料/锁漂移，drift=' + [int](Get-RowField $repA.integrity 'drift') + '）')
            }

            # 复制权威证据 + 建 (file|stage) -> oracleSha 映射，供 golden 交叉核对。
            $oracleReportCopy = Join-Path $outRoot 'oracle-report.json'
            Copy-Item -LiteralPath $reportAPath -Destination $oracleReportCopy -Force
            $oracleReportMdCopy = Join-Path $outRoot 'oracle-report.md'
            $reportMdPath = Join-Path $oracleOutRoot 'report.md'
            if (Test-Path -LiteralPath $reportMdPath -PathType Leaf) {
                Copy-Item -LiteralPath $reportMdPath -Destination $oracleReportMdCopy -Force
            }
            $metricsA['oracleReportJson'] = $oracleReportCopy
            $metricsA['oracleReportSha256'] = Get-Sha256Hex -Path $oracleReportCopy

            foreach ($row in @($repA.results)) {
                $rel = [string](Get-RowField $row 'file')
                $st = [string](Get-RowField $row 'stage')
                if (-not $rel -or -not $st) { continue }
                $key = $rel + '|' + $st
                if ([string](Get-RowField $row 'status') -eq 'pass') {
                    $script:OracleShaByKey[$key] = [string](Get-RowField $row 'oracleSha')
                }
                if (-not $script:ExpectedByStage.ContainsKey($st)) { $script:ExpectedByStage[$st] = 0 }
                $script:ExpectedByStage[$st] = [int]$script:ExpectedByStage[$st] + 1
            }

            if ($problemsA.Count -gt 0) {
                $failDetail = 'oracle 等值不成立: ' + (($problemsA.ToArray()) -join '; ')
                if ($diffA -gt 0) {
                    $failureRows = @($repA.failures)
                    if ($failureRows.Count -gt 0) {
                        $sample = New-Object System.Collections.Generic.List[string]
                        $take = [Math]::Min(5, $failureRows.Count)
                        for ($i = 0; $i -lt $take; $i++) {
                            $f = $failureRows[$i]
                            $sample.Add(('{0} {1} firstDiffOffset={2}' -f (Get-RowField $f 'stage'), (Get-RowField $f 'file'), (Get-RowField $f 'firstDiffOffset')))
                        }
                        $failDetail += '；样例: ' + ($sample -join ' | ')
                    }
                }
                Add-Step -Id 'a' -Title 'oracle 等值' -Status 'fail' -Detail $failDetail -Metrics $metricsA `
                    -StartedAtUtc $startedA -ElapsedMs ([int]$swA.ElapsedMilliseconds)
            }
            else {
                $stepAOk = $true
                $script:OracleReport = $repA
                $detailA = 'oracle 等值通过: ' + $passA + '/' + $itemsA + ' 项 diff=0'
                if ($fullScale) { $detailA += '（全量判据 ' + $ExpectedItems + '）' }
                else { $detailA += '（部分选择，fullScale=false）' }
                Add-Step -Id 'a' -Title 'oracle 等值' -Status 'pass' -Detail $detailA -Metrics $metricsA `
                    -StartedAtUtc $startedA -ElapsedMs ([int]$swA.ElapsedMilliseconds)
            }
        }
    }

    # 步骤 A 之后解析 qlf：优先 -QlfExe，其次 A 报告，其次 golden manifest，最后默认搜索。
    $manifestPathForQlf = Join-Path $goldenRoot 'manifest.json'
    $fromManifestQlf = ''
    if (Test-Path -LiteralPath $manifestPathForQlf -PathType Leaf) {
        try {
            $manifestProbe = Read-JsonFile -Path $manifestPathForQlf
            $fromManifestQlf = [string](Get-RowField (Get-RowField $manifestProbe 'qlf') 'exe')
        }
        catch { }
    }
    $fromReportQlf = [string](Get-MetricValue $metricsA 'qlfExe')
    $script:QlfInfo = Resolve-QlfBinary -Override $QlfExe -FromReport $fromReportQlf -FromManifest $fromManifestQlf
    if ($null -eq $script:QlfInfo) {
        Write-GateLog '未能解析 qlf（stage2 自举前端），步骤 D/B/C 将失败；请传 -QlfExe' 'warn'
    }
    else {
        Write-GateLog ('qlf = ' + $script:QlfInfo.path + '（来源 ' + $script:QlfInfo.source + '）')
    }
    $qlfExists = ($null -ne $script:QlfInfo) -and (Test-Path -LiteralPath $script:QlfInfo.path -PathType Leaf)
    $qlfSha = if ($qlfExists) { Get-Sha256Hex -Path $script:QlfInfo.path } else { '' }

    # =====================================================================
    # 步骤 D：golden 基线（逐 stage；flat 名不含 stage，故每 stage 独立目录）
    # =====================================================================
    Write-GateLog '--- 步骤 D：golden 基线 ---' 'step'
    $startedD = Get-UtcStamp
    $swD = [System.Diagnostics.Stopwatch]::StartNew()
    $metricsD = [ordered]@{}
    $metricsD['mode'] = $OracleMode
    $metricsD['stages'] = $script:GoldenStages
    $metricsD['baselineDir'] = $goldenRoot
    $metricsD['refreshGolden'] = [bool]$RefreshGolden
    $goldenManifestPath = Join-Path $goldenRoot 'manifest.json'
    $manifestExists = Test-Path -LiteralPath $goldenManifestPath -PathType Leaf
    $needGenerate = $false
    $skipDReason = ''

    if (-not $qlfExists) {
        $skipDReason = 'qlf 未解析/不存在，无法建立或比对 golden 基线（传 -QlfExe 或先完成 S1/S2 产物构建）'
    }
    elseif ($OracleMode -eq 'compare' -and -not $manifestExists) {
        Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
            -Detail ('compare 模式缺少基线 manifest: ' + $goldenManifestPath + '；先跑 -OracleMode golden 全量生成') `
            -Metrics $metricsD -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
        $skipDReason = ''
    }
    elseif ($RefreshGolden -or -not $manifestExists) {
        if (-not $fullScale) {
            $skipDReason = 'golden 生成需要全量选择（-Tier all -Stage all -Limit 0）；当前为部分选择'
        }
        elseif (-not $stepAOk) {
            $skipDReason = '步骤 A 未通过，拒绝把非 oracle 等值的输出冻结为 golden 基线'
        }
        else {
            $needGenerate = $true
        }
    }

    if ($skipDReason) {
        Add-Step -Id 'd' -Title 'golden 基线' -Status 'skipped' -Detail $skipDReason -Metrics $metricsD `
            -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
    }
    elseif ($needGenerate) {
        Write-GateLog '生成 golden 基线（逐 stage，先用步骤 A 的 oracle sha 交叉核对）' 'info'
        if (Test-Path -LiteralPath $goldenRoot) {
            Remove-Item -LiteralPath $goldenRoot -Recurse -Force
        }
        $null = New-Item -ItemType Directory -Path $goldenRoot -Force
        $filesList = New-Object System.Collections.Generic.List[object]
        $problemsD = New-Object System.Collections.Generic.List[string]
        $perStage = [ordered]@{}
        $totalWritten = 0
        foreach ($stageName in $script:GoldenStages) {
            $stageGoldenDir = Join-Path $goldenRoot $stageName
            $stageOutRoot = Join-Path $harnessOutRoot ('golden-' + $stageName)
            if (Test-Path -LiteralPath $stageOutRoot) { Remove-Item -LiteralPath $stageOutRoot -Recurse -Force }
            $stageArgs = New-HarnessArgs -Mode 'golden' -OutRoot $stageOutRoot -GoldenDir $stageGoldenDir `
                -UpdateGolden -TierValue 'all' -StageValue $stageName -JobsValue $Jobs -Timeout $TimeoutSec
            $runD = Invoke-Child -Exe 'pwsh' -TimeoutSec ($TimeoutSec + 120) `
                -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $stageArgs) `
                -LogPath (Join-Path $logsDir ('step-d-golden-' + $stageName + '.log'))
            $stageReportPath = Join-Path $stageOutRoot 'report.json'
            $expectedStageItems = [int](Get-MetricValue $script:ExpectedByStage $stageName)
            if ($runD.exitCode -ne 0) {
                $problemsD.Add(($stageName + ': harness 退出码 ' + $runD.exitCode + '：' + (Get-TailLines -Text $runD.stderr -Count 6)))
                $perStage[$stageName] = [ordered]@{ items = 0; expected = $expectedStageItems; status = 'fail' }
                continue
            }
            if (-not (Test-Path -LiteralPath $stageReportPath -PathType Leaf)) {
                $problemsD.Add($stageName + ': 未生成 report.json')
                $perStage[$stageName] = [ordered]@{ items = 0; expected = $expectedStageItems; status = 'fail' }
                continue
            }
            $repD = Read-JsonFile -Path $stageReportPath
            $stageItems = [int](Get-RowField $repD.summary 'items')
            $stageUpdated = [int](Get-RowField $repD.summary 'updated')
            $stageError = [int](Get-RowField $repD.summary 'error')
            if ($stageItems -ne $expectedStageItems) {
                $problemsD.Add(($stageName + ': items=' + $stageItems + ' != 步骤 A 同 stage 的 ' + $expectedStageItems))
            }
            if ($stageUpdated -ne $stageItems) {
                $problemsD.Add(($stageName + ': updated=' + $stageUpdated + ' != items=' + $stageItems))
            }
            if ($stageError -ne 0) {
                $problemsD.Add(($stageName + ': error=' + $stageError))
            }
            foreach ($row in @($repD.results)) {
                $rel = [string](Get-RowField $row 'file')
                # report.json 的 rows 不包含 goldenWritten 字段（report schema 只暴露
                # status 等字段）；-UpdateGolden 模式下成功写盘的等价判据是 status=updated，
                # 缺失文件由下面的 Test-Path 检查兜底。
                if ([string](Get-RowField $row 'status') -ne 'updated') { continue }
                $flat = Get-GoldenFlatName -RelPath $rel
                $goldenFile = Join-Path $stageGoldenDir $flat
                if (-not (Test-Path -LiteralPath $goldenFile -PathType Leaf)) {
                    $problemsD.Add($stageName + ': golden 文件缺失 ' + $flat)
                    continue
                }
                $goldenSha = Get-Sha256Hex -Path $goldenFile
                $goldenBytes = Get-FileByteLength -Path $goldenFile
                $key = $rel + '|' + $stageName
                $oracleKeySha = ''
                if ($script:OracleShaByKey.ContainsKey($key)) { $oracleKeySha = [string]$script:OracleShaByKey[$key] }
                $qlangSha = [string](Get-RowField $row 'qlangSha')
                if ($qlangSha -and $goldenSha -ne $qlangSha) {
                    $problemsD.Add($stageName + ': ' + $rel + ' golden sha != 本次 qlf sha')
                }
                if (-not $oracleKeySha) {
                    $problemsD.Add($stageName + ': ' + $rel + ' 在步骤 A 中没有 oracle 记录（无法交叉核对）')
                }
                elseif ($goldenSha -ne $oracleKeySha) {
                    $problemsD.Add($stageName + ': ' + $rel + ' golden sha != oracle sha（基线不是 oracle 等值输出）')
                }
                $entry = [ordered]@{}
                $entry['stage'] = $stageName
                $entry['file'] = $rel
                $entry['goldenName'] = $flat
                $entry['sha256'] = $goldenSha
                $entry['bytes'] = $goldenBytes
                $entry['oracleSha256'] = $oracleKeySha
                $filesList.Add([pscustomobject]$entry)
                $totalWritten++
            }
            $perStage[$stageName] = [ordered]@{
                items = $stageItems
                expected = $expectedStageItems
                updated = $stageUpdated
                dir = ('golden/' + $stageName)
                status = 'written'
            }
            Write-GateLog ('  ' + $stageName + ': 写入 ' + $stageItems + ' 个 golden')
        }

        $manifest = [ordered]@{}
        $manifest['schema'] = $script:GoldenSchema
        $manifest['gateVersion'] = $script:GateVersion
        $manifest['generatedAtUtc'] = Get-UtcStamp
        $manifest['source'] = 'qlf 输出，且逐项经步骤 A oracle sha 交叉核对（golden 模式下 harness 不跑 oracle）'
        $manifest['selection'] = [ordered]@{ tier = 'all'; stage = 'all'; limit = 0 }
        $manifest['complete'] = $true
        $manifest['baselineItems'] = $totalWritten
        $manifest['stages'] = $script:GoldenStages
        $manifest['perStage'] = $perStage
        $manifest['corpus'] = [ordered]@{
            path = 'tools/frontend-corpus.txt'
            sha256 = [string](Get-MetricValue $metricsA 'corpusSha256')
            lines = [int](Get-MetricValue $metricsA 'corpusLines')
        }
        $manifest['oracle'] = [ordered]@{
            mode = [string](Get-MetricValue $metricsA 'oracleMode')
            exe = $oracleExe
            sha256 = $oracleSha
        }
        $manifest['qlf'] = [ordered]@{
            exe = $(if ($qlfExists) { $script:QlfInfo.path } else { '' })
            sha256 = $qlfSha
        }
        $manifest['harness'] = [ordered]@{
            path = 'tools/frontend-diff.ps1'
            sha256 = Get-Sha256Hex -Path $script:HarnessPath
        }
        $manifest['repo'] = [ordered]@{
            head = $repoHead
            branch = $repoBranch
            dirty = $repoDirty
        }
        $manifest['oracleReportSha256'] = [string](Get-MetricValue $metricsA 'oracleReportSha256')
        $manifest['files'] = $filesList.ToArray()
        $manifestJson = ($manifest | ConvertTo-Json -Depth 12) + "`n"
        Save-TextLf -Path $goldenManifestPath -Text $manifestJson
        $script:GoldenManifest = $manifest
        $script:GoldenMode = 'generated'
        $metricsD['generated'] = $true
        $metricsD['baselineItems'] = $totalWritten
        $metricsD['perStage'] = $perStage
        $metricsD['manifest'] = $goldenManifestPath
        $metricsD['manifestSha256'] = Get-Sha256Hex -Path $goldenManifestPath
        $swD.Stop()
        if ($problemsD.Count -gt 0) {
            Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
                -Detail ('golden 生成/交叉核对失败: ' + (($problemsD.ToArray()) -join '; ')) -Metrics $metricsD `
                -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
        }
        elseif ($totalWritten -ne $ExpectedItems -and $fullScale) {
            Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
                -Detail ('golden 文件数 ' + $totalWritten + ' != ExpectedItems ' + $ExpectedItems) -Metrics $metricsD `
                -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
        }
        else {
            Add-Step -Id 'd' -Title 'golden 基线' -Status 'pass' `
                -Detail ('golden 基线已生成: ' + $totalWritten + ' 个文件，逐项与 oracle sha 一致') -Metrics $metricsD `
                -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
        }
    }
    else {
        # 复跑比对：先校验 manifest 完整性，再逐 stage golden compare。
        $problemsD = New-Object System.Collections.Generic.List[string]
        $manifest = $null
        try { $manifest = Read-JsonFile -Path $goldenManifestPath }
        catch { $problemsD.Add('manifest 读取失败: ' + $_.Exception.Message) }
        $manifestShaOk = $false
        $manifestFiles = @()
        if ($null -ne $manifest) {
            if ([string](Get-RowField $manifest 'schema') -ne $script:GoldenSchema) {
                $problemsD.Add('manifest schema 非预期: ' + [string](Get-RowField $manifest 'schema'))
            }
            $manifestFiles = @($manifest.files)
            $manifestBaselineItems = [int](Get-RowField $manifest 'baselineItems')
            if ($manifestFiles.Count -ne $manifestBaselineItems) {
                $problemsD.Add('manifest.baselineItems=' + $manifestBaselineItems + ' != files数=' + $manifestFiles.Count)
            }
            $manifestStages = @($manifest.stages)
            foreach ($stageName in $stagesToRun) {
                if ($manifestStages -notcontains $stageName) {
                    $problemsD.Add('manifest 缺少 stage: ' + $stageName)
                }
            }
            $corpusMismatch = [string](Get-RowField $manifest.corpus 'sha256') -ne [string](Get-MetricValue $metricsA 'corpusSha256')
            if ($corpusMismatch) {
                $problemsD.Add('语料 sha 与 manifest 不一致（基线过期，需 -RefreshGolden 重建）')
            }
            $perStageCheck = [ordered]@{}
            $verified = 0
            $extra = 0
            foreach ($fileEntry in $manifestFiles) {
                $stageName = [string](Get-RowField $fileEntry 'stage')
                $goldenName = [string](Get-RowField $fileEntry 'goldenName')
                $expectedSha = [string](Get-RowField $fileEntry 'sha256')
                $goldenFile = Join-Path (Join-Path $goldenRoot $stageName) $goldenName
                if (-not (Test-Path -LiteralPath $goldenFile -PathType Leaf)) {
                    $problemsD.Add('golden 文件缺失: golden/' + $stageName + '/' + $goldenName)
                    continue
                }
                $actualSha = Get-Sha256Hex -Path $goldenFile
                if ($actualSha -ne $expectedSha) {
                    $problemsD.Add('golden sha 漂移: golden/' + $stageName + '/' + $goldenName)
                    continue
                }
                $verified++
            }
            foreach ($stageName in $manifestStages) {
                $dir = Join-Path $goldenRoot $stageName
                if (Test-Path -LiteralPath $dir -PathType Container) {
                    $actualFiles = @(Get-ChildItem -LiteralPath $dir -Filter '*.qlfe' -File)
                    $expectedCount = @($manifestFiles | Where-Object { [string](Get-RowField $_ 'stage') -eq $stageName }).Count
                    if ($actualFiles.Count -ne $expectedCount) {
                        $extra += [Math]::Abs($actualFiles.Count - $expectedCount)
                        $problemsD.Add('golden/' + $stageName + ' 文件数 ' + $actualFiles.Count + ' != manifest ' + $expectedCount)
                    }
                }
            }
            if ($verified -ne $manifestFiles.Count) {
                $problemsD.Add('manifest 完整性: 校验通过 ' + $verified + '/' + $manifestFiles.Count)
            }
            $manifestShaOk = ($problemsD.Count -eq 0)

            # 逐 stage 复跑 golden compare。
            $shaByKey = @{}
            foreach ($fileEntry in $manifestFiles) {
                $key = [string](Get-RowField $fileEntry 'file') + '|' + [string](Get-RowField $fileEntry 'stage')
                $shaByKey[$key] = [string](Get-RowField $fileEntry 'sha256')
            }
            $comparedTotal = 0
            $perStageCheck = [ordered]@{}
            foreach ($stageName in $stagesToRun) {
                $stageOutRoot = Join-Path $harnessOutRoot ('golden-compare-' + $stageName)
                if (Test-Path -LiteralPath $stageOutRoot) { Remove-Item -LiteralPath $stageOutRoot -Recurse -Force }
                $stageArgs = New-HarnessArgs -Mode 'golden' -OutRoot $stageOutRoot `
                    -GoldenDir (Join-Path $goldenRoot $stageName) -TierValue $Tier -StageValue $stageName `
                    -LimitValue $Limit -JobsValue $Jobs -Timeout $TimeoutSec
                $runCmp = Invoke-Child -Exe 'pwsh' -TimeoutSec ($TimeoutSec + 120) `
                    -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $stageArgs) `
                    -LogPath (Join-Path $logsDir ('step-d-compare-' + $stageName + '.log'))
                $expectedStageItems = [int](Get-MetricValue $script:ExpectedByStage $stageName)
                $stageReportPath = Join-Path $stageOutRoot 'report.json'
                if ($runCmp.exitCode -ne 0) {
                    $problemsD.Add(($stageName + ': golden compare 退出码 ' + $runCmp.exitCode + '：' + (Get-TailLines -Text $runCmp.stderr -Count 6)))
                    $perStageCheck[$stageName] = [ordered]@{ items = 0; expected = $expectedStageItems; status = 'fail' }
                    continue
                }
                if (-not (Test-Path -LiteralPath $stageReportPath -PathType Leaf)) {
                    $problemsD.Add($stageName + ': golden compare 未生成 report.json')
                    $perStageCheck[$stageName] = [ordered]@{ items = 0; expected = $expectedStageItems; status = 'fail' }
                    continue
                }
                $repC = Read-JsonFile -Path $stageReportPath
                $stageItems = [int](Get-RowField $repC.summary 'items')
                $stageDiff = [int](Get-RowField $repC.summary 'diff')
                $stageError = [int](Get-RowField $repC.summary 'error')
                $stageKnown = [int](Get-RowField $repC.summary 'known')
                if ($stageItems -ne $expectedStageItems) {
                    $problemsD.Add(($stageName + ': items=' + $stageItems + ' != 步骤 A 同 stage 的 ' + $expectedStageItems))
                }
                if ($stageDiff -ne 0) { $problemsD.Add(($stageName + ': diff=' + $stageDiff)) }
                if ($stageError -ne 0) { $problemsD.Add(($stageName + ': error=' + $stageError)) }
                if ($stageKnown -ne 0) { $problemsD.Add(($stageName + ': known=' + $stageKnown)) }
                $baselineMismatch = 0
                foreach ($row in @($repC.results)) {
                    $key = [string](Get-RowField $row 'file') + '|' + [string](Get-RowField $row 'stage')
                    $rowBaselineSha = [string](Get-RowField $row 'baselineSha')
                    if ($shaByKey.ContainsKey($key) -and $rowBaselineSha -and $rowBaselineSha -ne [string]$shaByKey[$key]) {
                        $baselineMismatch++
                    }
                }
                if ($baselineMismatch -gt 0) {
                    $problemsD.Add(($stageName + ': ' + $baselineMismatch + ' 项 baselineSha 与 manifest 不一致（harness 读了别的基线？）'))
                }
                $comparedTotal += $stageItems
                $perStageCheck[$stageName] = [ordered]@{
                    items = $stageItems
                    expected = $expectedStageItems
                    diff = $stageDiff
                    error = $stageError
                    status = 'compared'
                }
                Write-GateLog ('  ' + $stageName + ': golden compare ' + $stageItems + ' 项 diff=' + $stageDiff)
            }
            $metricsD['comparedItems'] = $comparedTotal
            $metricsD['manifestSha256'] = Get-Sha256Hex -Path $goldenManifestPath
            $metricsD['manifestBaselineItems'] = [int](Get-RowField $manifest 'baselineItems')
            $metricsD['perStage'] = $perStageCheck
            $metricsD['baselineVerifiedFiles'] = $verified
            $script:GoldenManifest = $manifest
            $script:GoldenMode = 'compared'
            $swD.Stop()
            if ($problemsD.Count -gt 0) {
                Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
                    -Detail ('golden 复跑比对失败: ' + (($problemsD.ToArray()) -join '; ')) -Metrics $metricsD `
                    -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
            }
            elseif ($fullScale -and $comparedTotal -ne $ExpectedItems) {
                Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
                    -Detail ('golden 复跑 item 数 ' + $comparedTotal + ' != ExpectedItems ' + $ExpectedItems) -Metrics $metricsD `
                    -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
            }
            else {
                Add-Step -Id 'd' -Title 'golden 基线' -Status 'pass' `
                    -Detail ('golden 基线复跑一致: ' + $comparedTotal + ' 项 diff=0，manifest 校验通过') -Metrics $metricsD `
                    -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
            }
        }
        else {
            $swD.Stop()
            Add-Step -Id 'd' -Title 'golden 基线' -Status 'fail' `
                -Detail ('无法读取 golden manifest: ' + $goldenManifestPath) -Metrics $metricsD `
                -StartedAtUtc $startedD -ElapsedMs ([int]$swD.ElapsedMilliseconds)
        }
    }

    # =====================================================================
    # 步骤 B：确定性（Repeat 次独立进程，逐项 sha 对比）
    # =====================================================================
    Write-GateLog '--- 步骤 B：确定性 ---' 'step'
    $startedB = Get-UtcStamp
    $swB = [System.Diagnostics.Stopwatch]::StartNew()
    $metricsB = [ordered]@{}
    $metricsB['repeat'] = $Repeat
    $metricsB['tier'] = $DetTier
    if ($Repeat -lt 2) {
        $swB.Stop()
        Add-Step -Id 'b' -Title '确定性（Repeat 两次逐项 sha 一致）' -Status 'skipped' `
            -Detail '-Repeat 1：未启用确定性复跑' -Metrics $metricsB `
            -StartedAtUtc $startedB -ElapsedMs ([int]$swB.ElapsedMilliseconds)
    }
    elseif (-not $stepAOk) {
        $swB.Stop()
        Add-Step -Id 'b' -Title '确定性（Repeat 两次逐项 sha 一致）' -Status 'skipped' `
            -Detail '步骤 A 未通过/未运行，无法界定输出基准' -Metrics $metricsB `
            -StartedAtUtc $startedB -ElapsedMs ([int]$swB.ElapsedMilliseconds)
    }
    else {
        $problemsB = New-Object System.Collections.Generic.List[string]
        $runMaps = New-Object System.Collections.Generic.List[object]
        $runItemCounts = New-Object System.Collections.Generic.List[int]
        for ($i = 1; $i -le $Repeat; $i++) {
            $runOutRoot = Join-Path $harnessOutRoot ('determinism/run' + $i)
            if (Test-Path -LiteralPath $runOutRoot) { Remove-Item -LiteralPath $runOutRoot -Recurse -Force }
            $detArgs = New-HarnessArgs -Mode $HarnessOracleMode -OutRoot $runOutRoot -TierValue $DetTier `
                -StageValue $Stage -LimitValue $Limit -JobsValue $Jobs -Timeout $TimeoutSec
            $runDet = Invoke-Child -Exe 'pwsh' -TimeoutSec ($TimeoutSec + 120) `
                -Arguments (@('-NoProfile', '-File', $script:HarnessPath) + $detArgs) `
                -LogPath (Join-Path $logsDir ('step-b-determinism-run' + $i + '.log'))
            $detReportPath = Join-Path $runOutRoot 'report.json'
            if ($runDet.exitCode -ne 0) {
                $problemsB.Add('run' + $i + ': harness 退出码 ' + $runDet.exitCode + '：' + (Get-TailLines -Text $runDet.stderr -Count 6))
                $runMaps.Add($null)
                $runItemCounts.Add(0)
                continue
            }
            if (-not (Test-Path -LiteralPath $detReportPath -PathType Leaf)) {
                $problemsB.Add('run' + $i + ': 未生成 report.json')
                $runMaps.Add($null)
                $runItemCounts.Add(0)
                continue
            }
            $repDet = Read-JsonFile -Path $detReportPath
            $detDiff = [int](Get-RowField $repDet.summary 'diff')
            $detError = [int](Get-RowField $repDet.summary 'error')
            if ($detDiff -ne 0) { $problemsB.Add('run' + $i + ': diff=' + $detDiff) }
            if ($detError -ne 0) { $problemsB.Add('run' + $i + ': error=' + $detError) }
            $map = @{}
            foreach ($row in @($repDet.results)) {
                $key = [string](Get-RowField $row 'file') + '|' + [string](Get-RowField $row 'stage')
                $map[$key] = [pscustomobject]@{
                    status = [string](Get-RowField $row 'status')
                    oracleSha = [string](Get-RowField $row 'oracleSha')
                    qlangSha = [string](Get-RowField $row 'qlangSha')
                    baselineSha = [string](Get-RowField $row 'baselineSha')
                    firstDiffOffset = [int](Get-RowField $row 'firstDiffOffset')
                }
            }
            $runMaps.Add($map)
            $runItemCounts.Add($map.Count)
            Write-GateLog ('  run' + $i + ': ' + $map.Count + ' 项')
        }
        $reference = $null
        $referenceIndex = 0
        for ($i = 0; $i -lt $runMaps.Count; $i++) {
            if ($null -ne $runMaps[$i]) { $reference = $runMaps[$i]; $referenceIndex = $i; break }
        }
        $mismatches = New-Object System.Collections.Generic.List[object]
        if ($null -eq $reference) {
            $problemsB.Add('所有确定性运行都失败，无基准可比较')
        }
        else {
            $referenceCount = $runItemCounts[$referenceIndex]
            for ($i = 0; $i -lt $runMaps.Count; $i++) {
                if ($i -eq $referenceIndex -or $null -eq $runMaps[$i]) { continue }
                if ($runItemCounts[$i] -ne $referenceCount) {
                    $problemsB.Add('run' + ($i + 1) + ' item 数 ' + $runItemCounts[$i] + ' != run' + ($referenceIndex + 1) + ' 的 ' + $referenceCount)
                    continue
                }
                $current = $runMaps[$i]
                foreach ($key in $reference.Keys) {
                    if (-not $current.ContainsKey($key)) {
                        $mismatches.Add([pscustomobject]@{ key = $key; run = ($i + 1); field = 'missing'; reference = ''; actual = '' })
                        continue
                    }
                    $refRow = $reference[$key]
                    $curRow = $current[$key]
                    foreach ($field in @('status', 'oracleSha', 'qlangSha', 'baselineSha')) {
                        if ([string]$refRow.$field -ne [string]$curRow.$field) {
                            $mismatches.Add([pscustomobject]@{
                                    key = $key; run = ($i + 1); field = $field
                                    reference = [string]$refRow.$field; actual = [string]$curRow.$field
                                })
                        }
                    }
                    if ([int]$refRow.firstDiffOffset -ne [int]$curRow.firstDiffOffset) {
                        $mismatches.Add([pscustomobject]@{
                                key = $key; run = ($i + 1); field = 'firstDiffOffset'
                                reference = [string]$refRow.firstDiffOffset; actual = [string]$curRow.firstDiffOffset
                            })
                    }
                }
                foreach ($key in $current.Keys) {
                    if (-not $reference.ContainsKey($key)) {
                        $mismatches.Add([pscustomobject]@{ key = $key; run = ($i + 1); field = 'extra'; reference = ''; actual = 'present' })
                    }
                }
            }
        }
        $swB.Stop()
        $metricsB['runs'] = $Repeat
        $metricsB['itemsPerRun'] = $(if ($referenceCount) { $referenceCount } else { 0 })
        $metricsB['comparedKeys'] = $(if ($reference) { $reference.Count } else { 0 })
        $metricsB['mismatches'] = $mismatches.Count
        if ($mismatches.Count -gt 0) {
            $sampleLines = New-Object System.Collections.Generic.List[string]
            $take = [Math]::Min(10, $mismatches.Count)
            for ($i = 0; $i -lt $take; $i++) {
                $mm = $mismatches[$i]
                $sampleLines.Add(($mm.key + ' [' + $mm.field + '] run' + $mm.run + ': ' + $mm.reference + ' -> ' + $mm.actual))
            }
            $metricsB['mismatchSample'] = $sampleLines.ToArray()
            Add-Step -Id 'b' -Title '确定性（Repeat 两次逐项 sha 一致）' -Status 'fail' `
                -Detail ('同一批输出在独立进程间不一致: ' + $mismatches.Count + ' 处；样例: ' + ($sampleLines -join ' | ')) `
                -Metrics $metricsB -StartedAtUtc $startedB -ElapsedMs ([int]$swB.ElapsedMilliseconds)
        }
        elseif ($problemsB.Count -gt 0) {
            Add-Step -Id 'b' -Title '确定性（Repeat 两次逐项 sha 一致）' -Status 'fail' `
                -Detail ('确定性运行失败: ' + (($problemsB.ToArray()) -join '; ')) -Metrics $metricsB `
                -StartedAtUtc $startedB -ElapsedMs ([int]$swB.ElapsedMilliseconds)
        }
        else {
            Add-Step -Id 'b' -Title '确定性（Repeat 两次逐项 sha 一致）' -Status 'pass' `
                -Detail ('确定性通过: ' + $Repeat + ' 次独立运行、' + $metricsB['comparedKeys'] + ' 项输出 sha 全部一致') `
                -Metrics $metricsB -StartedAtUtc $startedB -ElapsedMs ([int]$swB.ElapsedMilliseconds)
        }
    }

    # =====================================================================
    # 步骤 C：双跑 .ll 等值
    # =====================================================================
    Write-GateLog '--- 步骤 C：双跑 .ll 等值 ---' 'step'
    $startedC = Get-UtcStamp
    $swC = [System.Diagnostics.Stopwatch]::StartNew()
    $metricsC = [ordered]@{}
    $pkgRel = 'selfhost/frontend'
    $pkgDir = Join-Path $script:Root $pkgRel
    $srcDir = Join-Path $pkgDir 'src'
    $moduleFiles = @()
    if (Test-Path -LiteralPath $srcDir -PathType Container) {
        $moduleFiles = @(Get-ChildItem -LiteralPath $srcDir -Filter '*.ql' -File | Sort-Object Name)
    }
    $moduleNames = @($moduleFiles | ForEach-Object { $_.Name })
    $metricsC['package'] = $pkgRel
    $metricsC['moduleCount'] = $moduleNames.Count
    $metricsC['moduleNames'] = $moduleNames
    $metricsC['irMode'] = $IrMode
    $metricsC['frontend'] = $Frontend

    $problemsC = New-Object System.Collections.Generic.List[string]
    if (-not (Test-Path -LiteralPath $pkgDir -PathType Container)) {
        $problemsC.Add('找不到包目录 ' + $pkgDir)
    }
    if ($moduleNames.Count -lt $ExpectModules) {
        $problemsC.Add('模块数 ' + $moduleNames.Count + ' < ExpectModules ' + $ExpectModules)
    }
    $qlExists = ($null -ne $script:QlInfo) -and (Test-Path -LiteralPath $script:QlInfo.path -PathType Leaf)
    if (-not $qlExists) {
        $problemsC.Add('未找到 ql 可执行文件（先 `cargo build -p ql-cli`，或传 -QlExe）')
    }
    if ($Frontend -eq 'selfhost' -and -not $qlfExists) {
        $problemsC.Add('selfhost 侧需要 qlf（传 -QlfExe，或先完成 stage2 产物构建）')
    }

    $rustLl = Join-Path $irRoot 'rust/selfhost-frontend.ll'
    $selfLl = Join-Path $irRoot 'selfhost/selfhost-frontend.ll'
    $rustBuild = $null
    $selfBuild = $null

    if ($IrMode -eq 'package') {
        if ($qlExists -and -not (Test-Path -LiteralPath $pkgDir -PathType Container)) {
            $problemsC.Add('包目录缺失')
        }
        if ($qlExists) {
            if (Test-Path -LiteralPath $rustLl) { Remove-Item -LiteralPath $rustLl -Force }
            if (Test-Path -LiteralPath $selfLl) { Remove-Item -LiteralPath $selfLl -Force }
            # package 默认构建的 .ll 产物固定落在包 target 目录；步骤 C 通过复制得到
            # rustLl/selfLl（CLI 的 --emit llvm-ir -o 不支持 package，见 report 缺口 1）。
            $pkgIrPath = Join-Path $pkgDir 'target/ql/debug/main.ll'
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $rustLl) | Out-Null
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $selfLl) | Out-Null
            if (Test-Path -LiteralPath $pkgIrPath) { Remove-Item -LiteralPath $pkgIrPath -Force }
            $rustArgs = @('build', $pkgRel, '--frontend=rust')
            $rustBuild = Invoke-Child -Exe $script:QlInfo.path -Arguments $rustArgs -TimeoutSec $TimeoutSec `
                -LogPath (Join-Path $logsDir 'step-c-build-rust.log')
            $metricsC['rustBuild'] = [ordered]@{
                exitCode = $rustBuild.exitCode
                elapsedMs = $rustBuild.elapsedMs
                command = $rustBuild.command
            }
            if ($rustBuild.exitCode -ne 0) {
                $problemsC.Add('rust 侧构建失败（exit ' + $rustBuild.exitCode + '）：' + (Get-TailLines -Text $rustBuild.stderr -Count 10))
            }
            elseif (-not (Test-Path -LiteralPath $pkgIrPath -PathType Leaf)) {
                $problemsC.Add('rust 侧构建 exit 0 但未产出 ' + $pkgIrPath)
            }
            else {
                Copy-Item -LiteralPath $pkgIrPath -Destination $rustLl -Force
            }
            if ($Frontend -eq 'selfhost') {
                if ($qlfExists) {
                    if (Test-Path -LiteralPath $pkgIrPath) { Remove-Item -LiteralPath $pkgIrPath -Force }
                    $selfArgs = @('build', $pkgRel, '--frontend=selfhost', '--qlf', $script:QlfInfo.path)
                    $selfBuild = Invoke-Child -Exe $script:QlInfo.path -Arguments $selfArgs -TimeoutSec $TimeoutSec `
                        -LogPath (Join-Path $logsDir 'step-c-build-selfhost.log')
                    $metricsC['selfhostBuild'] = [ordered]@{
                        exitCode = $selfBuild.exitCode
                        elapsedMs = $selfBuild.elapsedMs
                        command = $selfBuild.command
                    }
                    if ($selfBuild.exitCode -ne 0) {
                        $problemsC.Add('selfhost 侧构建失败（exit ' + $selfBuild.exitCode + '）：' + (Get-TailLines -Text $selfBuild.stderr -Count 10))
                    }
                    elseif (-not (Test-Path -LiteralPath $pkgIrPath -PathType Leaf)) {
                        $problemsC.Add('selfhost 侧构建 exit 0 但未产出 ' + $pkgIrPath)
                    }
                    else {
                        Copy-Item -LiteralPath $pkgIrPath -Destination $selfLl -Force
                    }
                }
            }
            if ($Frontend -eq 'selfhost' -and (Test-Path -LiteralPath $rustLl -PathType Leaf) -and (Test-Path -LiteralPath $selfLl -PathType Leaf)) {
                $cmp = Compare-BinaryFiles -LeftPath $rustLl -RightPath $selfLl
                $metricsC['rustSha256'] = $cmp.leftSha256
                $metricsC['selfhostSha256'] = $cmp.rightSha256
                $metricsC['rustBytes'] = $cmp.leftSize
                $metricsC['selfhostBytes'] = $cmp.rightSize
                $metricsC['equal'] = $cmp.equal
                if (-not $cmp.equal) {
                    $firstOffset = $cmp.firstDiffOffset
                    $detail = '首差字节偏移 ' + $firstOffset + ' (0x' + $firstOffset.ToString('x') + ')'
                    if ($cmp.note) { $detail += '；' + $cmp.note }
                    $metricsC['firstDiffOffset'] = $firstOffset
                    $metricsC['firstDiffDetail'] = $detail
                    $metricsC['leftHex'] = $cmp.leftHex
                    $metricsC['rightHex'] = $cmp.rightHex
                    $metricsC['leftContext'] = $cmp.leftContext
                    $metricsC['rightContext'] = $cmp.rightContext
                    $problemsC.Add('.ll 不一致：' + $detail)
                }
            }
        }
        if ($Frontend -eq 'rust') {
            # 只构建 rust 侧：记录证据，比较步骤显式跳过。
            $swC.Stop()
            $script:Steps.Add([pscustomobject]([ordered]@{
                        id = 'c'
                        title = '双跑 .ll 等值'
                        status = 'skipped'
                        startedAtUtc = $startedC
                        elapsedMs = [int]$swC.ElapsedMilliseconds
                        detail = 'Frontend=rust：仅构建 rust 侧 .ll，未做双跑比较（验收不完整）'
                        metrics = $metricsC
                    }))
            Write-GateLog '步骤 c [skipped] Frontend=rust：仅构建 rust 侧 .ll' 'warn'
        }
        else {
            $swC.Stop()
            if ($problemsC.Count -gt 0) {
                $detailC = ($problemsC.ToArray()) -join '; '
                if ($metricsC.Contains('leftHex') -and $metricsC['leftHex']) {
                    $detailC += "`n" + 'rust 侧 hex : ' + $metricsC['leftHex'] + "`n" + 'self 侧 hex : ' + $metricsC['rightHex'] + "`n" + 'rust 上下文:' + "`n" + $metricsC['leftContext'] + "`n" + 'self 上下文:' + "`n" + $metricsC['rightContext']
                }
                Add-Step -Id 'c' -Title '双跑 .ll 等值' -Status 'fail' -Detail $detailC -Metrics $metricsC `
                    -StartedAtUtc $startedC -ElapsedMs ([int]$swC.ElapsedMilliseconds)
            }
            else {
                Add-Step -Id 'c' -Title '双跑 .ll 等值' -Status 'pass' `
                    -Detail ('双跑 .ll 逐字节一致: ' + $moduleNames.Count + ' 个模块（package 单编译单元），bytes=' + $metricsC['rustBytes'] + ' sha=' + $metricsC['rustSha256']) `
                    -Metrics $metricsC -StartedAtUtc $startedC -ElapsedMs ([int]$swC.ElapsedMilliseconds)
            }
        }
    }
    else {
        # per-file 模式：实验性，逐模块直接构建；多数模块因包内 import 解析缺失会失败。
        $pairResults = New-Object System.Collections.Generic.List[object]
        $equalCount = 0
        $buildErrorCount = 0
        $diffCount = 0
        if ($qlExists) {
            foreach ($module in $moduleFiles) {
                $stem = $module.BaseName
                $rustOut = Join-Path $irRoot ('per-file/' + $stem + '.rust.ll')
                $selfOut = Join-Path $irRoot ('per-file/' + $stem + '.selfhost.ll')
                $moduleRel = 'selfhost/frontend/src/' + $module.Name
                $rRust = Invoke-Child -Exe $script:QlInfo.path -TimeoutSec $TimeoutSec `
                    -Arguments @('build', $moduleRel, '--emit', 'llvm-ir', '--frontend=rust', '-o', $rustOut) `
                    -LogPath (Join-Path $logsDir ('step-c-perfile-' + $stem + '-rust.log'))
                $rSelf = $null
                if ($qlfExists) {
                    $rSelf = Invoke-Child -Exe $script:QlInfo.path -TimeoutSec $TimeoutSec `
                        -Arguments @('build', $moduleRel, '--emit', 'llvm-ir', '--frontend=selfhost', '--qlf', $script:QlfInfo.path, '-o', $selfOut) `
                        -LogPath (Join-Path $logsDir ('step-c-perfile-' + $stem + '-selfhost.log'))
                }
                $row = [ordered]@{ file = $moduleRel; rustExit = $rRust.exitCode; selfExit = $(if ($rSelf) { $rSelf.exitCode } else { -1 }) }
                if ($rRust.exitCode -ne 0 -or ($rSelf -and $rSelf.exitCode -ne 0)) {
                    $buildErrorCount++
                    $row['result'] = 'build-error'
                }
                elseif (-not (Test-Path -LiteralPath $rustOut) -or -not (Test-Path -LiteralPath $selfOut)) {
                    $buildErrorCount++
                    $row['result'] = 'missing-output'
                }
                else {
                    $cmp = Compare-BinaryFiles -LeftPath $rustOut -RightPath $selfOut
                    if ($cmp.equal) {
                        $equalCount++
                        $row['result'] = 'equal'
                        $row['sha256'] = $cmp.leftSha256
                    }
                    else {
                        $diffCount++
                        $row['result'] = 'diff'
                        $row['firstDiffOffset'] = $cmp.firstDiffOffset
                    }
                }
                $pairResults.Add([pscustomobject]$row)
            }
        }
        $swC.Stop()
        $metricsC['pairs'] = $pairResults.ToArray()
        $metricsC['equal'] = $equalCount
        $metricsC['diff'] = $diffCount
        $metricsC['buildErrors'] = $buildErrorCount
        if (-not $qlExists) {
            Add-Step -Id 'c' -Title '双跑 .ll 等值（per-file 诊断模式）' -Status 'fail' `
                -Detail '未找到 ql 可执行文件' -Metrics $metricsC `
                -StartedAtUtc $startedC -ElapsedMs ([int]$swC.ElapsedMilliseconds)
        }
        elseif ($diffCount -gt 0 -or $buildErrorCount -gt 0 -or $equalCount -ne $moduleNames.Count) {
            Add-Step -Id 'c' -Title '双跑 .ll 等值（per-file 诊断模式）' -Status 'fail' `
                -Detail ('per-file 诊断：equal=' + $equalCount + ' diff=' + $diffCount + ' buildError=' + $buildErrorCount + '（该模式为实验性，验收路径是 package）') `
                -Metrics $metricsC -StartedAtUtc $startedC -ElapsedMs ([int]$swC.ElapsedMilliseconds)
        }
        else {
            Add-Step -Id 'c' -Title '双跑 .ll 等值（per-file 诊断模式）' -Status 'pass' `
                -Detail ('per-file 全部 ' + $equalCount + ' 个模块 .ll 一致') -Metrics $metricsC `
                -StartedAtUtc $startedC -ElapsedMs ([int]$swC.ElapsedMilliseconds)
        }
    }
}
catch {
    $script:UnexpectedError = $_
    Write-GateLog ('未捕获异常: ' + $_.Exception.Message) 'error'
}

# ---------------------------------------------------------------------------
# 步骤 E：报告
# ---------------------------------------------------------------------------
$script:RunWatch.Stop()

if ($null -ne $script:UnexpectedError) {
    Add-Step -Id 'infra' -Title '门禁基础设施' -Status 'error' `
        -Detail ('未捕获异常: ' + $script:UnexpectedError.Exception.Message) -Metrics $null `
        -StartedAtUtc (Get-UtcStamp) -ElapsedMs 0
}

$failedSteps = @($script:Steps | Where-Object { $_.status -eq 'fail' -or $_.status -eq 'error' })
$skippedSteps = @($script:Steps | Where-Object { $_.status -eq 'skipped' })
$passedSteps = @($script:Steps | Where-Object { $_.status -eq 'pass' })
if ($null -ne $script:UnexpectedError) {
    $verdict = 'error'
    $exitCode = 1
}
elseif ($failedSteps.Count -gt 0) {
    $verdict = 'fail'
    $exitCode = 1
}
elseif ($skippedSteps.Count -gt 0) {
    $verdict = 'pass-with-skips'
    $exitCode = 0
}
else {
    $verdict = 'pass'
    $exitCode = 0
}

# summary.csv
$csvLines = New-Object System.Collections.Generic.List[string]
$csvLines.Add('id,title,status,elapsedMs,items,pass,diff,error,detail')
foreach ($step in $script:Steps) {
    $items = Get-MetricValue $step.metrics 'items'
    $passCount = Get-MetricValue $step.metrics 'pass'
    $diffCount = Get-MetricValue $step.metrics 'diff'
    $errorCount = Get-MetricValue $step.metrics 'error'
    $line = @(
        (Csv-Field $step.id),
        (Csv-Field $step.title),
        (Csv-Field $step.status),
        (Csv-Field $step.elapsedMs),
        (Csv-Field $items),
        (Csv-Field $passCount),
        (Csv-Field $diffCount),
        (Csv-Field $errorCount),
        (Csv-Field $step.detail)
    ) -join ','
    $csvLines.Add($line)
}
$summaryCsvPath = Join-Path $outRoot 'summary.csv'
try {
    Save-LinesLf -Path $summaryCsvPath -Lines $csvLines.ToArray()
}
catch { Write-GateLog ('summary.csv 写入失败: ' + $_.Exception.Message) 'error' }

# report.json
$reportPath = Join-Path $outRoot 'report.json'
$reportJson = $null
try {
    $paramsBlock = [ordered]@{}
    $paramsBlock['tier'] = $Tier
    $paramsBlock['stage'] = $Stage
    $paramsBlock['repeat'] = $Repeat
    $paramsBlock['oracleMode'] = $OracleMode
    $paramsBlock['outDir'] = $outRoot
    $paramsBlock['qlfExe'] = $QlfExe
    $paramsBlock['qlExe'] = $QlExe
    $paramsBlock['frontend'] = $Frontend
    $paramsBlock['limit'] = $Limit
    $paramsBlock['expectedItems'] = $ExpectedItems
    $paramsBlock['expectModules'] = $ExpectModules
    $paramsBlock['irMode'] = $IrMode
    $paramsBlock['detTier'] = $DetTier
    $paramsBlock['harnessOracleMode'] = $HarnessOracleMode
    $paramsBlock['refreshGolden'] = [bool]$RefreshGolden
    $paramsBlock['timeoutSec'] = $TimeoutSec
    $paramsBlock['jobs'] = $Jobs

    $repoBlock = [ordered]@{}
    $repoBlock['root'] = $script:Root
    $repoBlock['head'] = $repoHead
    $repoBlock['branch'] = $repoBranch
    $repoBlock['dirty'] = $repoDirty

    $toolsBlock = [ordered]@{}
    $toolsBlock['harness'] = [ordered]@{
        path = $script:HarnessPath
        sha256 = $(if (Test-Path -LiteralPath $script:HarnessPath -PathType Leaf) { Get-Sha256Hex -Path $script:HarnessPath } else { '' })
    }
    $toolsBlock['ql'] = [ordered]@{
        path = $(if ($script:QlInfo) { $script:QlInfo.path } else { '' })
        source = $(if ($script:QlInfo) { $script:QlInfo.source } else { '' })
        exists = $qlExists
        sha256 = $(if ($qlExists) { Get-Sha256Hex -Path $script:QlInfo.path } else { '' })
    }
    $toolsBlock['qlf'] = [ordered]@{
        path = $(if ($qlfExists) { $script:QlfInfo.path } else { '' })
        source = $(if ($script:QlfInfo) { $script:QlfInfo.source } else { '' })
        exists = $qlfExists
        sha256 = $qlfSha
    }
    $toolsBlock['oracle'] = [ordered]@{
        mode = [string](Get-MetricValue $metricsA 'oracleMode')
        exe = $oracleExe
        sha256 = $oracleSha
    }

    $scaleBlock = [ordered]@{
        tier = $Tier
        stage = $Stage
        limit = $Limit
        fullScale = $fullScale
        expectedItems = $ExpectedItems
        itemCount = [int](Get-MetricValue $metricsA 'items')
    }

    $summaryBlock = [ordered]@{}
    $summaryBlock['verdict'] = $verdict
    $summaryBlock['exitCode'] = $exitCode
    $summaryBlock['strict'] = ($skippedSteps.Count -eq 0)
    $summaryBlock['steps'] = $script:Steps.Count
    $summaryBlock['passed'] = $passedSteps.Count
    $summaryBlock['failed'] = $failedSteps.Count
    $summaryBlock['skipped'] = $skippedSteps.Count
    $summaryBlock['elapsedMs'] = [int]$script:RunWatch.ElapsedMilliseconds
    $summaryBlock['failures'] = $script:Failures.ToArray()

    $artifactsBlock = [ordered]@{}
    $artifactsBlock['outDir'] = $outRoot
    $artifactsBlock['reportJson'] = $reportPath
    $artifactsBlock['summaryCsv'] = $summaryCsvPath
    $artifactsBlock['log'] = $script:MainLogPath
    $artifactsBlock['oracleReportJson'] = $(if (Test-Path -LiteralPath (Join-Path $outRoot 'oracle-report.json') -PathType Leaf) { Join-Path $outRoot 'oracle-report.json' } else { '' })
    $artifactsBlock['goldenManifest'] = $(if (Test-Path -LiteralPath (Join-Path $goldenRoot 'manifest.json') -PathType Leaf) { Join-Path $goldenRoot 'manifest.json' } else { '' })

    $goldenBlock = [ordered]@{
        mode = $script:GoldenMode
        dir = $goldenRoot
        manifest = (Join-Path $goldenRoot 'manifest.json')
        baselineItems = [int](Get-MetricValue $metricsD 'baselineItems')
        comparedItems = [int](Get-MetricValue $metricsD 'comparedItems')
    }

    $report = [ordered]@{}
    $report['schema'] = $script:ReportSchema
    $report['gateVersion'] = $script:GateVersion
    $report['generatedAtUtc'] = Get-UtcStamp
    $report['startedAtUtc'] = $script:RunStartedUtc.ToString('yyyy-MM-ddTHH:mm:ssZ')
    $report['params'] = $paramsBlock
    $report['repo'] = $repoBlock
    $report['tools'] = $toolsBlock
    $report['scale'] = $scaleBlock
    $report['steps'] = $script:Steps.ToArray()
    $report['summary'] = $summaryBlock
    $report['artifacts'] = $artifactsBlock
    $report['golden'] = $goldenBlock
    $report['corpus'] = [ordered]@{
        path = 'tools/frontend-corpus.txt'
        sha256 = $corpusSha
        lines = $corpusLines
    }
    $jsonText = ($report | ConvertTo-Json -Depth 16) + "`n"
    Save-TextLf -Path $reportPath -Text $jsonText
    $reportJson = $report
}
catch {
    Write-GateLog ('report.json 写入失败: ' + $_.Exception.Message) 'error'
    $exitCode = 2
}

# 完整 log
try {
    $script:LogLines.Add('')
    $script:LogLines.Add('=== 门禁结论: ' + $verdict + ' (exit ' + $exitCode + ') ===')
    foreach ($step in $script:Steps) {
        $script:LogLines.Add(('  ' + $step.id + ' [' + $step.status + '] ' + $step.detail).TrimEnd())
    }
    if ($script:Failures.Count -gt 0) {
        $script:LogLines.Add('失败项:')
        foreach ($f in $script:Failures) {
            $script:LogLines.Add('  - ' + $f.step + ': ' + $f.detail)
        }
    }
    Save-LinesLf -Path $script:MainLogPath -Lines $script:LogLines.ToArray()
}
catch {
    Write-Host ('WARN: 总 log 写入失败: ' + $_.Exception.Message) -ForegroundColor Yellow
}

# 控制台汇总
Write-Host ''
Write-Host '===== B2 gate 步骤汇总 =====' -ForegroundColor Cyan
$tableLines = New-Object System.Collections.Generic.List[string]
$tableLines.Add('id  status   elapsed  detail')
foreach ($step in $script:Steps) {
    $tableLines.Add(('{0,-3} {1,-8} {2,8}ms {3}' -f $step.id, $step.status, $step.elapsedMs, $step.detail))
}
foreach ($line in $tableLines) { Write-Host $line }
Write-Host ''
Write-Host ('verdict = ' + $verdict + '  exit = ' + $exitCode + '  outDir = ' + $outRoot) -ForegroundColor $(if ($exitCode -eq 0) { 'Green' } else { 'Red' })
if ($script:Failures.Count -gt 0) {
    Write-Host '失败项:' -ForegroundColor Red
    foreach ($f in $script:Failures) {
        Write-Host ('  - ' + $f.step + ': ' + $f.detail) -ForegroundColor Red
    }
}

exit $exitCode
