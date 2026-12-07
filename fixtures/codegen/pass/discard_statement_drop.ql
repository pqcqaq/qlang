// M6b1：被丢弃的临时值在被丢弃的位置析构。
//
// 三条语句各丢弃一个新建的 `Item`：表达式语句、`let _ = ...`、语句位置的
// `if` 表达式。三处都在丢弃点调用一次 `Item::drop`，作用域退出不再重复析构
// （临时值没有登记到作用域）。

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

fn main() -> Int {
    make(1);
    let _ = make(2);
    if 0 == 0 {
        make(3)
    } else {
        make(4)
    };
    return 0
}
