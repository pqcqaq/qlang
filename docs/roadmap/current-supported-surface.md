# 当前支持基线

> 最后同步：2026-12-07

这页是其它文档的唯一事实来源。每条能力写清生效范围和证据入口。没有证据的说法不写。

## 真相源

下表是核对入口。断言冲突时以代码和测试为准。

| 范围 | 入口 |
| --- | --- |
| 实现 | `crates/*`（18 个 crate）、`stdlib/packages/*` |
| CLI 与 project 回归 | `crates/ql-cli/tests/*`（227 个 .rs；实测于 2026-12-07，含 S5.3a 的 `codegen_mmio_ir.rs` / `codegen_bare_mmio_ir.rs` / `project_run_s5_mmio.rs`） |
| analysis 与 LSP 回归 | `crates/ql-analysis/tests/*`、`crates/ql-lsp/tests/*`（432 个顶层 .rs、2011 个 `#[test]`/`#[tokio::test]`；递归计数，实测于 2026-12-07） |
| 代码生成 golden | `fixtures/codegen/pass/`（236 个 .ql，含 S5.3a 的 `mmio_abi.ql`）、`tests/codegen/pass/`（134 个 .ll + 6 个 .h + 7 个 .txt；实测于 2026-12-07，旧 async 金样已替换为 `concurrency_*`）；裸机平台金样 `fixtures/codegen/bare/pass/`（2 个 .ql）+ `tests/codegen/bare/pass/`（2 个 .ll；S5.3a 新增 `thumbv7m_mmio_abi`） |
| 失败快照 | `tests/codegen/fail/`（28 个 .ql + 29 个 .stderr；其中 `task_handle_*` 共 20 个文件 = 10 个 `.ql` + 10 个 `.stderr`，2026-12-07 实测）、`tests/ui/`（42 组 .ql + .stderr，含 4 条旧语法迁移负例） |
| C FFI | `tests/ffi/pass/`（12 个文件）、`tests/ffi/header/extern_c_surface.ql` |
| 可执行 smoke | `ramdon_tests/`（409 个跟踪文件 = `executable_examples` 186 个（171 个 `.ql` + 14 个 `.toml` + 1 个 README；其中 148 个 `.ql` 已登记为 sync 用例）+ `async_program_surface_examples` 223 个（222 个已迁移到 `go`/`Task[T]` 的 `.ql` + 1 个 README；并发用例 222 个）；实测于 2026-12-07） |

规模：`crates/` 下 1208 个 .rs、508447 行（约 50.8 万，含测试）。提交 3012，最近提交 2026-12-07。

17 个 lib crate 的 `src/lib.rs` 是门面，合计 454 行（拆分前 45444 行）。门面只含 `//!` 文档、`mod` 声明与 `pub use` 白名单。逐 crate 行数见 [仓库结构](/architecture/repository-structure)。

仓库没有 `.github/`、`spec/`、`rfcs/`、`benchmarks/`。因此没有 CI，也没有基准测试。

当前已知不绿只剩一条：仓库根 `ql check .` 退出 1，报 **99 条 error、80 个文件 ok**（**实测于 2026-12-07**，输出 430 行，`error:` 99 行、`ok:` 80 行），扫到的是有意保留的负例。负例来自 `tests/codegen/fail/`（28 个 .ql）与 `tests/ui/`（42 组），比基线 `7f248219` 多 10 条 error，全部来自 `tests/ui` 新增的 4 组负例（`drop_duplicate_generic_impl` 1 条、`parse_body_multiple_errors` 3 条、`stmt_recovery_absorbs_unresolved` 3 条、`stmt_recovery_independent_errors` 3 条）；`tests/codegen/fail` 侧的 35 条 error 不变。旧 `async`/`await` 的任务句柄负例已迁成 `go`/`Task[T]`/`join()` 形态（`task_handle_*` 现为 10 个 `.ql` + 10 个 `.stderr`）；本次只新增负例、不移除任何已有诊断。

`cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前失败的是 `ffi_exports_load_from_c_dynamic_harnesses` 与 `ffi_committed_examples_run`，根因是 MinGW 链路不认 `-Xlinker /EXPORT:`；现在 `crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments` 按工具链分流，MinGW 改写 `<stem>.export.def`（`:701`）。

`cargo test -p ql-cli --test executable_examples` 现在通过：2 个测试函数分别逐个构建并运行 148 个 sync 用例与 222 个并发用例（实测于 2026-12-07）。

它此前报的 6 个 async spawn 用例失败与语言能力无关。根因是临时目录全路径超过 235 字符，clang 写不出中间产物。修在 `crates/ql-cli/tests/support/mod.rs`。

## 编译器与运行

主链路可用：lexer → parser → HIR → resolve → typeck → MIR → LLVM 文本 IR。入口在 `crates/ql-driver/src/build.rs`。

后端不链接 libLLVM。全仓库没有 llvm-sys 或 inkwell 依赖。

`ql-codegen-llvm` 只产出文本 LLVM IR。证据：`crates/ql-codegen-llvm/src/api.rs`。

`obj`、`exe`、`dylib`、`staticlib` 由 `ql-driver` 调外部 `clang` 与 `llvm-ar` / `llvm-lib` 完成。证据：`crates/ql-driver/src/toolchain.rs`。

构建机器要有 clang。`QLANG_CLANG` 覆盖 clang 路径（`crates/ql-driver/src/toolchain.rs:377`）。

`QLANG_AR` 覆盖归档器路径（`crates/ql-driver/src/toolchain.rs:398`）。`QLANG_AR_STYLE` 选归档器风格（同文件 `:402`）。

默认输出根是 `target/ql/<profile>/`。证据：`crates/ql-driver/src/build.rs:883` 的 `default_output_path`（目录拼接在 `:894-898`）。

单文件 `ql build x.ql` 默认 `--emit llvm-ir`，只写 `.ll`。证据：`crates/ql-driver/src/build.rs:125-133`（`BuildEmit` 枚举 `:125-133`，`#[default]` 是 `LlvmIr`）。

要产物必须显式写 `--emit exe|obj|dylib|staticlib|asm`。实测 `--emit exe`、`--emit obj`、`--emit asm`、`--emit staticlib` 均成功。

`dylib` 需要至少一个 public 顶层 `extern "c"` 函数定义。

缺了会报 `dynamic library emission currently requires at least one public top-level` 加 `extern "c"` 的提示。

Windows 上导出符号按工具链分流：MSVC 用 `-Xlinker /EXPORT:<symbol>`（`crates/ql-driver/src/toolchain.rs:202-225`），MinGW 写 `<stem>.export.def` 模块定义文件（`:701`）。证据：`crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments`。

MinGW 的 GNU ld 不认这个参数（报 `cannot find /EXPORT:q_add`），所以导出改走模块定义文件；macOS 与 Linux 不走这个分支。

`ql build --header` 只支持 `dylib` 和 `staticlib`。证据：`crates/ql-driver/src/build.rs:299-304`。

程序入口是 `fn main() -> Int`。返回值就是进程退出码。实测 `fn main() -> Int { 7 }` 经 `ql run` 退出 7。

入口还可以是 `fn main(argc: Int, argv: *mut *mut U8) -> Int`：宿主包装是 `define i32 @main(i32 %argc, ptr %argv)`，先把 C 的 `i32` 计数 `sext` 成 `Int` 的 `i64`，再把 `argv` 原样交给 Qlang 入口，退出码仍从返回值 `trunc i64 … to i32`。实测于 2026-12-05：`return argc` 的包 `ql run app -- a b c` 退出 4（`argc` 含程序名），不带程序参数退出 1；`unsafe` 里读 `argv[1]` 首字节，`-- A` 退出 65、`-- "hello world"` 退出 104（实参真的能读出来）。回归：`fixtures/codegen/pass/main_with_arguments.ql` + `tests/codegen/pass/main_with_arguments.ll`、`crates/ql-cli/tests/project_run_basic.rs` 的 `run_package_path_hands_argc_and_argv_to_a_parameterized_main`。

别的入口形状是诊断而不是崩溃：两个参数但不是 `argc`/`argv` 这一对（`Int` + `*mut *mut U8`）报 ``entry function `main` must take no parameters or exactly `argc: Int, argv: *mut *mut U8` in the P4 backend foundation``；`async fn main` 带参数报 ``entry function `main` cannot take `argc`/`argv` parameters when it is `async` in the P4 backend foundation``（2026-12-05 实测，都是 `Span` 指在 `main` 上的 `error:`）。

## 2026-12-07 合并波次

> 本轮合并落地的切片按主题分散在本页各节；这里给入口与状态（状态词：已落地/进行中/未开始）。除特别标注外，本节事实实测于 2026-12-07。

- **M3 参数默认值（已落地）**：函数参数与 struct 字段可带默认值（`fn f(x: Int = 1)`、`Point { y: 2 }`），parser → HIR → MIR → codegen 全链路 lower，formatter 与依赖桥同步支持；跨包项目态默认实参也有回归。证据：`crates/ql-parser/tests/default_parameters.rs`、`crates/ql-mir/tests/default_arguments.rs`、`crates/ql-cli/tests/project_run_dependency_default_arguments.rs`；提交 `7f248219`。
- **M6a 泛型与枚举 Drop glue（已落地）**：generic/enum 的 drop glue 落地并修掉重新赋值路径；G17 例外取消——`fn drop(move self)` 体内不再允许搬出字段（探针 38 的双重析构），诊断定位到搬出点并指明「析构体只读字段」。设计口径 [`destructors.md`](/design/destructors) §八、[`ownership.md`](/design/ownership) G17；证据 `crates/ql-cli/tests/codegen_enum_drop_glue_ir.rs`、`crates/ql-typeck/tests/drop_semantics.rs`；提交 `0c61131b`。
- **M6b1 丢弃临时值（已落地）**：被丢弃的临时值在它的丢弃点析构，不再留到作用域出口；`crates/ql-mir/tests/discarded_value_drop.rs`（320 行）覆盖并由 executable examples 登记。提交 `fb008d32`。
- **M6b2 部分移动析构完备（已落地）**：typeck 枚举 owning 叶子（`StaticPath` = 字段名/元组下标/定长数组下标，`MAX_PARTIAL_LEAVES = 32`），MIR 新增 `PartialDrop` 表与 `CleanupKind::DropPart`，第一次搬出 owning 叶子时把整值 cleanup 惰性替换成按叶子 flag 守卫的 cleanup；静态路径搬出/覆盖后析构恰好一次，动态下标、循环内元素搬出、搬出后整值再用仍拒绝。可执行例 161（9 stage，退出 42）。提交 `c22df969`（设计 `edb470fa`）。
- **M6c1 Vec 所有权（已落地）**：`Vec.set` / `clear` / `free` 写回、清空、释放前先析构旧元素；可执行例 `140_sync_vec_set_drops_old` / `141_sync_vec_clear_drops_each` / `142_sync_vec_free_drops_each`（均退出 42）。提交 `516bebfd`。
- **M6c2a for 循环消费（已落地）**：见本页「`for` 循环消费语义」条目。
- **P2a/P2a.1 callable 16B 表示（已落地）**：见本页「闭包」条目。

## 平台与裸机（S5.0 → S5.3b2）

代码生成与驱动已平台参数化：`PlatformSpec`（`crates/ql-codegen-llvm/src/platform.rs`）描述 triple、datalayout、指针宽度与 ABI 字宽，`Platform`（`crates/ql-driver/src/platform.rs`）在其上加 clang 目标参数、启动源码、链接脚本与产物扩展名。

CLI：`--platform <host|thumbv7m>`、`--linker-script`、`--link-arg`（可重复）、`--ld-path`。`--link-arg` 在宿主可执行文件链接上同样生效（写成 `-Wl,...` 的值原样交给 clang，其余值经 `-Xlinker` 转发给系统链接器；GNU 链接器抬栈如 `--link-arg=-Wl,--stack,8388608`，MSVC 链接器如 `--link-arg=/STACK:8388608`）。未知平台报 `unknown platform \`…\`; known platforms: host, thumbv7m`。`ql run` / `ql test` 接受 `--platform`，但非 `host` 时报 `cannot run a cross-target executable on the host`（runner 留后续切片）。`ql test` 另接受 `--link-arg` 并透传到 tests 可执行文件的宿主链接。

`--platform thumbv7m` 的 IR 只多出 `target triple = "thumbv7m-none-unknown-eabi"` 与 `target datalayout = "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64"` 两行；ABI v1.3 把运行期 `usize` 固定为 64 位（`i64`），`Int`/`ISize`/enum tag/`String` 长度保持 64 位，`String` 布局按指针宽度推导（两种平台都是 `16/8`）。宿主 IR 逐字节不变：103/103 宿主金样一致，220 个 `fixtures/codegen/pass/*.ql` 中 215 个可单文件重建的与基线 `983cf53a` 逐字节相同（其余 5 个库模式 fixture 在基线与 S5.0 上同样报缺少 `main`，行为未变）。证据：`crates/ql-cli/tests/codegen_bare_platform_ir.rs`。

