# 阶段总览

> 最后同步：2026-12-07

Phase 1–6 已完成。Phase 7 和 Phase 8 进行中。

语言目标是自举。Phase 1–8 是自举的地基，不是自举本身。自举的阶段 A–D 见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap)。

## 状态

| 阶段 | 状态 | 结果 |
| --- | --- | --- |
| Phase 1 | 已完成 | lexer、parser、formatter、基础 CLI |
| Phase 2 | 已完成 | HIR、resolve、typeck、diagnostics、query、最小 LSP |
| Phase 3 | 已完成 | MIR、ownership、cleanup-aware 分析 |
| Phase 4 | 已完成 | 文本 LLVM IR 后端；obj/exe/dylib/staticlib 走外部 clang 与 llvm-ar |
| Phase 5 | 已完成 | C ABI、header projection、C/Rust 宿主示例 |
| Phase 6 | 已完成 | 单文件 hover、definition、rename、completion、semantic tokens、symbols |
| Phase 7 | 进行中 | `go`/`scope`/`Task[T]` fiber 并发、runtime、Rust interop 的保守扩面；旧 async 表面已在 S2 删除 |
| Phase 8 | 进行中 | package/workspace、`.qi`、本地依赖、dependency-backed tooling、cross-file LSP |
| 2026-12-07 文档回同步 | 已完成 | 按合并波次重测四份路线图文档（M2-S3、M3、M4.1、M4.2a/b、M6a/M6b1/M6b2/M6c1/M6c2a、S4.5/v1.6、S5.1–S5.3b2、P2a、task-220），并补记 patterns 批（或/范围/元组模式、struct 完整性、不可达 arm 警告）、S1a–S1d 跨包泛型 Drop 与泛型 `HashMap[K, V]`；数字均带「实测于 2026-12-07」 |

## 各阶段当前边界

### Phase 4

- `ql-codegen-llvm` 只产出文本 LLVM IR，不链接 libLLVM。
- `obj`、`exe`、`dylib`、`staticlib` 由 `ql-driver` 调外部 `clang`、`llvm-ar` / `llvm-lib` 完成。
- 因此构建机器上要有 clang。用 `QLANG_CLANG` 指定路径。

### Phase 6

- 单文件能力齐全：hover、keyword hover、definition、declaration、typeDefinition、references、documentHighlight、completion、semantic tokens、formatting、codeAction、codeLens、callHierarchy、typeHierarchy、rename。
- 这些能力同时服务 CLI 的 `fmt`、`mir`、`ownership` 和语义诊断，语义只有一个来源。

### Phase 7

- 已落地：`go`/`scope`/仿射 `Task[T]` 与 `ql-runtime` 的 native fiber 调度（栈池、switch、park/wake；ABI v1.1 → v1.6）、`ql runtime` 输出 runtime requirements。S2 已删除 `async`/`await`/`spawn`/`for await` 语法面（解析即报迁移诊断，存量代码用 `ql fix --async`）。
- （历史）保守 async lowering：S2 删除了该实现，`[IR]` 改为 `concurrency_*` 金样。
- 已落地：Rust host 通过 C ABI 加生成 header 调用 Qlang。
- 还剩：前端已支持、backend 仍保守拒绝的路径；cleanup、control-flow、projection、task-handle reinit 收口到同一份 lowering。
- 已绿：`crates/ql-cli/tests/executable_examples.rs` 的 sync 148 例与并发 222 例（原 async 语料已迁移，实测于 2026-12-07）。
- `cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前那 2 例的 Windows + MinGW dylib 导出问题已修（`crates/ql-driver/src/toolchain.rs:192`）。
- 已落地 S5.0 平台切片：`--platform thumbv7m` 的文本 IR 平台化（triple + datalayout）、`PlatformSpec`/`Platform` 模型、Linux 式 ELF 链接（`rust-lld`）与裸机启动垫片，详见 [`platforms.md`](/design/platforms)。
- 已落地 S5.3 端到端切片（2026-12-07）：`platform/bare/vectors.c` 把 SVCall/PendSV 槽接到 ql-runtime 的 `SVC_Handler`/`PendSV_Handler`，驱动对 `thumbv7m-none-eabi` 自动链接 ql-runtime 的 bare 静态库（`--no-default-features --features bare`，宿主行为不变）；`semihost.c` 改用 `SYS_EXIT_EXTENDED` 使 `main` 返回值成为 QEMU 进程退出码。QEMU 6.2 `mps2-an385` 实测：`return 42`→42、`go`/`join`/`scope`→0、`return 1`→1，各 3 次；负控拆切换向量槽→1。可重复验证：`crates/ql-cli/tests/bare_fiber_executable.rs`（`#[ignore]`，设 `QLANG_QEMU` 时真跑）与 `platform/bare/qemu-smoke.sh`（缺 QEMU 时 SKIP）。
- 已落地 S5.3b2 `.ql` 端到端 MMIO/设备中断切片（2026-12-07）：新增 `examples/bare-mmio/timer0_irq.ql`（`.ql` 直接编程 CMSDK Timer0/RELOAD 与 NVIC ISER0/IPR8，轮询 ISR 计数恰好 1 次后停表，exit 42 + 串口 `QLANG-IRQ-OK`）与 `crates/ql-cli/tests/bare_mmio_executable.rs`（`#[ignore]`，设 `QLANG_QEMU` 时对 `positive`/`negative`/`timer0_irq` 三个随仓库样本各跑 3 次，断言"退出码 + stdout UART 标记 + stderr 无 trap"三通道，另有一个不依赖 QEMU 的 ARM ELF/向量槽静态用例）；`platform/bare/qemu-matrix.ps1` 增 `QlTimerIrq` 组（`ql build` 构建，既有六组行为不变），QEMU 6.2 `mps2-an385` 七组全过；`docs/design/concurrency.md` §11.9 记录验收判据与退出码约定（42/1/7/8/9，0 永不作为通过）。


