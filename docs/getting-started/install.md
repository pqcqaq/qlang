# 安装与版本配套

> 最后同步：2026-11-29

当前只能从源码构建。

没有预编译 release，没有包管理器分发，也没有 VSCode Marketplace 发布。

`ql`、`qlsp` 和扩展都来自同一份 checkout。三者版本必须一致。

## 前置条件

- Rust 工具链：workspace 使用 edition 2024。
- Node.js 与 npm：只用来构建和打包扩展。
- clang：只在 `ql build`、`ql run`、`ql test` 需要。
- 归档工具：静态库需要 `llvm-ar` 或 `llvm-lib`。

`QLANG_CLANG` 可指定 clang 路径。

`QLANG_AR` 可指定归档工具路径。

包装名看不出习惯时，用 `QLANG_AR_STYLE=lib|ar` 指定风格。

## 构建 ql 和 qlsp

仓库没有独立的安装脚本。用 cargo 直接构建这两个二进制：

```powershell
cargo build -p ql-cli -p ql-lsp
```

产物是 `target\debug\ql.exe` 和 `target\debug\qlsp.exe`。

需要放进 `PATH` 时，自己拷贝或建软链接。

本文的实跑环境：Windows、rustc 与 cargo 1.92.0、MinGW clang 18.1.5、node v22.20.0、npm 10.9.3。

## 安装 VSCode 扩展

```powershell
cd editors/vscode/qlang
npm install
npm run package:vsix
code --install-extension dist/qlang-0.1.0.vsix
```

`package:vsix` 先跑 `tsc`，再用 `npx @vscode/vsce` 打包。

`npm install` 需要联网下载依赖。本文未在本地跑过这一步，只据 `package.json` 记录命令。

产物固定为 `dist/qlang-<package.json version>.vsix`。

当前版本是 `0.1.0`。

扩展不携带 `qlsp`。要先自己构建，或指定 `qlang.server.path`，或用 `PATH` 上的 `qlsp`。

它按下面顺序查找服务器：

1. `qlang.server.path`
2. `<repo>/target/debug/qlsp.exe`
3. `<repo>/target/release/qlsp.exe`
4. `PATH` 中的 `qlsp`

## 确认版本

```powershell
.\target\debug\ql.exe --version
.\target\debug\qlsp.exe --version
```

输出各占一行：

```text
ql 0.1.0
qlsp 0.1.0
```

装进 `PATH` 后不带路径前缀也一样。两个命令都接受 `--version`、`-V` 和 `version`。

扩展版本也是 `0.1.0`，`engines.vscode` 为 `^1.90.0`。

扩展启动后读取 LSP `serverInfo.version`。

版本不一致时弹 warning，并提示重建或改 `qlang.server.path`。

## 使用模式

| 模式 | 用途 | 说明 |
| --- | --- | --- |
| 仓库模式 | 日常使用 | `cargo build` 出 `ql`、`qlsp`，VSCode 安装打包好的 VSIX |
| 仓库开发模式 | 改 LSP 或扩展 | 打开 `editors/vscode/qlang`，运行 `Run qlang` |

两种模式都用同一份 checkout，没有预编译分发。

开发模式的前置命令：

```powershell
cargo build -p ql-cli -p ql-lsp
```

## 回归状态与已知不绿

- `cargo test -p ql-cli --test ffi`：5 passed / 0 failed（已修；此前 2 个失败来自 Windows + MinGW 的 dylib 导出，现在 `crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments` 按工具链分流：MSVC 走 `-Xlinker /EXPORT:`（`:202-225`），MinGW 改写 `<stem>.export.def` 模块定义文件（`:701`））。
- `ql test stdlib --link-input <libql_runtime.a>`：23 passed / 0 failed（2026-12-06 实测；16 个 std 包加 `examples/starter` 共 17 个 target，逐个包测试文件都过）。纯 `ql test stdlib` 是 20 passed / 3 failed：`std.chan` / `std.atomic` / `std.thread` 三个 smoke 需要 runtime 链接。
- `cargo test`：此前 6 个 async spawn 用例因临时目录路径超过 235 字符而失败，已修。
- `ql test stdlib/packages/core`：单包入口会按整个 workspace 跑（今天 17 个成员：16 个 std 包 + `examples/starter`），过去的“1 passed / 10 failed”是依赖包 smoke 一起跑且泛型参数、导入值还不支持时的现象，已不成立。以 workspace 根入口为准。

## 常见问题

- `PATH` 里有多个 `qlsp`：用 `qlang.server.path` 指定正确二进制。
- 扩展起不来：先看它报的路径。
- 再确认 `target/debug/qlsp.exe` 存在，或 `qlang.server.path` 指向了文件。
- 静态库构建失败：确认 `llvm-ar` 或 `llvm-lib` 在 `PATH` 上。
- 只想拿可执行文件：`ql build` 默认只出 `.ll`，要加 `--emit exe`。

## 继续阅读

- [VSCode 插件](/getting-started/vscode-extension)
- [编译器入门](/getting-started/compiler-primer)
- [编译流水线](/architecture/compiler-pipeline)
- [当前支持基线](/roadmap/current-supported-surface)
