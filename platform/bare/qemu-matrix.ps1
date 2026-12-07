<#
.SYNOPSIS
S5.3b1/S5.3b2 bare-metal matrix: MMIO positive/negative and a Timer0 IRQ sample
built from .ql sources by `ql build` (no scratch C fixture), Timer0 ISR wakeup, two
negative controls, and the R1 regression (trap visible only on stderr).

.DESCRIPTION
Builds bare ELFs and runs them on QEMU mps2-an385 (Cortex-M3). Every group asserts
THREE channels: QEMU exit code, semihosting stderr, UART serial. Exit code alone is
not enough: a runtime trap exits through SYS_EXIT 0, so the process still returns 0
(the S5.3 R3 lesson).

QEMU discovery order:
  1. -Qemu / $env:QLANG_QEMU: a native qemu-system-arm executable, or a WSL wrapper
     script (bash) that forwards its arguments to qemu-system-arm;
  2. qemu-system-arm on PATH (native);
  3. WSL user land: probe `command -v qemu-system-arm` and
     `$HOME/qemu-pkgs/usrroot/usr/bin/qemu-system-arm`, then generate a wrapper that
     sets LD_LIBRARY_PATH (the QEMU payload is not part of the repo).
If none is found the groups that need QEMU fail with an install hint.

This file is ASCII-only on purpose: Windows PowerShell 5.1 reads BOM-less files as
ANSI, so non-ASCII text here would be garbled on Chinese locales. The Chinese
explanation for this script lives in platform/bare/README.md.

.PARAMETER Mode
All (default, eight groups) | MmioPos | MmioNeg | QlTimerIrq | IsrWake | Nc1 | Nc2 | R1Regression | GuardWildWrite

.PARAMETER Ql
Path to the ql CLI. Defaults to <repo>/target/debug/ql.exe; the three .ql sample
groups (MmioPos, MmioNeg, QlTimerIrq) need it (they exercise ql-driver's bare build
path) and it is built with cargo when missing.

.PARAMETER BaselineCommit
Commit used by R1Regression as the pre-fix runtime, default ad318e5e.

.PARAMETER Scratch
Build directory, default <repo>/target/bare-matrix (gitignored).

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1

.EXAMPLE
$env:QLANG_QEMU = 'F:\qlang\target\s53b2\tools\qemu-wsl.sh'
powershell -NoProfile -ExecutionPolicy Bypass -File platform/bare/qemu-matrix.ps1 -Mode IsrWake
#>
param(
    [ValidateSet('All', 'MmioPos', 'MmioNeg', 'QlTimerIrq', 'IsrWake', 'Nc1', 'Nc2', 'R1Regression', 'GuardWildWrite')]
    [string]$Mode = 'All',
    [string]$Ql = '',
    [string]$Qemu = '',
    [string]$BaselineCommit = 'ad318e5e',
    [string]$Scratch = '',
    [switch]$KeepBaselineWorktree
)

$ErrorActionPreference = 'Continue'  # native stderr must not become a terminating error (PS 5.1 native command behavior)

$RepoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if ([string]::IsNullOrWhiteSpace($Scratch)) {
    $Scratch = Join-Path $RepoRoot 'target\bare-matrix'
}
New-Item -ItemType Directory -Force $Scratch | Out-Null
$ToolsDir = Join-Path $Scratch 'tools'
New-Item -ItemType Directory -Force $ToolsDir | Out-Null

$script:Failures = @()
$script:Results = @()

function Write-Info([string]$Text) { Write-Host "  $Text" }
function Write-Group([string]$Name) { Write-Host ""; Write-Host "=== $Name ===" }

# .NET write keeps the generated .sh free of a BOM (a BOM would break its shebang).
function Write-TextNoBom([string]$Path, [string]$Text) {
    [System.IO.File]::WriteAllText($Path, $Text, (New-Object System.Text.UTF8Encoding($false)))
}

function Get-TextOrEmpty([string]$Path) {
    if (Test-Path $Path) {
        # Get-Content -Raw returns $null for an empty file; normalize to '' so the
        # callers can always call string methods.
        $text = Get-Content $Path -Raw -ErrorAction SilentlyContinue
        if ($null -eq $text) { return '' }
        return [string]$text
    }
    return ''
}