### Phase 8

- 已落地：package/workspace manifest graph、`qlang.lock`、`.qi` interface 产物（stdlib 的 22 个 `.qi` 已提交，实测于 2026-12-07：21 个包加 `stdlib/examples/starter` 各一份）。
- 已落地：`ql project` 全套子命令、`ql check --sync-interfaces`、dependency-backed build/run/test 的保守切片；跨包 `impl Drop`、依赖里 `extend` 内置类型的方法、组导入与模块限定调用、符号按模块身份限定、被测包析构转发都已打通（2026-12-01 与 2026-12-02）。
- 已落地：LSP 的 cross-file 导航，覆盖 open-doc 依赖跳转、workspace/symbol、`documentLink` 指向 `.qi`、保守 workspace rename。
- 还剩：完整 workspace index/cache 生命周期；`crates/ql-lsp/src/backend/tests.rs` 的内联用例外置（23853 行）；`.qi` 与 build cache、文档生成的复用。

### P2a callable 表示（spike，2026-12-07）

- 已落地：`Ty::Callable` 的 LLVM 表示从 8B 裸指针改为 16B `{ ptr code, ptr env }`；捕获 env 由 libc `@malloc`/`@free` 管理，值 affine（`needs_drop(Callable) = true`，move 清 drop flag，作用域出口 `free(env)`，无捕获时 `free(null)`）。调用约定统一 env-first（`code(env, args...)`）：具名函数值与无捕获闭包经编译期 thunk 传 `null` env；捕获闭包生成 env-first 适配 thunk。`extern "c"` 声明的函数类型形参保持 8B 裸函数指针，编译期常量 code 生成 C 约定适配器（`@<thunk>__c_abi`），跨包 bridge 声明（`__ql_bridge_*`）仍是 QL 16B ABI。
- 已绿（2026-12-07）：`cargo test --workspace --no-fail-fast` 全绿（705 条 test result、0 failed；`ql-codegen-llvm` 197、`ql-driver` 175、ql-cli 6 个 IR/负例 target、`executable_examples` 4/4）；`ql check .` 89 errors 与基线一致。旧语义用例已按 16B + affine 重写：17 个内联源改为 `fixtures/codegen/affine_reject` 负例（新 `codegen_affine_closure_diagnostics`），17 处旧 IR 断言按新布局重写，3 个金样重生成。
- 探针矩阵（`target/p2a/p2b/matrix.ps1`）：01（非捕获跨包往返）/03（捕获局部）exit 42；02/04/05/06/07/08 仍报既有诊断。P2a.1 新增 IR 金样 `callable_c_fn_pointer_boundary.{ql,ll}`（`codegen_core_ir` 5 passed）与捕获负例（`codegen_affine_closure_diagnostics` 2 passed）。
- 回归/P2b 边界（P2a.1 已收敛）：动态载入的 callable 值转 C 函数指针（跨包转发到 `extern "c"` 形参，如 stdlib `task.spawn_blocking`）原先无法携带 env；P2a.1 对非捕获值改用模块级 `{ ptr, ptr }` 槽位 + `internal` C 约定 trampoline（trampoline 从槽位取 code/env，env 非 null 走 `llvm.trap()`，否则以 `null` env 调 env-first thunk），`ql test stdlib` 恢复 **29/29**；捕获型 callable 仍保持既有编译期诊断（捕获闭包作为值传给别的函数更早即被拒）。槽位方案是同步回调的 spike 下限，异步/并发回调的 env 存储与生命周期仍留待 P2b `to_raw_fn_ptr`。
- 遗留：逃逸扩展（返回/实参/字段/数组、跨包捕获闭包值）、`move` 闭包与 owning 捕获的 env 内字段析构、`to_raw_fn_ptr`、`go` + 捕获闭包仍拒绝；表示决策与 why 见 [`callable-representation.md`](/design/callable-representation)。

