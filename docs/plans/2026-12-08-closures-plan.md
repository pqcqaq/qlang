# 闭包 / 回调能力切片计划

- 状态：草案（待评审）
- 基线：`54509367`（`docs(audit): record G18 var-self semantics closure`），独立 worktree `F:\qlang-wt\closureplan`
- 任务板：`task-327`
- 上游：`docs/plans/2026-12-08-b2-stage2-plan.md` §4.2（闭包，排序 2，6–10 人日）、`docs/plans/2026-12-08-language-readiness-audit.md` §3.6/§5
- 设计依据：`docs/design/ownership.md` §七、`docs/design/closures.md`（closure 设计记录）、`docs/design/stdlib-api.md`、`docs/design/callable-representation.md`
- 约束：本文写作与证据采集**零编译**（未运行 `cargo`/`ql`）。所有运行时行为断言来自既有测试源码、IR 金样与设计文档里的实测记录；凡未亲自复核的条目标注 `未实测`/`推测`。"已实现"指仓库内存在对应正向测试/金样或文档已验收记录，不代表本轮重新跑过。

证据等级约定：

- `已实现`：有正向测试、IR 金样或已验收记录，且本次核对过对应源码位置。
- `部分`：正向路径存在但覆盖有洞（缺某类形状/缺回归/仅 IR 层断言）。
- `缺`：有明确诊断拒绝或无实现。
- `未实测`：结论来自源码/文档推断，本轮未运行验证。

---

## §0 结论

1. **现在能用什么**：无捕获闭包、带期望签名的泛型函数当值、以及捕获标量/固定数组/元组/drop-free struct 的不可变闭包，都能作为值传递、返回、存进 struct 字段或定长数组、跨包传给依赖里的高阶函数。P2a（affine env）+ P2b1（逃逸闭包按 16B `{code, env}` 聚合按值传递）+ P2b2a（copy-like 聚合捕获）已经把"env 泄漏/双释放"关进了 IR 断言（`escaping_closures.rs` 断言 malloc/free 各一次、`{ ptr, ptr }` 形状）。这是可对外承诺的能力面。
2. **缺什么**：任何**拥有型**捕获（`String`、`TaskHandle`、带 Drop 的 struct）都不能逃逸（borrowck 明确报 "captures an owning value cannot be ... yet"）；`move` 只支持 copy-like；`var` 可变捕获没有；闭包不能进 `go` 任务；闭包捕获闭包没有；无期望签名的泛型函数值没有；捕获闭包不能跨 C 函数指针边界。根因可以一句话概括：**env 只有"整块 malloc / 整块 free"，没有 env 内字段的 drop glue，也没有"把源值所有权移进 env"的 MIR 语义**，所以任何 owning 值一进 env 就是双持，逃逸后必悬垂。
3. **最划算的下一刀**：S1「同步回调面收口：闭包值跨泛型体/跨包」（约 2–3 人日）。它不碰 ABI、不改 AST/HIR/QFW、不依赖 String ownership，只做两件事：把 stdlib 现有回调 API（`array.any/all`、`option.map`、`result.map_ok`、`hashmap.HashMap.new`）在"调用方闭包捕获标量/copy-like"形态下测通并补回归，以及钉住 `docs/design/stdlib-api.md:562` 那个唯一未实测点（闭包 16B 值在泛型体复制路径上的复制/存储/释放语义）。风险集中在这一个未知点上，收益直接覆盖 stdlib 回调目标面的多数条目。
4. **排序建议**：S0 基线校准（0.5–1 人日）→ **S1 同步回调面（2–3）** → S2 `go`/fiber 闭包（2–4，唯一能解锁 `task.spawn_blocking` 带捕获配置的路径）→ S4 无期望签名泛型函数值（2–3，与 S2 可并行）。S3 owning 捕获不排期：它被 P2 `String` ownership 硬阻塞，强行放开就是悬垂/双释放。可变捕获、`&mut`、`Fn` trait / `dyn`、捕获闭包跨 FFI、C 边界捕获闭包是明确非目标。
5. **与 B2 的关系**：闭包不是 B2 的阻塞项（`b2-stage2-plan.md` §4.2 排序 2，6–10 人日）；本计划 4 个可开工切片合计 6–10 人日，与 b2 给闭包的预算一致。所有切片都不改 AST/HIR（捕获分析在 MIR 层），因此前端语料 `frontend-diff` 预期保持 3616/3616、QFW 版本不动，可与 B2 并行；唯一需要协调的是 S1 若在泛型体复制路径上发现问题，要和 B2 的泛型体线共同修。

---

## §1 现状能力矩阵

