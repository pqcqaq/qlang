// M6b1：循环体里的丢弃每次迭代都析构一次。
//
// 析构调用在循环体块的末尾、回到 header 之前，所以每一轮 `make(index)` 的
// 结果都在本轮销毁，而不是攒到函数退出。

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
    var index: Int = 0
    while index < 3 {
        make(index);
        index = index + 1
    }
    let _ = make(7);
    return 0
}
