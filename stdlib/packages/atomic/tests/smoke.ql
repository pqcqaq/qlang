use std.atomic.AtomicBool as AtomicBool
use std.atomic.AtomicInt as AtomicInt
use std.atomic.order_acquire as order_acquire
use std.atomic.order_seq_cst as order_seq_cst
use std.atomic.fence as fence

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

fn main() -> Int {
    var failed = 0

    // AtomicInt：store/load/fetch_add 返回旧值/CAS 返回旧值。
    let counter = AtomicInt.new(0)
    failed = failed + check_int(counter.load(), 0)
    counter.store(5)
    failed = failed + check_int(counter.load(), 5)
    failed = failed + check_int(counter.fetch_add(2), 5)
    failed = failed + check_int(counter.load(), 7)
    failed = failed + check_int(counter.fetch_add_with(3, order_seq_cst()), 7)
    failed = failed + check_int(counter.load_with(order_acquire()), 10)

    failed = failed + check_int(counter.compare_exchange(10, 20), 10)
    failed = failed + check_int(counter.load(), 20)
    // 失败时返回当前值，且不改写。
    failed = failed + check_int(counter.compare_exchange(0, 99), 20)
    failed = failed + check_int(counter.load(), 20)
    counter.free()

    // AtomicBool：store/load，seq_cst 默认。
    let flag = AtomicBool.new(true)
    failed = failed + check_bool(flag.load(), true)
    flag.store(false)
    failed = failed + check_bool(flag.load_with(order_acquire()), false)
    flag.store(true)
    failed = failed + check_bool(flag.load(), true)
    flag.free()

    // 五种顺序的数值常量按 ABI 约定是 0..4。
    failed = failed + check_int(order_acquire(), 1)
    failed = failed + check_int(order_seq_cst(), 4)
    fence(order_seq_cst())

    return failed
}
