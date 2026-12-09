<#
.SYNOPSIS
QLFE byte-diff harness for the self-hosted frontend (stable qlf contract).

.DESCRIPTION
Compares the Rust reference frontend (dev-only oracle, S0) against the Qlang
frontend (qlf, S2/S3) on the frozen corpus in tools/frontend-corpus.txt. That
corpus is measured, not hand-written: it mirrors `git ls-files '*.ql' '*.qi'`
exactly (853 entries at the time this contract was frozen: 831 .ql + 22 .qi;
tier counts T0=28 T1=42 T2=295 T3=94 T4=394). Always read the current numbers
from -CheckOnly / the report header instead of the docs.

Both tools are invoked with the same contract:

    <tool> --stage <tokens|span|ast> --root <repo> --out <empty-dir> <repo-relative file>

Each invocation gets a fresh, empty --out directory, and the harness requires
exactly one *.qlfe regular file inside it. The source file is passed
repo-relative (never absolute) together with --root: that is what keeps absolute
paths out of --out artifact names. Both tools used to be handed an absolute
path; qlf then wrote a 0-byte file named after the first path byte and the diff
was meaningless.

The harness only compares bytes of the produced QLFE dumps. Diagnostics are data
(they are dumped as DIAG records). Tool exit code 0 is the only success; 1
(difference), 2 (usage/unsupported) and 3 (I/O) are infrastructure errors here.

GOLDEN MODE (no oracle needed)
-OracleMode golden compares qlf's dump against a committed golden .qlfe per file
instead of running the oracle; -UpdateGolden writes/refreshes those goldens from
qlf (review the diff before committing them). Goldens live under
tools/frontend-golden/ by default (-GoldenDir overrides) and use the same flat
names qlf uses for --out artifacts (`fixtures_parser_pass_basic.ql.qlfe`). This
mode runs without Rust; it catches regressions against the reviewed baseline but
can never discover a new S0/S2 difference.

HIR: qlf implements the `hir` stage, so -Stage all runs tokens+span+ast+hir
and -Stage hir diffs just that stage.
failing the harness.

This file is ASCII-only on purpose (same reason as platform/bare/qemu-matrix.ps1).
The Chinese usage notes live in tools/README.md.

.PARAMETER Tier
T0|T1|T2|T3|T4|all (T5 is reserved by plan section 4.4 but has no frozen entries).
Default T0.

.PARAMETER Stage
tokens|span|ast|hir|all. Default all (tokens+span+ast+hir).

.PARAMETER Filter
Optional wildcard applied to the repo-relative path, e.g. '*basic*'.

.PARAMETER Limit
Run at most N selected (file, stage) items; 0 (default) means no limit. Useful
for a quick smoke run: -Tier T0 -Stage all -Limit 20.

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
CheckOnly does NOT require the tools; pass -RequireTools to also require both
executables to resolve (oracle unless -OracleMode golden, plus qlf).

.PARAMETER RequireTools
With -CheckOnly: also resolve the oracle and qlf executables (existence, mode,
sha256) and fail when either is missing. Ignored otherwise.

.PARAMETER KnownFile
Known-diff exemption table (plan section 4.5), default
tools/frontend-diff-known.txt. One entry per line:

    path | stage | sha256 | reason | approver

The sha256 is the qlf dump digest the lead approved. A matching path+stage+sha
turns a diff into status 'known' (counted and printed, never silent). A stale sha
is a hard error, so an exemption can never mask a new difference. Entries must
reference frozen corpus paths and the table must be empty when B1 closes.
Comments start with '#'; the current file is a header-only, empty table.

.PARAMETER StrictLock
Make sha256 drift between tools/frontend-corpus.lock and the worktree fatal.
By default drift is a warning (reported as integrity.drift) so the harness still
runs while an implementation slice is in flight; coverage, tier, ordering and
known-table problems are always fatal.

.PARAMETER Update
Regenerate tools/frontend-corpus.txt and tools/frontend-corpus.lock from
`git ls-files '*.ql' '*.qi'`. Requires -ConfirmUpdate (explicit confirmation)
because it rewrites the frozen baseline.

.PARAMETER OracleMode
auto (default): use target/debug/ql-frontend-oracle.exe when present, otherwise
`cargo run --quiet -p ql-frontend-oracle --`. exe: require the exe. cargo: force
cargo (this forces -Jobs 1). golden: do not run the oracle at all; compare qlf
against -GoldenDir (see .DESCRIPTION).

.PARAMETER OracleExe
Explicit oracle executable path.

