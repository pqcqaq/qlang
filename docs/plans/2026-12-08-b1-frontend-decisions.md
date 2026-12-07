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
| DP5 | 是否冻结 809 文件（+22 `.qi`）语料 sha256？ | **冻结**：`tools/frontend-corpus.txt` + `tools/frontend-corpus.lock`；`-Update` 仅 lead 批准后可改。 |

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
| T0 | 6 个核心文件 | `-Stage tokens|span|ast|hir` 逐字节 0 差异 |
| T1 | 42 组 parser 负例（`.stderr`） | token/ast 0 差异 + 诊断逐字节 0 差异 42/42 |
| T2 | 236 个 codegen pass | ast/hir 0 差异 |
| T3 | fixtures/codegen + ramdon_tests 子集 | ast/hir 0 差异 |
| T4 | 全 809 `.ql` + 22 `.qi` | `-Stage all` 0 差异，无 known-diff 空表 |

输出格式：`QLFE 1` 纯 ASCII 线性文本（`FILE/META/TRIV/TOK/NODE/DIAG/END` 行，结构化路径 `item.3.fn.block.2...`），见 plan §4；同一输入两次 sha256 必须相同。

## 4. 范围声明（B1 不做）

Unicode 标识符、闭包（B1 不需要，遍历写顶层 fn）、trait solver、effect system、`ql fmt` 输出保真、bridge 拆除（B1.5）、`ql build` 默认前端替换（B2）。

## 5. 修订记录

- 2026-12-08：初版（DP1–DP5 拍板；S0/S1/S2 派工；B1 切片与验收闸冻结）。