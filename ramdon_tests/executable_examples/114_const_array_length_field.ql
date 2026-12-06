// 常量长度用于类型位置：结构体字段和函数签名的 `[Int; CAP]` 都在前端折成
// `[Int; 4]`，所以类型检查看到的长度与后端 ABI（`[4 x i64]`）是同一个具体值。
// 退出码：last(holder.items) = 4，holder.items[0] = 1 → 4 * 10 + 1 = 41。

const CAP: Int = 4

struct Holder {
    items: [Int; CAP],
}

fn make() -> Holder {
    return Holder { items: [1, 2, 3, 4] }
}

fn last(values: [Int; CAP]) -> Int {
    return values[CAP - 1]
}

fn main() -> Int {
    let holder: Holder = make()
    return last(holder.items) * 10 + holder.items[0]
}