`--emit exe` + `--platform thumbv7m` 会产出 ELF32 ARM 可执行文件（默认扩展名 `.elf`），启动链路由 `platform/bare/*.c` 与 `platform/bare/link.ld` 提供（向量表、`.data`/`.bss` 初始化、freestanding `mem*`、semihosting `SYS_EXIT_EXTENDED` 退出）。`fn main() -> Int` 的返回值直接成为 QEMU 进程退出码。**S5.3 起执行已验证**（2026-12-07，QEMU 6.2 `mps2-an385`，WSL2 用户态 QEMU）：`return 42` → 42、`go`/`join`/`scope` 程序 → 0、`return 1` → 1，各连续 3 次；负控（把槽 11/14 改回 `Default_Handler` 再链接）退 1。并发程序按能力自动链接 `ql-runtime` 的 `thumbv7m-none-eabi` 静态库（`--no-default-features --features bare`），`platform/bare/vectors.c` 把槽 11/14 接到运行时的 `SVC_Handler`/`PendSV_Handler`。**S5.3b1 起 MMIO 与真实中断也已被执行验证**：向量表扩到 48 项（槽 24 = `Timer0_IRQHandler`，`platform/bare/timer0.c` 登记进 `BARE_BOOT_SOURCES`），六组 QEMU 矩阵（MMIO 正/负、Timer0 ISR 唤醒 parked fiber、NC1、NC2、修复前 R1 回归）全部三通道（exit/stderr/serial）通过；修复了运行时 R1（ISR 上下文用 handler MSP 采样栈水位导致假"栈溢出"，改用被打断线程 PSP + 32 字节硬件帧）。证据：`crates/ql-cli/tests/bare_fiber_executable.rs`（`#[ignore]`：链接用例 + 设 `QLANG_QEMU` 时的 QEMU 用例）、`crates/ql-runtime/tests/bare_qemu_matrix.rs`（`#[ignore]`）、`platform/bare/qemu-matrix.ps1`、`platform/bare/qemu-smoke.sh`（缺 QEMU 时 SKIP）；命令与退出码约定见 [`platforms.md`](/design/platforms) §6.1/§6.3。

**S5.1/S5.2（2026-12-07）**：runtime 已拆出平台中立 fiber 基座（静态 task 池与栈池；`crates/ql-runtime`，提交 `b0b21e15`/`4bb04150`），裸机端到端构建与 QEMU 验收由 S5.2 打通（`c26bd9be`：`--platform thumbv7m` 自动链 bare 运行时与启动垫片，宿主行为不变），栈水位哨兵与交替/中断唤醒/溢出三个 demo 在 QEMU 全绿。**S5.3b2** 把 MMIO/ISR 验收推进到用户 `.ql` 源码：`examples/bare-mmio/timer0_irq.ql`（74 行，`.ql` 直接编程 CMSDK Timer0/RELOAD 与 NVIC ISER0/IPR8，轮询 ISR 计数恰好 1 次后停表，exit 42 + 串口 `QLANG-IRQ-OK`）与 `crates/ql-cli/tests/bare_mmio_executable.rs`（`#[ignore]`，设 `QLANG_QEMU` 时 positive/negative/timer0_irq 各跑 3 次，断言退出码 + stdout + stderr 三通道）；`platform/bare/qemu-matrix.ps1` 增 `QlTimerIrq` 组，QEMU 6.2 `mps2-an385` 七组全过。**S5.3b-MPU**：每个 fiber 栈槽前 256 B 守卫带编成 Cortex-M3 no-access region（4 槽 / 8 region），不经 SP 的野写由 MemManage 捕获（exit 3，CFSR 诊断），矩阵扩到 8 组（`GuardWildWrite`）。证据：[`platforms.md`](/design/platforms) §6.3/§6.4、`concurrency.md` §11.9/§11.11。

已知残留：裸机 `main(argc, argv)` 没有受支持语义（未加诊断）；`__aeabi_ldivmod`/`__aeabi_uldivmod` 未提供，运行期 i64 除法在链接期报未定义符号；无堆、单核 M:1 纤程调度（宿主独有的 `fiber-chan`/`fiber-atomic`/`fiber-thread`/`fiber-io` 在裸机链接前给出可读诊断，不再落到 `undefined symbol`）、ISR 里不允许 `go`；裸机 runtime 没有 `malloc`/`_write`，`std.out` 不可用（S5.3b1 起矩阵断言 exit/stderr/serial 三通道，不再只看退出码）；MPU/栈守卫带已配置（S5.3b：4 个 no-access region、MemManage 诊断 + exit 3，见 [`platforms.md`](/design/platforms) §6.4）；栈哨兵是 S5.2 的事后判定；ISR 里 wake 任务经 PendSV 的路径已由 S5.3b1 的 Timer0 真实中断在 QEMU 上验证（NC1/NC2 证明唤醒来自 `qlrt_task_wake` 而非中断本身）；设备 IRQ 优先级必须低于 PendSV（`0x80` vs `0xE0`）靠约定、无运行时校验。

`struct` 按值传参可生成可执行文件。实测 `Point` 参数 + `--emit exe` 构建成功。

`if` 表达式要求两个分支类型一致。不一致报 `if branches must produce a consistent type`。证据：`crates/ql-typeck/src/typing.rs:6079` 的 `unify_branch_types`（消息模板在 `:6085`）。

`for` 在定长数组、同元素类型的元组与 `String` 三种 iterable 上可用；`for byte in s` 按**字节**迭代，每轮拿到一个 `Int`（0..=255，第 `i` 轮就是 `s[i]`）。实测 `for value in [1, 2, 3]` 构建并运行成功；`for byte in "abc"` 三轮累加 97 + 98 + 99 = 294（**实测于 2026-12-05**，HEAD `efb39a78` 之后）。

`for` 遇到不可迭代的值在**类型检查**就报 ``cannot iterate over a value of type `Int```（异元素类型的元组报 ``cannot iterate over a value of type `(Int, Bool)```）。例：`for value in 0`。证据：`crates/ql-typeck/tests/typing.rs` 的 `reports_iterating_a_non_iterable_value` 与 `reports_iterating_a_heterogeneous_tuple`。后端这一层仍有一条兜底 `does not support `for` lowering yet`（元素类型推不出来的 `for value in []` 才走得到它），证据 `tests/codegen/fail/unsupported_for_build.stderr`（**实测于 2026-12-05**）。

`while` 可用。实测 `while total < 3` 构建并运行成功。

`match` 的 pattern 形态：整数字面量、布尔、字符串字面量、enum payload 绑定、`struct` 解构、guard、嵌套与无兜底 enum 分支都能 lower（2026-12-03 实测）。`struct` 模式按每个命名字段的子模式比较，简写字段在分支体里绑定，`..` rest 形式跳过其余字段，嵌套 struct 模式递归匹配（回归：`ramdon_tests/executable_examples/79_sync_match_struct_destructuring.ql` 退出码 42，IR 夹具 `fixtures/codegen/pass/match_struct_destructuring.ql` + `tests/codegen/pass/match_struct_destructuring.ll`）。已支持（2026-12-07）：或模式 `1 | 2`、元组模式、范围模式（半开 `[a, b)`，仅分支顶层）、嵌套的元组/结构体/枚举载荷模式；或模式在 HIR 降级成多个短路分支，区间降级成绑定 + 比较守卫，嵌套模式递归复用 let 解构。回归：`ramdon_tests/executable_examples/169..173`。

`match` 的穷尽性在类型检查阶段判定：`Int` 与 `Bool` 缺 `_` 兜底、enum 缺变体都报错（`match is not exhaustive: ...`），带动态 `guard` 的臂不计入覆盖；落空路径在 MIR 里被改写成终止块（`unreachable`），不再并入后继块。`Ty::Unknown`、泛型参数与跨包 `Ty::Import` 上的 scrutinee 不判定，因为此时类型信息还不足以证明覆盖。

分支落空（divergence）现在按底类型 `Never` 参与统一：`match` 的某个臂、或 `if` 的某个分支如果永远不产出值——`return`、`break`/`continue`，或者调用返回 `Never` 的函数——它的类型是 `Ty::Builtin(BuiltinType::Never)`，而底类型对任何期望类型都兼容，所以表达式由真正产值的那些分支决定类型。于是 `let value: Int = if flag { return 1 } else { return 2 }`（两个分支都落空，绑定不可达）、`let value: Int = match flag { true => { return 1 }, false => { return 2 } }`（整个 `match` 都落空）都能通过，`return match flag { true => { return 7 }, false => 42 }`（一个落空臂 + 一个值臂）也被类型化成 `Int`。两个都产值的臂类型不同仍报原来的诊断 `match arms must produce a consistent type`，`if` 两个分支类型不同报 `if branches must produce a consistent type`。函数体尾位置上的全落空 `if`/`match` 在类型检查收尾时改用声明的返回类型回填（`retype_diverging_body_tail`），这样 MIR 不会为一个永远不会被赋值的临时量生成无类型的局部（**实测于 2026-12-03**）。回归：`ramdon_tests/executable_examples/91_sync_match_flow_diverging_arms.ql`（退出码 42，含一个活着的 `Drop` 值在落空臂上仍然被析构）、`tests/codegen/pass/match_flow_diverging_arms.ql` + `tests/codegen/pass/match_flow_diverging_arms.ll`（落空臂的块以 `call void` + `unreachable` 结束，没有写进 `match` 临时量）、`crates/ql-typeck/tests/typing.rs` 的 5 个新回归。语句位置同样不需要临时量：`if flag { return 1 } else { return 2 }`（之后还有代码）、`let value = if flag { return 1 } else { return 2 }`（无注解）现在都按语句降级、各分支以 `unreachable` 收尾，不再产生 `could not infer LLVM type for MIR local` 或非法的 `store void void`（**实测于 2026-12-03**）；`let value: Int = ...` 带注解的形状照旧。回归：`ramdon_tests/executable_examples/94_sync_diverging_if_without_annotation.ql`（退出码 42，`route_if` 无注解绑定、`route_stmt`／`route_match` 语句位置、`route_stmt_mixed` 一个 `return` 臂加一个 `Never` 调用臂）与 `fixtures/codegen/pass/diverging_if_statement.ql` + `tests/codegen/pass/diverging_if_statement.ll`（golden 里没有 `void` 型的 `store`/`alloca`）。仍未做：`let x = void_call()`（返回 `Void` 的函数当有值绑定）仍报类型不匹配，`loop` 当底类型表达式也未支持。

> **2026-12-06（S2）更新**：stackless `async` / `await` / `spawn` / `for await` 已从语言表面删除——解析即报迁移诊断（`tests/ui/removed_async_function.ql`、`removed_await_expression.ql`、`removed_spawn_expression.ql`、`removed_for_await.ql`），存量代码用 `ql fix --async` 机械迁移。并发模型是 `go` + `scope` + 仿射 `Task[T]` + 固定栈 fiber，规范见 [并发模型](/design/concurrency)。

`go`/`scope` 的 fiber task ABI（**实测于 2026-12-06**，S1.5）：`let handle = go f(args)` 产出仿射句柄 `Task[T]`，`handle.join()` 取回 `T` 并消费句柄、`handle.cancel()` 置协作取消位；语句形式 `go f();` 挂到当前 nursery，作用域退出时 join。`ql-runtime` 提供 ABI v1.1 的 fiber 实现（`crates/ql-runtime/src/fiber/`：栈池、`switch`、park/wake），链接阶段由 `ql` 自动补齐 `libql_runtime.a`（也可 `--link-input` 显式指定）。

历史：2026-12-06 之前实现过 stackless `async fn` / `await` / `spawn` / `for await` / program-mode async `main`；S2 删除了这些语法面，旧 async 内部表示（frame、`InlineExecutor`、6 个旧 hook）暂留于 codegen/runtime 但已不可达，留待后续切片清理。

S3（实测于 2026-12-06）补齐：`try_join()` 返回 `std.option.Option[T]`（未完成时任务转后台、结果丢弃、返回 `Option.None`），`std.task` 包提供 `yield()` / `cancelled()` / `detach[T](t: Task[T])`；`cancel()` 只置位，由 codegen 紧跟 `qlrt_task_detach` 完成转后台。ABI 升到 v1.2（新增 `qlrt_task_detach`）。`try_join` 的返回值需要调用模块 `use std.option.Option as Option`（单文件 build 不支持 imported value lowering；丢弃结果则无需导入）；`std.task.detach` 的实参类型需可从上下文推出（`let handle: Task[Int] = go f()` 或具体句柄绑定）。旧 async 的 runtime/analysis 表面（`InlineExecutor`、6 个旧 hook、async capability）已删除。

S4.0（实测于 2026-12-06）落地运行时并发原语与三个 stdlib 包：ABI 升到 **v1.3**（新增 24 个符号：9 个 `qlrt_chan_*`、11 个 `qlrt_atomic_*`、4 个 `qlrt_thread_*`，共 39 个）。`std.chan` 提供有界泛型通道 `chan[T]`（`new`/`send`/`recv`/`try_send`/`try_recv`/`close`/`free`/`capacity`/`len`；容量 0 为会合通道；根上下文与 fiber 都可合法阻塞，`main` 里收发不会触发 park trap）；`std.atomic` 提供堆单元原子类型 `AtomicInt`/`AtomicBool`/`AtomicPtr[T]`（load/store/fetch_add/compare_exchange，五档内存序，默认 seq_cst，顺序用 `order_*()` 函数传，因为 `pub const` 跨包值 lowering 尚不支持）；`std.thread` 提供 `sleep(ms)`（受控阻塞 worker 执行、owner park 等完成包，规范 S-10，不算死锁）与 `workers()`。任务句柄仍严格线程亲和：跨线程 `join`/`free`/`wake` 现在**检测并 trap**（owner epoch），不再是未定义行为。能力采集识别 `qlrt_chan_*`/`qlrt_atomic_*`/`qlrt_thread_*`，`ql runtime` 输出 `fiber-chan`/`fiber-atomic`/`fiber-thread`。回归：`cargo test -p ql-runtime`（6 + 17 + 19 例，含 6 个 trap 子进程探针）、`crates/ql-cli/tests/project_run_s4_abi.rs`（3 例：项目态 `ql run` 退出 42、IR fixture declare 7 个 ABI 符号、`ql runtime` 报三条能力）。自 2026-12-06 起链接阶段按所需能力自动定位/构建并链入 `libql_runtime.a`（依赖库单独编成 staticlib 时其能力同样上报，见 `crates/ql-cli/tests/runtime_auto_link.rs`）；`--link-input` 仍可显式覆盖。规范：[并发模型](/design/concurrency) v1.3 §7.1–§7.3、§8.3 S-10。

