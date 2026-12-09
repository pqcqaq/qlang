# tools/ 前端自举（B1）字节级差分工具

本目录是 B1「Qlang 自举前端」字节级差分验收的底座（设计见
`target/b1design/plan.md` §4；S1 切片任务见 `target/s1/report.md`）。

B1 当前状态（2026-12-08，B42 验收）：两侧实现都已落地——Rust 侧 oracle
（S0，dev-only crate `ql-frontend-oracle`）与 Qlang 侧 `qlf`（S2/S3）均已实现，
tokens/span/ast/hir 四阶段逐字节对齐，T4 全量 **3616/3616**（904 文件 × 4）
通过、known-diff 为空。前端相关的验收已固化为 cargo 回归（见 §7）：
`ql test selfhost/frontend` **12/12**、`ql test stdlib` **40/40**。
`frontend-diff.ps1` 仍是重跑全量差分、`-CheckOnly` 结构核查与 `-Update`
刷新冻结基线的工具；脚本不编译也不执行 Qlang，只 `Start-Process` 两侧产物。

## 1. 文件

| 文件 | 作用 |
|---|---|
| `frontend-corpus.txt` | 冻结语料清单：917 行 `<tier>\t<repo 相对路径>`（895 `.ql` + 22 `.qi`），**只能**由脚本 `-Update` 从 `git ls-files` 实测重生成 |
| `frontend-corpus.lock` | 内容锁：917 行 `<sha256>  <path>`（小写 hex、两个空格、按路径 ordinal 升序），防止语料被静默改动 |
| `frontend-diff.ps1` | 差分 harness（PowerShell 7.2+；从 Windows PowerShell 5.1 启动时自动转交 `pwsh`） |
| `frontend-diff-known.txt` | **唯一**允许的差异豁免通道（plan §4.5），由 lead 批准；B1 收尾时必须为空（当前只有注释头） |

两个清单文件都是 ASCII、LF-only、无 BOM、文件尾恰好一个 LF，由脚本以
`UTF8Encoding(false)` 写出；`-CheckOnly` 会逐项校验这些性质。

## 2. 语料 tier（实测计数，2026-12-09，基线 main=b5e4f154）

| tier | 规则（repo 相对路径前缀） | 文件数 | 说明 |
|---|---|---|---|
| T0 | `fixtures/parser/{pass,fail}/`、`selfhost/frontend/` | 32 | 3 pass + 3 fail + 26（`selfhost/frontend/src/` 14 个含 `wire.ql` + `tests/` 12 个） |
| T1 | `tests/ui/` | 63 | UI/错误信息快照用例（含 G18 varself 3 对） |
| T2 | `fixtures/`、`tests/ffi/` 等 | 303 | 239 + 17 + 2 + 28 + 12（`fixtures/fmt/` 为 plan §4.4 未列出、按 codegen 归层；P2 G7b 新增 1 对 fixture） |
| T3 | `stdlib/packages/`、`stdlib/examples/`、`examples/`、`tests/ffi/`、所有 `.qi` | 105 | 83 `.ql`（`stdlib/packages` 59 + `stdlib/examples` 4 + `examples` 15 + `tests/ffi` 4）+ 22 `.qi`；`tests/ffi/` 为 plan 未列出、按 stdlib/接口面归层 |
| T4 | `ramdon_tests/`、`stdlib/` 等 | 414 | 随机 UI/代码生成语料（187/188/189 三个 P2 回归例已计入） |
| 合计 | | **917** | 895 `.ql` + 22 `.qi` |

`.qi` 一律按 interface 模式（`Mode=interface`）归 T3；tier 规则集中在
`frontend-diff.ps1` 的 `Get-TierForPath`，`-CheckOnly` 会校验清单里每一行的
tier 与规则一致、且与 `git ls-files '*.ql' '*.qi'` 的集合完全相等
（missing/extra 都是错误）。

