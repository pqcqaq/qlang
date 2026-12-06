# M:N 多线程调度评估（S4.4）

> 状态：评估报告（docs-only，不含产品代码改动）
>
> 实测日期：2026-12-07（+08:00）
>
> 基线 HEAD：`4186f93fe0c7a96c329dce50b280f2198d1b16ac`（`main = 4186f93f`）
>
> 事实源：`docs/design/concurrency.md` v1.3（Baseline `983cf53a`，§2.3 决策登记与 §14 版本规则）、`target/s4design/plan.md` §2/§9 S4.4、`crates/ql-runtime/task.md`、`target/archive/s4-report.md`（S4.0 实测数据）
>
> 结论：**S4 不实施 M:N，也不写原型**；进入 v2 前需先满足本报告 §9 的触发条件。

本报告回答 S4.4 的六个问题：M:N 是否值得（吞吐/唤醒延迟实测与判断标准）、无 Send/Sync 的安全边界能否接受、B-03 唤醒如何推广、为什么明确不做 work stealing、若批准原型的 feature-gate 方案与代价、建议结论与触发条件。报告内所有数字均为本机实测，命令与 HEAD 见 §10 与各表标注；其中被标注为“参考/上界”的 M:N 数值来自现有跨线程唤醒路径的实测，用于给出量级判断，**不是 M:N 原型实测**。

## 1. 结论摘要

| 问题 | 结论 | 关键依据 |
| --- | --- | --- |
| M:N 是否值得 | **现在不值得**：M:1 的切换/创建/通道成本已足以支撑协作式并发；CPU 并行可由 `spawn_blocking` 拿到 4 路并行（实测 3.76–3.93×），且 QL 侧尚未暴露该原语，需求未被证实 | §3、§4 |
| 无 Send/Sync 的安全边界 | **可以接受，但有条件**：M:1 下安全代码本来就不存在跨线程共享（T-06/C-12），M:N 不会新增安全代码的竞争面；变的是 `unsafe` 裸指针共享从“事实串行”变成“真并发”。可接受的前提是 v2 把该责任写进 unsafe 契约，并保持任务句柄/chan waiter 的 worker 亲和 | §5 |
| B-03 唤醒推广 | 可推广为“per-worker 就绪队列 + 远程唤醒队列 + 目标 worker 调度点投递”，与 B-03 的“唤醒延迟到目标调度点”语义一致；不得在生产者线程执行任务或解引用任务状态 | §6 |
| work stealing | **不做，理由成立**：与 B-03 的延迟语义、A-05 的句柄亲和、S-05 的协作无抢占、线程本地栈所有权、以及“不承诺公平性”均冲突；需要先有任务迁移协议才谈窃取 | §7 |
| 原型方案 | 若批准：`crates/ql-runtime` 加 `mn` feature（默认 off）+ 新增 `fiber/worker.rs`（约 600 行），默认构建与 ABI 表面不变；评估 3 人日 + 原型 5 人日 + CI 矩阵与 v2 草案成本 | §8 |
| 建议 | **不做（不写原型、不进默认构建、不进 v2 现在）**；仅当 §9 的 T1–T4 全部成立才重新评估 | §9 |

## 2. 评估范围与方法

- 评估对象：`crates/ql-runtime/src/fiber/` 的 M:1 调度器（`sched.rs` 932 行、`stack.rs` 484、`owner.rs` 208、`task.rs` 216、`switch.rs` 128、`chan.rs` 546、`atomic.rs` 315、`thread.rs` 256、`abi.rs` 194、`mod.rs` 64、`trap.rs` 15，合计 3358 行），以及其 ABI v1.3 表面（39 符号，`concurrency.md:167`）。
- 方法：不改任何产品源码，在独立 worktree（`F:\qlang\target\mneval\wt`，branch `mn-eval`，干净 `4186f93f`）上构建 runtime 测试与自写基准；基准 crate 位于 `F:\qlang\target\mneval\bench`（仓库外，不提交），通过 path 依赖直接调用 `ql-runtime` 的 ABI，测量面与运行时真实路径一致（`qlrt_task_*`、`qlrt_chan_*`、`qlrt_thread_spawn_blocking`/`qlrt_thread_wait`）。
- 数据判定：M:1 行为用当前实现实测；M:N 未实现，其成本用现有 owner 队列跨线程唤醒路径（`owner.rs:117/145/172` + Condvar）作为“上界参考”量级，并明确标注为参考值。
- 基线校验：`cargo test -p ql-runtime --release` 全绿（45 unit + 17 `chan_atomic_thread` + 19 `fiber` = 81 passed，0 failed，0 ignored），日志 `target/mneval/logs/cargo-test-ql-runtime.txt`。

