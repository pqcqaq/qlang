#Requires -Version 7.2
<#
.SYNOPSIS
QLFE byte-diff harness for the B1 self-hosted frontend (S1 slice).

.DESCRIPTION
Compares the Rust reference frontend (dev-only oracle, S0) against the Qlang
frontend (qlf, S2/S3) on the frozen corpus in tools/frontend-corpus.txt.

Both tools are invoked with the same contract (plan section 4.2/4.3):

    <tool> --stage <tokens|span|ast|hir> --out <empty-dir> <repo-relative corpus file>

Each invocation gets a fresh, empty --out directory, and the harness requires
exactly one *.qlfe regular file inside it. This keeps the harness independent of
how S0 names its dump file, and it applies the same rule to qlf.

The harness only compares bytes of the produced QLFE dumps. Diagnostics are data
(they are dumped as DIAG records), so a nonzero *tool* exit code is always an
infrastructure error, never a "difference".

This file is ASCII-only on purpose (same reason as platform/bare/qemu-matrix.ps1).
The Chinese usage notes live in tools/README.md and target/s1/report.md.

.PARAMETER Tier
T0|T1|T2|T3|T4|all (T5 is reserved by plan section 4.4 but has no frozen entries).

.PARAMETER Stage
tokens|span|ast|hir|all.

.PARAMETER Filter
Optional wildcard applied to the repo-relative path, e.g. '*basic*'.

.PARAMETER Jobs
Parallel worker count; default min(8, logical CPUs). Forced to 1 in cargo mode.

.PARAMETER TimeoutSec
Per-tool-invocation timeout, default 60.

.PARAMETER FailFast
Stop dispatching new work after the first non-pass result (in-flight work is
stopped as well; the partial report is still written).

.PARAMETER CheckOnly
Validate corpus/lock integrity only (format, coverage vs `git ls-files`, tier
assignment, ordering, sha256, known-diff table shape). Exits 0 when clean.
By S1 the oracle (S0) and qlf (S2) do not exist yet, so CheckOnly does NOT
require them; pass -RequireTools to restore plan section 4.3's meaning and make
CheckOnly also require both executables to resolve.

.PARAMETER RequireTools
With -CheckOnly: also resolve the oracle and qlf executables (existence, mode,
sha256) and fail when either is missing. Ignored otherwise.

.PARAMETER KnownFile
Known-diff exemption table (plan section 4.5), default
tools/frontend-diff-known.txt. Format, one entry per line:

    path | stage | sha256 | reason | approver

Approval is the lead's job; the harness only consumes the table. Entries must
reference frozen corpus paths, qlf dump sha256 must still match, and the table
must be empty when B1 closes. Comments start with '#'.

.PARAMETER Update
Regenerate tools/frontend-corpus.txt and tools/frontend-corpus.lock from
`git ls-files '*.ql' '*.qi'`. Requires -ConfirmUpdate (explicit confirmation)
because it rewrites the frozen baseline.

.PARAMETER OracleMode
auto (default): use target/debug/ql-frontend-oracle.exe when present, otherwise
`cargo run --quiet -p ql-frontend-oracle --`. exe: require the exe. cargo: force
cargo (this forces -Jobs 1).

.PARAMETER OracleExe
Explicit oracle executable path.

.PARAMETER QlfExe
Qlang frontend executable. Default:
target/ql/release/selfhost/frontend/qlf.exe (final path is an S2 decision).

.PARAMETER Repeat
Run each side N times and require identical sha256 (determinism gate, section
4.5). Default 1 (off).

.PARAMETER KeepWork
Keep the per-run dump directories under target/frontend-diff/work.

.OUTPUTS
target/frontend-diff/report.json and target/frontend-diff/report.md.

Exit codes: 0 = all compared bytes equal (lead-approved known-diff entries are
reported and warned about, never silent); 1 = at least one difference;
2 = usage/infrastructure/integrity error.
#>
[CmdletBinding()]
param(
    [ValidateSet('T0', 'T1', 'T2', 'T3', 'T4', 'T5', 'all')]
    [string]$Tier = 'T0',

    [ValidateSet('tokens', 'span', 'ast', 'hir', 'all')]
    [string]$Stage = 'tokens',

    [string]$Filter = '*',

    [int]$Jobs = 0,

    [int]$TimeoutSec = 60,

    [switch]$FailFast,

    [switch]$CheckOnly,

    [switch]$Update,

    [switch]$ConfirmUpdate,

    [ValidateSet('auto', 'exe', 'cargo')]
    [string]$OracleMode = 'auto',

    [string]$OracleExe = '',

    [string[]]$OracleExtraArgs = @(),

    [string]$QlfExe = '',

    [string[]]$QlfExtraArgs = @(),

    [string]$KnownFile = '',

    [switch]$RequireTools,

    [string]$OutRoot = '',

    [int]$Repeat = 1,

    [switch]$KeepWork
)

$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# Constants / paths
# ---------------------------------------------------------------------------

$TierOrder = @('T0', 'T1', 'T2', 'T3', 'T4')
$StageOrder = @('tokens', 'span', 'ast', 'hir')
$CorpusRel = 'tools/frontend-corpus.txt'
$LockRel = 'tools/frontend-corpus.lock'

