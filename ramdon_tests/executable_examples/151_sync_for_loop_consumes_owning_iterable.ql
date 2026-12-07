// A `for` loop over an iterable that owns its elements consumes them: each
// element the loop reaches is moved into the loop item (and destroyed with it),
// while the elements it never reaches are destroyed by the loop's remainder
// cleanup. Breaking early must therefore destroy every element exactly once.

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

fn leaf(sink: *mut Int, stamp: Int) -> Leaf {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return made
}

fn check(log: Int, want: Int) -> Int {
    if log == want {
        return 0
    }
    return 100 + (log % 100)
}

fn stage(sink: *mut Int) -> Int {
    let items: [Leaf; 3] = [leaf(sink, 1), leaf(sink, 2), leaf(sink, 3)]
    var seen: Int = 0
    for item in items {
        seen = seen + item.stamp
        if item.stamp == 2 {
            break
        }
    }
    if seen != 3 {
        return 90
    }
    return 0
}

fn stage_tuple(sink: *mut Int) -> Int {
    let pair: (Leaf, Leaf) = (leaf(sink, 7), leaf(sink, 8))
    var seen: Int = 0
    for item in pair {
        seen = seen + item.stamp
    }
    if seen != 15 {
        return 91
    }
    return 0
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let first: Int = stage(sink)
    if first != 0 {
        return first
    }
    // 3 is consumed by `item` in iteration 2, 1 in iteration 1, and 3's
    // untouched successor is dropped by the loop's remainder cleanup.
    let first_check: Int = check(log, 10203)
    if first_check != 0 {
        return first_check + 10
    }
    let second: Int = stage_tuple(sink)
    if second != 0 {
        return second
    }
    // Both tuple elements are consumed in order: 7 then 8.
    return check(log, 102030708) + 42
}
