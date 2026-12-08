# 语言就绪度审计（2026-12-08）

> 目的：回答「语言能力是否已经完善、真实测试是否补全，能否保证自举顺利进行」。
> 口径：只写实测事实；每条结论带证据路径与实测日期。本文是审计记录，不是路线图。
> **2026-12-08 夜间订正**：语料/测试规模按最终冻结口径（**899 条 = 877 `.ql` + 22 `.qi`**）与 B42 复验重写；§5/§6/§7 的已解决项改为「已解决 + 证据」。无法在本 worktree 复跑的项标「未实测」。
> **2026-12-09 订正（最新口径）**：语料 **917 条 = 895 `.ql` + 22 `.qi`**（T0 32 / T1 63 / T2 303 / T3 105 / T4 414，**3668** stage 项）；UI 负例 **63 对**；IR golden **144 个**（142 pass + 2 bare）；可执行回归 **175 个**（190–196 为闭包 S1/S2 例）；check-baseline **338 / 437 / 99 / 24 / 1**。
> 验证链：B50（`c08d1b9c`，selfhost 前端 LLVM IR 与默认同 sha + harness 3656/3656）、B52（`74e4d8a5`，闭包 S2：`go` callable 端到端 exit 42 + harness 3668/3668 + `ql-runtime` 132 测试全绿）。B42 的 899/3596 为时点记录，保留不改。

## 1. 结论

- **前端自举（B1）已达成并复验**：`selfhost/frontend`（Qlang 写的 tokens/span/ast/hir 四阶段）在冻结语料上与 Rust oracle **逐字节一致**——**899 个文件（877 `.ql` + 22 `.qi`）× 4 阶段 = 3596/3596 PASS，diff 0 / known 0 / error 0**（2026-12-08 **B42** 重建复验，HEAD `c9822f48`，90.5s；qlf `5d139f41…`、oracle `8742d8df…`）。此前 B38b 在 882 口径 3528/3528，B41 仅余 `&T` 两个文件 4 diff，由 b1borrow `6cef14c1` + parser 前缀 `*`/`&` 修复 `c9822f48` 收口。harness `tools/frontend-diff.ps1` 的 **hir stage 已接线**，T0 `-Stage all` = **124/124**。
- **语言能力「对 B1 够用」已证实，但「全部完善」未成立**：B2 所需的能力缺口仍有清单（§4）。P2 所有权/析构 backlog 主体已落地：P2a（枚举 drop glue，M6a `0c61131b`）、P2b（重赋值旧值析构 G7，`f6ad76b6`）、P2c/临时值析构（p2temp `b8c5c15b`）、字面量纪律与 `&T` 参数（本轮 refparam + b1borrow 已落）。剩余：G7b（projection 重赋值）、完整 trait solver、`drop` 类型复制诊断等（§4.1/§3）。
- **真实测试已补到冻结口径**：IR golden 143 个（141 pass + 2 bare）且 codegen 注册表全部断言、无孤儿（irfixtures `a203ba8f`/irp2 `9a82d25b`）；UI 负例 **58 对**（uip2 `df7a7fa9` + uidiag 等价 `2be0dc83`）；stdlib 深测试 40/40（task-301 `55103a4d`）；自举前端测试 12/12；可执行回归 167 个（execp2 `1cbdaa11`）；cargo ql-cli 240 个测试文件（B38b 393 个测试全绿，本 worktree 零编译不复跑）。
- **提交态复验链**：B37（main `eb40dab5`）863 口径 3452/3452；B38b（`bf28e6b9`）882 口径 3528/3528 + T0 124/124 + stdlib 40/40 + selfhost 12/12；**B42（`c9822f48`，899 口径）3596/3596 全绿 + T0 124/124 + stdlib 40/40 + selfhost 12/12 + check-baseline 全 OK**；定向 cargo `check_command` 4/4、`codegen_core_ir` 5/5、`frontend_corpus_lock` 3/3 绿（lock 已按 b1borrow 刷新，`0839dc09`）。`executable_examples` 主树唯一的 120s 锁超时在非受限 worktree 下 4/4 复现为绿（环境类，非产品问题）。

## 2. 前端四阶段对齐（B1 出口）

| stage | 判据 | 结果 |
|---|---|---|
| tokens | oracle vs qlf stdout 逐字节 | PASS（T0 全绿；parser.ql 60s 超时问题已由 spanperf 缓存修复，0.48s） |
| span | 同上 | PASS |
| ast | 同上（含 `.qi` 接口形态、body-less fn span、unsafe 关键字 span、`&T` is_borrow） | PASS（AST T0 124/124；B42 全量 3596/3596） |
| hir | 同上（item id 分配、GenericParam、guardless arm、enum extern 旗标、参数 is_borrow、长路径诊断） | PASS（hir stage 已接线：T0 31/31、`-Stage all` 124/124；B42 3596/3596） |

