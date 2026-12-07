# Qlang

Qlang 是一门编译型系统语言。这个仓库是它的完整工具链实现。

仓库内容：编译器、CLI、LSP、VSCode 插件、文档站和仓库内 `stdlib`。

语言目标是自举：用 Qlang 写 Qlang 编译器。当前编译器自身仍是 Rust 实现，自举尚未完成，前置能力见 [自举路线图](docs/plans/2026-11-29-self-hosting-roadmap.md)。

> 最后同步：2026-12-07

## 当前状态

- 可从源码构建 `ql` 和 `qlsp`。两者版本都是 0.1.0。
- 单文件与项目入口都能走通 `check`、`build`、`run`、`test`。
- `ql project` 已覆盖 workspace、本地依赖、lock、`.qi` 接口产物和 stdlib 模板。
- LSP 已覆盖常用编辑请求。它还不是完整的 workspace service。
- 还没有预编译 release、VSCode Marketplace 发布或 registry。
- 没有 CI：仓库里没有 `.github/`。

已知不绿：

只剩一条，且是预期行为：

- `ql check .` 在仓库根退出 1。它报 99 条 error、80 个文件 ok（实测于 2026-12-07：`ql check .` 输出 430 行，`error:` 99 行、`ok:` 80 行，共检查 179 个文件）。出错的是 `tests/ui` 的 42 组负例（42 个 `.ql` + 42 个 `.stderr`：38 组原有，含 4 条旧语法迁移负例；另加泛型 Drop 重复实现 1 组与语句级恢复 3 组）和 `tests/codegen/fail` 的 28 个负例文件（该目录共 28 个 `.ql` + 29 个 `.stderr`），都是有意留的。其中 10 个任务句柄仿射负例已随 S2 从 `async`/`await` 迁到 `go`/`Task[T]`/`join()`（`tests/codegen/fail/` 下 `task_handle_*` 共 20 个文件 = 10 个 `.ql` + 10 个 `.stderr`，实测于 2026-12-07）。

其余检查实测于 2026-12-07 全绿：

- `cargo test -p ql-cli --test ffi` 5 passed / 0 failed。此前 Windows + MinGW 上 `--emit dylib` 的导出符号已改走模块定义文件。
- `ql test stdlib` 30 passed / 0 failed（实测于 2026-12-07，`std.mmio`/`std.env` smoke 落地后；21 个包加 starter 共 30 个用例）：`std.chan` / `std.atomic` / `std.thread` 等包的 smoke 调用 ABI v1.3 符号，CLI 会自动解析并链接 runtime 静态库；已有静态库比 `crates/ql-runtime` 源码旧时先自动重建（stderr 一行提示），不会静默沿用过期产物。显式 `--link-input <libql_runtime.a>` 仍然可用且优先。
- `cargo test -p ql-cli --test executable_examples` 通过：sync 148 例、并发（原 async 语料迁移后）222 例逐个构建并运行（实测于 2026-12-07）。旧 `async`/`await`/`spawn`/`for await` 语法已删除，解析即报迁移诊断，存量代码用 `ql fix --async` 迁移。
- `ql check` / `ql build` / `ql run` / `ql test` 在 `examples/record-report` 上全部退出 0，`ql test` 报 1 passed / 0 failed。这个纯 Qlang 的 2815 行程序（`src/lib.ql`，`tests/smoke.ql` 另 360 行）是自举阶段 A 的出口门。
- `ql check` / `ql build` / `ql run` / `ql test` 在 `examples/qlvm` 上全部退出 0（**实测于 2026-12-06**）：一份 2169 行物理行的纯 Qlang 栈式字节码 VM、两遍汇编器与反汇编器，`ql run` 打印 28 条 PASS 检查且 `checks failed: 0`，`ql test` 报 1 passed / 0 failed；回归门是 `crates/ql-cli/tests/project_run_examples_qlvm.rs`。

事实以代码和回归测试为准。文档只记录入口、边界和开发顺序。

## 快速开始

构建：

```powershell
cargo build -p ql-cli -p ql-lsp
.\target\debug\ql.exe --version
.\target\debug\qlsp.exe --version
```

两条 `--version` 都应输出 `0.1.0`。

编译并运行单文件：

```powershell
.\target\debug\ql.exe build fixtures\codegen\pass\minimal_build.ql
.\target\debug\ql.exe run fixtures\codegen\pass\minimal_build.ql
```

