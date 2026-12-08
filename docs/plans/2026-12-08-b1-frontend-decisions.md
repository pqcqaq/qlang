# B1 前端自举：决策记录与执行口径

日期：2026-12-08　批准：lead　依据：`target/b1design/plan.md`（只读评估，225 行）与 `report.md`

## 0. 结论速览

- **B0（标准库自举）判「行为面达成、机制面未达成」**：21 个包全部 Qlang 实现、`ql test stdlib` 30/30、public API 覆盖、stdlib 无 `.rs`；但跨包 `use` 仍由 Rust bridge（`crates/ql-cli/src/dependency_bridge_*.rs`，63 文件/13334 行）在编译期注入源码。bridge 拆除单列 **B1.5**，不阻塞 B1。
- **B1（前端自举）规模**：Rust 前端 src 实测 5455 行（lexer 830 / parser 2421 / hir 1444 / ast 678 / span 82），Qlang 版估 6500–8000 行；24 个 ≤1 人日切片；**21–25 人日（1 人）/ 8–10 日历日（3 单写者并行）**，置信中低，S2 spike 后可修正上限。
- **唯一真风险不是"能不能写"，而是"能否逐字节复刻"**：诊断文本、遍历顺序、span、trivia、64 层嵌套上限、恢复关键字。因此前置必须有 Rust 侧 dev-only oracle 与冻结语料。

## 1. 决策（DP1–DP5）

| # | 决策 | 结论 |
|---|---|---|
| DP1 | B0 是否按"A-5 无 Rust 桥接"判未达成？ | **判"部分达成"**；行为面记 B0 达成，拆 bridge 作为 B1.5 独立任务（估 5–8 人日，B1 前端可跑后评估）。B1 允许 stdlib 继续经 bridge 使用。 |
| DP2 | B1 是否允许 arena + `Int` id 表示 AST/HIR？ | **允许**。Rust 版 HIR 本身即 9 个 arena + 7 个 u32 Id；不做"Qlang 直接表达自引用递归 enum"的验收要求（`Box[T]` 存在但语料无自引用先例）。 |
| DP3 | B1 验收是否排除非 ASCII 标识符/Unicode 空白？ | **排除**：语料实测标识符全 ASCII；harness 增加"全语料标识符必须 ASCII"断言；Unicode 标识符列为 B1.x。 |
| DP4 | 是否新增 dev-only Rust crate `ql-frontend-oracle`？ | **允许**：唯一可行的逐字节参照物；不进发布产物，仅 dev/CI 用。 |
| DP5 | 是否冻结语料 sha256？（2026-12-08 现状 **882 条 = 860 `.ql` + 22 `.qi`**，分层 T0 31/T1 52/T2 297/T3 104/T4 398（P2a 新增 1 fixture/1 ui/3 executable 后刷新）；旧口径 809/839/849/853/861/863/868/872 已过时，每次 `-Update` 须 lead 批准） | **冻结**：`tools/frontend-corpus.txt` + `tools/frontend-corpus.lock`；`-Update` 仅 lead 批准后可改。 |

## 2. 执行顺序与分工

1. **前置（并行）**：S0 oracle（只写 Rust，不编译）→ tester 验收；S1 语料/差分脚本（只写）→ tester 验收；S2 语言能力 spike（tester 唯一编译执行）→ `target/b1design/spike.md`，结论决定 L/P/H 切片上限。
2. **三轨并行实现（每轨单一写者，文件互斥）**：
   - 轨道 A：S0/S1/repo 的 `tools/*` 与 `selfhost/frontend/src/{span,token,lexer}.ql`、`dump.ql`；
   - 轨道 B：`parser*.ql` + `ast.ql`（arena 冻结后只读）；
   - 轨道 C：`hir.ql`、`lower*.ql`。
3. **唯一编译/验收者：tester**。作者零编译；每片合入前由 tester 按任务书命令逐条验，报告贴 verbatim。
4. 每片一个 commit（`feat(selfhost): ...`），合入前 `git apply --check` 干净基线；worktree 互斥，不写主 checkout。

## 3. 验收闸（逐层放大，零豁免）

| 层 | 语料 | 门 |
|---|---|---|
| T0 | 31 个文件（6 个 `fixtures/parser/{pass,fail}` + 13 个 `selfhost/frontend/src` + 12 个 `selfhost/frontend/tests`；分层规则见 `tools/frontend-diff.ps1:315-316`） | `-Stage tokens|span|ast|hir` 逐字节 0 差异；`-Stage all` = **124 项**（31×4，HIR 收尾时 qlf `06d55084…` 实测 124/124） |
| T1 | 52 组负例（parser 等，`.stderr`） | token/ast 0 差异 + 诊断逐字节 0 差异 52/52（`tests/ui` 今天 52 对 `.ql`+`.stderr`，2026-12-08 盘面计数） |
| T2 | 297 个 codegen pass | ast/hir 0 差异 |
| T3 | 104 个（fixtures/codegen + ramdon_tests 子集） | ast/hir 0 差异 |
| T4 | 全 882 条语料（860 `.ql` + 22 `.qi`），3528 个 stage 项 | `-Stage all` 0 差异、0 error，无 known-diff 空表 |

