// P2 executable regression: an enum that owns its payload is destroyed through
// the per-variant drop glue after the value has been matched by value.
//
// A value with a destructor cannot move its payload out in a pattern (that
// would create a second owner), so a match on an owning enum may only use a
// whole-variant pattern (`Slot.First(_)`). The enum keeps owning the payload
// and the scope-exit glue destroys exactly the active variant, once per field.
//
// `Item` appends its stamp to a caller slot as `slot * 100 + stamp`, so the
// counter is a base-100 record of the destruction order. A leaked payload (0)
// and a double drop both miss the asserted record, and only exit code 42 is a
// success.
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

// Two variants each carry one owning payload field, so the glue has one branch
// per variant and only the active branch may run.
enum Slot {
    First(Item),
    Second(Item),
    Empty,
}

// The matched value is a local binding: the match reads it, the binding stays
// the owner, and the function scope exit destroys it once (stamp 1).
fn consume_local(sink: *mut Int) -> Int {
    let slot: Slot = Slot.First(Item { sink: sink, stamp: 1 })
    let tag: Int = match slot {
        Slot.First(_) => 1,
        Slot.Second(_) => 2,
        Slot.Empty => 3,
    }
    return tag
}

// The matched value is a by-value parameter: the parameter owns it and its
// scope exit destroys the payload once (stamp 2).
fn consume_owned(slot: Slot) -> Int {
    let tag: Int = match slot {
        Slot.First(_) => 1,
        Slot.Second(_) => 2,
        Slot.Empty => 3,
    }
    return tag
}

fn consume_param(sink: *mut Int) -> Int {
    return consume_owned(Slot.Second(Item { sink: sink, stamp: 2 }))
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    if consume_local(sink) != 1 {
        return 1
    }
    if consume_param(sink) != 2 {
        return 2
    }
    // consume_local destroyed stamp 1 first, consume_owned destroyed stamp 2
    // second, so the base-100 record is 102. Each payload ran its destructor
    // exactly once: neither the match nor the enum cleanup dropped it twice.
    if log != 102 {
        return 3
    }
    return 42
}
