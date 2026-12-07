package std.sync

// 同步原语（Go 形状），纯 Qlang 实现，建立在 S4.0 ABI v1.3 的 chan/atomic
// 之上：不新增任何 runtime 符号，`ql test` 时需要 `--link-input libql_runtime.a`
// （chan 的 qlrt_chan_* 与 atomic 的 qlrt_atomic_*）。
//
// 四个类型的共同结构：
// - 状态用 8 字节原子单元（qlrt_atomic_* 的 i64 单元）做跨 fiber 可见的
//   计数/状态。M:1 下同线程不会并发执行，原子操作保证跨线程扩展时不丢更新；
// - 阻塞/唤醒用容量 1 的 `chan[Int]` 令牌通道，复用 channel 的 park/wake
//   语义（concurrency.md §7.1 CH-01/02/03：fiber 阻塞 park、根上下文阻塞由
//   运行时接管，通道上的等待者在 close 时被全部唤醒）。
//
// 为什么公开结构体的字段都是 `*mut U8` 不透明句柄，而不是直接写
// `AtomicInt` / `chan[Int]`：`.qi` 是其他包唯一能编译到的东西，公开结构体
// 字段里出现的每个类型名都必须在消费方作用域可解析（type-system.md 的
// 跨包值 lowering 约定）。若字段写成 `chan[Int]`，所有 `std.sync` 用户都被
// 迫额外 import `std.chan` 才能通过类型检查（实测消费方报
// ``unresolved type `chan` ``）。因此这里照 `std.chan` 自己的 `handle: *mut U8`
// 做法，把句柄藏在 `*mut U8` 后面，`.qi` 只含内建类型，消费方只依赖
// `std.sync` 一个包；原子/通道的 raw 函数只在包内方法体里调用。
//
// 为什么令牌是 `chan[Int]` 而不是 plan.md §5 写的 `chan[()]`：ABI v1.3 的
// `qlrt_chan_new(element_size, capacity)` 要求元素尺寸 1..=4096，`()` 的
// sizeof 是 0，建不出 `chan[()]`；令牌统一用 `Int 0`，唤醒语义不变。
//
// 所有权约定：内部指针字段不可复制后各自 free；`free(move self)` 释放内部
// 通道与原子单元。**free 前必须保证没有其他 fiber 仍阻塞在该对象上**，否则
// 释放后的唤醒是 use-after-free（运行时不做池化或存活检查）。
//
// 与 Go 的差异（语言没有 panic / RAII，拿不到 panic 对应物）：
// - WaitGroup 计数下溢、重复 unlock、free 时仍有等待者都是调用方违约，这里
//   不校验，靠文档约束（Go 对应 panic）；
// - Once.do 返回 Bool（true = 本次调用执行了 action），Go 的 Do 返回 Void。
//   这是有意扩展：语言没有闭包，无法用计数器观测「动作执行了几次」，返回值
//   让这一点可测；串行语义与 Go 一致。

use std.atomic.atomic_alloc_raw as atomic_alloc_raw
use std.atomic.atomic_fetch_add_i64_raw as atomic_fetch_add_i64_raw
use std.atomic.atomic_free_raw as atomic_free_raw
use std.atomic.atomic_load_i64_raw as atomic_load_i64_raw
use std.atomic.atomic_store_i64_raw as atomic_store_i64_raw
use std.atomic.order_seq_cst as order_seq_cst
use std.chan.chan_close_raw as chan_close_raw
use std.chan.chan_free_raw as chan_free_raw
use std.chan.chan_new_raw as chan_new_raw
use std.chan.chan_recv_raw as chan_recv_raw
use std.chan.chan_send_raw as chan_send_raw

// ---- 包内实现细节（不进 .qi）----
//
// 状态单元固定 8 字节：qlrt_atomic_* 的 i64 单元宽度，与 std.atomic.AtomicInt
// 的实现（atomic_alloc_raw(8)）一致。令牌通道的元素是 Int，容量 1。

/// 初始化一个零值原子单元。
fn cell_zero() -> *mut U8 {
    let cell: *mut U8 = atomic_alloc_raw(8)
    atomic_store_i64_raw(cell, 0, order_seq_cst())
    return cell
}

/// 新建容量 1 的令牌通道。
fn token_channel() -> *mut U8 {
    return chan_new_raw(sizeof(Int), 1)
}

/// 向令牌通道放一个令牌（0）；`true` 表示放入成功。
fn send_token(channel: *mut U8) -> Bool {
    let token: Int = 0
    let slot: *const Int = unsafe {
        &token
    }
    let status: Int = chan_send_raw(channel, slot as *const U8)
    return status == 0
}

/// 从令牌通道取一个令牌并丢弃；拿不到时阻塞（park 当前 fiber）。
fn recv_token(channel: *mut U8) -> Void {
    let slot: *mut U8 = chan_recv_raw(channel)
}

