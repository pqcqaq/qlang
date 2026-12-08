// G7b: assigning to a projected place (a field, a tuple element, an array
// element) overwrites a value the container still owns, so the old value's
// destructor has to run before the new value is stored. MIR lowering models
// that as a `drop_place` cleanup the assignment runs itself, right before the
// store: the cleanup is not registered on the scope, so the container's own
// drop glue still destroys whatever the store leaves behind at scope exit.
// The IR in the golden pins that shape: destructor call before the store, no
// destructor call for the store itself, and exactly one drop per old value.

struct Leaf {
    stamp: Int,
}

extern "c" {
    fn release(stamp: Int) -> Int
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let _ = release(self.stamp)
        return
    }
}

struct Holder {
    leaf: Leaf,
    tag: Int,
}

fn main() -> Int {
    var holder: Holder = Holder { leaf: Leaf { stamp: 1 }, tag: 0 }
    holder.leaf = Leaf { stamp: 2 }
    var items: [Leaf; 2] = [Leaf { stamp: 3 }, Leaf { stamp: 4 }]
    items[0] = Leaf { stamp: 5 }
    return 0
}