### M6c2a for 循环消费（2026-12-07）

- 已落地：`for` 遍历定长数组 / 同构 tuple 且元素有析构时，循环接管 iterable 所有权；每轮 item 析构自己的元素，`break`/`return` 由新增 `CleanupKind::DropRemaining` 只析构未消费后缀（数组运行时 index、tuple 静态展开，无 per-element 标志）。MIR 侧 `MirScope::remainder_drops` + `ForLoop::preheader`；borrowck 把消费型循环当整体 move，循环体内写 / 循环后再用 iterable 直接诊断。
- 实测：probe c1/c3/c8/c12/c13/c22 由 `1020102` → `102`（原来 2 个元素析构 4 次）；c10 `10203`、c14 `1020304`、c18 `304`（rvalue 临时值已清理）、c9 `3040102`、c25 `102`；c23/c11/c15/c1b 均被拒。`cargo test --workspace --no-fail-fast` 全绿、`ql test stdlib` 29/29、`ql check .` 89 errors（与基线一致）。
- 边界：异构 tuple 与投影 iterable（`for x in self.field`）仍走 copy 路径（双重析构保留，需 M6b2/M6c2b）；`Vec` 尚不可迭代。
### M6b2 部分移动析构完备（2026-12-07）

- 已落地：typeck `owning_leaf_paths` 枚举析构叶子（`StaticPath` = 字段名/元组下标/定长数组下标，`MAX_PARTIAL_LEAVES = 32`）；MIR 新增 `PartialDrop` 表与 `CleanupKind::DropPart`，lowering 在第一次从某局部搬走 owning 叶子时把整值 cleanup **惰性**替换成按叶子 flag 守卫的 cleanup（整值 flag 复用给第一个叶子，未发生部分移动的类型 IR 逐字节不变）；borrowck/codegen 的 G18 实例化期闸门改为「静态路径 + 叶子表存在」放行，并在实例化期对容器 ty 做 `check_drop_type_signatures`；投影重赋值把旧值析构收窄到被覆盖叶子并重新置位。
- 实测：13+1 探针里 9 种「搬出/覆盖」形状由拒绝变放行且析构恰好一次（struct 字段 `102`、覆盖 `10502`、tuple `102`、嵌套 `102`、数组元素 `10502`、`Box[Leaf]` 字段 `102`、形参字段 `201`、两次搬出 `201`、常量下标 `102`）；动态下标、循环内元素搬出、搬出后整值再用仍拒绝；`Box[Int]` 不变。可执行例子 161（9 stage）退出码 42；MIR 8 单测、borrowck 6 新单测、IR 5 新金样、UI snapshots 全绿；5 个既有 borrowck 断言（plain owner / 返回字段 / 数组元素 / 搬入聚合 / tuple slot）由「拒绝」翻转为「放行」，`drop_glue*.ll` / `drop_whole_value_move.ll` 零 diff。
- 边界：叶子预算 32；枚举 payload 搬出与枚举内字段不动；`move self` 接收者保守拒绝；动态下标不跟踪；临时值析构（§3.7）不变。详见 [`destructor-mechanism`](/design/destructor-mechanism) §4.8。

### M3 参数默认值（2026-12-07）

- 已落地：函数参数与 struct 字段可带默认值；parser → HIR → MIR → codegen 全链路 lower，formatter 与依赖桥（跨包默认实参）同步支持。证据：`crates/ql-parser/tests/default_parameters.rs`、`crates/ql-mir/tests/default_arguments.rs`、`crates/ql-cli/tests/project_run_dependency_default_arguments.rs`；提交 `7f248219`。

### M6a 泛型与枚举 Drop glue（2026-12-07）