## 3. 现有 M:1 基线实测

以下全部实测于 HEAD `4186f93f`、2026-12-07，REPS=5、取中位（min/max 见日志）。命令见 §10。

| 指标 | 实测值（HEAD `4186f93f`，2026-12-07） | 日志 |
| --- | --- | --- |
| fiber 切换（16 fiber ping-pong） | **25.8–26.2 ns/switch**（4 轮中位 25.9） | `bench-all-run1..4.txt` |
| 单 fiber yield 成本 | 19.5–19.6 ns/yield | 同上 |
| 串行 spawn+join+free（单条） | **223.7–228.0 ns/op** | 同上 |
| 批量 spawn（4096 任务） | 3015–3139 ns/task | 同上 |
| 批量 join+free | 1857–1979 ns/task | 同上 |
| 10k 任务一次性 spawn | 2969–3143 ns/task | `bench-stress-run1/2/3.txt` |
| 10k 任务 join+free | 1821–2057 ns/task | 同上 |
| 常驻 64 任务 churn | 119.9–123.2 ns/op | 同上 |
| chan 会合（每 rendezvous） | **88.9–89.6 ns**（round-trip 178.7–179.1 ns） | `bench-all-run3/4.txt` |
| 有界 chan（cap=1024） | 22.2–22.3 ns/pair | 同上 |
| 跨线程完成唤醒（worker→owner） | **p50 800 ns；p90 2400 ns；p99 4900–5800 ns；p999 11000–61900 ns；max 74500–120400 ns** | 同上 |
| 对照：OS 线程 ping-pong（std::mpsc） | p50 600–700 ns；p99 6700–7000 ns；max 50000–55100 ns | 同上 |
| `spawn_blocking` 4 worker 小作业吞吐 | **3.19–3.36 M jobs/s** | `bench-workerthru-run3/4.txt` |
| `spawn_blocking` 4 个 CPU-bound 作业 | **3.76–3.93×** 加速（4 个 `std::thread` 对照 3.76–3.86×） | 同上 |
| 每任务栈成本 | 16 KiB 栈 + 4 KiB 保护页 ≈ **20.4 KiB committed**（1 万任务 199.7 MiB private，空载 0.6 MiB；差值 199.1 MiB / 10000） | `bench-memhold-sampled.txt` |

口径说明：`Instant::now` 在 Windows 上的分辨率约 100 ns（`now` 模式 p90–p999 = 100 ns），因此亚微秒值带有量化误差；`spawn+join+free` 串行值包含计时开销，批量 churn 值（119.9 ns/op）更接近真实调度成本。

**基线判断**：M:1 的切换（≈26 ns）、会合（≈89 ns）、有界通道（≈22 ns）开销与 Go/Rust 的协作式原语同量级或更低；创建/回收（≈120–226 ns/任务，10k 任务压测 p50 3.0–3.1 µs/task 含 enqueue）足以支撑“每请求一任务”之外的常规并发。真正缺少的不是“更便宜的切换”，而是 **CPU 并行**——见 §4。

## 4. M:N 是否值得：吞吐、唤醒延迟与判断标准

### 4.1 CPU 并行是 M:N 唯一实质收益

`cpuscale`（每 worker 跑满相同工作量，`aggregate_speedup = threads × single_thread_s / wall_s`，HEAD `4186f93f`，2026-12-07）：

