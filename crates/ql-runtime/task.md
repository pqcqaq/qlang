# ql-runtime 有栈 fiber ABI（S0–S5.3a，ABI v1.6）

本文档是 `crates/ql-runtime/src/fiber/` 的稳定契约：codegen（S1）之后只依赖这里列出的
C 符号与签名，内部实现（调度器、栈、汇编切换）可以自由演进。改动签名必须有意识地进行，
并在提交信息里注明 ABI 变更。

> v1.2（2026-12-06，S3）：新增 `qlrt_task_detach`（14 → 15 个符号）；`try_join`/`cancel`
> 的"转后台"由 codegen 组合本表原语完成，既有符号语义不变。规范见 `docs/design/concurrency.md` §7。
>
> v1.3（2026-12-06，S4.0）：新增 24 个符号——有界通道 9 个 `qlrt_chan_*`、堆原子单元
> 11 个 `qlrt_atomic_*`、受控阻塞 worker 4 个 `qlrt_thread_*`（15 → 39）；既有符号
> 语义不变，仍是 M:1 + 协作式。根上下文可以合法地阻塞在通道/worker 完成包上
> （`block_root`，不是 `qlrt_task_park`），跨线程等待按规范 §8.3 S-10 不算死锁；
> 任务句柄仍严格线程亲和，跨线程使用由 owner epoch 校验后 trap（S0 的"未定义行为、
> 不检测"从 v1.3 起改为"检测并 trap"）。规范见 `docs/design/concurrency.md` §7.1–§7.3、§8.3。
>
> v1.4（2026-12-07，S4.3）：新增 10 个文件 I/O 符号 `qlrt_io_*`（39 → 40 → 50，含 S4.2 的
> borrowed worker 入口）；Windows + `feature = "reactor"` 走 IOCP 完成端口，其它平台编译同
> 签名同步实现。既有 40 个符号签名与语义不变。规范见 `docs/design/concurrency.md` §7.4、§11.5。
>
> v1.5（2026-12-07，S5.3a-MMIO）：新增 6 个 volatile 访问符号 `qlrt_mmio_read8/16/32`、
> `qlrt_mmio_write8/16/32`（50 → 56，见 §2.4）。地址是 QL `Int`（i64），每次调用恰好一次
> volatile 访问，不依赖调度器；hosted 与 `bare` 构建导出同一份实现，因此也没有 feature 门控。
> 既有 50 个符号签名与语义不变。规范见 `docs/design/concurrency.md` §7.5、§11.6。
>
> v1.6（2026-12-07，S4.3 收尾）：新增 2 个文件 I/O 诊断符号 `qlrt_io_worker_threshold`
> （`i64 ()`，默认 1 MiB，`QL_RT_IO_WORKER_THRESHOLD` 覆盖、`0` 禁用）与
> `qlrt_io_worker_reads`（`u64 ()`，自启动以来由 worker 执行的 read 次数；56 → 58）。
> `qlrt_io_read` 在 `capacity ≥` 阈值时改由既有有界受控 worker 池执行 `ReadFile`、
> 调用 fiber park 到完成，小缓冲与同步后端保持原 inline 语义；在途 worker 读时 `close`
> 是可读 trap（不 UAF）。既有 56 个符号签名与语义不变。规范见 `docs/design/concurrency.md`
> §7.4 IO-06、§11.5。

## 1. 执行模型

- **单线程 M:1**：一个 OS 线程上跑 N 个有栈 fiber，协作式调度。调度器状态是
  `thread_local`；S4.0 起每个任务记录 owner epoch，`join`/`free`/`wake` 等句柄操作
  跨线程调用会 trap（`cross-thread use of fiber #N: task handles are thread-affine
  in S4.0 ...`），不再是未定义行为。受控阻塞 worker（§2.4）只执行宿主阻塞操作，
  不运行 fiber，也不做 work stealing。
