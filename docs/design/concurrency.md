# 并发模型（规范）

> **Status**: Accepted　**Version**: v1.6　**Date**: 2026-12-07　**Baseline**: `61cc0f93`
>
> v1.1（2026-12-06）：S0 落地时补上 `qlrt_scope_spawn`——语句式 `go` 挂到 nursery，句柄式 `qlrt_task_spawn` 保持 detached；ABI 符号 13 → 14（§7）。这是澄清而不是模型变更。
>
> v1.2（2026-12-06）：S3 落地。`try_join` 的 `Option[T]` 结果按 §4 T-04 实现（codegen 组合 `qlrt_task_try_join` 查询 + join/detach 分支）；`std.task.detach` 以内部句柄方法实现；新增 ABI 符号 `qlrt_task_detach`（14 → 15，§7），既有符号语义不变。既有符号语义不变。这是澄清 + 纯新增，不是模型变更。
>
> v1.3（2026-12-06）：S4.0 落地。ABI v1.2 → v1.3：新增 24 个符号——有界通道 9 个 `qlrt_chan_*`、堆原子单元 11 个 `qlrt_atomic_*`、受控阻塞工作线程 4 个 `qlrt_thread_*`（15 → 39，§7.1–§7.3），既有 15 个符号语义不变。通道/原子经 stdlib （`std.chan`/`std.atomic`/`std.thread`）暴露，M:1 模型不变；根上下文或 fiber 等待本线程之外推进的完成事件时不再被误判为死锁（新 S-10，channel 死锁在耐心窗口后带提示 abort）。这是澄清 + 纯新增，不是模型变更。
>
> v1.4（2026-12-07）：S4.3 落地。ABI v1.3 → v1.4：新增 10 个文件 I/O 符号（`qlrt_io_*`：`open`/`read`/`write`/`seek`/`size`/`flush`/`pending`/`cancel`/`close`/`backend`；v1.3 的 39 个在 S4.2 追加 1 个 borrowed worker 入口后为 40，本次 40 → **50**，§7.4），既有 40 个符号签名与语义不变。IOCP 异步文件 I/O 经 `std.io.AsyncFile` 加法式暴露（旧 `File` 零改动），没有 reactor 线程、完成回调不切栈；M:1 模型不变。这是澄清 + 纯新增，不是模型变更。
>
> v1.4（2026-12-07）：S4.1 收尾（文档回填，无 ABI 变更）。补 §11.6 落地说明（`std.sync`：`WaitGroup` / `Semaphore` / `Mutex` / `Once`，4 个类型 19 个方法，建在既有 ABI 上、**没有新增符号**，v1.4 的 50 个不变）；并把 §11 阶段表、§11.3、§11.5 与 §12 里「S4.1（`std.sync` 四类型，ABI 不变仍 v1.4）完成，实测于 2026-12-07，见 §11.6；S4.4（M:N 评估）完成，结论为**不实施**（见 `docs/design/concurrency-mn.md`）」与「`Mutex` 属 S4.0 不做」等过时表述订正为与实现一致（S4.4 的 M:N 评估结论是**不实施**，见 `docs/design/concurrency-mn.md`）。这是澄清 + 文档回填，不是模型变更。

> v1.5（2026-12-07）：S5.3a-MMIO 落地。ABI v1.4 → v1.5：新增 6 个 volatile 内存映射 I/O 符号（`qlrt_mmio_read8/16/32`、`qlrt_mmio_write8/16/32`，地址统一 `Int`/i64；50 → **56**，§7.5），既有 50 个符号签名与语义不变。这 6 个符号不依赖调度器，hosted 与 `bare` 构建共用同一实现，经 `std.mmio` 暴露；`volatile` 语义的宿主面由此落地，Cortex-M3 上的真实设备/ISR 验收属 S5.3b。这是澄清 + 纯新增，不是模型变更。
>
> v1.5（2026-12-07）：S4.5 落地（stdlib-only，**ABI 不变**，仍 v1.5 的 56 个符号）。旧 `File.read` / `File.write` 单次 ≥64 KiB 时把 `fread`/`fwrite` 借给 `std.task.spawn_blocking` 的 worker，owner fiber 在 `join_blocking` 上让出；小 IO 保持同步，`close`/`Drop` 保持同步，池不可用回退同步。`File` 类型、record 布局与全部 `pub` 签名不变，`std.io` 985 → 1172 行；新增 `std.io → std.task` 依赖（不成环）。见 §11.10。这是语义澄清 + stdlib 实现，不是模型变更。
> v1.6（2026-12-07）：S4.3 收尾把大缓冲 `AsyncFile` 读的提交从 owner 线程挪到**有界受控 worker 池**。ABI v1.5 → v1.6：新增 2 个诊断/观测符号（`qlrt_io_worker_threshold`、`qlrt_io_worker_reads`；56 → **58**，§7.4），既有 56 个符号签名与语义不变。阈值默认 1 MiB（`DEFAULT_WORKER_READ_THRESHOLD_BYTES`，可用 `QL_RT_IO_WORKER_THRESHOLD` 覆盖、0 = 禁用）：`capacity ≥ 阈值` 的读由 `qlrt_thread_*` 的既有有界池执行 `ReadFile`、fiber 在 `block_on_worker` 上 park 到完成，≤ 阈值仍走 inline 快路径（零额外开销、小读不回归）。修掉的是 IO-02 原先未载明的行为：inline 提交时缓存命中也要在 owner 线程做内核→用户拷贝（512 MiB 实测 129–167 ms），现在 owner 只做调度。这是澄清 + 纯新增，不是模型变更。

>
> 本文件是 Qlang 并发模型的**唯一事实源**。实现、`.qi` 产物、其他文档与本文件冲突时以本文件为准；要改模型 MUST 先改本文件（§14）。关键词 MUST / MUST NOT / SHOULD / MAY 按 RFC 2119 解释。
>
> 本文描述已接受的目标模型；基线 `872ae726` 里仍是旧的 `async` / `await` / `spawn` / `for await` 实现，S2 删除后本文件全部生效。文中代码示例一律是最终语义。
>
> 验收层：`[UI]` = `tests/ui` 诊断负例；`[IR]` = `tests/codegen/pass/*.ll` IR 金样；`[EXE]` = executable example（`cargo test -p ql-cli --test executable_examples`）；`[RT]` = `cargo test -p ql-runtime`；`[Sx]` = 阶段验收（§11）。标注日期的事实：本地复核 **实测于 2026-12-07**；全量盘点引自 `asyncaudit` 报告（**实测于 2026-12-05**）。

## 1. 决策摘要

**结论**：一种函数、调用点选并发、固定栈 fiber、仿射任务句柄、显式 nursery。

| 项 | 决定 | 规范 |
|---|---|---|
| 函数种类 | 只有普通 `fn`；签名/`.qi` MUST NOT 出现并发标记 | C-01 |
| 并发入口 | 调用点前缀 `go f(args)`，求值为 `Task[T]` | C-02/C-05 |
| 执行体 | 每任务一条独立**固定大小栈**的 fiber；函数体原样运行 | §8.1 |
| 任务值 | `Task[T]` 仿射句柄，MUST 恰好消费一次 | T-01/T-03 |
| ABI | 58 个 C ABI 导出符号（§7，v1.6）：15 个任务/作用域 + 9 个通道 + 11 个原子 + 5 个受控 worker + 12 个文件 I/O + 6 个 MMIO；S1 起冻结，v1.4/v1.5/v1.6 仅追加 | A-01 |

最小的并发程序（最终语义）：

```ql
fn work(n: Int) -> Int {
    return n * 2
}

fn main() -> Int {
    let t: Task[Int] = go work(21)   // 入队，主 fiber 继续
    return t.join()                  // 阻塞到结束，取回 42；句柄被消费
}
```

## 2. 依据：为什么是有栈 fiber、为什么 `go` 在调用点

### 2.1 有栈

**结论**：任务体就是普通函数体，不需要状态机改写。

- 任务函数 MUST NOT 被改写成 `Future`/`poll`/状态机；普通调用点压在 fiber 栈上正常执行。不需要 `Pin`、不需要为每个挂起点保存/恢复活跃变量、不需要把局部变量提升进帧结构。
- 签名只有一份：`fn` 就是 `fn`，泛型、trait、闭包、`.qi`、C ABI 都不产生"异步版本"。
- 语言没有用户级引用、没有 GC：参数 MUST 按值复制/移动进任务栈，运行时 MUST NOT 扫描栈找根。 代价：每任务固定栈（默认 16 KiB，§8.1），任务数由内存决定；深递归吃栈而不是堆。

### 2.2 `go` 在调用点

**结论**：并发决定发生在调用点，而不是函数声明处。

- 同一函数既可能被顺序调用，也可能被 `go` 调用；库作者不必提供 async 版本。 - 调用方决定是否并发，`.qi` 因此不含任何并发标记（C-01）——这是"无染色"的全部实现方式。
- 缺点：实参在 `go` 处求值并拷进任务，函数值/闭包环境 MUST 按值复制进任务帧（C-03、E-04）。

### 2.3 决策登记：已否决方案

**结论**：下列方案已否决，后续实现不得重新引入；要重启 MUST 先改本文件。

| 已否决 | 否决理由 | 重启条件 |
|---|---|---|
| stackless `async`/`await`（Future + 状态机 + executor） | 重新引入函数染色：签名分两类并传给泛型/trait/回调/`.qi`；每个 `await` 站点生成状态机与恢复逻辑；与"无 GC 无引用"的栈模型不匹配 | 放弃无染色与"任意调用点可挂起"两条目标 |
| `go fn` / `async fn` 声明修饰符 | 把并发标在声明上就是染色；同一函数不能既顺序又并发用；`.qi`、LSP、fmt、trait 全要双份 | 接受两类函数与 `.qi` 双份 |
| 可增长栈（分段/复制/heap 栈） | 需要栈映射或复制时修指针；虽无用户引用，仍可 `unsafe` 取栈地址，迁移语义难证；切换成本高 | 有实测数据证明固定栈不可用（爆栈率/内存） |
| 强制取消 / 栈展开 | 需要 landing pad / 清理表与跨 fiber 展开 ABI；与 `defer`/Drop 顺序纠缠；当前 panic 策略是 abort | 先定义 unwind ABI，并接受运行时体积与调试复杂度 |
| 抢占式公平性保证 | 需要安全点/信号/线程中断注入，平台差异大；M:1 协作式已覆盖大多数场景 | 有明确公平性需求与可移植 tick 实现 |
| M:N 多线程调度（v1 不做） | 需要线程本地运行队列、跨线程唤醒、`Send`/`Sync` 检查；Qlang 今天没有 Send/Sync | S4 评估；另立规范版本 v2 |

> S4.4 的 M:N 评估（实测数据、安全边界与触发条件）见 [`concurrency-mn.md`](./concurrency-mn.md)。

## 3. 语法规则

**结论**：新增 3 个构造（`go`、`scope`、`Task[T]`），删除 4 个旧构造（`async`、`await`、`spawn`、`for await`）。

- **C-01 唯一函数种类。** 任何声明、类型、`.qi`、trait 方法、函数值签名 MUST NOT 携带并发标记。S2 起 `async` / `await` / `spawn` / `for await` 是编译错误；保留为关键字只为给迁移诊断。— `[UI]`
- **C-02 `go` 只作用于调用。** `go` 是前缀表达式，操作数 MUST 是调用表达式 `f(args)` / `h(args)`（`h` 为函数值或闭包）；MUST NOT 接受任意表达式（`go f(1) + 1` 错误）。— `[UI]`
- **C-03 先求值后入队。** 被调函数与实参 MUST 按普通调用的从左到右顺序求值，实参 MUST 复制/移动进任务帧，然后入队；MUST NOT 把调用者栈上的 place 直接交给任务。— `[IR]`
- **C-04 语句式 `go`。** `go f(args);` 作为表达式语句且值未被使用时，任务 MUST 挂到当前 nursery，结果 MUST 丢弃（含 Drop，见 T-05），lower 到 `qlrt_scope_spawn`（§7）；`let _ = go f(args)` MUST 报错并提示改用语句式。— `[UI]` `[EXE]`
- **C-05 句柄式 `go`。** 其他位置的 `go` 求值为 `Task[T]`：可绑定、传参、返回、存字段/数组/泛型容器；MUST NOT 复制（无 Copy/Clone）。— `[UI]` `[IR]`
- **C-06 函数体隐式 nursery。** 语句式 `go` 挂到最近的 `scope`，没有 `scope` 时挂到函数体 nursery；任何离开该块的 `return`（含 `?` 早退、`break`/`continue`）MUST 先 join 本 nursery 全部挂载任务。— `[EXE]` `[IR]`
- **C-07 `scope`。** `scope { ... }` 是表达式，值是块尾表达式（无尾值时为 `Void`）；进入时压入 nursery，正常或提前退出时 MUST join 挂载任务；可嵌套。— `[EXE]` `[IR]`
- **C-08 `main` 是普通函数。** `fn main() -> Int` MUST 由运行时作为主 fiber 调用，返回值即退出码；`async fn main` MUST 报错（S2）。— `[EXE]` `[UI]`
- **C-09 无隐式并发/等待。** 普通调用 `f(x)` MUST 保持同步顺序语义；除 `join` 与 nursery 退出外 MUST NOT 隐式等待或隐式变成任务。— `[EXE]`
- **C-10 `go` 的位置。** MUST 只出现在函数体/闭包体内；MUST NOT 出现在 `static`/`const` 初始化、类型位置或 `defer` 操作数中。— `[UI]`
- **C-11 任务内语义。** 任务体是普通调用；`return` 产出结果，`?` 早退正常，`defer` 按作用域执行；`panic`/trap MUST 终止整个进程（v1 不跨 fiber 展开）。— `[EXE]` `[S3]`
- **C-12 `unsafe` 边界。** `go` 的实参表达式 MUST NOT 继承外层 `unsafe` 上下文（与旧 `spawn` 规则一致），需要时各自包 `unsafe {}`；裸指针实参只复制指针值，pointee 生命周期 MUST 由调用者保证。— `[UI]`

```ql
fn burn(n: Int) -> Void {
    let mut i: Int = 0
    while i < n { i = i + 1 }
    return
}

fn main() -> Int {
    scope {
        go burn(10);        // 挂到本 scope，scope 退出时 join
        go burn(20);
    }                       // 两个任务都结束后才继续
    return 0
}
```

## 4. 求值与启动

- **E-01 eager 启动。** `go` MUST 立即构造任务并入就绪队列；MUST NOT 在 `go` 处同步执行任务体。当前 fiber MUST 继续执行，直到下一个调度点（§8.3）才可能切到新任务。— `[EXE]` `[IR]`
- **E-02 时序不可依赖。** 任务开始时刻、两个 `go` 的完成顺序、`join` 前任务是否已运行，MUST NOT 被程序或测试依赖；`[EXE]` 用例 MUST NOT 断言这些。— `[EXE]`
- **E-03 与旧模型的关系（迁移必读）。** 旧 `spawn` 在 spawn 处同步跑完（两阶段惰性句柄 + inline 执行）；本模型统一为"入队即启"。旧测试里的执行时序断言 MUST 重写，退出码类断言不受影响（222 个例子全是纯函数，audit 2026-12-05）。语句式 `go` 还带来行为变化：旧 `spawn f()` 的 fire-and-forget 现在会在函数/`scope` 退出时被 join；确实要脱管 MUST 用句柄式 + `std.task.detach`。— §10
- **E-04 参数所有权。** 实参 MUST 全部按值进入任务帧；任务 MUST NOT 访问调用者栈上数据；捕获闭包的环境 MUST 复制进任务帧（`env_size`，§7）。裸指针只复制值（C-12）。— `[IR]`

