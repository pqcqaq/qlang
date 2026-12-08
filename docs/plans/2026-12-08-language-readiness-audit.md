# 语言就绪度审计（2026-12-08）

> 目的：回答「语言能力是否已经完善、真实测试是否补全，能否保证自举顺利进行」。
> 口径：只写实测事实；每条结论带证据路径与实测日期。本文是审计记录，不是路线图。

## 1. 结论

- **前端自举（B1）已达成**：`selfhost/frontend`（Qlang 写的 tokens/span/ast/hir 四阶段）在冻结语料上与 Rust oracle **逐字节一致**——863 个文件（P2a 后刷新为 868 条，B38 复验） × 4 阶段 = **3452/3452 PASS，0 diff / 0 known / 0 error**（2026-12-08，tester B37，main `eb40dab5`；B36 在 `9518e509` 同样全绿，连续两轮提交态复验）。
- **语言能力「对 B1 够用」已证实，但「全部完善」未成立**：B2（typeck/MIR/codegen 全部用 Qlang 重写）所需的能力缺口仍有清单（§4），其中所有权/析构的若干语义（P2 backlog）是 B2 的硬前提——注意 P2a（枚举 drop glue）经 p2enum 实测**已随 M6a `0c61131b` 落地**，§4.1 的其余项正在复核（见 §4.1）。
- **真实测试在补全途中**：IR 孤儿 fixture 已复核为「main 上早已收口」，本次新增语料不变式守卫（`a203ba8f`）；UI 负例补齐（task-299）待 tester 定稿；stdlib 深测试（task-301）已派工；全量 cargo 测试基线在跑（tester B38）。
- **提交态复验（B37，main `eb40dab5`）**：语料 CheckOnly PASS（863 条，hash/missing/extra 全 0）；全量差分 3452/3452 绿（91.7s）；T1 `.stderr` 47/47 EXACT；`ql test stdlib` 32/32；`ql test selfhost/frontend` 12/12；`ql check selfhost/frontend` exit 0 / 0 error。

## 2. 前端四阶段对齐（B1 出口）

| stage | 判据 | 结果 |
|---|---|---|
| tokens | oracle vs qlf stdout 逐字节 | PASS（T0 全绿；parser.ql 60s 超时问题已由 spanperf 缓存修复，0.48s） |
| span | 同上 | PASS |
| ast | 同上（含 `.qi` 接口形态、body-less fn span、unsafe 关键字 span） | PASS（AST T0 93/93 起点，T4 全量 3452/3452） |
| hir | 同上（item id 分配、GenericParam、guardless arm、enum extern 旗标、长路径诊断） | PASS |

语料：868 条（T0 31 / T1 48 / T2 296 / T3 96 / T4 397；846 `.ql` + 22 `.qi`；P2a 后刷新），锁文件 `tools/frontend-corpus.lock`，完整性校验 entries/hash-mismatch/missing/extra 全 0。harness：`tools/frontend-diff.ps1`（`-Tier`/`-Stage`，hir 已接线）。

## 3. 语言能力矩阵（B2 视角）

