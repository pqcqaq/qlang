//! 有界通道（S4.0，ABI v1.3）。
//!
//! 句柄是不透明的 `*mut u8`，由 `qlrt_chan_new` 分配、`qlrt_chan_free` 释放；
//! 元素按 `elem_size` 字节复制（QL 侧用 `sizeof(T)` 传入）。通道句柄本身可以跨
//! OS 线程使用（S4.0 只允许"跨线程投递唤醒"，见 [`super::owner`]），但 fiber
//! 任务句柄仍然线程绑定。
//!
//! 语义（与 `docs/design/concurrency.md` §7 的 ABI v1.3 表一致）：
//! - `capacity == 0` 表示会合（rendezvous）：`send` 返回 0 之前值必须被一个
//!   `recv` 取走（`try_send` 例外，它允许把值暂存在 1 格缓冲里）。
//! - 关闭是单向的：`close` 后新的 `send` 返回 1；已入队元素仍可被 `recv`；
//!   `recv` 在"已关闭且缓冲为空"时返回 null。`close` 幂等。
//! - `free` 只能作用于"已关闭且没有任务仍在等待"的通道，否则 trap。
//!
//! 关键不变量：
//! 1. 所有缓冲/等待者状态都在 `Mutex<Inner>` 内；库内锁序是
//!    **通道锁 -> owner 唤醒队列 -> 目标线程调度器**，反向路径不存在
//!    （调度器从不获取通道锁），因此不会死锁。
//! 2. 等待者只登记 `(owner epoch, task 指针)`；唤醒通过 owner 队列投递，
//!    外部线程绝不直接写目标任务的调度状态（避免数据竞争）。
//! 3. 接收端返回的指针指向**线程本地 scratch 缓冲**，调用方必须在同线程下一次
//!    通道操作前拷贝走（QL 的 `recv` 立即把元素拷进 `Option[T]`，满足该约定）。
//! 4. 登记等待者与阻塞之间可能被外部线程投递唤醒；所有等待都在 `loop` 里
//!    重新检查条件，允许伪唤醒与重复唤醒。

use std::alloc::{Layout, alloc, dealloc};
use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::owner::{self, OwnerEpoch};
use super::sched;
use super::task::QlTask;
use super::trap;

/// 通道句柄魔数：`"QLCHAN01"`。
const CHAN_MAGIC: u64 = 0x514C_4348_414E_3031;
/// 元素大小上限：S4.0 只保证标量/小结构体的按值复制。
const MAX_ELEMENT_SIZE: usize = 4096;
/// 容量上限，防止一条 ABI 调用请求天文数字的环形缓冲。
const MAX_CAPACITY: usize = 1 << 20;

/// 等待者在通道上等待的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WaitKind {
    /// 缓冲已满，等一个空位（醒来后重试入队）。
    SenderSpace,
    /// 会合通道：值已入队，等接收者取走（醒来即完成）。
    SenderConsumed,
    /// 缓冲为空，等一个元素或关闭。
    Receiver,
}

struct Waiter {
    /// 每个等待者唯一（用于"我还在等吗"判定）。
    id: u64,
    kind: WaitKind,
    owner: OwnerEpoch,
    /// null 表示根上下文。
    task: *mut QlTask,
}

struct Inner {
    elem_size: usize,
    /// 逻辑容量（0 = 会合）。
    capacity: usize,
    /// 环形缓冲格数：至少 1 格，会合通道借用这 1 格暂存。
    ring_capacity: usize,
    ring: *mut u8,
    head: usize,
    len: usize,
    closed: bool,
    waiters: Vec<Waiter>,
}

// SAFETY: `Inner` 只通过 `Mutex` 访问；环形缓冲的裸指针只在持锁时读写，
// 任务指针只在对应 owner 线程（收到唤醒之后）解引用。整体可以在线程间移动。
unsafe impl Send for Inner {}

