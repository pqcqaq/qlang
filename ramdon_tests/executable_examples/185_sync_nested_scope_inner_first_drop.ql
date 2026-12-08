// P2 executable regression: nested scopes run their destructors inside out.
//
// A function body is a scope and a block inside it is a nested scope. The
// inner scope exits first, so its owning locals are destroyed before the ones
// the outer scope still holds. `Leaf` appends its stamp to a caller slot as
// `slot * 100 + stamp`, so a correct inside-out order records the inner stamp
// (2) and then the outer stamp (1): 201.
//
// Reversed order (12) and a missing or duplicated destroy all miss the
// assertion; only exit code 42 is a success.
struct Leaf {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn nested(sink: *mut Int) -> Void {
    let outer: Leaf = Leaf { sink: sink, stamp: 1 }
    {
        let inner: Leaf = Leaf { sink: sink, stamp: 2 }
    }
    return
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    nested(sink)
    // The inner block's leaf (stamp 2) left first, then the function scope's
    // leaf (stamp 1): 2 * 100 + 1 = 201.
    if log != 201 {
        return 1
    }
    return 42
}