语料：**899 条**（T0 31 / T1 58 / T2 302 / T3 104 / T4 404；**877 `.ql` + 22 `.qi`**），锁文件 `tools/frontend-corpus.lock`（B42 后已按 b1borrow 刷新，CheckOnly 0 drift），完整性校验 entries/hash-mismatch/missing/extra 全 0；口径由 `crates/ql-cli/tests/frontend_corpus_lock.rs` 钉住（逐行 sha256 + 分层 + 排序规则）。harness：`tools/frontend-diff.ps1`（`-Tier`/`-Stage`，hir 已接线）；**B42 全量差分 3596/3596，diff 0**。

## 3. 语言能力矩阵（B2 视角）

| 能力 | 状态 | 证据 |
|---|---|---|
| 词法/语法/模式（或、元组、范围模式） | 可用 | 语料 T0/T1/T2；`tests/ui` 58 对 |
| 泛型（函数/impl/extend、长度泛型、延迟实例化） | 可用（单包 + `.qi` 跨包部分） | W2；`stdlib/packages/array` Vec；跨包数组 extend 仍缺 |
| 操作符协议 | 可用 | 语料 `operator_protocol*`；M4（`crates/ql-typeck/tests/operator_protocol.rs` 26 条） |
| 闭包（捕获/逃逸诊断、Callable 16B ABI） | 可用（P2a/P2a.1） | `fixtures/codegen/pass/callable_*`、`codegen_affine_closure_diagnostics.rs` |
| Blob/切片（`StringView` 等） | 可用 | `stdlib/packages/string/src/lib.ql:131` 的 `pub struct StringView`（`cda4cc54`/`e34c3d83`）；语料跨包用例 |
| unsafe/裸指针（取址、写穿、偏移、越界 trap） | 可用 | 指针系 executable_examples 与 IR goldens |
| 并发（go/scope/Task/chan/atomic/mutex/parker；M:1） | 可用（S4/S5；M:N 不实施） | ABI v1.6；`std.task`/`std.chan` |
| 裸机（thumbv7m、QEMU、MPU/MMIO） | 可用 | S5.3a/b；`platform/` |
| I/O 与长路径（Windows `\\?\`、IOCP、post-1.6） | 可用（2026-12-08 起补只读句柄 flush=Ok 空操作，`f0188a82`） | `stdlib/packages/{io,fs}/tests/long_path.ql`（274 字节路径，2026-12-08） |
| 错误处理（Result/Option/`?`） | 可用（`?` 已真实传播，含跨包；剩余边界见 §4.2） | `project_check_dependency_question_mark.rs`、`codegen_cleanup_question_marks.rs` |
| 所有权/Drop（move self、跨包 Drop、泛型 Drop、枚举 drop glue） | **P2 主体收口**：P2a/P2b/P2c 已落地；`&T` 借用参数（Rust 前端 + 自举前端）已落地；字面量纪律已落地（litdisc `26db57aa`：只读去重常量 + 整数即时数）；G7b projection 重赋值已修（g7b `9eb9d2e9`，2026-12-08） | §4.1 |
| 借用/引用参数（`&T` 只读形参） | 可用（2026-12-08 refparam + b1borrow）：AST `is_borrow`、HIR `TypePointer is_const`，borrowck 拒绝逃逸；`&mut` 报「参考诊断」 | `fixtures/codegen/pass/readonly_borrow_parameter.ql`、`186_sync_readonly_borrow_parameter.ql` |
| trait 系统 | 仅直接 trait method 调用（无完整 solver） | roadmap「未支持」 |
| effect system / 完整 M:N 调度 / 语言级容器 | **未支持**（不在 B1 前提内） | roadmap「未支持」 |

## 4. 缺口清单（按对自举的影响排序）

### 4.1 P2 所有权/析构 backlog（task-296，B2 硬前提）——**已解决项标状态**
- enum 的 drop glue（跨包 + 泛型实例）：**已解决**（M6a `0c61131b`，2026-12-08 前即 main 祖先）。`collect_owning_items` 遍历 `ItemKind::Enum` 变体字段（`crates/ql-typeck/src/drop_impl.rs`），codegen 按 tag 生成 per-variant glue，`match` 按值搬 payload 被 borrowck 拒；p2enum 10 组 prebuilt 探针复验全部正确（逐 variant 析构、`?` 早退、泛型/跨包/嵌套枚举、重赋值、数组元组内枚举）。验收：`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`、`178_sync_question_mark_drops_owned_locals.ql`、`179_sync_extern_enum_payload_drop.ql`、`tests/ui/drop_move_enum_payload{,_generic}.{ql,stderr}`。
- 临时值析构：丢弃点析构自 M6b 起按丢弃点落地（表达式语句、`let _ =`、块尾、match 臂尾、调用实参）。最后一个实测缺口「语句位**无 else** `if` 的 then 分支尾临时值」**已解决**（p2temp，`b8c5c15b`，2026-12-08）：`crates/ql-mir/src/lower.rs` 的 `block_tail_needs_per_branch_discard` 让 then 块自己的 scope exit 析构；回归 `ramdon_tests/executable_examples/180_sync_if_stmt_then_temp_drop.ql`（exit=42）与 `fixtures/codegen/pass/if_stmt_then_temp_drop.ql`。
- 重赋值先析构旧值（G7）：**已解决**（`f6ad76b6`，2026-12-07）：`emit_reassignment_old_value_drop`（`crates/ql-mir/src/lower.rs:3696`）在两处 Assign 降级点条件析构旧值；回归 `crates/ql-mir/tests/drop_lowering.rs` 六个用例、`fixtures/codegen/pass/reassign_drop_old_value.ql`、`ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`。**G7b 带 projection 的字段/数组元素重赋值已修**（g7b `9eb9d2e9`，2026-12-08）：base 主路径已有 `RunCleanup(DropPlace)`，真缺陷是 per-leaf 跟踪容器 + 运行期下标命中已 move 洞时重复析构，修复为「无静态 leaf 名时不发 DropPart」（宁可漏一次被覆盖旧值，绝不双析构）；回归 `drop_lowering.rs` 4 例 + `fixtures/codegen/pass/projection_reassign_drops_old_value.ql`+`.ll` + `187_sync_projection_reassign_drops_old_value.ql`（exit 42）。
- **字面量纪律已解决**（litdisc `26db57aa`）：字符串字面量落在 `private unnamed_addr constant` 只读段并按内容去重（`StringLiteralKey` 去掉 `is_format` 的重复键），整数字面量为 LLVM 即时数；回归 `crates/ql-cli/tests/codegen_literal_data_ir.rs` + `ql-codegen-llvm` 单测。
- P2 剩余语义边界（有意记录，不作 P2 must-fix）：运行期下标覆盖「已 move 出的洞」时旧值可能泄漏（G7b 的保守取舍）；`*ptr = v` 不经本路径；`var self` 借用语义见 G15/G18（2026-12-08 G18 收口：`&self`/`&mut self`/`var self`/裸 `self` 方法体内不得从 self 搬出可析构字段/元组槽位/数组元素，UI 负例 3 对 + borrowck 单测 6 条；见 `ownership.md:153/:173`）。
- **c03「有 `Drop` 的类型复制」已闭合**（2026-12-08 复核）：复制点即移动，重复按值使用报 `used after move`（borrowck `consume_droppable_place`），锁于 `tests/ui/drop_type_moved_twice`（dropcopy `873c4f66`）与 `drop_semantics.rs`。题面 `drop(x)` 调用在 Qlang 不存在（名称解析即 `unresolved value`，探针 p2）。
- 2026-12-08 已落地：`&T` 借用形参（Rust 前端 refparam `6cfc0fc2`；自举前端 b1borrow `6cef14c1`：AST `is_borrow`、HIR `TypePointer is_const`，先 lower inner 再建 Pointer），回归 `fixtures/codegen/pass/readonly_borrow_parameter.ql` 与 `ramdon_tests/executable_examples/186_sync_readonly_borrow_parameter.ql`；`&mut` 形参给参考诊断。
- 状态：P2 的已解决项以上文 commit/回归为准；未解决项以可复现探针为准，确认缺口后按「编译器修复 + executable/IR/ui 三层回归」补。

### 4.2 B2 规范空隙的负例（uidiag task-299 + uip2）——**已交付**
- task-299 已交付：4 条 UI（operator missing impl / trait impl 签名不匹配 / extend 重复实例方法 / `?` 错误类型不匹配）+ 1 条 crates 侧跨包 Drop 工程测试（5 case）；分支提交 `5c824348`，等价实现 `2be0dc83` 已在 base 祖先链上。
- uip2（`df7a7fa9`，2026-12-08）新增 6 对 P2 负例：Drop 泛型参数 / 接收者非 `move self` / 按名调析构、`?` 在不可失败函数、`?` 跨 fallible 枚举种类、extend 重复方法；`tests/ui` 现为 **58 对**（工具基线期望 92 不变，因负例口径与 ui 数量分开计数）。
- 仍缺负例：跨包 Drop 的 `ql check` 负例（今天由 crates 侧工程测试覆盖，没有 `tests/ui` 夹具）。

### 4.3 IR 层覆盖（irfixtures task-298 + irp2）——**已解决**
- **143 个 IR golden**（`tests/codegen/pass` 141 + `bare/pass` 2）全部被 cargo 测试作为 IR 断言目标，无「只引用不断言」、无「完全未引用」、缺同名 `.ql` 0；467 条 codegen 路径字面量全部在盘（审计报告说的悬空 `dynamic_task_handle.ql` **不成立**）；
- 无 `.ll` 的 `.ql` 属 build-only/运行用例，不强行造 golden；irp2（`9a82d25b`，2026-12-08）新增 9 对 P2 语义 golden（枚举 drop glue / `?` 早退 / 重赋值旧值 / 语句位 if 尾临时值等），注册于 `crates/ql-cli/tests/codegen_p2.rs`；
- 审计说的 8 个孤儿 golden / 4 条 `expected_exit: 0` 弱断言已在 main `309838a1`/`ef5e7088` 修完（base 的祖先），新增 `crates/ql-cli/tests/codegen_corpus_registry.rs` 4 个不变式守卫（`a203ba8f`）；
- 剩余真实弱项：部分 execute 型 golden 只校验构建成功（合法），运行时行为由 executable_examples 覆盖。

### 4.4 B1.5（bridge 拆除，DP1，5–8 人日）——**S1–S6 全部完成**（B45 签收，`de54fc0f`；桥接安装入口已拆除，`dependency_bridge_direct.rs` 仅剩 Reporting/Quiet 两个 sink 数据）
- **前提更正（b1bridge 实测 2026-12-08）**：代码里并没有"名字键控 bridge 注册表"（`string_builders`/`prelude_fn_sources`/`op_protocols`/`builtin_values` 全仓 0 命中，`ql-driver` 无 session/init）；真实的耦合是 `crates/ql-cli/src/dependency_bridge_direct.rs` 里两条近重复的 ~120 行安装序列（reporting/quiet），以及 build/run/test 与 check/analysis 三条启动路径各自调用；
- **S1/S2 已完成并合入 main**（`9414d273`）：`bridge_system_call.rs` 新增 `SystemCall` 8 变体枚举（声明顺序单一来源）+ 统一 installer + 薄转发；design note `docs/plans/2026-12-08-b15-bridge-unify.md`；
- **S3 已完成**（b15s3，`12f1ace1`）：`BridgeInstallSink::extra_type_requirements`/`declaration_order` 两个 sink 输入 + `PACKAGE_UNDER_TEST_DECLARATION_ORDER` 落地；`collect_package_under_test_bridge_items` 改为「sink 渲染 + 安装器累积」单一来源（删掉自带累积）；单测 149/149 绿；
- **S4 已完成**（b15s4，`822b02b8`，2026-12-08）：`BridgeInstallEdition{Reporting,Quiet,PackageUnderTest}` + `BridgeInstallSite` 单入口；旧 3 个过渡壳函数体改为 `site.install()`，安装引擎模块私有；+2 不变量单测；bridge 单测 203/0、fmt 相对 diff=0、clippy 97w/0e 同基线；**S5/S6 已完成**（task-322，`5122b77e`）：3 个过渡壳删除、5 个调用点内联 `BridgeInstallSite`；S6 由 tester B45 签收（`--bin ql` 409/409、bridge 三 target、stdlib 40、selfhost 12、T0 124/124、check-baseline 五项、executable 170）。

### 4.5 已知工具缺陷（不在语言语义内，登记）
- **已修**（clifix `45ea4d74`，2026-12-08）：`ql build` 失败残留 `<源名>.<纳秒>.codegen.ll/.obj`（失败路径清理）；`ql test` 支持 `--link-arg`；`ql check .` 负例扫描口径改为与 package-mode 一致并稳定路径（file-mode 不再扫 `tests/ui`）；`tools/check-baseline.ps1` 同步加固；
- **未修**：构建非确定性：同源连续 rebuild 的 `main.exe`/`lib.lib` sha256 每次不同（`.qi` 稳定），疑似 codegen 临时名/调试信息进产物（B37 实测）。

## 5. 测试体系与覆盖（当前，2026-12-08 冻结口径）

| 层 | 规模 | 判据/入口 |
|---|---|---|
| 前端 oracle 语料 | **917 文件**（895 `.ql` + 22 `.qi`）× 4 stage = **3668 用例**；T0 128 项（B44 时点为 904/3616；2026-12-09 先后刷新 908→913→914→917，并入 QFW wire.ql、闭包 S1 四例与闭包体 helper 例 194） | `tools/frontend-diff.ps1`，逐字节；B44 在 904 口径 3616/3616 全绿（94.1s）；908 口径由 B48 复验 3632/3632；917 口径由 B52 终验 |
| cargo 集成测试（ql-cli） | **240 个 `.rs` 测试文件**（2026-12-08 盘面计数） | `cargo test -p ql-cli`；**B44 `--bin ql` 409/409 全绿**（B38b 393 的续测） |
| UI 负例 | **63 对** `.ql`+`.stderr`（含 dropcopy 2 对、G18 varself 3 对、go-closure 1 对） | `tests/ui` 逐字节；check-baseline ui=99（include-UI=437） |
| IR golden | **144 个 `.ll`**（142 pass + 2 bare；含 g7b projection golden） | `codegen_p2.rs` 9 对 + `codegen_reassign_drop_old_value_ir` 2 个 |
| 可执行回归 | **170 个 `.ql`**（execp2 6 + unixapi 2 + `187_sync_projection_reassign_drops_old_value`） | 退出码 + expected_exit（B44 干净 worktree 4/4，118.98s） |
| stdlib 冒烟 | **40 个** | `ql test stdlib`（B44 40/40） |
| 自举前端测试 | **12 个** | `ql test selfhost/frontend`（B44 12/12） |
| 平台/裸机 | QEMU thumbv7m、IOCP | `platform/`、`tests/codegen/bare` |

## 6. 下一步建议（顺序，2026-12-08 夜间状态）

1. **B1 收口（已达成）**：B42 在 899 冻结口径复验 **3596/3596 全绿**（diff 0 / error 0，90.5s），T0 124/124、stdlib 40/40、selfhost 12/12、check-baseline 全 OK——本轮「语言能力 + 真实测试」盘点以此文为准。
2. **P2 收尾（B2 硬前提）——已达成（2026-12-08 夜）**：G7b 已修（g7b `9eb9d2e9`：per-leaf 容器 + 运行期下标的双析构，修成「无静态 leaf 名时不发 DropPart」；回归 `drop_lowering.rs` 4 例 + `projection_reassign_drops_old_value` + 187 例 exit 42）；字面量纪律随 litdisc `26db57aa`、`&T` 随 refparam `6cfc0fc2`/b1borrow `6cef14c1`、c03 随 dropcopy `873c4f66` 均已闭合；B44 全绿（harness 3616/3616、T0 124/124、stdlib 40/40、selfhost 12/12、check-baseline 五项 OK、`--bin ql` 409/409）。
3. **B1.5**：S4 已完成（b15s4 `822b02b8`）；S5（删过渡壳）→ S6（全量回归）；之后用自举前端替换 Rust 前端做 stage2 差分（B2 起点）。
4. **门禁**：cargo 全量基线 + `ql test stdlib` + selfhost 12 + harness 3596 纳入本地脚本（当前无 CI；`tools/check-baseline.ps1` 已加固）。

## 7. 事实边界

本文所有数字来自 tester 报告或仓库实测。**B44（代码基线 `15fc59fd` + 文档 `60a3f783`，2026-12-08 21:2x）**：harness 3616/3616 diff 0/error 0（94.1s）、T0 124/124、stdlib 40/40、selfhost 12/12、check-baseline 338/432/94/24/1 OK、`--bin ql` 409/409、g7b 2/2 + drop_lowering 31/0、executable_examples 4/4（118.98s）。**环境注意**：`check-baseline` 与 examples 需在同 commit 干净工作树跑——主树 `ql check .` 会扫 ignored 的 `target\TARGET\...` 旧拷贝而漂移 1883/2282，主树 `target\debug\ql.exe` 不能写仓库非能力目录导致 examples 锁超时假红；TMP 须用 capability 目录（`F:\qlang\target\tmp`）。`cargo test -p ql-cli` 逐 target 全量未复跑，引用 B44 `--bin ql` 409 与 B38b 393。B42（`c9822f48`）的 3596/3596 为前一冻结口径；B44 3616/3616 为当前口径。凡未复跑处均标「未实测」。
