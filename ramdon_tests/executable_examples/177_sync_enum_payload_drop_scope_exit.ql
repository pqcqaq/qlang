// An enum that owns its payload is destroyed through the per-variant drop glue:
// the tag picks the active variant and only that variant's payload fields are
// destroyed, once per field. `Item` appends its stamp to a caller slot as
// `slot * 100 + stamp`, so the counter records the destruction order.
//
// `stage_full` owns one payload field, `stage_pair` owns two, `stage_empty` owns
// nothing; the final counter is the base-100 record 1, 2, 3.
//
// Nothing here names a destructor for `Slot`: the enum value is the only owner.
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

enum Slot {
    Full(Item),
    Pair(Item, Item),
    Empty,
}

fn stage_full(sink: *mut Int) -> Void {
    let slot: Slot = Slot.Full(Item { sink: sink, stamp: 1 })
    return
}

fn stage_pair(sink: *mut Int) -> Void {
    let slot: Slot = Slot.Pair(Item { sink: sink, stamp: 2 }, Item { sink: sink, stamp: 3 })
    return
}

fn stage_empty(sink: *mut Int) -> Void {
    let slot: Slot = Slot.Empty
    return
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    stage_full(sink)
    stage_pair(sink)
    stage_empty(sink)
    if log != 10203 {
        return 2
    }
    return 42
}