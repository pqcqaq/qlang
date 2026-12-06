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

fn recv_value(channel: chan[Int]) -> Option[Int] {
    return channel.recv()
}

/// 会合通道上等一个值的 fiber：根上下文 send 时阻塞，fiber 收到后唤醒根。
fn receive_one(channel: chan[Int]) -> Int {
    return match recv_value(channel) {
        Option.Some(value) => value,
        Option.None => 0 - 1,
    }
}

fn main() -> Int {
    var failed = 0

    // 有界 FIFO：容量 2，先塞满再按序取，空但未关闭时 try_recv 报"暂无值"。
    let buffered: chan[Int] = chan.new(2)
    failed = failed + check_int(buffered.capacity(), 2)
    failed = failed + check_int(buffered.len(), 0)
    failed = failed + check_bool(buffered.send(11), true)
    failed = failed + check_bool(buffered.send(22), true)
    failed = failed + check_int(buffered.len(), 2)
    failed = failed + check_int(unwrap_or(buffered.recv(), 0 - 1), 11)
    failed = failed + check_int(unwrap_or(buffered.recv(), 0 - 1), 22)
    failed = failed + check_bool(match buffered.try_recv() {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
    failed = failed + check_bool(match buffered.try_send(33) {
        Option.Some(status) => status,
        Option.None => true,
    }, true)
    failed = failed + check_bool(match buffered.try_recv() {
        Option.Some(value) => value == 33,
        Option.None => false,
    }, true)

    // 关闭：缓冲里剩余的元素仍可取出，之后 recv 得到 None，再发送失败。
    failed = failed + check_bool(buffered.send(44), true)
    buffered.close()
    failed = failed + check_int(unwrap_or(buffered.recv(), 0 - 1), 44)
    failed = failed + check_bool(match buffered.recv() {
        Option.Some(_) => false,
        Option.None => true,
    }, true)
    failed = failed + check_bool(buffered.send(55), false)
    failed = failed + check_bool(match buffered.try_send(66) {
        Option.Some(status) => status,
        Option.None => true,
    }, false)
    buffered.free()

    // 会合通道 + fiber：send 在根上下文阻塞，fiber 收走后才返回。
    let rendezvous: chan[Int] = chan.new(0)
    failed = failed + check_int(rendezvous.capacity(), 0)
    failed = failed + check_int(rendezvous.len(), 0)
    let handle = go receive_one(rendezvous)
    failed = failed + check_bool(rendezvous.send(42), true)
    failed = failed + check_int(handle.join(), 42)
    rendezvous.close()
    rendezvous.free()

    return failed
}
