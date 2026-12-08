// G7b: assigning to a field, a tuple element or a fixed-array element must
// destroy the value the container still owns before the new value is stored.
// Every Leaf counts its own destruction into the same malloc'd counter, so the
// counter is a stack-ordered witness of which destructors ran and when:
//   after `holder.leaf = Leaf { stamp: 30 }`      -> 1   (old field destroyed)
//   after `pair[0] = Leaf { stamp: 40 }`          -> 2   (old element destroyed)
//   after `items[1] = Leaf { stamp: 50 }`         -> 3   (old element destroyed)
// The values stored by the very same stores stay readable, and the leaves the
// scopes still own are destroyed after `return`, when nothing observes them.
// A missing old-value drop leaks the stale resource; a duplicate drop would
// destroy an already stored value. Both show up as a wrong counter or stamp.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
}

struct Leaf {
    stamp: Int,
    counter: *mut Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        unsafe {
            *self.counter = *self.counter + 1
        }
        return
    }
}

struct Holder {
    leaf: Leaf,
    tag: Int,
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let counter: *mut Int = unsafe {
        block as *mut Int
    }
    unsafe {
        *counter = 0
    }

    // 1. Field reassignment: the old `holder.leaf` is destroyed first.
    var holder: Holder = Holder {
        leaf: Leaf { stamp: 1, counter: counter },
        tag: 0,
    }
    holder.leaf = Leaf { stamp: 30, counter: counter }
    let after_field: Int = unsafe { *counter }
    if after_field != 1 {
        return 1
    }
    if holder.leaf.stamp != 30 {
        return 2
    }

    // 2. Tuple element reassignment: the old first element is destroyed first.
    var pair: (Leaf, Int) = (Leaf { stamp: 2, counter: counter }, 7)
    pair[0] = Leaf { stamp: 40, counter: counter }
    let after_tuple: Int = unsafe { *counter }
    if after_tuple != 2 {
        return 3
    }
    if pair[0].stamp != 40 {
        return 4
    }

    // 3. Fixed-array element reassignment: the old second element is destroyed
    //    first, and the untouched first element keeps its value.
    var items: [Leaf; 2] = [
        Leaf { stamp: 3, counter: counter },
        Leaf { stamp: 4, counter: counter },
    ]
    items[1] = Leaf { stamp: 50, counter: counter }
    let after_array: Int = unsafe { *counter }
    if after_array != 3 {
        return 5
    }
    if items[1].stamp != 50 {
        return 6
    }
    return 42
}