## 5. 类型与所有权

**结论**：`Task[T]` 是仿射句柄：每个句柄 MUST 恰好被消费一次，控制流每条路径都要消费。

- **T-01 仿射。** `Task[T]` MUST NOT 实现 Copy/Clone，MUST NOT 有隐式 Drop；未消费的句柄 MUST 是编译错误（`task handle ... is never consumed; join, try_join, cancel or std.task.detach it`）。if/match/loop 的每条路径都要满足。— `[UI]`
- **T-02 类型形态。** `Task[T]` 是编译器内建类型（对应今天 `Ty::TaskHandle`）；`T` MUST 有确定布局；`Task[Void]` 合法；`Task[T]` MUST 可放进 struct/enum/数组/泛型容器；MUST NOT 参与 `==`/`!=`（沿用今天 TaskHandle 规则）。— `[UI]`
- **T-03 消费白名单。** 只有 `join`、`try_join`、`cancel`、`std.task.detach` 能消费句柄；消费后再用 MUST 是编译错误。— `[UI]`
- **T-04 方法语义。**

| 方法 | 签名 | 语义 | 消费 |
|---|---|---|---|
| `join` | `pub fn join(move self) -> T` | 阻塞当前 fiber 直到任务结束，取回结果并按值移交调用者；随后释放任务 | 是 |
| `try_join` | `pub fn try_join(move self) -> Option[T]` | 已结束返回 `Some(T)`；未结束则任务转后台、结果丢弃并返回 `Option.None`（不阻塞） | 是 |
| `cancel` | `pub fn cancel(move self) -> Void` | 置取消位并把任务转后台，结果丢弃；任务 MUST 在下一个取消检查点观察 `std.task.cancelled()` 并尽快退出 | 是 |
| `detach` | `std.task.detach[T](t: Task[T]) -> Void` | 显式脱管，结果丢弃；任务由运行时收尾 | 是 |

`std.task` 是这些原语的语言包装：`yield()`、`cancelled()`（查询当前任务，S3）、`detach(t)`；`join`/`try_join`/`cancel` 由编译器内建识别并 lower 到 §7 的 ABI。`std.task.detach` 的库函数体调用内部句柄方法（不对用户文档化），原因见 §11.2。读取 `try_join` 的返回值要求调用方模块 `use std.option.Option as Option`；只丢弃结果时不需要导入（§11.2）。

- **T-05 结果所有权。** `join` 返回的 `T` 归调用者，其 Drop 在调用者 fiber 执行；语句式任务、`detach`、`try_join` 未完成时丢弃的结果，MUST 在任务 fiber 退出前执行其 drop glue。— `[IR]` `[EXE]`
- **T-06 无跨任务借用。** 任务参数 MUST 完全拥有；语言没有用户级引用，跨任务共享只能走裸指针 + `unsafe`（C-12）；`&self` 接收者 MUST NOT 逃逸进任务（基线规则）。— `[UI]`
- **T-07 nursery 归属。** 每个运行中任务 MUST 恰好属于一个 nursery：语句式任务属于最近的 `scope`/函数体 nursery；句柄式任务属于句柄持有者（不挂 nursery）；`detach` 后归运行时全局。`scope` 退出后其挂载任务 MUST 全部结束。— `[EXE]` `[IR]`
- **T-08 跨函数传递。** 句柄 MAY 作为返回值/参数跨函数转移所有权（`.qi` 里就是普通类型 `Task[T]`）；接收方 MUST 消费它。— `[UI]` `[EXE]`
- **T-09 消费检测面（实现现状，2026-12-06 实测）。** borrowck 把 `join`/`cancel` 的接收者当作一次移动消费，沿既有的移动路径状态判定，因此 T-01/T-03 的"消费后再用"覆盖到字段/静态下标投影（`holder.task.join()`、`tasks[0].join()`）、跨函数返回值/归还（`let u = pass(t); u.join()`）、重新绑定（`let alias = t`）与聚合构造（`TaskPair { left: t }`）上的二次消费，报 `local ... was used after move` + `consumed here by join`，与 typeck 的 `task handle ... is used after it was already consumed or moved` 互补。动态下标（`tasks[index]`）不在此精确子集内，仍只走保守的"may have been moved on another control-flow path"路径。证据：`tests/codegen/fail/task_handle_projection_join_twice_build.ql`、`task_handle_array_projection_join_twice_build.ql`、`task_handle_returned_join_twice_build.ql`、`task_handle_rebind_after_join_build.ql`、`task_handle_consumed_into_aggregate_build.ql`。

```ql
fn start(n: Int) -> Task[Int] {
    return go work(n)      // 句柄所有权转移给调用者
}

fn main() -> Int {
    let t: Task[Int] = start(3)
    return t.join()
}
```

## 6. 编译器 lowering 面

| 层 | 必做 | 必删 |
|---|---|---|
| lexer | 加 `go`、`scope` 关键字 | S2 删 `async`/`await`/`spawn`/`for await` 词法 |
| AST | `ExprKind::Go(Call)`、`StmtKind::Scope(Block)` | `UnaryOp::Await/Spawn`（`crates/ql-ast/src/expr.rs:147-148`）、`Function.is_async`（`items.rs:75`）、`For.is_await`（`stmt.rs:48`） |
| HIR | `GoCall`/`Scope` 节点 | `Function.is_async`（`crates/ql-hir/src/node.rs:180`）、`For.is_await`（`body.rs:40`、`lower.rs:75,371`） |
| typeck | `Task[T]` 表示、仿射消费数据流、`go` 只接调用、`scope` 值、内建方法、nursery 归属 | 染色规则（`typing.rs:900,1473-1503,4748`、`trait_impls.rs:448`）、`ffi.rs:365`、`drop_impl.rs:563`、`resolver.rs:283` |
| analysis | runtime requirements 输出 `qlrt_task_*`/`qlrt_scope_*` | `runtime.rs:88-89,198-201` 的 async capability 采集 |
| MIR | `go` → 拷帧 + spawn（句柄式 `qlrt_task_spawn` / 语句式 `qlrt_scope_spawn`）；`join` → `qlrt_task_join` + free；`scope` → enter/exit + 局部句柄表；drop/清理顺序 | `is_await` 透传（`mir/src/decl.rs:108`、`lower.rs:1399,1419`、`render.rs:228,233`） |
| codegen | 每个可被 `go` 调用的函数生成 `__task_body` thunk（读 env、调函数、写 out、丢弃时跑 drop glue）；`go` 站点只构造 env 并调 ABI（句柄式 `qlrt_task_spawn`，语句式 `qlrt_scope_spawn`）；IR MUST 输出 `declare @qlrt_task_*` 而不是内联定义 | 整套 async 机器（`emitter.rs:1357-1413,8170-8530,8817`、`layout.rs:119-121,247,351`、`abi.rs:94-102`、`render_program_runtime_support`） |
| project | 生成 `.qi` 时不再输出 `async ` 前缀（`crates/ql-project/src/render.rs:362`） | — |
| runtime | 真调度器 + `switch.S` + 栈池；capability 改为 Fiber/Scope/Join | `hook.rs` 6 变体、`capability.rs:7-11` 4 能力、`executor.rs` 的 `InlineExecutor`/`ReadyJoinHandle` |
| driver | `fn main` 统一入口 | `build.rs:531` 的 async main 判定 |
| LSP/fmt | `go`/`scope` 的高亮与排版 | async/await/spawn 完成项、语义 token、格式化分支 |

IR 金样合同：S1 新增 `tests/codegen/pass/concurrency_*.ll`，产物里 MUST 只有 `declare @qlrt_task_*` / `declare @qlrt_scope_*` 与 thunk；MUST NOT 再出现 `define ptr @qlrt_async_*` 这类内联运行时。

## 7. 运行时 ABI

**结论**：并发原语共 **58** 个 C ABI 符号，由 `ql-runtime` 导出、codegen 只声明：15 个 fiber 任务/作用域符号（12 个 `qlrt_task_*` + 3 个 `qlrt_scope_*`，v1.2，见下表）、9 个通道符号（`qlrt_chan_*`，v1.3）、11 个原子符号（`qlrt_atomic_*`，v1.3）、5 个受控阻塞 worker 符号（`qlrt_thread_*`，v1.3；S4.2 追加 `qlrt_thread_spawn_blocking_borrowed`）、12 个文件 I/O 符号（`qlrt_io_*`，v1.4 的 10 个 + v1.6 追加 2 个诊断符号，见 §7.4）与 6 个 MMIO 符号（`qlrt_mmio_*`，v1.5，见 §7.5）。通道、原子与文件句柄**不是语言内建类型**：语言层没有 `Ty::Chan`/`Ty::Atomic`/`Ty::AsyncFile`，也没有泛型 `Drop`，因此以 stdlib 泛型包 + 不透明 heap 句柄的形式落在 `std.chan`/`std.atomic`/`std.io.AsyncFile`；M:1 调度模型（S-05）与 §8 的语义不变。

- **A-01 稳定性。** 下表是 ABI v1.2 的 15 个 fiber 符号（v1.1 + S3 新增的 `qlrt_task_detach`）；v1.3 新增的通道/原子/worker 符号在 §7.1–§7.3，命名空间分别是 `qlrt_chan_*`/`qlrt_atomic_*`/`qlrt_thread_*`；v1.4 新增的 10 个文件 I/O 符号在 §7.4、v1.5 新增的 6 个 MMIO 符号在 §7.5、v1.6 新增的 2 个 I/O 诊断符号在 §7.4，既有 56 个符号签名与语义不变（append-only）。S1 冻结后改签名 = 改模型（§14）；新增符号 MUST 用 `qlrt_task_*`/`qlrt_scope_*` 命名空间且不得改变既有语义。上下文切换内部函数 `qlrt_task_switch` 不是 ABI。
- **A-02 约定。** 所有符号 `extern "C"`、`#[no_mangle]`；panic MUST NOT 跨 fiber 边界展开（跨边界即 abort）；指针参数 MUST 非空。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_task_spawn` | `*mut QlTask (thunk: extern "C" fn(*mut u8, *mut u8), env: *const u8, env_size: usize, out_size: usize, stack_size: usize)` | 创建 **detached** 任务：复制 `env` 进任务帧、按 `stack_size`（0 = 默认 16 KiB）分配栈、入就绪队列；句柄归调用方，需 `join` + `free`（句柄式 `go`） |
| `qlrt_scope_spawn` | 同 `qlrt_task_spawn` | 创建任务并挂到最内层 nursery，由 `qlrt_scope_exit` 负责 join + free（语句式 `go`）；没有活动作用域时 trap；不得再手动 `qlrt_task_free` |
| `qlrt_task_join` | `*mut u8 (*mut QlTask)` | 阻塞当前 fiber 直到目标任务结束，返回结果缓冲 |
| `qlrt_task_try_join` | `bool (*mut QlTask)` | 非阻塞轮询是否结束 |
| `qlrt_task_result` | `*mut u8 (*mut QlTask)` | 取结果缓冲 |
| `qlrt_task_free` | `void (*mut QlTask)` | 释放任务记录与栈 |
| `qlrt_task_cancel` | `void (*mut QlTask)` | 置取消位（协作式） |
| `qlrt_task_cancelled` | `bool (*mut QlTask)` | 查询取消位；根 fiber 没有任务记录，传 null 返回 false |
| `qlrt_task_detach` | `void (*mut QlTask)` | 把任务转后台：摘下 nursery、结果丢弃，结束后由运行时释放记录/栈/结果缓冲；`try_join` 未完成分支、`cancel` 的后半、`std.task.detach` 共用；已 detach / 已 join 的句柄 trap |
| `qlrt_task_yield` | `void ()` | 当前 fiber 让出，回就绪队列尾 |
| `qlrt_task_self` | `*mut QlTask ()` | 当前任务 |
| `qlrt_task_park` | `void ()` | 当前 fiber 阻塞，等 `wake` |
| `qlrt_task_wake` | `void (*mut QlTask)` | 唤醒被 park 的任务 |
| `qlrt_scope_enter` | `void ()` | 压入 nursery，之后语句式 `go` 挂到这里 |
| `qlrt_scope_exit` | `void ()` | join 本 nursery 全部挂载任务后弹出 |

- **A-04 链接方式（S1.5 接线，实测于 2026-12-06）。** codegen 对 15 个符号只发 `declare`，不在产物里内联运行时；可执行产物必须把 `ql-runtime` 的静态库交给链接器：`ql build/run/test <path> --link-input <libql_runtime.a>`（可重复，路径按调用目录解析）。`crates/ql-runtime` 的 `crate-type` 同时是 `["rlib", "staticlib"]`（Rust 侧仍按 rlib 依赖）。Windows 上 `ql-runtime` 的 staticlib 是 `x86_64-pc-windows-gnu` ABI（需 `rustup target add x86_64-pc-windows-gnu`）；driver 在存在外部链接输入时自动追加 `ws2_32`/`userenv`/`bcrypt`/`ntdll` 等 Rust std 需要的系统库，纯 QL 链接行为不变。没传 `--link-input` 时链接期报 `undefined symbol: qlrt_task_*`，不会退化成同步调用。

- **A-03 绑定与所有权。** `join` = `qlrt_task_join` + 读结果 + `qlrt_task_free`；`try_join` 未完成时 = `qlrt_task_try_join` 为假 → 转后台；`cancel` = `qlrt_task_cancel` + 转后台；`detach` = 转后台。转后台任务 MUST 在结束后由运行时释放记录、栈与结果缓冲。语句式任务由 `qlrt_scope_exit` 统一 join + free，调用方 MUST NOT 再手动 `qlrt_task_free`（S0 对挂靠 scope 的任务 free 会 trap）。`env` 与结果缓冲归任务所有；`join` 把结果所有权移交给调用者后任务即释放；栈归任务，`qlrt_task_free` 归还栈池。
- **A-05 通道/原子/worker 句柄规则（v1.3）。** 通道句柄：`send` 按值复制入队、`recv` 按值复制出队（`chan[T]` 的元素是复制语义）；句柄 MUST NOT 在 QL 层复制（复制句柄会 double free，文档约定禁止）；`free` MUST 在 `close` 之后调用且等待者已退出，否则 trap。原子单元：单元本身是堆分配、可跨线程原子访问（happens-before 由内存序建立），但 `free` MUST 由分配线程在线程退出前完成；魔数/宽度/内存序校验失败一律 trap。worker 作业：`qlrt_thread_spawn_blocking` 返回的 id 由 `qlrt_thread_wait` 消费并回收，未知 id 返回 1；`env` 所有权随作业移交并在完成后释放；worker 不运行 fiber、不持有任务指针。**任务句柄仍严格线程亲和**：跨线程 `join`/`free`/`wake` 按 owner epoch 校验 trap。

### 7.1 通道 ABI（v1.3，实测于 2026-12-06）

**结论**：有界 FIFO 通道，容量 0 表示会合通道；发送/接收在无法立即完成时阻塞**调用上下文**
（fiber 走 `block_current`，根上下文走 `block_root`，因此 `main` 里阻塞收发是合法路径，
不会触发 `qlrt_task_park` 的根上下文 trap）。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_chan_new` | `*mut u8 (elem_size: usize, capacity: usize)` | 分配通道。`elem_size` MUST 在 `1..=4096`，`capacity` MUST `<= 1<<20`（越界 trap）；返回不透明句柄 |
| `qlrt_chan_send` | `i32 (*mut u8, value: *const u8)` | 复制 `elem_size` 字节入队；缓冲满时阻塞直到有空间；返 0 = 已入队、1 = 通道已关闭（MUST NOT 入队） |
| `qlrt_chan_recv` | `*mut u8 (*mut u8)` | 取出一个元素并复制到本线程的接收缓冲，返回其地址（下次同线程通道调用前有效）；空且未关时阻塞；关闭且空返 null |
| `qlrt_chan_try_send` | `i32 (*mut u8, *const u8)` | 0 = 已入队、1 = 已关闭、2 = 当前不可发送（would-block；会合通道无等待接收者时为 2） |
| `qlrt_chan_try_recv` | `*mut u8 (*mut u8)` | null = 当前没有值（would-block 或已关闭且空，对 `Option[T]` 等价） |
| `qlrt_chan_close` | `void (*mut u8)` | 幂等置关闭位并唤醒全部等待者；缓冲中剩余元素仍可 `recv` |
| `qlrt_chan_free` | `void (*mut u8)` | 释放通道；**未先 `close` 时 trap**（`qlrt_chan_free: channel is still open; ...`），仍有等待者时同样 trap |
| `qlrt_chan_capacity` | `usize (*mut u8)` | 设计容量（会合通道为 0） |
| `qlrt_chan_len` | `usize (*mut u8)` | 当前缓冲元素数（会合通道恒为 0） |