- **根上下文**：线程入口代码（非 fiber 代码）本身也是一个上下文。它调用
  `qlrt_task_yield` 时会把就绪队列跑到暂时排空再返回；它调用 `qlrt_task_join` 时会
  挂起自己，直到目标完成或所有任务都无法推进（此时给出 deadlock 陷阱）。
- **eager 入队**：`go` 只创建并入队（句柄式与语句式 `go` 都立即入队），不切换；任务在下一个调度点（`join` / `yield`
  / 当前任务结束）开始运行。
- **栈**：每个任务固定 16 KiB（可通过 `stack_size` 参数覆盖，最小 4 KiB，自动向上
  对齐到 16 字节）。Windows 上分配 `VirtualAlloc` 内存并把最低页设为 `PAGE_GUARD`，
  Linux/Android 上 `mmap` + `mprotect(PROT_NONE)` 保护页；两者都不可用或分配失败时
  退回普通堆栈 + 256 字节红区（红区内填充哨兵）。保护页溢出由 OS 直接终止进程
  （fail-closed，无诊断文本）；红区路径在任务入口/恢复处检查，trap 见 §5。
  默认大小的受保护栈释放后进线程本地栈池（上限 64），spawn 复用。
- **阻塞**：`join` / `park` 只阻塞"当前 fiber"，不会阻塞 OS 线程；被阻塞期间调度器
  继续在就绪队列上推进其它 fiber。
- **唤醒**：`join` 的目标完成时唤醒其 joiner；`qlrt_task_wake` 唤醒被 park 的任务：
  目标处于 `Blocked` 时立刻入就绪队列，处于 `Running` 时记一次"唤醒许可"
  （`wake_pending`，下一次 `park` 直接返回，不丢事件），`Ready`/`Done` 时无操作。
- **外部等待（S4.0）**：通道/worker 等由本线程之外推进的等待会把根上下文或 fiber
  放进 `block_external`。根上下文走 `block_root`（挂起自己、让就绪队列推进），
  不是 `qlrt_task_park`，因此 `main` 里做阻塞收发合法。就绪队列空而有在线 worker
  时，调度器阻塞 OS 线程等完成包（规范 S-10，不判死锁）；全部上下文都堵在本线程
  通道上时，1 s 耐心窗口后带提示 abort。

## 2. ABI 签名表

