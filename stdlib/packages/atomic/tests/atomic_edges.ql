// std.atomic 的边界补强测试：显式内存序、原始 ABI 面、AtomicPtr、负增量。
//
// 现有 smoke.ql 只覆盖默认顺序（seq_cst）以及 acquire/seq_cst 两个常量；这里
// 补上 0/2/3 三个常量、`*_with` 的显式顺序、raw i64/u8/ptr 三种单元，以及
// fetch_add 的负增量和 CAS 失败不改写这两个边界。
//
// 注意：非法内存序组合（例如 load 用 release）会让运行时 trap 整个测试进程，
// 那属于运行时契约测试而不是本文件的行为测试，故意不在这里断言。
//
// fence 同一条规则：0=relaxed 是**合法**的 no-op（C++ `atomic_thread_fence`
// 语义；2026-12-08 修复前它让 Rust 的 fence(Relaxed) panic 后 abort），所以
// 五档都要调用且不崩；非法序（如 9、-1）在 ABI 边界 trap 成可读诊断，trap 会
// 终止进程，因此非法序契约由 `crates/ql-runtime/tests/chan_atomic_thread.rs`
// 的子进程探针固定，本文件只覆盖五档合法序。

use std.atomic.AtomicBool as AtomicBool
use std.atomic.AtomicInt as AtomicInt
use std.atomic.AtomicPtr as AtomicPtr
use std.atomic.atomic_alloc_raw as atomic_alloc_raw
use std.atomic.atomic_free_raw as atomic_free_raw
use std.atomic.atomic_load_i64_raw as atomic_load_i64_raw
use std.atomic.atomic_store_i64_raw as atomic_store_i64_raw
use std.atomic.atomic_fetch_add_i64_raw as atomic_fetch_add_i64_raw
use std.atomic.atomic_compare_exchange_i64_raw as atomic_compare_exchange_i64_raw
use std.atomic.atomic_load_u8_raw as atomic_load_u8_raw
use std.atomic.atomic_store_u8_raw as atomic_store_u8_raw
use std.atomic.atomic_load_ptr_raw as atomic_load_ptr_raw
use std.atomic.atomic_store_ptr_raw as atomic_store_ptr_raw
use std.atomic.atomic_fence_raw as atomic_fence_raw
use std.atomic.order_relaxed as order_relaxed
use std.atomic.order_acquire as order_acquire
use std.atomic.order_release as order_release
use std.atomic.order_acq_rel as order_acq_rel
use std.atomic.order_seq_cst as order_seq_cst

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// 五个内存序常量是 ABI v1.3 的数值承诺（0=relaxed ... 4=seq_cst），
/// 跨语言调用方按数字传参，所以每个都钉在字面值上。
fn order_constant_status() -> Int {
    return check_int(order_relaxed(), 0)
        + check_int(order_acquire(), 1)
        + check_int(order_release(), 2)
        + check_int(order_acq_rel(), 3)
        + check_int(order_seq_cst(), 4)
}

/// 原始 64 位单元：store/load、负增量 fetch_add 返回旧值、CAS 成功写回、
/// CAS 失败只读不改写。
fn raw_i64_status() -> Int {
    let cell: *mut U8 = atomic_alloc_raw(8)
    if cell == none {
        return 1
    }
    var failed = 0
    atomic_store_i64_raw(cell, 40, order_release())
    failed = failed + check_int(atomic_load_i64_raw(cell, order_acquire()), 40)
    // 负增量也要按有符号整数加，并返回加之前的旧值。
    failed = failed + check_int(atomic_fetch_add_i64_raw(cell, 0 - 2, order_relaxed()), 40)
    failed = failed + check_int(atomic_load_i64_raw(cell, order_seq_cst()), 38)
    // 成功序 seq_cst + 失败序 acquire 是合法的弱失败组合。
    failed = failed + check_int(
        atomic_compare_exchange_i64_raw(cell, 38, 99, order_seq_cst(), order_acquire()),
        38,
    )
    failed = failed + check_int(atomic_load_i64_raw(cell, order_acquire()), 99)
    // 失败：返回值是当前值，desired 不得写进去。
    failed = failed + check_int(
        atomic_compare_exchange_i64_raw(cell, 1, 7, order_acq_rel(), order_relaxed()),
        99,
    )
    failed = failed + check_int(atomic_load_i64_raw(cell, order_acquire()), 99)
    atomic_free_raw(cell)
    return failed
}