.PARAMETER OracleExtraArgs
Extra arguments appended to every oracle invocation.

.PARAMETER QlfExe
Qlang frontend executable. Accepts absolute paths, paths relative to the
repository root, paths containing spaces and non-ASCII characters. Default:
the first existing path among selfhost/frontend/target/ql/debug/main.exe,
selfhost/frontend/target/ql/release/main.exe, the newest *.exe in either of
those directories, then the legacy locations
target/ql/release/selfhost/frontend/qlf.exe, target/release/qlf.exe,
target/debug/qlf.exe, target/ql/debug/selfhost/frontend/qlf.exe. The
canonical artifact is selfhost/frontend/target/ql/debug/main.exe, but only
`ql build selfhost/frontend --emit exe` writes it (a default `ql build` does
not); the name qlf.exe is legacy.

.PARAMETER QlfExtraArgs
Extra arguments appended to every qlf invocation.

.PARAMETER GoldenDir
Directory holding the golden *.qlfe dumps used by -OracleMode golden, default
tools/frontend-golden.

.PARAMETER UpdateGolden
With -OracleMode golden: rewrite the golden dumps from qlf's output instead of
comparing. Requires -ConfirmUpdate as well (it changes committed bytes); the
report records the update and exits 0.

.PARAMETER Repeat
Run each side N times and require identical sha256 (determinism gate, section
4.5). Default 1 (off).

.PARAMETER KeepWork
Keep the per-run dump directories under target/frontend-diff/work.

.OUTPUTS
target/frontend-diff/report.json and target/frontend-diff/report.md. Every item
row carries file, tier, stage, status, elapsedMs, oracleSha/qlangSha (when the
side ran), first-diff offset/line for differences, and the known-diff hit reason
for exempted rows.

Exit codes: 0 = all compared bytes equal (lead-approved known-diff entries are
reported and warned about, never silent); 1 = at least one difference;
2 = usage/infrastructure/integrity error.
#>
[CmdletBinding()]
param(
    [ValidateSet('T0', 'T1', 'T2', 'T3', 'T4', 'all')]
    [string]$Tier = 'T0',

    [ValidateSet('tokens', 'span', 'ast', 'hir', 'all')]
    [string]$Stage = 'tokens',

    [string]$Filter = '*',

    [int]$Limit = 0,

    [int]$Jobs = 0,

    [int]$TimeoutSec = 60,

    [switch]$FailFast,

    [switch]$CheckOnly,

    [switch]$Update,

    [switch]$ConfirmUpdate,

    [ValidateSet('auto', 'exe', 'cargo', 'golden')]
    [string]$OracleMode = 'auto',

    [string]$OracleExe = '',

    [string[]]$OracleExtraArgs = @(),

    [string]$QlfExe = '',

    [string[]]$QlfExtraArgs = @(),

    [string]$GoldenDir = '',

    [switch]$UpdateGolden,

    [string]$KnownFile = '',

    [switch]$RequireTools,

    [switch]$StrictLock,

    [string]$OutRoot = '',

    [int]$Repeat = 1,

    [switch]$KeepWork
)

# Windows PowerShell 5.1 cannot run this script (it relies on PowerShell 7
# features), so re-execute automatically under pwsh. This keeps the documented
# `powershell tools/frontend-diff.ps1 ...` entry point working.
if ($PSVersionTable.PSVersion.Major -lt 7) {
    $pwshCmd = Get-Command pwsh.exe -ErrorAction SilentlyContinue
    if (-not $pwshCmd) {
        Write-Host 'ERROR: PowerShell 7.2+ (pwsh) is required to run frontend-diff.ps1; install PowerShell 7 and retry.' -ForegroundColor Red
        exit 2
    }
    $forward = [System.Collections.Generic.List[string]]::new()
    foreach ($name in $PSBoundParameters.Keys) {
        $value = $PSBoundParameters[$name]
        if ($value -is [switch]) {
            if ($value.IsPresent) { $forward.Add("-$name") }
        }
        elseif ($value -is [System.Array]) {
            foreach ($item in $value) { $forward.Add("-$name"); $forward.Add([string]$item) }
        }
        else {
            $forward.Add("-$name")
            $forward.Add([string]$value)
        }
    }
    & $pwshCmd.Source -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath @forward
    exit $LASTEXITCODE
}

$ErrorActionPreference = 'Stop'

# ---------------------------------------------------------------------------
# Constants / paths
# ---------------------------------------------------------------------------

