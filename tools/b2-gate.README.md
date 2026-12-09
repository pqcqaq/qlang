# b2-gate.ps1 —— B2 S3 双跑门禁 + golden 基线

一条命令跑完 B2 前端交付的**严格门禁**：oracle 等值（步骤 A）、golden 基线
（步骤 D）、确定性复跑（步骤 B）、双跑 `.ll` 逐字节等值（步骤 C），最后把
数字、耗时、verdict 写进报告。任何判据失败 → 退出码非 0，并在汇总里点名。

它**不**重新实现差分逻辑：oracle 等值、dump 写入/比较全部委托给既有的
`tools/frontend-diff.ps1`；本脚本只做编排、验收判据、`.ll` 对比、golden 快照
与报告。因此 `frontend-diff.ps1` 的语料/lock/oracle 行为变化会自动继承。

- 计划出处：`docs/plans/2026-12-08-b2-stage2-plan.md` 第 280–286 行（S3），
  以及第 181–197 行 §3.3（qlf 默认路径/产物名）。
- 只写不跑：本脚本是门禁工具，实现与自测都不触发真编译；编译/验收由 tester
  执行（见文末「给 tester 的验证命令」）。
- 零 CI：仓库没有 CI 流水线，golden 基线**不进 git**（落在 `target/b2-gate/`
  下），轮换靠「跑一次生成 → 人工复核 → 如果需要基线化再另行讨论入库」，见
  「golden 轮换流程」。

## 快速开始

```powershell
# 默认 = 全量严格门禁：tier=all、stage=all、repeat=2、golden 模式
pwsh -NoProfile -File tools/b2-gate.ps1

# 只看会执行什么（不建目录、不跑任何子进程）
pwsh -NoProfile -File tools/b2-gate.ps1 -DryRun      # 等价 -WhatIf

# 冒烟：只跑 T0、限 20 个文件、跳过确定性复跑（适合改脚本后自检）
pwsh -NoProfile -File tools/b2-gate.ps1 -Tier T0 -Limit 20 -Repeat 1

# 显式 golden 生成/刷新（仍要求步骤 A 全量通过）
pwsh -NoProfile -File tools/b2-gate.ps1 -RefreshGolden

# 已有 baseline 时强制走比对（baseline 缺失会 fail，而不是自动生成）
pwsh -NoProfile -File tools/b2-gate.ps1 -OracleMode compare

# golden 基线缺失但步骤 A 通过时，默认会生成；想只审不生成就加 -OracleMode compare
```

退出码：`0` 通过（含 `pass-with-skips`）；`1` 有步骤 fail/error；`2` 参数或
环境错误（脚本自身用法错误、`-OutDir` 非法等）。

## 参数

| 参数 | 默认 | 说明 |
| --- | --- | --- |
| `-Tier` | `all` | `all`/`T0`…`T4`，透传 `frontend-diff -Tier`（`-Limit` 只对全量判据有意义） |
| `-Stage` | `all` | `all`/`tokens`/`span`/`ast`/`hir`，透传 `frontend-diff -Stage` |
| `-Repeat` | `2` | 步骤 B 的独立进程复跑次数；`1` = 跳过确定性、verdict 最多 `pass-with-skips` |
| `-OracleMode` | `golden` | `golden`：baseline 存在则逐 stage 比对，缺失且步骤 A 通过则生成；`compare`：baseline 缺失即 fail |
| `-OutDir` | `target/b2-gate` | 相对仓库根或绝对路径；报告/日志/IR/golden 都落这里 |
| `-QlfExe` | 自动解析 | selfhost qlf 可执行文件；不传按「步骤 A 报告 `qlang.exe` → golden manifest → 默认搜索」 |
| `-QlExe` | 自动解析 | 步骤 C 用的 `ql.exe`；不传搜索 `target/debug/ql.exe`、`target/release/ql.exe`、PATH |
| `-Frontend` | `selfhost` | `rust`：步骤 C 只构建 rust 侧、比较记 skipped（验收不完整，verdict 会体现） |
| `-Limit` | `0` | 透传 `frontend-diff -Limit`（文件数上限，0=全量）；`>0` 时不做 3668 全量判据 |
| `-ExpectedItems` | `3668` | 全量 oracle item 数判据；语料变化需同步（当前 917 行 × 4 stage） |
| `-ExpectModules` | `13` | 步骤 C 要求的最少模块源文件数（见「13 模块清单」） |
| `-IrMode` | `package` | `package`：整包单编译单元出 `.ll`；`per-file`：逐模块实验模式（见限制） |
| `-DetTier` | `T0` | 步骤 B 的抽样 tier（`all` 表示全量） |
| `-HarnessOracleMode` | `auto` | 步骤 B 透传给 harness 的 `-OracleMode`（决定 oracle 从哪来） |
| `-RefreshGolden` | 关 | 忽略已有 baseline 强制重建（生成前仍要求步骤 A 通过且全量） |
| `-KeepWork` | 关 | 保留 harness 的逐项工作目录（debug 用；否则跑完清理 `work/`） |
| `-DryRun` / `-WhatIf` | — | 打印路径解析结果与全部将执行命令，退出 0 |
| `-SelfTest` | — | 内置小自测（进程封装/首差定位/flat 名/CSV），不访问仓库状态 |

