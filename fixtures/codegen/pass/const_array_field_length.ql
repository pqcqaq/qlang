// 常量长度用在类型位置：`[Int; CAP]` 的 `CAP` 是模块级整数字面量 `const`，
// 前端折成具体长度后，后端看到的字段 ABI 就是 `[4 x i64]`，签名与返回类型
// 都不再带未解析的长度名字。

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
    return last(holder.items)
}
