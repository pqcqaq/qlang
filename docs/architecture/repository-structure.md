# 仓库目录结构

> 最后同步：2026-11-30（提交口径 2026-11-29，2529 个提交）

## 设计目标

目录按四类职责组织：语言设计与文档、编译器与工具链实现、标准库、测试语料与编辑器集成。

实现分层见 [实现算法与分层边界](/architecture/implementation-algorithms)。工具链合同见 [工具链设计](/architecture/toolchain)。

## 顶层分层

下面是仓库当前的顶层内容。`target/` 是构建输出，由 `.gitignore` 排除，不属于源码结构。

```text
.
├─ crates/             # Rust workspace：18 个 crate，编译器和工具链全部实现
├─ stdlib/             # 仓库内标准库 workspace，含 16 个包
├─ editors/vscode/     # VSCode 扩展 qlang（thin client）
├─ docs/               # VitePress 文档站
├─ examples/           # C / Rust 宿主互操作示例
├─ tests/              # 跨 crate 黑盒快照与 FFI 夹具
├─ fixtures/           # parser 与 codegen 输入语料
├─ ramdon_tests/       # 已提交的 executable smoke 语料
├─ Cargo.toml          # Rust workspace manifest
├─ Cargo.lock
├─ README.md           # 仓库入口说明
└─ .gitignore
```

仓库没有顶层 `spec/`、`rfcs/`、`benchmarks/`、`packages/` 和 `.github/`。CI 未配置。

## crates/

`crates/` 是 Rust workspace，18 个 crate。成员清单以根 `Cargo.toml` 的 `[workspace].members` 为准。edition 是 2024，crate 版本 0.1.0。

```text
crates/
├─ ql-span                 # span 与基础定位
├─ ql-ast                  # 源码导向 AST
├─ ql-lexer                # 手写 lexer
├─ ql-parser               # 按 item / expr / pattern / stmt 拆分的 parser
├─ ql-diagnostics          # Diagnostic / Label 与文本渲染
├─ ql-fmt                  # 基于 AST 的 formatter
├─ ql-hir                  # AST -> HIR lowering 与稳定 ID arena
├─ ql-resolve              # scope graph 与保守名称解析
├─ ql-typeck               # 类型检查与语义诊断
├─ ql-analysis             # parse / HIR / resolve / typeck / MIR / borrowck 统一入口与 query index
├─ ql-mir                  # 结构化 MIR、cleanup 与 CFG
├─ ql-borrowck             # MIR 之上的 ownership facts 与消费诊断
├─ ql-runtime              # 最小 runtime / executor 抽象
├─ ql-project              # manifest 解析、依赖图、`.qi` 路径与状态
├─ ql-driver               # build orchestration，调外部 clang / llvm-ar / llvm-lib
├─ ql-codegen-llvm         # 文本 LLVM IR 后端
├─ ql-lsp                  # qlsp 服务端
└─ ql-cli                  # ql 命令行
```

每个 crate 的 `src/lib.rs` 是门面：`//!` crate 文档加 `mod` 声明，加一组显式 `pub use` 白名单。实现放在按职责命名的子模块里，子模块默认私有。`ql-cli` 没有 `src/lib.rs`，它是纯 bin crate，入口在 `src/main.rs`。`ql-lsp` 同时有 lib 与 bin：`src/lib.rs` 只声明模块并导出 `Backend`，`src/main.rs` 是 `qlsp` 入口。

门面拆分进度（`src/lib.rs` 行数，17 个 lib crate 合计 **392** 行；2026-12-06 复核，逐 crate 数行数相加）：