$ScriptDir = $PSScriptRoot
$Root = Split-Path -Parent $ScriptDir
if (-not (Test-Path -LiteralPath (Join-Path $Root '.git'))) {
    # In a linked worktree .git is a file; fall back to git itself.
    $top = ''
    try { $top = (& git -C $Root rev-parse --show-toplevel 2>$null) } catch { $top = '' }
    if (-not $top) { throw "cannot locate repository root from $ScriptDir" }
    $Root = ($top -replace '/', '\')
}
$CorpusPath = Join-Path $Root $CorpusRel
$LockPath = Join-Path $Root $LockRel
$KnownRel = 'tools/frontend-diff-known.txt'
if ($KnownFile) {
    if ([System.IO.Path]::IsPathRooted($KnownFile)) { $KnownPath = $KnownFile }
    else { $KnownPath = Join-Path $Root $KnownFile }
}
else { $KnownPath = Join-Path $Root $KnownRel }

if (-not $OutRoot) { $OutRoot = Join-Path $Root 'target/frontend-diff' }
$ReportJsonPath = Join-Path $OutRoot 'report.json'
$ReportMdPath = Join-Path $OutRoot 'report.md'
$WorkRoot = Join-Path $OutRoot 'work'

# ---------------------------------------------------------------------------
# Helpers (main runspace)
# ---------------------------------------------------------------------------

function Write-LfText {
    param([string]$Path, [string]$Text)
    $enc = [System.Text.UTF8Encoding]::new($false)
    [System.IO.File]::WriteAllText($Path, $Text, $enc)
}

function Read-LfText {
    param([string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
        throw "$Path starts with a UTF-8 BOM; committed text must be BOM-less"
    }
    $strict = [System.Text.UTF8Encoding]::new($false, $true)
    try { $text = $strict.GetString($bytes) }
    catch { throw "$Path is not valid UTF-8" }
    if ($text.Contains("`r")) { throw "$Path contains CR bytes; committed text must be LF-only" }
    return $text
}

function Get-RepoRootArg { return $Root }

function Get-GitValue {
    param([string[]]$GitArgs)
    $lines = @(& git -C $Root @GitArgs 2>$null)
    if ($LASTEXITCODE -ne 0) { return '' }
    return (($lines | Where-Object { $null -ne $_ }) -join "`n").Trim()
}

function Get-TrackedCorpusFiles {
    $raw = @(& git -C $Root ls-files -- '*.ql' '*.qi')
    if ($LASTEXITCODE -ne 0) { throw "git ls-files failed in $Root" }
    $list = New-Object System.Collections.Generic.List[string]
    foreach ($p in $raw) {
        $s = [string]$p
        if ([string]::IsNullOrWhiteSpace($s)) { continue }
        $list.Add($s)
    }
    return , $list
}

function Get-TierForPath {
    param([string]$Path)
    if ($Path -match '^selfhost/frontend/') { return 'T0' }
    if ($Path -match '^fixtures/parser/(pass|fail)/') { return 'T0' }
    if ($Path -match '^tests/ui/') { return 'T1' }
    if ($Path -match '^(fixtures/codegen/(pass|affine_reject|bare)/|tests/codegen/fail/|fixtures/fmt/)') { return 'T2' }
    if ($Path -match '^(stdlib/packages/|stdlib/examples/|examples/|tests/ffi/)') { return 'T3' }
    if ($Path -match '^ramdon_tests/') { return 'T4' }
    if ($Path.EndsWith('.qi')) { return 'T3' }
    return ''
}

function Get-ModeForPath {
    param([string]$Path)
    if ($Path.EndsWith('.qi')) { return 'interface' }
    return 'source'
}

function Read-KnownExemptions {
    # Parses tools/frontend-diff-known.txt (plan section 4.5). The table is the
    # only allowed exception channel; lead approves entries, the harness only
    # validates shape and consumes them. Must be empty when B1 closes.
    param([string]$Path, [hashtable]$CorpusSet)
    $issues = New-Object System.Collections.Generic.List[string]
    $entries = @{}
    $count = 0
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return [pscustomobject]@{ Present = $false; Issues = $issues; Entries = $entries; Count = 0; Sha256 = '' }
    }
    $sha = Get-Sha256ForFile $Path
    try { $text = Read-LfText -Path $Path }
    catch {
        $issues.Add("known-diff read error: $($_.Exception.Message)")
        return [pscustomobject]@{ Present = $true; Issues = $issues; Entries = $entries; Count = 0; Sha256 = $sha }
    }
    $lineNo = 0
    foreach ($line in ($text -split "`n")) {
        if ($line -eq '') { continue }
        if ($line.StartsWith('#')) { continue }
        $lineNo++
        $parts = @($line -split '\|' | ForEach-Object { $_.Trim() })
        if ($parts.Count -ne 5) {
            $issues.Add("known line $lineNo must be 'path | stage | sha256 | reason | approver': $line")
            continue
        }
        $rel = $parts[0]
        $entryStage = $parts[1]
        $hash = $parts[2]
        $reason = $parts[3]
        $approver = $parts[4]
        if ($StageOrder -notcontains $entryStage) { $issues.Add("known line $lineNo has invalid stage '$entryStage'") }
        if ($hash -notmatch '^[0-9a-f]{64}$') { $issues.Add("known line $lineNo has invalid sha256: $hash") }
        if (-not $reason) { $issues.Add("known line $lineNo has an empty reason") }
        if (-not $approver) { $issues.Add("known line $lineNo has an empty approver") }
        if (-not $CorpusSet.ContainsKey($rel)) { $issues.Add("known line $lineNo references a path outside the frozen corpus: $rel") }
        $key = $rel + '|' + $entryStage
        if ($entries.ContainsKey($key)) { $issues.Add("known line $lineNo duplicates an earlier path+stage entry: $rel [$entryStage]") }
        $entries[$key] = [pscustomobject]@{ Path = $rel; Stage = $entryStage; Sha256 = $hash; Reason = $reason; Approver = $approver }
        $count++
    }
    return [pscustomobject]@{ Present = $true; Issues = $issues; Entries = $entries; Count = $count; Sha256 = $sha }
}

function Get-Sha256ForFile {
    param([string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-TextSha256 {
    param([string]$Text)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($Text)
        return (($sha.ComputeHash($bytes) | ForEach-Object { $_.ToString('x2') }) -join '')
    }
    finally { $sha.Dispose() }
}

function New-CorpusContent {
    # Canonical corpus/lock generation. Fully measured from git; no hand-written
    # counts or paths. This is the only writer of the two frozen files.
    $tracked = Get-TrackedCorpusFiles
    if ($tracked.Count -eq 0) { throw "git ls-files returned no .ql/.qi files" }

    $seen = @{}
    foreach ($p in $tracked) {
        if ($seen.ContainsKey($p)) { throw "duplicate tracked path: $p" }
        $seen[$p] = $true
        if ($p -match '\\' -or $p.StartsWith('/') -or $p -match '(^|/)\.\.(/|$)') {
            throw "refusing suspicious corpus path: $p"
        }
        $tier = Get-TierForPath $p
        if (-not $tier) { throw "unclassified tracked corpus file (extend Get-TierForPath): $p" }
    }

    $corpusLines = New-Object System.Collections.Generic.List[string]
    foreach ($t in $TierOrder) {
        $inTier = New-Object System.Collections.Generic.List[string]
        foreach ($p in $tracked) { if ((Get-TierForPath $p) -eq $t) { $inTier.Add($p) } }
        $arr = [string[]]$inTier.ToArray()
        [Array]::Sort($arr, [StringComparer]::Ordinal)
        foreach ($p in $arr) { $corpusLines.Add("$t`t$p") }
    }

    $allArr = [string[]]$tracked.ToArray()
    [Array]::Sort($allArr, [StringComparer]::Ordinal)
    $lockLines = New-Object System.Collections.Generic.List[string]
    foreach ($p in $allArr) {
        $full = Join-Path $Root ($p -replace '/', '\')
        if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { throw "tracked file is missing in worktree: $p" }
        $sha = Get-Sha256ForFile $full
        $lockLines.Add("$sha  $p")
    }

    return [pscustomobject]@{
        CorpusText  = (($corpusLines -join "`n") + "`n")
        LockText    = (($lockLines -join "`n") + "`n")
        CorpusLines = $corpusLines.Count
        LockLines   = $lockLines.Count
        Tracked     = $tracked
    }
}

function Write-CorpusFiles {
    param([string]$CorpusText, [string]$LockText)
    Write-LfText -Path $CorpusPath -Text $CorpusText
    Write-LfText -Path $LockPath -Text $LockText
}

function Get-FirstIssueList {
    param($Issues, [int]$Max = 20)
    return @($Issues | Select-Object -First $Max)
}

function Test-CorpusIntegrity {
    # Read-only validation used by both -CheckOnly and the start of a real run.
    $issues = New-Object System.Collections.Generic.List[string]
    $stats = [ordered]@{
        corpusPath = $CorpusRel
        lockPath = $LockRel
        corpusSha256 = ''
        lockSha256 = ''
        lines = 0
        ql = 0
        qi = 0
        tierCounts = [ordered]@{}
        coverageTracked = 0
        coverageMissing = 0
        coverageExtra = 0
        hashMismatch = 0
        tierMismatch = 0
        knownPath = $KnownRel
        knownPresent = $false
        knownEntries = 0
        knownSha256 = ''
        knownMap = @{}
    }

    if (-not (Test-Path -LiteralPath $CorpusPath -PathType Leaf)) {
        $issues.Add("missing corpus file: $CorpusRel (run with -Update -ConfirmUpdate to regenerate)")
        return [pscustomobject]@{ Ok = $false; Issues = $issues; Stats = $stats; Rows = @() }
    }
    if (-not (Test-Path -LiteralPath $LockPath -PathType Leaf)) {
        $issues.Add("missing lock file: $LockRel (run with -Update -ConfirmUpdate to regenerate)")
        return [pscustomobject]@{ Ok = $false; Issues = $issues; Stats = $stats; Rows = @() }
    }

    $stats.corpusSha256 = Get-Sha256ForFile $CorpusPath
    $stats.lockSha256 = Get-Sha256ForFile $LockPath

    try { $corpusText = Read-LfText -Path $CorpusPath }
    catch { $issues.Add("corpus read error: $($_.Exception.Message)"); return [pscustomobject]@{ Ok = $false; Issues = $issues; Stats = $stats; Rows = @() } }
    if (-not $corpusText.EndsWith("`n")) { $issues.Add('corpus file does not end with exactly one LF') }
    if ($corpusText.Contains("`n`n")) { $issues.Add('corpus file contains blank lines') }

    $rows = New-Object System.Collections.Generic.List[object]
    $paths = New-Object System.Collections.Generic.List[string]
    $seen = @{}
    $lineNo = 0
    foreach ($line in ($corpusText -split "`n")) {
        if ($line -eq '') { continue }
        $lineNo++
        if ($line -notmatch '^(T[0-4])\t([^\t]+)$') {
            $issues.Add("corpus line $lineNo is not <tier><TAB><path>: $line")
            continue
        }
        $tier = $Matches[1]
        $rel = $Matches[2]
        if ($seen.ContainsKey($rel)) { $issues.Add("duplicate corpus path: $rel") }
        $seen[$rel] = $true
        if ($rel -match '\\' -or $rel.StartsWith('/') -or $rel -match '(^|/)\.\.(/|$)') {
            $issues.Add("corpus line $lineNo has a non-canonical path: $rel")
        }
        if (-not ($rel.EndsWith('.ql') -or $rel.EndsWith('.qi'))) {
            $issues.Add("corpus line $lineNo is not a .ql/.qi file: $rel")
        }
        $full = Join-Path $Root ($rel -replace '/', '\')
        if (-not (Test-Path -LiteralPath $full -PathType Leaf)) {
            $issues.Add("corpus path does not exist in worktree: $rel")
        }
        $expectedTier = Get-TierForPath $rel
        if (-not $expectedTier) { $issues.Add("corpus path has no tier rule: $rel") }
        elseif ($expectedTier -ne $tier) { $issues.Add("tier mismatch for $rel : listed=$tier expected=$expectedTier") }
        $rows.Add([pscustomobject]@{ Tier = $tier; Path = $rel })
        $paths.Add($rel)
    }
    $stats.lines = $rows.Count
    foreach ($t in $TierOrder) {
        $n = 0
        $nq = 0
        foreach ($r in $rows) {
            if ($r.Tier -eq $t) {
                $n++
                if ($r.Path.EndsWith('.qi')) { $nq++ }
            }
        }
        $stats.tierCounts[$t] = [pscustomobject]@{ total = $n; ql = ($n - $nq); qi = $nq }
    }
    foreach ($r in $rows) { if ($r.Path.EndsWith('.qi')) { $stats.qi++ } else { $stats.ql++ } }

    # Canonical ordering: tier order, then ordinal path within the tier; and tier
    # groups must be contiguous (no T2 row after a T3 row).
    $expectedOrder = New-Object System.Collections.Generic.List[string]
    foreach ($t in $TierOrder) {
        $inTier = New-Object System.Collections.Generic.List[string]
        foreach ($r in $rows) { if ($r.Tier -eq $t) { $inTier.Add($r.Path) } }
        $arr = [string[]]$inTier.ToArray()
        [Array]::Sort($arr, [StringComparer]::Ordinal)
        foreach ($p in $arr) { $expectedOrder.Add($p) }
    }
    $actual = [string[]]$paths.ToArray()
    $expected = [string[]]$expectedOrder.ToArray()
    $sameOrder = $true
    if ($actual.Length -ne $expected.Length) { $sameOrder = $false }
    else {
        for ($i = 0; $i -lt $actual.Length; $i++) {
            if ([StringComparer]::Ordinal.Compare($actual[$i], $expected[$i]) -ne 0) { $sameOrder = $false; break }
        }
    }
    if (-not $sameOrder) { $issues.Add('corpus ordering is not canonical (tier order, then ordinal path)') }

    # Coverage: corpus must equal the tracked .ql/.qi set exactly.
    try { $tracked = Get-TrackedCorpusFiles }
    catch { $tracked = $null; $issues.Add("coverage check failed: $($_.Exception.Message)") }
    if ($null -ne $tracked) {
        $stats.coverageTracked = $tracked.Count
        $corpusSet = @{}
        foreach ($p in $paths) { $corpusSet[$p] = $true }
        $trackedSet = @{}
        foreach ($p in $tracked) { $trackedSet[$p] = $true }
        foreach ($p in $tracked) {
            if (-not $corpusSet.ContainsKey($p)) { $stats.coverageMissing++; $issues.Add("tracked file missing from corpus: $p") }
        }
        foreach ($p in $paths) {
            if (-not $trackedSet.ContainsKey($p)) { $stats.coverageExtra++; $issues.Add("corpus path is not tracked by git: $p") }
        }
    }

    # Lock: canonical path set, canonical ordering, sha256 match.
    try { $lockText = Read-LfText -Path $LockPath }
    catch { $issues.Add("lock read error: $($_.Exception.Message)"); return [pscustomobject]@{ Ok = $false; Issues = $issues; Stats = $stats; Rows = $rows } }
    if (-not $lockText.EndsWith("`n")) { $issues.Add('lock file does not end with exactly one LF') }
    $lockMap = @{}
    $lockOrder = New-Object System.Collections.Generic.List[string]
    $lockLineNo = 0
    foreach ($line in ($lockText -split "`n")) {
        if ($line -eq '') { continue }
        $lockLineNo++
        if ($line -notmatch '^([0-9a-f]{64})  (.+)$') {
            $issues.Add("lock line $lockLineNo is not `<sha256>  <path>`: $line")
            continue
        }
        $sha = $Matches[1]
        $rel = $Matches[2]
        if ($lockMap.ContainsKey($rel)) { $issues.Add("duplicate lock path: $rel") }
        $lockMap[$rel] = $sha
        $lockOrder.Add($rel)
    }
    $lockArr = [string[]]$lockOrder.ToArray()
    $sortedLock = [string[]]$lockArr.Clone()
    [Array]::Sort($sortedLock, [StringComparer]::Ordinal)
    $lockSorted = $true
    for ($i = 0; $i -lt $lockArr.Length; $i++) {
        if ([StringComparer]::Ordinal.Compare($lockArr[$i], $sortedLock[$i]) -ne 0) { $lockSorted = $false; break }
    }
    if (-not $lockSorted) { $issues.Add('lock ordering is not canonical (ordinal path order)') }
    if ($lockArr.Length -ne $paths.Count) {
        $issues.Add("lock entry count ($($lockArr.Length)) differs from corpus line count ($($paths.Count))")
    }
    foreach ($rel in $paths) {
        if (-not $lockMap.ContainsKey($rel)) { $issues.Add("lock is missing corpus path: $rel"); continue }
        $full = Join-Path $Root ($rel -replace '/', '\')
        if (Test-Path -LiteralPath $full -PathType Leaf) {
            $actualSha = Get-Sha256ForFile $full
            if ($actualSha -ne $lockMap[$rel]) {
                $stats.hashMismatch++
                $issues.Add("sha256 drift: $rel (lock=$($lockMap[$rel]) actual=$actualSha)")
            }
        }
    }
    foreach ($rel in $lockOrder) {
        if (-not $seen.ContainsKey($rel)) { $issues.Add("lock has a path that is not in the corpus: $rel") }
    }

    # Known-diff exemption table (plan section 4.5). Optional: absent means no
    # exemptions. When present it must be well formed and reference the frozen
    # corpus. B1 must close with an empty table.
    $known = Read-KnownExemptions -Path $KnownPath -CorpusSet $seen
    $stats.knownPresent = $known.Present
    $stats.knownEntries = $known.Count
    $stats.knownSha256 = $known.Sha256
    $stats.knownMap = $known.Entries
    foreach ($issue in $known.Issues) { $issues.Add($issue) }

    return [pscustomobject]@{
        Ok     = ($issues.Count -eq 0)
        Issues = $issues
        Stats  = $stats
        Rows   = $rows
    }
}

function Format-CorpusStats {
    param($Stats)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add("corpus: $($Stats.corpusPath)  sha256=$($Stats.corpusSha256)")
    $lines.Add("lock:   $($Stats.lockPath)  sha256=$($Stats.lockSha256)")
    $lines.Add("entries: $($Stats.lines)  (ql=$($Stats.ql), qi=$($Stats.qi))  tracked=$($Stats.coverageTracked)")
    foreach ($t in $TierOrder) {
        $c = $Stats.tierCounts[$t]
        if ($null -eq $c) { $c = [pscustomobject]@{ total = 0; ql = 0; qi = 0 } }
        $lines.Add("  $t  total=$($c.total)  ql=$($c.ql)  qi=$($c.qi)")
    }
    $lines.Add("coverage: missing=$($Stats.coverageMissing) extra=$($Stats.coverageExtra) hash-mismatch=$($Stats.hashMismatch)")
    $knownText = 'absent (no exemptions)'
    if ($Stats.knownPresent) { $knownText = "$($Stats.knownEntries) entries (B1 must close empty)" }
    $lines.Add("known-diff table: $($Stats.knownPath)  $knownText")
    return $lines
}

function Resolve-OracleCommand {
    $defaultExe = Join-Path $Root 'target/debug/ql-frontend-oracle.exe'
    $mode = $OracleMode
    if ($OracleExe) { $mode = 'exe' }
    $exe = $OracleExe
    if (-not $exe) { $exe = $defaultExe }
    if ($mode -eq 'auto') {
        if (Test-Path -LiteralPath $exe -PathType Leaf) { $mode = 'exe' } else { $mode = 'cargo' }
    }
    if ($mode -eq 'exe') {
        if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
            throw "oracle executable not found: $exe (S0 output; or pass -OracleMode cargo)"
        }
        return [pscustomobject]@{ Mode = 'exe'; Exe = (Resolve-Path -LiteralPath $exe).Path; Prefix = @(); Sha256 = (Get-Sha256ForFile $exe) }
    }
    $cargo = 'cargo'
    $cmd = Get-Command -Name cargo -ErrorAction SilentlyContinue
    if ($null -eq $cmd) { throw "cargo not found on PATH (needed for -OracleMode cargo)" }
    return [pscustomobject]@{ Mode = 'cargo'; Exe = $cargo; Prefix = @('run', '--quiet', '-p', 'ql-frontend-oracle', '--'); Sha256 = '' }
}

function Resolve-QlfCommand {
    $exe = $QlfExe
    if (-not $exe) { $exe = Join-Path $Root 'target/ql/release/selfhost/frontend/qlf.exe' }
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw "qlang frontend executable not found: $exe (S2 decides the final path; pass -QlfExe <path>)"
    }
    return [pscustomobject]@{ Exe = (Resolve-Path -LiteralPath $exe).Path; Sha256 = (Get-Sha256ForFile $exe) }
}

function Write-Banner {
    param([string]$Text)
    Write-Host ''
    Write-Host "== $Text =="
}

# ---------------------------------------------------------------------------
# Worker script (executed in runspaces). Kept as a here-string so the file is a
# single artifact; the #region markers let the parse-only self-check compile it
# separately. No execution happens during that self-check.
# ---------------------------------------------------------------------------

$WorkerScript = @'
#region FRONTEND-DIFF-WORKER
param(
    [string]$Root,
    [string]$RelPath,
    [string]$Tier,
    [string]$Stage,
    [string]$Mode,
    [string]$OracleMode,
    [string]$OracleExe,
    [string[]]$OraclePrefix = @(),
    [string[]]$OracleExtraArgs = @(),
    [string]$QlfExe,
    [string[]]$QlfExtraArgs = @(),
    [int]$TimeoutMs = 60000,
    [string]$WorkRoot,
    [int]$Repeat = 1,
    [string]$WorkingDir
)

function Invoke-ToolProcess {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [int]$TimeoutMs,
        [string]$WorkingDir
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    $psi.WorkingDirectory = $WorkingDir
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    foreach ($a in $ArgList) { [void]$psi.ArgumentList.Add([string]$a) }
    $p = [System.Diagnostics.Process]::new()
    $p.StartInfo = $psi
    $null = $p.Start()
    $outTask = $p.StandardOutput.ReadToEndAsync()
    $errTask = $p.StandardError.ReadToEndAsync()
    $timedOut = $false
    if (-not $p.WaitForExit($TimeoutMs)) {
        $timedOut = $true
        try { $p.Kill($true) } catch { }
        try { $null = $p.WaitForExit(5000) } catch { }
    }
    $stdout = ''
    $stderr = ''
    try { $stdout = $outTask.GetAwaiter().GetResult() } catch { }
    try { $stderr = $errTask.GetAwaiter().GetResult() } catch { }
    $exitCode = -1
    if (-not $timedOut) {
        try { $exitCode = $p.ExitCode } catch { $exitCode = -1 }
    }
    $p.Dispose()
    return [pscustomobject]@{ ExitCode = $exitCode; TimedOut = $timedOut; Stdout = $stdout; Stderr = $stderr }
}

function Get-DumpFiles {
    param([string]$Dir)
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) { return @() }
    return @(Get-ChildItem -LiteralPath $Dir -Recurse -File -Filter '*.qlfe' -ErrorAction SilentlyContinue | Sort-Object FullName)
}

function Get-FormatIssues {
    param([byte[]]$Bytes)
    $issues = New-Object System.Collections.Generic.List[string]
    if ($null -eq $Bytes -or $Bytes.Length -eq 0) { $issues.Add('empty-dump'); return @($issues) }
    if ($Bytes.Length -ge 3 -and $Bytes[0] -eq 0xEF -and $Bytes[1] -eq 0xBB -and $Bytes[2] -eq 0xBF) { $issues.Add('utf8-bom') }
    for ($i = 0; $i -lt $Bytes.Length; $i++) {
        $v = [int]$Bytes[$i]
        if ($v -eq 0x0D) { $issues.Add('cr-byte'); break }
        if ($v -eq 0x0A) { continue }
        if ($v -lt 0x20 -or $v -gt 0x7E) { $issues.Add("non-ascii-or-control-byte@$i"); break }
    }
    if ($Bytes[$Bytes.Length - 1] -ne 0x0A) { $issues.Add('missing-trailing-lf') }
    return @($issues)
}

function Get-FirstDiffOffset {
    param([byte[]]$Left, [byte[]]$Right)
    $n = [Math]::Min($Left.Length, $Right.Length)
    for ($i = 0; $i -lt $n; $i++) { if ($Left[$i] -ne $Right[$i]) { return $i } }
    if ($Left.Length -ne $Right.Length) { return $n }
    return -1
}

function Get-LineForOffset {
    param([byte[]]$Bytes, [int]$Offset)
    if ($null -eq $Bytes -or $Bytes.Length -eq 0) { return 1 }
    $end = [Math]::Min($Offset, $Bytes.Length)
    $line = 1
    for ($i = 0; $i -lt $end; $i++) { if ($Bytes[$i] -eq 0x0A) { $line++ } }
    return $line
}

function Invoke-DumpSide {
    param(
        [string]$Label,
        [string]$ToolExe,
        [string[]]$ToolPrefix,
        [string[]]$ExtraArgs,
        [string]$BaseDir
    )
    $hashes = New-Object System.Collections.Generic.List[string]
    $firstBytes = $null
    $firstExit = $null
    for ($i = 1; $i -le $Repeat; $i++) {
        $outDir = Join-Path $BaseDir ("run{0}" -f $i)
        if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
        $null = New-Item -ItemType Directory -Force -Path $outDir
        $toolArgs = @('--stage', $Stage, '--out', $outDir)
        if ($ExtraArgs.Count -gt 0) { $toolArgs += $ExtraArgs }
        $toolArgs += $fileFull
        $procArgs = @()
        if ($ToolPrefix.Count -gt 0) { $procArgs += $ToolPrefix }
        $procArgs += $toolArgs
        $r = Invoke-ToolProcess -FilePath $ToolExe -ArgList $procArgs -TimeoutMs $TimeoutMs -WorkingDir $WorkingDir
        if ($null -eq $firstExit) { $firstExit = $r.ExitCode }
        if ($r.TimedOut) {
            return [pscustomobject]@{ Ok = $false; Reason = ("timeout after {0} ms" -f $TimeoutMs); ExitCode = -1; Stderr = $r.Stderr; Sha = ''; Bytes = $null; Hashes = @() }
        }
        if ($r.ExitCode -ne 0) {
            $head = ''
            if ($r.Stderr) {
                $head = $r.Stderr.Trim()
                if ($head.Length -gt 400) { $head = $head.Substring(0, 400) }
            }
            return [pscustomobject]@{ Ok = $false; Reason = ("exit code {0}: {1}" -f $r.ExitCode, $head); ExitCode = $r.ExitCode; Stderr = $r.Stderr; Sha = ''; Bytes = $null; Hashes = @() }
        }
        $found = @(Get-DumpFiles -Dir $outDir)
        if ($found.Count -ne 1) {
            return [pscustomobject]@{ Ok = $false; Reason = ("expected exactly one *.qlfe in --out dir, found {0}" -f $found.Count); ExitCode = $r.ExitCode; Stderr = $r.Stderr; Sha = ''; Bytes = $null; Hashes = @() }
        }
        $dumpPath = $found[0].FullName
        $bytes = [System.IO.File]::ReadAllBytes($dumpPath)
        $sha = (Get-FileHash -LiteralPath $dumpPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $hashes.Add($sha)
        if ($null -eq $firstBytes) { $firstBytes = $bytes }
    }
    $distinct = @($hashes | Select-Object -Unique)
    if ($distinct.Count -gt 1) {
        return [pscustomobject]@{ Ok = $false; Reason = ("nondeterministic output across {0} runs: {1}" -f $Repeat, ($distinct -join ',')); ExitCode = $firstExit; Stderr = ''; Sha = ''; Bytes = $null; Hashes = $hashes }
    }
    return [pscustomobject]@{ Ok = $true; Reason = ''; ExitCode = $firstExit; Stderr = ''; Sha = $hashes[0]; Bytes = $firstBytes; Hashes = $hashes }
}

$sw = [System.Diagnostics.Stopwatch]::StartNew()
$item = [ordered]@{
    file            = $RelPath
    tier            = $Tier
    stage           = $Stage
    mode            = $Mode
    status          = 'error'
    side            = ''
    reason          = ''
    firstDiffOffset = -1
    firstDiffLine   = 0
    oracleSha       = ''
    qlangSha        = ''
    oracleBytes     = 0
    qlangBytes      = 0
    oracleExit      = $null
    qlangExit       = $null
    formatIssues    = @()
    elapsedMs       = 0
}

try {
    $fileFull = Join-Path $Root ($RelPath -replace '/', '\')
    if (-not (Test-Path -LiteralPath $fileFull -PathType Leaf)) { throw "corpus file not found: $RelPath" }
    $idSource = $RelPath + '|' + $Stage
    $idSha = [System.Security.Cryptography.SHA256]::Create()
    try { $idBytes = $idSha.ComputeHash([System.Text.Encoding]::UTF8.GetBytes($idSource)) } finally { $idSha.Dispose() }
    $workId = (($idBytes[0..7] | ForEach-Object { $_.ToString('x2') }) -join '')

    $oracleTool = $OracleExe
    $oraclePrefix = @()
    if ($OracleMode -eq 'cargo') {
        $oracleTool = 'cargo'
        $oraclePrefix = @('run', '--quiet', '-p', 'ql-frontend-oracle', '--')
    }
    else { $oraclePrefix = @($OraclePrefix) }

    $oracle = Invoke-DumpSide -Label 'oracle' -ToolExe $oracleTool -ToolPrefix $oraclePrefix -ExtraArgs $OracleExtraArgs -BaseDir (Join-Path (Join-Path $WorkRoot ('o_' + $Stage)) $workId)
    $item.oracleExit = $oracle.ExitCode
    if (-not $oracle.Ok) {
        $item.status = 'error'
        $item.side = 'oracle'
        $item.reason = $oracle.Reason
        if ($oracle.Stderr) {
            $head = $oracle.Stderr.Trim()
            if ($head.Length -gt 400) { $head = $head.Substring(0, 400) }
            $item.reason = $item.reason + ' | stderr: ' + $head
        }
        $item.elapsedMs = [int]$sw.ElapsedMilliseconds
        return [pscustomobject]$item
    }

    $qlang = Invoke-DumpSide -Label 'qlang' -ToolExe $QlfExe -ToolPrefix @() -ExtraArgs $QlfExtraArgs -BaseDir (Join-Path (Join-Path $WorkRoot ('q_' + $Stage)) $workId)
    $item.qlangExit = $qlang.ExitCode
    if (-not $qlang.Ok) {
        $item.status = 'error'
        $item.side = 'qlang'
        $item.reason = $qlang.Reason
        if ($qlang.Stderr) {
            $head = $qlang.Stderr.Trim()
            if ($head.Length -gt 400) { $head = $head.Substring(0, 400) }
            $item.reason = $item.reason + ' | stderr: ' + $head
        }
        $item.elapsedMs = [int]$sw.ElapsedMilliseconds
        return [pscustomobject]$item
    }

    $item.oracleSha = $oracle.Sha
    $item.qlangSha = $qlang.Sha
    $item.oracleBytes = $oracle.Bytes.Length
    $item.qlangBytes = $qlang.Bytes.Length
    $fmt = New-Object System.Collections.Generic.List[string]
    foreach ($f in (Get-FormatIssues -Bytes $oracle.Bytes)) { $fmt.Add("oracle:$f") }
    foreach ($f in (Get-FormatIssues -Bytes $qlang.Bytes)) { $fmt.Add("qlang:$f") }
    $item.formatIssues = @($fmt)

    $off = Get-FirstDiffOffset -Left $oracle.Bytes -Right $qlang.Bytes
    if ($off -lt 0) {
        $item.status = 'pass'
    }
    else {
        $item.status = 'diff'
        $item.firstDiffOffset = $off
        $item.firstDiffLine = Get-LineForOffset -Bytes $oracle.Bytes -Offset $off
        $item.reason = ("byte {0} differs (oracle {1} bytes, qlang {2} bytes)" -f $off, $oracle.Bytes.Length, $qlang.Bytes.Length)
    }
}
catch {
    $item.status = 'error'
    $item.side = 'harness'
    $item.reason = $_.Exception.Message
}

$item.elapsedMs = [int]$sw.ElapsedMilliseconds
return [pscustomobject]$item
#endregion FRONTEND-DIFF-WORKER
'@

# ---------------------------------------------------------------------------
# Mode dispatch: -Update, -CheckOnly, then the differential run.
# ---------------------------------------------------------------------------

if ($Update -and $CheckOnly) {
    Write-Host 'ERROR: -Update and -CheckOnly are mutually exclusive.' -ForegroundColor Red
    exit 2
}

if ($Update) {
    if (-not $ConfirmUpdate) {
        Write-Host 'ERROR: -Update rewrites the frozen corpus and lock.' -ForegroundColor Red
        Write-Host '       Re-run with -ConfirmUpdate after lead approval (plan section 4.5).' -ForegroundColor Red
        exit 2
    }
    Write-Banner 'update corpus + lock'
    $gen = New-CorpusContent
    Write-CorpusFiles -CorpusText $gen.CorpusText -LockText $gen.LockText
    Write-Host "rewrote $CorpusRel ($($gen.CorpusLines) lines) and $LockRel ($($gen.LockLines) entries)"
    $check = Test-CorpusIntegrity
    foreach ($line in (Format-CorpusStats -Stats $check.Stats)) { Write-Host $line }
    if (-not $check.Ok) {
        foreach ($issue in (Get-FirstIssueList -Issues $check.Issues -Max 20)) { Write-Host "issue: $issue" -ForegroundColor Red }
        exit 2
    }
    exit 0
}

$integrity = Test-CorpusIntegrity
if ($CheckOnly) {
    Write-Banner 'checkonly'
    Write-Host "repo root: $Root"
    Write-Host "git: $(Get-GitValue @('rev-parse','--short','HEAD')) ($(Get-GitValue @('rev-parse','--abbrev-ref','HEAD')))"
    if ($Tier -eq 'T5' -or $Stage -eq 'all') { Write-Host "note: -Tier/-Stage are ignored by -CheckOnly; validating the whole frozen corpus" }
    Write-Host "measurement command: git ls-files -- '*.ql' '*.qi'"
    foreach ($line in (Format-CorpusStats -Stats $integrity.Stats)) { Write-Host $line }
    $toolsOk = $true
    if ($RequireTools) {
        try {
            $oc = Resolve-OracleCommand
            Write-Host "oracle: mode=$($oc.Mode) exe=$($oc.Exe) sha256=$($oc.Sha256)"
        }
        catch { $toolsOk = $false; Write-Host "oracle: MISSING ($($_.Exception.Message))" -ForegroundColor Red }
        try {
            $qc = Resolve-QlfCommand
            Write-Host "qlf: exe=$($qc.Exe) sha256=$($qc.Sha256)"
        }
        catch { $toolsOk = $false; Write-Host "qlf: MISSING ($($_.Exception.Message))" -ForegroundColor Red }
    }
    else {
        Write-Host 'tools: not probed (S0 oracle / S2 qlf pending; pass -RequireTools to require them)'
    }
    if ($integrity.Ok -and $toolsOk) {
        Write-Host 'integrity: OK (corpus, lock, coverage, tier rules, ordering, sha256)' -ForegroundColor Green
        Write-Host 'checkonly: PASS'
        exit 0
    }
    if (-not $integrity.Ok) {
        Write-Host "integrity: FAILED with $($integrity.Issues.Count) issue(s)" -ForegroundColor Red
        foreach ($issue in (Get-FirstIssueList -Issues $integrity.Issues -Max 30)) { Write-Host "issue: $issue" -ForegroundColor Red }
    }
    if (-not $toolsOk) { Write-Host 'tools: FAILED (-RequireTools was set)' -ForegroundColor Red }
    Write-Host 'checkonly: FAIL'
    exit 2
}

if (-not $integrity.Ok) {
    Write-Host 'ERROR: corpus/lock integrity check failed; refusing to run the diff.' -ForegroundColor Red
    foreach ($issue in (Get-FirstIssueList -Issues $integrity.Issues -Max 20)) { Write-Host "issue: $issue" -ForegroundColor Red }
    Write-Host 'hint: run -CheckOnly to inspect, or -Update -ConfirmUpdate after an approved corpus change.'
    exit 2
}

if ($Tier -eq 'T5') {
    Write-Host 'ERROR: T5 (inline r#"..."# snippets) is optional in plan section 4.4 and has no frozen corpus entries.' -ForegroundColor Red
    exit 2
}

if ($Repeat -lt 1) {
    Write-Host 'ERROR: -Repeat must be >= 1.' -ForegroundColor Red
    exit 2
}
if ($TimeoutSec -lt 1) {
    Write-Host 'ERROR: -TimeoutSec must be >= 1.' -ForegroundColor Red
    exit 2
}

$tiers = if ($Tier -eq 'all') { @($TierOrder) } else { @($Tier) }
$stages = if ($Stage -eq 'all') { @($StageOrder) } else { @($Stage) }

$selected = New-Object System.Collections.Generic.List[object]
foreach ($row in $integrity.Rows) {
    if ($tiers -notcontains $row.Tier) { continue }
    if (-not ($row.Path -like $Filter)) { continue }
    foreach ($st in $stages) {
        $selected.Add([pscustomobject]@{ RelPath = $row.Path; Tier = $row.Tier; Stage = $st; Mode = (Get-ModeForPath $row.Path) })
    }
}
if ($selected.Count -eq 0) {
    Write-Host "ERROR: no corpus entries selected (tier=$Tier stage=$Stage filter='$Filter')." -ForegroundColor Red
    exit 2
}

# Resolve executables before touching the work directory.
$oracleCmd = $null
try { $oracleCmd = Resolve-OracleCommand }
catch {
    Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
    exit 2
}
if ($oracleCmd.Mode -eq 'cargo') { $Jobs = 1 }

$qlfCmd = $null
try { $qlfCmd = Resolve-QlfCommand }
catch {
    Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
    exit 2
}

$maxJobs = $Jobs
if ($maxJobs -le 0) { $maxJobs = [Math]::Min(8, [Environment]::ProcessorCount) }
if ($maxJobs -lt 1) { $maxJobs = 1 }

if ($oracleCmd.Mode -eq 'cargo') {
    Write-Host 'note: cargo oracle mode forces -Jobs 1 (cargo owns the build lock).'
}

if (Test-Path -LiteralPath $WorkRoot) { Remove-Item -LiteralPath $WorkRoot -Recurse -Force }
$null = New-Item -ItemType Directory -Force -Path $WorkRoot
$null = New-Item -ItemType Directory -Force -Path $OutRoot

Write-Banner 'frontend byte-diff'
Write-Host "repo root : $Root"
Write-Host "git       : $(Get-GitValue @('rev-parse','--short','HEAD')) ($(Get-GitValue @('rev-parse','--abbrev-ref','HEAD')))"
Write-Host "corpus    : $($integrity.Stats.lines) entries (T0..T4), sha256=$($integrity.Stats.corpusSha256)"
Write-Host "selection : tier=$Tier stage=$Stage filter='$Filter' items=$($selected.Count)"
Write-Host "oracle    : mode=$($oracleCmd.Mode) exe=$($oracleCmd.Exe) sha256=$($oracleCmd.Sha256)"
Write-Host "qlf       : exe=$($qlfCmd.Exe) sha256=$($qlfCmd.Sha256)"
Write-Host "workers   : $maxJobs  timeout=$($TimeoutSec)s  repeat=$Repeat  failfast=$([bool]$FailFast)"
Write-Host ''

# ---------------------------------------------------------------------------
# Runspace-pool scheduler with a sliding window (FailFast stops dispatch).
# ---------------------------------------------------------------------------

$timeoutMs = $TimeoutSec * 1000
$queue = New-Object System.Collections.Generic.Queue[object]
foreach ($it in $selected) { $queue.Enqueue($it) }

$pool = [System.Management.Automation.Runspaces.RunspaceFactory]::CreateRunspacePool(1, $maxJobs)
$pool.Open()
$running = New-Object System.Collections.Generic.List[object]
$results = New-Object System.Collections.Generic.List[object]
$failSeen = $false
$aborted = $false
$runSw = [System.Diagnostics.Stopwatch]::StartNew()

try {
    while ($queue.Count -gt 0 -or $running.Count -gt 0) {
        while ($running.Count -lt $maxJobs -and $queue.Count -gt 0 -and -not ($FailFast -and $failSeen)) {
            $it = $queue.Dequeue()
            $ps = [System.Management.Automation.PowerShell]::Create()
            $ps.RunspacePool = $pool
            [void]$ps.AddScript($WorkerScript)
            [void]$ps.AddParameter('Root', $Root)
            [void]$ps.AddParameter('RelPath', $it.RelPath)
            [void]$ps.AddParameter('Tier', $it.Tier)
            [void]$ps.AddParameter('Stage', $it.Stage)
            [void]$ps.AddParameter('Mode', $it.Mode)
            [void]$ps.AddParameter('OracleMode', $oracleCmd.Mode)
            [void]$ps.AddParameter('OracleExe', $oracleCmd.Exe)
            if ($oracleCmd.Prefix.Count -gt 0) { [void]$ps.AddParameter('OraclePrefix', [string[]]$oracleCmd.Prefix) }
            if ($OracleExtraArgs.Count -gt 0) { [void]$ps.AddParameter('OracleExtraArgs', [string[]]$OracleExtraArgs) }
            [void]$ps.AddParameter('QlfExe', $qlfCmd.Exe)
            if ($QlfExtraArgs.Count -gt 0) { [void]$ps.AddParameter('QlfExtraArgs', [string[]]$QlfExtraArgs) }
            [void]$ps.AddParameter('TimeoutMs', $timeoutMs)
            [void]$ps.AddParameter('WorkRoot', $WorkRoot)
            [void]$ps.AddParameter('Repeat', $Repeat)
            [void]$ps.AddParameter('WorkingDir', $Root)
            $handle = $ps.BeginInvoke()
            $running.Add([pscustomobject]@{ PS = $ps; Handle = $handle; Item = $it })
        }

        if ($running.Count -eq 0) { break }

        $madeProgress = $false
        for ($i = $running.Count - 1; $i -ge 0; $i--) {
            $entry = $running[$i]
            if (-not $entry.Handle.IsCompleted) { continue }
            $madeProgress = $true
            $result = $null
            try {
                $output = @($entry.PS.EndInvoke($entry.Handle))
                if ($output.Count -gt 0) { $result = $output[$output.Count - 1] }
            }
            catch {
                $msg = $_.Exception.Message
                $result = [pscustomobject]@{
                    file = $entry.Item.RelPath; tier = $entry.Item.Tier; stage = $entry.Item.Stage; mode = $entry.Item.Mode
                    status = 'error'; side = 'harness'; reason = "worker failed: $msg"; firstDiffOffset = -1; firstDiffLine = 0
                    oracleSha = ''; qlangSha = ''; oracleBytes = 0; qlangBytes = 0; oracleExit = $null; qlangExit = $null
                    formatIssues = @(); elapsedMs = 0
                }
            }
            finally {
                try { $entry.PS.Dispose() } catch { }
            }
            if ($null -eq $result) {
                $result = [pscustomobject]@{
                    file = $entry.Item.RelPath; tier = $entry.Item.Tier; stage = $entry.Item.Stage; mode = $entry.Item.Mode
                    status = 'error'; side = 'harness'; reason = 'worker produced no result'; firstDiffOffset = -1; firstDiffLine = 0
                    oracleSha = ''; qlangSha = ''; oracleBytes = 0; qlangBytes = 0; oracleExit = $null; qlangExit = $null
                    formatIssues = @(); elapsedMs = 0
                }
            }
            $results.Add($result)
            $running.RemoveAt($i)
            if ($result.status -ne 'pass') {
                $failSeen = $true
                Write-Host ("FAIL {0} [{1}] {2}: {3}" -f $result.file, $result.stage, $result.status, $result.reason) -ForegroundColor Red
            }
        }

        if ($FailFast -and $failSeen) {
            foreach ($entry in $running) {
                try { $entry.PS.Stop() } catch { }
                try { $entry.PS.Dispose() } catch { }
            }
            if ($queue.Count -gt 0) { $aborted = $true }
            $running.Clear()
            $queue.Clear()
            break
        }

        if (-not $madeProgress) { Start-Sleep -Milliseconds 25 }
    }
}
finally {
    foreach ($entry in $running) {
        try { $entry.PS.Stop() } catch { }
        try { $entry.PS.Dispose() } catch { }
    }
    try { $pool.Close() } catch { }
    try { $pool.Dispose() } catch { }
}

$runSw.Stop()

# ---------------------------------------------------------------------------
# Aggregate + write reports (LF, no BOM).
# ---------------------------------------------------------------------------

$tierIndex = @{}
for ($i = 0; $i -lt $TierOrder.Count; $i++) { $tierIndex[$TierOrder[$i]] = $i }
$stageIndex = @{}
for ($i = 0; $i -lt $StageOrder.Count; $i++) { $stageIndex[$StageOrder[$i]] = $i }
$sortedResults = @($results | Sort-Object @{ Expression = { $tierIndex[$_.tier] } }, @{ Expression = { $_.file } }, @{ Expression = { $stageIndex[$_.stage] } })

# Consume the lead-approved known-diff table (plan section 4.5). A matching
# path+stage+qlang sha256 becomes 'known' (exempted); a stale sha is a hard error,
# so an exemption can never silently mask a new difference.
$knownMap = $integrity.Stats.knownMap
if ($null -eq $knownMap) { $knownMap = @{} }
foreach ($r in $sortedResults) {
    if ($r.status -ne 'diff') { continue }
    $knownKey = [string]$r.file + '|' + [string]$r.stage
    if (-not $knownMap.ContainsKey($knownKey)) { continue }
    $entry = $knownMap[$knownKey]
    if ($entry.Sha256 -eq [string]$r.qlangSha) {
        $r.status = 'known'
        $r.reason = "known-diff exemption: $($entry.Reason) (approved by $($entry.Approver))"
    }
    else {
        $r.status = 'error'
        $r.side = 'known'
        $r.reason = "known-diff sha drift: table=$($entry.Sha256) qlang=$($r.qlangSha)"
    }
}

$passCount = 0
$diffCount = 0
$errorCount = 0
$knownCount = 0
foreach ($r in $sortedResults) {
    switch ($r.status) {
        'pass' { $passCount++ }
        'diff' { $diffCount++ }
        'known' { $knownCount++ }
        default { $errorCount++ }
    }
}

$byTierStage = New-Object System.Collections.Generic.List[object]
foreach ($t in $tiers) {
    foreach ($st in $stages) {
        $p = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'pass' }).Count
        $d = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'diff' }).Count
        $k = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'known' }).Count
        $e = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -ne 'pass' -and $_.status -ne 'diff' -and $_.status -ne 'known' }).Count
        $byTierStage.Add([pscustomobject]@{ tier = $t; stage = $st; pass = $p; diff = $d; known = $k; error = $e })
    }
}

