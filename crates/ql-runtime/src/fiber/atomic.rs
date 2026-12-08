//! 原子单元（S4.0，ABI v1.3）。
//!
//! QL 的原子类型是"堆单元 + 运行时原语"，而不是语言内建类型：
//! `std.atomic.AtomicInt` 只持有一个 `*mut U8`，`new` 调 [`qlrt_atomic_alloc`]
//! 分配 8 字节单元，所有读写都经本模块的函数完成。这样做是因为语言层
//! `&self.field` 取址被拒绝（`crates/ql-typeck/src/typing.rs` 的借用规则），
//! 无法把结构体字段交给原子指令；堆单元还顺带避免了跨 fiber 搬移对象。
//!
//! 内存序用 `Int`（`i32`）表示，五档（与 Rust/C++ 对齐，数值稳定）：
//! - 0 = relaxed、1 = acquire、2 = release、3 = acq_rel、4 = seq_cst；
//! - QL 侧 `std.atomic.new*` 默认传 4（seq_cst），文档把"默认顺序一致"写死，
//!   避免用户默认拿到弱语义；
//! - 栅栏接受全部五档：0 = relaxed 合法且为 no-op（C++ `atomic_thread_fence` 语义），
//!   1..=4 映射到 std 的对应栅栏；其余原子操作按各自允许的序校验。
//!
//! 关键不变量：
//! 1. 单元布局 = 16 字节头（魔数 + 数据大小）+ 数据；数据按 8 字节对齐，
//!    因此 `AtomicI64` / `AtomicPtr` 的 8 字节访问不会 unaligned。
//! 2. 原子操作不经过调度器、不 park：它们必须能在 fiber 与根上下文里无条件使用，
//!    也不会触发死锁检测。
//! 3. 单元的所有权仍在分配它的线程上；跨线程 **使用**单元是原子安全的，
//!    但 `free` 必须由所有者在线程退出前完成（与句柄的线程亲和规则不同）。
//! 4. 每次访问都校验头的魔数与数据大小：拿 `AtomicInt` 的句柄去 `load` 一个
//!    1 字节单元会在写内存之前 trap，而不是静默越界。
//! 5. ABI 边界上绝不 panic：非法输入一律走 `trap::trap` 给可读诊断。panic 不能
//!    穿过 `extern "C"`（会直接 abort），诊断信息也就丢了。

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU64, Ordering, fence};

use super::trap;

/// 内存序的"强度"排序：Rust/C++ 的失败序不允许强于成功序。
fn order_rank(order: i32, operation: &str) -> u8 {
    match order {
        0 => 0, // relaxed
        1 => 2, // acquire
        2 => 2, // release
        3 => 3, // acq_rel
        4 => 4, // seq_cst
        other => trap::trap(&format!(
            "qlrt_atomic: invalid memory order {other} for {operation} (expected 0=relaxed, \
             1=acquire, 2=release, 3=acq_rel, 4=seq_cst)"
        )),
    }
}

/// 堆单元头魔数：`"QLATOM01"`。
const ATOM_MAGIC: u64 = 0x514C_4154_4F4D_3031;
/// 头部字节数（魔数 8 + 数据大小 8），数据紧跟在后面。
const HEADER_SIZE: usize = 16;
/// 数据区对齐：QL 侧最大的原子宽度是 8 字节。
const DATA_ALIGN: usize = 8;
/// 单个单元允许的最大数据字节数（S4.0 只需要 1/8）。
const MAX_CELL_SIZE: usize = 4096;

/// 内存序：把 ABI 的 `i32` 映射成 `Ordering`；越界直接 trap（不静默降级）。
fn ordering(order: i32, operation: &str) -> Ordering {
    match order {
        0 => Ordering::Relaxed,
        1 => Ordering::Acquire,
        2 => Ordering::Release,
        3 => Ordering::AcqRel,
        4 => Ordering::SeqCst,
        other => trap::trap(&format!(
            "qlrt_atomic: invalid memory order {other} for {operation} (expected 0=relaxed, \
             1=acquire, 2=release, 3=acq_rel, 4=seq_cst)"
        )),
    }
}

/// 校验"该操作允许这个内存序"。Rust 的原子 load 不接受 release，store 不接受
/// acquire；在 ABI 边界上拦截，给出确定的诊断而不是让 std 的 panic 泄漏出来。
fn load_order(order: i32) -> Ordering {
    match ordering(order, "a load") {
        Ordering::Relaxed | Ordering::Acquire | Ordering::SeqCst => ordering(order, "a load"),
        _ => trap::trap(&format!(
            "qlrt_atomic: memory order {order} is not valid for a load (use 0=relaxed, \
             1=acquire or 4=seq_cst)"
        )),
    }
}