| # | 能力 | 证据（file:line / 测试 / 文档） | 状态 |
|---|---|---|---|
| 1 | 无捕获闭包：构造、调用、作值 | `fixtures/codegen/pass/non_capturing_closure_build.ql`；`tests/codegen/pass/non_capturing_closure_build.ll`；`crates/ql-codegen-llvm/src/renderer/mod.rs:8872-8889`（`render_function_constant` 生成 `{ ptr @thunk, ptr null }`）；`docs/roadmap/current-supported-surface.md:298` | 已实现 |
| 2 | 有期望签名的闭包参数类型推断 | `crates/ql-typeck/src/typing.rs:3187-3282`（`check_closure`：显式注解 > 期望 `Ty::Callable` 参数 > Unknown）；`:3310-3345`（立即调用按实参回填） | 已实现 |
| 3 | 不可变捕获（非 `move`）：按值复制进 env | `crates/ql-mir/src/lower.rs:2906-2974`（`CaptureBinding::Local/Param`，捕获体 `capture_{name}` 绑定）；`crates/ql-codegen-llvm/src/abi.rs:159-192`（白名单）；`ramdon_tests/executable_examples/148_sync_captured_closure_env_call.ql`（capture `base`）、`149_sync_captured_closure_multi_capture.ql`（Int+String 捕获、别名只 free 一次） | 部分（只读；`var` / pattern-bound 拒；`String` 仅非逃逸可用） |
| 4 | 按值 / `move` 捕获（copy-like） | `crates/ql-mir/src/lower.rs:2941-2946`（`move_captures_lowerable = !is_move \|\| captures.all(copy_like_capture_ty)`）；`ramdon_tests/executable_examples/175_sync_copylike_array_tuple_capture.ql` 中 `let m = move () => pair`（exit 42）；`fixtures/fmt/closures.ql`（`move (value: Int) => value`） | 已实现（copy-like 聚合）；owning 的 `move` 见 #5 |
| 5 | `move` 捕获 owning 值（`String`/`TaskHandle`） | `crates/ql-borrowck/src/analyze.rs:3678-3688` 诊断 "`move` closures can only capture copy-like values yet"；`crates/ql-cli/tests/copylike_closure_diagnostics.rs` 负例 `move_owning_capture` | 缺 |
| 6 | 捕获变量的 drop / env 释放 | `crates/ql-codegen-llvm/src/renderer/mod.rs:793-798`、`:1026-1029`（`Ty::Callable` → `render_callable_env_free`）、`:8857-8870`（gep 取 env 后 `free`，null env 为 no-op）；`escaping_closures.rs` 的 `..._is_released_once` / `reassigned_..._replaces_environment`（2 个 env）；`docs/design/callable-representation.md` 记录 `needs_drop(Ty::Callable)=true` | 部分（env 整块 free 已实现；env **内字段** 无 drop glue，所以 owning 捕获不能进 env 逃逸） |
| 7 | 闭包作参数（高阶函数） | `crates/ql-codegen-llvm/src/tests/escaping_closures.rs::escaping_closure_passed_to_higher_order_function`；`174_sync_copylike_struct_capture_escape.ql` 的 `apply(g:(Int)->Int, value:Int)` | 已实现（标量/copy-like 捕获） |
| 8 | 闭包作返回值 | 同上 `escaping_closure_returned_from_function_is_affine_env_first`（`make_adder`）；`174` 的 `make_adder` exit 42 | 已实现（标量/copy-like 捕获） |
| 9 | 闭包逃逸到 struct 字段 / 数组元素 / 局部别名 | `escaping_closures.rs::escaping_closure_stored_in_struct_field_is_released_by_container_drop`、`..._stored_in_array_is_released_by_container_drop`、`..._stored_in_local_is_released_once`；`crates/ql-cli/tests/codegen_cleanup_capturing_closures.rs` | 部分（copy-like 可；owning 拒；static item 拒，见 #10） |
| 10 | 闭包存入 static item | `crates/ql-borrowck/src/analyze.rs:4159-4167`（`ClosureEscapeKind::StaticItem`），无正向用例 | 缺 |
| 11 | `move` 闭包语法与格式化 | `crates/ql-ast/src/expr.rs`（`Closure { is_move, .. }`）；`crates/ql-parser/src/expr.rs:293`（`is_move`）；`fixtures/fmt/closures.ql` + `closures.expected.ql`；`crates/ql-hir/src/body.rs:126`（`is_move` 保留进 HIR） | 已实现（语法/格式化）；语义限 copy-like |
| 12 | 可变绑定捕获（`var` 局部） | `crates/ql-mir/src/lower.rs` `capture_bindings` 对 `local.mutable` 直接返回 `None`；`analyze.rs:3646-3660` 诊断 "closures cannot capture the mutable local `{}` yet" | 缺（非目标，见 §4 R9） |
| 13 | 闭包捕获闭包 / 嵌套闭包 | `crates/ql-borrowck/src/analyze.rs` 有 `ClosureEscapeKind::CapturedByClosure`；`crates/ql-codegen-llvm/src/abi.rs:182-192` 白名单不含 `Ty::Callable`；`fixtures/fmt/closures.ql` 有嵌套语法 `(outer) => (inner) => outer + inner` 但只是格式样例 | 缺（未实测，推测在类型/借用层即拒绝） |
| 14 | 闭包进入 `go` 任务（并发） | `crates/ql-codegen-llvm/src/renderer/mod.rs:328` 诊断 "only lowers `go` for direct calls to named functions"；`analyze.rs:3628`（`TaskSpawn` 逃逸文案）、`:4191-4207`；运行时 ABI 已备：`crates/ql-runtime/src/fiber/abi.rs:21` `qlrt_task_spawn(thunk, env, env_size, out_size, stack_size)`；`docs/design/closures.md` 记录 D4/E-04（fiber thunk+env 形态） | 缺（运行时/ABI 侧已就绪，codegen+borrowck 未接） |
| 15 | 捕获闭包跨 C 函数指针边界 | `fixtures/codegen/pass/callable_c_fn_pointer_boundary.ql`（非捕获可）；`crates/ql-cli/tests/codegen_affine_closure_diagnostics.rs` 负例文案 "a capturing closure cannot cross the C function pointer boundary yet" | 部分（非捕获可；捕获拒，非目标） |
| 16 | 泛型函数当值（有期望签名、跨包） | `crates/ql-cli/tests/project_run_dependency_generic_function_values.rs` 3 个测试（实参、注解局部、stdlib `std.option.is_none`）均 exit 42；`crates/ql-codegen-llvm/src/emitter/mod.rs:2090-2116`（按 expected signature 推断实例化并生成 specialized forwarder）；`current-supported-surface.md:305`、`:323` | 已实现（仅限有期望签名） |
| 17 | 泛型函数当值（无期望签名 / 单文件入口） | `crates/ql-codegen-llvm/src/emitter/mod.rs:1750-1774`（"generic function `{}` can only be used as a call, not as a value" / "LLVM IR backend foundation does not support generic functions yet"）；`:2098-2106`；`docs/roadmap/current-supported-surface.md:323` | 缺 |
| 18 | 跨包使用闭包（16B 按值过桥） | `crates/ql-cli/tests/project_run_dependency_capturing_closure_hof.rs`（dep 返回闭包、app 把捕获闭包传进 dep HOF，`ql run app` exit 45）；`docs/design/callable-representation.md`（跨包桥 16B `{ code, env }`） | 已实现（标量/copy-like 捕获） |
| 19 | env-first ABI 稳定性（16B QL ABI + 8B `extern "c"`） | `docs/design/callable-representation.md`（`Ty::Callable` 两指针字、env-first 调用约定、`.qi` 接口文本与符号不变）；`crates/ql-codegen-llvm/src/abi.rs:26`、`:37`、`:89`、`:145-151` | 已实现 |
| 20 | 闭包测试覆盖（IR 金样 / 负例 / 运行时） | 9 个闭包相关 `.ll`：`annotated_local_closure_build`、`callable_c_fn_pointer_boundary`、`callable_env_representation`、`capturing_closure_reassigned_alias_call`、`cleanup_reassigned_capturing_closure_value`、`closure_backed_callable_const_static_build`、`non_capturing_closure_build`、`non_capturing_param_closure_build`、`typed_non_capturing_param_closure_build`；`fixtures/codegen/pass` 32 个闭包/callable fixture；`fixtures/codegen/affine_reject` 28 个负例；ql-cli 侧 6 个闭包测试文件 + `tests/ui` 快照 | 部分（`move` copy-like 只有运行时例 175，无 IR 金样；owning/TaskHandle/嵌套/`go` 无正向；`closurereg` 分支 `c97b9bcc` 的 5 个 stale `.ll` bless 未并入） |