function ConvertTo-ReportRows {
    param($Items)
    $out = New-Object System.Collections.Generic.List[object]
    foreach ($r in $Items) {
        $row = [ordered]@{
            file      = [string]$r.file
            tier      = [string]$r.tier
            stage     = [string]$r.stage
            mode      = [string]$r.mode
            status    = [string]$r.status
            elapsedMs = [int]$r.elapsedMs
        }
        if ($r.oracleSha) { $row.oracleSha = [string]$r.oracleSha; $row.oracleBytes = [int]$r.oracleBytes }
        if ($r.qlangSha) { $row.qlangSha = [string]$r.qlangSha; $row.qlangBytes = [int]$r.qlangBytes }
        if ($null -ne $r.oracleExit) { $row.oracleExit = [int]$r.oracleExit }
        if ($null -ne $r.qlangExit) { $row.qlangExit = [int]$r.qlangExit }
        if ($r.status -eq 'diff') {
            $row.firstDiffOffset = [int]$r.firstDiffOffset
            $row.firstDiffLine = [int]$r.firstDiffLine
        }
        if ($r.status -eq 'error') {
            $row.side = [string]$r.side
            $row.reason = [string]$r.reason
        }
        if ($null -ne $r.formatIssues -and @($r.formatIssues).Count -gt 0) {
            $row.formatIssues = @($r.formatIssues)
        }
        $out.Add([pscustomobject]$row)
    }
    return $out
}

