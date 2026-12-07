// A consuming `for` loop over a projected field (`holder.items`) first moves the
// projection into a fresh loop temporary; the loop then consumes that temporary
// exactly like a whole-local iterable and keeps a remainder cleanup for the
// elements an early `break` never reaches. This golden locks the preheader move
// and the projected-iterable lowering shape (M6c2b).

struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let ignored: Int = self.stamp
        return
    }
}

struct Holder {
    items: [Leaf; 2],
}

fn main() -> Int {
    let holder: Holder = Holder { items: [Leaf { stamp: 1 }, Leaf { stamp: 2 }] }
    for item in holder.items {
        if item.stamp == 1 {
            break
        }
    }
    return 0
}