- **CH-01 FIFO 与所有权。** 通道只有一个 FIFO；发送按值复制，接收方拿到副本（`chan[T]` 的
  `T` 是 `Copy` 风格的按值语义）。通道句柄与元素所有权约定见 A-05。
- **CH-02 关闭。** 关闭后 `send` 失败（返回 false）、`recv` 先排空再返回 `None`、`try_*` 报
  已关闭。没有自动关闭：语言层没有泛型 `Drop`，`chan[T]` 的释放是显式的
  `free(move self)`（内部先 `close`）。`chan[T]` **不可复制**是文档约定（结构体本身可复制，
  复制句柄会 double free）。
- **CH-03 阻塞与死锁。** 发送/接收是 S-06 调度点；阻塞时运行时把等待者登记到通道，并在
  凑齐 FIFO 语义后唤醒。所有上下文都堵在同线程通道上时，运行时在 1 s 耐心窗口后带提示
  abort（`deadlock: ... all N blocked context(s) are waiting on channels ...`）。等待由其它
  线程推进的通道（例如受控 worker/跨线程投递）时按 S-10 处理，不算死锁。

### 7.2 原子 ABI（v1.3，实测于 2026-12-06）

**结论**：原子单元是**堆单元**（`std.atomic` 只持有 `*mut U8`），因为语言层拒绝对
`&self.field` 取址，无法把字段交给原子指令。内存序用 `Int` 传递，五档且数值稳定。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_atomic_alloc` | `*mut u8 (bytes: usize)` | 分配零初始化单元（1..=4096 字节；16 字节头 + 8 字节对齐数据区） |
| `qlrt_atomic_free` | `void (*mut u8)` | 释放单元 |
| `qlrt_atomic_load_i64` | `i64 (*mut u8, order: i32)` | 读 8 字节 |
| `qlrt_atomic_store_i64` | `void (*mut u8, value: i64, order: i32)` | 写 8 字节 |
| `qlrt_atomic_fetch_add_i64` | `i64 (*mut u8, delta: i64, order: i32)` | 原子加，返回**旧值** |
| `qlrt_atomic_compare_exchange_i64` | `i64 (*mut u8, expected: i64, desired: i64, success: i32, failure: i32)` | 成功则写 `desired`；返回**旧值**（等于 `expected` 即成功） |
| `qlrt_atomic_load_u8` / `qlrt_atomic_store_u8` | `u8 (*mut u8, order)` / `void (*mut u8, u8, order)` | 1 字节单元 |
| `qlrt_atomic_load_ptr` / `qlrt_atomic_store_ptr` | `*mut u8 (*mut u8, order)` / `void (*mut u8, *mut u8, order)` | 指针宽度单元 |
| `qlrt_atomic_fence` | `void (order: i32)` | 栅栏；0=relaxed 合法且为 no-op（C++ `atomic_thread_fence` 语义），1..=4 映射到对应栅栏 |

- **AT-01 内存序编码。** `0 = relaxed`、`1 = acquire`、`2 = release`、`3 = acq_rel`、
  `4 = seq_cst`；stdlib 的默认顺序是 `4`（顺序一致），弱序只有显式 `*_with(order)` 才拿到。
  load 只接受 0/1/4，store 只接受 0/2/4，compare-exchange 的失败序不得强于成功序；越界或
  非法组合在 ABI 边界 trap（不静默降级）。`qlrt_atomic_fence` 是例外中的“全部合法”：
  五档都接受，`0 = relaxed` 按 C++ 语义是 no-op（对齐 `atomic_thread_fence(Relaxed)`），
  `1..=4` 映射到对应栅栏；非法序仍然 trap（2026-12-08 修：实现
  `crates/ql-runtime/src/fiber/atomic.rs` 对 order 0 提前返回，分支 `2f1e75db`、合入 main 的
  `0e2e7eaa`；回归 `crates/ql-runtime/tests/chan_atomic_thread.rs` 覆盖五档栅栏并用子进程探针
  钉住 order 9 的 trap 诊断，stdlib `atomic_edges.ql` 同步口径）。没有 通用 `volatile` 语义
  （S5.3a 只以 `std.mmio` 的 6 个符号落地了 MMIO 读写，语言级 `volatile` 仍不做）。
- **AT-02 happens-before。** 所有操作遵守 §8.2 的运行时内存规则：原子操作本身不 park、
  不经过调度器，可在根上下文与 fiber 里无条件使用；跨线程对同一单元的原子访问是安全的，
  但 `free` 必须由分配者在线程退出前完成。
- **AT-03 句柄校验。** 每次访问校验 16 字节头的魔数与数据宽度（拿 8 字节句柄去 `load` 1 字节
  单元会 trap），不做静默越界。

### 7.3 受控阻塞 worker ABI（v1.3，实测于 2026-12-06；S4.2 追加 borrowed 入口，实测于 2026-12-07）

**结论**：S4.0 的"外部等待"用固定大小的受控阻塞 worker 池实现；worker **不跑 fiber**，
只执行宿主阻塞操作并把完成包投递回 owner 线程的队列（不做 work stealing，不扩 M:N）。
S4.0 时语言层还没有函数值，QL 侧唯一用户可见原语是 `std.thread.sleep(ms)`；S4.2 起
QL 函数值可以直接作为裸 C 函数指针传给 extern（形参类型 `(*mut U8) -> Void`），
ABI 侧因此补了借用式入口 `qlrt_thread_spawn_blocking_borrowed`，并以
`std.task.spawn_blocking(fn, env)` / `std.task.join_blocking(job)` 暴露给用户（见 §11.4）。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_thread_sleep` | `void (millis: u64)` | 在 worker 上睡眠，调用上下文 park 直到完成包到达（S-10） |
| `qlrt_thread_spawn_blocking` | `u64 (function: extern "C" fn(*mut u8), env: *mut u8, env_size: usize)` | 投递任意 thunk 到 worker 池，`env` 所有权移交（完成后释放） |
| `qlrt_thread_spawn_blocking_borrowed` | `u64 (function: extern "C-unwind" fn(*mut u8), env: *mut u8)` | S4.2：借用式投递；`env` 归调用方（不释放、不复制）；thunk 允许 unwind 且 panic 在 worker 上被隔离 |
| `qlrt_thread_wait` | `i32 (job_id: u64)` | 等待作业完成；0 = 完成、1 = 未知/已回收 id |
| `qlrt_thread_workers` | `usize ()` | 当前池大小（`available_parallelism` 夹到 2..=4） |

- **TH-01 owner 线程与唤醒。** 每个作业记录所属 owner 的 epoch；worker 完成后只把
  "唤醒目标"投递到该 owner 的队列（Mutex+Condvar），owner 在 park/yield 时排空队列并唤醒
  对应任务。跨线程绝不直接解引用任务指针。-- `[RT]`
- **TH-02 错误。** 池不可用、作业记录丢失、`env_size > 0` 但 `env` 为 null 都是确定文本 trap；
  `qlrt_thread_wait` 对未知 id 返回 1 而不是 abort。
- **TH-03 panic 隔离（A-02 在 worker 上的落点）。** worker 上的 panic MUST 在 worker 边界被
  `catch_unwind` 拦截，MUST NOT 展开到 owner 栈；`qlrt_thread_wait` 看到 panic 结局时 MUST
  以确定文本 trap（`the blocking job panicked on its worker thread`）。隔离后池 MUST 继续服务
  后续作业（worker 线程不因单个作业 panic 退出）。-- `[RT]`
- **TH-04 借用 env 与 join 顺序。** borrowed 入口的 `env` 借用语义由调用方保证（活到
  `qlrt_thread_wait` 返回）；作业完成记录 MUST 在 `wait` 成功时回收，且回收顺序跟随每个作业
  自己的完成事件，而不是派发顺序；`wait` 只允许派发它的 owner 线程调用（其它线程 trap）。-- `[RT]`

### 7.4 文件 I/O ABI（v1.4 + v1.6 worker 路由，Windows IOCP；实测于 2026-12-07）

**结论**：S4.3 用**方案 B（加法式）**给 `std.io` 增加 `AsyncFile`，不改旧 `File`——旧 `File`
仍是 C stdio 同步实现，旧代码零改动。`AsyncFile` 的读/写把 `OVERLAPPED` 投递到
`CreateIoCompletionPort` 关联的完成端口，**没有 reactor 线程**：owner 线程在“没有可运行
上下文、且有 I/O 在途”时亲自 `GetQueuedCompletionStatus`；完成包只做 `deliver_wake`，
**绝不在完成回调里切栈**（S-10：外部等待不算死锁）。文件句柄**不是语言内建类型**：语言层
没有 `Ty::AsyncFile`，也没有泛型 `Drop`，因此以 `std.io.AsyncFile` + 不透明 heap 句柄的
形式落地，释放由析构体显式完成。**v1.6 起**：`capacity ≥` 阈值（默认 1 MiB）的 `read`
在提交前改由既有有界受控 worker 池执行 `ReadFile`（IO-06），owner 只 park 等完成包，
不再承担内核→用户缓冲拷贝；≤ 阈值仍走 inline 快路径。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_io_open` | `*mut u8 (path: *const u16, mode: i32)` | 打开文件、关联完成端口，返回不透明句柄；`path` 是 NUL 结尾 UTF-16（上限 32768 码元），`mode`：0 读 / 1 写+截断 / 2 追加（写/追加也带读权限，seek 后可读）；失败返回 null |
| `qlrt_io_read` | `i64 (*mut u8, buffer: *mut u8, capacity: i64)` | 异步读：返回字节数、`0` = EOF、`-1` 失败、`-2` 取消；`capacity == 0` 直接返回 0，读越过 EOF 同样归 0 |
| `qlrt_io_write` | `i64 (*mut u8, buffer: *const u8, length: i64)` | 异步写：返回写入字节数、`-1` 失败、`-2` 取消；`length == 0` 返回 0；追加模式每次写都从当时的文件末尾开始 |
| `qlrt_io_seek` | `i64 (*mut u8, offset: i64, whence: i32)` | 只改运行时维护的 `position`（0 = 起 / 1 = 当前 / 2 = 末尾），不发 `SetFilePointer`、不等待在途 I/O；返回新位置，`-1` 失败（whence = 2 时用 `GetFileSizeEx` 取长度） |
| `qlrt_io_size` | `i64 (*mut u8)` | `GetFileSizeEx`；失败 `-1` |
| `qlrt_io_flush` | `i64 (*mut u8)` | `FlushFileBuffers`（**同步等待**，不进完成端口）；0 / `-1` |
| `qlrt_io_pending` | `i64 (*mut u8)` | 该对象上的在途操作数（诊断用）：IOCP 后端一次 `read`/`write` 挂起时为 1，同步后端恒 0 |
| `qlrt_io_cancel` | `i64 (*mut u8)` | `CancelIoEx`（null `OVERLAPPED` = 取消该句柄上全部在途请求）；被取消的操作以 `-2` 完成；0 = 请求已提交（含没有在途操作时）、`-1` 失败 |
| `qlrt_io_close` | `i64 (*mut u8)` | 回收文件对象、`CloseHandle` 并释放记录；**仍有在途 I/O 时是可读 trap**（先 `cancel` 并等挂起 fiber 返回再 close），重复 close 同样 trap；成功 0 / 失败 -1 |
| `qlrt_io_backend` | `i32 ()` | 1 = IOCP reactor、0 = 同步兜底（`ql runtime` / `std.io.async_backend` 用） |
| `qlrt_io_worker_threshold` | `i64 ()` | **v1.6**：大缓冲读的 worker 路由阈值（字节），默认 1 MiB；环境变量 `QL_RT_IO_WORKER_THRESHOLD` 覆盖，`0` = 禁用（全部 inline）。只读诊断，不改变既有调用语义 |
| `qlrt_io_worker_reads` | `u64 ()` | **v1.6**：自进程启动以来由 worker 池执行的 `read` 次数（诊断/测试用；同步后端与 `0` 阈值下恒 0） |

- **IO-01 平台可用性（重要）。** IOCP 后端只在 `#[cfg(all(windows, feature = "reactor"))]`
  下编译（`crates/ql-runtime` 默认开启 `reactor`）；其它构建（Linux/macOS，或显式关掉
  reactor）编译**同一组符号的同步实现**（`std::fs` 基于，走 `sync_backend`），签名与返回值
  语义不变，只是没有并发收益；`bare`（Plan P4）不提供这些符号。**Windows 之外的 reactor
  （Linux epoll/io_uring）留到 P4**，因此 `AsyncFile` 今天在 Linux 上是“正确但不异步”的。
  能力采集把 `qlrt_io_*` 识别成 capability `fiber-io`，`ql runtime` 输出对应
  `runtime requirement`。