$resultRows = @(ConvertTo-ReportRows -Items $sortedResults)
$failureRows = @(ConvertTo-ReportRows -Items @($sortedResults | Where-Object { $_.status -ne 'pass' -and $_.status -ne 'known' }))
$knownRows = @(ConvertTo-ReportRows -Items @($sortedResults | Where-Object { $_.status -eq 'known' }))

$gitHead = Get-GitValue @('rev-parse', 'HEAD')
$gitBranch = Get-GitValue @('rev-parse', '--abbrev-ref', 'HEAD')
$generatedAt = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')

$report = [ordered]@{
    schema = 'qlfe-diff-report/1'
    generatedAtUtc = $generatedAt
    repo = [ordered]@{ root = $Root; head = $gitHead; branch = $gitBranch }
    corpus = [ordered]@{
        path = $CorpusRel
        sha256 = $integrity.Stats.corpusSha256
        lines = [int]$integrity.Stats.lines
        ql = [int]$integrity.Stats.ql
        qi = [int]$integrity.Stats.qi
        tierCounts = $integrity.Stats.tierCounts
    }
    lock = [ordered]@{ path = $LockRel; sha256 = $integrity.Stats.lockSha256; entries = [int]$integrity.Stats.lines }
    known = [ordered]@{
        path = $KnownRel
        present = [bool]$integrity.Stats.knownPresent
        entries = [int]$integrity.Stats.knownEntries
        sha256 = $integrity.Stats.knownSha256
        consumed = $knownCount
    }
    selection = [ordered]@{
        tier = $Tier
        stage = $Stage
        stages = @($stages)
        filter = $Filter
        jobs = $maxJobs
        timeoutSec = $TimeoutSec
        repeat = $Repeat
        failFast = [bool]$FailFast
        items = $selected.Count
    }
    oracle = [ordered]@{ mode = $oracleCmd.Mode; exe = $oracleCmd.Exe; sha256 = $oracleCmd.Sha256 }
    qlang = [ordered]@{ exe = $qlfCmd.Exe; sha256 = $qlfCmd.Sha256 }
    summary = [ordered]@{
        items = $sortedResults.Count
        pass = $passCount
        diff = $diffCount
        known = $knownCount
        error = $errorCount
        aborted = $aborted
        elapsedMs = [int]$runSw.ElapsedMilliseconds
    }
    byTierStage = @($byTierStage)
    failures = @($failureRows)
    knownExemptions = @($knownRows)
    results = @($resultRows)
}