| crate | `src/lib.rs` 行数 | 子模块 |
| --- | --- | --- |
| `ql-span` | 10 | `types.rs`、`lookup.rs` |
| `ql-ast` | 24 | `expr.rs`、`items.rs`、`literal.rs`、`path.rs`、`pattern.rs`、`stmt.rs`、`types.rs` |
| `ql-hir` | 21 | `body.rs`、`ids.rs`、`lower.rs`、`node.rs` |
| `ql-mir` | 30 | `closure.rs`、`decl.rs`、`ids.rs`、`lower.rs`、`module.rs`、`operand.rs`、`render.rs`、`scope.rs` |
| `ql-resolve` | 22 | `binding.rs`、`graph.rs`、`ids.rs`、`map.rs`、`resolution.rs`、`resolver.rs` |
| `ql-borrowck` | 18 | `analyze.rs`、`closure.rs`、`moves.rs`、`render.rs`、`result.rs` |
| `ql-lexer` | 17 | `lexer.rs`、`token.rs` |
| `ql-diagnostics` | 15 | `codes.rs`、`diagnostic.rs`、`render.rs` |
| `ql-fmt` | 23 | `entry.rs`、`exprs.rs`、`items.rs`、`stmts.rs`、`text.rs`、`types.rs` |
| `ql-runtime` | 13 | `capability.rs`、`fiber/`（`sched.rs`、`stack.rs`、`switch.rs`、`task.rs`、`chan.rs`、`atomic.rs`、`thread.rs`、`owner.rs`、`trap.rs`、`abi.rs`） |
| `ql-project` | 44 | `error.rs`、`manifest.rs`、`paths.rs`、`render.rs`、`interface.rs`、`status.rs`、`lock.rs`、`graph.rs`、`targets.rs`、`edit.rs` |
| `ql-analysis` | 54 | `analysis_queries.rs`、`package.rs`、`package_analysis.rs`、`binding.rs`、`completion_*.rs`、`*_occurrences.rs`、`query.rs`、`rename.rs`、`types.rs` 等 23 个模块文件，加 `runtime.rs` 与 `src/tests.rs`（`src/` 共 26 个 `.rs`） |
| `ql-typeck` | 23 | `checker.rs`、`drop_impl.rs`、`duplicates.rs`、`trait_impls.rs`、`type_size.rs`、`types.rs`、`typing.rs`（8 个 `.rs`，含 `lib.rs`） |
| `ql-driver` | 28 | `build/`、`ffi/`、`toolchain.rs`、`atomic_write.rs` |
| `ql-parser` | 14 | `error.rs`、`parser/` |
| `ql-lsp` | 11 | `backend.rs`、`bridge.rs`、`editor_features.rs`、`store.rs` |
| `ql-codegen-llvm` | 25 | `api.rs`、`layout.rs`、`literals.rs`、`shapes.rs`、`abi.rs`、`analysis.rs`、`mono.rs`、`naming.rs`、`emitter.rs`、`renderer.rs`、`error.rs` |

依赖方向自下而上：

- `ql-span` 与 `ql-runtime` 无内部依赖。
- `ql-analysis` 依赖 12 个内部 crate（`crates/ql-analysis/Cargo.toml` 的 `[dependencies]`：ast、diagnostics、hir、borrowck、lexer、mir、parser、project、resolve、runtime、span、typeck）。
- `ql-cli` 与 `ql-lsp` 在依赖图顶层。

crate 内回归分布：

| crate | `tests/` |
| --- | --- |
| `ql-hir` | `lowering.rs` |
| `ql-resolve` | `rendering.rs`、`scopes.rs`、`type_resolution.rs`、`value_resolution.rs` |
| `ql-typeck` | `associated_calls.rs`、`async_typing.rs`、`drop_semantics.rs`、`duplicates.rs`、`field_visibility.rs`、`generic_impl_methods.rs`、`generics.rs`、`overloads.rs`、`question_mark.rs`、`question_mark_extern_enum.rs`、`rendering.rs`、`trait_impls.rs`、`type_size.rs`、`typing.rs`、`unknown_numeric_operand.rs`（15 个） |
| `ql-analysis` | `queries.rs`、`package_queries.rs`、`package_symbols.rs`、`package_rename.rs`、`package_completion.rs`、`package_import_local_roots.rs` |
| `ql-mir` | `lowering.rs` |
| `ql-borrowck` | `ownership.rs` |
| `ql-parser` | `interface_source.rs`、`parser_fixtures.rs` |
| `ql-project` | `build_targets.rs`、`manifest_dependencies.rs` |
| `ql-runtime` | `executor.rs` |
| `ql-cli` | 黑盒测试，含 `ui.rs`、`ffi.rs`、`ffi_header.rs`、`executable_examples.rs`、`project_*` |
| `ql-lsp` | 大量协议层回归 |

`ql-ast`、`ql-codegen-llvm`、`ql-diagnostics`、`ql-driver`、`ql-fmt`、`ql-lexer`、`ql-span` 没有独立 `tests/` 目录。

没有独立 `tests/` 目录的 crate，回归改用三种形态：

- 同目录 `*_tests.rs`，由源码里的 `#[path]` 引入。例如 `crates/ql-cli/src/build_command.rs` 的 `#[path = "build_command_tests.rs"]`。
- 模块目录下的 `tests.rs`。例如 `crates/ql-driver/src/build/tests.rs`、`crates/ql-lsp/src/backend/tests.rs`。
- 门面级 `src/lib_tests.rs`，由 `src/lib.rs` 的 `#[path]` 引入。用在 `ql-diagnostics`、`ql-fmt`、`ql-lexer`。

`ql-codegen-llvm` 例外，它的回归在 `src/tests/*.rs`，由 `src/lib.rs` 的 `mod tests;` 引入。

`ql-ast` 与 `ql-span` 只定义数据结构与 span，没有自己的测试。它们由下游 crate 的回归覆盖。

## stdlib/

`stdlib/` 是仓库内的真实 workspace，不是内置 prelude，也不是 registry 包。