| 并行载体 | 并行度实测 | 日志 |
| --- | --- | --- |
| 4 条 CPU-bound fiber（`go`，M:1） | **1.00×**（wall 0.1787–0.1813 s ≈ 4 × single 0.0449 s，确认完全串行） | `bench-cpuscale-run2/3.txt` |
| OS 线程 1/2/4/8/16/24 | 1.00 / 1.98 / 3.96 / 7.83 / 12.65 / 17.48（run2）；run3 为 1.00/1.98/3.95/7.23/12.70/13.83 | 同上 |
| `spawn_blocking` 4 作业（4 worker 池） | 3.76–3.93×，与 4 个 `std::thread` 对照（3.76–3.86×）持平 | `bench-workerthru-run3/4.txt` |

结论：M:N 若实现，4 条 CPU-bound fiber 的理论加速比约 **3.92–3.94×**（`hypothetical_mn_speedup`，按 4 worker 折算），即与现有 `spawn_blocking` 池的 3.76–3.93× 相同——**现有 M:1 + 固定 4-worker 阻塞池已经拿到 4 路 CPU 并行**（`thread.rs:40` 的 `MAX_WORKERS=4`），M:N 不会把这个数字显著提高；它只改变“谁执行 fiber”，不增加可用核心数。24 核机器的 16 线程对照达 12.6–12.7×，但那需要线程池扩容（S4.2 未做、且 S4 不承诺），与 M:N 无关。

同时注意：M:N **不是抢占式**（`concurrency.md:284` S-05：协作式、无抢占、无公平性承诺），CPU-bound fiber 不主动 yield 就会占住 worker，窃取也不搬正在跑的 fiber（§7）。因此“多条 CPU-bound fiber 自动并行”这一收益只在程序员显式分段 + yield 时成立；对多数计算负载，`spawn_blocking` 才是自然工具，而它在 QL 侧尚未暴露（`stdlib/packages/thread/src/lib.ql` 只有 `sleep`/`workers`，`spawn_blocking` 仅有 ABI 与运行时实现）。

### 4.2 唤醒延迟

同线程 fiber 唤醒路径实测 ≈89 ns（chan 会合）；跨线程完成唤醒（当前唯一跨线程路径：4-worker 池 → owner，Condvar + Mutex 队列，`owner.rs:117/145/172`）实测 **p50 800 ns、p99 4.9–5.8 µs**，与 OS 线程 ping-pong（p50 600–700 ns、p99 6.7–7.0 µs（早期轮次曾到 8.1–9.0 µs））同量级。M:N 的远程唤醒将是同一机制的推广（per-worker 唤醒队列 + park/unpark），因此可把上述数据视为 M:N 跨 worker 唤醒的**上界参考**；同 worker 本地投递仍走 ≈89 ns 的快速路径。

判定：P99 在 5–6 µs 量级，对服务端/交互式并发足够（远低于一帧/一次 RPC 的预算）；对硬实时（MCU、B-03 场景）不适用，但 S5 仍保持 M:1，M:N 只可能作为 hosted 能力（`concurrency.md:405` 非目标、§7 平台列）。

### 4.3 判断标准（写死，供后续复用）

M:N 值得做，当且仅当以下四条**同时**成立：

1. **收益**：真实 QL 负载中存在 ≥4 条可并行 CPU-bound fiber，或海量短任务使 `spawn_blocking` 池排队/阻塞语义不匹配；在代表性基准上 M:N 相对 M:1 的端到端提升 ≥2×（不是微基准）。
2. **延迟**：跨 worker 唤醒 P99 ≤10 µs，且 10k 任务 / 4 worker 压测无饥饿、无死锁（[RT] 验收面，plan §9 S4.4）。
3. **安全契约**：v2 规范草案已含跨线程安全边界、任务句柄亲和与唤醒语义（见 §5/§6）。
4. **平台**：至少 2 个平台可交付（Windows x86_64 目前已有；Linux x86_64 需先移植 `switch.rs:31` 的 Windows-only 上下文切换与 `stack.rs` 保护页机制）。