语料口径由 DP5 定案（见 `docs/plans/2026-12-08-b1-frontend-decisions.md`）：
917 条 = 895 `.ql` + 22 `.qi`；任何刷新仍须 lead 批准后经 `-Update -ConfirmUpdate`
重生成，旧口径 809/839/849/853/861/863/868/872 均已过时。

语料只使用 ASCII 路径字符（`[A-Za-z0-9_./-]`）；plan DP3 决定 B1 验收排除
Unicode 标识符，harness 的 QLFE 格式检查（ASCII-only、UTF-8 无 BOM、LF-only）
是这条约束的兜底断言。

## 3. 命令契约（plan §4.2/§4.3）

    <qlf|oracle> --stage <tokens|span|ast|hir> --out <empty-dir> --root <repo> <repo-relative-file>

* `--root <repo>`：仓库根。输入按仓库相对路径解析：相对路径直接读；绝对路径只有
  在根下（大小写不敏感前缀）时才接受并转成仓库相对路径，根外绝对路径明确报错、
  退出 3，**任何路径形态都不产生 0 字节占位文件**。
* `--out <dir>`：产物目录（绝对或相对均可）；产物名固定为
  `<仓库相对路径把 / 换成 _>.qlfe`，与两侧实现一致。
* `--expect <file>`（可选）：与该文件逐字节比较，相同退出 0、不同退出 1；
  harness 不使用它（harness 自己比较两侧 dump）。
* 退出码：0 成功；1 `--expect` 差异；2 用法错 / 不支持的 stage；3 IO 错或根外路径。harness 只把 0 当成功，其他一律基础设施错。
* 诊断是数据（QLFE 的 `DIAG` 记录），不靠退出码表达。
* 每次调用都给一个**全新的空目录**；harness 只接受其中恰好一个 `*.qlfe`。
* QLFE 必须 ASCII、LF、文件尾恰好一个 LF、无 BOM（harness 逐字节校验）。

## 4. 用法

需要 PowerShell 7.2+。脚本实际在 `pwsh` 下运行；若用 `powershell`（Windows
PowerShell 5.1）启动，脚本会把同样的参数自动转交给 `pwsh` 重新执行（找不到 `pwsh`
则以 2 退出），所以两种入口都能用。

```powershell
# 只验收语料/lock/known 表（不需要 oracle/qlf）：
pwsh tools/frontend-diff.ps1 -CheckOnly
pwsh tools/frontend-diff.ps1 -CheckOnly -RequireTools          # 追加要求 oracle/qlf 可解析

# 构建 qlf 后的标准验收（默认 -Tier T0；-Stage all = tokens+span+ast+hir）：
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage all                # 0 全绿 / 1 有差异 / 2 基础设施错
powershell tools/frontend-diff.ps1 -Tier T0 -Stage all          # 同上；5.1 入口自动转交 pwsh
pwsh tools/frontend-diff.ps1 -Tier all -Stage all -Jobs 8
pwsh tools/frontend-diff.ps1 -Tier T2 -Stage ast -Filter '*stmt*'
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage tokens -Limit 3    # 冒烟：只跑前 3 个文件
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage tokens -Repeat 2   # 确定性门：同输入两次 sha256 必须相同

# 不依赖 oracle 的 golden 模式（golden dump 由 qlf 自跑生成）：
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage all -OracleMode golden -UpdateGolden -ConfirmUpdate  # 生成/刷新 tools/frontend-golden/
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage all -OracleMode golden                               # 与 golden 比较
```

参数：

