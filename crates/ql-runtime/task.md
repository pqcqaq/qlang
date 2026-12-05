# ql-runtime 有栈 fiber ABI（S0）

本文档是 `crates/ql-runtime/src/fiber/` 的稳定契约：codegen（S1）之后只依赖这里列出的
C 符号与签名，内部实现（调度器、栈、汇编切换）可以自由演进。改动签名必须有意识地进行，
并在提交信息里注明 ABI 变更。

## 1. 执行模型

- **单线程 M:1**：一个 OS 线程上跑 N 个有栈 fiber，协作式调度。调度器状态是
  `thread_local`，句柄不可跨线程传递（跨线程使用属于未定义行为，S0 不检测）。
- **根上下文**：线程入口代码（非 fiber 代码）本身也是一个上下文。它调用
  `qlrt_task_yield` 时会把就绪队列跑到暂时排空再返回；它调用 `qlrt_task_join` 时会
  挂起自己，直到目标完成或所有任务都无法推进（此时给出 deadlock 陷阱）。
- **eager 入队**：`go` 只创建并入队（句柄式与语句式 `go` 都立即入队），不切换；任务在下一个调度点（`join` / `yield`
  / 当前任务结束）开始运行。
- **栈**：每个任务固定 16 KiB（可通过 `stack_size` 参数覆盖，最小 4 KiB，自动向上
  对齐到 16 字节）。栈底有 16 字节哨兵（canary）用于调试期检测越界，默认不主动检查。
- **阻塞**：`join` / `park` 只阻塞"当前 fiber"，不会阻塞 OS 线程；被阻塞期间调度器
  继续在就绪队列上推进其它 fiber。
- **唤醒**：`join` 的目标完成时唤醒其 joiner；`qlrt_task_wake` 唤醒被 park 的任务：
  目标处于 `Blocked` 时立刻入就绪队列，处于 `Running` 时记一次"唤醒许可"
  （`wake_pending`，下一次 `park` 直接返回，不丢事件），`Ready`/`Done` 时无操作。

## 2. ABI 签名表

