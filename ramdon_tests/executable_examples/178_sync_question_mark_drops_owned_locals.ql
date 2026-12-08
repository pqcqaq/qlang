// `?` early exit walks the whole scope chain: the owned locals of the scope that
// failed are destroyed before the propagation returns, inner scope first, and the
// error payload is moved into the propagation result (so it is destroyed once, by
// the caller, not by the failing scope).
//
// `Item` appends its stamp to a caller slot as `slot * 100 + stamp`. The first
// `nested` call fails inside the `if` body (guard stamps 4 then 3), the second
// fails at function scope (stamp 3); each propagated error payload (stamp 2) is
// destroyed when `drain` leaves. The expected record is 4, 3, 2, 3, 2.
struct Item {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Item {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

enum Try[T] {
    Ok(T),
    Err(T),
}

fn produce(ok: Bool, sink: *mut Int) -> Try[Item] {
    if ok {
        return Try.Ok(Item { sink: sink, stamp: 1 })
    }
    return Try.Err(Item { sink: sink, stamp: 2 })
}

fn nested(ok: Bool, sink: *mut Int) -> Try[Item] {
    let outer_guard: Item = Item { sink: sink, stamp: 3 }
    if ok {
        let inner_guard: Item = Item { sink: sink, stamp: 4 }
        let value: Item = produce(false, sink)?
        return Try.Ok(value)
    }
    let value: Item = produce(ok, sink)?
    return Try.Ok(value)
}

fn drain(ok: Bool, sink: *mut Int) -> Void {
    let result: Try[Item] = nested(ok, sink)
    return
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    drain(true, sink)
    drain(false, sink)
    if log != 403020302 {
        return 2
    }
    return 42
}