| 参数 | 默认 | 说明 |
|---|---|---|
| `-Tier` | `T0` | `T0..T4`/`all`（T5 已废弃，不在 ValidateSet 内）；T0=31 个、T1=58、T2=302、T3=104、T4=404 |
| `-Stage` | `tokens` | `tokens`/`span`/`ast`/`hir`/`all`；qlf 与 oracle 四阶段均已实现，`all`=tokens+span+ast+hir（T4 全量 = 904×4 = 3616 个 stage 项） |
| `-Filter` | `*` | 对仓库相对路径做 `-like` 通配 |
| `-Limit` | `0` | 只取前 N 个**文件**（0=不限）；stage 展开在限额之后，`-Stage all -Limit 2` = 2 文件 × 4 stage |
| `-Jobs` | `min(8,CPU)` | 并行 worker 数；oracle 用 `cargo` 模式时强制 1 |
| `-TimeoutSec` | `60` | 每次工具调用的超时（超时=基础设施错误） |
| `-Repeat` | `1` | 每侧重复次数，>1 时开启确定性校验 |
| `-FailFast` | 关 | 首个非 pass 结果后停止派发并终止在跑任务，仍写报告 |
| `-CheckOnly` | 关 | 只校验语料/lock/known 表；不要求 oracle/qlf |
| `-RequireTools` | 关 | 与 `-CheckOnly` 连用：额外要求 oracle 与 qlf 可解析 |
| `-Update -ConfirmUpdate` | 关 | 用 `git ls-files` 重生成 corpus+lock 并自检；改冻结基线必须显式确认 |
| `-OracleMode` | `auto` | `auto`（有 exe 用 exe，否则 `cargo run -p ql-frontend-oracle --`）/`exe`/`cargo`/`golden`（不用 oracle，比 `tools/frontend-golden/`） |
| `-OracleExe`/`-QlfExe` | 空 | 显式指定可执行文件（`-QlfExe` 支持绝对路径、相对**仓库根**的路径、含空格/中文的路径）；未给时 qlf 依次尝试 `selfhost/frontend/target/ql/debug/main.exe`（`ql build selfhost/frontend --emit exe` 的产物；默认 `ql build` 不产 `main.exe`）、`selfhost/frontend/target/ql/release/main.exe`、同目录下最新 `*.exe`，再回退 `target/ql/release/selfhost/frontend/qlf.exe`、`target/release/qlf.exe`、`target/debug/qlf.exe`、`target/ql/debug/selfhost/frontend/qlf.exe` |
| `-GoldenDir` | `tools/frontend-golden` | golden 模式基线目录 |
| `-UpdateGolden` | 关 | 用 qlf dump 重写 golden（需同时 `-ConfirmUpdate`；oracle 被跳过） |
| `-KnownFile` | `tools/frontend-diff-known.txt` | 豁免表路径 |
| `-StrictLock` | 关 | 把语料 sha256 漂移从 warning 升为 fatal（默认仅 coverage/tier/ordering 等结构性错误 fatal） |
| `-OutRoot` | `target/frontend-diff` | 报告与 work 根目录 |
| `-KeepWork` | 关 | 保留 work 下的逐次 dump（默认清理） |

输出：`<OutRoot>/report.json`（schema `qlfe-diff-report/2`：meta、语料/lock/integrity/
known/golden/selection/oracle 指纹、逐文件 pass/diff/known/updated/error +
firstDiffOffset/firstDiffLine + 两侧 sha256/字节数/baseline 字段、byTierStage、
failures、knownExemptions、results）与 `report.md`（汇总表 + 逐文件 + 失败前 20 条）。
退出码：`0` 全绿（known 豁免与 golden 重写会显式告警但不算失败）、`1` 有差异、
`2` 基础设施错。

## 5. known-diff 豁免表（plan §4.5）

格式：每行 `path | stage | sha256 | reason | approver`，`#` 开头为注释；文件必须是
LF-only 无 BOM（否则按 integrity 错误处理）。

* `path` 必须是冻结语料（904 条）里的仓库相对路径；`stage` 取
  `tokens|span|ast|hir`（单值，`all`/组合不合法）。
* `sha256` 是**Qlang 侧该 dump 的 sha256**（即结果里的 `qlangSha`），不是 oracle 侧。
* 豁免只在 path+stage+sha256 三者全部匹配时生效；sha 漂移按**错误**处理（防止旧
  豁免掩盖新差异）。它只覆盖 `diff` 结果，不覆盖 infra `error`。
