#requires -Version 5.1
<#
.SYNOPSIS
    Checks the `ql check` diagnostic baseline for the repository.

.DESCRIPTION
    Runs `ql check` serially over the documented baseline targets, counts the
    diagnostic lines (lines starting with `error`) and compares them against the
    expected table below. Exits 0 when every count matches; exits 1 on drift and
    prints each mismatch.

    The script never compiles or links: `ql check` only parses and type-checks
    sources, so it does not need clang and there is no `--no-link` switch to pass.
    A fresh TMP/TEMP directory is used for every case so that stale temporary
    files from an earlier run cannot influence a count.

    Baseline targets (2026-12-08, base bf28e6b9):
      '.'                      338 errors  (file-mode default; tests/ui skipped)
      '.' --include-ui-negatives 437 errors (tests/ui negative fixtures included; +3 since G18 varself negatives, +2 since S2 go-closure negatives)
      'tests/ui'                99 errors  (explicit path is always scanned; +3 since G18, +2 since S2 go-closure negatives)
      'tests/codegen/fail'      24 errors
      'docs'                     1 error

.PARAMETER QlExe
    Path to the `ql` binary under test. Defaults to target/debug/ql(.exe) below
    the repository root, then target/release/ql(.exe), then QLANG_QL_EXE.

.PARAMETER RepoRoot
    Repository root to check. Defaults to the parent directory of this script.

.EXAMPLE
    pwsh -NoProfile -File tools/check-baseline.ps1
#>
[CmdletBinding()]
param(
    [string]$QlExe,
    [string]$RepoRoot
)

$ErrorActionPreference = 'Stop'

if (-not $RepoRoot) {
    $RepoRoot = Split-Path -Parent $PSScriptRoot
}
$RepoRoot = (Resolve-Path -LiteralPath $RepoRoot).Path

function Resolve-QlExe {
    param([string]$Explicit, [string]$Root)

    if ($Explicit) {
        $resolved = (Resolve-Path -LiteralPath $Explicit -ErrorAction Stop).Path
        return $resolved
    }

    $candidates = @(
        (Join-Path $Root 'target/debug/ql.exe'),
        (Join-Path $Root 'target/debug/ql'),
        (Join-Path $Root 'target/release/ql.exe'),
        (Join-Path $Root 'target/release/ql')
    )
    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }
    if ($env:QLANG_QL_EXE) {
        return $env:QLANG_QL_EXE
    }

    throw "cannot find a ql binary; build one or pass -QlExe <path>"
}

$ql = Resolve-QlExe -Explicit $QlExe -Root $RepoRoot
Write-Host "ql binary: $ql"
Write-Host "repository: $RepoRoot"

$baseline = @(
    [pscustomobject]@{ Name = '.'; Target = '.'; Args = @(); ExpectedErrors = 338 },
    [pscustomobject]@{ Name = '. (include UI negatives)'; Target = '.'; Args = @('--include-ui-negatives'); ExpectedErrors = 437 },
    [pscustomobject]@{ Name = 'tests/ui'; Target = 'tests/ui'; Args = @(); ExpectedErrors = 99 },
    [pscustomobject]@{ Name = 'tests/codegen/fail'; Target = 'tests/codegen/fail'; Args = @(); ExpectedErrors = 24 },
    [pscustomobject]@{ Name = 'docs'; Target = 'docs'; Args = @(); ExpectedErrors = 1 }
)

$runRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("ql-check-baseline-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $runRoot -Force | Out-Null

$originalTmp = $env:TMP
$originalTemp = $env:TEMP
$failures = [System.Collections.Generic.List[string]]::new()

try {
    foreach ($case in $baseline) {
        $caseName = $case.Name -replace '[^A-Za-z0-9.-]', '_'
        $caseTemp = Join-Path $runRoot $caseName
        New-Item -ItemType Directory -Path $caseTemp -Force | Out-Null
        # Fresh TMP/TEMP for the child process keeps the case independent.
        $env:TMP = $caseTemp
        $env:TEMP = $caseTemp

        $arguments = @('check', $case.Target) + @($case.Args)
        $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
        $lines = @(& $ql @arguments 2>&1 | ForEach-Object { "$_" })
        $exitCode = $LASTEXITCODE
        $stopwatch.Stop()

        $errorLines = @($lines | Where-Object { $_ -match '^error' })
        $actual = $errorLines.Count
        $matched = $actual -eq $case.ExpectedErrors
        $status = if ($matched) { 'ok' } else { 'DRIFT' }
        Write-Host ("{0,-28} expected {1,4}  actual {2,4}  exit {3,2}  {4,5:N1}s  {5}" -f `
                $case.Name, $case.ExpectedErrors, $actual, $exitCode, $stopwatch.Elapsed.TotalSeconds, $status)

        if (-not $matched) {
            $failures.Add("$($case.Name): expected $($case.ExpectedErrors) error lines, found $actual (exit code $exitCode)")
        }
    }
}
finally {
    $env:TMP = $originalTmp
    $env:TEMP = $originalTemp
    Remove-Item -LiteralPath $runRoot -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count -gt 0) {
    Write-Host ''
    Write-Host 'check baseline drift detected:' -ForegroundColor Red
    foreach ($failure in $failures) {
        Write-Host "  - $failure" -ForegroundColor Red
    }
    exit 1
}

Write-Host ''
Write-Host 'check baseline OK' -ForegroundColor Green
exit 0