`-OutDir` 下布局：

```
report.json             机读报告（schema=b2-gate-report/1：步骤/数字/耗时/verdict）
summary.csv             步骤汇总（id,title,status,elapsedMs,items,pass,diff,error,detail）
logs/b2-gate.log        总日志；logs/step-<id>.log 每次子进程的 stdout/stderr 全量
oracle-report.json      frontend-diff 原始报告（步骤 A 的权威证据，也复制 .md）
oracle/summary.csv      harness 汇总
harness/oracle/…        步骤 A 的 harness 工作目录（-KeepWork 保留 work/）
harness/determinism/…   步骤 B 每次复跑的 harness 输出
harness/golden-<stage>/… 步骤 D 每 stage 的 harness 输出
golden/<stage>/*.qlfe   逐 stage golden dump（见「为什么每 stage 一个目录」）
golden/manifest.json    baseline 清单（sha256/bytes/corpus/qlf/harness 版本指纹）
ir/rust/selfhost-frontend.ll      步骤 C rust 前端产物
ir/selfhost/selfhost-frontend.ll  步骤 C selfhost 前端产物
```

## 判据（a–e）

### a) oracle 等值（`frontend-diff -Tier all -Stage all`）

- 调 `tools/frontend-diff.ps1 -OracleMode auto`，把其 report.json 复制到 `-OutDir`。
- 全量（`Tier=all`、`Stage=all`、`Limit=0`）判据：`items == -ExpectedItems(3668)`、
  `pass == items`、`diff == 0`、`known == 0`、`updated == 0`、`error == 0`、
  `integrity.ok == true`、`aborted == false`。任何一项不满足 → fail。
- 非全量：只要 `diff/known/updated/error == 0` 且 `pass == items`（不做 3668 判据）。
- 建立 `(file|stage) → oracleSha` 映射，供步骤 D 生成 golden 时交叉核对。
- 失败时把 harness 报告的 `failures[]` 前若干条写进 detail/log。

### b) 确定性（`-Repeat N`）

- 仅当 `N >= 2` 且步骤 A 通过时执行（A 失败则 skipped，理由写明）。
- 对 `-DetTier`（默认 `T0`）子集跑 N 次**独立进程**的 harness（每次独立 `-OutRoot`，
  不复用缓存），逐项比较 `(status, oracleSha, qlangSha, baselineSha, firstDiffOffset)`。
- 任一项跨 run 不一致，或 item 数不一致 → fail，detail 给首个差异 key；全一致 →
  pass，metrics 记 `runs=N`、`itemsPerRun`、`compared`。
- 注意成本：`Repeat=2` 的 T0 子集约等于多跑两遍 T0（全量则建议先用 `-Limit`
  冒烟，再决定是否 `-DetTier all`）。这与 harness 自带的 `-Repeat`（进程内同 run
  重复）互补：本步骤验证的是**跨进程**稳定性。

### c) 双跑 `.ll` 等值

- 前置：`ql.exe`（`-QlExe` 或自动解析）与 qlf（步骤 A 报告里的 qlang.exe，或
  `-QlfExe`，或默认 `selfhost/frontend/target/ql/debug/main.exe`）。
- rust 侧：`ql build selfhost/frontend --frontend=rust`，随后把
  `selfhost/frontend/target/ql/debug/main.ll` 复制到
  `<OutDir>/ir/rust/selfhost-frontend.ll`
