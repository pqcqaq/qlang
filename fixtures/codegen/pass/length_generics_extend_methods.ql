// 隐式泛型 `extend` 块的实例化：`extend [Int; N]` 与 `extend [T, N] [T; N]`
// 的泛型参数没有写在块头，而是从目标类型里读出来（`N` 是长度参数、`T` 是
// 类型参数）。接收者敲定为具体数组后，每个长度各生成一个方法体，符号带
// `_lenN`；方法体里的 `self[0]`、`self[N - 1]`、返回值 `T` 都按实例化具体化。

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