补充证据：`docs/design/syntax.md:621` 仍写"`move` 闭包、捕获闭包逃逸出定义函数"未实现，与 HEAD 冲突（#4/#8 已可用），属过期文档，S0 订正。`docs/architecture/repository-structure.md:271` 的基线数字（`--include-ui-negatives` 424、`tests/ui` 86）与 `tools/check-baseline.ps1:17-22`（435/97）不一致，同样 S0 订正。

---

## §2 缺口与根因

每条都指向具体代码位置，并标"可能需改 crate"。G1–G6 是能力缺口，G7–G10 是验证/工程缺口。

### G1 owning 捕获不能逃逸（`String` / `TaskHandle` / Drop struct）

- 现象：borrowck 允许把 `String`、`TaskHandle` 捕获进 env（非逃逸），但一旦返回、作实参、进字段/数组/元组、进 `go`，就报 "a closure that captures an owning value cannot be ... yet"（`crates/ql-cli/tests/copylike_closure_diagnostics.rs` 的 6 个 `owning_capture_*` 负例）。
- 位置：`crates/ql-borrowck/src/analyze.rs:3665-3677`（env 捕获白名单）、`:3730` 起的 `check_closure_statement_escapes`、`:4058-4108` 的逃逸数据流与 `ClosureEscapeKind`；`crates/ql-mir/src/lower.rs:2941-2953`（`move_captures_lowerable` 只认 copy-like）；`crates/ql-codegen-llvm/src/emitter/closures.rs:372`/`:390`（只特化可 lower 的捕获）。
- 根因：**env 内字段没有 drop glue**。env 是 codegen 私有的裸 malloc 块（布局在 `crates/ql-codegen-llvm/src/emitter/closures.rs`），释放路径只有一个 `free(env)`（`crates/ql-codegen-llvm/src/renderer/mod.rs:8857-8870`）；捕获字段的析构（`TaskHandle` 的运行时释放、将来 `String` 的析构）无处执行。同时 MIR 没有"把源值所有权移进 env"的语义（`CaptureBinding` 只有 Local/Param 两种读绑定），owning 值进 env 只能位拷贝 → 源与 env 双持。
- 可能需改 crate：`ql-mir`（捕获绑定加所有权/消费语义）、`ql-codegen-llvm`（per-closure env drop glue：静态 drop 函数或 env 前缀带 drop fn ptr；env 布局表）、`ql-borrowck`（owning 逃逸放开的条件与 move-out 效应）、`ql-typeck`（copy-like / owning 谓词）。
- 依赖：**`String` ownership（P2）**——`docs/design/ownership.md:365` §八「三种字符串形态与所有权」把 owned/borrowed/literal 三种形态列为待落地，`docs/plans/2026-12-05-string-ownership-plan.md:84` 明确"`String` 仍可复制，P2 的翻转本身未开始"；在 String 无编译器析构前放开 owning 逃逸就是悬垂。

### G2 `move` 只支持 copy-like

- 位置：`crates/ql-mir/src/lower.rs:2941-2946`；`crates/ql-borrowck/src/analyze.rs:2038-2073`（`is_move` 的捕获按 `MoveReason::MoveClosureCapture` 消费已实现）、`:3678-3688`。
- 根因：MIR 侧"消费"语义已有，但 lowering 只会把捕获**复制**进 env；没有"移入 env + 清源 drop flag"的表达。与 G1 同一实现（都是 env 内 owning 值）。
- 可能需改 crate：`ql-mir`、`ql-codegen-llvm`。

### G3 可变捕获

- 位置：`crates/ql-mir/src/lower.rs`（`capture_bindings` 对 `local.mutable` → `None`）；`crates/ql-borrowck/src/analyze.rs:3646-3660`。
- 根因：需要 `&mut` 捕获 / `FnMut` 语义（与 16B 不可变 callable 表示冲突），`docs/design/closures.md` §9 明确不做。
- 结论：非目标，保持诊断即可。

### G4 闭包不能进 `go` 任务