- **IO-02 完成时序（2026-12-07 实测订正）。** 句柄关联完成端口后立刻打开
  `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`：`ReadFile`/`WriteFile` 直接返回 TRUE 的操作
  **不投递完成包**，只有 `ERROR_IO_PENDING` 才把在途计数 +1 并 `sched::block_on_io`。
  但这只省掉「完成包 + 调度器往返」，**提交阶段并不零阻塞**：`ReadFile` 在把请求交给
  内核时可能先在调用线程上同步拷贝缓冲区（缓存页命中、或大缓冲的内联拷贝），完成或
  挂起之后才返回。实测（`target/afprobe`，单次读，读发生在 fiber 内）：512 MiB 该
  fiber 停顿 **154–167 ms**（同线程 ticker 的 `max_gap` 129–156 ms）、64 MiB
  **17–19 ms**、4 KiB **1–2 ms**；同机改走 `spawn_blocking` 读 512 MiB 时 ticker
  `max_gap` 仅 1 ms（完全让出）。所以 `AsyncFile.read` 的准确契约是「结果异步交付、
  提交可能同步阻塞」；**v1.6 起** `capacity >= 阈值` 的大读在 owner 线程上根本不调
  `ReadFile`（见 IO-06），inline 快路径只承载写与 ≤ 阈值的小读。**ABI v1.5 → v1.6
  仅新增 2 个诊断符号**（58 个）。
  收包侧 `GetOverlappedResult` 读结果后推进 `position`、在途计数 -1、
  `deliver_wake` 对应 fiber；另注意**完成包收取时机**：pump 只在没有任何可运行上下文时
  才 `GetQueuedCompletionStatus`，与纯计算 fiber 并发时完成包可能迟迟不取（§11.5 表第
  4 行），所以「异步完成」也不等于「完成延迟可控」。一次 pump 的等待上限是
  `PUMP_SLICE`（2 ms），避免 I/O 等待饿死通道/worker 分支。
- **IO-03 一次一个在途操作、句柄线程亲和。** `AsyncFile` 在 QL 侧是 move-only 所有者类型，
  同一时刻不可能有两个上下文合法操作同一句柄；完成回调据此无条件写回 `position`。文件
  记录的 `owner_epoch` 在 `open` 时写入，跨线程使用会以可读文本 trap（与任务句柄同一套
  owner epoch 校验）；将来若要多路并发共享句柄，需要在这里加锁（当前不做）。
- **IO-04 取消与超时。** `cancel` 用 `CancelIoEx`，被取消的操作以 `-2` 完成，QL 侧映射成
  `IoError.Cancelled`（`code()` = 11）。所有上下文都阻塞在文件 I/O 上时，`take_next` 用
  `QL_RT_IO_TIMEOUT_MS`（默认 30000 ms）做耐心上限，超时以可读 trap 报错
  （`all N blocked context(s) are waiting on file I/O ...`）而不是无声挂起；通道（1 s）与
  worker（S-10）的等待优先于 I/O 面。
- **IO-05 错误编码。** 运行时只回 `-1`/`-2`/非负值，不泄漏 Win32 错误码；QL 表面把 `-1`
  映射成调用方给的操作名（`IoError.Read` 等）、`-2` 映射成 `IoError.Cancelled`；需要
  errno 的话由 `std.io` 以后自己扩展（当前不塞）。
- **IO-06 大缓冲读的 worker 路由（v1.6）。** `capacity ≥ DEFAULT_WORKER_READ_THRESHOLD_BYTES`
  （`crates/ql-runtime/src/fiber/io.rs`，默认 1 MiB，`QL_RT_IO_WORKER_THRESHOLD` 覆盖、
  `0` 禁用）的 `read` 走**既有有界受控 worker 池**（`qlrt_thread_*` 背后的
  `fiber/thread.rs` 池）：fiber 在当前栈帧里备好一个 `WorkerReadJob`（文件句柄、缓冲指针、
  容量、结果槽），作为 `env` 借给 `qlrt_thread_spawn_blocking_borrowed`，然后
  `qlrt_thread_wait` 经 `sched::block_on_worker` park 到作业完成；worker 里对 `position`
  做一次 `ReadFile`，结果写回 job，完成事件投递到 owner 的唤醒队列，owner 在 `pump` 里
  resume 该 fiber。**不无界开线程**：池子大小与排队语义完全复用现有限制（2–4 个线程、
  `mpsc` 队列积压排队），大读不会把线程数顶上去。`capacity < 阈值`、同步后端、或 `0`
  阈值时完全走原来的 inline 路径，行为与 v1.4/v1.5 逐字节一致。worker 读也占用“一次一个
  在途操作”的同一约束（IO-03）；**close/析构**在 worker 在途时是**可读 trap**
  （`qlrt_io_close: N I/O operation(s) still pending; call cancel and wait for the waiting
  fiber to finish before closing`，与 IO-03/§11.5 的“先等挂起 fiber 返回再 close”一致，
  绝不 UAF）：worker 读在 `pending` 里计数，`close` 看到 `pending > 0` 即 trap，错误映射
  仍只有 `-1`/`-2`。

### 7.5 MMIO ABI（v1.5，hosted 与 `bare` 共用；实测于 2026-12-07）

**结论**：S5.3a-MMIO 为 `std.mmio` 增加 6 个 volatile 访问符号。地址统一用 `Int`（i64），
每次调用**恰好一次** volatile 访问（不合并、不缓存、不跨界重排）；运行时**不校验**地址——
B-01 只要求目标平台有 volatile MMIO，越界或非设备地址是调用方的责任。这 6 个符号不依赖
调度器，hosted 与 `bare` 构建导出同一份实现（`crates/ql-runtime/src/mmio.rs`，只依赖
`core::ptr` 的 `read_volatile`/`write_volatile`），因此也不参与 feature 分支。

| 符号 | C 签名 | 语义 |
|---|---|---|
| `qlrt_mmio_read8` | `u8 (addr: i64)` | `read_volatile(addr as *const u8)` |
| `qlrt_mmio_read16` | `u16 (addr: i64)` | `read_volatile(addr as *const u16)`；地址须 2 字节对齐，否则是未定义行为 |
| `qlrt_mmio_read32` | `u32 (addr: i64)` | `read_volatile(addr as *const u32)`；地址须 4 字节对齐，否则是未定义行为 |
| `qlrt_mmio_write8` | `void (addr: i64, value: u8)` | `write_volatile(addr as *mut u8, value)` |
| `qlrt_mmio_write16` | `void (addr: i64, value: u16)` | `write_volatile(addr as *mut u16, value)`；地址须 2 字节对齐 |
| `qlrt_mmio_write32` | `void (addr: i64, value: u32)` | `write_volatile(addr as *mut u32, value)`；地址须 4 字节对齐 |

- **A-06 边界。** `std.mmio` 不改变 `unsafe` 边界：包里只有 `extern "c"` 声明与薄转发，
  取地址仍必须 `(unsafe { &cell }) as Int`；这 6 个符号由既有的自动链接机制按需构建/链入
  `libql_runtime.a`，`--link-input` 仍可显式指定。codegen 零改动（`declare` 由 `.qi`/extern
  声明照常生成，volatile 语义在运行时一侧）。
- **裸机侧。** `ql-driver` 的 bare 能力白名单包含 `Mmio`（6 个符号 hosted/bare 共用），
  但 Cortex-M3 上的真实设备访问、ISR 唤醒与 QEMU 验收属 S5.3b，不在本切片内。

## 8. 栈、内存、调度与取消

### 8.1 栈

- **S-01 固定栈。** 每个任务 MUST 有独立固定大小栈，MUST NOT 增长；主 fiber 用 OS 栈。默认 16 KiB（64 位桌面）、8 KiB（32 位）、1–2 KiB（MCU，§9）；`stack_size` 参数可覆盖，构建标志 `--task-stack-size` MAY 改全局默认。— `[RT]`
- **S-02 fail-closed。** 栈溢出 MUST 被检测并终止进程（OS 用 guard page，MCU 用 MPU/canary 或栈池边界），MUST NOT 静默写坏相邻栈；栈池耗尽同样 MUST abort（`go` 没有失败通道）。— `[RT]`

### 8.2 内存

- **S-03 栈池与无扫描。** 运行时 SHOULD 复用已释放栈；任务记录/结果缓冲从堆分配（MCU 可为静态池）；运行时 MUST NOT 扫描 fiber 栈——任务之间没有引用，内存安全由"参数按值 + 无用户引用"保证，每任务固定成本 = 栈 + 少量记录。

### 8.3 调度与取消

- **S-05 M:1。** v1 MUST 在单个 OS 线程运行全部任务（`main` 所在线程）；就绪队列 FIFO；无优先级、无公平性保证。
- **S-06 调度点。** 仅这些位置 MUST 可切换：`join`（阻塞）、`std.task.yield()`、`park`、S4 起的阻塞 I/O、`scope` 退出 join、S3 起的可选 tick。`go` MUST NOT 是调度点（E-01）。
- **S-07 抢占。** v1 MUST NOT 依赖抢占；S3 MAY 提供平台 tick 抢占（默认关），开启后 MUST 只保证“CPU 密集任务最终被切”，不保证时限与公平。
- **S-08 死锁。** 所有 fiber 都 blocked 且就绪队列为空时，运行时 MUST 带诊断 abort（S3；S0 可先 abort 不带诊断），MUST NOT 挂死无输出。
- **S-09 协作式取消。** `cancel` 只置位；任务 MUST 自己在检查点（循环、阻塞原语前后、S3 起的 `std.task.cancelled()`）观察并返回；运行时 MUST NOT 强制终止、展开或覆盖任务栈。取消即转后台（T-04），不再被 nursery 等待；进程退出时仍在跑的 detach/取消任务 MUST 被直接终止（无 unwind）。
- **S-10 外部等待不是死锁。** 上下文（根或 fiber）等待由一个线程之外的执行体推进的完成事件时（S4 起：受控阻塞 worker、阻塞 I/O/reactor 的完成包），运行时 MUST 阻塞 OS 线程等待该事件，MUST NOT 报告死锁；死锁判定只在就绪队列为空、本线程没有在线的外部等待者、也没有可等待的完成事件时成立。通道等待若全部堵在本线程且没有外部推进方，运行时 SHOULD 在有限耐心窗口（当前 1 s）后带提示 abort，而不是无限挂起。-- `[RT]`

## 9. 裸机计划（S5）

**结论**：同一模型、同一 ABI、静态栈池，不做线程。

- **B-01 前提。** 目标 MUST 有：volatile MMIO（写寄存器）、关中断临界区原子性、`panic=abort`、可由链接脚本放置的静态段、启动代码。缺任一项 MUST 明确列为该 MCU 不支持。
- **B-02 栈。** 栈池 MUST 是链接脚本里固定大小的静态数组，任务数上限 = 池槽数；每栈 1–2 KiB；溢出靠 MPU 保护或哨兵检查，MUST fail-closed。
- **B-03 切换。** `switch.S` 用 PendSV（Cortex-M）或等价异常进入，保存 r4–r11 + LR；中断 MUST 能 `qlrt_task_wake` 被 park 的任务，唤醒 MUST 延迟到 PendSV 执行。
- **B-04 约束。** `go` MUST 只在任务上下文调用，ISR 里 MUST NOT `go`（只 wake）；浮点 MUST 明确保存策略（默认不保存，用 FPU lazy stacking 或整数路径）；无堆时任务记录/结果缓冲 MUST 来自静态池。
- **B-05 验收。** QEMU Cortex-M3 + semihosting：两个任务交替打印 10 轮、一个 SysTick 例子、一个 ISR wake 例子；ABI 冒烟进 `cargo test`。— `[S5]`

## 10. 迁移

**结论**：222 个旧例子 + 73 个 IR 金样是主工作量；机械部分靠 codemod，语义部分必须人工。

### 10.1 机械改写规则

| 旧写法 | 新写法 | 规模（实测） |
|---|---|---|
| `async fn f` | `fn f` | 532 处定义 / 222 例（audit 2026-12-05） |
| `await f(x)` | `f(x)`（顺序语义不变） | 992 处（audit） |
| `await t` / `await field` | `t.join()` | 含在上行 |
| `spawn f(x)`（当语句） | `go f(x);` | 18 处（audit） |
| `spawn H`（H 是已存在句柄） | 删 `spawn`，把 `go` 上移到 H 的创建点 | 108 处 / 72 文件（audit） |
| `spawn helper()`（返回 `Task`） | 删 `spawn`；`go` 移进 helper 的创建点 | 22 处 / 15 文件（audit） |
| `for await v in c`（元素不是任务） | `for v in c` | 26 处（audit） |
| `for await t in c`（元素是 `Task`） | `for t in c { let v = t.join() }` | 39 处（audit，需逐点判型） |
| `async fn main` | `fn main` | 222 例全量（221 个 `async fn main` + 1 个 `async unsafe fn main`，**实测于 2026-12-06**） |
| `.qi` 的 `async ` 前缀 | 删除该行（`render.rs:362`） | 1 处生产代码 |
| async 规则/拒绝分支 | 删除（`ffi.rs:365`、`drop_impl.rs:563`、`typing.rs` 染色） | 4 处生产代码 |

文件级分类（`asyncaudit`，2026-12-05）：**102 个纯机械**、**120 个需人工语义决策**（`spawn-of-stored-handle` 72、`for-await-type-unresolved` 31、`spawn-helper-adopt` 15、`async-fn-returns-Task` 13 等，多标签）。

### 10.2 语义上必须重录的部分

- **执行时序**：旧 `spawn` 立即同步执行、旧惰性句柄在首次 `await` 才执行（探针 `spawn` 打印 A1BC / 惰性打印 AB2C，audit 2026-12-05）；新模型统一 eager。断言"body 在 X 时刻才跑"的测试 MUST 重写。旧 `qlrt_task_result_release` 在每次 `await` 后释放，新模型由 `join`/运行时所有权决定，相关断言 MUST 重录。
- **IR 金样**：S2 已删除全部含旧钩子的 `.ll` 金样（2026-12-06 实测：`tests/codegen/**/*.ll` 共 107 份，含 `@qlrt_task_await` 的 0 份；8 份含 `@qlrt_*` 引用、共 96 处，均为 `concurrency_*` 新表面）。
- **死代码**：241 个 async fixture 中 133 个已无测试引用（audit），迁移时可删。

### 10.3 codemod

S2 MUST 提供 `ql fix --async`（默认 dry-run，`--write` 落盘）：

- 只做 10.1 的机械改写；对 `spawn H`、`for await` 判型失败/时序变化的站点 MUST 输出 `must-review` 清单（文件:行 + 原因），不猜。
- MUST 幂等；MUST NOT 改 golden、`tests/ui` 期望文本。 - 迁移后 MUST 全仓 `rg '\b(async|await|spawn)\b'` 为 0（注释与迁移文档除外）。
- **实现状态（2026-12-06，S2）**：`crates/ql-cli/src/fix_command.rs` 已实现上述规则；`ql fix --async <path> [--write]`，默认 dry-run，`--write` 原子写回。`[UI]` 负例见 `tests/ui/removed_*`，集成测试见 `crates/ql-cli/tests/fix_async.rs`。

## 11. 分片 S0–S5 与验收

