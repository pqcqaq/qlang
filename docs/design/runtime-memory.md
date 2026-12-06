# 运行时与内存模型

## 目标

结论：内存模型要同时满足三条，且不把生命周期推给用户。

1. 日常代码不写显式生命周期
2. 生成代码接近系统级性能
3. FFI 边界的所有权关系清楚

因此不照搬 GC，也不把完整的 borrow checker 语法端给用户。

## 总体方案

结论：方向是“值语义优先 + 所有权推断 + 受控共享”，只落地了前两项的骨架。

### 默认规则

设计规则三条：普通值按值传递、复杂对象唯一所有权、移动由编译器决定。共享语义只在跨任务共享、引用计数与 FFI 边界出现。借用与生命周期不在当前路线图（见 `docs/design/ownership.md` 第四节）。

落地状态：

- 聚合值与 `String` 按值传递并隐式复制：`let b = a` 后两侧都可继续使用。`String` 的复制是过渡形态（可复制 + 手动 `free_string`）；非复制 + `Drop` 的目标与六个前置条件见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)
- 没有借用语法：词法器只有 `&&`，用户写不出引用
- 移动发生在 `move self` 接收者与 `move` 闭包捕获，`ql-borrowck` 检查移动后使用
- 共享容器与引用计数不存在；跨任务数据传递只有 `std.chan` 的消息通道（S4.0）

### 编译器负责的复杂工作

| 工作 | 状态 |
| --- | --- |
| 自动借用 | 未实现 |
| 非逃逸值栈分配 | 未单独分析；局部值一律 `alloca` 到栈 |
| 短生命周期区域分配 | 未实现 |
| 移动后使用检查 | 已实现 |
| 析构顺序推导 | 已实现：`MirScope.drops` + `CleanupKind::Drop`，作用域退出先 `defer`（逆序）再析构（逆序）再 `StorageDead` |

`crates/ql-mir/src/scope.rs:34-45` 的 `CleanupKind` 有 `Defer { expr }` 与 `Drop { local }` 两个变体，`MirScope.drops` 在 `:12-15`；作用域退出的顺序在 `crates/ql-mir/src/lower.rs:2809-2835`（逆序 `RunCleanup` → `emit_scope_drops` → 逆序 `StorageDead`）。堆分配只出现在 fiber 栈池、通道/原子 cell 与任务对象，见 `crates/ql-codegen-llvm/src/lib.rs` 的 `render_program_runtime_support`。运行期没有 GC。

移动检查的实际效果：`move self` 或 `move` 捕获后再用原值，报 ``local `x` was used after move``。分支上可能已移动时报 ``may have been moved on another control-flow path``。重新赋值后恢复可用。`ql ownership` 可打印可用性与事件轨迹。

## 共享与可变性

结论：不鼓励裸共享可变引用；共享容器与 actor 全部未实现。

### 推荐模型

- 单线程局部可变用 `var`
- 跨作用域共享只读用 `Shared[T]`
- 循环引用用 `Shared[T] + Weak[T]`
- 并发共享可变用 `Mutex[T]`、`RwLock[T]`、`Atom[T]`
- 更高层隔离用 `actor`

现状：`var` 已落地；`std.atomic` 提供 `AtomicInt`/`AtomicBool`/`AtomicPtr[T]` 与五个内存序函数（S4.0），`std.chan` 提供跨任务消息通道；`Shared[T]`、`Weak[T]`、`Mutex[T]`、`RwLock[T]`、`Atom[T]`、`actor` 仍不存在。

### 为什么这样设计

这样拆分把“共享”与“可变”分开。数据竞争分析与 LSP 影响提示因此有稳定基础。

## 析构与资源释放

结论：`defer` 已落地，确定性析构仍是设计方向。

目标形态：作用域退出自动释放资源、`defer` 控制清理顺序、FFI 资源经包装类型接入析构。

现状：`defer expr` 可解析、可检查，并进入 MIR 的 cleanup。析构器与 `Drop` 已落地：MIR 有 `CleanupKind::Drop` + `$drop_flag` + `RunCleanup` 节点，`std.io` 的 `File` 就用 `impl Drop` 自动关闭。FFI 资源包装类型已有一个样板（`File` 一个类型既是拥有者又是调用面：五个 `&self` 动作加 `close(move self)`，`impl Drop` 自动关闭，见 [destructors.md 第十节](destructors.md)；2026-12-05 起只有一个类型，实测于 2026-12-05）；套接字、锁与映射内存本身仍未实现。

`defer` 的可观测行为已实测（2026-12-01，`ql.exe run`）：作用域退出按逆注册序执行；`return`、`break` 路径都会执行；循环体内每轮注册每轮执行。`impl Drop for X` 今天能编译、能运行，且**作用域退出会自动调用析构**（2026-12-02 实测：`ql mir` 里带 `impl Drop` 的局部有 `drop_flag`、scope 的 `drops=[c0]`，退出时出现 `run_cleanup c0` 与 `drop lN`，形如 `c0 drop l2 @ s0`；`ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql` exit=42）。`drop` 不能被显式调用（`the destructor `drop` cannot be called; it runs automatically when the value leaves scope`）。

析构器、`Drop` 顺序、条件析构、FFI 句柄的完整设计见 [析构与确定性释放](destructors.md)。

## 与 GC 的关系

结论：核心语言不引入必选 GC。

理由有三条：FFI 成本更高、布局与生命周期不够可控、会引入延迟不确定性。

后续可由库或编译器插件提供区域分配器、arena、pool 或受控 GC 域。这些托管能力目前都不存在。

## 与 Rust 的差异化

结论：不是否定 Rust 的所有权模型，而是在工程体验上再平衡。

- 生命周期尽量不出现在日常代码里
- 诊断要告诉用户怎么改
- 公共 API 保留语义约束，内部实现少仪式感

现状：语言层面没有生命周期与借用语法，用户写不出这类注解。代价是借用与区域分配的收益也还没拿到。

## 需要尽早验证的高风险点

- 所有权推断是否会造成报错不稳定
- 区域分配与异步任务边界如何兼容
- `Shared` 与对象布局优化如何平衡
- FFI 句柄包装在零成本与安全性之间如何权衡
- 隐式复制聚合值与唯一所有权如何共存

这些问题应在原型阶段用小实验验证。