所有符号都是 `extern "C"`、`#[no_mangle]`，在目标平台上可直接被 LLVM 生成的代码调用。
指针句柄 `QlTask*` / `QlScope*` 是不透明句柄，布局不对外承诺。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_task_spawn` | `*mut QlTask (thunk: extern "C" fn(*mut u8, *mut u8), env: *const u8, env_size: usize, out_size: usize, stack_size: usize)` | 创建 detached 任务并入队；`env` 按 `env_size` 拷贝一份，`out` 为零初始化的 `out_size` 字节结果缓冲；`stack_size == 0` → 16 KiB；句柄归调用方，需 `join` + `free` |
| `qlrt_scope_spawn` | 同上 | 创建任务并挂到最内层 nursery 作用域，由 `qlrt_scope_exit` 负责 join + free；语句形式 `go` 使用它；没有活动作用域时 trap |
| `qlrt_task_join` | `*mut u8 (task: *mut QlTask)` | 阻塞当前 fiber 直到目标完成，返回结果缓冲；对已完成任务立即返回；重复 join trap |
| `qlrt_task_try_join` | `bool (task: *mut QlTask)` | 非阻塞查询是否已完成（不消费 join 状态；codegen 用它组合 `try_join`：true → `join`+`free`，false → `detach`） |
| `qlrt_task_result` | `*mut u8 (task: *mut QlTask)` | 结果缓冲；任务未完成返回 null |
| `qlrt_task_free` | `void (task: *mut QlTask)` | 释放已完成任务；未完成 / 挂靠 scope 的任务 trap；释放后句柄不可再用 |
| `qlrt_task_cancel` | `void (task: *mut QlTask)` | 设置协作式取消标志，不中断正在运行的 fiber；只置位，转后台由调用方随后 `qlrt_task_detach` 完成 |
| `qlrt_task_detach` | `void (task: *mut QlTask)` | 转后台：把任务从 nursery 摘出、结果丢弃，结束后由运行时释放记录/栈/结果缓冲；已完成的任务立即释放；已 detach / 已 join 的句柄 trap |
| `qlrt_task_cancelled` | `bool (task: *mut QlTask)` | 读取取消标志（任务内可用 `qlrt_task_self()` 自查）；根上下文传 null 返回 false |
| `qlrt_task_yield` | `void ()` | 当前 fiber 排到就绪队列尾部；根上下文把就绪队列跑到排空 |
| `qlrt_task_self` | `*mut QlTask ()` | 当前 fiber 句柄；根上下文返回 null |
| `qlrt_task_park` | `void ()` | 挂起当前 fiber 直到 `qlrt_task_wake`；根上下文调用 trap |
| `qlrt_task_wake` | `void (task: *mut QlTask)` | 唤醒被 park / join 等待中的任务；对已完成任务无操作 |
| `qlrt_scope_enter` | `*mut QlScope ()` | 打开 nursery 作用域，可嵌套 |
| `qlrt_scope_exit` | `void (scope: *mut QlScope)` | 关闭最内层作用域：按 `go` 提交顺序 join 并 free 其内任务；句柄不匹配 / 已关闭 trap |

### 2.1 通道（ABI v1.3，`chan.rs`）

通道是 `std.chan.chan[T]` 的底座：容量 0 = 会合通道；发送/接收无法立即完成时阻塞**调用上下文**，
阻塞期间调度器继续推进其它任务。元素按 `elem_size` 字节复制。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_chan_new` | `*mut u8 (elem_size: usize, capacity: usize)` | 分配通道；`elem_size` 1..=4096、`capacity` <= 1<<20，越界 trap |
| `qlrt_chan_send` | `i32 (*mut u8, value: *const u8)` | 复制一个元素入队；满则阻塞；0 = 入队、1 = 已关闭 |
| `qlrt_chan_recv` | `*mut u8 (*mut u8)` | 取出元素复制到本线程接收缓冲并返回其地址（下次同线程通道操作前有效）；空且未关则阻塞；关闭且空返 null |
| `qlrt_chan_try_send` | `i32 (*mut u8, *const u8)` | 0 = 入队、1 = 已关闭、2 = would-block |
| `qlrt_chan_try_recv` | `*mut u8 (*mut u8)` | null = 当前无值（would-block 或关闭且空） |
| `qlrt_chan_close` | `void (*mut u8)` | 幂等关闭并唤醒全部等待者；缓冲内元素仍可被 recv 排空 |
| `qlrt_chan_free` | `void (*mut u8)` | 释放；未先 close 或仍有等待者时 trap |
| `qlrt_chan_capacity` | `usize (*mut u8)` | 设计容量（会合通道为 0） |
| `qlrt_chan_len` | `usize (*mut u8)` | 当前缓冲元素数（会合通道恒 0） |

### 2.2 原子（ABI v1.3，`atomic.rs`）