/// 关闭并释放令牌通道。
fn free_token_channel(channel: *mut U8) -> Void {
    chan_close_raw(channel)
    chan_free_raw(channel)
}

/// 信号量取许可（实现细节，Semaphore 与 Mutex 共用）。
fn sem_acquire_cells(permits: *mut U8, wake: *mut U8) -> Void {
    let previous: Int = atomic_fetch_add_i64_raw(permits, 0 - 1, order_seq_cst())
    if previous > 0 {
        return
    }
    // 本次减法已把自己记进欠账（permits 为负），等 release 的令牌。
    recv_token(wake)
}

/// 信号量非阻塞取许可（实现细节）。
fn sem_try_acquire_cells(permits: *mut U8) -> Bool {
    loop {
        let current: Int = atomic_load_i64_raw(permits, order_seq_cst())
        if current <= 0 {
            return false
        }
        let previous: Int = atomic_fetch_add_i64_raw(permits, 0 - 1, order_seq_cst())
        if previous > 0 {
            return true
        }
        // 与另一个 acquire 竞争失败（M:N 扩展后才可能出现）：把多减的许可
        // 还回去再重试，不能把本次调用记成等待者（try 不能阻塞）。
        let restored: Int = atomic_fetch_add_i64_raw(permits, 1, order_seq_cst())
    }
}

/// 信号量归还许可（实现细节）。
fn sem_release_cells(permits: *mut U8, wake: *mut U8) -> Void {
    let previous: Int = atomic_fetch_add_i64_raw(permits, 1, order_seq_cst())
    if previous < 0 {
        let sent: Bool = send_token(wake)
    }
}

/// 信号量可用许可数（实现细节）。
fn sem_available_cells(permits: *mut U8) -> Int {
    let current: Int = atomic_load_i64_raw(permits, order_seq_cst())
    if current < 0 {
        return 0
    }
    return current
}

// ---- 公开 API ----

/// Go 风格 WaitGroup：`add` 记账，`done` 减账，`wait` 等计数归零。
///
/// 不变量：
/// - `count` 是未完成的 add 数；`waiters` 是已注册且尚未返回的 wait 调用数；
/// - `done` 把计数减到 0 的那一刻，向每个已注册等待者发送一个令牌；
/// - `wait` 可被多个 fiber 同时调用（Go 的 WaitGroup 不承诺这一点，本实现
///   额外保证：令牌按等待者数量逐一发放，不会漏唤醒）。
///
/// 使用约束（Go 语义）：
/// - `add` 必须在启动工作 fiber 之前调用，不要与 `done` 并发调（否则可能出现
///   计数先归零、晚到的 add 让已经返回的 wait 少等）；
/// - `wait` 返回后可以再次 `add` 开始下一轮（`waiters` 会归零；`smoke.ql`
///   有覆盖）；
/// - `done` 多于 `add` 会让计数变负、永远不会再广播，属调用方违约。
pub struct WaitGroup {
    // 不透明原子单元：[0] 未完成计数，[1] 已注册等待者数。
    /// 实现句柄，消费方不应读写。
    count: *mut U8,
    /// 实现句柄，消费方不应读写。
    waiters: *mut U8,
    // 容量 1 的唤醒令牌通道。
    /// 实现句柄，消费方不应读写。
    signal: *mut U8,
}

impl WaitGroup {
    /// 新建空 WaitGroup（计数 0，没有等待者）。
    pub fn new() -> WaitGroup {
        let count: *mut U8 = cell_zero()
        let waiters: *mut U8 = cell_zero()
        let signal: *mut U8 = token_channel()
        return WaitGroup { count: count, waiters: waiters, signal: signal }
    }

    /// 计数加 `delta`；`delta` 为负等价于提前 `done`（Go 允许，但不推荐）。
    pub fn add(&self, delta: Int) -> Void {
        let previous: Int = atomic_fetch_add_i64_raw(self.count, delta, order_seq_cst())
    }

    /// 计数减 1；减到 0 时向所有已注册的 wait 调用发令牌。
    pub fn done(&self) -> Void {
        let remaining: Int = atomic_fetch_add_i64_raw(self.count, 0 - 1, order_seq_cst())
        if remaining == 1 {
            var waking: Int = atomic_load_i64_raw(self.waiters, order_seq_cst())
            while waking > 0 {
                let sent: Bool = send_token(self.signal)
                waking = waking - 1
            }
        }
    }

    /// 阻塞到计数为 0；可在多个 fiber 上同时调用。
    pub fn wait(&self) -> Void {
        let registered: Int = atomic_fetch_add_i64_raw(self.waiters, 1, order_seq_cst())
        loop {
            if atomic_load_i64_raw(self.count, order_seq_cst()) == 0 {
                let left: Int = atomic_fetch_add_i64_raw(self.waiters, 0 - 1, order_seq_cst())
                return
            }
            // 阻塞在信号通道上；done 归零时发放的令牌会唤醒本 fiber。
            recv_token(self.signal)
        }
    }

