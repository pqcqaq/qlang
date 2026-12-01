// A value that leaves one owner for another is destroyed exactly once, by the
// owner that ends up holding it, and an aggregate's own destructor runs before
// the destructors of the values it owns.
//
// `Leaf` appends its stamp to a caller slot as `slot * 100 + stamp`, so the
// final counter is a base 100 record of the destruction order.
//
// `stage` builds: `lead` (stamp 1) moved into an array with a returned
// `Leaf` (stamp 2), and a `Pair` (tag 3) whose own `leaf` field came back
// from `make_pair`. Destroying `stage`'s locals in reverse declaration order is
// `carrier` first, then the array: 3, then element 1, then element 0. The
// moved-out `lead` and the returned values are never destroyed a second time,
// and neither `make_leaf` nor `make_pair` destroys the value it returns.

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

// `Pair` declares no destructor of its own, so its `leaf` field is destroyed
// by the glue of `Pair` itself, before anything else of `Pair`.
struct Pair {
    leaf: Leaf,
    tag: Int,
}

fn make_leaf(sink: *mut Int, stamp: Int) -> Leaf {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return made
}

fn make_pair(sink: *mut Int, stamp: Int) -> Pair {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return Pair { leaf: made, tag: stamp }
}

fn stage(sink: *mut Int) -> Int {
    let lead: Leaf = Leaf { sink: sink, stamp: 1 }
    let items: [Leaf; 2] = [lead, make_leaf(sink, 2)]
    let carrier: Pair = make_pair(sink, 3)
    return carrier.tag
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let staged: Int = stage(sink)
    if staged != 3 {
        return 2
    }
    if log != 30102 {
        return 3
    }
    return 42
}