三个新 stdlib 包加入 `stdlib/qlang.toml`/`stdlib/qlang.lock` 并签入 `.qi`；`ql test stdlib` 的链接阶段会自动补齐 `libql_runtime.a`（无需 `--link-input`；依赖库里的 ABI v1.3 调用通过能力上报参与补齐）。

S4.3（Windows IOCP，实测于 2026-12-07）落地 **fiber 感知的异步文件 I/O**，加法式、不改旧表面：ABI 升到 **v1.4**（新增 10 个 `qlrt_io_*` 符号，并发 ABI 累计 50 个；`docs/design/concurrency.md` §7.4）。`std.io` 新增 `AsyncFile`（`async_open` / `async_write_file` / `async_read_file` / `async_backend` + `is_open`/`read`/`write`/`seek`/`size`/`flush`/`pending`/`cancel`/`close` 方法，`OpenMode`/`SeekFrom` 枚举；`IoError` 追加 `Cancelled`，`code()` = 11），把读/写投递到 `CreateIoCompletionPort` 完成端口；**没有新增 reactor 线程**——owner 线程在“没有可运行上下文、且有 I/O 在途”时亲自收完成包，完成回调只 `deliver_wake`、不切栈（`docs/design/concurrency.md` §11.5；C 运行时 `crates/ql-runtime/src/fiber/io.rs`，调度面在 `sched.rs` 追加 I/O 等待分支）。取消走 `CancelIoEx`，被取消操作在 QL 侧是 `IoError.Cancelled`；全部上下文阻塞在 I/O 上时用 `QL_RT_IO_TIMEOUT_MS`（默认 30000 ms）耐心窗口报可读 trap 而不是无声挂起；`close` 不代为 cancel——仍有在途 I/O 时是可读 trap。旧 `File`/`read_file` 等 18 个既有导出完全不变。**平台边界**：只有 Windows + `feature = "reactor"`（默认）是 IOCP 真异步；其它平台编译同签名同步实现（`async_backend()` 返回 0，语义一致但无并发收益），**Linux 的 epoll/io_uring 后端与 `bare` 留 Plan P4**，因此今天在 Linux 上 `AsyncFile` 按顺序执行。能力采集识别 `qlrt_io_*` 前缀（capability `fiber-io`），`ql runtime` 输出对应 `runtime requirement`。回归：`cargo test -p ql-runtime`（`tests/io_reactor.rs` 7 例）、`crates/ql-cli/tests/project_run_s4_io.rs`（`examples/io-async` 并发 writer + 2 reader 项目态 `ql run` 退出 42）、`ql test stdlib` 的 `std.io` smoke 新增两个 async case（**28 passed / 0 failed**，S4.3 时点；S5.3a 后复测为 29）。

S4.1（`std.sync`，实测于 2026-12-07）落地 **4 个同步类型**，建在 ABI v1.4 之上、**不新增符号**：`WaitGroup`（`new`/`add`/`done`/`wait`/`free`，计数归零时按等待者数逐一唤醒）、`Semaphore`（`new`/`acquire`/`try_acquire`/`release`/`available`/`free`；许可数 = 可用许可 - 等待者欠账，`initial = 0` 合法）、`Mutex`（`new`/`lock`/`unlock`/`free`；显式 `lock`/`unlock` 配对，没有 RAII guard）与 `Once`（`new`/`do`/`status`/`free`；`do` 返回「本次是否执行」的 `Bool`）。4 个类型共 **19 个方法、0 个自由函数**（`stdlib/packages/sync/src/lib.ql` 389 行（物理行）），实现是 8 字节 `qlrt_atomic_*` 原子单元 + 容量 1 的 `qlrt_chan_*` 令牌通道（`docs/design/concurrency.md` §11.6）；包已加入 `stdlib/qlang.toml`/`stdlib/qlang.lock` 并签入 `std.sync.qi`，`ql project emit-interface --check stdlib` 全 `ok interface`、`ql check stdlib` 退出 0。回归：`ql test stdlib` **30 passed / 0 failed**（末次复测；S4.1 落地时点 28、S5.3a 之后 29；含新增的 `packages/sync/tests/smoke.ql`）、`[EXE]` `ramdon_tests/executable_examples/135_sync_semaphore.ql`（退出 42：4 fiber 抢 2 个许可的峰值恰为 2、`Mutex` 临界区 400 次不丢更新、零许可 `acquire` park 期间调度器继续推进、`try_acquire`/`available` 记账）、项目态 `crates/ql-cli/tests/project_run_s4_sync.rs` 跑 `examples/sync-sema`（真实 `std.sync` API，`ql run --link-input libql_runtime.a` 退出 42、输出为空）。已知限制：`Mutex` 无 RAII guard（手工配对）、`Once.do` 返回 `Bool`、句柄所有权与「`free` 前无阻塞者」只是文档约定、许可/计数下溢不 trap（Go 同类语义）。

S4.5（协作式大 IO，**实测于 2026-12-07**）：纯 stdlib 切片，ABI 不变（仍 v1.5 的 56 个符号）。`std.io` 的 `File.read` / `File.write` 单次请求 ≥64 KiB（`POOL_MIN_BYTES`）时，把 `FILE*`、缓冲区、长度装进栈上的 `ReadWork` / `WriteWork`，交给 `std.task.spawn_blocking` 的受控 worker 执行 `fread` / `fwrite`，owner fiber 在 `join_blocking` 上让出、返回后在当前栈帧读回结果；<64 KiB 保持同步 `fread` / `fwrite`，`close` / `Drop` 保持同步，池不可用（`spawn_blocking` 返回 0）回退同步路径，`join_blocking` 失败报 `Err(IoError.Read/Write)`。`std.io` 985 → 1172 行，新增 `std.io → std.task` 依赖（不成环），`File` 类型、record 布局与全部 `pub` 签名不变。探针（同机 512 MiB 文件）：fiber 内旧 `File.read` 会让 ticker 停摆 132–151 ms，改造后 ticker 照常 4–5 ms（`read_io_ms` 112–123）；4 KiB×2000 无回归（6–7 ms），256 KiB×64 每请求多约 10–16 µs 池往返。规范：`docs/design/concurrency.md` §11.10。

ABI v1.6（worker 池大 `AsyncFile` 读，**实测于 2026-12-07**）：新增 2 个诊断/观测符号 `qlrt_io_worker_threshold` / `qlrt_io_worker_reads`（56 → 58）。`AsyncFile` 读的 `capacity ≥` 阈值（默认 1 MiB，`DEFAULT_WORKER_READ_THRESHOLD_BYTES`；`QL_RT_IO_WORKER_THRESHOLD` 可覆盖、0 = 禁用）时提交到有界受控 worker 池执行 `ReadFile`、fiber 在 `block_on_worker` 上 park；≤ 阈值仍走 inline 快路径。修掉 inline 提交在 512 MiB 读上 129–167 ms 的 owner 线程内核→用户拷贝。规范：`docs/design/concurrency.md` v1.6 头注与 §7.4。

S5.3a-MMIO（宿主面，实测于 2026-12-07）落地 **volatile 内存映射 I/O 的语言面**：ABI 升到 **v1.5**（6 个 `qlrt_mmio_*`，并发 ABI 累计 56 个，`docs/design/concurrency.md` §7.5），新增 `std.mmio` 包（4 文件，58 行 / 6 个自由函数，`stdlib/qlang.toml` 与新 `.qi`/`qlang.lock` 同提交），`codegen` 零改动——包里只有 `extern "c"` 声明与薄转发，volatile 语义由运行时一次 `read_volatile`/`write_volatile` 保证。宿主与 `bare` 共用同一实现（无调度器依赖），`ql-driver` 裸机能力白名单收纳 `mmio`。回归：`cargo test -p ql-runtime`（mmio 4 例，无 `#[ignore]`）、`crates/ql-cli/tests/codegen_mmio_ir.rs`（2 例：宿主 `tests/codegen/pass/mmio_abi.ll` 6 条 `declare`）、`codegen_bare_mmio_ir.rs`（2 例：`thumbv7m` 金样断言地址仍 `i64`）、`project_run_s5_mmio.rs`（2 例：项目态堆块 write32×2/read32×2 + write16/read16 + write8/read8 退出 42；去掉 `unsafe` 报 ``dereferencing a raw pointer requires an `unsafe` block``）、`ql test stdlib` **30 passed / 0 failed**（末次复测）。**未做（S5.3b）**：裸机真实设备/寄存器访问、ISR 里 wake + MMIO 的 QEMU 验收、MPU/哨兵。

## CLI 与项目

`ql` 已实现 12 个命令入口：version、check、fmt、fix、mir、ownership、runtime、build、run、test、project、ffi。证据：`crates/ql-cli/src/main.rs:133-171`。

`ql --version` 与 `qlsp --version` 都输出 0.1.0。

`ql --help` 不是命令。它报 ``error: unknown command `--help` `` 并把 usage 打到 stderr，退出 1。

`ql project` 子命令：status、targets、target add、graph、dependents、dependencies、lock、emit-interface、init、add、remove、add-dependency、remove-dependency。证据：同上命令分发。

`check`、`build`、`run`、`test` 支持 project-aware 入口。常用参数：`--package`、`--target`、`--profile`、`--release`、`--json`、`--list`。

`ql check` 另有 `--sync-interfaces`。它加载并同步 `.qi` 接口。

`ql check --json` 报告固定 schema `ql.check.v1`，含 `scope`、`diagnostic_files`、`loaded_interfaces`。实测。

`ql fmt --write` 先在同目录写临时文件，再原子替换。证据：`crates/ql-driver/src/atomic_write.rs:8`。它保留注释原文，只规范化注释周围的排版，实测于 2026-12-03。内容没有变化时不写盘——`.qi` 的新鲜度按修改时间判定，一次空转的 `ql fmt --write` 不该把接口产物变成 stale（实测于 2026-12-03：对已 canonical 的源再跑一次，修改时间不变）。

`ql check <包内单个 .ql 文件>` **不检查你给的那个文件**（2026-12-04 实测，`target/lead11/p7`）：`ql check app/src/main.ql` 与 `ql check app/standalone.ql`（后者不在任何 target 里、含类型错误）都只输出 `ok: …\src\main.ql` 并退出 0。原因是 `crates/ql-cli/src/check_command.rs` 的 `check_path` 把「包内源文件」直接路由成整包检查（`resolve_project_check_command_scope` → `Project`，见 `crates/ql-cli/src/project_targets/paths.rs:93-109`），交给 `check_package_path` 分析包的全部模块，传入的 `path` 只用于定位清单。所以拿它当「这个文件能编过吗」的证据会得出错误结论——单个文件要用 `ql build x.ql --emit exe`。修法：`path` 是 `.ql` 文件时走文件模式（`check_files_path` 已经给每个文件套了它所属包的一次性上下文，见 `crates/ql-cli/src/check_files_context.rs:1-22`），但 `411dae2f` 把「包内文件」显式收敛到包，改动要先确认 `crates/ql-cli/tests/project_check_*` 的期望。
`ql check stdlib/examples/starter` 退出 0。`ql run stdlib/examples/starter` 退出 0。实测。

阶段 A 的出口门——一个纯 Qlang 程序走通 `ql build` + `ql run` 全链路——是 `examples/stdlib-pipeline`（581 行，依赖 `std.string` 与 `std.io`，非 workspace 成员）。它现在有回归：`crates/ql-cli/tests/project_run_examples_pipeline.rs` 从 workspace 根 `ql run examples/stdlib-pipeline`（就地、临时目录不参与），断言退出码 42、stdout/stderr 皆空、`target/examples/stdlib-pipeline/summary.tsv` 的前四行恰为 `# records: 7` / `# skipped: 5` / `# keys: 4` / `# total: 139`，所以示例一旦坏掉（如 `std.io.read_all` 改名成 `read_file` 那次）会失败而不是腐烂成静默。实测 2026-12-01。第二个纯 Qlang 端到端示例是 `examples/qlvm`（**实测于 2026-12-06**）：2169 行物理行的栈式字节码 VM + 两遍汇编器 + 反汇编器，一份 `src/lib.ql` 兼作库与 bin（与 `record-report` 同一布局理由），`ql check`/`build`/`run`/`test` 全部退出 0，`ql run` 的 28 条 PASS 检查由程序自己的断言打印，回归门是 `crates/ql-cli/tests/project_run_examples_qlvm.rs` 从 workspace 根就地跑 `ql run` 与 `ql test`。

`ql ffi header <file>` 输出 C header。实测 `tests/ffi/pass/extern_c_import_block.ql` 写出 `.h` 并退出 0。

`ql project init --stdlib <stdlib 根>` 生成依赖 5 个 std 包的 workspace。实测生成后 `check`、`run`、`test` 均通过。