- 位置：`crates/ql-codegen-llvm/src/renderer/mod.rs:328`（只 lower 具名函数直调）；`crates/ql-mir/src/lower.rs` 的 `ExprKind::Go`（`:2052`/`:2414`/`:2984`/`:4157` 一带）；`crates/ql-borrowck/src/analyze.rs:3628`、`:4191-4207`（`TaskSpawn` 逃逸）。
- 根因：运行时 ABI 已留好 env 通道——`crates/ql-runtime/src/fiber/abi.rs:21` 的 `qlrt_task_spawn(thunk, env, env_size, out_size, stack_size)`，codegen 目前对具名函数传 `(ptr null, i64 0)`。缺三样：(a) `go` 的 callee 支持 callable 值（MIR + codegen 需要"从 env 取函数指针再 call"的通用 thunk）；(b) env 复制进任务帧的所有权转移；(c) borrowck `TaskSpawn` 逃逸规则按 `docs/design/concurrency.md` E-04 放宽。
- 可能需改 crate：`ql-mir`、`ql-codegen-llvm`、`ql-borrowck`；`ql-runtime` 尽量零改动（优先 env 独立分配，任务帧只存 16B callable）。
- 说明：`go` 目前连非捕获闭包都不支持，不只是捕获闭包。

### G5 C 函数指针边界上的捕获闭包

- 位置：`crates/ql-codegen-llvm/src/emitter/` 的 C ABI adapter（`render_callable_c_abi_adapter` 一带）与 `codegen_affine_closure_diagnostics.rs` 的文案。
- 根因：8B `extern "c"` 函数指针没地方放 env；要支持就得引入 per-value 全局槽或线程局部存储，带来重入/线程安全代价。
- 结论：非目标（`docs/design/closures.md` 的 S5/R4 决策），保持诊断。

### G6 闭包捕获闭包 / 嵌套 env

- 位置：`crates/ql-codegen-llvm/src/abi.rs:182-192` 白名单不含 `Ty::Callable`；`analyze.rs` 的 `ClosureEscapeKind::CapturedByClosure`；`fixtures/fmt/closures.ql` 只有格式样例。
- 根因：内层 env 的所有权/析构要在 env 字段里递归表示（与 G1 的 env drop glue 同根），且 MIR 捕获绑定需要允许 callable 类型。
- 可能需改 crate：`ql-typeck`、`ql-mir`、`ql-codegen-llvm`。
- 结论：等 G1 的 env drop glue 方案定了再评估（S5 spike，不排期）。

### G7 无期望签名的泛型函数当值

- 位置：`crates/ql-codegen-llvm/src/emitter/mod.rs:1750-1774`、`:2090-2116`；`current-supported-surface.md:323` 记为缺口。
- 根因：实例化信息目前只在"有 expected `Ty::Callable` signature"时由 codegen 侧反推（`infer_function_value_type`），typeck 没有从下游使用点/无上下文推断泛型函数值的通路。
- 可能需改 crate：`ql-typeck`（函数值类型推断/实例化）、`ql-codegen-llvm`。与闭包无直接依赖（独立切片 S4）。

### G8 同步高阶函数的泛型体复制路径未实测

- 位置：`docs/design/stdlib-api.md:562` 明确记录："闭包 ABI（16B `{ code, env }`）在泛型体复制路径上没有实测；跨包泛型桥只对已镜像 pub 表面有实测"。
- 现状：stdlib 的回调 API 本身就是泛型函数（`array.any[T,N]`、`option.map[T,U]`、`HashMap[K,V].new`），调用方闭包会被 16B 复制进泛型体、被调用、可能被存储/释放；这条路径没有端到端用例。
- 性质：**验证缺口，不是已确认 bug（未实测/推测）**。若不通，S1 从"验证+补回归"升级为"修泛型体复制路径"，估算上调。
- 可能需改 crate：若发现问题，多半在 `ql-codegen-llvm` 泛型体实例化/复制路径（也可能牵动 `ql-typeck`、`ql-cli` 泛型桥）。

### G9 文档与 IR 金样漂移

- `docs/design/syntax.md:621`：把 `move` 闭包与"捕获闭包逃逸"列为未实现，与 HEAD 冲突（#4/#8）。
- `docs/design/callable-representation.md`：边界描述停留在 P2a 之前（跨包捕获闭包值"仍拒"已被 P2b1/P2b2a 部分推翻）。
- `docs/architecture/repository-structure.md:271`：基线 424/86 与 `tools/check-baseline.ps1:77-83` 的 435/97 冲突；`:246` "executable_examples 171" 也与当前计数不符。
- `tests/codegen/pass` 5 个闭包 `.ll` 相对当前 codegen 已 stale：分支 `closurereg` 的 `c97b9bcc`（`test: bless stale closure IR goldens on current codegen`，253+/102-，未并入 HEAD）正是修这 5 个文件（`annotated_local_closure_build.ll`、`closure_backed_callable_const_static_build.ll`、`non_capturing_closure_build.ll`、`non_capturing_param_closure_build.ll`、`typed_non_capturing_param_closure_build.ll`）。
- 影响：不做 S0，L2/L3 的失败会被误判为"本次切片引入"。

### G10 测试覆盖缺口

- `move` copy-like 只有运行时例（175），没有 IR 金样；owning `move` 只有负例。
- `TaskHandle` 捕获（白名单允许）没有任何正向用例，也没有"env 释放是否会漏掉句柄析构"的用例——按 G1 的分析，逃逸路径被拒，非逃逸路径句柄仍由源 local 负责，暂时自洽；但一旦放开逃逸就是 G1。
- 嵌套闭包、`go` 闭包、闭包进容器后的运行时行为都无用例。
- `check-baseline`/`frontend-diff` 都不覆盖这些运行时语义，所以缺口不会被现有闸门发现。

---

## §3 切片计划

切片顺序：**S0 → S1 → S2 → S4**；S3 阻塞（等 P2 `String` ownership），S5 延后 spike。每个切片的 L1/L2/L3 是"该切片必须自己跑绿"的口径，不是全仓库发布闸门。

统一命令口径（PowerShell，工作树根）：

