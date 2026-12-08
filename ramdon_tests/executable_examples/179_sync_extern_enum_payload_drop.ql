// A dependency's public enum reaches this module only as an `pub extern enum`
// interface declaration (the shape `use deprecated.Result as Result` produces for
// any module that does not declare the enum itself). Dropping a value of that
// enum still has to destroy an owning payload: the per-variant glue is generated
// from the interface's variant fields, not from a destructor written here.
//
// `?` propagates the interface enum unchanged. `Item` appends its stamp to a
// caller slot as `slot * 100 + stamp`; the passing call records 3 then 1 (guard,
// then the returned payload), the failing call records 3 then 2 (guard, then the
// propagated error payload destroyed by `drain`). Nothing is leaked or freed
// twice: the record is 3, 1, 3, 2.
pub extern enum Try[T] {
    Ok(T),
    Err(T),
}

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

fn produce(ok: Bool, sink: *mut Int) -> Try[Item] {
    if ok {
        return Try.Ok(Item { sink: sink, stamp: 1 })
    }
    return Try.Err(Item { sink: sink, stamp: 2 })
}

fn pass_through(ok: Bool, sink: *mut Int) -> Try[Item] {
    let guard: Item = Item { sink: sink, stamp: 3 }
    let value: Item = produce(ok, sink)?
    return Try.Ok(value)
}

fn drain(ok: Bool, sink: *mut Int) -> Void {
    let result: Try[Item] = pass_through(ok, sink)
    return
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    drain(true, sink)
    drain(false, sink)
    if log != 3010302 {
        return 2
    }
    return 42
}