impl Inner {
    fn layout(&self) -> Layout {
        // SAFETY: ring_capacity 与 elem_size 在构造时已校验（非零、可控）。
        unsafe {
            Layout::from_size_align_unchecked(self.ring_capacity * self.elem_size, ELEMENT_ALIGN)
        }
    }

    /// 把 `value` 拷进环形缓冲第 `index` 格。
    ///
    /// # Safety
    ///
    /// 持锁、`index < ring_capacity`，`value` 可读 `elem_size` 字节。
    unsafe fn write_slot(&mut self, index: usize, value: *const u8) {
        unsafe {
            ptr::copy_nonoverlapping(value, self.ring.add(index * self.elem_size), self.elem_size);
        }
    }

    /// 把第 `index` 格拷到 `dst`。
    ///
    /// # Safety
    ///
    /// 持锁、`index < ring_capacity`，`dst` 可写 `elem_size` 字节。
    unsafe fn read_slot(&self, index: usize, dst: *mut u8) {
        unsafe {
            ptr::copy_nonoverlapping(self.ring.add(index * self.elem_size), dst, self.elem_size);
        }
    }

    /// 压入一个元素（调用方已确认有空位）。
    ///
    /// # Safety
    ///
    /// 持锁且 `len < ring_capacity`。
    unsafe fn push(&mut self, value: *const u8) {
        let tail = (self.head + self.len) % self.ring_capacity;
        unsafe { self.write_slot(tail, value) };
        self.len += 1;
    }

    /// 弹出一个元素到 `dst`（调用方已确认 `len > 0`）。
    ///
    /// # Safety
    ///
    /// 持锁且 `len > 0`。
    unsafe fn pop(&mut self, dst: *mut u8) {
        unsafe { self.read_slot(self.head, dst) };
        self.head = (self.head + 1) % self.ring_capacity;
        self.len -= 1;
    }

    fn is_full(&self) -> bool {
        if self.capacity == 0 {
            self.len > 0
        } else {
            self.len >= self.capacity
        }
    }

    /// 是否有某类等待者（非阻塞路径用：会合通道只有接收方在等时才能交接）。
    fn has_waiter(&self, kind: WaitKind) -> bool {
        self.waiters.iter().any(|waiter| waiter.kind == kind)
    }

    fn register(&mut self, kind: WaitKind) -> u64 {
        let id = NEXT_WAITER_ID.fetch_add(1, Ordering::Relaxed);
        self.waiters.push(Waiter {
            id,
            kind,
            owner: owner::current_epoch(),
            // 根上下文用 null 表示；`block_on_chan` 会自行区分根/fiber。
            task: sched::current(),
        });
        id
    }

    /// 把自己从等待表里摘掉；返回摘之前是否还在表里。
    fn remove(&mut self, id: u64) -> bool {
        match self.waiters.iter().position(|waiter| waiter.id == id) {
            Some(position) => {
                self.waiters.remove(position);
                true
            }
            None => false,
        }
    }

    /// 唤醒队首的某类等待者（若有）；移除其登记并投递唤醒。
    ///
    /// 持锁调用是安全的：同线程 direct-wake 只碰调度器，跨线程只入队。
    fn wake_one(&mut self, kind: WaitKind) {
        if let Some(position) = self.waiters.iter().position(|waiter| waiter.kind == kind) {
            let waiter = self.waiters.remove(position);
            owner::notify(waiter.owner, waiter.task);
        }
    }

    /// 关闭时唤醒全部等待者，但**保留**登记：等待者醒来后自己摘除。
    ///
    /// 保留登记是为了让 `free` 能确定性地拒绝"还有等待者未观察到关闭"的释放。
    fn wake_all(&mut self) {
        let targets: Vec<(OwnerEpoch, *mut QlTask)> = self
            .waiters
            .iter()
            .map(|waiter| (waiter.owner, waiter.task))
            .collect();
        for (owner, task) in targets {
            owner::notify(owner, task);
        }
    }
}