function ConvertTo-WslPath([string]$Path) {
    if ($Path -match '^([A-Za-z]):[\\/](.*)$') {
        $drive = $Matches[1].ToLowerInvariant()
        $rest = ($Matches[2] -replace '\\', '/')
        return "/mnt/$drive/$rest"
    }
    return ($Path -replace '\\', '/')
}

function Record([string]$Group, [bool]$Ok, [string]$Detail) {
    if ($Ok) {
        $script:Results += [pscustomobject]@{ Group = $Group; Detail = $Detail }
        Write-Host "[PASS] $Group $Detail"
    }
    else {
        $script:Failures += [pscustomobject]@{ Group = $Group; Detail = $Detail }
        Write-Host "[FAIL] $Group $Detail"
    }
}

function Assert-Check([string]$Group, [string]$Name, [bool]$Ok, [string]$Actual) {
    if (-not $Ok) {
        $script:Failures += [pscustomobject]@{ Group = $Group; Detail = "$Name ($Actual)" }
        Write-Host "[FAIL] $Group $Name -> $Actual"
    }
    else {
        Write-Host "[ ok ] $Group $Name -> $Actual"
    }
}

# --------------------------------------------------------------------------
# Toolchain
# --------------------------------------------------------------------------
function Resolve-Clang {
    if ($env:QLANG_CLANG -and (Test-Path $env:QLANG_CLANG)) { return $env:QLANG_CLANG }
    $found = Get-Command clang -ErrorAction SilentlyContinue
    if ($found) { return $found.Source }
    $fallback = 'C:\Program Files\mingw64\bin\clang.exe'
    if (Test-Path $fallback) { return $fallback }
    throw 'clang not found: set QLANG_CLANG or put clang on PATH'
}

function Resolve-RustLld {
    if ($env:QLANG_RUST_LLD -and (Test-Path $env:QLANG_RUST_LLD)) { return $env:QLANG_RUST_LLD }
    if ($env:QLANG_LLD -and (Test-Path $env:QLANG_LLD)) { return $env:QLANG_LLD }
    $cached = Join-Path $ToolsDir 'ld.lld.exe'
    if (Test-Path $cached) { return $cached }
    # rustup's llvm-tools ships an ELF-flavor rust-lld; copy it to ld.lld.exe for clang.
    $sysroot = (& rustc --print sysroot).Trim()
    $rustLld = Join-Path $sysroot 'lib\rustlib\x86_64-pc-windows-msvc\bin\rust-lld.exe'
    if (-not (Test-Path $rustLld)) {
        throw 'ELF lld not found: set QLANG_RUST_LLD to an ELF-flavor ld.lld (rust-lld is accepted)'
    }
    Copy-Item $rustLld $cached -Force
    return $cached
}

$Clang = Resolve-Clang
$RustLld = Resolve-RustLld
$CargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $CargoCommand) { throw 'cargo not found on PATH' }
$script:ClangFlags = @(
    '-target', 'thumbv7m-none-eabi', '-mcpu=cortex-m3', '-mthumb',
    '-ffreestanding', '-fno-builtin', '-fno-exceptions', '-fno-unwind-tables',
    '-fno-asynchronous-unwind-tables', '-nostdlib', '-Os', '-g'
)

# --------------------------------------------------------------------------
# ql-runtime bare staticlib. CARGO_TARGET_DIR is pinned to Scratch: never pollute
# the repo checkout.
# --------------------------------------------------------------------------
function Build-BareRuntime([string]$ManifestDir, [string]$TargetDir) {
    Write-Info "cargo build -p ql-runtime --target thumbv7m-none-eabi --no-default-features --features bare --release"
    Write-Info "  (CARGO_TARGET_DIR=$TargetDir, cwd=$ManifestDir)"
    $env:CARGO_TARGET_DIR = $TargetDir
    Push-Location $ManifestDir
    try {
        & $CargoCommand.Source build -p ql-runtime --target thumbv7m-none-eabi --no-default-features --features bare --release 2>&1 |
            Select-Object -Last 3 | ForEach-Object { Write-Info $_ }
        if ($LASTEXITCODE -ne 0) { throw "cargo build ql-runtime(bare) failed in $ManifestDir" }
    }
    finally { Pop-Location }
    $lib = Join-Path $TargetDir 'thumbv7m-none-eabi\release\libql_runtime.a'
    if (-not (Test-Path $lib)) { throw "bare runtime staticlib missing: $lib" }
    return $lib
}

