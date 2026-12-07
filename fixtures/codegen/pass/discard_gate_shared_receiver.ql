// M6b1 安全闸的 IR 形状：只有能证明「值由本处求值新建」的丢弃才插析构。
//
// 被排除的形状（都不产生析构调用）：
// - `peek` / `take` / `consume`：方法调用要先看方法体返回形状；三者都只返回
//   `unsafe { *self.raw }`（裸解引用读，按位复制别处 owner 仍持有的值），形状
//   闸拒绝。`peek` 的 `&self` 接收者更在前面就被借用闸挡下。
// - `obtain`：`extern "c"` 声明，没有函数体，返回值来源不可见。
// - `__ql_bridge_local_...`：bridge 复制进消费者包的泛型特化，跨包那一侧的
//   形状不可见。
// 对比正例 `make(1)` / `let _ = make(2)`：自由函数的结果由本处新建，
// 丢弃点各自调用一次 `Item::drop`。

struct Item {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
    fn obtain() -> Item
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

struct Slot {
    raw: *mut Item,
}

impl Slot {
    fn peek(&self) -> Item {
        return unsafe { *self.raw }
    }

    fn take(var self) -> Item {
        return unsafe { *self.raw }
    }

    fn consume(move self) -> Item {
        return unsafe { *self.raw }
    }
}

fn __ql_bridge_local_probe_generic_Int() -> Item {
    return Item { tag: 9 }
}

fn main() -> Int {
    let slot: Slot = Slot { raw: none }
    slot.peek();
    var moving: Slot = Slot { raw: none }
    moving.take();
    moving.consume();
    obtain();
    __ql_bridge_local_probe_generic_Int();
    make(1);
    let _ = make(2);
    return 0
}