pub struct QlChan {
    magic: u64,
    inner: Mutex<Inner>,
}

impl Drop for QlChan {
    fn drop(&mut self) {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        if !inner.ring.is_null() {
            // SAFETY: ring 由 `qlrt_chan_new` 用同一个 layout 分配，只在这里释放。
            unsafe { dealloc(inner.ring, inner.layout()) };
            inner.ring = ptr::null_mut();
        }
    }
}

/// 元素缓冲的对齐：S4.0 的 QL 标量最大对齐是 8（Int/Ptr）。
const ELEMENT_ALIGN: usize = 8;

static NEXT_WAITER_ID: AtomicU64 = AtomicU64::new(1);

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(|error| error.into_inner())
}

/// 校验并解引用通道句柄。
///
/// # Safety
///
/// `chan` 必须是 `qlrt_chan_new` 返回、尚未 `free` 的句柄。
unsafe fn chan_ref<'a>(chan: *mut u8) -> &'a QlChan {
    if chan.is_null() {
        trap::trap("qlrt_chan: null channel handle");
    }
    // SAFETY: 调用方保证句柄有效；魔数用于尽早识破明显野指针。
    let channel = unsafe { &*(chan as *const QlChan) };
    if channel.magic != CHAN_MAGIC {
        trap::trap("qlrt_chan: invalid channel handle (magic mismatch)");
    }
    channel
}

struct Scratch {
    buffer: *mut u8,
    capacity: usize,
}

impl Scratch {
    fn new() -> Self {
        Self {
            buffer: ptr::null_mut(),
            capacity: 0,
        }
    }

    /// 保证至少 `bytes` 字节、8 字节对齐的接收缓冲，返回其指针。
    fn ensure(&mut self, bytes: usize) -> *mut u8 {
        if self.capacity >= bytes && !self.buffer.is_null() {
            return self.buffer;
        }
        let layout = Layout::from_size_align(bytes.max(8), ELEMENT_ALIGN)
            .expect("scratch layout must be valid");
        // SAFETY: 旧缓冲由本结构同一 layout 规则分配。
        unsafe {
            if !self.buffer.is_null() {
                dealloc(
                    self.buffer,
                    Layout::from_size_align_unchecked(self.capacity, ELEMENT_ALIGN),
                );
            }
            let buffer = alloc(layout);
            if buffer.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            self.buffer = buffer;
            self.capacity = layout.size();
        }
        self.buffer
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.buffer.is_null() {
            // SAFETY: 与 ensure 的分配规则一致。
            unsafe {
                dealloc(
                    self.buffer,
                    Layout::from_size_align_unchecked(self.capacity, ELEMENT_ALIGN),
                );
            }
        }
    }
}

thread_local! {
    /// 接收元素的线程本地缓冲：ABI 返回的指针在下一次同线程通道操作前有效。
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::new());
}

fn scratch_buffer(elem_size: usize) -> *mut u8 {
    SCRATCH.with(|slot| slot.borrow_mut().ensure(elem_size))
}

/// 分配一个有界通道；`capacity == 0` 表示会合通道。
///
/// # Safety
///
/// 无额外指针约束；返回值必须交给 `qlrt_chan_free` 释放（或泄漏）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_new(elem_size: usize, capacity: usize) -> *mut u8 {
    if elem_size == 0 || elem_size > MAX_ELEMENT_SIZE {
        trap::trap(&format!(
            "qlrt_chan_new: element size {elem_size} out of range (expected 1..={MAX_ELEMENT_SIZE})"
        ));
    }
    if capacity > MAX_CAPACITY {
        trap::trap(&format!(
            "qlrt_chan_new: capacity {capacity} exceeds the limit {MAX_CAPACITY}"
        ));
    }
    let ring_capacity = capacity.max(1);
    let layout = Layout::from_size_align(ring_capacity * elem_size, ELEMENT_ALIGN)
        .expect("validated channel ring layout");
    // SAFETY: layout 的 size 非零（ring_capacity >= 1、elem_size >= 1）。
    let ring = unsafe { alloc(layout) };
    if ring.is_null() {
        std::alloc::handle_alloc_error(layout);
    }
    let channel = QlChan {
        magic: CHAN_MAGIC,
        inner: Mutex::new(Inner {
            elem_size,
            capacity,
            ring_capacity,
            ring,
            head: 0,
            len: 0,
            closed: false,
            waiters: Vec::new(),
        }),
    };
    Box::into_raw(Box::new(channel)) as *mut u8
}