fn store_order(order: i32) -> Ordering {
    match ordering(order, "a store") {
        Ordering::Relaxed | Ordering::Release | Ordering::SeqCst => ordering(order, "a store"),
        _ => trap::trap(&format!(
            "qlrt_atomic: memory order {order} is not valid for a store (use 0=relaxed, \
             2=release or 4=seq_cst)"
        )),
    }
}

/// 校验并返回数据区指针与数据大小。
///
/// # Safety
///
/// `cell` 必须来自 `qlrt_atomic_alloc` 且尚未释放。
unsafe fn data_of<'a>(cell: *mut u8, need: usize) -> (&'a AtomicU64, *mut u8, usize) {
    if cell.is_null() {
        trap::trap("qlrt_atomic: null atomic cell handle");
    }
    if !(cell as usize).is_multiple_of(DATA_ALIGN) {
        trap::trap("qlrt_atomic: misaligned atomic cell handle");
    }
    // SAFETY: 头由 alloc_zeroed 分配，调用方保证句柄存活。
    let header = unsafe { &*((cell as *const u8).sub(HEADER_SIZE) as *const AtomicU64) };
    if header.load(Ordering::Relaxed) != ATOM_MAGIC {
        trap::trap("qlrt_atomic: invalid atomic cell handle (magic mismatch)");
    }
    // SAFETY: 头 8 字节由 alloc_zeroed 一次性写入、句柄存活且已通过魔数校验（同 :103/:114）。
    let size = unsafe { *(cell as *const u8).sub(HEADER_SIZE - 8) as *const u64 } as usize;
    if size < need {
        trap::trap(&format!(
            "qlrt_atomic: cell is {size} byte(s) wide but this operation needs {need}"
        ));
    }
    // SAFETY: 数据区在同一分配内，长度至少 `need` 字节且 8 字节对齐。
    let data = unsafe { &*(cell as *const AtomicU64) };
    (data, cell, size)
}

/// 分配一个零初始化的原子单元；`bytes` 是数据宽度（1..=4096）。
///
/// # Safety
///
/// 返回值必须交给 `qlrt_atomic_free` 释放。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_alloc(bytes: usize) -> *mut u8 {
    if bytes == 0 || bytes > MAX_CELL_SIZE {
        trap::trap(&format!(
            "qlrt_atomic_alloc: cell size {bytes} out of range (expected 1..={MAX_CELL_SIZE})"
        ));
    }
    let layout = Layout::from_size_align(HEADER_SIZE + bytes, DATA_ALIGN)
        .expect("validated atomic cell layout");
    // SAFETY: layout 的 size 非零；零初始化让默认值与 QL 的 `0` 语义一致。
    let base = unsafe { alloc_zeroed(layout) };
    if base.is_null() {
        std::alloc::handle_alloc_error(layout);
    }
    // SAFETY: base 至少 HEADER_SIZE 字节可写。
    unsafe {
        *(base as *mut u64) = ATOM_MAGIC;
        *(base.add(8) as *mut u64) = bytes as u64;
    }
    // SAFETY: 数据区在 base + HEADER_SIZE，对齐 8，长度 bytes。
    unsafe { base.add(HEADER_SIZE) }
}

/// 释放原子单元；释放后句柄失效。
///
/// # Safety
///
/// `cell` 必须来自 `qlrt_atomic_alloc`，且没有其它线程正在访问它。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_free(cell: *mut u8) {
    if cell.is_null() {
        trap::trap("qlrt_atomic_free: null atomic cell handle");
    }
    // SAFETY: 调用方保证句柄来自 alloc；先取大小再清魔数。
    unsafe {
        let (_, data, size) = data_of(cell, 1);
        let header = &mut *(data.sub(HEADER_SIZE) as *mut u64);
        *header = 0;
        let layout =
            Layout::from_size_align(HEADER_SIZE + size, DATA_ALIGN).expect("valid cell layout");
        dealloc(data.sub(HEADER_SIZE), layout);
    }
}

/// 读取 8 字节有符号整数。
///
/// # Safety
///
/// `cell` 必须是至少 8 字节宽的原子单元。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_load_i64(cell: *mut u8, order: i32) -> i64 {
    let order = load_order(order);
    // SAFETY: 调用方保证句柄有效；data_of 校验宽度。
    let (data, _, _) = unsafe { data_of(cell, 8) };
    data.load(order) as i64
}

/// 写入 8 字节有符号整数。
///
/// # Safety
///
/// 同 [`qlrt_atomic_load_i64`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_store_i64(cell: *mut u8, value: i64, order: i32) {
    let order = store_order(order);
    // SAFETY: 同 load。
    let (data, _, _) = unsafe { data_of(cell, 8) };
    data.store(value as u64, order);
}