* 命中会显式计数并打印；表的增删只能由 lead 批准；B1 收尾时表必须为空（当前 0 条）。

## 6. 实现要点与已知限制

* 工作目录：`<OutRoot>/work/{o_,q_}<stage>/<workId>/run<N>/`
  （`workId = sha256("<path>|<stage>")` 前 8 字节 = 16 hex），避免 T4 里
  204 字符文件名把路径顶穿 Windows `MAX_PATH`；`-KeepWork` 时可用该公式反查。
* 调度：runspace pool + 滑动窗口；`-FailFast` 时先 Stop 在跑任务再写部分报告。
* 不执行、不编译：脚本只 `Start-Process` oracle/qlf 并比对产物，不跑 `cargo build`、
  不跑 `ql`；qlf 由构建流程产出后通过默认路径或 `-QlfExe` 提供。
* oracle（dev-only crate `ql-frontend-oracle`）与 qlf 侧
  `selfhost/frontend/src/{main,dump}.ql` 均已实现本文档 §3 的完整契约
  （`--stage/--root/--out/--expect`）；qlf 由构建流程产出后通过默认路径或
  `-QlfExe` 提供。四阶段（tokens/span/ast/hir）在 T4 全量 3616/3616 上逐字节一致（2026-12-08 B42 验收），known-diff 为空。
* golden 模式（`-OracleMode golden`）是**不依赖 oracle** 的自跑基线：先
  `-UpdateGolden -ConfirmUpdate` 用 qlf 生成基线，review 后提交，之后同参数复跑
  只比 qlf 与 golden；它替代不了首次 oracle 对照，只用于回归。
* 语料 sha256 漂移默认 warning（`-StrictLock` 可升 fatal）：语料在冻结后新增/改动
  文件时，其余结构性检查（coverage=missing/extra、tier 规则、排序、known 引用）
  仍是 fatal，需要 lead 批准后 `-Update -ConfirmUpdate` 重生成基线。
* 限制 1：语料/lock 是冻结基线，刷新必须 `-Update -ConfirmUpdate`；`-CheckOnly`
  之外新增的 cargo 回归（见 §7）还把 917 / 895+22 / 各 tier 计数写成了常量，
  刷新语料后必须同步改 `crates/ql-cli/tests/frontend_corpus_lock.rs` 的
  `CORPUS_LINES`/`QL_LINES`/`QI_LINES`/`TIER_COUNTS`，否则回归会失败。
* 限制 2：Unicode 标识符按 DP3 排除在 B1 外；多字节标识符语料出现时应先决策。
* 限制 3：known 表只是格式+引用校验，审批责任在 lead（脚本不验证 approver 身份）。

## 7. cargo 回归测试（2026-12-08 起）

B1 的手工验收已固化为三条 cargo 测试，日常只需跑这些；不需要先手工构建
`qlf.exe`（oracle 测试由 Cargo 构建 dev-only oracle 二进制并用
`CARGO_BIN_EXE_ql-frontend-oracle` 定位，selfhost 测试直接跑 `ql` 编译器）：

| 命令 | 断言 |
|---|---|
| `cargo test -p ql-frontend-oracle --test dump_determinism` | tokens/span/ast/hir × 4 个 T0 文件两次 dump 逐字节相同；QLFE 全 ASCII、LF-only、恰好一个结尾 LF；`FILE` 为仓库相对路径且不出现绝对路径；`META sha256` 等于输入字节 sha256 |
| `cargo test -p ql-cli --test frontend_corpus_lock` | 语料 904 行（882 `.ql` + 22 `.qi`，T0 31/T1 59/T2 303/T3 104/T4 407）、tier 规则/排序/存在性/git 跟踪、lock 路径集与每行 sha256 全部匹配（以 `tools/frontend-corpus.txt` 为唯一事实源） |
| `cargo test -p ql-cli --test selfhost_stage_tests` | `ql test --list --json selfhost/frontend` 恰为 12 个阶段测试；`ql test --json selfhost/frontend` 12/12 全绿（无 clang 工具链时 run 用例自动 skip 并说明） |

