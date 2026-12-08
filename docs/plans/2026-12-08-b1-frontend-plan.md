# B1 前端自举：计划与对账地图

日期：2026-12-08（重建版，替代已丢失的 `target/b1design/plan.md`）
依据：`docs/plans/2026-12-08-b1-frontend-decisions.md`（DP1–DP5）、`crates/ql-frontend-oracle/src/dump.rs`（QLFE 格式的唯一真源）、`target/audit-surface/report.md`、`target/audit-tests/report.md`、`target/audit-selfhost/report.md`（2026-12-08 只读审计）、`tools/frontend-corpus.{txt,lock}`。

> 说明：旧 `target/b1design/plan.md` 是构建目录里的临时评估文档，已被 target 清理带走；oracle 源码仍按文件名引用它。本文件是其持久化重建：只记录**可验证的事实**（代码/分支/实测），历史切片标签按分支与提交映射（§5），语义有出入时以分支和实测为准。

## 1. 出口定义

B1 出口 = 同一 Qlang 前端（`selfhost/frontend`）在冻结语料上逐字节复刻 Rust 前端：
- 4 个 stage 输出与 `ql-frontend-oracle` 的 QLFE 1 文本**逐字节一致**：`tokens` / `span` / `ast` / `hir`；
- T0 语料（31 文件，主仓当前口径）每 PR 必绿；T1 每日、T2 nightly、T3/T4 release 前全量（§3）；
- 同一输入两次运行的 QLFE sha256 相同（确定性）；
- `ql test selfhost\frontend\` 全绿（F1 修复完成后已达成，见 task-284/f1recur）。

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
- 每个 stage 的输出集合：tokens=TRIV+TOK+lexer diag；span=TRIV+TOK（含 span 修正）；ast=TRIV+TOK+NODE+parse diag；hir=HIR NODE（`--stage hir`，**oracle 与 qlf 都已实现并接线**：2026-12-08 HIR 收尾 `-Tier T0 -Stage hir` 31/31、`-Stage all` 124/124，qlf `06d55084…`；harness 不再把 hir 当 unavailable stub）。

## 3. 语料与验收闸（数字为 2026-12-08 T4 通过时实测）

`tools/frontend-corpus.txt` 当前 **882 条**（`860 .ql` + `22 .qi`，sha256 见 `tools/frontend-corpus.lock`）；T0 **31**（6 个 `fixtures/parser/{pass,fail}` + 13 个 `selfhost/frontend/src` + 12 个 `selfhost/frontend/tests`，分层规则 `tools/frontend-diff.ps1:315-316`）。
分层：T0 31 / T1 52 / T2 297 / T3 104 / T4 398，合计 882；`frontend-diff -Tier all -Stage all` 选中 **3528 项**（882×4）。2026-12-08 14:06 因 P2a 新增 5 个语料输入刷新，**B38b 已按同一口径复验 3528/3528 全绿**（2026-12-08，`bf28e6b9` 提交信息与 `tools/README.md` B38b 段）。

| 闸 | 语料 | 门 |
|---|---|---|
| T0 | 31（每 PR） | 4 stage 逐字节 0 差异 + 确定性（`-Stage all` = 124 项） |
| T1 | 52 | tokens/ast 0 差异 + 诊断逐字节 52/52 |
| T2 | 297 | ast/hir 0 差异 |
| T3 | 104 | ast/hir 0 差异 |
| T4 | 398 | `-Stage all` 0 差异，known 表必须为空 |

**2026-12-08 12:56 实测**：T4 = **3452/3452 PASS、diff 0 / known 0 / error 0**（85.1s，qlf `3ffc876e…`，HEAD `9518e509`）；T1 `.stderr` 47/47 EXACT；`ql test stdlib` 32/32、`ql test selfhost/frontend` 12/12、`ql check selfhost/frontend` 0 error。判定行与日志见 decisions doc §3 与 `F:\qlang-patches\tester\B36_gate\`。

**B38b 复验（2026-12-08，main `bf28e6b9`，882 条/3528 项冻结口径）**：T4 = **3528/3528 PASS、diff 0 / known 0 / error 0**；`ql test stdlib` **40/40**、`ql test selfhost/frontend` **12/12**；语料口径与分层由 `crates/ql-cli/tests/frontend_corpus_lock.rs` 钉住（882 = 860 `.ql` + 22 `.qi`，31/52/297/104/398），自举 12/12 由 `crates/ql-cli/tests/selfhost_stage_tests.rs` 钉住。依据：`tools/README.md` 与 commit `bf28e6b9` 提交信息。

**B1 收尾口径（2026-12-08）**：B42 在 899 条语料上 3596/3596 全绿；B44 后语料 **904 条（882 `.ql` + 22 `.qi`）、3616 项**（分层 T0 31 / T1 58 / T2 302 / T3 104 / T4 404），HEAD `83842aa3` 实测 3616/3616 diff 0（94.1s）。本文档 §3 的 882/3528 为 B38b 时点记录；B2 计划基线已随 G18（varself）+ io 回归刷新为 **913 条 / 3652 项**（2026-12-09 B49 后，见 `2026-12-08-b2-stage2-plan.md`）。

## 4. 切片状态（main 视角，截至 2026-12-08 12:56，T4 通过）

| 切片 | 证据 | 状态 |
|---|---|---|
| S0 oracle | `crates/ql-frontend-oracle` 6 stage、`--root/--tier/--mode` | ✅ |
| S1 corpus/diff | `tools/frontend-diff.ps1` + report.json；corpus 882 冻结 sha256 | ✅ |
| L1 span | T0 全绿（16/16 起，final 31/31） | ✅ |
| L2 token | T0 全绿；parser.ql tokens 由 spanperf `da630b3e` 去 O(n²) | ✅ |
| L3 lexer | `ql test selfhost/frontend` lexer_test 绿 | ✅ |
| L4 字面量 | `l4-lex-strings`（`154a9cbb`）已合 | ✅ |
| P1/P2 parser | parser.ql 全量 + parser_test 绿（`9d1ab7d1`、parser3 `d1bc9080`） | ✅ |
| P3 类型 parser | p3wire `8c18a499` 接线；parser_type_test 绿 | ✅ |
| AST 全量 | aststage `71788e1b`/`094d682e`/`9d1ab7d1`；AST T0 31/31 | ✅ |
| H1–H4 HIR | hir.ql/hir_dump.ql/lower.ql 全合；HIR 31/31 T0、T4 全绿（`fb3015b6`…`dbc2652e`） | ✅ |
| main 接线 | main.ql 四 stage + `--root/--tier/--mode`（qlftools `7c0ed2f6`） | ✅ |
| F1/F2 测试 | f1recur `6f1e5812` 等；`ql test selfhost/frontend` 12/12 | ✅ |

**T4 收口链（2026-12-08）**：HIR 差分 `a2f961d5`→`0e6171cb`（T0 hir 31/31）→`fb3015b6`（ast 全量 93/93）→ 全语料归因（302 diff/26 error）→ B33 收口（hirtest `f066ff5c`、parser3 `d1bc9080`+`a229d5b4`、hirid `478aa378`、enum extern `dbc2652e`、stdlib 长路径 `b0bfc81d`+`9518e509`、语料 `2c6a9dfc`）→ T4 3452/3452（语料 863 时）→ B38b 3528/3528（882 条冻结口径，2026-12-08）。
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

## 6. 缺口 → 任务（2026-12-08 T4 通过后的状态）

B1 范围全部收口（T0–T4 全绿、自举测试 12/12）。剩余为范围外/后续：**B1.5** bridge 拆除（DP1，5–8 人日，B1 完成后评估）、**B2** 默认前端替换；以及 B1 不做项：Unicode 标识符、闭包、trait solver、effect system、`ql fmt` 输出保真。工具缺陷登记（未修）：`ql build` 失败残留 `<源名>.<纳秒>.codegen.ll/.obj`、`ql test` 不接受 `--link-arg`。
## 7. 工作约定（现行）

1. **唯一编译/验收者 tester**：作者零编译（禁 cargo/rustc/ql build）；每片合入前 tester 按任务书命令逐条验、报告贴 verbatim。
2. 写者各用 `git worktree`（`F:\qlang-wt\<slice>` 或 `F:\qlang-patches\wt\<slice>`），不写主 checkout；lead 先 `git apply --check` 再 cherry-pick。
3. 补丁 LF；`.ql` 源必须 UTF-8 无 BOM；stdlib 测试文件需 `git add -f`。
4. `tools/frontend-corpus.{txt,lock}` 改动（含 sha256 重算）仅 lead 批准后提交，随同改动文件。
5. 每片一个 commit（`feat(selfhost): ...` 等），提交信息写明基线 commit；分支未验绿不得合 main。
6. 磁盘：只用 F:，剩余不得低于 100GB；不自行清理。