    /// 释放内部通道与原子单元；调用前必须没有 fiber 阻塞在 `wait` 上。
    ///
    /// 为什么是显式 `free(move self)` 而不是 `Drop`：字段是裸的 `*mut U8` 句柄，
    /// 语言没有生命周期能表达「对象活着 ⇒ 内部原子单元/通道仍然有效」，所以
    /// 释放只能由调用方在最后一个使用者之后发起（同 `std.io.File.close`）。
    pub fn free(move self) -> Void {
        free_token_channel(self.signal)
        atomic_free_raw(self.count)
        atomic_free_raw(self.waiters)
    }
}

/// 计数信号量：`acquire` 取一个许可（不足则阻塞），`release` 归还一个。
///
/// 不变量：`permits` 是「可用许可数 - 已阻塞的等待者数」。acquire 先做一次
/// 原子减 1：
/// - 旧值 > 0：减完仍非负，直接拿到许可返回；
/// - 旧值 <= 0：减成负数即把自己记成等待者，随后阻塞在 `wake` 上等令牌。
///
/// release 先原子加 1，旧值 < 0 说明有等待者欠账，于是发一个令牌唤醒一个
/// acquire。每个阻塞者只减一次、每个欠账式 release 只发一个令牌，令牌数与
/// 等待者数始终匹配（容量 1 的通道在一次 handoff 内完成交接）。
///
/// 与 Go 的差异：`release` 多于 `acquire` 会抬高许可总数（Go 也不报错）；
/// 没有负许可校验。`initial == 0` 合法：所有 acquire 都阻塞到 release。
pub struct Semaphore {
    // 不透明原子单元：许可计数（负数 = 等待者欠账）。
    /// 实现句柄，消费方不应读写。
    permits: *mut U8,
    // 容量 1 的唤醒令牌通道。
    /// 实现句柄，消费方不应读写。
    wake: *mut U8,
}

impl Semaphore {
    /// 新建带 `initial` 个许可的信号量。
    pub fn new(initial: Int) -> Semaphore {
        let permits: *mut U8 = atomic_alloc_raw(8)
        atomic_store_i64_raw(permits, initial, order_seq_cst())
        let wake: *mut U8 = token_channel()
        return Semaphore { permits: permits, wake: wake }
    }

    /// 取一个许可；没有可用许可时阻塞到某个 `release`。
    pub fn acquire(&self) -> Void {
        sem_acquire_cells(self.permits, self.wake)
    }

    /// 非阻塞取许可；`true` 表示已取到，`false` 表示当前没有可用许可。
    pub fn try_acquire(&self) -> Bool {
        return sem_try_acquire_cells(self.permits)
    }

    /// 归还一个许可；若有等待者则唤醒其中一个。
    pub fn release(&self) -> Void {
        sem_release_cells(self.permits, self.wake)
    }

    /// 当前可用许可数（有等待者时为 0，不返回负数）。
    pub fn available(&self) -> Int {
        return sem_available_cells(self.permits)
    }

    /// 释放内部通道与原子单元；调用前必须没有 fiber 阻塞在 `acquire` 上。
    ///
    /// 为什么是显式 `free(move self)` 而不是 `Drop`：句柄背后的许可计数与令牌
    /// 通道不会随本结构体的值被销毁，语言也没有生命周期能把「没有等待者」这一
    /// 前提绑定到 `self` 上，所以释放必须由调用方显式发起（同 `std.io.File.close`）。
    pub fn free(move self) -> Void {
        free_token_channel(self.wake)
        atomic_free_raw(self.permits)
    }
}

/// 互斥锁：`lock` / `unlock` 必须手工配对。
///
/// 为什么没有 RAII guard：语言现在支持（含泛型的）`Drop`——`crates/ql-typeck/
/// src/drop_impl.rs` 会把 `impl[T] Drop for X[T]` 按程序实际命名的具体类型
/// 实例化——但 `Drop` 只在值本身被销毁时执行析构体，没有借用生命周期能约束
/// 「guard 活着时才能访问数据」，所以缺的是生命周期而不是析构能力。因此只能
/// 像 `std.io.File.close` 一样提供显式 `unlock`。忘记 unlock 会永久
/// 阻塞下一个 `lock`；重复 unlock 会抬高许可数（Go 对应 panic）。
/// 需要「作用域内自动释放」时，调用方应在同一函数体内成对书写，或改用
/// `std.chan` 传值。
///
/// 内部就是 `Semaphore(1)` 的两块原子/通道状态：加锁 = acquire，解锁 =
/// release（不复用 `Semaphore` 字段是为了让 `.qi` 不出现包内类型名）。
pub struct Mutex {
    // 不透明原子单元：许可计数（锁空闲为 1，被占用为 0，等待者为负）。
    /// 实现句柄，消费方不应读写。
    permits: *mut U8,
    // 容量 1 的唤醒令牌通道。
    /// 实现句柄，消费方不应读写。
    wake: *mut U8,
}