当前实测对照：第 2 条已达标（p99 4.9–5.8 µs），第 1 条**未被证实**且现有 `spawn_blocking` 已覆盖 4 路并行，第 3、4 条不成立 → **现在不值得**。

## 5. 无 Send/Sync 的安全边界能否接受

### 5.1 今天的边界由什么保证

- `concurrency.md:131` **T-06**：任务参数 MUST 完全拥有，语言没有用户级引用，任务间不共享数据；跨任务共享只能走裸指针 + `unsafe`（`concurrency.md:87` C-12：`go` 实参不继承外层 unsafe，裸指针只复制值，pointee 生命周期由调用者保证）。
- `concurrency.md:110` **E-04**：参数按值复制进任务帧，`go` 立即入队不执行。
- `concurrency.md:193` **A-05**：chan/atomic 句柄规则；**任务句柄严格线程亲和**，跨线程 join/free/wake 按 owner epoch trap（`sched.rs:901/909-917`）。
- `concurrency.md:265-267` **TH-01**：`owner_epoch` 标识归属线程；唤醒目标投递到 owner 队列（Mutex + Condvar），**不跨线程直接解引用任务指针**。

因此在 M:1 下，安全 QL 代码根本不存在跨线程共享（不是“约定”，是类型/语法级：没有引用、T-06 禁借用逃逸），唯一的数据竞争面是用户显式 `unsafe` 裸指针；而单 OS 线程 + 协作调度意味着“任意两条 fiber 之间只在调度点交错”，`unsafe` 共享在非调度点不可能并发——这就是当前“事实串行”的边界。

### 5.2 M:N 改变了什么、没改变什么

**没改变**：安全代码仍然不能跨任务共享（T-06 不变），所以 **M:N 不会让任何安全 QL 程序出现数据竞争**；这一点与 Rust 的“没有 `Send/Sync`”不同——Rust 没有 Send 仍可传引用，QL 是干脆没有共享表达式。

**改变了**：
1. `unsafe` 裸指针共享从“事实串行”变成“真并发”：C-12 的调用者责任需要从“生命周期”扩展到“并发同步责任”（用 `std.atomic`/`std.chan` 或自建锁）。
2. 任务句柄的“线程亲和”（A-05）必须重新定义为“worker 亲和”，否则跨 worker join/free 会触发 owner epoch trap；`task.rs:51` 的 `owner_epoch`、`owner.rs:75/82/86/105` 的 EPOCH/REGISTRY、`sched.rs:130-131` 的登记都要从“线程”变为“worker”。
3. 运行时内部的线程本地假设要逐个改：`sched.rs:31` 的 `thread_local! STATE`、`stack.rs:54` 的 `STACK_CACHE`（64 项、16 KiB 栈 + 4 KiB guard，`stack.rs:22/50/63`）、`owner.rs:75` 的 `EPOCH`、`chan.rs:292` 的线程本地结构——全部要 per-worker 化，或随任务迁移（前提是先有迁移协议）。
4. `REGISTRY` 只增不删（`concurrency.md:398`）：M:N 下线程数固定为 worker 数，泄漏规模可控（不新增风险），但 epoch 单调性检查的窗口更宽。

### 5.3 判定

**可以接受，但仅作为“文档化契约”接受，不能当成类型系统保证**：

- 安全代码面：不变，可接受（无新增竞争面）。
- `unsafe` 面：风险等级中-高（不可编译期检查），但这是 C-12 已有责任的并发延伸，且与 Rust `unsafe impl Send` 的举证责任同构；`std.atomic`（S4.1 已落地，`atomic.rs` 315 行）提供了自同步工具。
- 句柄/waiter 面：**只有保持 worker 亲和（不做任务迁移）才能低成本接受**；一旦引入迁移/窃取，A-05 与 TH-01 必须重定义，属于 v2 草案的核心工作，不能在 S4 草率处理——这也是 §7 不做 work stealing 的根本原因之一。