# --------------------------------------------------------------------------
# QEMU resolution and execution
# --------------------------------------------------------------------------
function Resolve-Qemu {
    param([string]$Explicit)

    $candidate = $Explicit
    if (-not $candidate) { $candidate = $env:QLANG_QEMU }
    if ($candidate) {
        if ($candidate -match '\.exe$') {
            if (-not (Test-Path $candidate)) { throw "QLANG_QEMU not found: $candidate" }
            return [pscustomobject]@{ Kind = 'native'; Cmd = $candidate }
        }
        # Not .exe: treat it as a WSL wrapper script that forwards qemu-system-arm args.
        return [pscustomobject]@{ Kind = 'wsl-wrapper'; Wrapper = $candidate }
    }

    $native = Get-Command qemu-system-arm -ErrorAction SilentlyContinue
    if ($native) { return [pscustomobject]@{ Kind = 'native'; Cmd = $native.Source } }

    $probe = @'
q=$(command -v qemu-system-arm 2>/dev/null || true)
if [ -z "$q" ] && [ -x "$HOME/qemu-pkgs/usrroot/usr/bin/qemu-system-arm" ]; then
  q="$HOME/qemu-pkgs/usrroot/usr/bin/qemu-system-arm"
fi
echo "$q"
'@
    $wslQemu = (& wsl -e bash -lc $probe 2>$null | Out-String).Trim()
    if (-not $wslQemu) {
        Write-Info 'QEMU not found. Install qemu-system-arm or set QLANG_QEMU (native binary or WSL wrapper).'
        return $null
    }
    $wrapper = Join-Path $ToolsDir 'qemu-wsl.sh'
    $libDir = ''
    if ($wslQemu -match 'qemu-pkgs/usrroot/usr/bin/') {
        $libDir = ($wslQemu -replace '/usr/bin/qemu-system-arm$', '/usr/lib/x86_64-linux-gnu')
    }
    $lines = @('#!/usr/bin/env bash', '# Generated by platform/bare/qemu-matrix.ps1: WSL user-land QEMU forwarder.', 'set -e')
    if ($libDir) { $lines += "export LD_LIBRARY_PATH=`"$libDir`"" }
    $lines += "exec `"$wslQemu`" `"`$@`""
    Write-TextNoBom $wrapper ($lines -join "`n")
    Write-Info "generated WSL QEMU wrapper: $wrapper"
    return [pscustomobject]@{ Kind = 'wsl-wrapper'; Wrapper = $wrapper }
}

$script:QemuInfo = $null
$script:QemuInfoChecked = $false

function Get-Qemu {
    if (-not $script:QemuInfoChecked) {
        $script:QemuInfo = Resolve-Qemu -Explicit $Qemu
        $script:QemuInfoChecked = $true
        if ($script:QemuInfo) {
            $version = Get-QemuVersion
            Write-Info "QEMU kind=$($script:QemuInfo.Kind) version=$version"
        }
    }
    return $script:QemuInfo
}

function Get-QemuVersion {
    if (-not $script:QemuInfo) { return 'unknown' }
    try {
        if ($script:QemuInfo.Kind -eq 'native') {
            return ((& $script:QemuInfo.Cmd --version 2>&1 | Select-Object -First 1) | Out-String).Trim()
        }
        $w = ConvertTo-WslPath $script:QemuInfo.Wrapper
        return ((& wsl -e bash $w --version 2>&1 | Select-Object -First 1) | Out-String).Trim()
    }
    catch { return 'unknown' }
}

# Raw stdout/stderr capture. Redirecting a native command with `2> file` in PS 5.1
# wraps stderr lines in ErrorRecord text ("wsl.exe : ..." plus a stack trace), which
# would corrupt the channel assertions below. System.Diagnostics.Process keeps the
# streams byte-faithful.
function Invoke-ProcessCapture([string]$FilePath, [string[]]$Arguments) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $quoted = @()
    foreach ($argument in $Arguments) {
        if ($argument -match '[\s"]') {
            $quoted += '"' + ($argument -replace '"', '\"') + '"'
        }
        else {
            $quoted += $argument
        }
    }
    $psi.Arguments = ($quoted -join ' ')
    $process = [System.Diagnostics.Process]::Start($psi)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    return [pscustomobject]@{ Code = $process.ExitCode; Stdout = $stdout; Stderr = $stderr }
}

