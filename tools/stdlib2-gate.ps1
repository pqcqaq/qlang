<#
.SYNOPSIS
    stdlib2 结构门禁（M2）。

.DESCRIPTION
    检查项（任何一项失败 → 逐条打印，exit 1）：

      (1) stdlib2 里除 packages/host 之外没有 `extern`；
      (2) host/abi/host-v1.abi 的生成物是最新的
          （cargo run --manifest-path host/abi-gen/Cargo.toml --
            host/abi/host-v1.abi --out . --check）；
      (3) stdlib2/qlang.toml 的 members 与 packages/ 下的目录一一对应；
      (4) 每个声明的包都有 src/lib.ql；
      (5) std.core 镜像的 E* 错误码与 std.host 生成物逐条一致；
      (6) stdlib2/packages/host/src/lib.ql 以 abi-gen 的生成物开头
          （防止手改生成段；允许在其后追加「M2 手写补层」）。

    第 (5)(6) 项是 M2 额外加的一致性检查：设计文档要求 errno 与 host ABI 单源，
    而 M2 的 host 包在生成物之后还有一段手写 wrapper，所以需要这两个守卫。

.PARAMETER RepoRoot
    仓库根目录；缺省 = 脚本所在目录的上一级。

.PARAMETER SkipAbiGen
    跳过第 (2) 项（没有 cargo 的离线环境用）。跳过会打印 SKIP，且不算「通过」，
    门禁结论里会明确说明；CI 不要带这个开关。

.EXAMPLE
    pwsh -NoProfile -File tools/stdlib2-gate.ps1

.NOTES
    只读检查，不修改任何文件；不编译 Qlang 源码。
#>
[CmdletBinding()]
param(
    [string]$RepoRoot = "",
    [switch]$SkipAbiGen
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($RepoRoot)) {
    $RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
}
$RepoRoot = (Resolve-Path -LiteralPath $RepoRoot).Path

$stdlib2Root = Join-Path $RepoRoot "stdlib2"
$packagesRoot = Join-Path $stdlib2Root "packages"
$workspaceManifest = Join-Path $stdlib2Root "qlang.toml"
$abiFile = "host/abi/host-v1.abi"
$abiGenManifest = "host/abi-gen/Cargo.toml"
$generatedHost = Join-Path $RepoRoot "host/abi-gen/out/std.host/src/lib.ql"
$hostPackageStub = Join-Path $stdlib2Root "packages/host/src/lib.ql"
$coreStub = Join-Path $stdlib2Root "packages/core/src/lib.ql"

$script:failures = New-Object System.Collections.Generic.List[string]
$script:passed = New-Object System.Collections.Generic.List[string]
$script:skipped = New-Object System.Collections.Generic.List[string]

function Add-Failure([string]$check, [string]$message) {
    $script:failures.Add("[$check] $message") | Out-Null
}

function Read-Utf8([string]$path) {
    return [System.IO.File]::ReadAllText($path, (New-Object System.Text.UTF8Encoding($false)))
}

