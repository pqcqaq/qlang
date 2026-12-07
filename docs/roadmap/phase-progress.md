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

## 各阶段当前边界

### Phase 4

- `ql-codegen-llvm` 只产出文本 LLVM IR，不链接 libLLVM。
- `obj`、`exe`、`dylib`、`staticlib` 由 `ql-driver` 调外部 `clang`、`llvm-ar` / `llvm-lib` 完成。
- 因此构建机器上要有 clang。用 `QLANG_CLANG` 指定路径。

### Phase 6

- 单文件能力齐全：hover、keyword hover、definition、declaration、typeDefinition、references、documentHighlight、completion、semantic tokens、formatting、codeAction、codeLens、callHierarchy、typeHierarchy、rename。
- 这些能力同时服务 CLI 的 `fmt`、`mir`、`ownership` 和语义诊断，语义只有一个来源。

### Phase 7

- 已落地：`go`/`scope`/仿射 `Task[T]` 与 `ql-runtime` 的 native fiber 调度（栈池、switch、park/wake；ABI v1.1 → v1.3）、`ql runtime` 输出 runtime requirements。S2 已删除 `async`/`await`/`spawn`/`for await` 语法面（解析即报迁移诊断，存量代码用 `ql fix --async`）。
- （历史）保守 async lowering：S2 删除了该实现，`[IR]` 改为 `concurrency_*` 金样。
- 已落地：Rust host 通过 C ABI 加生成 header 调用 Qlang。
- 还剩：前端已支持、backend 仍保守拒绝的路径；cleanup、control-flow、projection、task-handle reinit 收口到同一份 lowering。
- 已绿：`crates/ql-cli/tests/executable_examples.rs` 的 sync 118 例与并发 222 例（原 async 语料已迁移，实测于 2026-12-06）。
- `cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前那 2 例的 Windows + MinGW dylib 导出问题已修（`crates/ql-driver/src/toolchain.rs:192`）。
- 已落地 S5.0 平台切片：`--platform thumbv7m` 的文本 IR 平台化（triple + datalayout）、`PlatformSpec`/`Platform` 模型、Linux 式 ELF 链接（`rust-lld`）与裸机启动垫片，详见 [`platforms.md`](/design/platforms)。
- 已落地 S5.3 端到端切片（2026-12-07）：`platform/bare/vectors.c` 把 SVCall/PendSV 槽接到 ql-runtime 的 `SVC_Handler`/`PendSV_Handler`，驱动对 `thumbv7m-none-eabi` 自动链接 ql-runtime 的 bare 静态库（`--no-default-features --features bare`，宿主行为不变）；`semihost.c` 改用 `SYS_EXIT_EXTENDED` 使 `main` 返回值成为 QEMU 进程退出码。QEMU 6.2 `mps2-an385` 实测：`return 42`→42、`go`/`join`/`scope`→0、`return 1`→1，各 3 次；负控拆切换向量槽→1。可重复验证：`crates/ql-cli/tests/bare_fiber_executable.rs`（`#[ignore]`，设 `QLANG_QEMU` 时真跑）与 `platform/bare/qemu-smoke.sh`（缺 QEMU 时 SKIP）。
- 已落地 S5.3b2 `.ql` 端到端 MMIO/设备中断切片（2026-12-07）：新增 `examples/bare-mmio/timer0_irq.ql`（`.ql` 直接编程 CMSDK Timer0/RELOAD 与 NVIC ISER0/IPR8，轮询 ISR 计数恰好 1 次后停表，exit 42 + 串口 `QLANG-IRQ-OK`）与 `crates/ql-cli/tests/bare_mmio_executable.rs`（`#[ignore]`，设 `QLANG_QEMU` 时对 `positive`/`negative`/`timer0_irq` 三个随仓库样本各跑 3 次，断言"退出码 + stdout UART 标记 + stderr 无 trap"三通道，另有一个不依赖 QEMU 的 ARM ELF/向量槽静态用例）；`platform/bare/qemu-matrix.ps1` 增 `QlTimerIrq` 组（`ql build` 构建，既有六组行为不变），QEMU 6.2 `mps2-an385` 七组全过；`docs/design/concurrency.md` §11.9 记录验收判据与退出码约定（42/1/7/8/9，0 永不作为通过）。


### Phase 8

- 已落地：package/workspace manifest graph、`qlang.lock`、`.qi` interface 产物（stdlib 的 17 个 `.qi` 已提交，实测于 2026-12-06：16 个包加 `examples/starter` 各一份）。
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