`ql project emit-interface` 写包级 `.qi`。`ql project lock` 写 `qlang.lock`。实测均可写。

`ql project emit-interface --check stdlib` 校验已提交的 `.qi` 是否最新。2026-12-07 实测 22 个成员（21 个 std 包加 1 个示例）全 `ok interface`，退出 0；签入 `.qi` 共 22 个。

并发写入有输出路径级跨进程锁。证据：`crates/ql-driver/src/build.rs:683`（`pub fn acquire_build_output_locks(`）。

加锁对象：最终产物、链接输入、build-side header、`ql ffi header` 输出、`.qi` 输出、manifest 与 lockfile。

仓库根 `ql check .` 退出 1。它报 **99 条 error、80 个文件 ok**（**2026-12-07 实测**，输出 430 行、179 个文件；基线 `7f248219` 是 389 行 / 89 error / 71 ok，多出的 10 条 error 来自 `tests/ui` 的 4 组新负例：泛型 Drop 重复实现 1 条，语句级恢复 3 组各 3 条共 9 条）。

原因是 `tests/ui/` 和 `tests/codegen/` 的负例被一起扫到。

目录跳过规则在 `crates/ql-cli/src/cli_scan.rs:39-53`。跳过名单：`target`、`node_modules`、`dist`、`build`、`coverage`、`fixtures`、`ramdon_tests`、点目录。

因此这两处负例目录不在跳过名单内。要全绿只能扫具体源码目录。

## stdlib 与依赖

`stdlib` 是普通 Qlang workspace，不是内置 prelude。证据：`stdlib/qlang.toml`。

成员是 21 个 std 包加 1 个示例：`packages/{array,atomic,chan,core,env,fs,hashmap,in,io,memory,mmio,option,out,result,strconv,string,sync,task,test,thread,time}`（`in` 是 `std.input`、`out` 是 `std.out`）与 `examples/starter`。

各包规模（`src/lib.ql`，**实测于 2026-12-07**，`^pub fn ` 与 `^    pub fn ` 分别计数、行数为物理行含空行）：21 个包合计 **9067 行 / 373 个 `pub fn` = 209 个自由函数 + 164 个类型上的方法**（2026-12-07 22:17 与 Box 契约切片合并后复测）（2026-12-07 与 main 合并后本机实测；含 S4.5 `std.io` 985→1172、`std.array` M6c1 +46、`std.fs` 377→736 与 `std.env` 351 行 / 6 个 `pub fn`；371/8958 的基数比本行旧快照 319/6765 高，是因为 main 上 hashmap / string / io / env 等批次尚未回填；在 8276 行 / 353 的旧快照之后又并入泛型 `HashMap[K, V]`（hashmap 1177 → 1849 行、`pub fn` 15 + 9 → 18 + 24）与本切片的 `std.array` `Vec.push` 扩容修复（345 → 355 行），合计 9067 行 / 373 = 209 + 164），逐包明细见 [`docs/design/standard-library.md`](../design/standard-library.md) 的「2026-12-07 复测总表」与 [`stdlib/README.md`](../../stdlib/README.md)。其中 S5.3a 新增 `std.mmio` 58 行 / 6 个自由函数（`read8/16/32`、`write8/16/32`）；S4.3 的 `std.io` 1172 行 / **15 个自由函数 + 16 个方法**；`std.string` 1349 / **10 + 50**（含 `StringView` 与 lex 原语）；`std.array` 355 / **12 + 10**（2026-12-07 `Vec.push` 扩容在元素 move 后释放旧块、旧块不再泄漏：dropprobe a16 的 `block_is_owned` 由 1 变 0）；`std.memory` 363 / **19**（2026-12-07 Box 契约：`box_get` 只借、`box_set` 先析构、`take`/`take_default` 恰好一次；254→363 行）；`std.sync` 389 / **0 + 19**；`std.atomic` 294 / **17 + 22**；`std.env` 351 / **4 + 2**；`std.fs` 736 / **17 + 1**（2026-12-07 追加 `join` / `basename` / `dirname` / `extension` / `is_absolute` 五个纯字符串路径自由函数）；`std.time` 83 / 3。实测命令：`Select-String -Path stdlib\packages\*\src\lib.ql -Pattern '^pub fn '`（209）、`-Pattern '^    pub fn '`（164）。2026-12-05 的三笔变动：`std.memory` 删掉三个 `Block` 字段访问器（`block_address` / `block_size` / `block_is_empty`，19→16，`handle.address` / `handle.size` 直接读字段）、`std.hashmap` 删掉 `state_read` / `state_write` 并就地读 `(*map.state).field`（`pub fn` 不变）；`std.string` 的 10 个只读方法从 `self` 改成 `&self`（`pub fn` 不变）；`std.array` 的 `Vec[T]` 从 11 个 `vec_*` 自由函数改成 10 个方法（21→22 个 `pub fn`，自由函数 21→12，方法 0→10，实测于 2026-12-05）；`std.io` 把 `FileHandle` 收进 `File`（20→17 个 `pub fn`、706→669 行，实测于 2026-12-05）。

**历史值（保留作对照，勿再引用）**：本轮之前本段写 `std.string` 565 / 22、`std.memory` 236 / 29、`std.io` 478 / 13、`std.hashmap` 545 / 16、`std.strconv` 206 / 6，合计 155——那批数与当时的 HEAD 也有出入；随后按 `61fbcbf4` 快照订正为 159（152 自由 + 7 方法）；`5d335d15`（删 13 个冗余 `pub fn`）与 `array`/`string`/`memory` 的重写之后是 146；**`c35b615c`（2026-12-02）把 `std.io` 换成 `File` + `FileHandle` 两个类型之后是 149**（`io` 的 `pub fn` 从 17 涨到 20、自由函数从 11 涨到 12、方法从 6 涨到 8）；**2026-12-03 起 `std.out` 与 `std.input` 两个包计入，当时是 178 = 140 自由 + 38 方法；2026-12-04 复测是 176 = 138 自由 + 38 方法**（`std.array` 的 `vec_*` 从 12 收敛到 11、`std.memory` 删掉见证指针入口 `type_size`，`std.array` 与 `std.memory` 各少两个与一个自由函数）。

每个包有 `qlang.toml`、`std.<pkg>.qi`、`src/lib.ql`、`tests/smoke.ql`。

| `ql project targets stdlib` 列出 21 个 std 包加 1 个示例，各自 `lib: src/lib.ql`。 |

`ql check --sync-interfaces stdlib` 退出 0，并逐包回报 `ok:`（2026-12-07 实测 **23 行 `ok:`**，0 error）；但**它只校验、不重写**已提交的 `.qi`——源文件改过后要写盘得用 `ql project emit-interface stdlib/packages/<pkg>/qlang.toml`（或 `ql project emit-interface stdlib`），再 `project emit-interface --check` 应回 **22 个 `ok interface`**。

跨包桥接按面拆开，每面有独立实现模块。证据：`crates/ql-cli/src/dependency_bridge_*.rs`（59 个文件）与 `dependency_generic_bridge.rs`。

- public const 与 static。`static` 现在拥有存储对象（标量 + 编译期可折叠初值），`pub static` 跨包是外部可见的单一全局，而不是每个消费方各持一份副本（2026-12-03 实测）。
- free function。
- `extern "c"` 声明与导出。
- struct、enum。
- 非 opaque 的 type alias（含泛型别名 `type Pair[T] = (T, T)`）。后端按**别名目标**分派、不再按别名本身分派：字段投影（含 `self` 接收者、数组元素、指针解引用）、`match`（别名 enum、别名 struct 的解构模式、沿别名进 enum 的 struct 变体模式）、别名泛型 struct 的字面量与 `let` 标注、以及别名标量的守卫式与字符串 `match`，现在都与直接写法产出同一份 IR。**实测于 2026-12-03**；回归 `crates/ql-codegen-llvm/src/tests/transparent_type_alias.rs`（10 条，基线 4369d0bf 上 10 条全红）、可执行例 `ramdon_tests/executable_examples/91_sync_type_alias_transparent.ql`（基线 exit 1，现在 42）、IR golden `fixtures/codegen/pass/type_alias_dispatch.ql`。`opaque type` 保持名义类型，仍不进这些分派点。
- 受限 trait method 与 value bridge。
- **单包泛型 trait 静态派发（M2-S1，2026-12-07）**：`fn f[T: Trait]` / `where T: Trait` 体内对 `value.method()` 的调用，在**单态化后直调具体 `impl` 方法**（`__inst_User` 体内是 `call i64 @..._name`，无间接调用、无 vtable）。多上界、`where` 与内联上界混用、bound 方法再转发 bound 方法（一层）均可用。实现落在 codegen 单态化层（`crates/ql-codegen-llvm/src/trait_dispatch.rs`）而非 MIR：每模块只 lower 一份泛型体、receiver 仍是 `Ty::Generic`，具体类型只在 `ImplInstantiation` 里存在。证据：探测 `target/m2/probes/p06/p16/p19/p32/p37/p42` 全部 `ql run` 成功（S1 前 build 失败）；IR 金样 `fixtures/codegen/pass/trait_bound_static_dispatch.ql` + `tests/codegen/pass/trait_bound_static_dispatch.ll`（`crates/ql-cli/tests/codegen_trait_bound_dispatch_ir.rs`）；可执行例 `ramdon_tests/executable_examples/122_sync_trait_bound_static_dispatch.ql`（exit 42）。S2（2026-12-07）已把泛型 `impl` 未重述的默认方法由 forwarder 复制成泛型 `extend [T] Pair[T]` 块并逐实例单态化（`p08` build+run 成功，exit 2），证据见下一条。残留：跨包 trait（S3）与内置类型 `impl` 仍不桥接/不支持；泛型 `impl` 自身方法在 receiver/签名涉及 `T` 时仍受单态化限制（`monomorphization.md:96`）。
- **单包泛型 impl 的默认方法（M2-S2，2026-12-07）**：`impl[T] Trait for Pair[T]` 未重述的默认方法，由 CLI forwarder 复制成泛型 `extend [T] Pair[T]`（带 bound 时 `extend [T: Named] Pair[T]`）块，codegen 对每个实例化接收者各发一份副本（`..._label__inst_Int` / `..._label__inst_Bool`），具体类型直调与 `fn f[T: Trait]` 的 bound 调用都落到对应副本的 `call`，无 vtable/间接调用。证据：探测 `p08_generic_default` build ok / `ql run` exit 2；IR 金样 `fixtures/codegen/pass/trait_generic_impl_default_method.ql` + `tests/codegen/pass/trait_generic_impl_default_method.ll`（`crates/ql-cli/tests/codegen_trait_generic_impl_default_method_ir.rs`）；可执行例 `ramdon_tests/executable_examples/124_sync_trait_generic_impl_default_dispatch.ql`（exit 42）。

trait method bridge 有真实运行 smoke：`Reader for Box` 的 `read` 跨包调用。证据：`crates/ql-cli/tests/project_run_dependency_public_types.rs:139-157`。

- **跨包 trait 默认方法（M2-S3，2026-12-07）**：依赖包声明 trait（含默认方法与默认方法互调）后，消费方可直接调用依赖类型上的默认方法、可用 `fn f[T: DepTrait]` 的 bound 调用、可在**本地类型**上 `impl DepTrait for Local`（未重述的方法走默认体）、`impl[T] Named for Pair[T]` 的泛型 impl 默认方法也可用。机制：`.qi` v1 增 trait 默认体与 trait impl 记录（头不变、可选段、旧产物只读兼容），消费方 bridge 在源重写阶段把默认体复制成 `extend <类型>`/`impl <Trait> for <本地类型> {}`，与单包 forwarder 同一优先级（消费方自己的 extend/impl 优先），全程直接调用、无 vtable/间接调用；桥在收集依赖公开类型方法时排除实现依赖 trait 的成员，避免与 M1 导入方法表双记。证据：project 级探针 `crates/ql-cli/tests/project_run_dependency_trait_default_methods.rs`（6 passed，dep+consumer 真编译运行，exit 7/7/7/9/7/42）；可执行例 `ramdon_tests/executable_examples/132_cross_package_trait_default_method`（exit 42，已登记）；`.qi` 渲染单测 3 条 + bridge 单测 7 条 + 旧 v1 兼容测试 2 条。残留：内置类型 `impl Trait for Int`（`Display` 前提）仍未做；跨包泛型 impl 的**自身**方法在 receiver/签名涉及 `T` 时仍受单态化限制（与单包同）。

泛型 free function 的 direct-call specialization 可用。包括单文件场景与本地依赖场景。

