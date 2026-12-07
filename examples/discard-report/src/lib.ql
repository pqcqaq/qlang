// `examples.discard-report`：M6b1「被丢弃的临时值在丢弃点析构」的包模式样例。
//
// 这个包像真实项目一样依赖 std 包（`std.array` / `std.core` / `std.option`），
// 所以 `ql run` 一次同时覆盖两种降级路径：
//
// - 本地自由函数 `make` 的结果可证明「本处新建」→ 丢弃点插一次析构；
// - `std.array` 的 `Vec` 方法与泛型自由函数 `at` 走 bridge 泛型特化，跨包函数体
//   不可见 → 安全闸排除，不插析构（`at` 可以返回调用方仍持有的元素的按位复制）。
//
// 退出码就是 `DROPS`：四种本地丢弃形状各析构一次（1+2+3+4 = 10）；`&self`
// 方法 `card.peek()` 的结果若被错误析构会变成 17；若包模式下丢弃完全不析构，
// 退出码是 0。
//
// 注意：`use std.option.Option as Option` 不是为了这里用到 `Option` 的名字，
// 而是当前解析器的一条既有要求 —— 依赖接口里返回 `Option[T]` 的泛型方法
// （`Vec.at` / `Vec.pop`）只有在消费者也导入 `Option` 类型时才能解析。
use std.array.Vec as Vec
use std.array.at as at
use std.option.Option as Option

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
    // 四种本地丢弃形状：表达式语句、`let _`、语句位置的 `if`、被丢弃的块。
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

    // 安全闸：`&self` 方法交回的值不析构（可能是按位复制）。
    let card: Card = Card { stamp: 7 }
    card.peek();

    // 跨包结构：`at` 是 bridge 泛型特化（排除形状），结果也不是析构类型；
    // `Vec.at` 是 `&self` 方法，`Vec.pop` 是 `var self` 方法，都在安全闸外。
    let values: [Int; 2] = [30, 31]
    at(values, 0);
    var slots: Vec[Int] = Vec.new(1)
    slots.push(5)
    slots.get(0);
    slots.pop();
    slots.free()
    return DROPS
}