$jsonText = ($report | ConvertTo-Json -Depth 8) + "`n"
Write-LfText -Path $ReportJsonPath -Text $jsonText

$md = New-Object System.Collections.Generic.List[string]
$md.Add('# QLFE frontend byte-diff report')
$md.Add('')
$md.Add("- generated: $generatedAt")
$md.Add("- repo: ``$Root`` @ ``$($gitHead.Substring(0, [Math]::Min(12, $gitHead.Length)))`` ($gitBranch)")
$md.Add("- corpus: $($integrity.Stats.lines) entries (ql=$($integrity.Stats.ql), qi=$($integrity.Stats.qi)); sha256 ``$($integrity.Stats.corpusSha256)``")
$md.Add("- lock: $($integrity.Stats.lines) entries; sha256 ``$($integrity.Stats.lockSha256)``")
$md.Add("- selection: tier=$Tier stage=$Stage filter='$Filter' jobs=$maxJobs timeout=${TimeoutSec}s repeat=$Repeat failfast=$([bool]$FailFast)")
$md.Add("- oracle: mode=$($oracleCmd.Mode) exe=$($oracleCmd.Exe) sha256=$($oracleCmd.Sha256)")
$md.Add("- qlf: exe=$($qlfCmd.Exe) sha256=$($qlfCmd.Sha256)")
$md.Add("- known-diff table: ``$KnownRel`` present=$([bool]$integrity.Stats.knownPresent) entries=$($integrity.Stats.knownEntries) consumed=$knownCount")
$md.Add('')
$md.Add('| tier | stage | pass | diff | known | error |')
$md.Add('|---|---|---|---|---|---|')
foreach ($g in $byTierStage) { $md.Add("| $($g.tier) | $($g.stage) | $($g.pass) | $($g.diff) | $($g.known) | $($g.error) |") }
$md.Add('')
$md.Add("totals: $passCount pass / $diffCount diff / $knownCount known / $errorCount error / $($sortedResults.Count) items / $([int]$runSw.ElapsedMilliseconds) ms$(if ($aborted) { ' (failfast aborted)' } else { '' })")
$md.Add('')
if ($knownCount -gt 0) {
    $md.Add("## Known exemptions consumed ($knownCount) -- table must be empty when B1 closes")
    $md.Add('')
    $md.Add('| file | tier | stage | reason |')
    $md.Add('|---|---|---|---|')
    foreach ($f in $knownRows) {
        $reason = [string]$f.reason
        if ($reason.Length -gt 160) { $reason = $reason.Substring(0, 160) + '...' }
        $md.Add("| $($f.file) | $($f.tier) | $($f.stage) | $reason |")
    }
    $md.Add('')
}
if ($failureRows.Count -eq 0) {
    $md.Add('No differences: every compared dump was byte-identical.')
}
else {
    $md.Add("## Failures (first 20 of $($failureRows.Count))")
    $md.Add('')
    $md.Add('| file | tier | stage | status | firstDiffOffset | firstDiffLine | reason |')
    $md.Add('|---|---|---|---|---|---|---|')
    foreach ($f in ($failureRows | Select-Object -First 20)) {
        $reason = [string]$f.reason
        if ($reason) { $reason = $reason -replace '\|', '/' }
        if ($reason.Length -gt 160) { $reason = $reason.Substring(0, 160) + '...' }
        $line = [string]$f.firstDiffLine
        $off = [string]$f.firstDiffOffset
        if ($f.status -eq 'pass') { $line = ''; $off = '' }
        $md.Add("| $($f.file) | $($f.tier) | $($f.stage) | $($f.status) | $off | $line | $reason |")
    }
}
$md.Add('')
Write-LfText -Path $ReportMdPath -Text (($md -join "`n") + "`n")

