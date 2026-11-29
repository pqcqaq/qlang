# Qlang

Qlang 是一门编译型系统语言。这个仓库是它的完整工具链实现。

仓库内容：编译器、CLI、LSP、VSCode 插件、文档站和仓库内 `stdlib`。

语言目标是自举：用 Qlang 写 Qlang 编译器。当前压缩机自身仍是 Rust 实现，自举尚未开工，前置能力见 [自举路线图](docs/plans/2026-11-29-self-hosting-roadmap.md)。

> 最后同步：2026-11-29

## 当前状态

- 可从源码构建 `ql` 和 `qlsp`。两者版本都是 0.1.0。
- 单文件与项目入口都能走通 `check`、`build`、`run`、`test`。
- `ql project` 已覆盖 workspace、本地依赖、lock、`.qi` 接口产物和 stdlib 模板。
- LSP 已覆盖常用编辑请求。它还不是完整的 workspace service。
- 还没有预编译 release、VSCode Marketplace 发布或 registry。
- 没有 CI：仓库里没有 `.github/`。

已知不绿：

- `cargo test -p ql-cli --test ffi` 有 2 个失败：Windows + MinGW 上 `--emit dylib` 导出符号走的是 MSVC 语法，GNU ld 不认。
- `ql test stdlib` 有 1 个失败：`std.test` 的 smoke 在链接期缺 `std.core` bridge 符号。其余 5 个通过。
- `ql check .` 在仓库根退出 1。原因是 `tests/ui` 和 `tests/codegen` 里有意留的负例被扫到。

`cargo test -p ql-cli --test executable_examples` 是绿的：sync 60 例、async 222 例逐个构建并运行。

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
.\target\debug\ql.exe project init D:\Projects\my-qlang-app --stdlib D:\Develop\Projects\qlang\stdlib
.\target\debug\ql.exe check D:\Projects\my-qlang-app
.\target\debug\ql.exe run D:\Projects\my-qlang-app
.\target\debug\ql.exe test D:\Projects\my-qlang-app
```

`project init` 生成 `qlang.toml`、`src/lib.ql`、`src/main.ql` 和 `tests/smoke.ql`。
加 `--workspace` 时生成 `packages/<name>/` 结构。

验证仓库：

```powershell
.\target\debug\ql.exe check --sync-interfaces stdlib
.\target\debug\ql.exe project targets stdlib
.\target\debug\ql.exe test stdlib
```

前两条应退出 0。第三条见上面的“已知不绿”。

文档站：

```powershell
cd docs
npm install
npm run build
```

## 仓库结构

```text
crates/                 18 个 Rust crate：编译器、project、runtime、CLI、LSP
stdlib/                 仓库内标准库 workspace，含 5 个包和 examples/starter
editors/vscode/qlang/  VSCode thin client，启动 qlsp
examples/               已提交的 C / Rust 宿主互操作示例
fixtures/               parser / codegen 夹具
tests/                  跨 crate 黑盒测试：ui、codegen、ffi
ramdon_tests/           已提交的 executable smoke 语料（284 个文件）
docs/                   VitePress 文档站、路线图、设计稿
```

`ramdon_tests/` 需要说明：`.gitignore` 里写了 `ramdon_tests/`，新放进去的文件会被忽略。已有的 284 个文件都受版本控制。

规模参考：`crates/` 下约 41 万行 Rust（含测试），`ql-cli` 400 个 `.rs`，`ql-lsp` 437 个 `.rs`。

## 后端

- `ql-codegen-llvm` 产出文本 LLVM IR。它不链接 libLLVM，也不依赖 `llvm-sys` 或 `inkwell`。
- `obj`、`exe`、`dylib`、`staticlib` 由 `ql-driver` 调外部 `clang` 与 `llvm-ar` / `llvm-lib` 完成。
- 相关代码在 `crates/ql-driver/src/toolchain.rs`。用 `QLANG_CLANG` 指定 clang。
- 程序入口是 `fn main() -> Int`。返回值就是进程退出码。

## CLI 命令

- 单文件与项目：`version`、`check`、`fmt`、`mir`、`ownership`、`runtime`、`build`、`run`、`test`
- C 互操作：`ffi header`
- 项目：`project status/targets/target add/graph/dependents/dependencies/lock/emit-interface/init/add/remove/add-dependency/remove-dependency`

## 主要文档

- [当前支持基线](./docs/roadmap/current-supported-surface.md)
- [开发计划](./docs/roadmap/development-plan.md)
- [阶段总览](./docs/roadmap/phase-progress.md)
- [功能清单](./docs/roadmap/feature-list.md)
- [安装与版本配套](./docs/getting-started/install.md)
- [VSCode 插件](./docs/getting-started/vscode-extension.md)
- [Stdlib](./stdlib/README.md)