若进 v2，规范必须写明四条：(a) 安全代码不可跨 worker 观察共享（T-06 不变）；(b) `unsafe` 跨 worker 共享须自备同步，且不得依赖“非调度点无并发”的旧假设；(c) 任务句柄保持 worker 亲和（跨 worker 使用 trap）；(d) B-03 的唤醒延迟语义不变（§6）。

## 6. B-03 唤醒推广方案

B-03（`concurrency.md:297`）：唤醒 MUST 延迟到目标调度点，不在调用者处执行被唤醒任务（保证中断/ISR 侧安全与可预测延迟）。M:1 的等价实现是 owner 队列：`owner.rs:117 notify` 入队 + Condvar、`sched.rs:485 deliver_wake`、`sched.rs:155 take_pending_wakes` 在调度循环里排空。

M:N 下的推广形态（若做原型，按此实现）：

1. **per-worker 就绪队列**：每个 worker 一个 FIFO ready deque（保持 S-05 的 FIFO 与无公平性承诺）；worker 只从自己队列取任务执行。
2. **远程唤醒队列**：每个 worker 一个 MPSC 唤醒队列（或 Mutex+VecDeque，量级同 `owner.rs:54`）。生产者（任意 worker / 宿主阻塞池完成路径 / 定时器）只投递一条 **唤醒记录**（任务标识 + 目标 worker epoch），**不**在生产者线程触碰任务状态、不执行任务——满足 B-03 与 TH-01 的“不跨线程解引用”。
3. **目标 worker 调度循环**：`drain remote wakes（有界，如每轮 64 条）→ 非空则唤醒目标任务入 ready → 执行 ready FIFO → 无 ready 且无外部等待（S-10）则 park`。有界排空保证公平/避免活锁；park 用 OS 原语（Condvar 或 `WaitOnAddress`），实测该路径 p50 800 ns / p99 4.9–5.8 µs，同 worker 本地投递保持 89 ns 量级。
4. **睡眠/定时器**：worker 本地定时器集合；跨 worker 的 sleep 也投递到目标 worker 队列，语义与 B-03 一致（目标调度点处理）。
5. **硬约束**：任何跨 worker 消息不得携带任务栈指针或裸任务指针；task 句柄保持 worker 亲和（A-05 改 worker 版），跨 worker 使用直接 trap（快速失败优于静默竞争）；worker 数量固定（`thread.rs:40` 同款 cap），REGISTRY 只增不删（`concurrency.md:398`）的风险不变。
6. **实测依据**：现有 owner 队列路径就是“唤醒延迟到目标线程调度点”的 M:1 实现（p50 0.8 µs / p99 4.9–5.8 µs），M:N 推广后的成本与之同阶；无需引入第三套唤醒机制。

方案与 S-05/S-08/S-10、A-05、TH-01 全部兼容，且**不需要** work stealing 参与。

## 7. 为什么明确不做 work stealing

1. **与 B-03 语义冲突**：窃取意味着在窃贼 worker 上立即执行别人的任务，唤醒/执行点不可预测；B-03 的延迟模型（延迟到**目标** worker 调度点）正是为了中断安全与可测延迟。M:N 若靠窃取取负载均衡，等于放弃 B-03 的可预测性。
2. **与 A-05/TH-01 的句柄亲和冲突**：任务句柄严格线程（worker）亲和；chan waiter 登记了 owner epoch 与任务指针（`chan.rs:147-151/173-175/183-190`）；任务被窃取后，所有已登记的 waiter/唤醒目标都要重登记，且与并发唤醒存在竞态。这是任务迁移协议，不是“搬队列”这么小的工作。
3. **S-05 无抢占**：窃取无法抢占正在运行的 fiber，只能搬 ready 队列中的任务；对 CPU-bound 长任务零帮助，对短任务反而增加锁/原子/缓存迁移成本（切换仅 26 ns，搬一次可能更贵）。
4. **线程本地栈所有权**：栈缓存（`stack.rs:54`）与保护页（`stack.rs:63`）是线程本地资源；任务跨 worker 迁移需要把栈所有权/栈池改成共享或随任务移动，引入新的同步点，无 GC 下手动证明生命周期正确性成本高。
5. **无公平性承诺**：S-05 明确不承诺公平性；不做窃取就无需假装均衡，只要在文档里写明“负载不均由用户划分任务/使用阻塞池解决”。`concurrency.md:406` 已写明 S4.0 不做 work stealing，`:254` worker 只跑宿主阻塞操作。
6. **顺序**：先有 v2 的任务迁移协议（waiter 重登记 + 栈所有权转移 + 句柄亲和重定义），才谈窃取；该协议的复杂度远高于本报告 §8 的 per-worker 队列原型，不在 S4/S4.4 范围（plan §2 理由 2）。