function Normalize-Slashes([string]$path) {
    return $path.Trim().Replace("\", "/").TrimEnd("/")
}

# --- (1) no extern outside packages/host ------------------------------------

$externChecks = 0
if (-not (Test-Path -LiteralPath $packagesRoot -PathType Container)) {
    Add-Failure "1" "缺少目录 stdlib2/packages"
} else {
    $packageDirs = @(Get-ChildItem -LiteralPath $packagesRoot -Directory | Sort-Object Name)
    foreach ($packageDir in $packageDirs) {
        if ($packageDir.Name -eq "host") {
            continue
        }
        $externChecks += 1
        $scopes = @()
        foreach ($scopeName in @("src", "tests")) {
            $scopePath = Join-Path $packageDir.FullName $scopeName
            if (Test-Path -LiteralPath $scopePath -PathType Container) {
                $scopes += @(Get-ChildItem -LiteralPath $scopePath -Recurse -File -Filter "*.ql")
            }
        }
        foreach ($source in $scopes) {
            $lines = (Read-Utf8 $source.FullName) -split "`n"
            for ($lineIndex = 0; $lineIndex -lt $lines.Count; $lineIndex++) {
                # 只查代码部分：Qlang 的 /// 与 // 注释里出现乙「extern」（文档讲规则时）
                # 不算违规。
                $code = $lines[$lineIndex]
                $commentAt = $code.IndexOf("//")
                if ($commentAt -ge 0) {
                    $code = $code.Substring(0, $commentAt)
                }
                if ($code -match '\bextern\b') {
                    $relative = $source.FullName.Substring($RepoRoot.Length + 1).Replace("\", "/")
                    Add-Failure "1" "L2 包不允许 extern：${relative}:$($lineIndex + 1)（只有 packages/host 可以）"
                }
            }
        }
    }
    if ($packageDirs.Count -eq 0) {
        Add-Failure "1" "stdlib2/packages 下没有包目录"
    }
}
if ($script:failures.Count -eq 0) {
    $script:passed.Add("1") | Out-Null
}

# --- (2) abi-gen --check ----------------------------------------------------

if ($SkipAbiGen) {
    $script:skipped.Add("2") | Out-Null
    Write-Host "[SKIP] (2) abi-gen --check（-SkipAbiGen）" -ForegroundColor Yellow
} else {
    $before = $script:failures.Count
    Push-Location -LiteralPath $RepoRoot
    $abiOutput = @()
    $abiExit = 1
    try {
        $abiOutput = @(& cargo run --manifest-path $abiGenManifest -- $abiFile --out . --check 2>&1)
        $abiExit = $LASTEXITCODE
    } catch {
        $abiOutput = @($_ | Out-String)
        $abiExit = 1
    } finally {
        Pop-Location
    }
    if ($abiExit -ne 0) {
        Add-Failure "2" "abi-gen --check 失败（exit $abiExit）。重新生成：cargo run --manifest-path $abiGenManifest -- $abiFile --out .（输出：$(($abiOutput | Out-String).Trim())）"
    }
    if ($script:failures.Count -eq $before) {
        $script:passed.Add("2") | Out-Null
    }
}

# --- (3) workspace members <-> package directories --------------------------

$members = @()
if (-not (Test-Path -LiteralPath $workspaceManifest -PathType Leaf)) {
    Add-Failure "3" "缺少 stdlib2/qlang.toml"
} else {
    $inMembers = $false
    foreach ($line in ((Read-Utf8 $workspaceManifest) -split "`n")) {
        $current = $line
        if (-not $inMembers) {
            if ($current -match '^\s*members\s*=\s*\[') {
                $inMembers = $true
                $current = $current.Substring($current.IndexOf("[") + 1)
            } else {
                continue
            }
        }
        foreach ($match in [regex]::Matches($current, '"([^"]+)"')) {
            $members += $match.Groups[1].Value
        }
        if ($current -match '\]') {
            $inMembers = $false
        }
    }

    $declared = @($members | ForEach-Object { Normalize-Slashes $_ } | Sort-Object -Unique)
    $actual = @()
    if (Test-Path -LiteralPath $packagesRoot -PathType Container) {
        $actual = @(Get-ChildItem -LiteralPath $packagesRoot -Directory | ForEach-Object {
                Normalize-Slashes ("packages/" + $_.Name)
            } | Sort-Object)
    }

    if ($declared.Count -eq 0) {
        Add-Failure "3" "stdlib2/qlang.toml 的 members 为空"
    }
    foreach ($entry in $declared) {
        if ($actual -notcontains $entry) {
            Add-Failure "3" "members 里声明了不存在的包目录：$entry（stdlib2/qlang.toml）"
        }
    }
    foreach ($entry in $actual) {
        if ($declared -notcontains $entry) {
            Add-Failure "3" "目录存在但没有在 members 里声明：$entry（补进 stdlib2/qlang.toml）"
        }
    }
}

if (($members | Measure-Object).Count -ge 0 -and -not ($script:failures | Where-Object { $_ -like "[3]*" })) {
    if ($members.Count -gt 0) {
        $script:passed.Add("3") | Out-Null
    }
}

# --- (4) every declared package has src/lib.ql ------------------------------

$checkedPackages = 0
foreach ($entry in $members) {
    $packageDirectory = Join-Path $stdlib2Root ($entry -replace "/", [System.IO.Path]::DirectorySeparatorChar)
    $librarySource = Join-Path $packageDirectory "src/lib.ql"
    $checkedPackages += 1
    if (-not (Test-Path -LiteralPath $librarySource -PathType Leaf)) {
        Add-Failure "4" "包缺少 src/lib.ql：$entry"
    }
    $packageManifest = Join-Path $packageDirectory "qlang.toml"
    if (-not (Test-Path -LiteralPath $packageManifest -PathType Leaf)) {
        Add-Failure "4" "包缺少 qlang.toml：$entry"
    }
}
if ($checkedPackages -eq 0) {
    Add-Failure "4" "没有可检查的包（members 为空）"
}
if (-not ($script:failures | Where-Object { $_ -like "[4]*" })) {
    $script:passed.Add("4") | Out-Null
}

# --- (5) core errno mirror == host generated errno --------------------------

$errnoPattern = '^\s*pub const (E[A-Z0-9_]+): Int = (-?\d+)\s*$'
if (-not (Test-Path -LiteralPath $generatedHost -PathType Leaf)) {
    Add-Failure "5" "缺少生成物 host/abi-gen/out/std.host/src/lib.ql（先跑 abi-gen）"
} elseif (-not (Test-Path -LiteralPath $coreStub -PathType Leaf)) {
    Add-Failure "5" "缺少 stdlib2/packages/core/src/lib.ql"
} else {
    $hostErrnos = @{}
    foreach ($line in ((Read-Utf8 $generatedHost) -split "`n")) {
        $errnoMatch = [regex]::Match($line, $errnoPattern)
        if ($errnoMatch.Success) {
            $hostErrnos[$errnoMatch.Groups[1].Value] = [int]$errnoMatch.Groups[2].Value
        }
    }
    $coreErrnos = @{}
    foreach ($line in ((Read-Utf8 $coreStub) -split "`n")) {
        $errnoMatch = [regex]::Match($line, $errnoPattern)
        if ($errnoMatch.Success) {
            $coreErrnos[$errnoMatch.Groups[1].Value] = [int]$errnoMatch.Groups[2].Value
        }
    }
    if ($hostErrnos.Count -eq 0) {
        Add-Failure "5" "std.host 生成物里没有解析到 E* 常量"
    }
    foreach ($name in ($hostErrnos.Keys | Sort-Object)) {
        if (-not $coreErrnos.ContainsKey($name)) {
            Add-Failure "5" "std.core 缺少错误码 $name（host 生成物里有，值 $($hostErrnos[$name])）"
        } elseif ($coreErrnos[$name] -ne $hostErrnos[$name]) {
            Add-Failure "5" "错误码 $name 不一致：std.core=$($coreErrnos[$name])，std.host=$($hostErrnos[$name])"
        }
    }
}
if (-not ($script:failures | Where-Object { $_ -like "[5]*" })) {
    $script:passed.Add("5") | Out-Null
}

# --- (6) host package starts with the generated stub ------------------------

if (-not (Test-Path -LiteralPath $generatedHost -PathType Leaf)) {
    Add-Failure "6" "缺少生成物 host/abi-gen/out/std.host/src/lib.ql（先跑 abi-gen）"
} elseif (-not (Test-Path -LiteralPath $hostPackageStub -PathType Leaf)) {
    Add-Failure "6" "缺少 stdlib2/packages/host/src/lib.ql"
} else {
    $generatedText = (Read-Utf8 $generatedHost).Replace("`r`n", "`n")
    $packageText = (Read-Utf8 $hostPackageStub).Replace("`r`n", "`n")
    if (-not $packageText.StartsWith($generatedText)) {
        Add-Failure "6" "stdlib2/packages/host/src/lib.ql 的生成段与 abi-gen 生成物不一致（不要手改生成段）。重新生成：cargo run --manifest-path $abiGenManifest -- $abiFile --out ."
    }
}
if (-not ($script:failures | Where-Object { $_ -like "[6]*" })) {
    $script:passed.Add("6") | Out-Null
}

# --- summary ----------------------------------------------------------------

Write-Host ""
Write-Host "stdlib2-gate: repo = $RepoRoot"
Write-Host ("  (1) extern 位置          : {0}" -f $(if ($script:passed -contains "1") { "PASS" } else { "FAIL" }))
Write-Host ("  (2) abi-gen --check      : {0}" -f $(if ($script:passed -contains "2") { "PASS" } elseif ($script:skipped -contains "2") { "SKIP" } else { "FAIL" }))
Write-Host ("  (3) 包清单 vs 目录       : {0}" -f $(if ($script:passed -contains "3") { "PASS" } else { "FAIL" }))
Write-Host ("  (4) 每包 src/lib.ql      : {0}" -f $(if ($script:passed -contains "4") { "PASS" } else { "FAIL" }))
Write-Host ("  (5) errno 镜像一致性     : {0}" -f $(if ($script:passed -contains "5") { "PASS" } else { "FAIL" }))
Write-Host ("  (6) host 生成段未被手改  : {0}" -f $(if ($script:passed -contains "6") { "PASS" } else { "FAIL" }))
Write-Host ""

if ($script:failures.Count -gt 0) {
    Write-Host "stdlib2-gate: FAILED（$($script:failures.Count) 项失败）" -ForegroundColor Red
    foreach ($failure in $script:failures) {
        Write-Host "  - $failure" -ForegroundColor Red
    }
    Write-Host ""
    exit 1
}

$total = 6
$passedCount = $script:passed.Count
$skippedCount = $script:skipped.Count
if ($skippedCount -gt 0) {
    Write-Host "stdlib2-gate: OK（$passedCount/$total 项通过，$skippedCount 项 SKIP——SKIP 不算通过，CI 不要带 -SkipAbiGen）" -ForegroundColor Yellow
} else {
    Write-Host "stdlib2-gate: OK（$passedCount/$total 项通过）" -ForegroundColor Green
}
exit 0