- L1：`cargo test -p <crate> [--test <name>]`
- L2：
  - `pwsh -NoProfile -File tools/frontend-diff.ps1 -Tier all -Stage all` → 3616/3616、diff 0、exit 0
  - `cargo test -p ql-cli --test ui` → `tests/ui` 130 条 fixture 的 stderr 快照全对（其中 97 条当前期望 error，见 L3）
  - `cargo test -p ql-cli --test executable_examples` → HEAD 文件计数 168（b2 计划口径 170，S0 核对后以刷新值为准）
  - IR：各 `cargo test -p ql-cli --test codegen_*_ir` → HEAD `tests/codegen/pass/*.ll` 计数 142（b2 计划口径 143/144，S0 核对）；`tests/codegen/fail` 24
- L3：
  - `pwsh -NoProfile -File tools/check-baseline.ps1` → 338 / 435 / 97 / 24 / 1（`.`；`--include-ui-negatives`；`tests/ui`；`tests/codegen/fail`；`docs`），见 `tools/check-baseline.ps1:77-83`
  - `ql test stdlib` → 40/40（B44 记录，`docs/plans/2026-12-08-language-readiness-audit.md:86`）
  - `ql test selfhost/frontend` → 12/12（同上 `:87`）
  - 若碰前端：stage1/stage2 双跑 `.ll` 0 差异 + `frontend-diff` 全绿（b2 计划 R9 出口定义）

> 口径提醒：b2 计划里的 170（executable_examples）与 143/144（IR）与 HEAD 文件计数（168、142）差 2/1–2。差异来自"计划表手工计数 vs 驱动实际枚举"（`crates/ql-cli/tests/executable_examples.rs` 的用例表引用 168 个唯一顶层文件），S0 用驱动实际输出钉死口径并回写 b2 计划，避免后续两个数字打架。

### S0 基线校准与回归补洞（0.5–1 人日）

- 目标：让 L2/L3 闸门可信，消除后续切片排查噪音。
  1. 处理 5 个 stale `.ll`：重跑确认后 bless（参考 `closurereg`/`c97b9bcc`，但不要直接 cherry-pick，逐字节复核）。
  2. 钉死口径：实跑 `executable_examples` 与 IR 测试，记录实际条数；更新 `b2-stage2-plan.md` 与本文的数字。
  3. 文档订正：`syntax.md:621`、`callable-representation.md` 能力边界、`repository-structure.md:271`/`:246` 数字。
  4. 补 `move` copy-like 的正向金样（175 已有运行时例，补一个 IR 金样或显式 IR 断言，防止 `move` 语义被回退）。
- 写域：`tests/codegen/pass/*.ll`、`fixtures/codegen/pass/*.ql`（可选）、`docs/design/syntax.md`、`docs/design/callable-representation.md`、`docs/architecture/repository-structure.md`、`docs/plans/2026-12-08-b2-stage2-plan.md`（仅数字）。
- 依赖：无。
- L1：`cargo test -p ql-codegen-llvm`；`cargo test -p ql-cli --test codegen_capturing_closure_ir --test codegen_core_ir --test codegen_affine_closure_diagnostics`。
- L2：frontend-diff 3616/3616；ui 130 全对；executable_examples 实跑计数全绿；IR 实跑计数全绿；codegen/fail 24。
- L3：check-baseline 338/435/97/24/1；stdlib 40/40；selfhost 12/12。
- 预期：数字口径唯一、金样 0 stale、文档与代码一致；不产生新 `.ll` 之外的代码改动。

### S1 同步回调面收口：闭包值跨泛型体 / 跨包（2–3 人日，**推荐下一刀**）

> **状态（2026-12-09）：已落地。** `6a65c80a` 交付 190–193 四例 + stdlib-api 段；`621d92fd` 修「闭包体可达性」导致的 `could not pick an instantiation`（根因：签名表只走顶层 body，`ClosureDecl.lowered_body` 未走查）；`66aaf6b4` 修三例 fixture 自算术错。tester B50b：harness 3656/3656、T0 128/128、executable_examples 190–194 全绿、stdlib 41/41、selfhost 12/12。

- 目标：让 stdlib 现有同步回调 API 在"调用方闭包捕获标量 / copy-like 聚合"形态下端到端可用，并把 `stdlib-api.md:562` 的未实测点钉死。
  - 覆盖：`array.any/all`（`stdlib/packages/array/src/lib.ql:63`/`:72`）、`option.map/and_then/filter`（`option/src/lib.ql:45`/`:52`/`:59`）、`result.map_ok/and_then_ok`（`result/src/lib.ql:55`/`:69`）、`HashMap[K,V].new` 的 `hash_key/keys_equal/release_*` 回调（`hashmap/src/lib.ql:1260-1270`）。
  - 形态：捕获 1–2 个标量/copy-like 值的闭包，分别作"直接实参"和"存局部变量再传"两种用法，跨包（app 调依赖的 stdlib/项目包）。
  - 验收物：至少 2 个运行用例（1 个 stdlib HOF + 1 个跨包 `HashMap` 捕获配置）+ 1 个 IR 金样（若路径需要）。
- 写域：`crates/ql-codegen-llvm/src/emitter/closures.rs`、`crates/ql-codegen-llvm/src/emitter/mod.rs`（泛型体复制路径若缺）、`crates/ql-cli/tests/`（新增 project test + executable example）、`ramdon_tests/executable_examples/`（新编号）。只读不动 stdlib API 签名。
- 依赖：S0。
- L1：`cargo test -p ql-codegen-llvm`；`cargo test -p ql-cli --test project_run_dependency_capturing_closure_hof --test project_run_hashmap_dependency`（若存在，否则新增 test 文件）。
- L2：frontend-diff 3616/3616（预期不变，若碰前端必须全绿）；ui 130；executable_examples 168（+N 新增）；IR 142（+N 新增）；codegen/fail 24。
- L3：check-baseline 338/435/97/24/1（预期不变）；stdlib 40/40；selfhost 12/12。
- 预期：4 组 stdlib 回调 API 从"缺验证"变为"已实测可用"；若泛型体复制路径有 bug，在此切片内修复并记录根因（可能升级为 3–4 人日）。
- 退出条件：跨包 `HashMap` 捕获配置闭包 + stdlib HOF 捕获标量闭包两个 project test 稳定 exit 42，且 IR 中 env 形状符合 callable-representation 的 16B 约定。

