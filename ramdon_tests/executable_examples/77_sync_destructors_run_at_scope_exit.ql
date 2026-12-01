// Language level destructors run when a binding leaves scope, in reverse
// declaration order, and a deferred write still happens before them.
//
// `Trace` owns a pointer to a caller slot. Every destructor appends its own
// stamp to that slot (`slot * 100 + stamp`), so the final counter is a base 100
// record of the order the destructors ran in: no call site writes `close` or a
// destructor name anywhere.

struct Trace {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Trace {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn append_stamp(sink: *mut Int, value: Int) -> Int {
    let recorded: Int = unsafe { *sink }
    unsafe { *sink = recorded * 100 + value }
    return value
}

fn stage(sink: *mut Int) -> Int {
    let first = Trace { sink: sink, stamp: 11 }
    let second = Trace { sink: sink, stamp: 22 }
    defer append_stamp(sink, 7)
    if unsafe { *sink } != 0 {
        return 1
    }
    return 0
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let staged: Int = stage(sink)
    if staged != 0 {
        return 2
    }
    if log != 72211 {
        return 3
    }
    return 42
}