| 阶段 | 内容 | 入口条件 | 出口条件（验收） | 状态 |
|---|---|---|---|---|
| **S0** | `ql-runtime` 真调度器：栈池、`switch.S`、14 个 ABI 符号、park/wake、溢出陷阱 | ABI v1.1 冻结（task-131） | `cargo test -p ql-runtime` 4+14+10 绿（切换往返、FIFO、scope、park/wake、溢出/死锁 trap） | 完成（`87586e4b`） |
| **S1** | 编译器表面：`go`/`scope`/`Task[T]` 全链路、仿射诊断、`.qi` 去前缀、thunk、`concurrency_*` 金样 | S0 已冻结 ABI v1.1（§7） | `cargo test -p ql-cli --test codegen_concurrency_ir` + `[UI]` 负例 + `[EXE]` 新并发例 | 完成（S1.5 接线，实测于 2026-12-06；`codegen_concurrency_ir` 2 passed、fiber 可执行例 106–109 退出码 42/7/0/5、`ql-runtime` staticlib 经 `--link-input` 链入） |
| **S2** | 旧语法从语言表面移除（`async` / `await` / `spawn` / `for await` 解析即报迁移诊断）；222 个示例迁到 `go`/`Task[T]`；`[IR]` 金样换成 `concurrency_*`；`ql fix --async` codemod；文档更新 | S1 完成 | `cargo test --workspace --no-fail-fast` 全绿；`ql test stdlib` 通过；222 例逐个运行退出码不变；`tests/ui` 含 4 条旧语法负例 | **完成**（实测于 2026-12-06；内部旧 async 表示暂留，见 §11.1） |
| **S3** | `scope` 嵌套与早退、`cancel`/`cancelled`、死锁诊断、可选 tick、全平台溢出检测 | S2 | `[UI]` 取消/早退用例；`[RT]` 终止性测试；`[EXE]` 取消示例 | **完成**（实测于 2026-12-06：`try_join`/`detach`/`cancelled` 全链路；`[RT]` 19 例含保护页/红区溢出与 detach 所有权；`[IR]` 新增 `go_try_join_handle`/`go_handle_detach` 与 S-06 切换点断言；`[EXE]` 112/113；旧 async hook/executor 表面删除，见 §11.2） |
| **S4** | `std.chan`/`std.sync`/`std.atomic`、`spawn_blocking`、fiber-aware 阻塞 I/O 与 reactor、M:N 评估 | S3 | 生产者/消费者、通道关闭、I/O 挂起示例 `[EXE]`；`spawn_blocking` 线程池测试 | **完成**：S4.0（通道/原子/受控 worker，ABI v1.3）完成，实测于 2026-12-06，见 §11.3；S4.2（`spawn_blocking` 的 QL 面 + worker panic 隔离 + 借用式 ABI 入口）完成，实测于 2026-12-07，见 §11.4；S4.3（fiber 感知的异步文件 I/O，ABI v1.4，Windows IOCP）完成，实测于 2026-12-07，见 §11.5；S4.1（`std.sync` 四类型，ABI 不变仍 v1.4）完成，实测于 2026-12-07，见 §11.6；S4.4（M:N 评估）完成，结论为**不实施**（见 `docs/design/concurrency-mn.md`）；S4.5（旧 `File` 的协作式大 IO，ABI 不变仍 v1.5）完成，实测于 2026-12-07，见 §11.10 |
| **S5** | 裸机：静态栈池、PendSV/SysTick、MPU/哨兵、QEMU 验收 | S4 | QEMU Cortex-M3 的交替/中断唤醒/溢出三个 demo 全绿 | **进行中**：S5.0 平台切片完成（`--platform thumbv7m` 的文本 IR 平台化、`rust-lld` ELF 链接与启动垫片，实测于 2026-12-06，见 [`platforms.md`](/design/platforms)）；S5.3 端到端切片完成（2026-12-07）：`vectors.c` 接线 SVCall/PendSV 槽、驱动对裸机自动链接 ql-runtime bare 静态库、`semihost.c` 改用 `SYS_EXIT_EXTENDED`；QEMU 6.2 `mps2-an385` 实跑 `go`/`join`/`scope`（退出码 0，连续 3 次）与 `return 42`→42、`return 1`→1，负控拆向量槽→1；仍未做 MPU/哨兵、SysTick 抢占与真实中断唤醒 demo；S5.3a-MMIO 宿主面完成（2026-12-07，ABI v1.5 的 6 个 `qlrt_mmio_*` + `std.mmio`，见 §11.7），裸机 MMIO/ISR 设备 demo 属 S5.3b。S5.3b-MPU 完成（2026-12-07）：fiber 栈槽前
256 B 守卫带 + Cortex-M3 MPU no-access region，MemManage 打诊断并以退出码 3 结束；
QEMU 上同一条"不经过 SP 的野写"改造前静默、改造后 trap（§11.11）；SysTick 抢占
demo 仍未做 |


阶段规则：任一分片 MUST 先补 `[UI]`/`[RT]` 验收再合并；S0 ABI 变更 MUST 同步改 §7 与 task-131。


### 11.1 S2 落地说明（实测于 2026-12-06）

- 语言表面：`async` / `await` / `spawn` / `for await` 不再进入 AST；parser 对四种旧形态各给一条迁移诊断（`tests/ui/removed_async_function.ql`、`removed_await_expression.ql`、`removed_spawn_expression.ql`、`removed_for_await.ql`）。
- 迁移：`ramdon_tests/async_program_surface_examples` 的 222 个示例全部改为 `go` / `Task[T]` / `join()`，逐例运行退出码与迁移前一致（迁移规则见 §10.1）。
- IR 金样：旧 async `.ll` 金样及其 fixture 删除；`crates/ql-cli/tests/codegen_concurrency_ir.rs` 覆盖 5 个案例（原 `go_*` 三例 + 迁移后的 handle join 与 Task 数组 join）。
- codemod：`ql fix --async`（默认 dry-run，`--write` 落盘）已实现 §10.1 的机械改写；`spawn <已存在句柄>` 与无法判定元素类型的 `for await` 输出 `must-review` 清单而不是猜测（见 §10.3）。
- 当时的未完成项（S3 已补齐，见 §11.2）：`try_join` 与 `std.task.detach` 在 S2 结束时仍保留显式诊断；runtime/analysis 的旧 async frame、executor、hook 路径在 S3 删除，codegen 的 `async_task_handles` 签名链暂留但不可达。S2 产物是 ABI v1.1，S3 起为 v1.2。

### 11.2 S3 落地说明（实测于 2026-12-06）

- **`try_join`。** typeck 结果类型是 `std.option.Option[T]`：模块 `use std.option.Option as Option` 时解析为 `Ty::Item`，否则为 `Ty::Import`。MIR 新增 `TaskTryJoin{task, ready, result: Option<Place>}` 与 `TaskDetach{task}`；codegen 发 `%ready = call i1 @qlrt_task_try_join(ptr)`：true 分支 `join`（内含 `free`）后构造 `Option.Some(T)`，false 分支 `detach` 后构造 `Option.None`；结果被丢弃时省略 Option 物化。读取返回值 MUST 导入 `std.option.Option`（单文件 build 目前不支持 imported value lowering；只在 package 里读）。
- **`std.task`。** 新 stdlib 包 `stdlib/packages/task`（`yield`/`cancelled`/`detach`）。`detach[T](task: Task[T])` 的库函数体调用内部句柄方法——泛型 `extern` 声明在 codegen 里无法实例化会被拒绝（`generic function ... can only be used as a call, not as a value`），而泛型库函数的 body-copy 机制能把这个内建方法带到调用方。调用 `std.task.detach` 时实参类型需可由上下文推出（`let handle: Task[Int] = go f()` 或具体句柄绑定），这是当前泛型桥的已知限制。
- **取消与 scope。** `qlrt_task_cancel` 只置位；A-03 的"转后台"由 codegen 紧跟 `qlrt_task_detach` 完成。`qlrt_task_cancelled(null)` 返回 false（根 fiber 没有任务记录，`std.task.cancelled()` 在 `main` 里安全）。`scope` 嵌套、早退与表达式值由 `[EXE]` 113 覆盖；nursery 按 spawn 顺序 join（与 `crates/ql-runtime/task.md` §5 一致）。
- **栈溢出。** Windows 用 `VirtualAlloc` + `PAGE_GUARD` 保护页、Linux/Android 用 `mmap` + `mprotect(PROT_NONE)`；任一不可用或分配失败时退回堆栈 + 256 B 红区。受保护栈的溢出由 OS 直接终止进程（fail-closed，没有 qlang 诊断文本）；红区路径在任务入口/恢复处检查，trap 文本 `stack overflow in fiber #N (entry|resume): ...`。`QL_RT_STACK_GUARD=off` 是测试用内部旋钮，强制红区路径。
- **性能（release，本机 Windows，7 次中位数）。** spawn+join+free 155.1 → 145.7 ns/op（栈池命中抵消保护页分配），上下文切换 8.1 → 8.3 ns（保护栈上恢复检查编译期跳过，红区路径才做边界检查）。
- **旧 async 内部。** runtime 的 `executor.rs`/`hook.rs`/`signature.rs`、6 个旧 hook 的 IR 声明/定义、analysis 的 async capability 分支已删除（grep 只剩文档/注释/负例断言）。codegen 里 `async_task_handles` 签名链仍保留但不可达、不发射 IR；删除需要重写 codegen 类型推断参数链，记为后续切片。
### 11.3 S4.0 落地说明（实测于 2026-12-06）

- **ABI v1.3。** 新增 24 个 C ABI 符号（§7.1–§7.3），既有 15 个符号签名与语义不变；`crate-type`
  仍是 `rlib` + `staticlib`，codegen 只发 `declare`，产物里不内联任何运行时实现。通道/原子/worker
  的句柄与释放规则见 A-05。
- **运行时。** `crates/ql-runtime/src/fiber/` 新增 `chan.rs`（有界 FIFO、会合通道、close/free、
  等待者登记、1 s 通道死锁提示）、`atomic.rs`（heap cell + 五档内存序 + 头校验）、
  `thread.rs`（2–4 个受控阻塞 worker、完成包跨线程投递）与 `owner.rs`（owner epoch 登记、
  Mutex+Condvar 唤醒队列）。`sched.rs` 的 `take_next` 改为"排空跨线程唤醒 → 就绪队列 →
  在线 worker 阻塞等待（S-10） → 通道耐心窗口 → 死锁诊断"，新增 `block_external`/
  `block_on_chan`/`block_on_worker`/`deliver_wake`；`validate` 增加 owner epoch 校验，任务
  句柄跨线程使用会 trap（`cross-thread use of fiber #N: task handles are thread-affine in S4.0`）。
- **stdlib。** 新包 `std.chan`（`chan[T]` + `new/send/recv/try_send/try_recv/close(&self)/free(move self)/capacity/len`；
  `close(&self)` 与 plan 草案的 `close(move self)` 不同：`free(move self)` 必须在 `close` 之后调用，
  语言没有析构，`close` 消费句柄会让 `free` 不可达，此偏差记录在此）、`std.atomic`
  （`AtomicInt`/`AtomicBool`/`AtomicPtr[T]` + 五个 `order_*()` 函数；内存序常量不能用
  `pub const` 跨包，因 imported value lowering 不支持）、`std.thread`（`sleep`/`workers`）。
  三个包已加入 `stdlib/qlang.toml` 与 `stdlib/qlang.lock`，`.qi` 由
  `ql project emit-interface stdlib` 生成（`--check` 干净）；`ql test stdlib --link-input
  <libql_runtime.a>` 23 passed（原 20 + 新 3），`ql check stdlib` 0。
- **能力采集。** `ql-analysis` 在 `ExprKind::Call` 的 `Name` 前缀上识别 `qlrt_chan_*`/
  `qlrt_atomic_*`/`qlrt_thread_*`，新增 capability `fiber-chan`/`fiber-atomic`/`fiber-thread`；
  `ql runtime <file>` 输出三条 `runtime requirement`；`ql-driver` 的
  `runtime_requirement_message` 对需要代码但没开链接的构建给出 ABI v1.3 提示。
- **验收。** `[RT]`：`cargo test -p ql-runtime` 6 unit + 17 `chan_atomic_thread` + 19 `fiber`
  全绿（含通道 ping-pong、根上下文会合收发、原子 fetch_add 并发、跨线程 worker 唤醒、
  6 个 trap 子进程探针）；`[EXE]/项目态`：`crates/ql-cli/tests/project_run_s4_abi.rs` 3 例
  （stdlib 项目 `ql run --link-input` 退出 42、IR fixture declare 7 个符号、`ql runtime` 报三条
  能力）；`[IR]`：fixture `fixtures/codegen/pass/s4_abi_surface.ql`。数字均为本地实测。
- **已知限制 / deferred。** `chan[T]` 的副本不可复制仅是文档约定（结构体可复制）；会合通道的
  `len` 恒为 0；通道死锁提示是启发式（1 s 耐心窗口）；worker 池固定 2–4 且无 work stealing、
  无 task 指针跨线程释放；owner epoch 的 REGISTRY 只增不删（每线程常量级泄漏）；`std.sync`
  （Semaphore/WaitGroup/Mutex/Once）已由 S4.1 落地（§11.6）；M:N 评估已由 S4.4 完成、
  结论为**不实施**（§11.6、`docs/design/concurrency-mn.md`）；阻塞 I/O/reactor 已由 S4.3 的加法式
  `AsyncFile` 落地（§11.5，Windows IOCP）；旧 `File` 的 fiber-aware 透明改造已由 S4.5 落地（§11.10：`read`/`write` ≥64 KiB 走池让出，小 IO 同步，ABI/导出签名不变）。

### 11.4 S4.2 落地说明（实测于 2026-12-07）

- **ABI v1.3 追加（append-only）。** 新增 1 个符号 `qlrt_thread_spawn_blocking_borrowed`
  （§7.3）：与 S4.0 的 `qlrt_thread_spawn_blocking` 的区别只在 `env` 所有权——borrowed 入口
  **借用**调用方内存（不复制、不释放），thunk 类型是 `extern "C-unwind"`，因此 QL 函数值
  可以直接作为裸 C 函数指针传入而不需要代码生成 env 拷贝。既有 4 个 worker 符号与 15 个
  fiber 符号签名、语义不变；并发 ABI 总数 39 → 40。
- **运行时（`fiber/thread.rs` 重写）。** 作业模型拆成 `JobAction::{Sleep, Thunk, BorrowedThunk}`，
  每个 `Job` 记录 owner epoch、`done` 与 `outcome`（OK/PANICKED）；worker 在
  `catch_unwind` 里执行 thunk，先写 outcome 再写 done（Release/SeqCst）再向 owner 队列投递
  完成包。`qlrt_thread_wait` 按"记录快照 → owner 校验（跨线程 trap）→ 完成则回收记录、
  panic 结局 trap、否则 `sched::block_on_worker` park"循环；panic MUST NOT 展开到 owner
  （A-02），隔离后 worker 继续服务后续作业。`sched.rs` 把"在线等待 worker 的上下文计数"
  由 `worker_waiters` 更名为 `pending_external`（语义不变：>0 时 owner 在 Condvar 上等
  外部事件而不是判死锁，S-10；通道 1 s 耐心窗口与 S-08 死锁诊断的边界不变）。
- **stdlib。** `std.task` 新增 `spawn_blocking(function: (*mut U8) -> Void, env: *mut U8) -> Int`
  与 `join_blocking(job: Int) -> Int`（`stdlib/packages/task/src/lib.ql` + 重新生成的
  `std.task.qi`）；`std.task` 的头注释与 `std.thread` 里"语言没有函数指针类型、通用 thunk
  deferred 到 S4.2"的历史说明不再准确，S4.2 已把 QL 函数值到 C 函数指针的通路打通。