/// 阻塞发送：成功返回 0，通道已关闭返回 1。
///
/// # Safety
///
/// `channel` 有效；`value` 在本次调用期间可读 `elem_size` 字节。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_send(channel: *mut u8, value: *const u8) -> i32 {
    if value.is_null() {
        trap::trap("qlrt_chan_send: null value pointer");
    }
    let channel = unsafe { chan_ref(channel) };
    let mut guard = lock(&channel.inner);
    loop {
        if guard.closed {
            return 1;
        }
        if guard.is_full() {
            let waiter = guard.register(WaitKind::SenderSpace);
            drop(guard);
            // SAFETY: 等待者登记后由通道锁与调度器协作唤醒；值指针只在重试时读取。
            unsafe { sched::block_on_chan("chan_send") };
            guard = lock(&channel.inner);
            guard.remove(waiter);
            continue;
        }
        if guard.capacity == 0 {
            // 会合：先登记"值已入队、等待被取走"，再入队，避免外部接收者
            // 在登记之前取走值导致丢唤醒。
            let waiter = guard.register(WaitKind::SenderConsumed);
            // SAFETY: 已确认 capacity == 0 且 len == 0，有 1 格空位。
            unsafe { guard.push(value) };
            guard.wake_one(WaitKind::Receiver);
            drop(guard);
            // SAFETY: 同阻塞发送路径。
            unsafe { sched::block_on_chan("chan_send") };
            guard = lock(&channel.inner);
            let still_waiting = guard.remove(waiter);
            if !still_waiting {
                // 被接收者取走（wake_one 摘除了登记），发送完成。
                return 0;
            }
            // 关闭唤醒或伪唤醒：回到循环重检。
            continue;
        }
        // SAFETY: 已确认有空位。
        unsafe { guard.push(value) };
        guard.wake_one(WaitKind::Receiver);
        return 0;
    }
}

/// 非阻塞发送：0 成功入队，1 已关闭，2 would-block。
///
/// # Safety
///
/// 同 [`qlrt_chan_send`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_try_send(channel: *mut u8, value: *const u8) -> i32 {
    if value.is_null() {
        trap::trap("qlrt_chan_try_send: null value pointer");
    }
    let channel = unsafe { chan_ref(channel) };
    let mut guard = lock(&channel.inner);
    if guard.closed {
        return 1;
    }
    if guard.is_full() {
        return 2;
    }
    // 会合通道没有缓冲：只有接收方已经在等时才能完成交接，否则算 would-block
    // （否则 try_send 会把值塞进那个借用的暂存格，发送语义就变成了"已发送"）。
    if guard.capacity == 0 && !guard.has_waiter(WaitKind::Receiver) {
        return 2;
    }
    // SAFETY: 已确认有空位。
    unsafe { guard.push(value) };
    guard.wake_one(WaitKind::Receiver);
    0
}