```text
stdlib/
├─ qlang.toml                    # [workspace].members 列 6 个成员
├─ qlang.lock
├─ README.md
├─ packages/
│  ├─ core/                       # std.core
│  ├─ option/                     # std.option
│  ├─ result/                     # std.result，依赖 std.option
│  ├─ array/                      # std.array，依赖 std.core
│  └─ test/                       # std.test，依赖前四个包
└─ examples/
   └─ starter/                     # package stdlib.starter，ql project init --stdlib 的模板
```

每个成员的结构一致：

```text
packages/core/
├─ qlang.toml                     # [package].name 与 [lib].path
├─ std.core.qi                     # 已提交的接口产物
├─ src/lib.ql
└─ tests/smoke.ql
```

- `examples/starter` 额外有 `src/main.ql`，声明 `bin` target。
- `.qi` 已提交到仓库。`.gitignore` 用 `!stdlib/packages/*/*.qi` 保留它们。
- 构建产物写在成员目录下的 `target/ql/`，由 `.gitignore` 的 `target/` 排除。

契约：`ql project targets stdlib` 列出 6 个成员，5 个库包加 1 个 starter 示例。`ql check --sync-interfaces stdlib` 通过并写 `.qi`。

## editors/

`editors/vscode/qlang` 是 VSCode 扩展，thin client，不打包 `qlsp`。

```text
editors/vscode/qlang/
├─ src/extension.ts                    # 启动 LSP client
├─ syntaxes/qlang.tmLanguage.json      # TextMate 语法
├─ scripts/check-grammar.js
├─ language-configuration.json
├─ package.json                        # 扩展清单
├─ package-lock.json
├─ tsconfig.json
├─ .vscodeignore
├─ LICENSE.txt
└─ README.md
```

- 依赖只有 `vscode-languageclient`。
- `syntaxes/` 提供 `.ql` 高亮的 TextMate 语法。
- 服务端路径由 `qlang.server.path` 配置。留空时依次找 `target/debug/qlsp`、`target/release/qlsp`，最后回退 PATH。

安装与调试见 [VSCode 插件 qlang](/getting-started/vscode-extension)。

## docs/

`docs/` 是 VitePress 站点，配置在 `docs/.vitepress/config.mts`。

| 目录 | 内容 |
| --- | --- |
| `architecture/` | 编译器流水线、实现算法、工具链、仓库结构 |
| `design/` | 原则、语法、类型系统、运行时内存、并发、互操作、跨语言借鉴 |
| `getting-started/` | 安装、编译器入门、VSCode 插件 |
| `plans/` | 分阶段设计稿，`archive/` 存旧稿 |
| `roadmap/` | 当前支持基线、开发计划、功能表、阶段进度，`archive/` 存旧稿 |

语言规范、愿景、架构和路线图都沉淀在 `docs/` 内，没有独立 `spec/` 目录。重大设计变化沉淀在 `docs/plans/`，没有独立 `rfcs/` 目录。

## examples/

`examples/` 放真实可运行的宿主互操作示例，都限定在稳定 C ABI 范围内。

| 示例 | 结构 | 演示 |
| --- | --- | --- |
| `ffi-c` | `host/main.c` + `ql/callback_add.ql` | C host 静态链接 Qlang `staticlib`，用 combined header |
| `ffi-c-dylib` | `host/main.c` + `ql/callback_add.ql` | C host 运行时加载 Qlang `dylib` |
| `ffi-rust` | `host/Cargo.toml` + `host/build.rs` + `host/src/main.rs` + `ql/` | Cargo host 用 `build.rs` 静态链接 `staticlib` |

示例不承诺 Rust-specific wrapper、import-library policy 或更复杂 runtime 语义。

## tests/

`tests/` 放跨 crate 黑盒快照与互操作夹具，由 `crates/ql-cli/tests/` 驱动。

```text
tests/
├─ ui/                 # CLI 黑盒 diagnostics 快照
│  └─ 17 个 *.ql + 17 个 *.stderr    # 全部是负例
├─ codegen/
│  ├─ pass/            # 123 个 .ll、6 个 .h、7 个 .txt 黄金文件
│  └─ fail/            # 16 个 *.ql + 17 个 *.stderr 负例
└─ ffi/
   ├─ pass/             # 12 个文件，其中 2 个 *.header-surface
   └─ header/           # 1 个 *.ql header 快照
```

- `tests/ui/` 覆盖 parser、resolve、duplicate 与 type 诊断的最终 stderr。
- `tests/codegen/fail/` 覆盖 build / backend / FFI 的 unsupported 诊断。
- `tests/ffi/pass/*.header-surface` 为单个夹具声明 `exports|imports|both`，避免把 harness 特判写回测试源码。
- 真实 FFI smoke 在同一次 `ql build --header-output` 里拿到 library artifact 与 C header，再让宿主消费生成的头文件。

