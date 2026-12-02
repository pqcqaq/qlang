// A `static` with a scalar type and a compile-time constant initializer owns
// storage, so a destructor can record into it and `main` can read what every
// drop recorded.
//
// This is why globals need storage at all: the destructor of a value has no
// way to hand a count back to its caller, so a drop counter must live outside
// every stack frame. `Leaf` adds its stamp into `DROPS` when it is destroyed;
// destroying `first` (stamp 1) then `second` (stamp 10) in reverse
// declaration order makes `DROPS` 11, and the exit code adds 31 to prove it.
static DROPS: Int = 0

struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        DROPS = DROPS + self.stamp
        return
    }
}

fn main() -> Int {
    {
        let first: Leaf = Leaf { stamp: 1 }
        let second: Leaf = Leaf { stamp: 10 }
    }
    return DROPS + 31
}
