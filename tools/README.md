# tools/ 前端自举（B1）字节级差分工具

本目录是 B1「Qlang 自举前端」字节级差分验收的底座（设计见
`target/b1design/plan.md` §4；S1 切片任务见 `target/s1/report.md`）。

S1 只冻结**语料 + 清单 + 差分脚本**；Rust 侧 oracle（S0，dev-only crate
`ql-frontend-oracle`）与 Qlang 侧 `qlf`（S2/S3）尚未实现，因此现在唯一能独立
验收的是 `-CheckOnly`（语料/lock 完整性）。脚本本身不依赖这两个可执行文件，
它们就绪后同一条命令即可直接跑真正的逐字节差分。

## 1. 文件

| 文件 | 作用 |
|---|---|
| `frontend-corpus.txt` | 冻结语料清单：839 行 `<tier>\t<repo 相对路径>`（817 `.ql` + 22 `.qi`），**只能**由脚本 `-Update` 从 `git ls-files` 实测重生成 |
| `frontend-corpus.lock` | 内容锁：839 行 `<sha256>  <path>`（小写 hex、两个空格、按路径 ordinal 升序），防止语料被静默改动 |
| `frontend-diff.ps1` | 差分 harness（PowerShell 7.2+，`#Requires -Version 7.2`） |
| `frontend-diff-known.txt` | **唯一**允许的差异豁免通道（plan §4.5），由 lead 批准；B1 收尾时必须为空（当前只有注释头） |

两个清单文件都是 ASCII、LF-only、无 BOM、文件尾恰好一个 LF，由脚本以
`UTF8Encoding(false)` 写出；`-CheckOnly` 会逐项校验这些性质。

## 2. 语料 tier（实测计数，2026-12-08，基线 main=8e9566c1）

| tier | 规则（repo 相对路径前缀） | 文件数 | 说明 |
|---|---|---|---|
| T0 | `fixtures/parser/{pass,fail}/`、`selfhost/frontend/` | 14 | 3 pass + 3 fail + 8（B1 前端骨架 `src/{dump,lib,main,span,token}.ql` + `tests/{smoke,span_test,token_test}.ql`） |
| T1 | `tests/ui/` | 42 | UI/错误信息快照用例 |
| T2 | `fixtures/codegen/{pass,affine_reject,bare}/`、`tests/codegen/fail/`、`fixtures/fmt/` | 295 | 236 + 17 + 2 + 28 + 12（`fixtures/fmt/` 为 plan §4.4 未列出、按 codegen 归层） |
| T3 | `stdlib/packages/`、`stdlib/examples/`、`examples/`、`tests/ffi/`、所有 `.qi` | 94 | 72 `.ql`（50+3+15+4）+ 22 `.qi`；`tests/ffi/` 为 plan 未列出、按 stdlib/接口面归层 |
| T4 | `ramdon_tests/` | 394 | 随机 UI/代码生成语料 |
| 合计 | | **839** | 817 `.ql` + 22 `.qi` |

`.qi` 一律按 interface 模式（`Mode=interface`）归 T3；tier 规则集中在
`frontend-diff.ps1` 的 `Get-TierForPath`，`-CheckOnly` 会校验清单里每一行的
tier 与规则一致、且与 `git ls-files '*.ql' '*.qi'` 的集合完全相等
（missing/extra 都是错误）。

语料只使用 ASCII 路径字符（`[A-Za-z0-9_./-]`）；plan DP3 决定 B1 验收排除
Unicode 标识符，harness 的 QLFE 格式检查（ASCII-only、UTF-8 无 BOM、LF-only）
是这条约束的兜底断言。

## 3. 命令契约（plan §4.2/§4.3）

    <tool> --stage <tokens|span|ast|hir> --out <empty-dir> <repo-relative-file>

* 每次调用都给一个**全新的空目录**；harness 只接受其中恰好一个 `*.qlfe`，
  不依赖 S0 的落盘命名。
* 退出码 0 = 正常产出；2 = 用法错；3 = IO 错。非 0 一律按基础设施错误处理，
  不当作「有差异」。
* 诊断是数据（QLFE 的 `DIAG` 记录），不靠退出码表达。
* QLFE 必须 ASCII、LF、文件尾恰好一个 LF、无 BOM（harness 逐字节校验）。

## 4. 用法