## 8. 若批准原型：feature-gate 方案与代价

### 8.1 方案（保持默认语义不变）

- **feature gate**：`crates/ql-runtime/Cargo.toml` 增加 `mn = []`（默认 `default = ["hosted"]` 不变，`hosted` 不隐含 `mn`）；`bare`/thumbv7m 路径完全不参与（无 OS 线程，`concurrency.md:405`）。默认构建产物与 ABI v1.3 符号表面**逐字节语义不变**，M:1 仍是唯一默认调度器。
- **新增模块**：`crates/ql-runtime/src/fiber/worker.rs`（plan §9 S4.4 估约 600 行）：per-worker ready/remote-wake 队列、worker 循环、park/unpark、`mn` 下的 spawn/wake 分发；`sched.rs` 只在 cfg 分支处加派发（约 100–150 行）；`owner.rs`/`stack.rs`/`chan.rs` 的 thread_local 改为按 worker 实例化（约 200 行，可通过 `cfg` 包装而不是重写）。
- **不新增 ABI 符号**：原型只用于内部基准与验证，不进入 `qlrt_*` 公共符号表（避免 39 符号表变更与 ABI 版本升级），验证完成后若进 v2 再走 §14 流程（Status Draft、Version++、`concurrency-spec:` 前缀，`concurrency.md:418`）。
- **测试**：`#[cfg(feature = "mn")]` 集成测试覆盖 10k 任务/4 worker、唤醒延迟基准、chan 会合、取消/panic 路径；**不允许 `#[ignore]`**，必须能随 feature 在 CI 跑通（plan §9 [RT] 验收面）；同时新增 `--features mn` 的 CI 矩阵项，防止默认路径回归。
- **不改 concurrency.md 语义**：最多加一行指向本报告的链接；v2 语义变更只能另立草案，不走本次提交。

### 8.2 代价与风险

| 项 | 量级 | 说明 |
| --- | --- | --- |
| 评估成本 | 3 人日 | 本报告（含基准脚手架与 4 轮复测） |
| 原型成本 | 5 人日 | `worker.rs` + per-worker 化 + mn 测试 + CI 矩阵；plan §9 S4.4 |
| 维护面 | 双调度器 | 默认 M:1 与 mn 路径并行，`cfg` 分支长期存在；需默认构建回归测试兜底 |
| 规范成本 | v2 草案 | 跨线程安全契约、句柄 worker 亲和、唤醒语义（§5/§6），否则原型无法定义正确性 |
| 平台依赖 | Linux x86_64 阻塞 | `switch.rs:31` 仅 Windows x86_64；M:N 的价值在多平台，先补移植 |
| 运行时风险 | 中 | `REGISTRY` 只增不删、epoch trap（快速失败）、park 唤醒竞争；10k 任务下内存 20.4 KiB/task 不变 |
| 收益 | 4 路并行 ≈3.9× | 与现有 `spawn_blocking` 相同；若扩到 24 核需 worker 池扩容，另行评估 |