- selfhost 侧：`ql build selfhost/frontend --frontend=selfhost --qlf <qlf>`，同样把
  `selfhost/frontend/target/ql/debug/main.ll` 复制到
  `<OutDir>/ir/selfhost/selfhost-frontend.ll`
  （CLI 的 `--emit llvm-ir -o <file>` 对 package 解析出的多 target 会直接报错，
  见 report 缺口 1，因此步骤 C 改为默认构建 + 复制产物。）
- 两侧完成后按 **SHA256 + 逐字节** 比较（不信任工具自报）；0 差异 → pass。
  有差异 → fail，给**首差偏移**（hex 定位，二进制安全）、两侧 ±40 字节 hex 窗口、
  两侧 ±3 行 UTF-8 文本上下文。
- 模块数（`selfhost/frontend/src/*.ql`）少于 `-ExpectModules`（默认 13）→ fail；
  `package` 模式下要求两个 `.ll` 都存在且非空。
- 为什么用整包而不是逐模块：`ql build` 对包内 `import` 的 sibling 模块会**合并进
  build unit**，单文件构建不做包内 import 解析（见 `crates/ql-driver/src/build.rs`
  `build_with_sibling_merge`）。所以「13 个模块」在验收上的等价物是**整包单编译
  单元**——它恰好覆盖全部 13 个语义模块，这也是 `.ll` 能整文件逐字节比的原因。
- `-Frontend rust`：只构建 rust 侧、比较记 skipped（用于排查 rust 侧构建本身）。

### d) golden 基线

- `-OracleMode golden`：
  - **baseline 不存在**（或 `-RefreshGolden`）：要求 `fullScale` 且步骤 A 通过，
    否则 fail/skip（拒绝把非 oracle 等值的输出冻结为基线）。逐 stage 调
    `frontend-diff -OracleMode golden -GoldenDir <OutDir>/golden/<stage> -UpdateGolden -ConfirmUpdate`；
    每个 stage 要求 `updated == items == 步骤 A 同 stage 项数`；逐文件 sha 必须与
    qlf 输出 sha、以及步骤 A 的 oracleSha 三方一致（`-OracleMode golden` 下
    harness 不跑 oracle，所以 oracle 交叉核对放在这里做）。最后写
    `golden/manifest.json`。
  - **baseline 存在**：先校验 manifest（schema、`complete`、`baselineItems ==
    files 数`、stages 覆盖当前 stage、corpus sha256 与当前语料一致、每个 golden
    文件存在且 sha256 匹配、每 stage 文件数 == 该 stage 期望数），再逐 stage 用
    harness `-OracleMode golden`（不带 Update）复跑：`items == 期望`、
    `diff/error/known == 0`、`baselineSha == manifest sha`。不一致 → fail 并列出
    具体 `(stage, file, 期望 sha, 实际 sha)`。
- `-OracleMode compare`：只走比对路径；baseline 缺失 → fail（提示先跑 golden 模式
  或 `-RefreshGolden`），不会静默生成。
- manifest 关键字段：`schema=b2-gate-golden/1`、`gateVersion`、`generatedAtUtc`、
  `source`、`selection`、`complete`、`baselineItems`、`stages`、`perStage`、
  `corpus{path,sha256,lines}`、`oracle{exe,sha256,mode}`、`qlf{path,sha256}`、
  `harness{path,sha256}`、`repo{head,branch}`、`oracleReportSha256`、
  `files[{stage,file,goldenName,sha256,bytes,oracleSha256}]`。manifest 只存引擎与
  语料指纹，不存时间戳之外的环境路径假设。

**为什么每 stage 一个目录**：`frontend-diff.ps1` 的 golden 文件名由 relpath 推导，
不含 stage（`Get-FlatDumpName` = `rel.replace('/', '_') + '.qlfe'`）。`-Stage all`
会把 4 个 stage 写到同一个文件名、互相覆盖。门禁因此逐 stage 调用 harness，每个
stage 独立 `golden/<stage>/` 目录；manifest 里仍按 `(stage, file)` 记账。这是本脚本
对既有 harness 的适配，不是重复实现。

### e) 报告

