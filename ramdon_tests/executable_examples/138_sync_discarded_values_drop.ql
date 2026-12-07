// M6b1：被丢弃的临时值在丢弃点析构，而不是等函数退出。
//
// `static DROPS` 是唯一观察通道：每销毁一个 `Leaf` 就把它的 stamp 加进
// `DROPS`，`main` 用退出码报告总和。
//
// 四种形状各丢弃一个新建的 `Leaf`：表达式语句 `make(1)`、`let _ = make(2)`、
// 语句位置的 `if`（走 `make(3)` 分支）、被丢弃的块 `{ make(4) }`。四处各在
// 自己的丢弃点调用一次析构，DROPS 为 1+2+3+4 = 10。
//
// `card.peek()` 是安全闸：`&self` 方法可以交回调用方仍持有的值的按位复制
// （`std.array.Vec.at` 正是这种形状），所以它的结果不在这里析构；若被析构，
// DROPS 会变成 17，退出码随之暴露。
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

struct Card {
    stamp: Int,
}

impl Card {
    fn peek(&self) -> Leaf {
        return Leaf { stamp: 7 }
    }
}

fn main() -> Int {
    make(1);
    let _ = make(2);
    if 0 == 0 {
        make(3)
    } else {
        make(4)
    };
    {
        make(4)
    };
    let card: Card = Card { stamp: 7 }
    card.peek();
    return DROPS
}