## fixtures/

`fixtures/` 放测试输入，与 `tests/` 的断言分开维护。

```text
fixtures/
├─ parser/
│  ├─ pass/            # 3 个 .ql
│  └─ fail/            # 3 个 .ql
└─ codegen/
   └─ pass/            # 236 个 .ql
```

`fixtures/codegen` 只有 `pass`，没有 `fail`。失败用例在 `tests/codegen/fail/`。

`fixtures/parser` 由 `crates/ql-parser/tests/parser_fixtures.rs` 消费。

## ramdon_tests/

`ramdon_tests/` 是已提交的 executable smoke 语料，受 `crates/ql-cli/tests/executable_examples.rs` 驱动。目录名沿用历史拼写。

```text
ramdon_tests/
├─ executable_examples/                # 171 个 .ql
└─ async_program_surface_examples/       # 222 个 .ql
```

共 393 个 `.ql`。两个目录各另有 1 个 `README.md`，另有 14 个 `.toml`，`git ls-files` 合计 409 个文件。这些用例编译并执行真实程序，校验退出码。

`ramdon_tests/` 当前被 `.gitignore` 排除，但文件已提交。

## 扫描与跳过规则

根目录执行 `ql check .` 会报错退出 1。这是当前真实行为，不是缺陷说明。

skip 规则在 `crates/ql-cli/src/cli_scan.rs`。扫描目录时跳过：

- 名字以 `.` 开头的目录。
- `target`、`node_modules`、`dist`、`build`、`coverage`。
- `fixtures`、`ramdon_tests`。
- `fixtures/**/fail/**` 负例路径。

扫描文件时跳过名字以 `.` 开头的文件和负例路径。

未跳过的负例目录是 `tests/codegen/fail/`，它会被当普通源码检查。

`tests/ui/` 是唯一的例外：file-mode `ql check` 默认跳过任意层级的 `tests/ui/` 目录，避免把有意保留的 UI 负例算进检查基线；`ql check --include-ui-negatives <dir>` 恢复把 `tests/ui/` 当普通源码检查，直接 `ql check tests/ui`（显式指定该目录）也始终扫描。

实跑口径（2026-12-08，基线 `bf28e6b9`，可用 `tools/check-baseline.ps1` 复核）：`ql check .` 退出码 1、338 条 error（默认跳过 `tests/ui/`）；加 `--include-ui-negatives` 为 424 条；`ql check tests/ui` 86 条；`ql check tests/codegen/fail` 24 条。`tools/check-baseline.ps1` 串行跑这些目录、逐目录比对错误行数，任一漂移即非零退出。

需要全绿检查时，对具体文件或排除负例后的目录执行，不要对仓库根执行。

## 测试组织约束

- parser 夹具回归放 `fixtures/` 加 `crates/ql-parser/tests/`。
- `ql-hir`、`ql-resolve`、`ql-typeck` 的细粒度语义回归放各自 `crates/*/tests/`，不堆回源码文件尾部。
- `ql-mir` 的结构与 cleanup / CFG 回归留在 `crates/ql-mir/tests/`。
- `ql-borrowck` 的 moved-state / consume-event / merge 回归留在 `crates/ql-borrowck/tests/`。
- `ql-codegen-llvm` 的 IR 结构与 unsupported 诊断留在 `crates/ql-codegen-llvm/src/tests/*.rs`，按模块分文件。
- `ql-driver` 的输出路径、产物落盘与 C header 投影回归写在各自的 `src/<模块>/tests.rs`。
- 门面级回归写在 `src/lib_tests.rs`，由 `src/lib.rs` 的 `#[path]` 引入，不堆回 `lib.rs`。
- 仓库根 `tests/` 只放 CLI 黑盒、UI diagnostics、codegen 与 FFI 这类跨 crate 测试。

当前回归状态只剩一处不绿：

- 仓库根 `ql check .` 退出 1，扫到有意保留的负例（`tests/codegen/fail/` 等；`tests/ui/` 默认跳过），见上一节的扫描规则与 `tools/check-baseline.ps1` 基线。
- `cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前 Windows + MinGW 的 dylib 导出问题已修，见 `crates/ql-driver/src/toolchain.rs:192` 的 `windows_export_arguments`。

## 未落地的顶层目录

以下目录在文档里可能被提到，但仓库当前没有：`spec/`、`rfcs/`、`benchmarks/`、`packages/`。

- `spec/` 如果落地，承载可版本化的语言规范。
- `rfcs/` 如果落地，承载正式提案与审议流程。
- `benchmarks/` 如果落地，承载性能基准。
- 标准库包直接放在 `stdlib/packages/`，不需要仓库顶层 `packages/`。

这些目录都不应写成当前根目录事实。
