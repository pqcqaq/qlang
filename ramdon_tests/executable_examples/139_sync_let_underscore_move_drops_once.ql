// M6b1：`let _ = binding` 是一次移动，不是给同一个值再登记一次析构。
//
// `first` 被移进通配符，`first` 的 drop flag 被清掉；被移走的值在 `let _ = ...`
// 语句处恰好析构一次。作用域尾部的析构器仍然存在（给跳过移动的路径用），但
// flag 已清零，不能再跑一次。DROPS 证明计数：1 + 10 = 11；丢弃点漏清 flag
// 会读到 22。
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

fn make(stamp: Int) -> Leaf {
    return Leaf { stamp: stamp }
}

fn main() -> Int {
    let first: Leaf = make(1)
    let _ = first
    let second: Leaf = make(10)
    let _ = second
    return DROPS
}
