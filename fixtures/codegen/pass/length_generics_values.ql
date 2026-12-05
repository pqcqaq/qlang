// 长度参数作为运行期常量：`return N`、`[value; N]`、`values[N - 1]` 里的 `N`
// 都在实例化后的函数体里折叠成具体数字（实例化键带长度，符号以 `_lenN` 结尾），
// 后端不再看到 `array_length(N)`，也不再把长度参数当成未解析的名字。

fn zeros[N](value: Int) -> [Int; N] {
    return [value; N]
}

fn last[N](values: [Int; N]) -> Int {
    return values[N - 1]
}

fn count[N](values: [Int; N]) -> Int {
    return N
}

fn main() -> Int {
    let threes: [Int; 3] = zeros(5)
    let fours: [Int; 4] = [1, 2, 3, 4]
    return count(threes) * 100 + last(fours) * 10 + threes[0]
}