单元是 16 字节头（魔数 + 数据宽度）+ 8 字节对齐的数据区；内存序用 `i32`：0=relaxed、
1=acquire、2=release、3=acq_rel、4=seq_cst。load 只收 0/1/4、store 只收 0/2/4、
compare-exchange 失败序不得强于成功序；非法组合 trap。`qlrt_atomic_fence` 接受全部五档：
0=relaxed 是合法 no-op（C++ `atomic_thread_fence` 语义），1..=4 映射到对应栅栏，非法序仍 trap。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_atomic_alloc` / `qlrt_atomic_free` | `*mut u8 (bytes: usize)` / `void (*mut u8)` | 分配/释放单元（1..=4096 字节） |
| `qlrt_atomic_load_i64` / `store_i64` | `i64 (*mut u8, i32)` / `void (*mut u8, i64, i32)` | 8 字节读写 |
| `qlrt_atomic_fetch_add_i64` | `i64 (*mut u8, delta: i64, i32)` | 原子加，返回旧值 |
| `qlrt_atomic_compare_exchange_i64` | `i64 (*mut u8, expected: i64, desired: i64, success: i32, failure: i32)` | 成功写入 desired；返回旧值（等于 expected 即成功） |
| `qlrt_atomic_load_u8` / `store_u8` | `u8 (*mut u8, i32)` / `void (*mut u8, u8, i32)` | 1 字节单元 |
| `qlrt_atomic_load_ptr` / `store_ptr` | `*mut u8 (*mut u8, i32)` / `void (*mut u8, *mut u8, i32)` | 指针宽度单元 |
| `qlrt_atomic_fence` | `void (i32)` | 栅栏：0=relaxed 合法 no-op；1..=4 映射到对应栅栏；非法序 trap |

### 2.3 受控阻塞 worker（ABI v1.3，`thread.rs` + `owner.rs`）

worker 池大小 = `available_parallelism` 夹到 2..=4；worker 只执行宿主阻塞操作，完成后把
"唤醒目标"投递回 owner 线程的队列（Mutex + Condvar），绝不跨线程解引用任务指针。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_thread_sleep` | `void (millis: u64)` | 在 worker 上睡眠，调用上下文 park 到完成包到达（S-10） |
| `qlrt_thread_spawn_blocking` | `u64 (function: extern "C" fn(*mut u8), env: *mut u8, env_size: usize)` | 投递 thunk；`env` 所有权移交并在完成后释放；`env_size > 0` 且 `env` null trap |
| `qlrt_thread_spawn_blocking_borrowed` | `u64 (function: extern "C-unwind" fn(*mut u8), env: *mut u8)` | S4.2 借用式投递：`env` 归调用方（不复制、不释放）；thunk 的 panic 在 worker 边界被拦截 |
| `qlrt_thread_wait` | `i32 (job_id: u64)` | 等待完成：0 = 完成、1 = 未知/已回收 id；只允许派发它的 owner 线程调用 |
| `qlrt_thread_workers` | `usize ()` | 池大小 |

S4.2 的实现约定（`thread.rs`）：

- 每个作业记录 `owner epoch`、`done` 与 `outcome`；worker 在 `catch_unwind` 里执行 thunk，
  先写 outcome、再写 done、最后向 owner 投递完成包（Release/SeqCst 顺序保证 owner 读得到结局）。
- worker 上的 panic MUST 在 worker 边界被拦下（`outcome = PANICKED`），`qlrt_thread_wait`
  看到该结局时以确定文本 trap；隔离后 worker 线程继续服务后续作业，池不塌缩。
- 完成记录在 `wait` 成功时回收；回收与派发顺序无关，跟随每个作业自己的完成事件。
- `env` 的两种所有权模式按入口区分：非 borrowed 入口转移给运行时（作业 `Drop` 释放，
  按 8 字节对齐），borrowed 入口只借不释放。

内部符号（不是 ABI，仅供本 crate 使用）：

| 符号 | 签名 | 用途 |
| --- | --- | --- |
| `qlrt_task_switch` | `void (*mut *mut u8, *mut u8)` | 保存当前上下文到 `from_sp` 指向的槽，恢复 `to_sp` 指向的上下文（`global_asm!`） |
| `qlrt_task_bootstrap` | `void ()` | 新 fiber 的第一条指令：对齐栈、取 `rbx` 里的任务指针、调 `qlrt_task_body` |

### 2.4 MMIO（ABI v1.5，`mmio.rs`；hosted 与 `bare` 共用）

`std.mmio` 的底座：6 个符号，地址统一 `Int`（i64），函数体只有一次 `read_volatile` /
`write_volatile`。它们不触碰调度器、不加锁、不分配，也不参与 `#[cfg]` 分支——32 位裸机目标上
地址仍是 i64（与 S5.0 的 ABI 字宽规则一致），所以同一份 `mmio.rs` 进两种静态库。

