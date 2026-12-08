// P2: `match` consumes an enum that owns a payload through its per-variant
// drop glue. The scrutinee keeps ownership of the payload (the wildcard pattern
// binds nothing, so nothing is moved out of the enum), and the enum value is
// destroyed when its place goes out of scope: the tag switch selects the active
// variant and only that variant's payload field is destroyed exactly once. The
// `Empty` variant owns nothing, so its tag falls through without a destructor
// call.
//
// `guard` is declared before the matched enum, so reverse declaration order at
// function exit destroys the enum's payload (through the variant glue) before
// `guard` itself is destroyed.
//
// `stage` returns the `Full` variant for an odd flag and `Empty` for an even
// one, so both tag paths are reachable.

struct Leaf {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let _ = release(self.tag)
        return
    }
}

enum Slot {
    Full(Leaf),
    Empty,
}

fn stage(flag: Int) -> Slot {
    if flag % 2 != 0 {
        return Slot.Full(Leaf { tag: 4 })
    }
    return Slot.Empty
}

fn classify(flag: Int) -> Int {
    let guard: Leaf = Leaf { tag: 9 }
    let slot: Slot = stage(flag)
    let picked: Int = match slot {
        Slot.Full(_) => 1,
        Slot.Empty => 0,
    }
    return picked + guard.tag
}

fn main() -> Int {
    let matched: Int = classify(1)
    let missing: Int = classify(0)
    let total: Int = matched + missing
    if total != 19 {
        return 2
    }
    return 0
}
