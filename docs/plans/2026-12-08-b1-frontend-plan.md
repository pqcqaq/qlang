# B1 前端自举：计划与对账地图

日期：2026-12-08（重建版，替代已丢失的 `target/b1design/plan.md`）
依据：`docs/plans/2026-12-08-b1-frontend-decisions.md`（DP1–DP5）、`crates/ql-frontend-oracle/src/dump.rs`（QLFE 格式的唯一真源）、`target/audit-surface/report.md`、`target/audit-tests/report.md`、`target/audit-selfhost/report.md`（2026-12-08 只读审计）、`tools/frontend-corpus.{txt,lock}`。

> 说明：旧 `target/b1design/plan.md` 是构建目录里的临时评估文档，已被 target 清理带走；oracle 源码仍按文件名引用它。本文件是其持久化重建：只记录**可验证的事实**（代码/分支/实测），历史切片标签按分支与提交映射（§5），语义有出入时以分支和实测为准。

## 1. 出口定义

B1 出口 = 同一 Qlang 前端（`selfhost/frontend`）在冻结语料上逐字节复刻 Rust 前端：
- 4 个 stage 输出与 `ql-frontend-oracle` 的 QLFE 1 文本**逐字节一致**：`tokens` / `span` / `ast` / `hir`；
- T0 语料（24 文件，主仓当前口径）每 PR 必绿；T1 每日、T2 nightly、T3/T4 release 前全量（§3）；
- 同一输入两次运行的 QLFE sha256 相同（确定性）；
- `ql test selfhost\frontend\` 全绿（F1 修复后才有意义，见 task-284）。

## 2. QLFE 1 格式（§4.2，以 `crates/ql-frontend-oracle/src/dump.rs` 为准）

纯 ASCII 线性文本，每个输入文件输出一个 `.qlfe` 块，行类型如下（`\` 转义按 dump.rs 的 `escape` 实现，输出只含可打印 ASCII）：

```
FILE "<仓库相对路径>"
META sha256="<源文件字节 sha256 小写 hex>"
TRIV kind="<空白/注释种类>" text="<转义文本>" span="<行>:<列>-<行>:<列>"
TOK idx=<n> kind="<TokenKind 名称>" text="<转义文本>" span="<行>:<列>-<行>:<列>"[ meta="..."]
NODE path="<结构化路径，如 item.3.fn.block.2>" kind="<AstNodeKind>" span="<l:c-l:c>" bytes="<起>-<止>"[ name="..." name_span="..."]
DIAG idx=<n> code="<E-XXX 分隔段>" span="<l:c-l:c>" msg="<转义文本>"
END
```

- 记录顺序即遍历顺序，不得重排；`NODE` 的属性按 oracle 输出顺序（`name`、`name_span` 等）。
- `bytes` 是源字节区间，`span` 是行列（1 基）。
- META sha256 由 `5c9f6ef3` 起是真实摘要（此前为全零占位）。
- 每个 stage 的输出集合：tokens=TRIV+TOK+lexer diag；span=TRIV+TOK（含 span 修正）；ast=TRIV+TOK+NODE+parse diag；hir=HIR NODE（`--stage hir`，oracle 已实现，qlf 待接，task P2-10）。

## 3. 语料与验收闸（数字为 2026-12-08 实测）

`tools/frontend-corpus.txt` 当前 **849** 条目；T0 **24**（6 个 `fixtures/parser` + 9 个 `selfhost/frontend/src` + 9 个 `selfhost/frontend/tests`）。
分层（审计口径）：T0 24 / T1 42（parser 负例 `.stderr`）/ T2 295 / T3 94 / T4 394，合计 849。待冻结新增 4 条（`parser_type.ql`、`hir.ql`、`hir_test.ql`、`parser_type_test.ql`）→ 853/T0 28（需 lead 批准后 `-Update` 并提交 lock）。

| 闸 | 语料 | 门 |
|---|---|---|
| T0 | 24（每 PR） | 4 stage 逐字节 0 差异 + 确定性 |
| T1 | 42 | tokens/ast 0 差异 + 诊断逐字节 42/42 |
| T2 | 295 | ast/hir 0 差异 |
| T3 | 94 | ast/hir 0 差异 |
| T4 | 394 | `-Stage all` 0 差异，known 表必须为空 |

## 4. 切片状态（main 视角，截至 2026-12-08 09:20）

| 切片 | 证据 | 状态 |
|---|---|---|
| S0 oracle | `crates/ql-frontend-oracle` 6 stage、`--root/--tier/--mode`；basic.ql HIR 15900B/138 nodes | ✅ |
| S1 corpus/diff | `tools/frontend-diff.ps1`；corpus 849 已冻结 sha256 | 🟡 脚本 `Argument types do not match`/无 report.json（task-287） |
| L1 span | 16/16 字节一致（30–53ms） | ✅ |
| L2 token | 16/16 一致；parser.ql 104.3s（span.ql:190 locate O(n²)） | ✅ 正确性 / ❌ 性能（task-289） |
| L3 lexer | lexer_test exit 6 且零输出 | 🟡 |
| L4 字面量 | 分支 `l4-lex-strings`（154a9cbb） | 🟡 未合 |
| P1/P2 parser | parser.ql 4552 行；break/continue 强制分号已修（`9d1ab7d1`） | 🟡 待 tester 复核（task-288） |
| P3 类型 parser | parser_type.ql 1300 行、28 cases，lib.ql 导出 16 wrapper | 🟡 parser_type_test exit 8（静默） |
| P3w 全接线 | parser.ql 中 `type_parser_` 0 次；12 处 scan 占位 `parser.ql:1137/1181/1483/1576/1583/1645/1652/1731/1845/1851/1880/2154` | ❌ 未开工（P1-5） |
| AST 全量 | ast-full 已合；`ast_stage_test.ql` 因 `StringView.order` bridge group import 编译失败 | ❌（P1-6/P1-7） |
| H1a arena | `hir.ql` 2076 行/7 arena（h1a-hir-arena e7801feb） | ✅ 静态核验 |
| H1w 包根 | lib.ql +369 行/71 wrapper | ✅ build 过 |
| H1b lowering | `h1b-hir-lower` 分支 `lower.ql` 2601 行，base 旧（相对 main 删 7564 行） | ❌ 需 rebase + 编译（P2-9） |
| HIR dump/schema | qlf `--stage hir` 未接；无 hir_dump.ql | ❌（P2-10） |
| main 接线 | main.ql 3/4 stage；无 `--root/--tier/--mode`；绝对路径产 0 字节 `F`（dump.ql:269/296） | 🟡（P0-1） |
| F1 测试 wrapper | 同名再导出 wrapper 自递归（task-256） | 🟡 task-284 在修 |

## 5. 历史切片标签映射

旧 plan 的 A0–A2/I1/G* 标签在仓库内无定义；按分支/提交/文档还原如下（以证据为准）：

| 标签 | 还原含义 | 证据 |
|---|---|---|
| A0 | AST arena 冻结（79 kinds） | 分支 `i1-lexer-wiring`（`72aa1bd2`） |
| A1 | AST 全量 dump 骨架 | 分支 `ast-stage`/`ast-full`（`71788e1b`，task-260 系） |
| A2 | AST 离线 golden（`ast_stage_test.ql` exp_/src_ 对） | 同上 + `ast-full` |
| I1 | lexer/token 接线 | `i1-lexer-wiring`（`72aa1bd2`） |
| G2 | 宿主栈门禁（release 16MiB、depth 100000） | decisions doc §5 修订行；分支 `g2-host-stack` |
| G3 | 「返回 droppable 局部」检查点 | `docs/design/ownership.md:138`（已修） |

## 6. 缺口 → 任务（2026-12-08 审计派单）

| 缺口 | 任务/状态 |
|---|---|
| F1 wrapper 自递归 | task-284（f1recur 在写） |
| ui 负例偏科 | task-285（testui） |
| 8 孤儿 IR fixture + 4 条 exit-0 断言 | task-286（closurereg，已提交 `e446ad62`，待 tester bless） |
| qlf `--root/--stage` + diff harness report | task-287（qlftools） |
| AST 残差（break/continue、where、unsafe-RHS） | task-288（astdiff，已提交 `9d1ab7d1`，待 tester 复核） |
| tokens 性能 O(n²) | task-289（spanperf） |
| 静默跳过 268/909 测试、12 处 #[ignore]、T0–T4 未进 cargo、oracle 无 golden | 待派（audit-tests B1-1..B1-5、G-1..G-4） |
| P3w 接线（12 占位） | 待派（P1-5，中 3–4d） |
| AST 全量收尾 + bridge group import | 待派（P1-6/P1-7） |
| H1b rebase + 编译 | 待派（P2-9，大 5–8d） |
| H2/H3 hir_dump + `--stage hir` | 待派（P2-10，大 4–6d） |
| 冻结 golden 入库 + CI 离线门 | 待派（P2-12） |
| `ql test --stack-size/--link-arg` | 待派（P2-11） |

## 7. 工作约定（现行）

1. **唯一编译/验收者 tester**：作者零编译（禁 cargo/rustc/ql build）；每片合入前 tester 按任务书命令逐条验、报告贴 verbatim。
2. 写者各用 `git worktree`（`F:\qlang-wt\<slice>` 或 `F:\qlang-patches\wt\<slice>`），不写主 checkout；lead 先 `git apply --check` 再 cherry-pick。
3. 补丁 LF；`.ql` 源必须 UTF-8 无 BOM；stdlib 测试文件需 `git add -f`。
4. `tools/frontend-corpus.{txt,lock}` 改动（含 sha256 重算）仅 lead 批准后提交，随同改动文件。
5. 每片一个 commit（`feat(selfhost): ...` 等），提交信息写明基线 commit；分支未验绿不得合 main。
6. 磁盘：只用 F:，剩余不得低于 100GB；不自行清理。