### S2 `go` / fiber 闭包（P2b3，2–4 人日）

> **状态（2026-12-09）：已落地并验收（`310f48a3`）。** tester B52：ql 编译 0 红、go_closure_captures 6/6、go_closure_callee 4/4、callable_values 45/45、ui 基线 437/99、示例 195/196 exit 42、harness 3668/3668、stdlib 41、selfhost 12、ql-runtime 132 测试全绿。遗留观察项：任务 env 分配对齐 8（`closurego2` 小修中，理论 UB）。

- 目标：`go` 接受 callable 值。按 `docs/design/closures.md:203` 的 **D4** 决策，跨 fiber 的闭包**只允许 `move`**（先非捕获 `move`，再 copy-like `move` 捕获）；env 按 `docs/design/concurrency.md` **E-04** 复制进任务帧，任务结束只释放一次；owning 捕获仍按 G1 拒绝。
- 写域：`crates/ql-mir/src/lower.rs`（`go` callee 表达式）、`crates/ql-codegen-llvm/src/renderer/mod.rs`（`:328` 附近 + fiber thunk 生成）、`crates/ql-codegen-llvm/src/emitter/closures.rs`（`go` 目标收集/特化）、`crates/ql-borrowck/src/analyze.rs`（TaskSpawn 逃逸规则按 E-04 放宽）、必要时 `crates/ql-runtime/src/fiber/`（优先零改动）。
- 依赖：S1（基线、泛型体复制结论）；`docs/design/concurrency.md` E-04；`docs/design/closures.md` D4/:136。
- L1：`cargo test -p ql-borrowck`（新增 TaskSpawn 正向/负向用例，放进该 crate 现有 `tests/` 或单测）；`cargo test -p ql-codegen-llvm`；`cargo test -p ql-mir`。
- L2：frontend-diff 3616/3616；ui 130（新增 `go`+闭包负例则 +N 并同步 L3 基线）；executable_examples 168 + 1（`go` 捕获标量闭包，exit 42）；IR 142 + 1。
- L3：check-baseline 338/435/97/24/1（若加 ui 负例按 S0 约定显式 +N 并改脚本注释）；stdlib 40/40；selfhost 12/12；并发/fiber 相关 stdlib 用例全绿。
- 预期：`go` 闭包可用面 = 非捕获 `move` + copy-like `move` 捕获；owning 捕获给出明确诊断（沿用 G1 文案）。ABI 约束：不改 `qlrt_task_spawn` 签名，env 独立分配、任务帧存 16B callable。

### S3 owning 捕获（P2b2c，阻塞，不排期）

- 目标（若解阻）：`String`/`TaskHandle`/Drop struct 捕获可逃逸，env 内字段正确析构。
- 前置依赖（硬）：P2 `String` ownership（`docs/design/ownership.md` §八；`crates/ql-typeck/src/drop_impl.rs` 的 String drop 落地）+ env drop glue 设计（G1）。
- 为什么现在不切：收益大（错误消息/路径/键配置的闭包、registry 形态）但成本被 P2 独占；String 无析构时强行放开就是悬垂/双释放。
- 可选前置小切口 **S3a**（1–2 人日，仅在 S2 后评估）：只放开 `TaskHandle` 捕获逃逸（TaskHandle 已有运行时析构契约），用它验证 env drop glue 方案。需先确认 `TaskHandle` 的析构入口与"env 释放时调用"的挂点。

### S4 无期望签名泛型函数当值（2–3 人日，独立于闭包）

- 目标：`let f = is_none`、`values.map(is_some)` 之类无显式期望签名的写法可实例化并使用；跨包同规则。关闭 `current-supported-surface.md:323` 条目。
- 写域：`crates/ql-typeck/src/typing.rs`（函数值类型推断/实例化）、`crates/ql-codegen-llvm/src/emitter/mod.rs:1750-1774`/`:2090-2116`、`crates/ql-cli/tests/project_run_dependency_generic_function_values.rs`。
- 依赖：无（可与 S2 并行）；但泛型体复制路径与 S1 相交，建议 S1 之后开工。
- L1：`cargo test -p ql-typeck`；`cargo test -p ql-cli --test project_run_dependency_generic_function_values`。
- L2：frontend-diff 3616/3616；ui 130 快照；executable_examples 168 + 新增；IR 142 + 新增。
- L3：check-baseline 338/435/97/24/1；stdlib 40/40；selfhost 12/12。
- 预期：surface:323 关闭；不引入 `Fn` trait/`dyn`（`docs/design/closures.md` §8 明确不做）。

### S5 闭包捕获闭包 / C 边界捕获闭包（延后 spike，不承诺）

- 嵌套 env：等 S3a/G1 的 env drop glue 方案落地后评估（1 人日 spike）。
- C 边界捕获闭包：非目标（需要全局槽/线程局部，重入与线程安全代价大，`docs/design/closures.md` S5/R4），保持诊断。

---

## §4 风险与未决