两个 direct dependency 导出**同名** `pub fn` 时，消费者可以按**改名**各取一个：`use depa.describe as describe_a` + `use depb.describe as describe_b`，两个名字各自落到自己的包（`describe_a(40)` = 41、`describe_b(40)` = 42）。同理 `use depa as da` + `da.describe(..)` 的模块别名写法也可用。**实测于 2026-12-03**，探测目录 `F:\qlang\target\import-rename\probe\shapeB`（改名两种）与 `...\shapeD`（模块别名两种）。机制：桥为每个**局部名**声明一条 `const <local>: <callable> = __ql_bridge_<module>_describe`，冲突键因此是消费者用的局部名、不再是包侧导出名；导出符号 `__ql_bridge_<module>_<name>` 本身保持原名。**仍然成立的两条**：一个 `use dep.describe`（不改名）与另一个包的 `describe` 依旧真冲突（同一条 `found conflicting direct dependency public function imports for `describe`` 诊断）；同一个局部名被两个包各绑一次也依旧冲突。类型上的重名（`pub struct Item`）**同样按改名放开**：`use depa.Item as ItemA` + `use depb.Item as ItemB` 让两份拷贝分别变成 `ItemA` 与 `ItemB`（`ItemA { .. }` 字面量、`[ItemA; 2]`、`take_a(ItemA)` 都可用），模块别名写法 `use depa as depa` + `depa.Item` 则把拷贝命名为 `Item__depa` / `Item__depb` 并把消费者源码里的 `depa.Item` 改写到它。**实测于 2026-12-03**：改名 exit 26、模块别名 exit 103、不改名仍 exit 1 报同一条类型冲突诊断。机制：类型桥改为按**消费者的局部名**键控（与函数桥同源），拷贝文本里的裸类型名一并改名，`dep.Item` 路径作为整体改写。**仍然成立**：一个 `use dep.Item`（不改名）与另一个包的 `Item` 依旧真冲突。回归：`crates/ql-cli/tests/project_run_dependency_renamed_colliding_types.rs` 3 passed。

数组长度泛型参数可在函数体内当 `Int` 读。实测 `fn first[T, N](values: [T; N]) -> Int` 读 `N` 返回 3。

调用侧：`first[T, N](values: [T; N])`，调用 `first([1, 2 + 3, 4])` 推得 `N = 3`。证据：`crates/ql-cli/src/dependency_generic_bridge/instantiations_arrays_tests.rs:65-88`。

**W2 长度泛型（实测于 2026-12-06）**：

- 长度参数作为值出现时按实例化折叠：`return N`、`[value; N]`、`values[N - 1]` 在单体化的函数体里都是具体数字（IR 里是 `sub i64 3, 1`、N 个 `insertvalue`、`ret i64 N`），后端不再把 `N` 当未解析名字。证据：`fixtures/codegen/pass/length_generics_values.ql` + `tests/codegen/pass/length_generics_values.ll`，`crates/ql-cli/tests/codegen_length_generics_ir.rs`，可执行例 `ramdon_tests/executable_examples/110_length_generics_value_folding.ql`（exit 345，两模式）。
- 隐式泛型 `extend` 块按具体接收者实例化：`extend [Int; N] { fn head ... }`、`extend [T, N] [T; N] { fn first(self) -> T }` 的 `T`/`N` 从目标类型读出，接收者敲定后每个长度各生成一份方法体（符号 `__inst_lenN`，数组 ABI 是 `[N x i64]`）。证据：`fixtures/codegen/pass/length_generics_extend_methods.ql` + 同名 `.ll`，可执行例 `ramdon_tests/executable_examples/111_extend_array_length_methods.ql`（exit 79，两模式），typeck 单测 `crates/ql-typeck/tests/extend_array_length_methods.rs`。
- 跨包 `.qi`：依赖包导出的长度泛型函数（`pub fn head[N](values: [Int; N]) -> Int`）在消费者包里按调用点具体数组绑定并实例化，含 `values[N - 1]`；证据 `crates/ql-cli/tests/project_run_dependency_length_generics.rs` 的 `run_package_path_binds_dependency_length_generics_from_concrete_arrays`（exit 16）。
- `const` 常量长度写进类型位置（实测于 2026-12-06）：模块级 `const CAP: Int = 4`（初值是整数字面量，含 `0x` / `0b` / `0o` 与下划线写法）可以直接写进数组类型长度——结构体字段 `items: [Int; CAP]`、参数 `values: [Int; CAP]`、返回类型都会在 HIR lowering 时折成 `[Int; 4]`，类型检查与后端看到同一个具体长度（ABI 是 `[4 x i64]`，字段读是 `getelementptr ..., i64 3`），不再落到后端的 “requires concrete array length”。同名长度泛型参数优先于 `const`。证据：`fixtures/codegen/pass/const_array_field_length.ql` + 同名 `.ll`，`crates/ql-cli/tests/codegen_const_array_length_ir.rs`，可执行例 `ramdon_tests/executable_examples/114_const_array_length_field.ql`（exit 41），typeck 单测 `crates/ql-typeck/tests/typing.rs` 的 `accepts_const_backed_array_lengths_in_type_positions` 与 `reports_const_backed_array_length_mismatch_in_struct_literal`。仍不支持：初值不是整数字面量的 `const`（如 `const N: Int = 2 + 2`）出现在类型位置时仍作为未解析长度名保留，`ql check` 通过、`ql build` 报 ``requires concrete array length``。
- `const` 常量长度写进重复数组字面量（实测于 2026-12-06）：`const CAP: Int = 5` 可以同时当数组类型长度与重复数组字面量的长度——`let ones: [Int; CAP] = [1; CAP]` 里两处都折成 5，校验器不再报 ``array repeat length `CAP` must be an array length generic``。零长度数组本来就合法（`[Int; 0]`、`[0; 0]`、`[]` 都通过检查与构建），G2 报告里的 `[0; CAP]` 只是 const 长度名缺口。证据：`fixtures/codegen/pass/const_array_repeat_length.ql` + 同名 `.ll`（`crates/ql-cli/tests/codegen_const_array_length_ir.rs` 的 `const_array_lengths_resolve_in_repeat_literals`），可执行例 `ramdon_tests/executable_examples/115_const_array_repeat_length.ql`（exit 41），typeck 单测 `accepts_const_backed_repeat_array_lengths` 与 `reports_non_literal_const_repeat_array_length`。仍不支持：初值不是整数字面量的 `const`（如 `const N: Int = 2 + 2`）作重复长度时仍停在校验器诊断，note 现在明确写出“长度位置只能直接使用整数字面量或整数字面量 `const`”。
- 循环体是语句位置（实测于 2026-12-06）：`while` / `loop` / `for` 体尾的 `if/else` 与其他语句位置的 `if` 一样**不要求分支同型**，体尾值丢弃。以前循环体走“块值”检查，then 分支留 `Bool`、else 分支留 `Int` 会报 ``if branches must produce a consistent type``，把整个循环带成错误；现在三个循环语句统一走 `check_block_statement_scoped`（保留每轮的任务句柄作用域）。取值位置（`let x: Int = if ...`）仍要求分支同型，报同一条诊断。证据：`fixtures/codegen/pass/loop_body_tail_if_statement.ql` + 同名 `.ll`，`crates/ql-cli/tests/codegen_loop_body_tail_if_ir.rs`，可执行例 `ramdon_tests/executable_examples/116_loop_body_tail_if_statement.ql`（exit 31），typeck 单测 `accepts_discarded_if_statement_branch_values_in_loop_bodies` 与 `reports_value_position_if_branch_type_mismatch`。
- 跨包数组 `extend` 方法仍不桥接：依赖包 `extend [Int; N]` 的方法没有可用的 `extern "c"` wrapper（每个长度的 ABI 不同，导出包无法为未知消费者实例化生成），消费者看到的是前端诊断 ``unknown member `head` on type `[Int; 3]` ``，不是 ICE/后端报错。证据：同文件 `run_package_path_reports_unbridged_dependency_array_extend_method`。
- `N` 没有长度上下文却当值用（如 `fn scaled[N](value: Int) -> Int { return N * value }` 里 `N` 不在任何数组长度位置）给出明确诊断 ``generic parameter `N` cannot be used as a value``（note 说明长度参数在调用点替换、没有运行期值），不再落到后端的 “cannot lower unresolved names”。证据：`crates/ql-resolve/tests/value_resolution.rs`、`tests/codegen/fail/generic_parameter_used_as_value_build.ql` + `.stderr`。
- 仍不支持：长度表达式（`[Int; 3 + 1]`、`[Int; N + 1]`）在语法层就报 `expected ] after array type`，属 R10 的显式 out of scope；`fn f[N]() -> Int` 这种完全不出现长度位置的泛型参数在 `f[3]()` turbofish 上也没有值实参语法。
- `unknown member` 诊断指出定义包与导入写法（实测于 2026-12-06）：方法查找只扫当前模块的 `extend` 块，消费者漏写方法导入时本来只有一句 `unknown member`。包模式下 ql-analysis 在加载依赖接口之后给同一条诊断追加 note，例如 `` `std.string` defines `concat` for `String` in src/lib.ql; import it with `use std.string.String.concat` ``；诊断的位置、措辞与 severity 不变，没有依赖定义同名方法时消息逐字节不变（单文件入口没有依赖桥，仍只有原句）。证据：`crates/ql-analysis/src/unknown_member_hints.rs`、`crates/ql-analysis/src/package.rs`、`crates/ql-cli/tests/project_check_dependency_unknown_member_hints.rs`（2 条）。
- `String + String` 已支持（**2026-12-07 实测**，M4.1）：两侧都是 `String` 的 `+` 在 typeck 直接返回 `String`，MIR 降成显式 `Rvalue::StringConcat`，后端发 `malloc(len_l + len_r)`（总长为 0 时 `malloc(1)`）+ 两次 `memcpy`，语义与 stdlib `concat_text` 一致 —— 结果是一块新堆内存、两个操作数只读（borrowck 已按消耗/移动登记，为 M6 P2 的非 Copy `String` 铺路）。`String + Int` / `Int + String` 仍报原文本 ``binary operator `+` expects numeric operands, found `String` and `Int```，但旧的 concat note 已随放行删除；数值加法与指针 `+` 不变。证据：`crates/ql-typeck/tests/string_concatenation.rs`（4 条）、`crates/ql-mir/tests/lowering.rs`（`lowers_string_concatenation_as_explicit_rvalue`、`lowers_integer_addition_as_ordinary_binary`）、`fixtures/codegen/pass/string_concat.ql` + `tests/codegen/pass/string_concat.ll`（`crates/ql-cli/tests/codegen_core_ir.rs` 的 `string_concat_llvm_ir`）、可执行例 `ramdon_tests/executable_examples/130_sync_string_concat.ql` 与 `131_sync_string_concat_unicode.ql`（均 exit 42）、项目模式 `crates/ql-cli/tests/project_run_string_concat.rs`（2 条，真实 stdlib + `std.io.free_string`）。设计口径见 `docs/design/operator-overloading.md` §2.4。**不做**：`+=`（等 M6 P2 的旧串析构）、用户类型运算符的剩余部分与 `Index`（M4.2b）、`==`/`!=` 派发。
- 用户类型的算术操作符（**2026-12-07 实测**，M4.2a）：同包 `impl`/`extend` 块里声明前缀协议方法 `op_add` / `op_sub` / `op_mul` / `op_div` / `op_rem`，左右是同一个具名类型（含泛型实例）时 `a + b` 等五个符号就调用对应方法 —— 返回类型由方法决定（可以不是接收者类型），接收者支持 `self`/`&self`/`var self`，`Pair[Int] + Pair[Int]` 走 `__inst_Int` 实例化。`a + b` 在 MIR 降成普通方法调用（`crates/ql-mir/src/lower.rs` 的 Binary 臂 → `Rvalue::Call`），**后端零改动**。内建永远优先：`Int + Int`、指针 `+`、`String + String` 不查协议表。同包 `fn op_add` 不带 `pub` 也能用；跨包 `.qi` 通道、比较操作符、`==`/`!=`、`+=` 未做（M4.2b）。没有协议方法时诊断从 ``binary operator `+` expects numeric operands, found `Pair` and `Pair``` 换成 ``binary operator `+` is not defined for `Pair``` 并附可复制的 ``fn op_add(self, other: Pair) -> Pair``（只在原本就失败的场景变化）。证据：`crates/ql-typeck/tests/operator_protocol.rs`（14 条）、`fixtures/codegen/pass/operator_protocol.ql` + `tests/codegen/pass/operator_protocol.ll`、`operator_protocol_generic.ql` + `.ll`（`crates/ql-cli/tests/codegen_core_ir.rs` 的 `operator_protocol_llvm_ir`、`operator_protocol_generic_llvm_ir`）、可执行例 `ramdon_tests/executable_examples/133_sync_operators_struct.ql`、`134_sync_operators_generic.ql`（均 exit 42）、项目模式 `crates/ql-cli/tests/project_run_operator_protocol.rs`（1 条）。设计口径见 `docs/design/operator-overloading.md` §2.5。