`build` 默认 `--emit llvm-ir`，产物落在 `target/ql/debug/minimal_build.ll`。
`run` 执行程序并返回它的退出码。上面这个 fixture 的退出码是 42。

创建并验证项目：

```powershell
.\target\debug\ql.exe project init .\target\probe-app --stdlib .\stdlib
.\target\debug\ql.exe check .\target\probe-app
.\target\debug\ql.exe run .\target\probe-app
.\target\debug\ql.exe test .\target\probe-app
```

`project init` 生成 `qlang.toml`、`src/lib.ql`、`src/main.ql` 和 `tests/smoke.ql`。
加 `--workspace` 时生成 `packages/<name>/` 结构。

验证仓库：

```powershell
.\target\debug\ql.exe check --sync-interfaces stdlib
.\target\debug\ql.exe project targets stdlib
.\target\debug\ql.exe test stdlib
```

三条都退出 0；`ql test stdlib` 会自动构建/解析 runtime 静态库（`target/x86_64-pc-windows-gnu/release/libql_runtime.a`），不需要再带 `--link-input`。解析顺序是“显式覆盖 > 已有构建产物 > 现场构建”：已有产物只有在不旧于 `crates/ql-runtime` 源码时才复用；过期会先在它自己所在的 target 目录里自动重建并打一行提示。显式 `QLANG_RUNTIME_STATICLIB` / `--link-input` 不做新鲜度判定（用户说了算）。`ql check .` 在仓库根退出 1 是预期的，见上面的“已知不绿”。

文档站：

```powershell
cd docs
npm install
npm run build
```

## 仓库结构

```text
crates/                 18 个 Rust crate：编译器、project、runtime、CLI、LSP
stdlib/                 仓库内标准库 workspace，含 21 个包和 stdlib/examples/starter
editors/vscode/qlang/  VSCode thin client，启动 qlsp
examples/               已提交示例，含纯 Qlang 的 record-report 与 qlvm
fixtures/               parser / codegen 夹具
tests/                  跨 crate 黑盒测试：ui、codegen、ffi
ramdon_tests/           已提交的 executable smoke 语料（409 个跟踪文件）
docs/                   VitePress 文档站、路线图、设计稿
```

`ramdon_tests/` 需要说明：`.gitignore` 里写了 `ramdon_tests/`，新放进去的文件会被忽略。已有的 409 个跟踪文件都受版本控制（实测于 2026-12-07：`executable_examples` 186 个文件 = 171 个 `.ql`（其中 148 个登记为 sync 用例）+ 14 个 `.toml` + 1 个 `README`；`async_program_surface_examples` 223 个 = 222 个已迁移到 `go`/`Task[T]` 的 `.ql`（已登记并发用例 222 个）+ 1 个 `README`）。

规模参考（实测于 2026-12-07）：`crates/` 下 508447 行 Rust（约 50.8 万，含测试）与 1208 个 `.rs` 文件，`ql-cli` 514 个 `.rs`，`ql-lsp` 442 个 `.rs`。

## 后端

- `ql-codegen-llvm` 产出文本 LLVM IR。它不链接 libLLVM，也不依赖 `llvm-sys` 或 `inkwell`。
- `obj`、`exe`、`dylib`、`staticlib` 由 `ql-driver` 调外部 `clang` 与 `llvm-ar` / `llvm-lib` 完成。
- 相关代码在 `crates/ql-driver/src/toolchain.rs`。用 `QLANG_CLANG` 指定 clang。
- 程序入口是 `fn main() -> Int`。返回值就是进程退出码。

## CLI 命令

- 单文件与项目：`version`、`check`、`fmt`、`fix`、`mir`、`ownership`、`runtime`、`build`、`run`、`test`
- C 互操作：`ffi header`
- 项目：`project status/targets/target add/graph/dependents/dependencies/lock/emit-interface/init/add/remove/add-dependency/remove-dependency`

## 主要文档

- [当前支持基线](./docs/roadmap/current-supported-surface.md)
- [并发模型（规范）](./docs/design/concurrency.md)
- [开发计划](./docs/roadmap/development-plan.md)
- [阶段总览](./docs/roadmap/phase-progress.md)
- [功能清单](./docs/roadmap/feature-list.md)
- [安装与版本配套](./docs/getting-started/install.md)
- [VSCode 插件](./docs/getting-started/vscode-extension.md)
- [Stdlib](./stdlib/README.md)