/// 阻塞接收：返回指向线程本地接收缓冲的指针；关闭且空时返回 null。
///
/// # Safety
///
/// `channel` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_recv(channel: *mut u8) -> *mut u8 {
    let channel = unsafe { chan_ref(channel) };
    let mut guard = lock(&channel.inner);
    loop {
        if guard.len > 0 {
            let elem_size = guard.elem_size;
            let destination = scratch_buffer(elem_size);
            // SAFETY: len > 0 保证 head 格可读；scratch 至少 elem_size 字节。
            unsafe { guard.pop(destination) };
            if guard.capacity == 0 {
                // 会合通道：值已取走，唤醒等待"值被消费"的发送者。
                guard.wake_one(WaitKind::SenderConsumed);
            }
            // 空出一个位后可能有发送者在等空间。
            guard.wake_one(WaitKind::SenderSpace);
            return destination;
        }
        if guard.closed {
            return ptr::null_mut();
        }
        let waiter = guard.register(WaitKind::Receiver);
        drop(guard);
        // SAFETY: 等待者已登记；唤醒可能来自同线程发送者或跨线程投递。
        unsafe { sched::block_on_chan("chan_recv") };
        guard = lock(&channel.inner);
        guard.remove(waiter);
    }
}

/// 非阻塞接收：成功返回线程本地暂存槽，失败返回 null。
///
/// null 同时表示"当前没有值"（会合通道无发送者、缓冲为空）与"已关闭且已取空"；
/// 两者对 `std.chan.try_recv` 的 `Option[T]` 语义相同，因此不额外带 status 出参
/// （QL 侧只能取 `*const` 地址，拿不到可写出参）。
///
/// # Safety
///
/// `channel` 必须有效（来自 `qlrt_chan_new` 且尚未 `free`）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_try_recv(channel: *mut u8) -> *mut u8 {
    // SAFETY: 调用方按 # Safety 保证 channel 有效。
    let channel = unsafe { chan_ref(channel) };
    let mut guard = lock(&channel.inner);
    if guard.len > 0 {
        let elem_size = guard.elem_size;
        let destination = scratch_buffer(elem_size);
        // SAFETY: 暂存槽按 elem_size 分配，且长度大于 0。
        unsafe { guard.pop(destination) };
        if guard.capacity == 0 {
            guard.wake_one(WaitKind::SenderConsumed);
        }
        guard.wake_one(WaitKind::SenderSpace);
        return destination;
    }
    ptr::null_mut()
}

/// 关闭通道并唤醒全部等待者；幂等。
///
/// # Safety
///
/// `channel` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_close(channel: *mut u8) {
    let channel = unsafe { chan_ref(channel) };
    let mut guard = lock(&channel.inner);
    if guard.closed {
        return;
    }
    guard.closed = true;
    guard.wake_all();
}

/// 释放通道；要求已关闭且没有等待者。
///
/// # Safety
///
/// `channel` 必须来自 `qlrt_chan_new`；调用后句柄失效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_free(channel: *mut u8) {
    let channel = unsafe { chan_ref(channel) };
    {
        let guard = lock(&channel.inner);
        if !guard.closed {
            trap::trap("qlrt_chan_free: channel is still open; call qlrt_chan_close first");
        }
        if !guard.waiters.is_empty() {
            trap::trap(&format!(
                "qlrt_chan_free: {} task(s) are still waiting on this channel; let them observe the close first",
                guard.waiters.len()
            ));
        }
    }
    // SAFETY: 句柄来自 Box::into_raw；等待者已排空，且关闭后不会再有新的等待者。
    // 用裸指针写魔数，避免 &T -> &mut T 的引用转换（那是 UB）。
    unsafe {
        let raw = channel as *const QlChan as *mut QlChan;
        (*raw).magic = 0;
        drop(Box::from_raw(raw));
    }
}

/// 逻辑容量（0 表示会合通道）。
///
/// # Safety
///
/// `channel` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_capacity(channel: *mut u8) -> usize {
    let channel = unsafe { chan_ref(channel) };
    lock(&channel.inner).capacity
}

/// 当前缓冲里的元素数（会合通道恒为 0；见模块文档的语义说明）。
///
/// # Safety
///
/// `channel` 必须有效。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_chan_len(channel: *mut u8) -> usize {
    let channel = unsafe { chan_ref(channel) };
    let guard = lock(&channel.inner);
    if guard.capacity == 0 { 0 } else { guard.len }
}