- 用户类型操作符协议补齐（**2026-12-07 实测**，M4.2b）：比较操作符 `op_lt`/`op_le`/`op_gt`/`op_ge` 分别接 `<`/`<=`/`>`/`>=`，返回类型必须是 `Bool`（返回 `Int` 等报 ``operator protocol method `op_lt` must return `Bool` for `<`, found `Int```），算术五个符号返回类型仍不限。跨包两条通道同时打通：`ql check` 走 `.qi` 的 `ImportedMethodTable`（`Ty::Import`），`ql run` 走依赖 bridge（`Ty::Item`），同一 fixture（依赖包 `dep` 定义 `Point.op_add`/`Point.op_lt`，消费者只 `use dep.Point` 后写 `a + b`、`a < b`）在 `ql check` 0 errors、`ql run` exit 42。诊断均带 span：跨包缺失 ``binary operator `+` is not defined for `dep.Point```、私有 ``method `op_add` on type `dep.Point` is private to package `dep```、歧义 ``ambiguous method `op_add` on type `dep.Point`; multiple matching methods found``（逐条列 package 与 source_path:line）、比较返回类型、保留名与非法前缀名（`op_eq`/`op_ne` 报 ``operator protocol method `op_eq` is reserved but not implemented``；`op_foo` 报 `` `op_foo` is not an operator protocol method `` 并列出九个合法名）。`==`/`!=` 仍内建，不查协议表。证据：typeck `crates/ql-typeck/tests/operator_protocol.rs`（26 条 = M4.2a 14 + M4.2b 12）、可执行例 `ramdon_tests/executable_examples/146_sync_comparison_operators_struct.ql` 与 `147_sync_comparison_operators_chain.ql`（均 exit 42）、项目模式 `crates/ql-cli/tests/project_run_operator_protocol.rs` 的 `project_check_then_run_resolves_imported_operator_methods`（`.qi` 与 bridge 同一 fixture 双跑）。MIR/IR 金样零改动：协议调用仍降成普通 `Rvalue::Call`。设计口径见 `docs/design/operator-overloading.md` §2.6。
- `for` 循环消费语义（**2026-12-07 实测**，M6c2a）：`for` 遍历定长数组 / 同构 tuple 且元素类型拥有析构时，循环在入口接管整个 iterable 的所有权 —— 每轮把元素交给 item 并由 item 负责析构，`break`/`return` 时由新增 `CleanupKind::DropRemaining` 只析构尚未消费的后缀（数组用 loop header 的运行时 index，无需 per-element 标志；tuple 静态展开）。旧行为对 2 个 `Leaf` 元素析构 4 次（probe c1/c3/c8/c12/c13/c22 = `1020102`），修复后 = `102`；c10 = `10203`、c14 = `1020304`、c18 = `304`（rvalue 临时值已清理）、c9 = `3040102`、c25 = `102`。循环体内写 iterable、循环后再用 / 再 `for` 现在被拒绝（c23/c11/c15/c1b，诊断带 span，例如 `local items cannot be modified while it is being iterated by a or loop that takes ownership of it`）。证据：`crates/ql-mir/tests/drop_lowering.rs`（4 条新断言）、`crates/ql-borrowck/src/analyze.rs`、可执行示例 `ramdon_tests/executable_examples/151_sync_for_loop_consumes_owning_iterable.ql`（exit 42）。**仍不支持**：异构 tuple、`for x in self.field` 等投影 iterable 仍走 copy 路径（双重析构保留；M6b2 只覆盖静态字段/下标搬出，迭代器投影待 M6c2b）、`Vec` 尚不可迭代。


跨包后端仍保守。**订正（2026-12-03）**：依赖包 `extend <builtin>` 的方法**按裸名**导入后直接调用或当值用，已可用（`use dep.String.{size}` 后 `size(text)` 与 `apply(size, text)` 都 exit 42，证据 `crates/ql-cli/tests/project_run_dependency_builtin_method_values.rs`）——bridge 现在会为裸名补一个自由函数转发到同一个 `__ql_bridge_method_...` 导出。**订正（2026-12-07）**：上面列的「仍未接通」三项已补齐（`ql run` 实测 exit 42）：普通导入的**泛型函数**当值（`use std.option.is_none` 后 `check(is_none, Option.None)` 与 `let f: (Option[Int]) -> Bool = is_none` 都跑通）、依赖包里**泛型 `struct`/`enum` 的关联函数**按裸名导入（`use dep.Box2.make` / `use dep.Res.ok` 后直接 `make(..)` / `ok(..)`）与限定名调用（`Res.ok(..)`），以及带实例化参数的跨包泛型类型（`Res[Int, String]`、`Box2[Box2[T]]`）。根因与修法：泛型函数值在值位置没有调用点，bridge 改为从**期望函数签名**（实参位置或标注的 `let`）反推实例化，再渲染该实例化的特化转发器并把标识符出现处改写到它；关联函数没有可别名的一般性地址，bridge 改为按导入的裸名渲染一个**泛型自由函数**转发到守卫式镜像的 `impl[T]` 块，泛型 `enum` 的 `impl` 镜像此前根本不存在（所以 `Res.ok` 报 `unknown variant`）。证据：`crates/ql-cli/tests/project_run_dependency_generic_function_values.rs`（3 条）、`crates/ql-cli/tests/project_run_dependency_generic_type_values.rs`（4 条）。仍未接通：**无期望签名**的裸值绑定（`let f = is_none` 不写类型注解仍报 `dep.is_none has no declaration in this module`）、**裸变体构造器**（`use dep.Wrap.Boxed` 后 `Boxed(1)` 仍报 `dep.Wrap.Boxed has no declaration in this module`）、**部分实例化的泛型 `impl`**（`impl[E] Res[Int, E]` 上的 `Res.from_int` 仍报 `unknown variant`）、以及纯单文件入口（无依赖桥）里的上述用法。

`ql test stdlib` 当前 **30 passed / 0 failed**（**2026-12-07 实测**；S4.3 为 28、S5.3a 加 `std.mmio` smoke 后 29、`std.env` smoke 后 30，自 2026-12-06 起链接阶段自动定位/构建并链入 `libql_runtime.a`（`QLANG_RUNTIME_STATICLIB` 可覆盖），不需要 `--link-input`（该参数仍用于额外用户库与无源码发行包）；此前纯 `ql test stdlib` 会在这四个 smoke 的链接期失败）；基线（S3 末）是 20 passed / 0 failed（**2026-12-06 实测**：清掉 `stdlib/packages/*/target` 与 `*.ql-build.lock` 后跑 `ql.exe test stdlib`，输出 `test result: ok. 20 passed; 0 failed`，exit 0）。**订正（2026-12-02）**：本句旧版写“当时工作树另有会话在改 `stdlib/packages/io`，同一条命令 exit 1……那次改动是一次未落地的 `impl Drop for File` 尝试，已被还原”——**这句现在不成立**：`impl Drop for File` 已随 `c35b615c` 落地。**2026-12-05 订正**：`std.io` 现在只有 `File` 一个类型——唯一所有者，文件动作是 `&self` 方法，`close` 是 `move self`，record 由 `impl Drop` 释放；`FileHandle`（可复制视图）、`File.view`、`close_handle` 已在 2026-12-05 的 `&self` 收口里删除，不再有“拥有者 + 可复制视图”两个类型。13 passed 是在这个单类型面上测的。**2026-12-06 复测（W2 phase2）**：`ql test stdlib` → `test result: ok. 20 passed; 0 failed`（exit 0），`ql check stdlib` exit 0；20 对应当时 20 个 target。上面 13 的句子保留为 2026-12-03 的历史记录。
失败已修（2026-11-29）。此前报的是链接期缺 bridge 符号（`undefined reference to __ql_bridge_std_core_implies_bool` 等），但真因是**静态库链接顺序**（消费者要排在被依赖库之前，GNU ld 单遍顺序扫描），不是符号缺失——bridge 符号本身一直生成完整。

按单包目录入口 `ql test stdlib/packages/core` 会跑整个 workspace，结果 1 passed / 10 failed（2026-12-01 实测；成员扩到 11 个 target 后从 5 failed 涨到 10）。两种入口结果不同，以 workspace 根入口为准。真因是该入口把依赖包 smoke 一起跑，而 `std.option` / `std.result` 的泛型参数字类型、`std.array` 的 `__ql_bridge_local_*` 导入值后端还不支持。

## LSP 与编辑器

`qlsp` 已在 `initialize` 一次声明全部能力。证据：`crates/ql-lsp/src/backend/capabilities.rs:15`。

`serverInfo` 是 `name: qlsp`、`version` 取 `CARGO_PKG_VERSION`。

- `textDocumentSync`：openClose + FULL。
- 跳转类：`definition`、`declaration`、`typeDefinition`、`implementation`、`references`。
- 文档内导航：`documentHighlight`、`foldingRange`、`selectionRange`、`documentSymbol`。
- 工作区符号：`workspaceSymbol`、`callHierarchy`。
- `hover`。
- `completion`：触发字符 `.` `:` `"` `/` `@` `<`，支持 resolve。
- `signatureHelp`：触发 `(` `,` `<`，支持 retrigger。
- `codeAction`：quickfix 与 source.organizeImports，支持 resolve。
- `codeLens`：支持 resolve。
- `documentLink`：不支持 resolve。
- 格式化：`documentFormatting`、`documentRangeFormatting`。`documentOnTypeFormatting` 首触发 `\n`，后续 `}` `;` `,`。
- `semanticTokens`：full 与 range 两种。
- `inlayHint`。
- `rename`：带 `prepareProvider`。
- `experimental`：暴露 `typeHierarchyProvider`。

`diagnostics` 走 `publishDiagnostics`。证据：`crates/ql-lsp/src/backend.rs`。

当前 buffer 的诊断优先。只有磁盘源码干净时才发 package preflight 诊断。证据：`crates/ql-lsp/src/backend/diagnostics.rs`。

`documentLink` 把已解析的 dependency import 链到对应 `.qi` 文件。

`workspace/symbol` 走 request-scoped 索引。包级预检失败时回退到索引源码符号。

编辑请求共享同一份 workspace request context。它统一 package analysis、open document overlay 与当前文档 analysis。证据：`crates/ql-lsp/src/backend/request_context.rs`。

LSP 回归在 `crates/ql-lsp/tests/`。真实 stdlib 请求按 family 拆在 `tests/stdlib_real_requests/`。

family 文件：`completion.rs`、`code_action.rs`、`code_lens.rs`、`document_link.rs`、`hierarchy.rs`、`implementation.rs`、`rename.rs`、`rich.rs`、`structure.rs`、`workspace_symbol.rs`、`support.rs`。

VSCode 插件是 thin client，不自带 `qlsp`。证据：`editors/vscode/qlang/package.json`。

插件按 `qlang.server.path` 找版本匹配的 `qlsp`，未配置时依次找 `target/debug/qlsp`、`target/release/qlsp`、PATH。

## 自举相关缺口

语言目标是自举。下面这些是当前写不出编译器所缺的能力，状态与顺序见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap)。

