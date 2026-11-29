# Phase 3 MIR 与所有权分析地基

> 最后同步：2026-11-29。本页保留 Phase 3 的判断与时间线，只在事实写错处做最小修正。

## 目标

Phase 3 的核心任务是建立一个可维护、可调试、可测试的中间表示层，并在其上接出第一版 ownership facts，而不是直接跳到“完整 borrow checker”。

核心交付：

- MIR
- cleanup / `defer` 显式建模
- ownership facts
- cleanup-aware analysis
- move closure capture
- closure escape groundwork

## 合并后的切片结论

### 1. MIR foundation

这一组切片解决的是“中层表示能否长期承载后续分析与后端”：

- 新增 `ql-mir`
- stable local / block / statement / scope / cleanup / closure ID
- block tail、`if`、`while`、`loop`、`break`、`continue` 的 CFG lowering
- `match` / `for` / `for await` 继续保留结构化 terminator
- `ql mir` 可直接渲染中层表示

关键设计：

- MIR 不依赖 LLVM
- MIR 不提前把 borrow 规则硬编码进节点形状
- cleanup 必须在 MIR 中显式存在，不能后面再靠猜

### 2. Ownership facts

这一组切片建立了第一版前向 ownership analysis：

- local `Unavailable` / `Available` / `Moved(...)` 状态
- block entry / exit state
- read / write / consume 事件
- direct-local `move self` diagnostics
- branch join 上的 `may have been moved`

关键设计：

- 当前不是完整 borrow checker
- 先把可解释的 facts 体系做出来，再扩具体规则

### 3. Cleanup-aware ownership

这一组切片把 `defer` 真正接进所有权分析：

- `RunCleanup` 进入 MIR / borrowck 分析路径
- cleanup 以 LIFO 顺序执行
- cleanup 中的 consume / read / root-write effects 会影响后续状态
- root local reassignment 可以重新建立 `Available`

### 4. Closure capture foundation

这一组切片把闭包相关事实从“推断式旁路”变成显式数据：

- `move` closure 在创建时消费 direct local capture
- non-move closure capture 视为真实读取
- capture facts materialize 到 MIR
- closure 具有稳定 identity
- ownership dump 渲染 conservative may-escape facts

## 当前架构收益

P3 现在已经把三条后续主线固定下来：

- borrow / move / escape 可以建立在 MIR 上扩展
- drop elaboration 不需要回头重造中层
- codegen 可以继续消费结构化 MIR，而不是直接理解高层 HIR

## 当前仍刻意保留的边界

- 通用 call consume contract
- place-sensitive move / borrow
- 完整 closure environment lowering
- nested defer runtime modeling
- drop elaboration
- `match` / `for` 的更低层 elaboration
- 完整 ownership diagnostics 体系

### 事实修正（2026-11-29）

以上是 P3 当时的边界。后续变化如下：

- place-sensitive move 已落地。`crates/ql-borrowck/src/moves.rs:18` 的 `MovePathSegment` 覆盖 field、tuple index、array index 与 dynamic array index。`ql ownership` 能报 path 级 use-after-move。
- borrow 仍未做：`Ty` 没有借用变体，语言也不支持 `&x` 语法。
- 通用 call consume contract 仍是缺口。`MoveReason`（`crates/ql-borrowck/src/moves.rs:45`）只覆盖自身方法、闭包捕获和 task handle 三类。
- drop elaboration 仍未做：`CleanupKind` 只有 `Defer`（`crates/ql-mir/src/scope.rs:31`）。
- `match` / `for` 的 lowering 已进入后端。见 [Phase 4](/plans/phase-4-backend-and-artifacts)。

## 归档

本阶段原始切片稿保留在 archive 目录，需要追溯具体切片时再查看。