function Run-Qemu([string]$Elf, [string]$Prefix) {
    $qemu = Get-Qemu
    if (-not $qemu) { throw 'QEMU unavailable' }
    $serial = Join-Path $Scratch "$Prefix.serial.txt"
    $stdoutPath = Join-Path $Scratch "$Prefix.stdout.txt"
    $stderrPath = Join-Path $Scratch "$Prefix.stderr.txt"
    Remove-Item $serial, $stdoutPath, $stderrPath -ErrorAction SilentlyContinue

    if ($qemu.Kind -eq 'native') {
        $qemuArgs = @(
            '-M', 'mps2-an385', '-cpu', 'cortex-m3', '-nographic', '-monitor', 'none',
            '-serial', "file:$serial",
            '-semihosting-config', 'enable=on,target=native',
            '-kernel', $Elf
        )
        Write-Info "qemu-system-arm $($qemuArgs -join ' ')"
        $captured = Invoke-ProcessCapture $qemu.Cmd $qemuArgs
        $serialText = Get-TextOrEmpty $serial
    }
    else {
        # WSL wrapper: never hand QEMU a Windows `file:` path. A wrapper that does
        # not rewrite `file:F:\...` (e.g. a generic .exe forwarder) makes QEMU create
        # a file with a literal Windows-looking name inside its Linux cwd - which is
        # whatever directory wsl.exe inherited (the main checkout root) - a stray
        # untracked file. `-serial stdio` keeps UART bytes in the captured stdout and
        # semihosting text in stderr, so both channels stay byte-faithful and no path
        # translation is needed at all.
        $wrapper = ConvertTo-WslPath $qemu.Wrapper
        $qemuArgs = @(
            '-M', 'mps2-an385', '-cpu', 'cortex-m3', '-nographic', '-monitor', 'none',
            '-serial', 'stdio',
            '-semihosting-config', 'enable=on,target=native',
            '-kernel', (ConvertTo-WslPath $Elf)
        )
        Write-Info "wsl -e bash $wrapper $($qemuArgs -join ' ')"
        $captured = Invoke-ProcessCapture 'wsl.exe' (@('-e', 'bash', $wrapper) + $qemuArgs)
        $serialText = $captured.Stdout
    }

    # Keep the three channels on disk so a failure can be re-read without the script.
    Write-TextNoBom $stdoutPath ($captured.Stdout)
    Write-TextNoBom $stderrPath ($captured.Stderr)
    Write-TextNoBom $serial $serialText
    return [pscustomobject]@{
        Code       = $captured.Code
        Stdout     = $captured.Stdout
        Stderr     = $captured.Stderr
        Serial     = $serialText
        SerialPath = $serial
        StderrPath = $stderrPath
    }
}

function Invoke-Group([string]$Name, [scriptblock]$Body) {
    Write-Group $Name
    try { & $Body }
    catch { Record $Name $false "exception: $($_.Exception.Message)" }
}

# --------------------------------------------------------------------------
# C fixture build: platform sources + example source -> clang -> rust-lld
# --------------------------------------------------------------------------
function Build-CFixture {
    param(
        [string]$Name,
        [string[]]$Sources,
        [string]$RuntimeLib,
        [string[]]$Defines = @()
    )
    $objDir = Join-Path $Scratch "obj-$Name"
    New-Item -ItemType Directory -Force $objDir | Out-Null
    $objs = @()
    $index = 0
    foreach ($source in $Sources) {
        $obj = Join-Path $objDir "unit$index.o"
        $index++
        $flags = $script:ClangFlags + $Defines
        & $Clang @flags -c $source -o $obj
        if ($LASTEXITCODE -ne 0) { throw "clang -c failed: $source" }
        $objs += $obj
    }
    $elf = Join-Path $Scratch "$Name.elf"
    $linkArgs = $script:ClangFlags + @(
        "--ld-path=$RustLld",
        '-T', (Join-Path $RepoRoot 'platform\bare\link.ld'),
        '-Wl,--entry=Reset_Handler', '-Wl,--gc-sections'
    ) + $objs + @($RuntimeLib, '-o', $elf)
    & $Clang @linkArgs
    if ($LASTEXITCODE -ne 0) { throw "link failed: $Name" }
    Write-Info "elf: $elf"
    return $elf
}