$TierOrder = @('T0', 'T1', 'T2', 'T3', 'T4')
$StageOrder = @('tokens', 'span', 'ast', 'hir')
# qlf implements all four stages (hir landed with the HIR lowering slice).
$RunnableStageOrder = @('tokens', 'span', 'ast', 'hir')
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

$GoldenRel = 'tools/frontend-golden'
if ($GoldenDir) {
    if ([System.IO.Path]::IsPathRooted($GoldenDir)) { $GoldenRoot = $GoldenDir }
    else { $GoldenRoot = Join-Path $Root $GoldenDir }
}
else { $GoldenRoot = Join-Path $Root $GoldenRel }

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
    if ($Path -match '^(stdlib/packages/|stdlib2/|stdlib/examples/|examples/|tests/ffi/)') { return 'T3' }
    if ($Path -match '^host/abi-gen/out/') { return 'T3' }
    if ($Path -match '^host/abi-gen/tests/fixtures/') { return 'T2' }
    if ($Path -match '^ramdon_tests/') { return 'T4' }
    if ($Path.EndsWith('.qi')) { return 'T3' }
    return ''
}

function Get-ModeForPath {
    param([string]$Path)
    if ($Path.EndsWith('.qi')) { return 'interface' }
    return 'source'
}

function Get-FlatDumpName {
    # Same flat naming the tools use for --out artifacts: `a/b.ql` -> `a_b.ql.qlfe`.
    param([string]$RelPath)
    return (($RelPath -replace '/', '_') + '.qlfe')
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
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($QlfExe) {
        # Relative paths are resolved against the repository root, like -KnownFile,
        # so the script behaves the same from any working directory.
        if ([System.IO.Path]::IsPathRooted($QlfExe)) { $candidates.Add($QlfExe) }
        else { $candidates.Add((Join-Path $Root $QlfExe)) }
    }
    else {
        # Canonical artifact of `ql build selfhost/frontend --emit exe` is `<root>/selfhost/frontend/target/ql/debug/main.exe`.
        $candidates.Add((Join-Path $Root 'selfhost/frontend/target/ql/debug/main.exe'))
        $candidates.Add((Join-Path $Root 'selfhost/frontend/target/ql/release/main.exe'))
        foreach ($dir in @((Join-Path $Root 'selfhost/frontend/target/ql/debug'), (Join-Path $Root 'selfhost/frontend/target/ql/release'))) {
            if (Test-Path -LiteralPath $dir -PathType Container) {
                Get-ChildItem -LiteralPath $dir -Filter '*.exe' -File -ErrorAction SilentlyContinue |
                    Sort-Object LastWriteTime -Descending |
                    ForEach-Object { $candidates.Add($_.FullName) }
            }
        }
        $candidates.Add((Join-Path $Root 'target/ql/release/selfhost/frontend/qlf.exe'))
        $candidates.Add((Join-Path $Root 'target/release/qlf.exe'))
        $candidates.Add((Join-Path $Root 'target/debug/qlf.exe'))
        $candidates.Add((Join-Path $Root 'target/ql/debug/selfhost/frontend/qlf.exe'))
    }
    foreach ($exe in $candidates) {
        if (Test-Path -LiteralPath $exe -PathType Leaf) {
            return [pscustomobject]@{ Exe = (Resolve-Path -LiteralPath $exe).Path; Sha256 = (Get-Sha256ForFile $exe) }
        }
    }
    $tried = ($candidates -join ', ')
    throw "qlang frontend executable not found (tried: $tried); build selfhost/frontend (`ql build selfhost/frontend --emit exe`) and pass -QlfExe <path>; relative paths are resolved against the repository root"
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
    [string]$WorkingDir,
    [bool]$GoldenCompare = $false,
    [bool]$GoldenWrite = $false,
    [string]$GoldenPath = ''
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
        $toolArgs = @('--stage', $Stage, '--root', $Root, '--out', $outDir)
        if ($ExtraArgs.Count -gt 0) { $toolArgs += $ExtraArgs }
        # Repo-relative, never absolute: the tools resolve it against --root, and
        # that keeps an absolute path out of the --out artifact name.
        $toolArgs += $RelPath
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
    baselineKind    = ''
    baselineSha     = ''
    baselineBytes   = 0
    goldenWritten   = $false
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

    $baselineBytes = $null
    $baselineSha = ''
    if ($OracleMode -ne 'golden') {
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
        $item.oracleSha = $oracle.Sha
        $item.oracleBytes = $oracle.Bytes.Length
        $baselineBytes = $oracle.Bytes
        $baselineSha = $oracle.Sha
        $item.baselineKind = 'oracle'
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
    $item.qlangSha = $qlang.Sha
    $item.qlangBytes = $qlang.Bytes.Length

    if ($GoldenWrite) {
        $goldenDir = Split-Path -Parent $GoldenPath
        if ($goldenDir -and -not (Test-Path -LiteralPath $goldenDir)) {
            $null = New-Item -ItemType Directory -Force -Path $goldenDir
        }
        [System.IO.File]::WriteAllBytes($GoldenPath, $qlang.Bytes)
        $item.goldenWritten = $true
        $item.baselineKind = 'golden'
        $item.baselineSha = $qlang.Sha
        $item.baselineBytes = $qlang.Bytes.Length
        $item.status = 'updated'
        $item.reason = "golden rewritten from qlf dump: $GoldenPath"
        return [pscustomobject]$item
    }

    if ($GoldenCompare) {
        if (-not (Test-Path -LiteralPath $GoldenPath -PathType Leaf)) {
            throw "golden dump missing: $GoldenPath (run -OracleMode golden -UpdateGolden -ConfirmUpdate to create it)"
        }
        $baselineBytes = [System.IO.File]::ReadAllBytes($GoldenPath)
        $baselineSha = (Get-FileHash -LiteralPath $GoldenPath -Algorithm SHA256).Hash.ToLowerInvariant()
        $item.baselineKind = 'golden'
        $item.baselineSha = $baselineSha
        $item.baselineBytes = $baselineBytes.Length
    }

    $fmt = New-Object System.Collections.Generic.List[string]
    foreach ($f in (Get-FormatIssues -Bytes $baselineBytes)) { $fmt.Add("$($item.baselineKind):$f") }
    foreach ($f in (Get-FormatIssues -Bytes $qlang.Bytes)) { $fmt.Add("qlang:$f") }
    $item.formatIssues = @($fmt)

    $off = Get-FirstDiffOffset -Left $baselineBytes -Right $qlang.Bytes
    if ($off -lt 0) {
        $item.status = 'pass'
    }
    else {
        $item.status = 'diff'
        $item.firstDiffOffset = $off
        $item.firstDiffLine = Get-LineForOffset -Bytes $baselineBytes -Offset $off
        $item.reason = ("byte {0} differs ({1} {2} bytes, qlang {3} bytes)" -f $off, $item.baselineKind, $baselineBytes.Length, $qlang.Bytes.Length)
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
# Lock drift (a source file changed since the lock was generated) is expected
# while an implementation slice is in flight; by default it is a warning, and
# -StrictLock makes it fatal. Every other integrity issue is always fatal.
$driftIssues = @()
$fatalIntegrityIssues = @()
if (-not $integrity.Ok) {
    $driftIssues = @($integrity.Issues | Where-Object { $_ -like 'sha256 drift:*' })
    $fatalIntegrityIssues = @($integrity.Issues | Where-Object { $_ -notlike 'sha256 drift:*' })
}
$integrityBlocks = ($fatalIntegrityIssues.Count -gt 0) -or ($StrictLock -and $driftIssues.Count -gt 0)

if ($CheckOnly) {
    Write-Banner 'checkonly'
    Write-Host "repo root: $Root"
    Write-Host "git: $(Get-GitValue @('rev-parse','--short','HEAD')) ($(Get-GitValue @('rev-parse','--abbrev-ref','HEAD')))"
    if ($Stage -eq 'all') { Write-Host "note: -Tier/-Stage are ignored by -CheckOnly; validating the whole frozen corpus" }
    Write-Host "measurement command: git ls-files -- '*.ql' '*.qi'"
    foreach ($line in (Format-CorpusStats -Stats $integrity.Stats)) { Write-Host $line }
    if ($driftIssues.Count -gt 0) {
        $strictText = if ($StrictLock) { 'fatal (-StrictLock)' } else { 'warning (run -StrictLock to make it fatal)' }
        Write-Host "integrity: $($driftIssues.Count) sha256 drift entr(ies): $strictText" -ForegroundColor Yellow
    }
    $toolsOk = $true
    if ($RequireTools) {
        if ($OracleMode -eq 'golden') {
            Write-Host "oracle: skipped (OracleMode=golden; qlf compares against $GoldenRoot)"
        }
        else {
            try {
                $oc = Resolve-OracleCommand
                Write-Host "oracle: mode=$($oc.Mode) exe=$($oc.Exe) sha256=$($oc.Sha256)"
            }
            catch { $toolsOk = $false; Write-Host "oracle: MISSING ($($_.Exception.Message))" -ForegroundColor Red }
        }
        try {
            $qc = Resolve-QlfCommand
            Write-Host "qlf: exe=$($qc.Exe) sha256=$($qc.Sha256)"
        }
        catch { $toolsOk = $false; Write-Host "qlf: MISSING ($($_.Exception.Message))" -ForegroundColor Red }
    }
    else {
        Write-Host 'tools: not probed; pass -RequireTools to require them'
    }
    if (-not $integrityBlocks -and $toolsOk) {
        if ($driftIssues.Count -gt 0) {
            Write-Host "integrity: OK modulo $($driftIssues.Count) sha256 drift entr(ies) (warning, not fatal without -StrictLock)" -ForegroundColor Yellow
        }
        else {
            Write-Host 'integrity: OK (corpus, lock, coverage, tier rules, ordering, sha256)' -ForegroundColor Green
        }
        Write-Host 'checkonly: PASS'
        exit 0
    }
    if ($integrityBlocks) {
        Write-Host "integrity: FAILED with $($fatalIntegrityIssues.Count) fatal issue(s) and $($driftIssues.Count) drift issue(s)" -ForegroundColor Red
        foreach ($issue in (Get-FirstIssueList -Issues ($fatalIntegrityIssues + $driftIssues) -Max 30)) { Write-Host "issue: $issue" -ForegroundColor Red }
    }
    if (-not $toolsOk) { Write-Host 'tools: FAILED (-RequireTools was set)' -ForegroundColor Red }
    Write-Host 'checkonly: FAIL'
    exit 2
}

if ($integrityBlocks) {
    Write-Host 'ERROR: corpus/lock integrity check failed; refusing to run the diff.' -ForegroundColor Red
    foreach ($issue in (Get-FirstIssueList -Issues ($fatalIntegrityIssues + $driftIssues) -Max 20)) { Write-Host "issue: $issue" -ForegroundColor Red }
    Write-Host 'hint: run -CheckOnly to inspect, or -Update -ConfirmUpdate after an approved corpus change.'
    exit 2
}
if ($driftIssues.Count -gt 0) {
    Write-Host "WARNING: $($driftIssues.Count) corpus file(s) drifted from tools/frontend-corpus.lock; continuing (run with -StrictLock to fail instead)." -ForegroundColor Yellow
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
if ($Limit -lt 0) {
    Write-Host 'ERROR: -Limit must be >= 0 (0 = no limit).' -ForegroundColor Red
    exit 2
}

$tiers = if ($Tier -eq 'all') { @($TierOrder) } else { @($Tier) }
$stages = if ($Stage -eq 'all') { @($RunnableStageOrder) } else { @($Stage) }

# -Limit caps the number of corpus FILES (not file×stage pairs); stages expand after.
$selectedFiles = New-Object System.Collections.Generic.List[object]
foreach ($row in $integrity.Rows) {
    if ($tiers -notcontains $row.Tier) { continue }
    if (-not ($row.Path -like $Filter)) { continue }
    $selectedFiles.Add([pscustomobject]@{ Path = $row.Path; Tier = $row.Tier })
}
if ($Limit -gt 0 -and $selectedFiles.Count -gt $Limit) {
    $selectedFiles = $selectedFiles.GetRange(0, $Limit)
}
$selected = New-Object System.Collections.Generic.List[object]
foreach ($row in $selectedFiles) {
    foreach ($st in $stages) {
        $selected.Add([pscustomobject]@{ RelPath = $row.Path; Tier = $row.Tier; Stage = $st; Mode = (Get-ModeForPath $row.Path) })
    }
}
if ($selected.Count -eq 0) {
    Write-Host "ERROR: no corpus entries selected (tier=$Tier stage=$Stage filter='$Filter')." -ForegroundColor Red
    exit 2
}

# Golden mode: no oracle. -UpdateGolden rewrites the stored dumps from qlf.
$goldenCompare = ($OracleMode -eq 'golden') -and (-not $UpdateGolden)
$goldenWrite = ($OracleMode -eq 'golden') -and ($UpdateGolden)
if ($goldenWrite -and -not $ConfirmUpdate) {
    Write-Host 'ERROR: -UpdateGolden rewrites committed golden dumps; also pass -ConfirmUpdate.' -ForegroundColor Red
    exit 2
}
if ($goldenCompare -and -not (Test-Path -LiteralPath $GoldenRoot -PathType Container)) {
    Write-Host "ERROR: golden directory not found: $GoldenRoot (run -OracleMode golden -UpdateGolden -ConfirmUpdate first, or pass -GoldenDir)." -ForegroundColor Red
    exit 2
}

# Resolve executables before touching the work directory.
$oracleCmd = $null
if ($OracleMode -eq 'golden') {
    $oracleCmd = [pscustomobject]@{ Mode = 'golden'; Exe = ''; Prefix = @(); Sha256 = '' }
}
else {
    try { $oracleCmd = Resolve-OracleCommand }
    catch {
        Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
        exit 2
    }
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
Write-Host "corpus    : $($integrity.Stats.lines) entries (ql=$($integrity.Stats.ql) qi=$($integrity.Stats.qi)), sha256=$($integrity.Stats.corpusSha256)"
Write-Host "integrity : drift=$($driftIssues.Count) fatal=$($fatalIntegrityIssues.Count) strictLock=$([bool]$StrictLock)"
Write-Host "selection : tier=$Tier stage=$Stage filter='$Filter' limit=$Limit items=$($selected.Count)"
if ($goldenWrite) {
    Write-Host "baseline  : golden UPDATE -> $GoldenRoot (qlf only; no oracle)"
}
elseif ($goldenCompare) {
    Write-Host "baseline  : golden compare -> $GoldenRoot (qlf only; no oracle)"
}
else {
    Write-Host "oracle    : mode=$($oracleCmd.Mode) exe=$($oracleCmd.Exe) sha256=$($oracleCmd.Sha256)"
}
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
            [void]$ps.AddParameter('GoldenCompare', [bool]$goldenCompare)
            [void]$ps.AddParameter('GoldenWrite', [bool]$goldenWrite)
            [void]$ps.AddParameter('GoldenPath', (Join-Path $GoldenRoot (Get-FlatDumpName $it.RelPath)))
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
                $tag = 'FAIL'
                $color = 'Red'
                if ($result.status -eq 'updated') {
                    $tag = 'UPDT'
                    $color = 'Yellow'
                }
                Write-Host ("{0} {1} [{2}] {3}: {4}" -f $tag, $result.file, $result.stage, $result.status, $result.reason) -ForegroundColor $color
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
$updatedCount = 0
foreach ($r in $sortedResults) {
    switch ($r.status) {
        'pass' { $passCount++ }
        'diff' { $diffCount++ }
        'known' { $knownCount++ }
        'updated' { $updatedCount++ }
        default { $errorCount++ }
    }
}

$byTierStage = New-Object System.Collections.Generic.List[object]
foreach ($t in $tiers) {
    foreach ($st in $stages) {
        $p = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'pass' }).Count
        $d = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'diff' }).Count
        $k = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'known' }).Count
        $u = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -eq 'updated' }).Count
        $e = @($sortedResults | Where-Object { $_.tier -eq $t -and $_.stage -eq $st -and $_.status -ne 'pass' -and $_.status -ne 'diff' -and $_.status -ne 'known' -and $_.status -ne 'updated' }).Count
        $el = 0
        foreach ($r in $sortedResults) { if ($r.tier -eq $t -and $r.stage -eq $st) { $el += [int]$r.elapsedMs } }
        $byTierStage.Add([pscustomobject]@{ tier = $t; stage = $st; pass = $p; diff = $d; known = $k; updated = $u; error = $e; elapsedMs = $el })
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
        if ($r.baselineSha) {
            $row.baselineKind = [string]$r.baselineKind
            $row.baselineSha = [string]$r.baselineSha
            $row.baselineBytes = [int]$r.baselineBytes
        }
        if ($null -ne $r.oracleExit) { $row.oracleExit = [int]$r.oracleExit }
        if ($null -ne $r.qlangExit) { $row.qlangExit = [int]$r.qlangExit }
        if ($r.status -eq 'diff') {
            $row.firstDiffOffset = [int]$r.firstDiffOffset
            $row.firstDiffLine = [int]$r.firstDiffLine
        }
        if ($r.status -eq 'known') { $row.knownReason = [string]$r.reason }
        if ($r.status -eq 'error' -or $r.status -eq 'updated') {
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

$resultRows = ConvertTo-ReportRows -Items $sortedResults
$failureRows = ConvertTo-ReportRows -Items @($sortedResults | Where-Object { $_.status -ne 'pass' -and $_.status -ne 'known' -and $_.status -ne 'updated' })
$knownRows = ConvertTo-ReportRows -Items @($sortedResults | Where-Object { $_.status -eq 'known' })

$gitHead = Get-GitValue @('rev-parse', 'HEAD')
$gitBranch = Get-GitValue @('rev-parse', '--abbrev-ref', 'HEAD')
$generatedAt = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')

# PS 7.6 trips a binder bug ("Argument types do not match") when an
# [ordered] literal directly contains @(...) casts. The report is therefore
# built with plain sequential assignments; no @() appears inside a literal.
$report = [ordered]@{}
$report['schema'] = 'qlfe-diff-report/2'
$report['generatedAtUtc'] = $generatedAt

$repoBlock = [ordered]@{}
$repoBlock['root'] = $Root
$repoBlock['head'] = $gitHead
$repoBlock['branch'] = $gitBranch
$report['repo'] = $repoBlock

$corpusBlock = [ordered]@{}
$corpusBlock['path'] = $CorpusRel
$corpusBlock['sha256'] = $integrity.Stats.corpusSha256
$corpusBlock['lines'] = [int]$integrity.Stats.lines
$corpusBlock['ql'] = [int]$integrity.Stats.ql
$corpusBlock['qi'] = [int]$integrity.Stats.qi
$corpusBlock['tierCounts'] = $integrity.Stats.tierCounts
$report['corpus'] = $corpusBlock

$lockBlock = [ordered]@{}
$lockBlock['path'] = $LockRel
$lockBlock['sha256'] = $integrity.Stats.lockSha256
$lockBlock['entries'] = [int]$integrity.Stats.lines
$report['lock'] = $lockBlock

$integrityBlock = [ordered]@{}
$integrityBlock['ok'] = [bool]$integrity.Ok
$integrityBlock['drift'] = $driftIssues.Count
$integrityBlock['fatal'] = $fatalIntegrityIssues.Count
$integrityBlock['strictLock'] = [bool]$StrictLock
$integrityBlock['blocksRun'] = [bool]$integrityBlocks
$report['integrity'] = $integrityBlock

$knownBlock = [ordered]@{}
$knownBlock['path'] = $KnownRel
$knownBlock['present'] = [bool]$integrity.Stats.knownPresent
$knownBlock['entries'] = [int]$integrity.Stats.knownEntries
$knownBlock['sha256'] = $integrity.Stats.knownSha256
$knownBlock['consumed'] = $knownCount
$report['known'] = $knownBlock

$goldenBlock = [ordered]@{}
$goldenBlock['dir'] = $GoldenRoot
$goldenBlock['compare'] = [bool]$goldenCompare
$goldenBlock['write'] = [bool]$goldenWrite
$report['golden'] = $goldenBlock

$selectionBlock = [ordered]@{}
$selectionBlock['tier'] = $Tier
$selectionBlock['stage'] = $Stage
$selectionBlock['stages'] = $stages
$selectionBlock['filter'] = $Filter
$selectionBlock['limit'] = $Limit
$selectionBlock['jobs'] = $maxJobs
$selectionBlock['timeoutSec'] = $TimeoutSec
$selectionBlock['repeat'] = $Repeat
$selectionBlock['failFast'] = [bool]$FailFast
$selectionBlock['items'] = $selected.Count
$report['selection'] = $selectionBlock

$oracleBlock = [ordered]@{}
$oracleBlock['mode'] = $oracleCmd.Mode
$oracleBlock['exe'] = $oracleCmd.Exe
$oracleBlock['sha256'] = $oracleCmd.Sha256
$report['oracle'] = $oracleBlock

$qlangBlock = [ordered]@{}
$qlangBlock['exe'] = $qlfCmd.Exe
$qlangBlock['sha256'] = $qlfCmd.Sha256
$report['qlang'] = $qlangBlock

$summaryBlock = [ordered]@{}
$summaryBlock['items'] = $sortedResults.Count
$summaryBlock['pass'] = $passCount
$summaryBlock['diff'] = $diffCount
$summaryBlock['known'] = $knownCount
$summaryBlock['updated'] = $updatedCount
$summaryBlock['error'] = $errorCount
$summaryBlock['aborted'] = $aborted
$summaryBlock['elapsedMs'] = [int]$runSw.ElapsedMilliseconds
$report['summary'] = $summaryBlock

$report['byTierStage'] = $byTierStage.ToArray()
$report['failures'] = $failureRows
$report['knownExemptions'] = $knownRows
$report['results'] = $resultRows

$jsonText = ($report | ConvertTo-Json -Depth 8) + "`n"
Write-LfText -Path $ReportJsonPath -Text $jsonText

$md = New-Object System.Collections.Generic.List[string]
$md.Add('# QLFE frontend byte-diff report')
$md.Add('')
$md.Add("- generated: $generatedAt")
$md.Add("- repo: ``$Root`` @ ``$($gitHead.Substring(0, [Math]::Min(12, $gitHead.Length)))`` ($gitBranch)")
$md.Add("- corpus: $($integrity.Stats.lines) entries (ql=$($integrity.Stats.ql), qi=$($integrity.Stats.qi)); sha256 ``$($integrity.Stats.corpusSha256)``")
$md.Add("- lock: $($integrity.Stats.lines) entries; sha256 ``$($integrity.Stats.lockSha256)``")
$md.Add("- integrity: ok=$([bool]$integrity.Ok) sha256-drift=$($driftIssues.Count) fatal=$($fatalIntegrityIssues.Count) strictLock=$([bool]$StrictLock)")
$md.Add("- selection: tier=$Tier stage=$Stage filter='$Filter' limit=$Limit jobs=$maxJobs timeout=${TimeoutSec}s repeat=$Repeat failfast=$([bool]$FailFast)")
if ($goldenCompare -or $goldenWrite) {
    $modeText = if ($goldenWrite) { 'golden update (oracle skipped)' } else { 'golden compare (oracle skipped)' }
    $md.Add("- baseline: $modeText dir=``$GoldenRoot``")
}
else {
    $md.Add("- oracle: mode=$($oracleCmd.Mode) exe=$($oracleCmd.Exe) sha256=$($oracleCmd.Sha256)")
}
$md.Add("- qlf: exe=$($qlfCmd.Exe) sha256=$($qlfCmd.Sha256)")
$md.Add("- known-diff table: ``$KnownRel`` present=$([bool]$integrity.Stats.knownPresent) entries=$($integrity.Stats.knownEntries) consumed=$knownCount")
$md.Add('')
$md.Add('| tier | stage | pass | diff | known | updated | error | elapsedMs |')
$md.Add('|---|---|---|---|---|---|---|---|')
foreach ($g in $byTierStage) { $md.Add("| $($g.tier) | $($g.stage) | $($g.pass) | $($g.diff) | $($g.known) | $($g.updated) | $($g.error) | $($g.elapsedMs) |") }
$md.Add('')
$md.Add("totals: $passCount pass / $diffCount diff / $knownCount known / $updatedCount updated / $errorCount error / $($sortedResults.Count) items / $([int]$runSw.ElapsedMilliseconds) ms$(if ($aborted) { ' (failfast aborted)' } else { '' })")
$md.Add('')
if ($knownCount -gt 0) {
    $md.Add("## Known exemptions consumed ($knownCount) -- table must be empty when B1 closes")
    $md.Add('')
    $md.Add('| file | tier | stage | reason |')
    $md.Add('|---|---|---|---|')
    foreach ($f in $knownRows) {
        $reason = [string]$f.knownReason
        if (-not $reason) { $reason = [string]$f.reason }
        if ($reason.Length -gt 160) { $reason = $reason.Substring(0, 160) + '...' }
        $md.Add("| $($f.file) | $($f.tier) | $($f.stage) | $reason |")
    }
    $md.Add('')
}
$md.Add("## Per-file results (first 100 of $($sortedResults.Count))")
$md.Add('')
$md.Add('| file | tier | stage | status | elapsedMs | qlangSha | baselineSha |')
$md.Add('|---|---|---|---|---|---|---|')
foreach ($f in ($resultRows | Select-Object -First 100)) {
    $qs = [string]$f.qlangSha
    $bs = [string]$f.baselineSha
    if ($qs.Length -gt 12) { $qs = $qs.Substring(0, 12) }
    if ($bs.Length -gt 12) { $bs = $bs.Substring(0, 12) }
    $md.Add("| $($f.file) | $($f.tier) | $($f.stage) | $($f.status) | $($f.elapsedMs) | $qs | $bs |")
}
$md.Add('')
if ($failureRows.Count -eq 0) {
    if ($knownCount -gt 0) {
        $md.Add("No unexempted differences: every compared dump was byte-identical except $knownCount known-diff exemption(s).")
    }
    else {
        $md.Add('No differences: every compared dump was byte-identical.')
    }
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
Write-Host "updated    : $updatedCount"
Write-Host "error      : $errorCount"
Write-Host "aborted    : $aborted"
Write-Host "elapsed    : $([int]$runSw.ElapsedMilliseconds) ms"
if ($goldenWrite) { Write-Host "golden     : $updatedCount dump(s) rewritten under $GoldenRoot (review and commit them)" }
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
if ($updatedCount -gt 0) {
    Write-Host "WARNING: $updatedCount golden dump(s) were rewritten; review the diff before committing." -ForegroundColor Yellow
}
Write-Host 'result: ALL GREEN (exit 0)' -ForegroundColor Green
exit 0
