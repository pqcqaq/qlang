// A `for` loop over an owning array consumes its elements: the loop hands each
// element to the item and keeps a remainder cleanup for the elements an early
// `break`/`return` never reaches. This golden locks the array remainder-drop
// shape (a runtime index loop) emitted for the early-`break` path.

struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let ignored: Int = self.stamp
        return
    }
}

fn main() -> Int {
    let items: [Leaf; 3] = [Leaf { stamp: 1 }, Leaf { stamp: 2 }, Leaf { stamp: 3 }]
    for item in items {
        if item.stamp == 2 {
            break
        }
    }
    return 0
}