关键权衡：**原型的收益上限（4 worker 3.9×）已被现有 `spawn_blocking` 覆盖，而原型的成本（5 人日 + v2 规范 + Linux 移植 + 双调度器维护）落在“为未证实的收益预付规范变更”上**。这不符合 plan §2 的“S4.0 先把 M:1 做扎实、M:N 只评估”的排序。

## 9. 建议结论与触发条件

**建议：不做（S4 不实施、不写原型、不进默认构建、不进 v2 现在）。**

理由：`go` 语义与现有 API 完全按 M:1 设计（S-05 无抢占/FIFO、T-06 无共享、A-05 线程亲和、TH-01 owner 队列），M:N 不增加可用核心数，唯一收益是“fiber 级 CPU 并行 4 路”，而该收益已由 `spawn_blocking` 池覆盖（3.76–3.93×）；且 QL 侧尚未暴露 `spawn_blocking`，真实需求未被证实。此时实现 M:N 等于用 v2 的规范成本换一个 S4.2 还没交付的能力。

**只做原型**：仅当 v2 草案已启动且满足 (a) T3 的安全契约条款在草案中成文，(b) 有明确的下游需求方（如某服务需要 fiber 级并行而非阻塞池），(c) 承诺 feature-gate 且默认构建不变、5 人日预算。

**进 v2（即 M:N 成为默认/正式能力）**：需要以下触发条件全部满足：

- **T1 需求**：真实 QL 负载出现 ≥4 条可并行 CPU-bound fiber（或海量短任务使 `spawn_blocking` 池排队/阻塞语义不匹配），且实测 M:1 下该负载 ≥30% 时间耗在单核执行；同时 `spawn_blocking` 无法满足（排队/生命周期/上下文）。
- **T2 平台**：Linux x86_64（及至少一个 ARM64 目标）的上下文切换与栈保护已落地、CI 通过；否则 M:N 只在 Windows 有价值，收益面过窄。
- **T3 规范**：v2 草案 Accepted，含 §5 的四条安全契约、任务句柄 worker 亲和、B-03 推广的唤醒语义；`concurrency.md` 按 §14 升版（Status Draft → Accepted 后才可切换默认）。
- **T4 验收**：复用本报告基准（`mnbench`），10k 任务/4 worker 无饥饿、唤醒 P99 ≤10 µs、M:N 相对 M:1 端到端提升 ≥2×；否则不切换默认。

**反向触发（维持 M:1 的信号）**：`spawn_blocking` 能满足并行需求；负载以 I/O 等待为主（M:1 已足够）；平台仍只有 Windows；v2 草案因任务迁移协议无法定案。

## 10. 复现命令与日志

环境：Windows 11 专业版 10.0.26200、Intel Core Ultra 7 270K Plus（24 核/24 逻辑核，P/E 混合）、rustc/cargo 1.92.0、pwsh 7.6.7；worktree `F:\qlang\target\mneval\wt`，HEAD `4186f93fe0c7a96c329dce50b280f2198d1b16ac`（实测 2026-12-07 00:42–00:50 +08:00）。

```powershell
# 0) 一次性：从干净基线建 worktree（禁止在主 checkout 上工作）
git -C F:\qlang worktree add F:\qlang\target\mneval\wt -b mn-eval 4186f93f

# 1) runtime 测试基线（81 passed / 0 ignored）
$env:CARGO_TARGET_DIR='F:\qlang\target\mneval\cargo'
cargo test --release -p ql-runtime   # 日志 logs/cargo-test-ql-runtime.txt

# 2) 构建基准（仓库外 crate，path 依赖 wt 的 ql-runtime）
$env:CARGO_TARGET_DIR='F:\qlang\target\mneval\cargo-bench'
cargo build --release --manifest-path F:\qlang\target\mneval\bench\Cargo.toml

# 3) 跑测量（MN_HEAD 写入 HEADER；REPS 缺省 5）
$env:MN_HEAD = (git -C F:\qlang\target\mneval\wt rev-parse HEAD)
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe now        > logs\bench-now.txt
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe all        > logs\bench-all-runN.txt
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe cpuscale   > logs\bench-cpuscale-runN.txt
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe workerthru > logs\bench-workerthru-runN.txt
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe stress     > logs\bench-stress-runN.txt
$env:MN_TASKS='10000'
& F:\qlang\target\mneval\cargo-bench\release\mnbench.exe memhold    > logs\bench-memhold-run2.txt
# memhold 的进程内存用 Get-Process -Id <pid> 的 WorkingSet64/PrivateMemorySize64 采样
```

