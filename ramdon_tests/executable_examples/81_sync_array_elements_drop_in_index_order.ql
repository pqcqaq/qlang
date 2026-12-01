// An array whose element type has a destructor is destroyed element by element in
// index order, once per element, through the array local's drop glue. `Item`
// appends its stamp to a caller slot as `slot * 100 + stamp`, so the final
// counter is a base 100 record of the destruction order (1, then 2, then 3).
//
// Nothing here names `Item::drop`: the array is the only owner.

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

fn stage(sink: *mut Int) -> Int {
    let items: [Item; 3] = [
        Item { sink: sink, stamp: 1 },
        Item { sink: sink, stamp: 2 },
        Item { sink: sink, stamp: 3 },
    ]
    return items[2].stamp
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let staged: Int = stage(sink)
    if staged != 3 {
        return 2
    }
    if log != 10203 {
        return 3
    }
    return 42
}
