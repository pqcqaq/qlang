// std.chan 的边界补强测试：满缓冲区的 try_send、容量 1、重复 close、
// close 之后缓冲区的保留语义，以及多生产者按 FIFO 出队。
//
// 现有 smoke.ql 覆盖了容量 2 的 FIFO、close 后排空、close 后 send 失败和
// 容量 0 的会合通道；这里补的几条都是"边界 + 生命周期"语义，不重复已有断言。
// 多生产者顺序依赖 S-05 承诺的就绪队列 FIFO（go 不是调度点，join 是）。

use std.chan.chan as chan
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or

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

/// 第一个生产者：往有界通道放 10，成功返回 1。
fn send_first(channel: chan[Int]) -> Int {
    if channel.send(10) {
        return 1
    }
    return 0
}

/// 第二个生产者：往有界通道放 20，成功返回 1。
fn send_second(channel: chan[Int]) -> Int {
    if channel.send(20) {
        return 1
    }
    return 0
}

/// 容量 1 的满缓冲：try_send 在满时报告"暂无空间"（None）而不是 false
/// （false 是"已关闭"），腾出一格后又可以成功。
fn full_buffer_status() -> Int {
    let full: chan[Int] = chan.new(1)
    var failed = 0
    failed = failed + check_bool(full.send(1), true)
    failed = failed + check_bool(match full.try_send(2) {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
    failed = failed + check_int(full.len(), 1)
    failed = failed + check_int(unwrap_or(full.recv(), 0 - 1), 1)
    failed = failed + check_bool(match full.try_send(2) {
        Option.Some(status) => status,
        Option.None => false,
    }, true)
    failed = failed + check_int(unwrap_or(full.try_recv(), 0 - 1), 2)
    full.free()
    return failed
}

/// close 之后：第二次 close 幂等、缓冲值仍可读、排空后 recv/try_recv 都报
/// None、send/try_send 报 false、len 归零，且不 trap。
fn close_lifecycle_status() -> Int {
    let closable: chan[Int] = chan.new(3)
    var failed = 0
    failed = failed + check_bool(closable.send(7), true)
    failed = failed + check_bool(closable.send(8), true)
    closable.close()
    closable.close()
    failed = failed + check_int(closable.len(), 2)
    failed = failed + check_int(unwrap_or(closable.recv(), 0 - 1), 7)
    failed = failed + check_int(closable.len(), 1)
    failed = failed + check_int(unwrap_or(closable.try_recv(), 0 - 1), 8)
    failed = failed + check_bool(match closable.recv() {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
    failed = failed + check_bool(match closable.try_recv() {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
    failed = failed + check_int(closable.len(), 0)
    failed = failed + check_bool(closable.send(9), false)
    // 关闭后 try_send 必须回答 Some(false)（已关闭），而不是 None（暂无空间）。
    failed = failed + check_bool(match closable.try_send(9) {
        Option.Some(accepted) => accepted,
        Option.None => true,
    }, false)
    closable.free()
    return failed
}

/// 两个生产者先后入队：go 不切换，所以第一个进就绪队列的任务先跑、先放 10；
/// 根上下文 join 第一个句柄是调度点，队列里的第二个任务因此一定跑完。
/// 于是缓冲里的顺序是可确定的 10, 20（S-05 FIFO）。
fn multi_producer_status() -> Int {
    let ordered: chan[Int] = chan.new(2)
    let first = go send_first(ordered)
    let second = go send_second(ordered)
    var failed = 0
    failed = failed + check_int(first.join(), 1)
    failed = failed + check_int(second.join(), 1)
    failed = failed + check_int(ordered.len(), 2)
    failed = failed + check_int(unwrap_or(ordered.recv(), 0 - 1), 10)
    failed = failed + check_int(unwrap_or(ordered.recv(), 0 - 1), 20)
    ordered.free()
    return failed
}

/// 元素类型不是 Int 时，raw 层拿到的 element_size 必须跟着泛型走：U8 通道
/// 放进去 200、取出来仍是 200，不能被按 8 字节读成垃圾或越界。
fn byte_element_status() -> Int {
    let bytes: chan[U8] = chan.new(1)
    let value: U8 = 200
    var failed = check_bool(bytes.send(value), true)
    failed = failed + check_int(match bytes.recv() {
        Option.Some(loaded) => loaded as Int,
        Option.None => 0 - 1,
    }, 200)
    bytes.free()
    return failed
}

fn main() -> Int {
    return full_buffer_status()
        + close_lifecycle_status()
        + multi_producer_status()
        + byte_element_status()
}