| # | 风险 | 说明 / 缓解 |
|---|---|---|
| R1 | `String` ownership（P2）是 owning 捕获的硬前置 | G1/S3 的 env drop glue 必须与 P2 的 `drop_impl` 一起设计，避免两套析构语义；在 P2 未落地前，S3 只做 S3a（TaskHandle）验证方案。 |
| R2 | 泛型体复制路径上的闭包 ABI 未实测 | `stdlib-api.md:562` 的直接结论；S1 第一件事就是钉它。若不通，S1 从"验证+补回归"升级为"修泛型体复制"，估算 3–4 人日，并与 B2 泛型体线协调。 |
| R3 | trait solver / 容器边界 | 语言不做 `Fn` trait、`dyn`、`Box<dyn Fn>`（`docs/design/closures.md` §8/§9），容器只有定长 `[T; N]`（`current-supported-surface.md:294`）。因此 stdlib 回调只能用裸函数类型 `(T)->R` + 具名函数值 + 闭包，目标面已按此写（`stdlib-api.md:626`/`:799`）；"回调注册表"阶段性只有 struct 字段/定长数组。 |
| R4 | 跨包桥（b15）正在 unify | b15 基线 `eb40dab5`，真桥入口 `crates/ql-cli/src/dependency_bridge_direct.rs`（40+ `dependency_bridge_*` 文件），闸门"桥接输出逐字节不变"。闭包只走 16B by value，不应改桥；但 S1 的跨包测试会覆盖桥的闭包参数/返回转发，若桥重构并发进行需 rebase 并重跑 b15 闸门。 |
| R5 | 自举前端 / HIR / QFW | 闭包语法与 HIR 节点已在自举前端（`selfhost/frontend/src/ast.ql:96`/`:110`、`hir.ql:126`/`:208`/`:345`），冻结语料 904 文件/3616 项含闭包负例（`tools/frontend-corpus.txt` 行 91-95）。关键事实：**HIR `Closure` 只有 `is_move`、param locals、body，没有捕获列表**——捕获分析在 `crates/ql-mir/src/lower.rs:4077` 的 MIR 层。因此本计划所有切片都不改 AST/HIR，QFW 版本不动、`frontend-diff` 预期只受新增 fixture 影响。若未来要把捕获分析上移到 HIR，必须同步 Rust dump + selfhost `hir_dump.ql` + QFW 版本（b2 计划 I4/R1）。 |
| R6 | `go`/fiber ABI | `qlrt_task_spawn` 已含 `env/env_size`（`crates/ql-runtime/src/fiber/abi.rs:21`），S2 策略是"env 独立分配、任务帧只存 16B callable"，不改符号/签名，因此 ABI 稳定性不破；若必须改签名，按 `docs/design/concurrency.md` 的 ABI 版本流程走并全量重测。 |
| R7 | 文档漂移与 stale 金样（G9） | 不先做 S0，L2/L3 的既有失败会被误判成本切片引入。S0 必须一次性清干净。 |
| R8 | 本轮零编译 | 所有"已实现"来自测试源码断言与设计文档的实测记录（B44 口径：3616/3616、stdlib 40/40、selfhost 12/12，2026-12-07/08）。当前基线 `54509367` 比该记录多了 G18 的 +3（`check-baseline.ps1` 注释），所以 L3 数字可能已漂移，执行切片前先按 S0 实跑校准。标记"未实测"的条目（尤其 G8、G6、#13、#14 的部分推断）不要在评审时当成已验证事实。 |
| R9 | 可变捕获 / `&mut` / 跨 FFI 是非目标 | 与 16B 不可变 callable 表示冲突；stdlib 回调不要规划 `FnMut` 形态，也不要规划闭包直接作 C 回调（用 trampoline + 全局状态是唯一的替代，代价大）。 |
| R10 | 新增 ui 负例会改 L3 基线 | 97/435 不是"应该不变"的常量（G18 已发生 +3）。S2 若加 `go`+闭包负例，必须显式更新 `tools/check-baseline.ps1` 注释与数字，并在本计划登记，不允许悄悄漂移。 |

未决问题：

1. `TaskHandle` 捕获的析构归属——非逃逸时由源 local 负责，env 只是借用字节；逃逸放开（S3a）时由谁 drop？需要先读 `ql-runtime` 的 task handle 释放入口。
2. 泛型体复制路径是"整块 memcpy 16B"还是"逐字段 load/store"——决定 env 指针被复制的次数与 free 责任，S1 需要从 IR 确认。
3. `move` 闭包 copy-like 的 IR 是否应与非 `move` 一致（当前靠 175 运行时例兜底），S0 补金样时确定。
4. b2 计划的 170/143 与 HEAD 计数 168/142 的差从哪来（驱动表 vs 手工计数），S0 用 `cargo test -p ql-cli --test executable_examples -- --list` 之类只读输出核对（不跑全量）。

---

## §5 对 stdlib 回调式 API 的映射

`docs/design/closures.md:102` 把 stdlib 的 HOF 记为「函数指针」形状：`std.array.any/all/sort`、`option.map`、`result.map_ok`、`sync.Once.do`、`task.spawn_blocking`。`docs/design/stdlib-api.md` 的目标面里，凡是"传函数值当回调"的条目都依赖本节结论。判断依据：语言只支持裸函数类型 `(T)->R` 回调（无 `Fn` trait），闭包捕获面见 §1。

| stdlib-api 目标条目 | 需要的闭包能力 | 当前状态 | 前置切片 | 建议顺序 |
|---|---|---|---|---|
| `array.count/any/all`（`stdlib-api.md:626-628`，方法 `:643-645`） | 非捕获回调已可；捕获标量/copy-like 的闭包在泛型体里被调用 | 非捕获可用；捕获形态**未实测**（G8） | S1 | 1 |
| `array.sort/sort_in_place`（`:630`/`:647`/`:649`） | 同上，比较器闭包 | 同上 | S1 | 1 |
| `option.map/and_then/filter`（`:799-801`，方法 `:812-814`） | 同上 | 同上 | S1 | 1 |
| `result.map_ok/and_then_ok`（`:822`） | 同上（错误类型钉 `Int` 不影响闭包） | 同上 | S1 | 1 |
| `hashmap.HashMap.new(hash_key, keys_equal, release_key, release_value)`（`:1260-1270`） | 回调随泛型体复制；调用方闭包捕获标量/copy-like | 未实测（跨包泛型体复制路径，`stdlib-api.md:562`） | S1 | 1 |
| `sync.Once.do(action)`（`stdlib/packages/sync/src/lib.ql:325-352`） | 同步调用回调；捕获标量/copy-like | 非捕获可用；捕获形态推测 S1 后可用（**未实测**：若 `Once` 内部把 action 放进 fiber，则需要 S2） | S1（确认后） | 1–2 |
| `task.spawn_blocking(callback)`（`docs/design/closures.md:102` 的 stdlib HOF 清单） | 闭包跨任务：`move` 闭包（D4）+ env 复制进任务帧（E-04） | **缺**（G4） | S2 | 2 |
| `map_err` 改错误类型（`stdlib-api.md:241`） | 不需要闭包（match 替代） | 不依赖 | — | — |
| 异步/池化回调、回调注册表 | 闭包跨任务 + 容器存储 | 缺（G4 + R3 容器限制） | S2 之后 | 3 |
| 捕获 `String`/owning 配置的回调（错误消息、路径、键前缀） | owning 捕获逃逸 | **缺**（G1） | S3（等 P2） | 4 |