```powershell
# S1 现在可独立验收（不需要 oracle/qlf）：
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage tokens -CheckOnly     # 退出 0 = 语料/lock 全绿
pwsh tools/frontend-diff.ps1 -CheckOnly -RequireTools              # oracle/qlf 就绪后追加要求两者可解析

# oracle/qlf 就绪后的真正差分（S0/S2 完成后）：
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage tokens                # 0 全绿 / 1 有差异 / 2 基础设施错
pwsh tools/frontend-diff.ps1 -Tier all -Stage all -Jobs 8
pwsh tools/frontend-diff.ps1 -Tier T2 -Stage ast -Filter '*stmt*'
pwsh tools/frontend-diff.ps1 -Tier T0 -Stage tokens -Repeat 2      # 确定性门：同输入两次 sha256 必须相同
```

参数：

| 参数 | 默认 | 说明 |
|---|---|---|
| `-Tier` | `T0` | `T0..T4`/`all`；`T5` 是 plan 预留（inline `r#"..."#` 片段，无文件语料），选中时明确报错 |
| `-Stage` | `tokens` | `tokens`/`span`/`ast`/`hir`/`all` |
| `-Filter` | `*` | 对 repo 相对路径做 `-like` 通配 |
| `-Jobs` | `min(8,CPU)` | 并行 worker 数；oracle 用 `cargo` 模式时强制 1 |
| `-TimeoutSec` | `60` | 每次工具调用的超时（超时=基础设施错误） |
| `-Repeat` | `1` | 每侧重复次数，>1 时开启确定性校验 |
| `-FailFast` | 关 | 首个非 pass 结果后停止派发并终止在跑任务，仍写报告 |
| `-CheckOnly` | 关 | 只校验语料/lock/known 表；S1 阶段不要求 oracle/qlf |
| `-RequireTools` | 关 | 与 `-CheckOnly` 连用：额外要求 oracle 与 qlf 可解析（恢复 plan §4.3 语义） |
| `-Update -ConfirmUpdate` | 关 | 用 `git ls-files` 重生成 corpus+lock 并自检；改冻结基线必须显式确认 |
| `-OracleMode` | `auto` | `auto`（有 exe 用 exe，否则 `cargo run -p ql-frontend-oracle --`）/`exe`/`cargo` |
| `-OracleExe`/`-QlfExe` | 空 | 显式指定可执行文件；qlf 默认 `target/ql/release/selfhost/frontend/qlf.exe`（S2 定稿） |
| `-KnownFile` | `tools/frontend-diff-known.txt` | 豁免表路径 |
| `-KeepWork` | 关 | 保留 `target/frontend-diff/work` 下的逐次 dump（默认清理） |

输出：`target/frontend-diff/report.json`（meta、语料/lock/known 指纹、选择参数、
逐文件 pass/diff/known/error + firstDiffOffset/firstDiffLine + 两侧 sha256 与
字节数、byTierStage、failures、results）与 `report.md`（汇总表 + 失败前 20 条）。
退出码：`0` 全绿（known 豁免会显式告警但不算失败）、`1` 有差异、`2` 基础设施错。

## 5. known-diff 豁免表（plan §4.5）

格式：每行 `path | stage | sha256 | reason | approver`，`#` 开头为注释。
`sha256` 是 Qlang 侧该 dump 的 sha256；豁免只在 path+stage+sha256 全部匹配时
生效，sha 漂移按**错误**处理（防止旧豁免掩盖新差异）。表的增删只能由 lead
批准；B1 收尾时表必须为空。

## 6. 实现要点与已知限制

* 工作目录：`target/frontend-diff/work/{o_,q_}<stage>/<workId>/run<N>/`
  （`workId = sha256("<path>|<stage>")` 前 8 字节 = 16 hex），避免 T4 里
  204 字符文件名把路径顶穿 Windows `MAX_PATH`；`-KeepWork` 时可用该公式反查。
* 调度：runspace pool + 滑动窗口；`-FailFast` 时先 Stop 在跑任务再写部分报告。
* 不执行、不编译：脚本只 `Start-Process` oracle/qlf 并比对产物；S1 阶段不
  `cargo build`、不跑 `ql`。
* 限制 1：**S0/S2 未实现**，目前只能验收语料/lock；差分路径尚未真实跑过。
* 限制 2：`-CheckOnly` 默认不比 plan §4.3 更严（不要求 oracle 可运行），这是
  S1 的显式偏离，用 `-RequireTools` 恢复；S0 合入后应改为默认要求。
* 限制 3：plan 要求「oracle 可运行」的检查只做到可执行文件可解析，真正可运行
  由一次真实差分跑证明。
* 限制 4：`-Update` 会重写冻结基线，只在 lead 批准语料变化后使用。
* 限制 5：Unicode 标识符按 DP3 排除在 B1 外；多字节标识符语料出现时应先决策。
* 限制 6：known 表只是格式+引用校验，审批责任在 lead（脚本不验证 approver 身份）。