| 数据 | 命令 | 日志（`F:\qlang\target\mneval\logs\`） |
| --- | --- | --- |
| §3 全部 M:1 指标 | `mnbench.exe all`（REPS=5） | `bench-all-run3.txt`、`bench-all-run4.txt` |
| 并行度（§4.1） | `mnbench.exe cpuscale` | `bench-cpuscale-run2.txt`、`bench-cpuscale-run3.txt` |
| `spawn_blocking` 吞吐/并行（§4.1） | `mnbench.exe workerthru` | `bench-workerthru-run3.txt`、`bench-workerthru-run4.txt` |
| 10k 任务/常驻 churn（§3） | `mnbench.exe stress` | `bench-stress-run1.txt`、`bench-stress-run2.txt`、`bench-stress-run3.txt` |
| 栈成本（§3/§5） | `mnbench.exe memhold`（`MN_TASKS=0` 与 `10000`，外部 `Get-Process` 采样） | `bench-memhold-sampled.txt` |
| 计时分辨率 | `mnbench.exe now` | `bench-now.txt` |
| 版本/机器 | `systeminfo`、`$PSVersionTable`、`rustc -Vv`、`cargo -V` | `env.txt`、`env-os.txt` |

基准源码：`F:\qlang\target\mneval\bench\src\main.rs`（仓库外，不提交；如需复核可向 S4 负责人索取该目录）。所有日志的 HEADER 均带 `head=` 行（等于基线 HEAD），文件名含轮次；测量日期 2026-12-07，便于把数字回溯到 HEAD `4186f93f`。

## 11. 局限与未覆盖

1. **平台单一**：仅 Windows x86_64（`switch.rs:31`），无 Linux/ARM64/bare-metal 数据；M:N 的价值与移植成本需在目标平台复测。
2. **机器与计时**：24 核 P/E 混合、单插槽、未隔离其他负载；`Instant::now` 约 100 ns 粒度，亚微秒值带量化误差（表中 p50=800 ns 等已在日志中给出分布）。
3. **测量点**：基准在 ABI 层直接驱动 fiber 运行时（与真实 QL 程序同一路径），但不含前端/编译/内存分配噪声；合成负载，非真实应用。
4. **M:N 未实现**：§4.2 的跨 worker 唤醒数字来自现有 owner 队列路径（上界参考），不是 M:N 原型实测；M:N 的吞吐收益上限按 `spawn_blocking` 实测外推，未直接测量。
5. **固定 4 worker**：`spawn_blocking` 池上限 4（`thread.rs:40`），因此 4 路并行后的扩展性（8/16/24 worker）未验证；`spawn_blocking` 的 QL 绑定尚未提供（S4.2 未落地），用户可见性为零。
6. **取消/panic 路径**：压力测试覆盖 spawn/join/free 与 churn，未覆盖 M:N 场景下的取消、panic 传播、嵌套 scope 的跨 worker 行为（原生 M:N 才能测）。

## 12. 参考

- `docs/design/concurrency.md` v1.3：S-05/S-08/S-10、B-03、A-05、C-12、E-04、T-06、TH-01、§2.3 决策登记、§14 版本规则。
- `target/s4design/plan.md` §2（M:N 只评估）、§9 S4.4（本评估的产物与验收面）。
- `crates/ql-runtime/task.md`：任务记录与 S4.0 完成情况。
- `target/archive/s4-report.md`：S4.0 交付报告、ABI v1.3 与 39 符号、owner epoch 校验与 happen-before 论证。
- 基准源码与原始日志：`F:\qlang\target\mneval\`（仓库外）。
