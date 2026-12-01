// An array whose element type has a destructor is destroyed element by element,
// in index order, through the array local's own drop glue.
//
// No expression names `Item::drop` here: the array local is the only thing that
// mentions `Item`, so the destructor call is reached purely through drop glue.

struct Item {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
}

impl Drop for Item {
    fn drop(move self) -> Void {
        let _ = release(self.tag)
        return
    }
}

fn main() -> Int {
    let items: [Item; 3] = [Item { tag: 1 }, Item { tag: 2 }, Item { tag: 3 }]
    return 0
}