建议顺序（与 §3 一致）：

1. **S1 先落**：`array`/`option`/`result`/`hashmap` 四组同步回调 + `HashMap` 回调盘，把"捕获标量的闭包能在 stdlib 泛型体里活着进、正确释放"变成已实测事实。这是 stdlib 回调面里性价比最高的一刀，因为它不新增语言能力，只补验证与必要的 codegen 修复，却直接决定 §5 前五行能不能写进"目标面"。
2. **`sync.Once.do` 紧随 S1 确认**：同步语义大概率不需要 `go`；确认 `Once` 实现没有内部 fiber 后即可加入目标面。
3. **S2 之后再开异步回调**：`task.spawn_blocking` 带捕获配置只能等 `go` 闭包（G4）。
4. **S4 独立推进**：无期望签名泛型函数值会让 `values.map(is_none)` 之类的回调用法不再需要类型注解，属于"回调书写体验"的收尾，不影响能力面。
5. **owning 配置回调（S3）不排期**：等 P2 `String` ownership；在那之前 stdlib 回调 API 的文档不要承诺"捕获 `String` 的闭包"。

一个刻意的边界：stdlib 回调 API **不要**规划 `Fn` trait / `dyn Fn` / 可变回调（`FnMut`）形态——语言层已明确不做（`docs/design/closures.md` §8/§9），stdlib 目标面也一直写成裸函数类型，保持一致可以避免实现层被两套语义拉扯。

---

## 附录 A 证据与未实测清单

实测（本轮直接做过，零编译）：

- 文件计数：`tests/codegen/pass/*.ll` = 142；`ramdon_tests/executable_examples` 顶层 `.ql` = 168、项目例子目录 = 14；`tests/ui` 条目 130（目录 68）；`crates/ql-cli/tests/executable_examples.rs` 引用 168 个唯一顶层用例文件。
- git：HEAD `54509367`，worktree clean；`closurereg` 分支 `c97b9bcc` 未并入，改 5 个闭包 `.ll`。
- 源码位置：本文所有 `file:line` 均来自本轮读取；`check-baseline.ps1` 期望值 338/435/97/24/1 来自脚本内表与注释；`frontend-diff.ps1` 默认参数（Tier T0/Stage tokens）来自脚本 param 块。

未实测（写进 §1 时已按 `未实测`/`推测` 标注，执行切片前必须复核）：

- 任何运行时行为：无 cargo/ql 运行；`move` 闭包 175 的 exit 42、`HashMap` 回调、`go` 闭包拒绝、`String` 捕获逃逸拒绝，均来自既有测试/文档记录，未在本轮重跑。
- `docs/design/closures.md:3` 的 P0/P1 基线 `9737fb1a`（分支 `m5-closure-p0`）、`:136` 的 fiber ABI 形状、`:203` 的 D4 决策、`:102` 的 stdlib HOF 清单：来自设计记录，未逐条 `git show` 复核。
- 文中引用的 `0c61131b`/`26db57aa` 等历史 commit 仅在 `docs/plans/2026-12-05-string-ownership-plan.md` 里作为记录出现，本计划未逐个核验。
- `needs_drop(Ty::Callable)=true` 的注册位置（`crates/ql-typeck/src/drop_impl.rs`）：来自 `callable-representation.md` 记录，本轮未逐行定位。
- `TaskHandle` 捕获的正向行为与析构归属：白名单允许，但无任何正向用例，属"推测自洽"。
- 嵌套闭包被拒绝的具体报错层级（typeck 还是 borrowck）：只确认了白名单不含 `Ty::Callable` 与 escape kind 存在，未实测报错文案。
- b2 计划 170/143 与 HEAD 168/142 的差异来源：只有文件计数对比，未跑驱动。
- stdlib 40/40、selfhost 12/12、3616/3616：来自 B44 验收记录（2026-12-07/08），当前基线比该记录多 G18 的 +3，需 S0 重跑确认。

## 附录 B 与 b2-stage2 的接口

- b2 计划 §4.2 把闭包列为排序 2、6–10 人日，并注明"不阻塞 B2 出口"（B2 出口 = stage2 语料 3616/3616 + rust/selfhost 双跑 `.ll` 0 差异 + selfhost 12/12 + stage3 不动点，见 b2 计划 R9）。
- 本计划 4 个可开工切片（S0 0.5–1、S1 2–3、S2 2–4、S4 2–3）合计约 6.5–11 人日，与 b2 预算量级一致；S0/S1/S4 不碰前端与桥，预期不影响 B2 的 3616/3616 闸门。
- 两处必须协调：(1) S1 若在泛型体复制路径上发现 bug，可能与 B2 的泛型体线冲突，需要同一 owner 排期；(2) S2 的 `go`/fiber 改动会碰 `ql-runtime`/`ql-codegen-llvm` 的并发路径，B2 冻结期不要并发改同一文件。
- 本计划不改 HIR/QFW，所以 B2 的 I4（HIR 变更需同步 QFW）风险不受本计划影响。