- 裸指针已可用：`*const T` / `*mut T` 类型、`&x` 取地址、`*p` 解引用、`none` 空值与指针 `==` / `!=` 比较（含与 `none` 比较）。解引用与取地址都要求 `unsafe {}`，块外分别报 `dereferencing a raw pointer requires an `unsafe` block` 与 `taking the address of a value requires an `unsafe` block`。证据：`crates/ql-ast/src/expr.rs:135-143` 的 `UnaryOp` 七个变体、`crates/ql-parser/src/parser/expr.rs:238` 与 `:250` 的一元产生式、`crates/ql-typeck/src/typing.rs:1235` 的 `require_unsafe_context`、`crates/ql-codegen-llvm/src/abi.rs:68` 与 `:186` 的 `Ty::Pointer` 映射。写穿 `*p = v`、指针加减整数（按元素大小偏移）、指针相减（得元素个数）、指针有序比较也都已实现，并同样要求 `unsafe {}`：块外分别报 `writing through a raw pointer requires an `unsafe` block`、`raw pointer arithmetic requires an `unsafe` block`、`comparing raw pointers requires an `unsafe` block`。`&x` 现在指向绑定自身的槽位而不是当时值的副本，所以 `unsafe { *(&value) = 40 }` 之后读 `value` 能看到 40。`&x` 的 const 性与绑定一致：`var` 绑定产出 `*mut T`，`let` 绑定与参数产出 `*const T`，所以 `var value: Int = 1` 之后 `let p: *mut Int = unsafe { &value }` 通过，把 `var` 换成 `let` 则报 `local binding value has type mismatch: expected `*mut Int`, found `*const Int``。指针之间可以 `as` 互转（`*mut T as *mut U`、`*mut U8 as *mut Int`，只换 pointee 不换地址），指针也可以 `as` 成整数读出地址（`*mut Int as Int`，渲染成 `ptrtoint`）；反向的整数转指针仍被拒绝。回归：`ramdon_tests/executable_examples/64_sync_raw_pointer_address_and_deref.ql`（退出码 66）、`65_sync_raw_pointer_none_null_values.ql`（退出码 42）、`66_sync_raw_pointer_write_through_and_arithmetic.ql`（退出码 42）、`67_sync_raw_pointer_binding_address_identity.ql`（退出码 42）、`70_sync_raw_pointer_retype_and_address_casts.ql`（退出码 42）、`tests/codegen/pass/raw_pointers.ll`、`tests/codegen/pass/pointer_write_through_and_arithmetic.ll`、`tests/codegen/pass/pointer_casts.ll`。`&place.field`、`&place[index]`、`&tuple[i]`（含嵌套如 `&outer.inner.value`）也已可用（**实测于 2026-12-03**，HEAD `4369d0bf` 之后）：只要投影的**基**是可借用的绑定（局部、参数、`self`），取地址就把该投影算成 place 并直接产出指向成员/元素槽位的 `getelementptr`，不再把当时的值拷进新 `alloca`，所以写穿指针之后从基绑定读回来能看到写入。指针的 const 性仍随**基绑定**：`var` 基产出 `*mut T`（`&mut` 语法不存在，`&` 本身就是它），`let` 基与参数产出 `*const T`；`*mut T` 可赋值给 `*const T` 的注解，所以 `var holder` 上的 `let p: *const Int = unsafe { &holder.value }` 通过。元组的动态下标 `&pair[index]`（非字面量 index）仍拒绝，因为元组只按位置投影；`&(41 + 1)`、`&call()`、`&build()[0]` 这类没有槽位的值也仍报 `cannot take the address of this expression; only local bindings, and fields or elements projected from them, can be borrowed into a raw pointer`。证据：`crates/ql-typeck/src/typing.rs` 的 `address_of_place` / `address_of_index_place` / `address_of_base`、`crates/ql-codegen-llvm/src/renderer.rs` 的 `UnaryOp::AddressOf` 与 `render_place_pointer`。回归：`ramdon_tests/executable_examples/90_sync_address_of_field_and_element.ql`（退出码 42）、`tests/codegen/pass/pointer_address_of_field.ll`（同一份黄金里钉住 `&holder.value`、`&values[index]`、`&outer.inner.value` 三条 `getelementptr`）、`crates/ql-typeck/tests/typing.rs` 的 6 个新回归。**运行期下标的越界检查已做**（2026-12-05 实测）：定长数组用运行时下标取值时，`getelementptr` 之前先 `icmp ult <index>, <len>`，越界跳到一个 `call void @llvm.trap; unreachable` 块，进程以 `0xC000001D` 终止，不再读到数组外的内存（此前 `values[index]` 越界会读出一段垃圾并正常返回）；带检查的 `getelementptr` 去掉了 `inbounds`，常量下标的 IR 一字未变（越界仍由类型检查报 `out of bounds`）。证据：`crates/ql-cli/tests/array_index_bounds_trap.rs`、`tests/codegen/pass/array_index_bounds_check.ll`。尚未实现：`*` 偏移的越界检查、无符号与符号偏移的区分、整数转指针、`&*pointer`（解引用后的重借用仍按非 place 拒绝）。`*mut T` 可赋值给 `*const T`，反向不行（`*const` 赋给 `*mut` 报 `expected `*mut Int`, found `*const Int``）。
- 无内置堆容器：`Vec[T]` 已作为 `std.array` 库模式落地（`impl[T] Vec[T]` 的 10 个方法：`new`、`&self` 的 `len`/`capacity`/`is_empty`/`get`、`var self` 的 `set`/`push`/`pop`/`clear`、`move self` 的 `free`；`realloc` / `free` 走 `extern "c"`，`vec_alloc` / `vec_release` 两个非泛型入口仍在；回归 `ramdon_tests/executable_examples/69_sync_growable_vec_with_heap_allocation.ql` 退出码 142、`tests/codegen/pass/vec_grow_container.ll`）。`malloc` 仍只在 codegen 内联 runtime 里出现（`crates/ql-codegen-llvm/src/emitter.rs` 的 `render_runtime_heap_declarations`），用户代码也可 `extern "c"` 声明；仍缺语言层 `Box` 这类容器与语言级 `alloc` / `dealloc`。库层已有一份可用实现：`std.memory`（**19 个 `pub fn`**，`alloc_bytes` / `alloc_zeroed_bytes` / `realloc_bytes` / `release_bytes` 薄封装 C 的 `malloc` / `calloc` / `realloc` / `free`，`Box[T]` 与 `Block` 两个 `pub struct`，`Box[T]` 2026-12-07 起带显式所有权契约：`box_get` 只借 `*mut T`、`box_set` 覆盖前析构旧值、`box_take` 搬出所有权、`box_free` 析构一次后释放；元素大小由语言的 `sizeof` 内建给出，**实测于 2026-12-04**：`sizeof(Int)` = 8、`sizeof(Pair)` = 16；旧的见证指针 `type_size[T](witness: *mut T)` 已删除，`alloc` / `alloc_zeroed` 也随之去掉 `witness` 参数，`alloc(4)` 即 4 个元素）——它不改变语言能力，见 `docs/design/standard-library.md` §7。
- `String` 是只读视图：LLVM 表示 `{ ptr, i64 }`、16 字节（`crates/ql-codegen-llvm/src/abi.rs:22`、`:26`）。`s[i]` **已可读**（2026-12-05 实测）：取的是第 `i` 个**字节**、类型为 `Int`（0..=255）。下标必须是 `Int`，负字面量在编译期报 ``string index `-1` is negative``，正数不设编译期上界（长度到运行期才知道），**越过运行期长度的下标已做检查**（2026-12-05 实测）：每次取字节前先 `icmp ult <index>, <len>`，越界跳进 `call void @llvm.trap; unreachable` 块、进程以 `0xC000001D`（`-1073741795`）终止，常量下标同样检查，带检查的 `getelementptr` 去掉 `inbounds`；写穿 `s[0] = 97` 仍报 `assignment through indexing is not supported yet`。`for byte in text` 也已在语言层可用（**实测于 2026-12-05**：`"abc"[1]` 得 98、`for byte in "abc"` 累加得 294），按字节逐个产出、循环次数取运行期长度；`for value in 0` 这类不可迭代的值报 `cannot iterate over a value of type `Int``。`a + b` 已可用（**2026-12-07 实测**，M4.1：编译器内建 lowering，结果是一块新堆内存，见上一条），不再报 `binary operator + expects numeric operands`。**`s.len()` 仍不是 `String` 自身的方法**：包内把方法导入（`use std.string.String.{len}`）后 `text.len()` 可用并运行（`stdlib/packages/io`、`out`、`in` 都在用）；**单文件**编译同一份源码报 `unknown member `len` on type `String``，因为单文件入口没有依赖桥；**用户自己写的 `extend String` 体里调 `self.len()` 不论是否导入都报 `unknown member `len``**（`target/lead11/p4`）。所以字符串操作仍主要走库：`std.string`（**10 个自由函数 + 50 个 `extend String` 方法**，另有 `StringView` 与 lex 原语 `find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim*` 等，task-220，**实测于 2026-12-07**：`stdlib/packages/string/src/lib.ql` 1349 行）按**字节**工作，不按字符；`s[i]` 落地后 `byte_at` 这类逐字节 helper 只剩可读性用途。lexer 扫描回归：`ramdon_tests/executable_examples/168_string_lexer_scan/`（239 行 `src/main.ql`）与 `stdlib/packages/string/tests/string_view.ql`。证据：`crates/ql-cli/tests/string_index_bounds_trap.rs`、`tests/codegen/pass/string_index_bounds_check.ll`（运行期下标、常量下标、`for` 循环三种 IR 钉住）、`ramdon_tests/executable_examples/103_sync_string_index_bounds_trap.ql`（trap 退出码 `-1073741795`，2026-12-05 实测）。见 `docs/design/standard-library.md` §7。
- 字面量缺 `char` 与字节串：`'a'` 报 `unexpected character`；`b"abc"` 报 `unresolved value b`。字符串字面量已支持 C 风格转义：`\n` `\t` `\r` `\\` `\"` `\0` 与 ASCII 范围的 `\xNN`（**实测于 2026-12-06**），`"a\nb"` 解码为 3 字节 `0x61 0x0A 0x62` 而不是 4 字节；未知、不完整或越界的转义在词法阶段带确切 span 报错，`ql fmt` 会把控制字节转义回可往返的源码。
- `as` 转换与窄整数字面量已实现：整型之间互转，`let n: U8 = 200`、`let n: USize = 8` 直接落地并按范围检查。指针之间互转（`*mut T as *mut U`）与指针转整数（`*mut Int as Int`）也在 `as` 里，前者只换 pointee 不换地址，后者渲染成 `ptrtoint`；整数转指针仍被拒绝。`Bool`、`Char`、`String`、struct、enum 与泛型一律显式拒绝。证据：`crates/ql-typeck/src/typing.rs` 的 `fn check_cast` 与 `fn cast_is_pointer_cast`、`crates/ql-typeck/src/types.rs:839` 的 `integer_value_fits`、`crates/ql-codegen-llvm/src/naming.rs:451` 的 `integer_cast_opcode`、`crates/ql-codegen-llvm/src/renderer.rs` 的 `fn render_pointer_cast`。
- 整数常量：十六进制、二进制、八进制、下划线写法已归一化成十进制再进 LLVM IR，`0xFF`/`0b1010`/`0o17`/`1_000` 均可 `--emit exe` 并运行。证据：`crates/ql-codegen-llvm/src/literals.rs`。
- 位运算已实现：`& | ^ << >> ~` 在**全部 12 种整数类型**（`Int`、`UInt`、`I8`–`I64`、`ISize`、`U8`–`U64`、`USize`）上端到端可用，优先级与 Rust 一致；实测于 2026-12-03，旧文档里"只在 `Int` 上可用"的说法已过期。规则：两个操作数必须是**同一种**整数类型（不做隐式加宽），结果类型就是该类型（不再固定成 `Int`），`~` 保持操作数类型；移位量可以是该类型的字面量，但显式写出的移位量也必须是同一种类型，否则报 ``shift operator `>>` expects two operands of the same integer type, found `UInt` and `Int```，两整数类型不同报 ``bitwise operator `&` expects two operands of the same integer type, found `Int` and `UInt```，非整数操作数仍是旧文案 ``bitwise operator `&` expects `Int` operands, found `String` and `Int```。移位量的运行期检查用**值自身**的位宽与符号性（`Int` / `UInt` / `I64` / `U64` / `ISize` / `USize` 是 64 位，`I32` / `U32` 32 位，`I16` / `U16` 16 位，`I8` / `U8` 8 位），越界走 `llvm.trap`；常量移位量在编译期就按同一宽度报 ``shift amount `8` is out of range for `U8```。右移的指令按符号性选：有符号用 `ashr`，无符号用 `lshr`，所以 `252 as UInt >> 1` 是 126，而 `0 - 4 >> 1` 是 `0 - 2`。证据：`crates/ql-typeck/src/typing.rs` 的 `bitwise_value_ty` / `bitwise_operand_ty` / `check_bitwise_right_operand`、`crates/ql-codegen-llvm/src/naming.rs:82-92` 的 `bitwise_opcode`、`crates/ql-codegen-llvm/src/renderer.rs` 的 `render_binary` 与 `render_shift_amount_check`。回归：`ramdon_tests/executable_examples/62_sync_bitwise_and_shift_expressions.ql`（退出码 24）、`87_sync_unsigned_and_narrow_bitwise.ql`（退出码 42）、`tests/codegen/pass/bitwise_operators.ll`、`tests/codegen/pass/bitwise_unsigned_widths.ll`（同一条黄金里同时钉住 `lshr` 与 `ashr`）、`crates/ql-typeck/tests/typing.rs` 的 6 个新回归。尚未实现：不同整数类型之间的隐式加宽（要显式 `as`）。`std.hashmap.hash_int` 已一并改写（实测于 2026-12-03）：`shift_right_logical` 从掩符号位 + 算术右移 + 补位的 20 行换成 `as UInt` → `>>` → `as Int` 四行，`hash_int` 在十个 key 上与旧实现逐位相同，`hash_int(-1) != hash_int(0)` 仍成立，`ql test stdlib` 仍 13 passed。
- 集合以定长为主：数组类型只有 `{ element, len }`（`crates/ql-typeck/src/types.rs:17-20`）；数组字面量不能拼接；`a.len()` 在数组上报 `unknown member `len` on type `[Int; 3]`（`extend [Int; 3]` 可自行补方法，泛型接收者还不能生成代码）。`std.array` 现有 22 个 `pub fn`：10 个定长 helper（`len` / `is_empty` / `at` / `contains` / `index_of` / `count` / `any` / `all` / `reverse` / `sort`）加 `Vec[T]` 的 10 个方法与 `vec_alloc` / `vec_release`，可增长容器只到库级模式，没有语言内置容器类型。
- 范围模式只收半开整数字面量边界（`0..10`，即 `[0, 10)`；`0..=10`、负数边界、绑定范围仍不支持）且仅分支顶层可用。
- 泛型 struct 部分可用：`let b: Box2[Int] = Box2 { value: 42 }` 这类上下文推断字面量能 build；显式 `Box2[Int] { value: 42 }` 仍报 ``expected `;` or end of block``；泛型函数体直接 lower 仍被后端拒绝。
- 无文件与进程 I/O 的 native 实现：`ql-runtime` 只有能力枚举与 hook 契约。文件 I/O 的库层实现已落地 —— `std.io`（**15 个自由 `pub fn` + 16 个方法，合计 31 个 `pub fn`**、1172 行；S4.5 起 `File.read` / `write` 单次 ≥64 KiB 经 `std.task.spawn_blocking` 池化；实测于 2026-12-07：`File` 是带 `impl Drop`、不可复制的**唯一**类型，`open` 回一个 `File`，`is_open` / `read` / `write` / `seek` / `size` 是它的 `&self` 方法、`close` 是 `move self` 方法；`FileHandle` 与 `File.view` 已随 `&self` 落地删除，旧值 20 = 12 自由 + 8 方法是 2026-12-02 之前、两个类型并存的面）用 `extern "c"` 封 C 的 `stdio`：`open` / `close_file` / `write_file` / `read_file` / `exists` / `remove_file` / `rename_file` / `create_dir` / `remove_dir` / `join_path` / `free_string`（**订正于 2026-12-01：旧清单里的 `append_file` / `read_all` / `create_file` / `file_size` 在 HEAD 里不存在，`Select-String` 0 命中；`read_file` 返回的是新分配的 `Result[String, IoError]`**），依赖 `_wfopen` / `fread` / `fwrite` / `fclose` / `_fseeki64` / `_ftelli64` / `_wrename` / `_wremove` / `_wmkdir` / `_wrmdir` / `_waccess` / `MultiByteToWideChar` 与 `malloc` / `free`；`Int` 约定是 `-1` 失败、写入类返回写入字节数。**四个"没有返回值可说"的动作已改成 `Result[Void, IoError]`**（`remove_file` / `rename_file` / `create_dir` / `remove_dir`，2026-12-05 实测：`Result[Void, E]` 的 `Ok(())`、`?` 与 `match` 两个分支都可用，`examples/record-report` 与 `examples/stdlib-pipeline` 的调用点已跟着改），`close_file` 仍返回关闭状态（那是有意义的整数；`close_handle` 随 `FileHandle` 一起删了，实测于 2026-12-05）。**`std.io` 的 `File` 带 `impl Drop`（`c35b615c`，2026-12-02）：忘 `close` 也会在作用域出口 `fclose`**；进程 I/O 仍无。见 `docs/design/standard-library.md` §7。
- 闭包已实现；或模式、元组模式与范围模式已于 2026-12-07 支持（见上方 pattern 一节）。闭包用 `(x: Int) => x`；`|x: Int| x` 不是 Qlang 写法，报 `unexpected |; only || is currently supported`。**2026-12-07 更新**：同函数内捕获不可变绑定或**函数参数**并可被直接调用/立即调用的闭包已可用（`((x: Int) => x + n)(37)` = 42）；捕获闭包逃逸（作实参、返回、进数组/结构体后再调用、循环切换）与 `move`/可变捕获给明确编译错误，不再出现 `call null` 崩溃；无捕获闭包与函数指针的 ABI 不变。**P2a/P2a.1（实测于 2026-12-07）**：`Ty::Callable` 的 LLVM 表示从 8B 裸指针改为 16B `{ ptr code, ptr env }`，捕获 env 由 libc `malloc` / `free` 管理、值 affine（move 清 drop flag、作用域出口 `free(env)`，无捕获时 `free(null)`）；调用约定统一 env-first `code(env, args...)`。`extern "c"` 声明的函数类型形参保持 8B 裸函数指针，编译期常量 code 生成 C 约定适配器；非捕获 callable 转 C 函数指针经模块级 `{ ptr, ptr }` 槽位 + `internal` trampoline（env 非 null 走 `llvm.trap()`）。跨包 bridge 声明仍是 QL 16B ABI。证据：`fixtures/codegen/pass/callable_c_fn_pointer_boundary.{ql,ll}`、`crates/ql-cli/tests/codegen_affine_closure_diagnostics.rs`；设计口径 [`callable-representation.md`](/design/callable-representation)。
- 无元组字段访问：`p.0` 报 `expected expression`。
- `loop` 只是语句：`let x = loop { break 1 }` 报 `expected expression`。
- 无 prelude：`Result`/`Option` 必须 `use std.result.{Result}` 导入，否则报 `unresolved type Result`。导入之后可以作函数返回类型并在调用点 lower——但**只在包内**（包路径 `ql run <dir>`，2026-12-01 实测）：同样的源**单文件**编译（`ql build lowered.ql --emit exe`）仍报 ``LLVM IR backend foundation does not support return type `std.option.Option[Int]` yet``，因为单文件入口没有依赖桥。**`?` 的真传播已由 task-23 实现**（2026-12-01，`2d711e9a`：`TerminatorKind::Question` 走同一套 `emit_scope_exit`，错误路径与 `return` 同序）。**订正（2026-12-02 实测，HEAD `79853edb`）**：本节旧版写“但**跨包的 `std.result.Result`/`std.option.Option` 上仍报** ``the `?` operator expects a `Result` or `Option` value``（task-49…）”——**这句已不成立**。`e2da03a8`（在 `?` 上认出导入的不可失败枚举来源）与 `79853edb`（`ql check` 与 `ql build` 分析同一份带依赖声明的源）之后：两包工程里消费者写 `let halved: Int = half(value)?`（依赖侧 `pub fn half(...) -> std.result.Result[Int, Int]`）→ `ql run` exit 3、`ql check app` exit 0；单文件（无依赖桥）里 `fn passthrough(...) -> Result[Int,Int] { let halved: Int = halve(value)? return Result.Ok(halved) }` 也是 `ok`（`crates/ql-cli/tests/selfhosting_surface.rs` 11 passed）；`crates/ql-cli/tests/project_check_dependency_question_mark.rs` 3 passed、`crates/ql-cli/tests/project_run_dependency_question_mark_destructor.rs` 1 passed（exit 42）也覆盖这条。**仍然成立的两条**：`?` 用在本地的**非 `Result`/`Option`** 枚举上照旧报错——`enum Step { Go(Int), Stop(Int) }` 上 `let next: Int = mark(value)?` 报 ``the `?` operator expects a `Result` or `Option` value, found `Step``（`target/doc-io/probe/q-localenum`，`ql check` exit 1）；导入路径不是 `std.result.Result`/`std.option.Option` 时 `ql run` 仍拒（`target/doc-io/probe/q-imported-plain`：依赖包导出自己的 `enum Step`，消费者 `mark(value)?` 在 `ql run` 报同一条诊断、exit 1；该工程的 `ql check` 通过，因为包检查走的是带依赖声明的分析，落码时才拒）。语义上 `?` 求值为**载荷**（`Result[T,E]` → `T`），所以 `return g(x)?` 在 `-> Result[..]` 的函数里是类型错误，正确写法是 `let v: T = g(x)?` 再 `return Result.Ok(v)`（`docs/design/syntax.md`）。