/// 原始 8 位单元：store/load 必须还原同一个字节，不能按 64 位整字读。
fn raw_u8_status() -> Int {
    let cell: *mut U8 = atomic_alloc_raw(1)
    if cell == none {
        return 1
    }
    let value: U8 = 200
    atomic_store_u8_raw(cell, value, order_relaxed())
    let loaded: U8 = atomic_load_u8_raw(cell, order_acquire())
    atomic_free_raw(cell)
    return check_int(loaded as Int, 200)
}

/// 原始指针单元：存进去的是地址，通过原子句柄取回后写回能改到原变量。
fn raw_ptr_status() -> Int {
    let cell: *mut U8 = atomic_alloc_raw(8)
    if cell == none {
        return 1
    }
    var value: Int = 7
    let pointer: *mut U8 = unsafe { (&value) as *mut U8 }
    atomic_store_ptr_raw(cell, pointer, order_release())
    let loaded: *mut U8 = atomic_load_ptr_raw(cell, order_acquire())
    var failed = check_bool(loaded == pointer, true)
    unsafe {
        let target: *mut Int = loaded as *mut Int;
        *target = 42;
    }
    failed = failed + check_int(value, 42)
    atomic_free_raw(cell)
    return failed
}

/// AtomicInt 的 *_with 面：release 存储、relaxed/acquire 加载、acq_rel 加法、
/// 显式成功/失败序的 CAS（成功写回、失败留原值）。
fn struct_orders_status() -> Int {
    var failed = 0
    let counter = AtomicInt.new(5)
    counter.store_with(9, order_release())
    failed = failed + check_int(counter.load_with(order_relaxed()), 9)
    failed = failed + check_int(counter.load_with(order_acquire()), 9)
    failed = failed + check_int(counter.fetch_add_with(1, order_acq_rel()), 9)
    failed = failed + check_int(counter.fetch_add_with(0 - 3, order_relaxed()), 10)
    failed = failed + check_int(counter.load(), 7)
    failed = failed + check_int(
        counter.compare_exchange_with(7, 8, order_seq_cst(), order_acquire()),
        7,
    )
    failed = failed + check_int(counter.load_with(order_seq_cst()), 8)
    failed = failed + check_int(
        counter.compare_exchange_with(0, 5, order_acq_rel(), order_relaxed()),
        8,
    )
    failed = failed + check_int(counter.load(), 8)
    counter.free()
    return failed
}

/// AtomicBool 的 *_with 面：release 存储 + acquire 加载，逐轮都读回同一个布尔。
fn struct_bool_status() -> Int {
    var failed = 0
    let flag = AtomicBool.new(false)
    failed = failed + check_bool(flag.load_with(order_relaxed()), false)
    flag.store_with(true, order_release())
    failed = failed + check_bool(flag.load_with(order_acquire()), true)
    flag.store_with(false, order_relaxed())
    failed = failed + check_bool(flag.load(), false)
    flag.free()
    return failed
}

/// AtomicPtr[U8]：初始化、load/load_with、store_with，以及"存的是地址"的证据——
/// 通过原子句柄拿回的指针写回，能改到原变量。
fn struct_ptr_status() -> Int {
    var first_value: Int = 3
    let first: *mut U8 = unsafe { (&first_value) as *mut U8 }
    let cell: AtomicPtr[U8] = AtomicPtr.new(first)
    var failed = check_bool(cell.load() == first, true)
    failed = failed + check_bool(cell.load_with(order_acquire()) == first, true)

    var second_value: Int = 11
    let second: *mut U8 = unsafe { (&second_value) as *mut U8 }
    cell.store_with(second, order_release())
    failed = failed + check_bool(cell.load() == second, true)
    let target: *mut Int = cell.load() as *mut Int
    unsafe {
        *target = 99;
    }
    failed = failed + check_int(second_value, 99)
    cell.free()
    return failed
}

/// 栅栏只影响排序、不读写数据：五个合法顺序都应正常返回（relaxed 是合法
/// no-op，不是错误），且前后值不变。
fn fence_status() -> Int {
    let counter = AtomicInt.new(21)
    atomic_fence_raw(order_relaxed())
    atomic_fence_raw(order_acquire())
    atomic_fence_raw(order_release())
    atomic_fence_raw(order_acq_rel())
    atomic_fence_raw(order_seq_cst())
    let value: Int = counter.load()
    counter.free()
    return check_int(value, 21)
}

fn main() -> Int {
    return order_constant_status()
        + raw_i64_status()
        + raw_u8_status()
        + raw_ptr_status()
        + struct_orders_status()
        + struct_bool_status()
        + struct_ptr_status()
        + fence_status()
}