- `report.json`：`schema/gateVersion/generatedAtUtc/startedAtUtc/params/repo/tools/
  scale/steps/summary/artifacts/golden/corpus`；`steps[]` 含 `id/title/status/
  elapsedMs/detail/metrics`；`summary` 含 `verdict/exitCode/strict/steps/passed/
  failed/skipped/elapsedMs/failures[]`。
- `summary.csv`：同步骤表，detail 做 CSV 转义（Excel 可直接开）。
- `logs/b2-gate.log` + `logs/step-<id>.log`：每次子进程调用的完整命令行、exit、
  stdout/stderr。
- verdict：任一步 `fail/error` → `fail`，exit 1；有 `skipped`（如 `-Repeat 1`、
  `-Frontend rust`）→ `pass-with-skips`，exit 0；否则 `pass`，exit 0。
- 失败时汇总表与日志都会点名具体步骤和首个差异（oracle failure item / golden
  `(stage,file)` / 确定性 run+key / `.ll` 首差偏移）。

## 13 模块清单

步骤 C 的模块门数来自 `selfhost/frontend/src/*.ql`（当前 14 个：13 个语义模块 +
`wire.ql` 分派层，后者是 B2 s2 新增的 wire 层，不计入 13）。清单与理由写在这里
而不是硬编码路径，原因：

1. 计划 `docs/plans/2026-12-08-b2-stage2-plan.md` 第 43 行记录第一阶段
   **13 个源文件 / 787,313B**，I5 随后加入 `wire.ql`（4 线分派层）；
2. 阶段的验收对象是**整包编译单元**（见 c 的合并说明），模块清单会随 S2/S3
   结构调整，门禁按 glob 计数 + 下限（`-ExpectModules 13`）比硬编码名单更稳；
3. 清单事实来源就是 `selfhost/frontend/src/` 目录本身；`-DryRun` 会打印当前计数。

若 S3 之后模块数变化，调 `-ExpectModules` 即可，无需改脚本逻辑。

## golden 轮换流程

1. **首次生成**（B2 收尾，步骤 A 必须全量 3668/3668 通过）：
   `pwsh -NoProfile -File tools/b2-gate.ps1`（默认就生成；`-RefreshGolden` 强制重建）。
2. **人工复核**：看 `report.json` 步骤 d 的 `metrics.written`、`golden/manifest.json`
   的 `files[]`、`baselineItems == 3668`、每 stage 项数 917；抽查 1–2 个 `.qlfe` 文本。
3. **冻结方式**：`-OutDir` 默认在 `target/` 下（不入 git）；是否把
   `golden/` + `manifest.json` 复制进版本库由 lead 决定（零 CI 下建议作为 release
   artifact / 随 patch 附上，避免 3668 个文本 dump 进仓库）。如果要入库，只复制
   `golden/` 与 `manifest.json`，并在提交说明里写明 qlf/ql sha 和 HEAD。
4. **复跑比对**：以后每次门禁自动走 compare；golden 与当前 `selfhost` 输出的
   diff 就是回归信号。
5. **轮换（有意变更语义时）**：先确认步骤 A/B/C 全绿、diff 来自预期变更，再
   `-RefreshGolden` 重建（或 `-OracleMode golden` 但删掉旧目录）；**绝不**在步骤 A
   失败或未全量时刷新基线。
6. **故障**：manifest 校验失败会先 fail 并指出原因（corpus sha 变了 / qlf sha 变了 /
   文件缺 / 文件被篡改）。qlf 升级后 manifest 的 `qlf.sha256` 不一致属于预期——
   先确认新 qlf 通过步骤 A，再刷新 baseline。

## 与 `frontend-diff.ps1` / `qk` / `tools/README.md` 的关系

- `tools/frontend-diff.ps1`：**唯一**的差分/黄金实现。本脚本按参数调它，读它的
  report.json（schema `qlfe-diff-report/2`）做判据；`-Repeat`/`-Limit`/`-Tier`/
  `-Stage`/`-OracleMode` 语义与它保持一致，只是外层再加跨进程确定性与 `.ll` 对比。
  两者都跑时不要同时写同一个 `-OutRoot`。
- `qk`：仓库里检索不到名为 `qk` 的工具（`git grep` 与历史均无）。如果 lead 指的是
  `tools/check-baseline.ps1`（跑 `ql check` 诊断计数基线，如 `.` 338 errors），它与
  本门禁**互补**：b2-gate 管前端 dump/IR 等值，check-baseline 管诊断输出不回归。
  「qk」一词的来源请 lead 确认；若它其实是别的命令，本脚本不依赖它。