输出格式：`QLFE 1` 纯 ASCII 线性文本（`FILE/META/TRIV/TOK/NODE/DIAG/END` 行，结构化路径 `item.3.fn.block.2...`），见 plan §4；同一输入两次 sha256 必须相同。

**T4 闸门判定（2026-12-08 12:56，首次通过）**：`HEAD=9518e509`（语料刷新后 `2c6a9dfc`）`qlf_sha256=3ffc876e7a391d94a733d40c15764d29855d3c9f920f86ba0563fd88d956c1e8`；`frontend-diff -Tier all -Stage all` = **items 3452 / pass 3452 / diff 0 / known 0 / error 0 / elapsed 85.1s**（ALL GREEN）；T1 `.stderr` 47/47 EXACT；`ql test stdlib` 32/32、`ql test selfhost/frontend` 12/12、`ql check selfhost/frontend` 0 error。日志 `F:\qlang-patches\tester\B36_gate\`。

**B38b 复验（2026-12-08，main `bf28e6b9`，语料 882 条冻结口径）**：`frontend-diff -Tier all -Stage all` = **items 3528 / pass 3528 / diff 0 / known 0 / error 0**（882×4；T0/T1/T2/T3/T4 = 31/52/297/104/398）；`ql test stdlib` **40/40**、`ql test selfhost/frontend` **12/12**。cargo 侧把同一口径钉成回归：`crates/ql-cli/tests/frontend_corpus_lock.rs` 断言 882 行（860 `.ql` + 22 `.qi`）、分层 31/52/297/104/398 与逐行 sha256；`crates/ql-cli/tests/selfhost_stage_tests.rs` 断言 12 个 target 12/12；`crates/ql-frontend-oracle/tests/dump_determinism.rs` 断言四 stage 两次 dump 逐字节一致。依据：`tools/README.md`（B38b 段）与 commit `bf28e6b9` 提交信息。

> **口径更新（2026-12-08 B44 后）**：语料 904 条（882 `.ql` + 22 `.qi`）、3616 项；分层 T0 31 / T1 58 / T2 302 / T3 104 / T4 404；`-Tier all -Stage all` 3616/3616 全绿（HEAD `83842aa3`）。表内 882/3528 为 B38b 时点记录；**2026-12-09 起冻结语料为 913 条 / 3652 项**（G18 varself 3 对 + io scope_drop 1 个 + QFW wire.ql + 闭包 S1 四例进入语料）。

## 4. 范围声明（B1 不做）

Unicode 标识符、闭包（B1 不需要，遍历写顶层 fn）、trait solver、effect system、`ql fmt` 输出保真、bridge 拆除（B1.5）、`ql build` 默认前端替换（B2）。

## 5. 修订记录

- 2026-12-08：初版（DP1–DP5 拍板；S0/S1/S2 派工；B1 切片与验收闸冻结）。
- 2026-12-08（实现期）：**G2 验收口径修订**。`--link-arg=-Wl,--stack,8388608` 只保证 PE `SizeOfStackReserve=8MiB`（G2 管线正确），但 debug 栈帧实测约 248 B/帧，depth 100000 需 ≥16 MiB：release 16 MiB 3/3 通过（stdout 5000050000），8 MiB release 到 depth 80000 通过、90000 起崩。门禁改为 **release、`-Wl,--stack,16777216`、depth 100000 不崩**；8 MiB 仅作机制验证。S2 结论「8 MiB 可承载 depth 100000」作废。
- 2026-12-08：登记 B1 期工具缺陷（未修，待排任务）：① `ql build` 失败时把 `<源名>.<纳秒>.codegen.ll/.obj` 残留在源码目录（`selfhost/frontend/src` 与 stdlib 18 个包的 `tests/` 下均见）；② `ql test` 不接受 `--link-arg`，tests 构建无法传链接参数。
- 2026-12-08：新增两项必修 F1（`ql test` 库单元同名再导出 wrapper 自递归，task-256）与 F2（S1 corpus/lock 收录 B1 骨架 6 文件，task-257）；F1 修复合入前，B1 骨架的 `ql test` 验收挂起。
- 2026-12-08（T4 闸门通过）：四个 stage 在冻结语料上逐字节对齐，**T4 = 3452/3452 pass、0 diff/0 known/0 error**（语料 863 时；P2a 后 868 条/3472 项；最终冻结口径 882 条/3528 项由 B38b 复验全绿，见 §3）；收口链：HIR 差分 `a2f961d5`→`0e6171cb`（31/31）→B33 收口（hirtest `f066ff5c`、parser3 `d1bc9080`、hirid `478aa378`、enum extern `dbc2652e`、stdlib 长路径 `b0bfc81d`+`9518e509`，语料 `2c6a9dfc`）。B1 前端 parity 达成，余项为 B1.5（bridge 拆除）与 B2（默认前端替换）。

- 2026-12-08（HIR 收尾）：`hir` stage 与 Rust oracle 在 **T0 31/31 逐字节对齐**（`frontend-diff -Tier T0 -Stage hir` 31/31，`-Stage all` 124/124，qlf `06d55084…`）。lowering 修 7 处：Item/Diag pool run 连续性、表达式语句载荷槽、guardless match arm 的 guard/body 分类、alias 泛型、`extern "c"` 块内与顶层 fn 的 ABI、`pub extern` 块可见性、顶层 item id 先分配后 lower；harness 不再把 hir 当 unavailable stub。