/// 原子加并返回**旧值**（`fetch_add` 语义）。
///
/// # Safety
///
/// 同 [`qlrt_atomic_load_i64`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_fetch_add_i64(cell: *mut u8, delta: i64, order: i32) -> i64 {
    let order = ordering(order, "a read-modify-write");
    // SAFETY: 同 load。
    let (data, _, _) = unsafe { data_of(cell, 8) };
    data.fetch_add(delta as u64, order) as i64
}

/// 比较并交换：等值时写入新值，返回**旧值**（调用方比较即可判断是否成功）。
///
/// `success` / `failure` 是两个内存序：失败序不允许是 release/acq_rel，也不允许
/// 强于成功序（与 Rust 的 `compare_exchange` 契约一致）。
///
/// # Safety
///
/// 同 [`qlrt_atomic_load_i64`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_compare_exchange_i64(
    cell: *mut u8,
    expected: i64,
    desired: i64,
    success: i32,
    failure: i32,
) -> i64 {
    let success_order = ordering(success, "a compare-exchange");
    let failure_order = ordering(failure, "a compare-exchange");
    if matches!(failure_order, Ordering::Release | Ordering::AcqRel) {
        trap::trap(&format!(
            "qlrt_atomic: failure memory order {failure} is not valid for a compare-exchange \
             (use 0=relaxed, 1=acquire or 4=seq_cst)"
        ));
    }
    if order_rank(failure, "a compare-exchange") > order_rank(success, "a compare-exchange") {
        trap::trap(&format!(
            "qlrt_atomic: failure memory order {failure} is stronger than success order {success}"
        ));
    }
    // SAFETY: 同 load。
    let (data, _, _) = unsafe { data_of(cell, 8) };
    match data.compare_exchange(
        expected as u64,
        desired as u64,
        success_order,
        failure_order,
    ) {
        Ok(previous) | Err(previous) => previous as i64,
    }
}

/// 读取 1 字节无符号整数（`AtomicBool` / `AtomicU8`）。
///
/// # Safety
///
/// `cell` 必须是至少 1 字节宽的原子单元。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_load_u8(cell: *mut u8, order: i32) -> u8 {
    let order = load_order(order);
    // SAFETY: 调用方保证句柄有效；宽度至少 1。
    let (_, data, _) = unsafe { data_of(cell, 1) };
    unsafe { &*(data as *const AtomicU8) }.load(order)
}

/// 写入 1 字节无符号整数。
///
/// # Safety
///
/// 同 [`qlrt_atomic_load_u8`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_store_u8(cell: *mut u8, value: u8, order: i32) {
    let order = store_order(order);
    // SAFETY: 同 load。
    let (_, data, _) = unsafe { data_of(cell, 1) };
    unsafe { &*(data as *const AtomicU8) }.store(value, order);
}

/// 读取指针；null 是合法值（QL 侧 `none`）。
///
/// # Safety
///
/// `cell` 必须是 8 字节宽的原子单元。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_load_ptr(cell: *mut u8, order: i32) -> *mut u8 {
    let order = load_order(order);
    // SAFETY: 同 load_i64。
    let (_, data, _) = unsafe { data_of(cell, 8) };
    unsafe { &*(data as *const AtomicPtr<u8>) }.load(order)
}

/// 写入指针。
///
/// # Safety
///
/// 同 [`qlrt_atomic_load_ptr`]。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_store_ptr(cell: *mut u8, value: *mut u8, order: i32) {
    let order = store_order(order);
    // SAFETY: 同 load_i64。
    let (_, data, _) = unsafe { data_of(cell, 8) };
    unsafe { &*(data as *const AtomicPtr<u8>) }.store(value, order);
}

/// 内存栅栏（不访问单元）。
///
/// `order = 0`（relaxed）是**合法**的 no-op：C++ 的
/// `std::atomic_thread_fence(memory_order_relaxed)` 就是空操作，但 Rust 的
/// `std::sync::atomic::fence` 会为 `Relaxed` panic（"there is no such thing as a
/// relaxed fence"），而这个 panic 穿过 `extern "C"` 无法 unwind、只会 abort 进程。
/// 所以这里先吃掉 relaxed，不把它交给 std；1..=4 直接映射到对应栅栏。
/// 非法序与其它 `qlrt_atomic_*` 入口一致：trap 给确定诊断，不静默降级。
///
/// # Safety
///
/// 无指针约束；`order` 越界会 trap。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_atomic_fence(order: i32) {
    if order == 0 {
        // C++ 语义：relaxed fence 合法且为 no-op。
        return;
    }
    let order = ordering(order, "a fence");
    fence(order);
}