- **测试。** `[RT]` 新增 `crates/ql-runtime/src/fiber/tests.rs`（8 例：完成唤醒、四个并发
  job 各自 join、两个 fiber 同时阻塞在 worker 后都能 join、池耗尽 workers+3 全部完成、
  完成记录按作业自身完成顺序回收、worker panic 转 trap 与 panic 隔离后池继续服务的两个
  子进程探针）；`cargo test -p ql-runtime` 全绿。`[EXE]` 新增 118
  `ramdon_tests/executable_examples/118_sync_spawn_blocking.ql`（退出码 42：两个作业逆序
  join、句柄回收后重试返回 1），注册在 `executable_examples.rs` 的 fiber/并发段（需要
  `--link-input libql_runtime.a`）。`ql test stdlib` 由 24 增至 25 passed（新增
  `stdlib/packages/task/tests/spawn_blocking.ql`：根上下文派发 + fiber 内派发两条路径）。
- **已知限制 / deferred。** QL 侧 env 仍是裸指针借用（没有闭包捕获，生命周期靠调用方
  `unsafe` 保证）；作业句柄是 `Int`、只能在其 owner 线程 wait；单文件 `ql build` 仍不能
  import stdlib，所以 `[EXE]` 118 直接声明 ABI 符号；`std.thread` 的历史注释未改（不在 S4.2 写范围）。

### 11.5 S4.3 落地说明（Windows IOCP，实测于 2026-12-07）

- **ABI v1.4。** 新增 10 个 C ABI 符号（§7.4，`qlrt_io_*`），既有 40 个符号签名与语义不变，
  并发 ABI 总数 40 → **50**；`crate-type` 仍是 `rlib` + `staticlib`，codegen 只发 `declare`，
  产物里不内联运行时。平台可用性：**只有 Windows + `feature = "reactor"`（默认）启用 IOCP**；
  其它平台编译同签名同步实现（正确但不异步）；Linux epoll/io_uring 与 `bare` 留 Plan P4。
- **运行时。** 新增 `crates/ql-runtime/src/fiber/io.rs`（完成端口、`OVERLAPPED` 投递、
  文件对象与同步后端，实测 1187 行）；`sched.rs` 追加 I/O 等待面（`io_waiters` 计数、
  `block_on_io`，`take_next` 在“没有可运行上下文且 `io_waiters > 0`”时用
  `io::pump(PUMP_SLICE)` 收完成包，全部阻塞在 I/O 上时用 `QL_RT_IO_TIMEOUT_MS` 耐心窗口）；
  **没有新增线程**，完成回调只 `deliver_wake`、不切栈。`abi.rs` 追加 10 个 `qlrt_io_*`
  （实现在 `#[cfg(all(windows, feature = "reactor"))]` 与同步兜底之间二选一，符号恒在）。
- **stdlib。** `std.io` 加法式新增 `AsyncFile`（`async_open` / `async_write_file` /
  `async_read_file` / `async_backend` 4 个自由函数 + `is_open`/`read`/`write`/`seek`/
  `size`/`flush`/`pending`/`cancel`/`close(move self)` 9 个方法），新增 `OpenMode` /
  `SeekFrom` 枚举；`IoError` 追加 `Cancelled`（`code()` = 11）。**旧 `File` 与 18 个既有
  导出签名完全不变**（S4.5 起 `read`/`write` 的协作化见 §11.10）；`std.io` 现为 **1172 行** / 31 个 `pub fn`（15 个自由函数 + 16 个方法；985 → 1172 为 S4.5 增量）。
- **能力采集。** `ql-analysis` 识别 `qlrt_io_*` 前缀（`crates/ql-analysis/src/runtime.rs`），
  新增 capability `fiber-io`（`crates/ql-runtime/src/capability.rs`，stable name
  `"fiber-io"`，描述 ABI v1.4）；`ql runtime` 输出对应 `runtime requirement`；
  `ql-driver` 的 `runtime_requirement_message` 对“需要并发代码但没开链接”的构建沿用
  “……ABI v1.3+”提示（v1.4 的 io 面未单独分版本）。
- **验收（实测于 2026-12-07）。** `[RT]`：`cargo test -p ql-runtime --test io_reactor`
  → **7 passed / 0 failed**（`file_round_trip_uses_the_synchronous_completion_path`
  覆盖同步完成快路径、`pending_read_is_woken_by_completion_packet` 与
  `two_blocked_fibers_both_wake_from_completions` 覆盖 `ERROR_IO_PENDING` 与完成包唤醒、
  `cancel_completes_a_pending_read_as_cancelled` 以 `-2` 完成、
  `io_patience_timeout_traps_with_readable_diagnostics` 覆盖全阻塞耐心窗口 trap、
  `invalid_file_handle_traps_with_readable_diagnostics` 覆盖坏句柄/重复 close trap；
  另 `io_child_probe_entry` 为子进程探针入口），无 `#[ignore]`；
  `[EXE]/项目态`：`crates/ql-cli/tests/project_run_s4_io.rs` 1 例跑 `examples/io-async`
  （并发 writer + 2 reader，退出 42）；`ql test stdlib` **28 passed / 0 failed**（`std.io`
  smoke 新增两个 async case）；`cargo test -p ql-cli --test project_init_stdlib_lock`
  **3 passed**。
- **已知限制。** `AsyncFile` 一次只允许一个在途操作（不共享句柄）；`close` 不代为 cancel——
  仍有在途 I/O 时直接 trap，调用方须先 `cancel` 并等挂起 fiber 返回；没有真正的“超时取消”
  （耐心窗口只报诊断）；`flush` 是同步等待；Linux 上语义正确但不异步；同步后端里
  `pending` 恒 0、`cancel` 恒成功空操作；M:N 评估（S4.4）已完成、结论为不实施，S4.1 已收尾（§11.6）。
- **v1.6 已知限制（设计内，不是回归）。** worker 路由只覆盖 IOCP 后端的 `read`：`write`、
  `seek`/`size`/`flush` 与 ≤ 阈值的小读仍在 owner 线程 inline 执行（小读的缓存命中拷贝
  照样发生，只是量小、不构成 129–167 ms 级停顿）；worker 读完成回到 owner 后，调用方
  缓冲的释放/首次触页仍由 owner 承担——600 ms ticker 场景实测残余 `max_gap` 14–17 ms
  正是 512 MiB 缓冲释放的 allocator 成本（同跑 `release_ms` 13–17 ms），不是 `ReadFile`。
  同步后端（非 Windows / `--no-default-features`）不路由，行为与 v1.5 一致。
- **ABI v1.6（大读 worker 路由，2026-12-07 回填）。** 新增 2 个诊断/观测符号（§7.4：
  `qlrt_io_worker_threshold`、`qlrt_io_worker_reads`），并发 ABI 总数 56 → **58**；既有
  56 个符号签名与语义不变。修的是 v1.4 的缺陷：`read` 在 owner 线程 inline 调 `ReadFile`，
  `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` 只免完成包、不免内核→用户缓冲拷贝——缓存命中的
  512 MiB 读把 owner（及其它 fiber）同期卡 129–167 ms（见 §11.6 表中 `File`/`AsyncFile` 行）。
- **实现。** `crates/ql-runtime/src/fiber/io.rs`：新增 `DEFAULT_WORKER_READ_THRESHOLD_BYTES`
  （默认 1 MiB）与环境变量 `QL_RT_IO_WORKER_THRESHOLD`、`worker_read_threshold()`（覆盖
  默认值、`0` 禁用）、`worker_reads()`（`AtomicU64` 计数）、`WorkerReadJob` 与 5 个新单测
  （阈值两侧路由、1 MiB 默认值、大读往返、小读仍 inline、在途 close trap）。**复用**
  `fiber/thread.rs` 的既有有界池与 `sched::block_on_worker`：worker 执行 `ReadFile` 后投递
  完成事件，owner 的 `pump` 收包并 resume；**没有新增线程/队列**（池固定 2–4 线程、`mpsc`
  队列积压排队，绝不无界开线程）。调度器**零改动**（worker 读复用现成的
  `sched::block_on_worker` 等待路径）；`abi.rs` 追加 2 个非 unsafe
  `#[unsafe(no_mangle)] extern "C"` 符号。
- **close/析构边界。** worker 读在途时 `close`/析构是**可读 trap**
  （`qlrt_io_close: N I/O operation(s) still pending; call cancel and wait for the waiting
  fiber to finish before closing`）；释放路径不释放仍被 worker 引用的文件
  对象，**禁止 UAF**。调用方必须先 `join` 挂起 fiber（与 IO-03/既有 close 语义一致）；
  错误映射不变（`-1` 失败 / `-2` 取消，不泄漏 Win32 错误码）。
- **验收（实测于 2026-12-07，本机）。** `[RT]`：`cargo test -p ql-runtime` 0 failed——
  lib 86 例（含 io 的 5 个新路由单测）+ `abi_surface` 3 例（58 个符号、v1.5 → v1.6 追加
  2 个）+ `io_reactor` 9 例（新增 1.5 MiB 读经池且计数 +1、8 个并发大读全部走池且池大小
  2–4）。`[EXE]`：`sync_asyncfile_large_read_worker`（示例 160，退出 42，断言阈值、IOCP 下
  池计数恰 +1、逐字节校验）。探针复测（`target\afimpl\probe`，v7 双 fiber 同构，矩阵与
  task-209 一致，取 3 次跑的结果区间）：

  | 场景 | v1.4/v1.5（before） | v1.6（after） |
  |---|---|---|
  | `ASYNC_512_B50`（512 MiB + 50 ms ticker） | io 131 ms / **max_gap 131 ms** | io 135–146 ms / **1 ms** |
  | `ASYNC_512_B600`（512 MiB + 600 ms ticker） | io 599 ms / **142 ms** | io 139–142 ms / **15–17 ms**¹ |
  | `ASYNC_512_B600_2`（第二次） | **132 ms** | **14–16 ms**¹ |
  | `FIX_512`（512 MiB + 定长 ticker） | **145 ms** | **1 ms** |
  | `ASYNC_64_B50` / `ASYNC_64_B400` | 17–18 ms | **2–3 ms** |
  | `ASYNC_4K_B50` / `ASYNC_4K_B600` | 1 ms | **1 ms（小读不回归）** |
  | `POOL_TIME`（`spawn_blocking` 池基线） | 1 ms | 1 ms |

  ¹ `max_gap` 与同一跑的 `release_ms`（13–17 ms，释放 512 MiB 缓冲）完全同步：B600 的
  ticker 会活到读返回之后，因此它量到的是 allocator 的 `free` 成本（owner 线程），已不在
  `ReadFile` 提交路径上；B50/FIX 的 ticker 在读返回前结束，故只看到 1 ms。结论：大读的
  owner 停顿 **129–167 ms → 1–3 ms**（512 MiB/64 MiB），4 KiB 保持 1 ms。

### 11.6 S4.1 落地说明（`std.sync`，实测于 2026-12-07）

- **ABI 不变（仍是 v1.4 的 50 个符号）。** `std.sync` 的四个类型全部建在已冻结的
  ABI 表面之上：8 字节的 `qlrt_atomic_*` 原子单元 + 容量 1 的 `qlrt_chan_*`
  「令牌通道」。S4.1 没有新增符号、没有改任何既有签名——这也是它只做「收尾」
  的原因：运行时原语在 S4.0 已经冻结（§11.3），本片只是把它们组合成语义完整的
  同步类型，并把文档与验收补齐。
- **stdlib。** 新包 `stdlib/packages/sync`（`src/lib.ql` 369 行）导出 **4 个类型、
  19 个方法、0 个自由函数**：
  - `WaitGroup`（`new` / `add` / `done` / `wait` / `free`）：`count` 是未完成
    `add` 数、`waiters` 是已注册等待者数；`done` 把计数减到 0 时按 `waiters`
    逐一发令牌，因此 `wait` 可被多个 fiber 同时调用（比 Go 更保守的额外保证）。
  - `Semaphore`（`new` / `acquire` / `try_acquire` / `release` / `available` /
    `free`）：`permits` = 可用许可数 - 已阻塞等待者数；`acquire` 先原子减 1，
    旧值 > 0 直接拿到、否则 park 等令牌；`release` 旧值 < 0 时发一个令牌。
    `initial = 0` 合法（所有 `acquire` 阻塞到 `release`）。
  - `Mutex`（`new` / `lock` / `unlock` / `free`）：内部就是 `Semaphore(1)` 的
    两块状态，**显式 `lock`/`unlock`、没有 RAII guard**（语言没有泛型 `Drop`，
    也无法用借用生命周期约束 guard 存活期）。
  - `Once`（`new` / `do` / `status` / `free`）：`state` 0/1/2 + 容量 1 的预置
    令牌门；`do` 返回 `Bool`（本次是否由本调用执行），并发到达者阻塞在门上，
    拿到令牌后复查状态。
  包已加入 `stdlib/qlang.toml` / `stdlib/qlang.lock` 并签入 `std.sync.qi`；
  `ql project emit-interface --check stdlib` 全 `ok interface`（退出 0）、
  `ql check stdlib` 退出 0（实测于 2026-12-07）。
- **验收（实测于 2026-12-07）。** `ql test stdlib` → **28 passed / 0 failed**
  （含新增的 `packages/sync/tests/smoke.ql`：四个类型的正反例、`try_acquire`
  不阻塞、多等待者 `wait`、`Mutex` 手工配对与 `Once` 重入约束都在里面）。
  `[EXE]` 新增 `ramdon_tests/executable_examples/135_sync_semaphore.ql`，注册在
  `crates/ql-cli/tests/executable_examples.rs` 的 fiber/并发段（`--link-input
  libql_runtime.a`，期望退出码 42）：单文件 `ql build` 仍不能 import stdlib，
  所以它直接声明 `qlrt_atomic_*` / `qlrt_chan_*` 并内联与本文相同的
  Semaphore/WaitGroup 算法——4 个 fiber 抢 2 个许可且**观测峰值必须恰为 2**、
  read-yield-write 临界区 4 × 50 次不丢更新、容量 0 的 `acquire` 必须 park 而
  调度器继续推进（等待期间 ticker 跑满 20,000 预算）、`try_acquire` /
  `available` 记账。项目态新增 `crates/ql-cli/tests/project_run_s4_sync.rs`：
  `ql run examples/sync-sema --link-input <libql_runtime.a>` 走真实
  `std.sync` 公开 API（4 个 producer + `Semaphore(2)` 限流 + `Mutex` 临界区 +
  `WaitGroup` 等待 + 零许可门），退出 42、stdout/stderr 皆空。
- **已知限制（设计内，不是回归/不是 bug）。**
  1. **`Mutex` 没有 RAII guard。** 语言没有泛型 `Drop`，`lock`/`unlock` 必须手工
     配对；忘 `unlock` 会让下一个 `lock` 永久阻塞，重复 `unlock` 会抬高许可数
     （Go 对应 panic）。需要「作用域内自动释放」时在同一函数体内成对书写，或改用
     `std.chan` 传值。
  2. **`Once.do` 返回 `Bool` 而不是 `Void`。** 语言没有能表达「本次是否执行」的
     无值返回形态；action 内不要重入同一个 `Once`（会自己等自己）。
  3. **所有权是文档约定。** 四个类型的句柄（`*mut U8`）可被复制，「句柄只属于一个
     所有权者」「`free` 前必须没有 fiber 阻塞在该对象上」都不做运行时检查；跨线程
     `free` 属调用方违约（UAF 是未定义行为），与 §7 的句柄约定、§11.3 记录的
     `chan[T]` 句柄约束同源。
  4. **计数下溢不 trap。** `Semaphore.release` 多于 `acquire` 会抬高许可总数；
     `WaitGroup.done` 多于 `add` 会让计数变负、永不广播——两者都是 Go 的同类语义，
     文档写明为调用方违约而不是运行时诊断。
