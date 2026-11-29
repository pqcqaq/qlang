# Phase 5 C FFI 与宿主互操作地基

> 最后同步：2026-11-29。本页保留 Phase 5 的判断与时间线，只在事实写错处做最小修正。

## 目标

Phase 5 的任务是建立最小但真实可用的 C ABI 互操作闭环，让 Qlang 不只是“能生成库”，而是能被 C 宿主稳定消费，也能稳定声明和调用外部 C ABI。

核心交付：

- extern C export
- extern C import
- `ql ffi header`
- import / export / both surface projection
- build-side sidecar header
- real C-host integration harness

## 合并后的切片结论

### 1. Export surface

这一组切片把顶层 `extern "c"` 函数定义推进为真实导出能力：

- parser / formatter 支持带 body 的顶层 `extern "c"` 定义
- codegen 输出稳定导出符号
- `staticlib` / `dylib` 可承载导出 surface

### 2. Dynamic library and shared-library surface

这一组切片把 shared library 做成真实工程能力：

- `ql build --emit dylib`
- explicit exported C symbol requirements
- Windows `/EXPORT:` handling
- dynamic library black-box regressions

### 3. Header generation

这一组切片把 header 从“补充脚本”收敛成工具链一部分：

- `ql ffi header`
- export header
- import header
- combined header
- 默认输出路径和 surface-specific suffix 已稳定

### 4. Build-side header projection

这一组切片把 header 绑定到 `ql build`：

- `--header`
- `--header-surface`
- `--header-output`
- header 与 library artifact 使用同一份分析快照
- header 失败时回滚刚生成的库产物

### 5. Real host integration

这一组切片把 FFI 能力推进到真正的端到端验证：

- C static-link harness
- C dynamic-load harness
- imported-host callback harness
- Rust static-link harness（通过稳定 C ABI 直接消费 Qlang 导出）
- Rust static-link harness 也已覆盖“宿主提供 callback，Qlang 反向调用宿主符号”的最小导入路径
- Cargo-based Rust host smoke test（临时生成最小 Cargo 工程并链接 Qlang `staticlib`）
- committed `examples/ffi-rust` Cargo host sample（仓库内真实示例，`build.rs` 直接驱动
  `ql build --emit staticlib`）
- per-fixture `.header-surface` metadata

## 当前架构收益

P5 现在已经建立：

- Qlang <-> C 的最小闭环
- header 与 library artifact 的统一 truth surface
- 真实宿主集成测试，而不是只做字符串快照
- Rust 宿主现在也已有最小静态链接闭环，可直接复用现有 C ABI surface
- Rust 宿主现在不仅能调用 Qlang 导出，也能为 Qlang 的 `extern "c"` import 提供最小 callback 实现
- Rust 宿主现在还具备最小 Cargo 工作流 smoke test，不再只依赖单文件 `rustc` 调用
- 仓库内现在还有一份可直接阅读和运行的 `examples/ffi-rust`，不再只有测试时临时生成的 Cargo 工程

## 当前仍刻意保留的边界

- complex aggregate ABI
- C++ direct binding generation
- Rust-specific wrapper generation
- auto safe wrapper generation
- richer ABI diagnostics and layout validation
- 更复杂 runtime / ownership 穿边界语义

### 事实修正（2026-11-29）

P5 当时没写清三条约束：

- `ql build --header` 只支持 `dylib` 与 `staticlib`。其他 emit 直接报错，判定在
  `crates/ql-driver/src/build.rs:756` 的 `build_emit_supports_c_header`。
- header 只收 `public` 且带函数体的 `extern "c"` 定义。分类在 `crates/ql-driver/src/ffi.rs:436`。
  非 `pub` 定义报 `does not define any public exported 'extern "c"' functions with bodies`。
- receiver method 不进 header：`C header generation does not support receiver methods on {role} functions yet`
  （`crates/ql-driver/src/ffi.rs:402`）。

已知缺口：

- Windows + MinGW 下 `ql build --emit dylib` 已修。导出原先一律用 MSVC 语法 `/EXPORT:`（GNU ld 报 `cannot find /EXPORT:q_add`）；现在 `crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments` 按工具链分流，MinGW 改写 `<stem>.export.def`（`:701`）。`cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。

## 归档

本阶段原始切片稿保留在 archive 目录，需要追溯具体切片时再查看。
