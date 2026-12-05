// 长度参数是运行期常量：`return N`、`[value; N]`、`values[N - 1]` 都在
// 实例化后的函数体里折成具体数字。
//
// `zeros(5)` 在 `N = 3` 上返回 `[5, 5, 5]`，`count` 返回 3，`last` 读第
// `N - 1` 个元素；最终退出码是 3 * 100 + 4 * 10 + 5 = 345。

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