非 cargo 的验收事实（2026-12-08 B42）：`ql test selfhost/frontend` 12/12、`ql test stdlib` 40/40、全量 T4 **3616/3616**（904 文件 × 4 stage）0 差异、known-diff 空表；`ql check` baseline（`.`=338 / include-UI=432 / tests/ui=94 / codegen-fail=24 / docs=1）全 OK；**B46 G18 varself 新增 3 对 UI 负例后为 include-UI=435 / tests/ui=97**（2026-12-08，tester B46 实测）。

## 8. selfhost 前端开关与 qlf 进程契约（B2 S2）

`ql build --frontend=selfhost` 用 Qlang 自举前端（qlf）替代 Rust 前端做词法/
语法/HIR 解析（`--frontend=rust` 是默认值；不带该开关时行为不变）。qlf 位置按
以下优先级确定：

* `--qlf <path>`（显式；绝对路径、相对当前工作目录、含空格/中文均可）；
* 否则读 `QL_QLF` 环境变量（非空才算设置）；
* 否则按契约顺序查找默认产物（与 `frontend-diff.ps1` 一致）：
  `selfhost/frontend/target/ql/debug/main.exe` → `selfhost/frontend/target/ql/release/main.exe`
  → 这两个目录里最新的 `*.exe`（Windows）。注意 `main.exe` 只在显式
  `ql build selfhost/frontend --emit exe` 时生成；默认 `ql build selfhost/frontend`
  不产 `main.exe`，因此 auto-hit 前先按 `--emit exe` 构建。**不要**依赖文件名
  `qlf.exe`；那只是 legacy 产物名。

超时：单次 qlf 进程默认 60s；`QL_QLF_TIMEOUT_MS=<毫秒>` 覆盖（须在
`1..=86400000` 内，非法值直接报错而不是静默回退）。

每次 selfhost 构建先做一次进程契约探测（`--version` 期望 `qlf <major>` /
`qlf v<major>`，major 必须等于 `QLF_CONTRACT_VERSION=1`；若 qlf 不认
`--version` 则退化为 `--help` 输出必须同时提到 `--stage` 与 `--emit wire`），
再分别以 `--stage ast|hir --emit wire --root <tmp-workspace> --out <tmp> <file>`
调用两次；`<tmp-workspace>` 里写的是**本次分析的确切文本**（package 构建可能传入
sibling 合并/改写后的 source，不等于磁盘文件），因此 source-sha 校验对 package
构建同样成立。QFW 输出做 magic/format/stage/source-sha 校验并重新编码自检，任何
不一致都 fail-closed（**不会**静默回退 Rust 前端）。

五类故障（stderr 可直接 grep；全部让 `ql build` 以非 0 退出）：

| 故障 | 诊断文本（片段） |
|---|---|
| qlf 不存在/未配置 | `needs --qlf <path>`（缺路径时）/ `does not exist` / `no self-hosted frontend was found (tried: ...)` |
| 版本/契约不符 | `reports qlf contract version <n>, but this compiler requires version 1` / `does not speak the wire stage contract` |
| exit≠0 | `rejected the invocation (exit code 2...)` / `reported a stage failure (exit code 1)` / `could not read or write an input (exit code 3)` / `failed with exit code <n>` |
| 超时 | `timed out after <ms> ms (limit from QL_QLF_TIMEOUT_MS)`（进程被杀死） |
| stderr 非空 | `wrote to stderr: <摘要>`（exit 0 也算失败；>2000 字符截断为中段省略） |

`frontend-diff.ps1 -QlfExe` 与 `ql --qlf` 的路径语义一致（绝对/相对仓库根/
空格/中文均可）；默认查找顺序见 §4 参数表。