| 符号 | 签名 | 语义 |
| --- | --- | --- |
| `qlrt_mmio_read8` | `u8 (addr: i64)` | 一次 `read_volatile(addr as *const u8)` |
| `qlrt_mmio_read16` | `u16 (addr: i64)` | 一次 `read_volatile(addr as *const u16)`；地址须 2 字节对齐 |
| `qlrt_mmio_read32` | `u32 (addr: i64)` | 一次 `read_volatile(addr as *const u32)`；地址须 4 字节对齐 |
| `qlrt_mmio_write8` | `void (addr: i64, value: u8)` | 一次 `write_volatile(addr as *mut u8, value)` |
| `qlrt_mmio_write16` | `void (addr: i64, value: u16)` | 一次 `write_volatile(addr as *mut u16, value)`；地址须 2 字节对齐 |
| `qlrt_mmio_write32` | `void (addr: i64, value: u32)` | 一次 `write_volatile(addr as *mut u32, value)`；地址须 4 字节对齐 |

- **不校验地址。** 规范 B-01 只要求目标平台有 volatile MMIO；越界或非设备地址是调用方责任，
  运行时不会 panic/trap（也不读语义，只做一次 volatile 访存）。
- **不改变 `unsafe` 边界。** QL 侧取地址仍要 `(unsafe { &cell }) as Int`；符号本身是
  `extern "C"`，与 `std.mmio` 的 6 条声明一一对应。
- **能力。** `capability.rs` 的 `mmio`（stable name `"mmio"`）描述这 6 个符号；
  hosted 与 `bare` 都提供，因此裸机白名单里它不算“宿主独有”。
- **验收。** `cargo test -p ql-runtime` 的 mmio 4 例（宽度签名、字节/半字/字往返、连续访问
  不缓存）不依赖硬件；宿主行为另由 `crates/ql-cli/tests/project_run_s5_mmio.rs` 覆盖。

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
| 红区栈溢出（无保护页时的兜底，任务入口/恢复检查） | `stack overflow in fiber #N (entry|resume): saved stack pointer is outside the N-byte stack (guard G bytes); the fiber recursed past its fixed stack` / `stack overflow in fiber #N (resume): the guard canary at the stack base was overwritten (stack size N bytes)` |
| 对已 detach 任务 join / free / 再次 detach | `join of detached fiber #N: detach transferred ownership to the runtime` / `free of detached fiber #N: the runtime owns it and frees it on completion` / `detach of already-detached fiber #N` |
| detach 已 join 的任务 | `detach of fiber #N: the task was already joined` |
| fiber 结束时仍有未关闭作用域 | `fiber #N finished with N scope(s) still open` |
| 非 x86_64-windows 目标上使用 fiber | `fiber bootstrap trampoline is unavailable on this target` |
| 跨线程使用任务句柄 | `cross-thread use of fiber #N: task handles are thread-affine in S4.0 (owner epoch A, current thread epoch B); only the owner thread may join, free or wake a task` |
| 通道未 close 就 free | `qlrt_chan_free: channel is still open; call qlrt_chan_close first` |
| 释放仍有等待者的通道 | `qlrt_chan_free: N task(s) are still waiting on this channel` |
| 通道句柄 null / 魔数不符 | `qlrt_chan: null channel handle` / `invalid channel handle (magic mismatch)` |
| 通道参数越界 | `qlrt_chan_new: element size N out of range (expected 1..=4096)` / `qlrt_chan_new: capacity N exceeds the limit M` |
| 原子单元 null / 未对齐 / 魔数不符 | `qlrt_atomic: null atomic cell handle` / `qlrt_atomic: misaligned atomic cell handle` / `qlrt_atomic: invalid atomic cell handle (magic mismatch)` |
| 原子宽度不足 / 非法内存序 | `qlrt_atomic: cell is N byte(s) wide but this operation needs M` / `qlrt_atomic: memory order N is not valid for a load`（store / compare-exchange 各有对应文本） |
| worker 池不可用 / 作业丢失 | `qlrt_thread_sleep: the blocking worker pool is unavailable` / `qlrt_thread_wait: ...` |
| worker 作业 panic（S4.2 隔离后由 `wait` 转成 trap） | `qlrt_thread_wait: the blocking job panicked on its worker thread; panics must not cross the fiber boundary (A-02)` |
| 在非 owner 线程 wait 阻塞作业 | `qlrt_thread_wait: a blocking job can only be waited on the owner thread that spawned it` |
| 通道全堵死（1 s 耐心窗口） | `deadlock: no runnable task; ...; all N blocked context(s) are waiting on channels and no other OS thread woke them within 1000ms; the channel's peer can never run on this thread` |

