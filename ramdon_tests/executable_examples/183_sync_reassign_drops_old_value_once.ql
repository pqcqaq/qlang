// P2 executable regression: assigning over an owning binding destroys the
// overwritten value at the assignment point, exactly once.
//
// `owner = make(sink, 2)` has two owners in play: the old value that the
// binding still holds and the new value being produced. The old value must be
// destroyed before the new value is stored (otherwise its resource leaks), and
// it must be destroyed exactly once (otherwise it double frees). `Owner`
// appends its stamp as `slot * 100 + stamp`, so the counter proves the order:
// 1 after the first assignment, then 102 after the second.
struct Owner {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Owner {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn make(sink: *mut Int, stamp: Int) -> Owner {
    return Owner { sink: sink, stamp: stamp }
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }

    var owner: Owner = make(sink, 1)
    owner = make(sink, 2)
    // The first assignment destroyed the old value (stamp 1) once.
    if log != 1 {
        return 1
    }

    owner = make(sink, 3)
    // The second assignment destroyed the value stored by the first one
    // (stamp 2) once, on top of the earlier record: 1 * 100 + 2 = 102.
    if log != 102 {
        return 2
    }

    // The value `owner` holds now (stamp 3) is destroyed at scope exit, after
    // main has decided on its return value, so it is not part of the counters.
    return 42
}