function Get-BareRuntimeLib {
    $lib = Join-Path $Scratch 'cargo\thumbv7m-none-eabi\release\libql_runtime.a'
    if (Test-Path $lib) { return $lib }
    return Build-BareRuntime -ManifestDir $RepoRoot -TargetDir (Join-Path $Scratch 'cargo')
}

function Get-BarePlatformSources {
    return @(
        (Join-Path $RepoRoot 'platform\bare\reset.c'),
        (Join-Path $RepoRoot 'platform\bare\builtins.c'),
        (Join-Path $RepoRoot 'platform\bare\semihost.c'),
        (Join-Path $RepoRoot 'platform\bare\mmio.c'),
        (Join-Path $RepoRoot 'platform\bare\vectors.c'),
        (Join-Path $RepoRoot 'platform\bare\timer0.c')
    )
}

function Get-PlatformSources {
    return (Get-BarePlatformSources) + @(Join-Path $RepoRoot 'examples\bare-isr-wake\isr_wake.c')
}

# S5.3b MPU guard-band layout: the build-time default of QL_BARE_STACK_BYTES must
# match ql_stacks.rs (the matrix builds the runtime from the current checkout, so
# the defaults are 2048/256). Slot stride = (slot + guard) rounded up to 32 bytes,
# the Cortex-M3 MPU region granularity.
$script:GuardStackBytes = if ($env:QL_BARE_STACK_BYTES) { [int]$env:QL_BARE_STACK_BYTES } else { 2048 }
$script:GuardBytes = 256
function Get-GuardStride {
    $raw = $script:GuardStackBytes + $script:GuardBytes
    return ((($raw + 31) -shr 5) -shl 5)
}

# --------------------------------------------------------------------------
# ql-driver bare build path (the MMIO examples go through it)
# --------------------------------------------------------------------------
function Resolve-Ql {
    if ($Ql -and (Test-Path $Ql)) { return $Ql }
    $default = Join-Path $RepoRoot 'target\debug\ql.exe'
    if (Test-Path $default) { return $default }
    Write-Info 'building ql CLI (cargo build -p ql-cli)'
    $env:CARGO_TARGET_DIR = (Join-Path $Scratch 'cargo')
    Push-Location $RepoRoot
    try {
        & $CargoCommand.Source build -p ql-cli 2>&1 | Select-Object -Last 2 | ForEach-Object { Write-Info $_ }
        if ($LASTEXITCODE -ne 0) { throw 'cargo build -p ql-cli failed' }
    }
    finally { Pop-Location }
    $built = Join-Path $Scratch 'cargo\debug\ql.exe'
    if (-not (Test-Path $built)) { throw "ql CLI missing: $built" }
    return $built
}

function Build-QlExample([string]$Source, [string]$Name) {
    $ql = Resolve-Ql
    $elf = Join-Path $Scratch "$Name.elf"
    Write-Info "ql build $Source --platform thumbv7m --emit exe -o $elf"
    & $ql build $Source --platform thumbv7m --emit exe --ld-path $RustLld -o $elf 2>&1 |
        ForEach-Object { Write-Info $_ }
    if ($LASTEXITCODE -ne 0) { throw "ql build failed: $Source" }
    if (-not (Test-Path $elf)) { throw "ql build produced no ELF: $elf" }
    return $elf
}

# --------------------------------------------------------------------------
# Groups
# --------------------------------------------------------------------------
function Run-MmioPos {
    $elf = Build-QlExample (Join-Path $RepoRoot 'examples\bare-mmio\positive.ql') 'mmio-pos'
    $result = Run-Qemu $elf 'mmio-pos'
    Assert-Check 'mmio-pos' 'exit==42' ($result.Code -eq 42) "exit=$($result.Code)"
    Assert-Check 'mmio-pos' 'serial~QLANG-MMIO-OK' ($result.Serial -match 'QLANG-MMIO-OK') "serial=[$($result.Serial.Trim())]"
    Assert-Check 'mmio-pos' 'stderr-empty' ([string]::IsNullOrWhiteSpace($result.Stderr)) "stderr=[$($result.Stderr.Trim())]"
    Record 'mmio-pos' (($result.Code -eq 42) -and ($result.Serial -match 'QLANG-MMIO-OK') -and [string]::IsNullOrWhiteSpace($result.Stderr)) 'exit=42, serial=QLANG-MMIO-OK, stderr empty'
}