- **投递与实测字节数字（S4.1 收尾时本机实测，2026-12-07；Windows x64，
  `target/s41design/probe` 只读探针，取 3 次中位；ql/runtime 均由 `790cfaa3` 构建）。** 探针在 fiber 里制造阻塞/
  并发，同时用另一个 fiber 数 tick 来量调度器是否被卡住：

  | 场景 | 读数 |
  |---|---|
  | 旧 `File.read`（fread）32 MB 在 fiber 内（S4.5 前基线） | **1 tick / 92 ms**（25 轮共 800 MiB），ticker 完全停摆；S4.5 后见 §11.10 |
  | 300 ms 睡眠在 `spawn_blocking` 上（fiber 内） | 8,595,332 ticks / 311 ms，等待期间 ticker 持续获得调度 |
  | `AsyncFile.async_read_file` 32 MB（单独跑） | 33,554,432 B / 8 ms |
  | 同上 + 一个 spinner fiber 并发 | 200,000 ticks / 14 ms ≈ spinner 单独 6 ms + 读 8 ms（**没有重叠**） |
  | `Semaphore.acquire` 阻塞（容量 0） | 20,000 ticks / 1 ms，等待期间调度器继续推进；`release` 后唤醒（flag 0 → 1） |
  | 根 fiber 在可运行 fiber 存在时 `yield` | **63 ms** 后才回到根（S-05：不抢占、无 FIFO 公平性） |

  第 1 行与第 2 行是**S4.5 之前的已知限制**（`File` 是冻结的 `fopen` 面，fiber 内调用它
  会在 M:1 调度器上硬卡整条线程）；S4.5 起旧 `File.read`/`write`（≥64 KiB）经池让出，
  ticker 不再停摆（§11.10 实测），上面的 92 ms/停摆读数保留为改造前基线。需要**完全让出**
  时也可用 `spawn_blocking`（与 S4.5 同一条 worker 池路径）。`AsyncFile` **不能**替代这一点：
  它只保证结果异步交付，大缓冲的 `ReadFile` 提交仍可能先在 fiber 线程上同步拷贝（见 IO-02；
  512 MiB 停顿 154–167 ms、64 MiB 17–19 ms、4 KiB 1–2 ms，2026-12-07 实测），P1 之前大读
  应走 worker 或分块。第 4 行的「不重叠」同样是已知限制：`sched.rs` 的 pump 只在没有可运行
  上下文时才收完成包，纯计算 fiber 会饿死 reactor（这也是大读完成延迟不可控的另一面），
  S4.3 的加法式设计不承诺 compute/IO overlap（M:N 评估 S4.4 的结论也是不实施）。第 6 行的
  63 ms 来自 S-05（`yield` 只把自己放回队尾、不保证公平）。这些数字是本机（debug 构建的
  ql-runtime 静态库）的观测值，不是可移植承诺。

### 11.7 S5.3a-MMIO 落地说明（宿主面，实测于 2026-12-07）

- **ABI v1.5。** 新增 6 个 C ABI 符号（§7.5，`qlrt_mmio_read8/16/32`、`qlrt_mmio_write8/16/32`），
  并发 ABI 总数 50 → **56**；地址统一 `Int`（i64），一次调用恰好一次 volatile 访问。
  hosted 与 `bare` 共用同一份实现，不依赖调度器、不参与 feature 分支。
- **运行时。** 新建 `crates/ql-runtime/src/mmio.rs`（6 个 `#[unsafe(no_mangle)] extern "C"`
  函数 + `read_volatile`/`write_volatile` + 4 个不依赖硬件的单测：宽度签名/字节/半字/字往返 +
  “连续访问不缓存”）；`capability.rs` 追加 capability `Mmio`（stable name `"mmio"`，
  描述 ABI v1.5、hosted/bare 共用）。
- **stdlib。** 新增 `std.mmio` 包（4 文件：`qlang.toml`、`std.mmio.qi`、`src/lib.ql` 50 行 /
  6 个自由函数、`tests/smoke.ql`），`stdlib/qlang.toml` 注册成员、`stdlib/qlang.lock` 重生成
  仅增 14 行。包内只有 `extern "c"` 声明与薄转发，**不改变 `unsafe` 边界**（取地址仍需
  `(unsafe { &cell }) as Int`），运行时不校验地址（B-01）。
- **能力采集与链接。** `ql-analysis` 识别 `qlrt_mmio_` 前缀（`crates/ql-analysis/src/runtime.rs`，
  有查询表单测 `runtime_requirements_capture_mmio_abi_calls`）；`ql-cli` 的 runtime 链接
  allowlist 与 `ql-driver` 的 `runtime_requirement_message` 同提交补齐；`bare` 能力白名单
  收纳 `Mmio`（6 个符号 hosted/bare 共用），裸机其它能力仍只限 fiber-task-spawn/scope。
- **验收（实测于 2026-12-07）。** `[RT]`：`cargo test -p ql-runtime` 0 failed（含 mmio 4 例）；
  `[IR]`：新金样 `tests/codegen/pass/mmio_abi.ll` 锁 6 条 `declare`（地址 `i64`、宽度
  i8/i16/i32，`crates/ql-cli/tests/codegen_mmio_ir.rs` 2 例）；`[EXE]/项目态`：
  `crates/ql-cli/tests/project_run_s5_mmio.rs` 跑堆内存 read→write→read 退出 42，
  并断言去掉 `unsafe` 的裸指针解引用仍报 ``dereferencing a raw pointer requires an `unsafe` block``；
  `ql test stdlib` **29 passed / 0 failed**；`check --sync-interfaces stdlib` 22 行 `ok:`、
  `project emit-interface --check stdlib` 21 个 `ok interface`、`ql check stdlib` 0（当批；2026-12-07 末次复测：30 passed、23 行 `ok:`、22 个 `ok interface`）。
- **未做项。** 语言级通用 `volatile` 不做；裸机 MMIO/ISR 设备 demo 与 QEMU 验收由
  S5.3b1 补齐（见 §11.8）、`.ql` 源码端到端可执行面由 S5.3b2 补齐（见 §11.9），
  MPU/哨兵与 SysTick 抢占仍属 S5.3b 其余部分。

### 11.8 S5.3b1 落地说明（裸机 MMIO + Timer0 ISR 唤醒 + R1 修复，实测于 2026-12-07）

- **R1 根因。** `crates/ql-runtime/src/fiber/bare/sched.rs` 的 `prepare_outgoing` 有两个
  调用点：任务上下文的 `perform_switch` 与 ISR 里的 `install_deferred_preemption`。它原本
  一律用 `sample_sp()`（`mrs sp`）采样"即将离开的上下文"的栈顶，但 ISR 运行在 handler
  模式，`sp` 是异常栈（MSP），与被打断 fiber 的栈无关；这个值被拿去 `pool.observe_sp`
  就落到 fiber 栈槽之外，直接误报
  `bare-metal stack overflow: sampled stack pointer 0x20003c7c left its own stack slot while
  switching fibers`。ISR 唤醒场景必经这条路，所以修复前 QEMU 上退出码仍是 0（trap 走
  `SYS_EXIT(0)`），只有 semihosting stderr 能看到。
- **R1 修法。** 采样源按上下文选择（`crates/ql-runtime/src/foundation/switch_frame.rs` 新增
  `interrupted_thread_sp` / `outgoing_sp_sample`）：任务上下文仍用 `sp`；异常上下文用
  `mrs psp` 再加回 32 字节硬件异常帧（`HARDWARE_FRAME_BYTES`）还原被打断线程的 SP。纯采样
  修正，**不改 ABI、不改调度语义**；`switch_frame` 加单测锁住"任务上下文不过修正、异常
  上下文加回帧长、饱和不回绕"。
- **平台接线。** `platform/bare/vectors.c` 16 → **48 项**（覆盖 0x00..0xBC），槽 24 接
  `Timer0_IRQHandler`（CMSDK Timer0，`0x4000_0000`，NVIC IRQ8）；新增
  `platform/bare/timer0.c`（`ql_bare_timer0_prepare/set_wakee/arm/enable_irq/start` 等，
  handler 里清 W1C、停表、`qlrt_task_wake`，ISR 只装 PendSV，换栈发生在异常返回）；
  `crates/ql-driver/src/platform.rs` 的 `BARE_BOOT_SOURCES` 登记 `timer0.c`，裸机构建
  （`--platform thumbv7m --emit exe`，clang + `rust-lld`）跑通。iOS/其它目标不受影响。
- **验收（2026-12-07，QEMU 6.2.0 `mps2-an385`/Cortex-M3）。** `platform/bare/qemu-matrix.ps1`
  6 组全过，每组断言"退出码 + semihosting stderr + UART serial"三通道：
  `mmio-pos` exit 42/serial `QLANG-MMIO-OK`/stderr 空；`mmio-neg` exit 1/serial 空（BusFault→
  `Default_Handler`→`SYS_EXIT(1)`）；`isr-wake` exit 0/stderr `PROBE-ISR-WAKE PASS`/serial 空、
  stderr 无 trap；`nc1` exit 2/`PROBE-NC-NO-IRQ PASS (exit 2)`；`nc2` exit 2/
  `PROBE-NC-NO-WAKE PASS (exit 2)`；`r1-regression`（用 `git worktree` 现场构建修复前
  ql-runtime `ad318e5e`，链接同一修复后平台/夹具）exit 0 但 stderr 报
  `bare-metal stack overflow: sampled stack pointer 0x20003e58 left its own stack slot while
  switching fibers` —— 证明"修复前失败、修复后通过"且只看退出码会误判。
  Rust 入口 `cargo test -p ql-runtime --test bare_qemu_matrix -- --ignored`（未设 `QLANG_QEMU`
  时按约定跳过）。status、平台与 QEMU 命令细节见 `docs/design/platforms.md` §6.3。
- **未做 / 风险。** MPU/栈哨兵未配置；SysTick 抢占未接；ISR 优先级约束靠约定（设备中断
  优先级数值必须大于 PendSV，`0x80` vs `0xE0`），暂未做运行时校验；WSL 用户态 QEMU 需自备
  `LD_LIBRARY_PATH` wrapper。

### 11.9 S5.3b2 落地说明（`.ql` 端到端 MMIO/设备中断验收与退出码约定，实测于 2026-12-07）

- **范围。** S5.3b1 把 MMIO/ISR 做到"平台 C 夹具 + QEMU"；S5.3b2 把同一批验收推进到
  **用户 `.ql` 源码**这条链路：`examples/bare-mmio/` 的样本用
  `ql build --platform thumbv7m --emit exe` 直接编出 ARM ELF，不改 ABI、不改
  `platform/bare/**` 的平台垫片、不依赖任何未提交的 scratch C 文件。C 级
  `isr-wake`/NC/R1 组仍在 `platform/bare/qemu-matrix.ps1` 里，两套入口互补：`.ql`
  样本证明"用户源码能用、产物能跑"，C 夹具证明"ISR 唤醒 parked fiber 与 R1 修复"
  这个语言层暂不可表达的内部契约。
- **样本与判据（`examples/bare-mmio/`）。**
  - `positive.ql`：UART0 TX 写 `QLANG-MMIO-OK\n`，回读 `CTRL==1`、`PID0==0x21`；
    **exit 42**。为什么回读两个寄存器：只写不读分不清"写被丢弃"和"写成功"，
    PID0 只读标识还能证明访问落在 QEMU 映射的 CMSDK UART 上，而不是被静默吞掉。
  - `negative.ql`：写未映射 `0x5000_0000` → BusFault → `Default_Handler` →
    `SYS_EXIT(1)`；**exit 1**，UART 输出必须为空。为什么必须有负控：MMIO 的
    "成功"极易假阳性，只有故障路径通向可观测退出码，才证明访问真的走了设备总线。
  - `timer0_irq.ql`：`.ql` 依次调平台垫片 `ql_bare_timer0_prepare/enable_irq/start`
    （编程 CMSDK Timer0 `CTRL=0x4000_0000`、`RELOAD=0x4000_0008` 与 NVIC
    `ISER0=0xE000_E100`），轮询 `ql_bare_timer0_interrupt_count()` 看到**恰好 1 次**
    中断后 `stop`，写 `QLANG-IRQ-OK\n`；**exit 42**。为什么用轮询计数而不是读
    `INTSTATUS`：计数非 0 才证明设备 IRQ 真的经 NVIC 进了向量槽 24 的 handler，
    只看到挂起位无法区分"中断被屏蔽"和"中断进过 CPU"。ISR 本体仍在 C 垫片
    （语言层还没有 IRQ 原语），handler 只清 W1C、计数、停表；"ISR 唤醒 parked
    fiber"由 C 级 `isr-wake` 组覆盖。
- **退出码约定（三通道里的第一通道，MUST）。** `42` = 正控通过（MMIO 与 IRQ 两个
  正样本共用）；`1` = 总线故障负控（`Default_Handler` → `SYS_EXIT(1)`）；`7` =
  UART `CTRL`/`PID0` 回读不一致（正样本的降级分支）；`8` = 中断计数不等于 1；
  `9` = 中断超时（自旋 1e7 次，防止 IRQ 丢失时永久挂住）；**`0` 永不作为通过判据**：
  运行时 trap 走 `SYS_EXIT(0)`，进程照样以 0 退出（S5.3 R3 的教训）。三通道必须
  一起断言：退出码 + UART 输出（`-serial file:` 或 `stdio`）+ semihosting stderr
  不得含 `trap`/`stack overflow`/`unimplemented`/`HardFault`。
- **复现入口。** `crates/ql-cli/tests/bare_mmio_executable.rs`（`#[ignore]`；未设
  `QLANG_QEMU` 时打印跳过说明并返回，设了就对三个随仓库样本各跑 3 次，另有一个
  不依赖 QEMU 的静态用例断言 ARM ELF 头与向量槽 11/14/24 均已接线）与
  `platform/bare/qemu-matrix.ps1` 的 `QlTimerIrq` 组（`-Mode QlTimerIrq`；`All`
  现在七组）。实测 QEMU 6.2.0 `mps2-an385`/Cortex-M3：`positive` exit 42、UART
  `QLANG-MMIO-OK`；`negative` exit 1、无输出；`timer0_irq` exit 42、UART
  `QLANG-IRQ-OK`；stderr 全空，三个样本各 3 次一致。
- **未做 / 风险。** 语言级 IRQ/park/wake 原语仍缺（`.ql` 里写不了 ISR，槽 24 固定是
  C handler）；Timer0 `CTRL` 的 IRQEN 位沿用 QEMU 6.2 行为（bit3），真板按 CMSDK
  TRM 需改 bit1（留 S5.4 真板）；WSL 用户态 QEMU 的 `file:` 路径换算由调用方
  wrapper 负责，Rust 测试因此用 `-serial stdio` 捕获 UART，避免把路径换算写进
  测试。

### 11.10 S4.5 落地说明（旧 `File` 的协作式大 IO，实测于 2026-12-07）