所有符号都是 `extern "C"`、`#[no_mangle]`，在目标平台上可直接被 LLVM 生成的代码调用。
指针句柄 `QlTask*` / `QlScope*` 是不透明句柄，布局不对外承诺。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_task_spawn` | `*mut QlTask (thunk: extern "C" fn(*mut u8, *mut u8), env: *const u8, env_size: usize, out_size: usize, stack_size: usize)` | 创建 detached 任务并入队；`env` 按 `env_size` 拷贝一份，`out` 为零初始化的 `out_size` 字节结果缓冲；`stack_size == 0` → 16 KiB；句柄归调用方，需 `join` + `free` |
| `qlrt_scope_spawn` | 同上 | 创建任务并挂到最内层 nursery 作用域，由 `qlrt_scope_exit` 负责 join + free；语句形式 `go` 使用它；没有活动作用域时 trap |
| `qlrt_task_join` | `*mut u8 (task: *mut QlTask)` | 阻塞当前 fiber 直到目标完成，返回结果缓冲；对已完成任务立即返回；重复 join trap |
| `qlrt_task_try_join` | `bool (task: *mut QlTask)` | 非阻塞查询是否已完成（不消费 join 状态） |
| `qlrt_task_result` | `*mut u8 (task: *mut QlTask)` | 结果缓冲；任务未完成返回 null |
| `qlrt_task_free` | `void (task: *mut QlTask)` | 释放已完成任务；未完成 / 挂靠 scope 的任务 trap；释放后句柄不可再用 |
| `qlrt_task_cancel` | `void (task: *mut QlTask)` | 设置协作式取消标志，不中断正在运行的 fiber |
| `qlrt_task_cancelled` | `bool (task: *mut QlTask)` | 读取取消标志（任务内可用 `qlrt_task_self()` 自查） |
| `qlrt_task_yield` | `void ()` | 当前 fiber 排到就绪队列尾部；根上下文把就绪队列跑到排空 |
| `qlrt_task_self` | `*mut QlTask ()` | 当前 fiber 句柄；根上下文返回 null |
| `qlrt_task_park` | `void ()` | 挂起当前 fiber 直到 `qlrt_task_wake`；根上下文调用 trap |
| `qlrt_task_wake` | `void (task: *mut QlTask)` | 唤醒被 park / join 等待中的任务；对已完成任务无操作 |
| `qlrt_scope_enter` | `*mut QlScope ()` | 打开 nursery 作用域，可嵌套 |
| `qlrt_scope_exit` | `void (scope: *mut QlScope)` | 关闭最内层作用域：按 `go` 提交顺序 join 并 free 其内任务；句柄不匹配 / 已关闭 trap |

内部符号（不是 ABI，仅供本 crate 使用）：

| 符号 | 签名 | 用途 |
| --- | --- | --- |
| `qlrt_task_switch` | `void (*mut *mut u8, *mut u8)` | 保存当前上下文到 `from_sp` 指向的槽，恢复 `to_sp` 指向的上下文（`global_asm!`） |
| `qlrt_task_bootstrap` | `void ()` | 新 fiber 的第一条指令：对齐栈、取 `rbx` 里的任务指针、调 `qlrt_task_body` |

## 3. 上下文切换契约（x86_64 Windows ABI）

`qlrt_task_switch` 用 `global_asm!` 实现，保存区 232 字节（16 字节对齐）：

| 偏移 | 内容 |
| --- | --- |
| 0..160 | XMM6–XMM15（`movaps`，Windows ABI 的 callee-saved 向量寄存器） |
| 160 | rbx |
| 168 | rbp |
| 176 | rdi |
| 184 | rsi |
| 192 | r12 |
| 200 | r13 |
| 208 | r14 |
| 216 | r15 |
| 224 | mxcsr（`stmxcsr` / `ldmxcsr`） |

`ret` 之前栈对齐到 16 字节边界（`from_sp` 指向的位置存的是返回地址，恢复后 `rsp % 16 == 0`，
满足 Windows x64 调用约定在 `call` 处的要求）。调用方与本函数之间不假设被 `call` 压栈的
参数在切换后仍然有效——所有状态都在保存区里。

非 x86_64-windows 目标上同一对函数是"未实现"的陷阱版本：保持 `cfg` 可扩展，但明确失败
而不是静默 UB。加新平台时在 `switch.rs` 的 `platform` 模块里补实现即可。

## 4. 作用域（nursery）语义

- `qlrt_scope_enter` 返回句柄，进入当前上下文的"作用域栈"顶层。
- 作用域内 `qlrt_scope_spawn` 出的任务记在 `QlScope.tasks` 里；`qlrt_scope_exit`
  按 spawn 顺序 join，完成后统一 free。因此嵌套作用域天然是栈式关闭。
- 句柄形式 `let t = go` 用 `qlrt_task_spawn`（detached），不会被作用域自动回收，
  由调用方 join + free；两种形式互不干扰，避免"自动 join 后又手动 join"的双重 join。
- 作用域关闭时若某个任务永远不完成（park 无人唤醒），会按第 5 节给出 deadlock 陷阱。

## 5. 错误与陷阱

统一走 `fiber::trap::trap(message)`：向 stderr 写一行
`qlang runtime trap: <message>` 后 `abort()`。以下情况必须明确失败，不允许静默 UB：

| 场景 | 消息（`qlang runtime trap:` 之后的部分） |
| --- | --- |
| 无就绪任务且当前上下文被阻塞 | `deadlock: no runnable task; current = fiber #N (blocked on join); ready queue = 0; root suspended = true, root runnable = false, root waiting on = fiber #M` |
| 双重 join | `double join: fiber #N has already been joined` |
| 任务未完成就 free | `free of unfinished fiber #N: join (or cancel then join) it first` |
| free 挂靠 scope 的任务 | `free of scope-attached fiber #N: qlrt_scope_exit owns it` |
| 句柄为 null / 魔数不符 | `null task handle` / `invalid task handle (magic mismatch)` |
| `qlrt_scope_spawn` 无活动作用域 | `qlrt_scope_spawn: no active scope; wrap the spawn in qlrt_scope_enter` |
| scope 句柄为 null / 关闭顺序错误 | `qlrt_scope_exit: null scope handle` / `qlrt_scope_exit: scope is not the innermost active scope (exit out of order)` |
| 根上下文调用 `qlrt_task_park` | `qlrt_task_park: cannot park the root context; use qlrt_task_yield instead` |
| join 自己 / 多个等待者 | `join on self (fiber #N): this would deadlock` / `fiber #N already has a joiner; S0 allows a single waiter` |
| spawn 时 `env` 为 null 但 `env_size > 0` | `qlrt_task_spawn: env is null but env_size > 0` |
| 栈耗尽（栈底哨兵被写坏，任务结束时检查） | `stack overflow in fiber #N: the guard canary at the stack base was overwritten (stack size N bytes)` |
| fiber 结束时仍有未关闭作用域 | `fiber #N finished with N scope(s) still open` |
| 非 x86_64-windows 目标上使用 fiber | `fiber bootstrap trampoline is unavailable on this target` |

## 6. 线程与异步

S0 明确不做：多线程调度、抢占、异步 I/O、`Pin`/状态机、裸机。所有 API 都是同步阻塞
语义，S1 的 `async` 在 S2 阶段会编译成同一套 `spawn/join/park/wake` 调用（或者加一层
`qlrt_async_*` 桥接），ABI 不需要为此改变：`park/wake` 就是最原始的 future poll 原语。

## 7. 调试与测试

- `runtime::fiber::stats()` 返回 `RuntimeStats`：`tasks_spawned`、`tasks_freed`、
  `context_switches`、`parks`、`wakes`。
- `runtime::fiber::live_task_count()` 返回仍存活（未 free）的任务数，用于泄漏测试。
- `crate::fiber::stack::Stack::canary_intact()` 可在调试期检查栈底哨兵。
- 测试：`cargo test -p ql-runtime`，其中 `tests/fiber.rs` 覆盖交错顺序、join 返回值、
  作用域 join、detached 手动 join、cancel 标志、park/wake、10k 次 spawn/join 无泄漏、
  子进程死锁陷阱。实测开销见 `target/fiber/report.md`。