## 6. 线程与异步

本运行时明确不做：多线程**调度**（work stealing / M:N / 任务在 worker 上运行）、抢占、
S4.0 的异步 I/O/reactor（S4.3）、`Pin`/状态机、裸机。所有 API 都是同步阻塞语义；
S4.0 起有一个 2–4 线程的受控阻塞 worker 池（只跑宿主阻塞操作，完成后跨线程投递唤醒），
这是 S-05 的"外部等待"扩展，不改变 M:1 调度模型。S4.2 起池支持借用式 thunk
（`qlrt_thread_spawn_blocking_borrowed`）：QL 函数值作为裸 C 函数指针传入，stdlib 用
`std.task.spawn_blocking(fn, env)` / `std.task.join_blocking(job)` 暴露；worker 上
**不跑 fiber**，panic 在 worker 边界被隔离（A-02），不会展开到 owner 栈。语言面是
`go` + `scope` + 仿射 `Task[T]`，旧 `async`/`await`/`spawn`/`for await` 与六个
`qlrt_async_*` 钩子已删除（S3 清理了运行时里残留的 hook/executor 表面）；
`park/wake` 仍是未来阻塞原语的底座。

## 7. 调试与测试

- `runtime::fiber::stats()` 返回 `RuntimeStats`：`tasks_spawned`、`tasks_freed`、
  `context_switches`、`parks`、`wakes`。
- `runtime::fiber::live_task_count()` 返回仍存活（未 free）的任务数，用于泄漏测试。
- `crate::fiber::stack::Stack::canary_intact()` 可在调试期检查栈底哨兵。
- 测试：`cargo test -p ql-runtime`。`tests/fiber.rs`（19 例）覆盖交错顺序、join 返回值、
  作用域 join、detached 手动 join、cancel 标志、park/wake、10k 次 spawn/join 无泄漏、
  子进程死锁陷阱，以及 S3 的 detach 所有权/回收、`try_join` + `detach` 组合、
  根上下文 `cancelled`、保护页溢出 fail-closed、红区兜底路径。`tests/chan_atomic_thread.rs`
  （17 例，实测于 2026-12-06）覆盖通道 FIFO/会合握手、根上下文阻塞收发、关闭后排空、
  try_* 的 would-block、原子 fetch_add 并发与 compare-exchange 旧值、跨线程 worker 唤醒、
  任务记录回收、以及 6 个 trap 子进程探针（未 close 就 free、null 句柄、通道全堵死死锁、
  非法内存序、非法失败序、跨线程任务句柄）。`fiber/tests.rs`（8 例，S4.2）覆盖 borrowed
  作业完成唤醒、四个并发 job 各自 join、两个 fiber 同时阻塞在 worker 上后都能 join、
  池耗尽（workers + 3 个作业）全部完成、完成记录按作业自身完成顺序回收，以及 worker
  panic 的两个子进程探针（panic 转 trap、panic 隔离后池继续服务）。`stack.rs` 单测覆盖
  保护页/红区布局与栈池复用。实测开销见 `target/fiber/report.md`。
