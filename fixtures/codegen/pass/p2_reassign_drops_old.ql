// P2: assigning to a `var` that still holds an owning value destroys the old
// value before the new one is stored. Every assignment after the initializer
// therefore tests the place's drop flag, calls the destructor of the old value
// and only then stores the fresh value; the reads between assignments show that
// the drop site sits between the previous use and the store. The value held at
// the end is destroyed once at scope exit.

struct Holder {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
}

impl Drop for Holder {
    fn drop(move self) -> Void {
        let _ = release(self.tag)
        return
    }
}

fn fresh(tag: Int) -> Holder {
    return Holder { tag: tag }
}

fn main() -> Int {
    var holder: Holder = fresh(1)
    holder = fresh(2)
    if holder.tag != 2 {
        return 2
    }
    holder = fresh(3)
    if holder.tag != 3 {
        return 3
    }
    return 0
}
