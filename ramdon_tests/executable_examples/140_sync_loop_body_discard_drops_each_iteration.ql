// M6b1：循环体里被丢弃的值每轮迭代销毁一次，在回到循环头之前，而不是攒到
// 函数退出。
//
// 三个迭代各丢弃一个 `make(1)`，循环结束时 DROPS 是 3；随后 `let _ = make(4)`
// 再加 4，退出码 7。若析构只跑一次、或被挪到循环外，读到的会小于等于 5。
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
    var index: Int = 0
    while index < 3 {
        make(1);
        index = index + 1
    }
    let _ = make(4)
    return DROPS
}
