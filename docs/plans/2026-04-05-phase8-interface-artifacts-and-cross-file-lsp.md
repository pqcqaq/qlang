# Phase 8：`.qi` 接口产物与 Cross-File LSP

> 最后同步：2026-11-29。本页保留 Phase 8 的判断与时间线，只在事实写错处做最小修正。
>
> 当前 LSP / workspace / dependency 支持面以 [当前支持基线](/roadmap/current-supported-surface) 为准。

## Goal

Phase 8 的顺序是：

1. 先稳定 package/workspace graph 和 `.qi` 接口产物。
2. 再让 `ql-analysis` / `ql-lsp` 消费 `.qi` 和源码。
3. 最后逐步开放受限 workspace rename / code actions。

不反过来做，是为了避免 LSP 先长出一套临时源码扫描语义，后面再接 `.qi` 时返工。

## `.qi` contract

`.qi` 是 compiler-facing public interface artifact，不是 LSP 专用缓存。

V1 目标：

- 每个 package/module 输出稳定文本接口
- 只承载 public API 需要的类型和符号元数据
- 编译器、analysis、LSP 共用同一份读取逻辑

V1 覆盖：

- public `fn` / `extern "c"` signature
- public `struct` / `enum` / `trait` / `type alias`
- generic parameter surface
- public field / variant shape
- hover 需要的基础 doc/comment 文本

V1 明确不覆盖：

- function body
- impl / method body
- 完整跨包 const-eval
- registry / publish

## Current status

- `ql project emit-interface` 已落地。
- `ql-analysis::analyze_package` 已能消费 package graph 和依赖 `.qi`。
- dependency-backed hover / definition / declaration / references / completion 已接入当前支持切片。
- source-preferred local dependency tooling 已优先读取 open documents。
- 受限 workspace rename / code actions 已在后续切片中开放一部分。

## Fact check (2026-11-29)

`.qi` V1 的实现面：

- 仓库提交了 6 个 `.qi`：`stdlib/packages/{core,option,result,array,test}` 各一个，加 `stdlib/examples/starter/stdlib.starter.qi`。
- 文件首行是 `// qlang interface v1`，第二行是 `// package: <name>`，随后 `package <name>`。
- 内容只有 `use` 行与 public 签名，没有函数体。
- `ql check --sync-interfaces stdlib` 通过并输出 `ok interface`。

已验证可用：

- `ql project emit-interface stdlib/packages/core --check` 报 `ok interface`。
- `ql project init --stdlib <path>` 生成 `qlang.toml` 与 `src/lib.ql`、`src/main.ql`、`tests/smoke.ql`。生成物可 `check` / `run` / `test`。
- 模板用本地路径依赖消费标准库，不是 prelude。

仍未做：

- 更完整的 package identity 和 invalidation。
- 更宽的 dependency-backed completion / references。
- workspace-wide index。
- 更完整的 workspace rename / code actions。
- `.qi` 与 doc generation / build cache 的复用。
- `ql test stdlib` 有 1 个用例失败：`stdlib/packages/test/tests/smoke.ql` 缺 `__ql_bridge_std_core_implies_bool`（2026-11-29 已修：真因是静态库链接顺序，不是符号缺失）。

## Boundaries

- 不为 LSP 单独做第二套 dependency symbol index
- 不把 `.qi` 改成 Rust 内部元数据格式
- 不借 `.qi` 一次性打开完整 module graph / registry / publish
- 不为了“看起来完整”提前做大而全 code actions