| 能力 | 状态 | 证据 |
|---|---|---|
| 词法/语法/模式（或、元组、范围模式） | 可用 | 语料 T0/T1/T2；`tests/ui` 47 对 |
| 泛型（函数/impl/extend、长度泛型、延迟实例化） | 可用（单包 + `.qi` 跨包部分） | W2；`stdlib/packages/array` Vec；跨包数组 extend 仍缺 |
| 操作符协议 | 可用 | 语料 `operator_protocol*`；M4 |
| 闭包（捕获/逃逸诊断、Callable 16B ABI） | 可用（P2a/P2a.1） | `fixtures/codegen/pass/callable_*`、`codegen_affine_closure_diagnostics.rs` |
| Blob/切片（`StringView` 等） | 可用 | `stdlib/packages/string`；语料跨包用例 |
| unsafe/裸指针（取址、写穿、偏移、越界 trap） | 可用 | 指针系 executable_examples 与 IR goldens |
| 并发（go/scope/Task/chan/atomic/mutex/parker；M:1） | 可用（S4/S5；M:N 不实施） | ABI v1.5/1.6；`std.task`/`std.chan` |
| 裸机（thumbv7m、QEMU、MPU/MMIO） | 可用 | S5.3a/b；`platform/` |
| I/O 与长路径（Windows `\\?\`、IOCP、post-1.6） | 可用 | `stdlib/packages/{io,fs}/tests/long_path.ql`（274 字节路径，2026-12-08） |
| 错误处理（Result/Option/`?`） | 可用（`?` 有跨包限制） | `project_check_dependency_question_mark.rs` 等 |
| 所有权/Drop（move self、跨包 Drop、泛型 Drop） | **部分**：P2 backlog 未收口 | §4.1 |
| trait 系统 | 仅直接 trait method 调用（无完整 solver） | roadmap「未支持」 |
| effect system / 完整 M:N 调度 / 语言级容器 | **未支持**（不在 B1 前提内） | roadmap「未支持」 |

## 4. 缺口清单（按对自举的影响排序）

### 4.1 P2 所有权/析构 backlog（task-296，B2 硬前提）
- enum 的 drop glue（跨包 + 泛型实例）：**已落地**（M6a `0c61131b`，2026-12-08 前即 main 祖先）——p2enum 用 10 组 prebuilt 探针复验全部正确（逐 variant 析构、`?` 早退、泛型/跨包/嵌套枚举、重赋值、数组元组内枚举）；task-296 收敛为补 executable/ui/IR 验收 + 文档纠偏；
- 临时值析构：丢弃点析构自 M6b 起已按作用域退出落地；p2enum 10 组探针（含枚举/结构/数组/元组临时、`?` 早退、重赋值、数组内枚举）确认绝大多数正确，唯一实测缺口是「语句位**无 else** `if` 的 then 分支尾临时值」（`if c { make(x) }` 走值路径共享槽、join 后无法无条件析构）→ **p2temp 已修**（task-302，`2071eec8`，待 tester 验收）；p2enum 同时确认「重赋值先析构旧值（G7）」已落地（M6a `0c61131b` 时期）；
- 仍缺：字面量纪律（字面量在只读数据段）、`&T` 借用参数（实测 `&Int` 形参报 `expected identifier path segment`，`*const` 需 unsafe）；
- 状态：所有 P2 项以可复现探针为准；确认缺口后按「编译器修复 + executable/IR/ui 三层回归」补。

### 4.2 B2 规范空隙的负例（uidiag，task-299）
- 现状：`tests/ui` 47 对里已有 5 对 operator protocol/trait bound/extend 负例（`4785bf22`，2026-12-08 09:30），但**跨包 Drop 完全没有负例**（该提交标题声称 cross-package drop，实际 10 个文件里没有跨包用例），`?` 错误类型不匹配、impl 签名不匹配、extend 重复实例方法 也未覆盖；
- task-299（uidiag）已交付：4 条 UI（operator missing impl / trait impl 签名不匹配 / extend 重复实例方法 / `?` 错误类型不匹配）+ 1 条 crates 侧跨包 Drop 工程测试（5 case，`5c824348`，待 tester 验收）；

### 4.3 IR 层覆盖（irfixtures，task-298，2026-12-08 复核）
- 136 个 IR golden（`tests/codegen/pass` 134 + `bare/pass` 2）**全部被 cargo 测试作为 IR 断言目标**，(b) 只引用不断言 0、(c) 完全未引用 0、缺同名 `.ql` 0；467 条 codegen 路径字面量全部在盘（审计报告说的悬空 `dynamic_task_handle.ql` **不成立**）；
- 无 `.ll` 的 119 个 `.ql` 属 build-only/运行用例（255 个 `.ql` − 136），不强行造 golden；
- 审计说的 8 个孤儿 golden / 4 条 `expected_exit: 0` 弱断言已在 main `309838a1`/`ef5e7088` 修完（base 的祖先），本次新增 `crates/ql-cli/tests/codegen_corpus_registry.rs` 4 个不变式守卫（commit `a87d1360`，待 tester 绿）；
- 剩余真实弱项：部分 execute 型 golden 只校验构建成功（合法），运行时行为由 executable_examples 覆盖。

### 4.4 B1.5（bridge 拆除，DP1，5–8 人日）
- **前提更正（b1bridge 实测 2026-12-08）**：代码里并没有"名字键控 bridge 注册表"（`string_builders`/`prelude_fn_sources`/`op_protocols`/`builtin_values` 全仓 0 命中，`ql-driver` 无 session/init）；真实的耦合是 `crates/ql-cli/src/dependency_bridge_direct.rs` 里两条近重复的 ~120 行安装序列（reporting/quiet），以及 build/run/test 与 check/analysis 三条启动路径各自调用；
- 已落地并合入 main（`66d9f135` → `9414d273`，tester 1294 passed/2 parent 既有红）：`bridge_system_call.rs` 新增 `SystemCall` 8 变体枚举（声明顺序单一来源）+ 统一 installer + 两个薄版式转发，`dependency_bridge_direct.rs` 3 个公开签名不变、body 变薄；design note `docs/plans/2026-12-08-b15-bridge-unify.md`（明确拒绝 `Box<dyn Any>` 运行期注册表，因 8 个 pass 输入输出类型各异）；
- 后续：S3（package-under-test 的额外类型需求改走 sink 输入）、S4（CLI 3 个入口收敛到单一 `BridgeInstallSite`）、S5（错误类型分叉保留，强行合一=改语义，不建议）、S6 全量回归。

### 4.5 已知工具缺陷（不在语言语义内，登记）
- `ql build` 失败残留 `<源名>.<纳秒>.codegen.ll/.obj`；
- `ql test` 不接受 `--link-arg`；
- `ql check .` 负例扫描口径（file-mode vs package-mode）与负例基线行数漂移；
- 构建非确定性：同源连续 rebuild 的 `main.exe`/`lib.lib` sha256 每次不同（`.qi` 稳定），疑似 codegen 临时名/调试信息进产物（2026-12-08 B37 实测）。

## 5. 测试体系与覆盖（当前）

| 层 | 规模 | 判据/入口 |
|---|---|---|
| 前端 oracle 语料 | 868 文件 × 4 stage = 3472 用例 | `tools/frontend-diff.ps1`，逐字节 |
| cargo 集成测试（ql-cli） | 226 个测试文件 | `cargo test -p ql-cli`（全量基线跑中） |
| UI 负例 | 47 对 `.ql`+`.stderr` | `tests/ui` 逐字节 |
| IR golden | 136 个 `.ll` | `crates/ql-cli/tests/codegen_*` |
| 可执行回归 | 391 个注册用例（`ramdon_tests/executable_examples`） | 退出码 + expected_exit（`executable_examples.rs`，0 ignore） |
| stdlib 冒烟 | 32 个（含 2 个长路径） | `ql test stdlib` |
| 自举前端测试 | 12 个 | `ql test selfhost/frontend` |
| 平台/裸机 | QEMU thumbv7m、IOCP | `platform/`、`tests/codegen/bare` |

## 6. 下一步建议（顺序）

1. 收口 task-299/301（UI 负例 + stdlib 深测试）→ tester blessing → 合 main；task-298 已复核并合入 203ba8f（语料不变式守卫）；
2. P2 backlog：P2a 已合入（`5478804f`）；p2temp 修最后临时值缺口（待验收）；字面量纪律/`&T` 参数仍是缺口；
3. B1.5 bridge 前两片合入后，用自举前端替换 Rust 前端做 stage2 差分（B2 起点）；
4. 补 `cargo test -p ql-cli` 全量基线并纳入日常门禁（当前无 CI，需本地脚本）。

## 7. 事实边界

本文所有数字来自 tester 报告或仓库实测；`cargo test -p ql-cli` 全量基线尚在运行（tester B38），成功后应回填 §5 并写入 roadmap。