impl Mutex {
    /// 新建未加锁的互斥锁。
    pub fn new() -> Mutex {
        let permits: *mut U8 = atomic_alloc_raw(8)
        atomic_store_i64_raw(permits, 1, order_seq_cst())
        let wake: *mut U8 = token_channel()
        return Mutex { permits: permits, wake: wake }
    }

    /// 加锁；已被占用时阻塞到 `unlock`。
    pub fn lock(&self) -> Void {
        sem_acquire_cells(self.permits, self.wake)
    }

    /// 解锁；必须与 `lock` 成对。
    pub fn unlock(&self) -> Void {
        sem_release_cells(self.permits, self.wake)
    }

    /// 释放内部通道与原子单元；调用前必须无人持有/阻塞在锁上。
    ///
    /// 为什么是显式 `free(move self)` 而不是 `Drop`：`lock`/`unlock` 的保护范围
    /// 靠调用方的成对书写，语言没有生命周期能把「guard 活着」与「数据可访问」
    /// 绑定起来，也没有借用检查能在最后一个 guard 结束时自动释放锁；所以释放
    /// 只能由调用方显式发起（同 `std.io.File.close`）。
    pub fn free(move self) -> Void {
        free_token_channel(self.wake)
        atomic_free_raw(self.permits)
    }
}

/// 只执行一次的初始化门（Go 的 sync.Once）。
///
/// 不变量：`state` 0 未执行 / 1 执行中 / 2 已完成。`gate` 是容量 1 的令牌门，
/// 初始预置一个令牌：
/// - 第一个 `do` 取走令牌、把状态置 1、执行 action、置 2、放回令牌；
/// - 并发到达的 `do` 阻塞在 `gate` 的 recv 上，等令牌回来后检查状态：若已
///   完成就直接返回 false，否则取过令牌继续执行（只可能有一个取到）；
/// - 已完成后的高效路径：先读状态为 2 直接返回 false，不进通道。
///
/// 注意：action 内不要对同一个 Once 再调 `do`（会自己等自己）；action 里也
/// 不要阻塞在只有本 Once 完成后才会满足的条件上。`free` 前必须没有 fiber
/// 阻塞在 `do` 上。
pub struct Once {
    // 不透明原子单元：0 = 未执行；1 = 执行中；2 = 已完成。
    /// 实现句柄，消费方不应读写。
    state: *mut U8,
    // 容量 1 的令牌门（初始预置一个令牌）。
    /// 实现句柄，消费方不应读写。
    gate: *mut U8,
}

impl Once {
    /// 新建未执行的 Once。
    pub fn new() -> Once {
        let state: *mut U8 = cell_zero()
        let gate: *mut U8 = token_channel()
        let primed: Bool = send_token(gate)
        return Once { state: state, gate: gate }
    }

    /// 执行且仅执行一次 `action`；返回 true 表示本次调用真的执行了 action，
    /// false 表示此前（或并发中更早到达的 fiber）已执行过。并发到达者会阻塞
    /// 到第一个执行者完成，再各自返回 false。
    pub fn do(&self, action: () -> Void) -> Bool {
        if atomic_load_i64_raw(self.state, order_seq_cst()) == 2 {
            return false
        }
        recv_token(self.gate)
        if atomic_load_i64_raw(self.state, order_seq_cst()) == 2 {
            let released: Bool = send_token(self.gate)
            return false
        }
        atomic_store_i64_raw(self.state, 1, order_seq_cst())
        action()
        atomic_store_i64_raw(self.state, 2, order_seq_cst())
        let released: Bool = send_token(self.gate)
        return true
    }

    /// 是否已经执行过（action 已返回）。
    pub fn status(&self) -> Bool {
        return atomic_load_i64_raw(self.state, order_seq_cst()) == 2
    }

    /// 释放内部通道与原子单元；调用前必须没有 fiber 阻塞在 `do` 上。
    ///
    /// 为什么是显式 `free(move self)` 而不是 `Drop`：句柄指向的原子状态与令牌
    /// 门不随结构体的值销毁，语言也没有生命周期能表达「action 已返回、且没有
    /// fiber 还在 `do` 里」这一前提，所以释放只能由调用方显式发起（同
    /// `std.io.File.close`）。
    pub fn free(move self) -> Void {
        free_token_channel(self.gate)
        atomic_free_raw(self.state)
    }
}