function Run-MmioNeg {
    $elf = Build-QlExample (Join-Path $RepoRoot 'examples\bare-mmio\negative.ql') 'mmio-neg'
    $result = Run-Qemu $elf 'mmio-neg'
    Assert-Check 'mmio-neg' 'exit==1' ($result.Code -eq 1) "exit=$($result.Code)"
    Assert-Check 'mmio-neg' 'serial-empty' ([string]::IsNullOrWhiteSpace($result.Serial)) "serial=[$($result.Serial.Trim())]"
    Record 'mmio-neg' ($result.Code -eq 1) 'bus fault -> Default_Handler -> SYS_EXIT(1)'
}

# S5.3b2: the .ql sample programs Timer0 (CTRL/RELOAD) and NVIC (ISER0/IPR8) through
# qlrt_mmio_* + the platform timer0 shim, then polls the ISR counter. A pass proves
# the whole device->NVIC->vector(24)->handler path executed for a program whose
# source is .ql, not a C fixture. The negative branches of the sample have their own
# exit codes (8: count != 1, 9: interrupt never arrived), so a stuck IRQ is visible
# instead of hanging the group.
function Run-QlTimerIrq {
    $elf = Build-QlExample (Join-Path $RepoRoot 'examples\bare-mmio\timer0_irq.ql') 'ql-timer-irq'
    $result = Run-Qemu $elf 'ql-timer-irq'
    Assert-Check 'ql-timer-irq' 'exit==42' ($result.Code -eq 42) "exit=$($result.Code)"
    Assert-Check 'ql-timer-irq' 'serial~QLANG-IRQ-OK' ($result.Serial -match 'QLANG-IRQ-OK') "serial=[$($result.Serial.Trim())]"
    Assert-Check 'ql-timer-irq' 'stderr-empty' ([string]::IsNullOrWhiteSpace($result.Stderr)) "stderr=[$($result.Stderr.Trim())]"
    Record 'ql-timer-irq' (($result.Code -eq 42) -and ($result.Serial -match 'QLANG-IRQ-OK') -and [string]::IsNullOrWhiteSpace($result.Stderr)) 'device IRQ reached vector slot 24 and the ISR ran once (exit=42, serial=QLANG-IRQ-OK)'
}

function Run-IsrWake {
    $lib = Get-BareRuntimeLib
    $elf = Build-CFixture -Name 'isr-wake' -Sources (Get-PlatformSources) -RuntimeLib $lib
    $result = Run-Qemu $elf 'isr-wake'
    Assert-Check 'isr-wake' 'exit==0' ($result.Code -eq 0) "exit=$($result.Code)"
    Assert-Check 'isr-wake' 'stderr~PROBE-ISR-WAKE PASS' ($result.Stderr -match 'PROBE-ISR-WAKE PASS') "stderr=[$($result.Stderr.Trim())]"
    Assert-Check 'isr-wake' 'stderr-no-trap' (-not ($result.Stderr -match 'stack overflow|left its own stack slot')) "stderr=[$($result.Stderr.Trim())]"
    Record 'isr-wake' (($result.Code -eq 0) -and ($result.Stderr -match 'PROBE-ISR-WAKE PASS')) 'PendSV preempts the spinner after exception return; waiter resumes from its park site'
}