## 未支持

- 跨包值 lowering：把**依赖包 `extend <builtin>` 的方法**当值用（`apply(len, 41)` 里的 `len` 来自 `use std.string.String.{len}`）**已可用**（2026-12-03）：bridge 除了 `extend String { pub fn len(self) }` 那个成员转发表，还会按消费者导入的**裸名**渲染一个自由函数 `fn len(bridge_receiver: String) -> Int` 转发到同一个 `__ql_bridge_method_...` 导出；`var self` 先 `var receiver_place` 再 `unsafe { &receiver_place }`，`move self` 按值传；消费者自己声明了同名顶层定义时不再渲染（本地定义优先）。证据 `crates/ql-cli/tests/project_run_dependency_builtin_method_values.rs`（4 条，含别名导入与本地同名）。**订正（2026-12-07）**：这两项均已可用（`ql run` 实测 exit 42）：普通导入的**泛型自由函数**当值（`use std.option.is_none` 后 `check(is_none, Option.None)`、`let f: (Option[Int]) -> Bool = is_none`）由 bridge 按期望函数签名特化后转发；依赖包里按裸名导入的**泛型关联函数 / 类型构造**（`use dep.Res.ok` 后 `ok(..)`、`use dep.Box2.make` 后 `make(..)` 与限定名 `Res.ok(..)`）由泛型自由函数转发到镜像的 `impl[T]` 块。证据：`crates/ql-cli/tests/project_run_dependency_generic_function_values.rs`、`crates/ql-cli/tests/project_run_dependency_generic_type_values.rs`。仍未接通：无类型注解的裸值绑定、`use dep.Wrap.Boxed` 这类**裸变体构造器**（仍 `has no declaration in this module`）、部分实例化的泛型 `impl`。**`use std.string.String` 这种裸导入内建类型现在已可用**（**2026-12-04 实测**，`4ab3cf5a`）：导入一个名字时，如果该名字在模块作用域已经解析到内建类型，resolver 只绑定值命名空间、保留内建类型绑定，所以依赖包里 `use std.string.String` + `pub fn first_byte(text: String) -> Option[Int]` 的签名不再被读成依赖的名义类型 `std.string.String`（此前后端报 `does not support receiver parameter type `std.string.String``）；回归 `crates/ql-cli/tests/project_run_dependency_builtin_type_import.rs`。诊断现在带上物品名：`` ... imported value lowering yet: `std.result.ok` has no declaration in this module ``，见 `crates/ql-codegen-llvm/src/emitter.rs:7133`。普通导入调用与 module-qualified / 分组导入（`array.at(...)`、`use std.option.{Option}`）已可用，证据 `crates/ql-cli/tests/project_run_dependency_group_imports.rs`。**行号订正于 2026-12-04**：`does not support imported value lowering yet` 的消息点即上面所引的 `:7133`（更早的 `:7065`／`:7057` 都已移动；`:6648` 是另一条 opaque-expression 诊断）。**订正于 2026-12-07**：文件已从 `crates/ql-codegen-llvm/src/emitter.rs` 拆成 `crates/ql-codegen-llvm/src/emitter/mod.rs`，该分支现位于 `crates/ql-codegen-llvm/src/emitter/mod.rs` 的 `infer_operand_type`（`Constant::Import` 分支），跨包泛型函数值不再落到它；剩余触发点是未标注绑定与裸变体构造器。
- 泛型函数当值用：泛型函数没有可取的地址，只有调用点能说明要哪一份实例化。见 `crates/ql-codegen-llvm/src/emitter.rs` 的 `build_signature`（非入口函数）与 `infer_function_value_type`。
- 指针不自动解引用：`unsafe { (*pointer).field }` 可用，但 `pointer.field` 报 `unknown member `count` on type `*mut State``（2026-12-04 实测，`target/lead11/p6`：读与写 `state.count = ...` 两处都报），所以每个「裸指针指向的 struct」的字段读写都要写成 `unsafe { (*pointer).field }` / `unsafe { (*pointer).field = value; }` —— `unsafe { (*x) }.f` 不成立，必须是一个表达式（2026-12-05 实测）。`std.hashmap` 曾为此写 21 行 `state_read` / `state_write`，`std.memory` 曾为此写 `block_address` / `block_size`，两组都已删掉并内联（`refactor(stdlib-hashmap)` / `refactor(stdlib-memory)`）。修法是成员查找前把 `Ty::Pointer { pointee }` 透明化一次（与 `transparent_receiver_ty` 同形，约 10 行），但 `p.x = 1` 的写入语义要一并定清楚，风险高于收益，暂不列为待办。
- 完整 trait solver：目前只有直接 trait method 调用。
- effect system：语言层没有 effect 类型。
- 并行调度：异步在程序内联按同步顺序执行。
- registry 与 publish：没有包仓库，也没有版本发布流程。
- 版本求解：lockfile 只冻结已选依赖与 target，不做版本选择。证据：`stdlib/qlang.lock`。
- release 分发：仓库内没有发布流水线。
- VSCode Marketplace 分发：插件只从本地构建产物加载。
- 完整 rename / refactor / references 索引：只覆盖单次请求范围。
- CI：仓库无 `.github/`。
- 基准测试：仓库无 `benchmarks/`。

## 主要缺口

- dependency-aware backend：跨包值 lowering 已接通泛型函数值（按期望签名特化）与泛型 `struct`/`enum` 的关联函数（限定名与裸名导入），仍缺裸变体构造器、无类型注解的裸值绑定、部分实例化的泛型 `impl`。已做到 public 常量、函数、`extern "c"`、类型与方法桥接。
- stdlib 测试：21 个包的 smoke 全部通过（**2026-12-07 实测**：`ql test stdlib` → **30 passed / 0 failed**，链接阶段自动补运行时静态库；S4.3 是 28、S5.3a 加 `std.mmio` 后 29、`std.env` 后 30）。此前失败的真因是静态库链接顺序，不是符号缺失。历史：2026-12-03 时点 13 passed（13 个 smoke）；2026-12-06 W2 phase2 时点 20 passed。
- generic backend：已做到泛型函数按调用点实例化（含泛型体内延迟实例化与泛型 `impl`/`extend` 方法体），长度泛型实例化与长度参数折叠（W2，2026-12-06）；单包内 `[T; N]` 的函数、`impl`/`extend` 方法、`return N`/`[v; N]`/`N - 1` 都已按长度单体化，跨包 `.qi` 的长度泛型函数也可用。仍缺：跨包数组 `extend` 方法（C ABI 桥无法为未知长度生成 wrapper，现为明确 `unknown member` 诊断）、**无期望签名/单文件入口的**泛型函数值、长度表达式语法（`[Int; 3 + 1]`）；跨包泛型函数值（有期望签名时）与泛型 `struct`/`enum` 关联函数已于 2026-12-07 接通。
- runtime：缺并行调度（M:N；S4.4 的评估结论为不实施，见 `docs/design/concurrency-mn.md`）与 Linux/bare 的 I/O reactor。已做到 `ql-runtime` 独立 staticlib（链接阶段按能力自动补齐，`--link-input` 可显式覆盖）、ABI v1.3 的 fiber/通道/原子/受控阻塞 worker（S4.0，2026-12-06）、ABI v1.4 的 Windows IOCP 异步文件 I/O（S4.3，2026-12-07；其它平台同步退化，capability `fiber-io`）、ABI v1.5 的 6 个 MMIO 符号（S5.3a，2026-12-07；hosted/bare 共用，capability `mmio`）与 ABI v1.6 的 worker 池大 IO 读（S4.3 收尾，`AsyncFile` 读 ≥1 MiB 默认走池，56 → 58 个符号，实测于 2026-12-07），`ql runtime` 报告能力需求（含 `fiber-chan`/`fiber-atomic`/`fiber-thread`/`fiber-io`/`mmio`）；S4.5 的 `File` 大 IO 协作化不改 ABI。
- 测试基线：一条未绿。仓库根 `ql check .` 的负例扫描；此前 `-p ql-cli --test ffi` 的 2 个 dylib 用例已修。
- 负例扫描：缺分级扫描开关。已做到跳过 `fixtures/`、`ramdon_tests`、`target` 等目录，`tests/` 负例仍会报错。
- CI：缺流水线。目前只有本地 `cargo test` 与手工 CLI 验证。
- 分发：缺 release 与 Marketplace 流程。已做到插件 thin client 加版本匹配约定。
- workspace index：缺持久 index 与 cache 生命周期。已做到 request-scoped context。

## 继续阅读

- [开发计划](/roadmap/development-plan)
- [阶段总览](/roadmap/phase-progress)
- [功能清单](/roadmap/feature-list)
- [工具链设计](/architecture/toolchain)