- **ABI 不变（仍是 v1.5 的 56 个符号）。** 本片纯 stdlib：只改
  `stdlib/packages/io`（`src/lib.ql` 985 → 1172 行）、重新生成同包 `.qi`
  （`pub` 签名一个都没动，`emit-interface --check` 无 diff），并给 `std.io`
  的 `qlang.toml` 加一条 `std.task` 依赖。运行时、codegen、编译器零改动；
  `ql project graph` 只多 `std.io → std.task` 一条边（`std.task` 无依赖，
  不成环）。
- **机制（B2）。** `File.read` / `File.write` 的单次请求 ≥
  `POOL_MIN_BYTES`（64 KiB）时，把这次调用的借用（`FILE*`、缓冲区、长度）
  装进栈上的 `ReadWork` / `WriteWork`（只有裸指针与计数、没有 `Drop`），
  交 `std.task.spawn_blocking` 的受控 worker 执行 `fread`/`fwrite`，owner
  fiber 在 `std.task.join_blocking` 上让出，返回后在当前栈帧读回结果。
  小 IO（< 64 KiB）保持同步 `fread`/`fwrite`：p5 测到池往返 20–45 µs，
  明显高于小 IO 的 0–5 µs，阈值放在代价翻转处。阈值是包内常量，不给
  环境变量覆盖口（S4.5 的探针数据见 `target/s45spike2/plan.md`）。
- **回退与错误。** `spawn_blocking` 返回 0（池满/不可用）→ 退回同步路径，
  返回值与老实现逐字节一致；`join_blocking` 失败 → 对应操作报
  `Err(IoError.Read/Write)`，不再回退（避免同一个 job 失败后重跑）。
- **`close` / `Drop` 保持同步。** 析构函数里不能挂起 fiber，`fclose` 只
  flush 一个 CRT 缓冲块；`close` 永远同步。旧 `File` 的公开面本来就没有
  `flush`（只有 `AsyncFile.flush`），所以本片没有可池化的 flush 点。
- **同一 `File` 的借用边界。** 多个 fiber 同时借同一个 `File`：MSVC MT CRT
  对单个 `FILE*` 的每次调用加锁，所以不是 UB，但文件位置与缓冲区会交错。
  约定「一个 `File` 同时只有一个在途读写」，要并发读就再 `open` 一个
  `File`（或使用 `AsyncFile`）；这是调用方约定，不做运行时检查。
- **探针（改造前后同机、同 512 MiB 文件，cwd 固定在仓库根；3 次读数）。**
  一个 `while` + `task.yield()` 的 ticker fiber，加一个在 fiber 里做
  512 MiB `File.read` 的 reader：

  | 场景 | 改造前（旧 `File`） | 改造后 |
  | --- | --- | --- |
  | ticker 单独跑（基线） | 4–5 ms / 200,000 ticks | 4–5 ms / 200,000 ticks |
  | ticker + 512 MiB `File.read` 同 owner | **ticker 132–151 ms（随读停摆）** | **ticker 4–5 ms（照常推进）**；`read_io_ms` 112–123 |
  | 4 KiB × 2000 次（同步路径） | 6–12 ms | 6–7 ms（无回归） |
  | 256 KiB × 64 次（池化路径） | 2–3 ms（同步） | 3–4 ms（每请求 +~10–16 µs 池往返） |

  改造前的 `read_io_ms` 为 116–135 ms，ticker 被拖到 132–151 ms，即读期间
  完全不调度；改造后 ticker 回到基线、读耗时不变。探针源码在
  `target/s45impl/probes/p1s45/`（本地 scratch、不入库）。
- **回归（实测于 2026-12-07）。** `cargo build --workspace` 通过；
  `cargo test --workspace --no-fail-fast` 全绿；`ql test stdlib` **29 passed
  / 0 failed**（运行时静态库按需自动链接）；`ql check stdlib` 0；
  `ql check .` **89 行 error（集合与数量都与改造前一致）**（2026-12-07 末次复测：
  `ql test stdlib` 30 passed、`ql check .` 99 行 error，新增 patterns/S1 负例 10 条）；
  `ql project emit-interface --check` 无 diff；`ql check --sync-interfaces
  stdlib` 22 行 `ok:`；`ql project graph` 只多 `std.io → std.task`。新加的
  两个项目态可执行例（`159_file_io_fiber_threshold`、
  `160_file_io_threshold_edges`，经
  `crates/ql-cli/tests/executable_examples.rs` 注册）退出 42、无输出，
  覆盖池化读/写、阈值上下、短读/EOF、负 capacity、错误模式写、8-fiber
  并发池化读（池上限 4 worker，允许排队、不 trap）。
- **已知限制 / 风险。** 池上限固定 4 worker，>4 个并发大 IO 会排队
  （正确性不受影响，吞吐下降）；慢设备上的 <64 KiB 读仍同步阻塞；析构
  仍同步 flush；CRT 跨线程前提是 MSVC MT CRT（本仓工具链），换 CRT 需
  复核；阈值是常量，慢盘上可能需要 Phase 2 的覆盖口。

### 11.11 S5.3b 栈守卫带 + MPU（实测于 2026-12-07）

- **范围 / ABI 不变（仍是 v1.5 的 56 个符号）。** 本切片只在裸机后端内部加保护：
  `fiber/bare/{ql_stacks,sched,switch}`、`fiber/bare/mpu.rs`（新）、
  `fiber/bare/fault.rs`（新）、`fiber/bare/trap.rs`、`foundation/stack_pool.rs`，
  平台侧 `platform/bare/{vectors.c,link.ld,README.md,qemu-matrix.ps1}` 与
  `examples/bare-guard/`；编译器 crate 零改动。宿主构建 `GUARD_BYTES = 0`，
  S5.2 的栈池布局逐字节不变。
- **改造前能检测什么、漏什么。** 现有哨兵都是**事后**判定：切换时采样 SP 落在自己
  槽外（`StackOverflow`）、释放时查金丝雀（`CanaryOverwritten`）。任何**不经过
  SP** 的写——下溢、悬垂指针、越界索引——只要落进同池其它槽或 `.bss`，就完全
  静默：QEMU 上在 `92321abd` 运行时会话里对 `__ql_stacks_start + 2304` 写一个字，
  退出码 0、stderr 只有夹具自己的探针行。
- **方案对比（选最稳的）。**

  | 方案 | region 数 | 每次切换开销 | 挡得住的野写 | 风险 |
  | --- | --- | --- | --- | --- |
  | 池边界只读 1 个 region | 1 | 0 | 只挡池两端；槽间越界仍落进相邻槽静默 | 保护太薄，挡不住本切片场景 |
  | **静态巡逻带（选中）** | `min(DREGION, SLOTS)`=4 | **0**（切换体零改动） | 每槽下溢/上溢进 256 B 守卫带，**写的那一拍** trap | 守卫带宽度有限；槽数受 region 数约束 |
  | 切换时按当前 fiber 更新 region | 1 | RNR/RBAR/RASR+DSB/ISB，M3 约十几个周期/切换 | 每槽边界精确挡 | 开销进最热路径；"切换窗口里 region 指向旧 fiber"本身是新失效模式 |

  本仓 RAM 只够 4 个 2 KiB 槽（默认），region 数（QEMU/M3 实测 `MPU_TYPE=0x800`
  → DREGION=8）不是瓶颈，因此选静态方案：**只在首次 `spawn` 编程一次，此后
  region 与切换路径都不再动**。
- **实现。** 栈池每槽 stride = 2048 栈 + 256 守卫、向上 32 字节对齐（2304）；
  首次 `spawn` 在 `PRIMASK` 临界区里把每个守卫带写成 no-access region
  （RASR = ENABLE | SIZE<<1 | XN，AP=000），使能 `SHCSR.MEMFAULTENA` 后打开
  `MPU_CTRL`（`PRIVDEFENA=1` 让槽内与 ROM/RAM 默认映射照常可访问，
  `HFNMIENA=0` 让故障处理器永远跑得起来）。命中时 `MemManage_Handler` 用
  semihosting 打印
  `bare-metal MPU guard violation: data access to a no-access fiber-stack guard band at 0x... (CFSR=0x...)`，
  固定退出码 **3**；HardFault 仍带 HFSR/CFSR 诊断、退出码 1。
- **探测矩阵（真 QEMU 6.2 `mps2-an385` / cortex-m3，改造前后各一次）。**

  | 用例 | `92321abd`（改造前） | 本切片（改造后） |
  | --- | --- | --- |
  | 野写 `__ql_stacks_start + 2304`（不经过 SP） | exit 0，stderr 只有 `PROBE-GUARD SURVIVED` | **exit 3**，stderr 带故障地址 `0x20001660`、`CFSR=0x82`（DACCVIOL\|MMARVALID） |
  | 同布局下正常栈访问 + `spawn`/`join` 正控 | exit 0 | exit 0，无误报 |
  | `IsrWake` / 3 个 `.ql` 组 / `Nc1`/`Nc2` / `R1Regression` | 7 组通过 | **8 组全过**（含新 `GuardWildWrite`） |
- **开销。** 切换路径 0 指令新增、0 周期（`switch.rs` 未改）；一次性成本是首次
  spawn 的 4×3 次寄存器写 + 2 个屏障；静态池多 4×256 = 1024 B（`isr-wake` ELF
  链接后 RAM 仍留 ~2.4 KiB 给 MSP，16 KiB 未溢出）。
- **限制 / 风险。** 守卫带 256 B：单次下溢超过 256 B 会越过守卫带，仍由 SP 采样
  与金丝雀兜底；只保护 fiber 栈槽，不隔离 `.bss`/`.data`，也不保护异常用的 MSP；
  region 上限 `min(DREGION, STACK_SLOTS)`，槽数超出时多余的槽不受保护；M3 的
  no-access region 必须 32 B 对齐且长度为 2 的幂；`HFNMIENA=0` 意味着故障处理期间
  MPU 关闭（有意的，避免故障处理自身再触发一次保护）；无 MPU 的核静默退化为
  S5.2 哨兵，正常路径 stderr 保持为空（矩阵有 `stderr-empty` 断言）。
- **回归（实测于 2026-12-07）。** `cargo test -p ql-runtime` 全绿；裸机 8 组矩阵
  全过（`SUMMARY: all groups passed (8 groups)`）；`--platform thumbv7m` bare
  构建干净；`ql test stdlib` 29 passed / 0 failed；`ql check .` 89 行 error
  （与改造前一致；2026-12-07 末次复测：30 passed、99 行 error）。

## 12. 非目标
- 可增长栈、分段栈、栈复制；"百万任务"类承诺（内存是硬上限，默认 16 KiB/任务）。 - 函数染色、`async` 语法、`Future`/`poll` 生态。
- 强制取消/栈展开、跨 fiber 异常。 - M:N 多线程调度与 `Send`/`Sync`（S4 评估，属 v2）；跨任务借用/共享可变状态（只能裸指针 + `unsafe`）。
- S4.0 不做：`select!`/无界通道/`for` over 通道、`Condvar`（需要泛型 `Drop` 或 RAII 保护；S4.4 评估后仍不做）、`volatile` 语义（S5 再议）、work stealing 与任务在 worker 上运行（worker 只执行宿主阻塞操作，不跑 fiber，S-05 不变）。`Mutex` 已在 S4.1 以显式 `lock`/`unlock`（不依赖 `Drop`/RAII）落地，见 §11.6；`WaitGroup`/`Semaphore`/`Once` 同片交付。

## 13. 风险

- **固定栈爆栈。** 默认 16 KiB 下深递归很快触顶；溢出是 abort 不是异常，S1 后 MUST 在教程/诊断里写明，并给出 `--task-stack-size` 的调大路径。
- **ABI 进链接面。** `switch.S` 与 58 个符号（ABI v1.6；S4.3 收尾追加 2 个 `qlrt_io_*` 诊断符号）要进每个产物（含 `--emit llvm-ir` 金样）；Windows x64 有对齐/ABI 细节要单独验，ARM 与裸机（S5）未验前不得宣称跨平台。
- **迁移与死锁。** 120 个语义文件 + 73 个金样 + 546 个 async 测试要重录；语句式 `go` 的 join 会把旧 fire-and-forget 变成等待，误用会死锁（S3 的死锁诊断是兜底，不是解决）。
- **取消与两套语义并存。** 协作式取消对不设检查点的任务无效；`std.task` 包到 S1/S4 才建，迁移期新旧语义并存，文档 MUST 明确切换点（S2）。

## 14. 变更流程与不变量

- **不变量 MUST 始终成立**：① 函数签名/`.qi` 无并发标记；② `Task[T]` 仿射、每路径恰好消费一次；③ 语句式任务属于最近 nursery 且退出前 join；④ 任务之间无借用；⑤ 固定栈 + fail-closed；⑥ `go` 不是调度点、不在 `go` 处同步执行。
- 改模型 MUST 同时改本文件：状态从 `Accepted` 改回 `Draft`、`Version` 递增（v1.x 澄清，v2 改模型）、`Date` 更新。提交信息 MUST 带 `concurrency-spec:` 前缀（例：`concurrency-spec: freeze ABI v1`）；只改实现不改语义的提交不需要；实现先于文档时 MUST 在下一提交回填本文件，不允许实现与规范长期不一致。复核人：项目负责人 + runtime owner；ABI 变更另需 §7 与 task-131 同步。

## 附录：实测数据来源

- 收录口径：`ramdon_tests/async_program_surface_examples/*.ql` 共 222 个文件；S2 迁移前 222 个含 `async`、222 个含 `await`、97 个含 `spawn`、38 个含 `for await`，迁移后四种形态均为 0（**2026-12-06** 本地复核）。 全量规模（532 / 992 / 162 / 65、102/120 文件分类、108/162 句柄、73 金样、546 测试）引自 `asyncaudit` 只读盘点（**实测于 2026-12-05**），命令与脚本见该报告 §6。
- IR 钩子计数：`tests/codegen/**/*.ll` **136** 个，含 `@qlrt_task_await` 的 0 个；**11** 个含 `@qlrt_*`、共 **122** 处引用（**2026-12-07 末次统计**；S5.3a 新增 `mmio_abi.ll`）。`.qi`：stdlib 内 **22** 个签入 `.qi`（21 个包 + starter 1 个），0 个含 `async`；渲染器仍保留 `if function.is_async` 的 `"async "` 前缀分支（`crates/ql-project/src/render.rs:362`），但语法面已移除，该分支不可达（**2026-12-06**）。 旧运行时：S2/S3 已删除 `hook.rs`/`executor.rs`/`signature.rs` 与 6 个旧钩子；当前 `crates/ql-runtime` 是 `capability.rs` + `fiber/`（`sched.rs`/`stack.rs`/`chan.rs`/`atomic.rs`/`thread.rs`/`owner.rs`/`io.rs` 等），ABI v1.5 共 56 个符号（**2026-12-06** 的 v1.3 为 39 个；S4.2 追加 borrowed worker 入口后 40 个，**2026-12-07**；S4.3 追加 10 个 `qlrt_io_*` 后 50 个，**2026-12-07**；S5.3a 追加 6 个 `qlrt_mmio_*` 后 56 个，**2026-12-07**；S4.3 收尾追加 2 个 `qlrt_io_*` 诊断符号后 **58** 个 / ABI v1.6，**2026-12-07**）。