function Run-GuardWildWrite {
    $lib = Get-BareRuntimeLib
    $stride = Get-GuardStride
    $sources = (Get-BarePlatformSources) + @(Join-Path $RepoRoot 'examples\bare-guard\guard_wild_write.c')
    $defines = @("-DQL_GUARD_STRIDE=$stride")

    # AFTER evidence: the wild write lands in a no-access guard band, so MemManage
    # fires, the runtime prints its diagnosis and exits with the fixed code 3.
    $elf = Build-CFixture -Name 'guard-wild-write' -Sources $sources -RuntimeLib $lib -Defines $defines
    $result = Run-Qemu $elf 'guard-wild-write'
    $stderr = $result.Stderr
    Assert-Check 'guard-wild-write' 'exit==3 (MemManage)' ($result.Code -eq 3) "exit=$($result.Code)"
    Assert-Check 'guard-wild-write' 'stderr~MPU guard violation' ($stderr -match 'MPU guard violation') "stderr=[$($stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'stderr~data access' ($stderr -match 'data access') "stderr=[$($stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'stderr~fault-address-in-SRAM' ($stderr -match 'at 0x2000[0-9a-f]{4}') "stderr=[$($stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'stderr~PROBE-GUARD ARMED' ($stderr -match 'PROBE-GUARD ARMED') "stderr=[$($stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'write-was-trapped' (-not ($stderr -match 'PROBE-GUARD (NO-TRAP|SURVIVED)')) "stderr=[$($stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'serial-empty' ([string]::IsNullOrWhiteSpace($result.Serial)) "serial=[$($result.Serial.Trim())]"
    $trapped = ($result.Code -eq 3) -and ($stderr -match 'MPU guard violation') -and
        ($stderr -match 'at 0x2000[0-9a-f]{4}') -and ($stderr -match 'PROBE-GUARD ARMED') -and
        (-not ($stderr -match 'PROBE-GUARD (NO-TRAP|SURVIVED)')) -and
        [string]::IsNullOrWhiteSpace($result.Serial)

    # Positive control: with the same MPU layout, ordinary stack use and
    # spawn/join must not be caught by the guard regions.
    $legitElf = Build-CFixture -Name 'guard-legit' -Sources $sources -RuntimeLib $lib -Defines ($defines + @('-DPROBE_LEGIT=1'))
    $legit = Run-Qemu $legitElf 'guard-legit'
    Assert-Check 'guard-wild-write' 'legit-exit==0' ($legit.Code -eq 0) "exit=$($legit.Code)"
    Assert-Check 'guard-wild-write' 'legit~PROBE-GUARD LEGIT PASS' ($legit.Stderr -match 'PROBE-GUARD LEGIT PASS') "stderr=[$($legit.Stderr.Trim())]"
    Assert-Check 'guard-wild-write' 'legit-no-false-trap' (-not ($legit.Stderr -match 'MPU guard violation|hard fault')) "stderr=[$($legit.Stderr.Trim())]"
    $legitOk = ($legit.Code -eq 0) -and ($legit.Stderr -match 'PROBE-GUARD LEGIT PASS') -and
        (-not ($legit.Stderr -match 'MPU guard violation|hard fault'))

    Record 'guard-wild-write' ($trapped -and $legitOk) `
        "wild write into the guard band traps as MemManage (exit=3, fault address), while normal stack access still runs"
}

function Run-NegativeControl([string]$Name, [int]$Nc, [string]$Expected) {
    $lib = Get-BareRuntimeLib
    $elf = Build-CFixture -Name $Name -Sources (Get-PlatformSources) -RuntimeLib $lib -Defines @("-DNC=$Nc")
    $result = Run-Qemu $elf $Name
    Assert-Check $Name 'exit==2' ($result.Code -eq 2) "exit=$($result.Code)"
    Assert-Check $Name "stderr~$Expected" ($result.Stderr -match [regex]::Escape($Expected)) "stderr=[$($result.Stderr.Trim())]"
    Record $Name (($result.Code -eq 2) -and ($result.Stderr -match [regex]::Escape($Expected))) 'expected failure: proves qlrt_task_wake (not the IRQ itself) resumes the waiter'
}

function Run-R1Regression {
    $baselineDir = Join-Path $Scratch 'baseline'
    $added = $false
    if (-not (Test-Path $baselineDir)) {
        Write-Info "git worktree add --detach $baselineDir $BaselineCommit"
        & git -C $RepoRoot worktree add --detach $baselineDir $BaselineCommit 2>&1 | ForEach-Object { Write-Info $_ }
        if ($LASTEXITCODE -ne 0) { throw "git worktree add failed for $BaselineCommit" }
        $added = $true
    }
    try {
        $baseLib = Join-Path $Scratch 'cargo-baseline\thumbv7m-none-eabi\release\libql_runtime.a'
        if (-not (Test-Path $baseLib)) {
            $baseLib = Build-BareRuntime -ManifestDir $baselineDir -TargetDir (Join-Path $Scratch 'cargo-baseline')
        }
        # Fixture and platform sources stay at the fixed revision; only ql-runtime is
        # rolled back, which isolates the R1 regression. The current vectors.c routes
        # slots 3/4 to HardFault_Handler/MemManage_Handler from ql-runtime (S5.3b),
        # which the pre-fix library does not export; these stubs keep the pre-fix
        # wiring (both funnel into Default_Handler, like the old 16-entry table) so
        # that the rest of the current platform still builds against the old runtime.
        $faultStubs = Join-Path $Scratch 'r1-fault-stubs.c'
        $stubBody = @'
void Default_Handler(void);
void HardFault_Handler(void) { Default_Handler(); }
void MemManage_Handler(void) { Default_Handler(); }
'@
        Set-Content -Path $faultStubs -Value $stubBody -Encoding ASCII
        $elf = Build-CFixture -Name 'r1-baseline' -Sources ((Get-PlatformSources) + @($faultStubs)) -RuntimeLib $baseLib
        $result = Run-Qemu $elf 'r1-baseline'
        Assert-Check 'r1-regression' 'exit==0 (trap uses SYS_EXIT 0)' ($result.Code -eq 0) "exit=$($result.Code)"
        Assert-Check 'r1-regression' 'stderr~stack overflow' ($result.Stderr -match 'stack overflow') "stderr=[$($result.Stderr.Trim())]"
        Assert-Check 'r1-regression' 'serial-empty' ([string]::IsNullOrWhiteSpace($result.Serial)) "serial=[$($result.Serial.Trim())]"
        Record 'r1-regression' (($result.Code -eq 0) -and ($result.Stderr -match 'stack overflow')) 'pre-fix: exit 0 but stderr has the trap -> checking only the exit code would report a false pass'
    }
    finally {
        if ($added -and -not $KeepBaselineWorktree) {
            Write-Info "git worktree remove --force $baselineDir"
            & git -C $RepoRoot worktree remove --force $baselineDir 2>&1 | ForEach-Object { Write-Info $_ }
        }
    }
}

# --------------------------------------------------------------------------
# Main
# --------------------------------------------------------------------------
Write-Host "repo:    $RepoRoot"
Write-Host "scratch: $Scratch"
Write-Host "clang:   $Clang"
Write-Host "lld:     $RustLld"
Write-Host "mode:    $Mode"

switch ($Mode) {
    'All' {
        Invoke-Group 'mmio-pos' { Run-MmioPos }
        Invoke-Group 'mmio-neg' { Run-MmioNeg }
        Invoke-Group 'ql-timer-irq' { Run-QlTimerIrq }
        Invoke-Group 'isr-wake' { Run-IsrWake }
        Invoke-Group 'nc1' { Run-NegativeControl 'nc1' 1 'PROBE-NC-NO-IRQ PASS (exit 2)' }
        Invoke-Group 'nc2' { Run-NegativeControl 'nc2' 2 'PROBE-NC-NO-WAKE PASS (exit 2)' }
        Invoke-Group 'r1-regression' { Run-R1Regression }
        Invoke-Group 'guard-wild-write' { Run-GuardWildWrite }
    }
    'MmioPos' { Invoke-Group 'mmio-pos' { Run-MmioPos } }
    'MmioNeg' { Invoke-Group 'mmio-neg' { Run-MmioNeg } }
    'QlTimerIrq' { Invoke-Group 'ql-timer-irq' { Run-QlTimerIrq } }
    'IsrWake' { Invoke-Group 'isr-wake' { Run-IsrWake } }
    'Nc1' { Invoke-Group 'nc1' { Run-NegativeControl 'nc1' 1 'PROBE-NC-NO-IRQ PASS (exit 2)' } }
    'Nc2' { Invoke-Group 'nc2' { Run-NegativeControl 'nc2' 2 'PROBE-NC-NO-WAKE PASS (exit 2)' } }
    'R1Regression' { Invoke-Group 'r1-regression' { Run-R1Regression } }
    'GuardWildWrite' { Invoke-Group 'guard-wild-write' { Run-GuardWildWrite } }
}

Write-Host ''
if ($script:Failures.Count -eq 0) {
    Write-Host "SUMMARY: all groups passed ($($script:Results.Count) groups)"
    exit 0
}
Write-Host "SUMMARY: $($script:Failures.Count) failure(s)"
foreach ($failure in $script:Failures) {
    Write-Host "  - $($failure.Group): $($failure.Detail)"
}
exit 1