- `tools/README.md`：工具总索引，由另一位写者维护，本脚本只在其附近新增文件，
  **不改** README（避免写域冲突）。

## 已知限制

- **零 CI**：门禁没有自动触发，golden baseline 也不在 git 里；只能手工跑/由
  tester 跑，结果是否入库由 lead 决定。
- **oracle 来源**：步骤 A 默认 `-OracleMode auto`，本机没有 `target/debug/ql.exe`
  时 harness 可能试图 `cargo build`（真编译）。追求零编译的验证可加
  `-HarnessOracleMode exe` 并自备 oracle，或用 `-Tier T0 -Limit…` 冒烟。
- **`.ll` 依赖 `ql build` 的 package 默认产物**：CLI 的
  `--emit llvm-ir -o <file>` 对 package 多 target 报错（report 缺口 1），步骤 C 用
  默认构建生成的 `selfhost/frontend/target/ql/debug/main.ll` 复制后比较；若该产物
  位置/命名变化，步骤 C 会给出明确 fail 与 stderr。
- **整包单编译单元**：见 c 的说明；`per-file` 实验模式逐模块构建不解析包内 import，
  失败是预期行为，只用于分模块排查，不用于验收。
- **确定性子集**：默认只对 T0（`-DetTier`）跨进程复跑，全量确定性成本高；全量
  一致性用 `-DetTier all`（配合 `-Limit` 可控成本）。
- **顺序**：步骤顺序 A→D→B→C（golden/确定性依赖 A 的 oracle sha 映射）；C 放最后，
  它最慢且最依赖人工准备的 ql/qlf。
- **路径**：脚本内所有外部命令都走参数数组（不是字符串拼接），含空格/中文路径已
  自测；日志仍按 UTF-8 LF 写，PowerShell 控制台编码由宿主决定。
- **queued/并发**：A 的 harness 内部并行度由 harness 自己决定（`-Jobs` 未透传，
  默认 0=按 CPU 上限）；本脚本同一次运行内步骤串行。

## 给 tester 的验证命令与预期

```powershell
# 1) 语法检查（不执行）
pwsh -NoProfile -Command "[void][System.Management.Automation.Language.Parser]::ParseFile((Resolve-Path 'tools/b2-gate.ps1'), [ref]$null, [ref]$null); 'PARSE OK'"

# 2) dry-run：只打印，不建目录/不跑子进程
pwsh -NoProfile -File tools/b2-gate.ps1 -DryRun

# 3) 自带小自测（不编译）
pwsh -NoProfile -File tools/b2-gate.ps1 -SelfTest
# 预期：SELFTEST PASS: 子进程封装/退出码、首差偏移、hex+文本定位、flat 名、CSV 转义

# 4) 冒烟（T0、20 文件、跳过确定性；verdict 允许 pass-with-skips）
pwsh -NoProfile -File tools/b2-gate.ps1 -Tier T0 -Limit 20 -Repeat 1
# 预期：exit 0；步骤 a/d/c；b skipped

# 5) 全量严格门禁（B2 验收：需要 oracle + ql + qlf 都就绪）
pwsh -NoProfile -File tools/b2-gate.ps1
# 预期：步骤 a items=3668/3668 diff=0；d 生成或比对 3668；b T0×2 sha 一致；
#       c 13 模块 bytes>0 两侧 sha 相同；verdict=pass exit=0

# 6) 基线存在时复跑（第二次跑同一命令）
pwsh -NoProfile -File tools/b2-gate.ps1
# 预期：步骤 d detail 含「复跑一致」，不是「已生成」

# 7) 故障注入（可选）：改一个 golden 文件再跑，预期 exit 1 且步骤 d 点名 (stage,file)
```

验收映射：S3-a ↔ 步骤 a（3668/3668、diff 0）；S3-b ↔ 步骤 b（跨进程 sha 一致）；
S3-c ↔ 步骤 c（13 模块双前端 `.ll` 逐字节 0 差异）；S3-d ↔ 步骤 d（golden 快照 +
manifest + 复跑比对）；S3-e ↔ `report.json`/`summary.csv`/日志 + 非 0 退出码。
