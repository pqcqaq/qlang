// 隐式泛型 `extend` 块：`extend [Int; N]` 与 `extend [T, N] [T; N]` 的
// 泛型参数从目标类型里读出来，接收者敲定后每个长度各生成一份方法体。
//
// `flags.first()` 取 `true`，`numbers.head()` 是 7、`numbers.tail()` 是 9，
// 退出码 7 * 10 + 9 = 79。

extend [Int; N] {
    fn head(self) -> Int {
        return self[0]
    }

    fn tail(self) -> Int {
        return self[N - 1]
    }
}

extend [T, N] [T; N] {
    fn first(self) -> T {
        return self[0]
    }
}

fn main() -> Int {
    let numbers: [Int; 3] = [7, 8, 9]
    let flags: [Bool; 2] = [true, false]
    let first_flag: Bool = flags.first()
    if first_flag {
        return numbers.head() * 10 + numbers.tail()
    }
    return 0
}