if (-not $KeepWork) {
    if (Test-Path -LiteralPath $WorkRoot) { Remove-Item -LiteralPath $WorkRoot -Recurse -Force -ErrorAction SilentlyContinue }
}

Write-Banner 'summary'
Write-Host "items      : $($sortedResults.Count) (selected $($selected.Count))"
Write-Host "pass       : $passCount"
Write-Host "diff       : $diffCount"
Write-Host "known      : $knownCount"
Write-Host "error      : $errorCount"
Write-Host "aborted    : $aborted"
Write-Host "elapsed    : $([int]$runSw.ElapsedMilliseconds) ms"
Write-Host "report json: $ReportJsonPath"
Write-Host "report md  : $ReportMdPath"

if ($errorCount -gt 0) {
    Write-Host 'result: INFRASTRUCTURE ERROR (exit 2)' -ForegroundColor Red
    exit 2
}
if ($diffCount -gt 0) {
    Write-Host 'result: DIFFERENCES FOUND (exit 1)' -ForegroundColor Red
    exit 1
}
if ($knownCount -gt 0) {
    Write-Host "WARNING: $knownCount known-diff exemption(s) consumed; the table must be empty when B1 closes (plan section 4.5)." -ForegroundColor Yellow
}
Write-Host 'result: ALL GREEN (exit 0)' -ForegroundColor Green
exit 0
