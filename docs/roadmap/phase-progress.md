# 阶段总览

> 最后同步：2026-12-06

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
- 已落地 S5.3b1 裸机 MMIO + ISR 切片（2026-12-07）：`platform/bare/vectors.c` 扩到 48 项、槽 24 接 `Timer0_IRQHandler`；新增 `platform/bare/timer0.c`（CMSDK Timer0/NVIC，ISR 里 `qlrt_task_wake` + 异常返回时 PendSV 换栈）并登记进 `BARE_BOOT_SOURCES`。修复运行时 **R1**：`prepare_outgoing` 在 ISR 上下文误用 handler MSP 采样栈水位导致假"栈溢出"，改为用被打断线程的 `PSP` + 32 字节硬件帧（`switch_frame::outgoing_sp_sample`）。QEMU 6.2 `mps2-an385` 六组矩阵全过（MMIO 正 42/负 1、ISR 唤醒 0、NC1/NC2 各 2、修复前 R1 回归"exit 0 + stderr trap"），三通道断言；可复现入口 `platform/bare/qemu-matrix.ps1` 与 `crates/ql-runtime/tests/bare_qemu_matrix.rs`（`#[ignore]`，设 `QLANG_QEMU` 时真跑）。


### Phase 8

- 已落地：package/workspace manifest graph、`qlang.lock`、`.qi` interface 产物（stdlib 的 17 个 `.qi` 已提交，实测于 2026-12-06：16 个包加 `examples/starter` 各一份）。
- 已落地：`ql project` 全套子命令、`ql check --sync-interfaces`、dependency-backed build/run/test 的保守切片；跨包 `impl Drop`、依赖里 `extend` 内置类型的方法、组导入与模块限定调用、符号按模块身份限定、被测包析构转发都已打通（2026-12-01 与 2026-12-02）。
- 已落地：LSP 的 cross-file 导航，覆盖 open-doc 依赖跳转、workspace/symbol、`documentLink` 指向 `.qi`、保守 workspace rename。
- 还剩：完整 workspace index/cache 生命周期；`crates/ql-lsp/src/backend/tests.rs` 的内联用例外置（23853 行）；`.qi` 与 build cache、文档生成的复用。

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
