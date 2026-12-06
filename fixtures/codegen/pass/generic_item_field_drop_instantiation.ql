// 泛型函数体只降级一次、按实例逐个渲染；因此读取泛型 item 的字段类型时，必须用该
// item 自己的泛型实参。这里 `shout` 以 `Pair[Leaf]` 实例化：外层替换表是
// `T -> Pair[Leaf]`，而遍历 `Pair` 的字段 `value: T` 需要的是 `T -> Leaf`。若沿用
// 外层表，字段会被代换回 `Pair[Leaf]` 本身，永远走不到 `Leaf`，旧实现会一直递归到
// 编译器栈溢出。
//
// 金样固定的是修复后的形状：`shout__inst_Pair_Leaf` 析构整个 `Pair[Leaf]` 值，并
// 通过 `Pair` 的字段到达 `Leaf` 的析构函数。

trait Named {
    fn name(move self) -> Int
    fn label(move self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] {
    value: T
}

impl[T] Named for Pair[T] {
    fn name(move self) -> Int {
        return 1
    }
}

struct Leaf {
    id: Int
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let _ = self.id
        return
    }
}

fn shout[T: Named](value: T) -> Int {
    return value.label()
}

fn main() -> Int {
    let leaf: Pair[Leaf] = Pair { value: Leaf { id: 1 } }
    return shout(leaf)
}