- 已落地：generic/enum 的 drop glue 落地并修掉重新赋值路径；G17 例外取消——`fn drop(move self)` 体内不再允许搬出字段（探针 38 的双重析构），诊断定位到搬出点。证据：`crates/ql-typeck/src/drop_impl.rs`、`crates/ql-cli/tests/codegen_enum_drop_glue_ir.rs`、`crates/ql-typeck/tests/drop_semantics.rs`；设计口径 [`destructors.md`](/design/destructors)、[`ownership.md`](/design/ownership)；提交 `0c61131b`。

### M6b1 丢弃临时值（2026-12-07）

- 已落地：被丢弃的临时值在它的丢弃点析构，不再留到作用域出口；`crates/ql-mir/tests/discarded_value_drop.rs`（320 行）覆盖并由 executable examples 登记。提交 `fb008d32`。

### M6c1 Vec 所有权（2026-12-07）

- 已落地：`Vec.set` / `clear` / `free` 写回、清空、释放前先析构旧元素；可执行例 `140_sync_vec_set_drops_old` / `141_sync_vec_clear_drops_each` / `142_sync_vec_free_drops_each`（均退出 42）。提交 `516bebfd`。

### S4.5 协作式大 IO 与 ABI v1.6（2026-12-07）

- 已落地：`std.io` 的 `File.read` / `write` 单次 ≥64 KiB 经 `std.task.spawn_blocking` 的受控 worker 执行、owner fiber 让出；小 IO 保持同步、`close`/`Drop` 保持同步、池不可用回退同步。ABI 不变（仍 v1.5 的 56 个符号），`std.io` 985 → 1172 行，新增 `std.io → std.task` 依赖（不成环）。探针：512 MiB 读时 ticker 由 132–151 ms 停摆变为 4–5 ms。
- 已落地（同批 S4.3 收尾，ABI v1.6）：`AsyncFile` 大缓冲读（默认阈值 1 MiB，`QL_RT_IO_WORKER_THRESHOLD` 可覆盖、0 = 禁用）改由有界受控 worker 池执行 `ReadFile`，新增 `qlrt_io_worker_threshold` / `qlrt_io_worker_reads`（56 → 58）；512 MiB 读的 owner 线程内核→用户拷贝（129–167 ms）消除。
- 证据：`docs/design/concurrency.md` §11.10 与 v1.6 头注/§7.4；`ramdon_tests/executable_examples/160_sync_asyncfile_large_read_worker.ql`；`ql test stdlib` 29/29。

### S5.1/S5.2 runtime 拆分与裸机验收（2026-12-07）

- S5.1 已落地：runtime 拆出平台中立 fiber 基座与静态 task 池/栈池（提交 `b0b21e15`、`4bb04150`）。
- S5.2 已落地：裸机端到端构建 + QEMU 验收（提交 `c26bd9be`），`--platform thumbv7m` 自动链 bare 运行时与启动垫片；S5.3b-MPU 守卫带（提交 `041eceea`，task-214）：每个 fiber 栈槽前 256 B 守卫带编成 no-access region，MemManage 诊断 + exit 3，QEMU 矩阵扩到 8 组。

### task-220 String lexer 原语与 StringView（2026-12-07）

- 已落地：`std.string` 增加 lexer 扫描原语（`find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim*` 等）与 `StringView` 视图类型；`src/lib.ql` 1349 行 / 10 个自由函数 + 50 个 `extend String` 方法；`.qi` 同步、`tests/string_view.ql` 与可执行例 `ramdon_tests/executable_examples/168_string_lexer_scan/`（239 行 `src/main.ql`，exit 42）。提交 `e34c3d83`。

### M6c2b 投影 iterable 消费（2026-12-07）

