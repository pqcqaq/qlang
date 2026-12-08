// P2 executable regression: the arm-tail temporary of a statement-position
// `match` is destroyed at its discard point, after the arms join.
//
// `match flag { true => make(sink), false => make(sink) };` is an expression
// statement, so nothing binds the produced value: both arms produce an owning
// temporary of the same type and the shared temporary is destroyed once after
// the join. Exactly one destructor runs per evaluation, whichever arm is
// taken; a leak (0) and a double drop both miss the counters below.
//
// The literal scrutinee shape `match make() { .. }` is deliberately not used:
// on this base the match scrutinee is materialized as a plain temporary with
// no drop flag, so it is not a discard point (recorded as "waiting for tester"
// in the slice report). This example pins the arm-tail discard point instead.
struct Leaf {
    sink: *mut Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded + 1 }
        return
    }
}

fn make(sink: *mut Int) -> Leaf {
    return Leaf { sink: sink }
}

fn arm_tail_drop(flag: Bool, sink: *mut Int) -> Void {
    match flag {
        true => make(sink),
        false => make(sink),
    };
    return
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    arm_tail_drop(true, sink)
    if log != 1 {
        return 1
    }
    arm_tail_drop(false, sink)
    if log != 2 {
        return 2
    }
    return 42
}
