// P2: a statement-position `if` without `else`. The whole `if` is the
// statement, so the then block's tail value is discarded in place: a call that
// returns an owning value leaves a temporary that must be destroyed right
// there, on the then edge and before control joins the continuation. A local
// declared earlier in the same block is destroyed when the block exits, so the
// tail temporary drops first and then the block-local `inner` drops.
//
// The last `if` is the reverse control: its then tail is an `Int` call, so that
// edge has nothing to destroy.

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

fn make(tag: Int) -> Item {
    return Item { tag: tag }
}

fn measure() -> Int {
    return 1
}

fn main() -> Int {
    let flag: Int = 1
    if flag == 1 {
        let inner: Item = make(6)
        make(7)
    }
    if flag == 0 {
        make(8)
    }
    if flag == 1 {
        measure()
    }
    return 0
}