- 已落地：消费型 `for` 的 iterable 是投影（`for item in holder.items`、`outer.inner.items`、元组槽 `holder.pair`）时，lowering 在 preheader 先把投影 move 进循环临时量（`Assign temp = <projection>` + 清掉被搬走叶子的 flag），再对该临时量复用 M6c2a 的整值消费与 `DropRemaining`。`for_consume_plan` 原先对投影直接 `return None`（`crates/ql-mir/src/lower.rs:1654`）退回 copy 路径，每轮 item 与 copy 路径 cleanup 各析构一次；审计探针 p08b（malloc/free 载荷、`&self` 方法里 `for x in self.items`）退化为堆破坏 `0xC0000374`。新增 `iterable_element_ty`（元素类型推导）与 `prepare_for_consume`（投影计划 + 物化）；投影基必须是有静态路径的局部/参数/`self`，借用接收者、自有 `Drop` 容器、`move self`/`var self` 接收者、动态下标/Deref 投影仍走 M6b2 精确诊断（`cannot move out of field ...`），不再静默 copy。
- 决策：没有把 `DropRemaining` 扩展到投影 place——剩余析构需要"已消费到第几个元素"，数组下标是运行期值，现有静态叶子 flag 无法表达；物化成临时量后，整值 flag 清除（含部分移动前缀匹配）由 M6b2 既有机制完成，`for` 仍只面对整值 place。
- 异构 tuple 不在本单：typeck `iterable_item_ty` 要求元组元素两两 `value_compatible`，`for x in (a, 1)` 今天即类型错误（`docs/roadmap/current-supported-surface.md:90`、`crates/ql-typeck/tests/typing.rs:2034` 已锁）；真正的异构消费需要按元素类型分别实例化循环体（泛型循环体承载 `T0`/`T1` 的架构改动），M6c2a 行里"异构 tuple 走 copy 路径"的描述据此更正。
- `Vec` 仍不可迭代：`Vec` 是库类型 `{ cell: *mut T, len }`，无类型级长度，`DropRemaining` 不能静态展开；需要动态长度析构循环（与 M6c 的枚举 payload、动态数组同批），本单不动 stdlib。
- 实测（审计探针 `target/dropaudit/probes` + 本单 q/t 探针）：p08b 堆破坏 `0xC0000374` → 诊断；p08/p15/p25/p28 `1020102`/`1029990102` → 诊断；p10 `1020102` → `102`；跨包 app_loop_proj `1020102` → 精确诊断（`Ty::Import needs_drop=false` 的 P1 另派修复）；q01/q02/q04/q08/q10/q11 `102`、q03 `102`、t1–t5 `102`、t6（break）`304` 且各元素恰好一次。回归 4 层：MIR 3 单测、borrowck 6 单测、可执行例子 162（7 stage，退出码 42）、IR 金样 `for_consume_projected_iterable.{ql,ll}`。
- 边界：投影基必须是局部/参数/`self`（动态下标、Deref 拒绝）；容器 `impl Drop` 时不能搬字段（沿用 M6b2）；`&self`/`&mut self`/`var self` 接收者保守拒绝；临时值析构（§3.7）不变。详见 [`destructor-mechanism`](/design/destructor-mechanism) §4.9。

## 2026-12-07 末次复测（patterns 与跨包泛型 Drop）

- patterns（提交 `cb713c68`…`f54e4edf`）：或模式 `1 | 2 =>`、整数范围模式（半开 `0..10`，边界须整数字面量、仅分支顶层）、元组模式、struct 模式完整性检查（缺字段只 warning）与不可达 arm 警告（保守：catch-all 与重复字面量）落地；可执行例 169–173、`tests/ui` 新增 4 组负例、`tests/codegen/pass` 补金样。剩余边界：或模式各 alternative 不各带 guard、`p.0` 元组字段访问。
- 跨包泛型 Drop（S1a–S1d：`c4f53df1`/`beb434a0`/`4c6d9cd6`/`60ca0f74`）、泛型 `HashMap[K, V]`、parser 语句级恢复（`405cbb5f`）与诊断聚合（`77d346c3`）落地；随后 `ql check .` 由 89 条 error 变 99 条，全部是 `tests/ui` 新负例。
- 末测（2026-12-07）：`ql check .` 99 error / 80 ok / 430 行输出（179 个文件）；`ql test stdlib` 30 passed / 0 failed；`ql project emit-interface --check stdlib` 22/22；`ql check --sync-interfaces stdlib` 23 行 `ok:`；`ql check stdlib` 0；`crates/` 1208 个 `.rs`、508447 行；提交 3012。口径见 [当前支持基线](/roadmap/current-supported-surface)。

## 主线

1. 先保证小型本地 Qlang workspace 可真实使用。
2. 再扩 stdlib、generic/backend、workspace LSP 和分发。
3. 高级语言能力必须跟随回归和真实项目 smoke 推进。
4. 语言目标的终点是自举。凡是不推进自举前置能力的语言扩面，都放在自举档位 B0 之后。

## 继续阅读

- [自举路线图](/plans/2026-11-29-self-hosting-roadmap)
- [当前支持基线](/roadmap/current-supported-surface)
- [开发计划](/roadmap/development-plan)
- [设计稿总览](/plans/index)
