// 为什么是这个形状：`[1; CAP]` 的长度是模块级整数字面量 `const CAP`，不是字面量
// 也不是长度泛型。以前这行报「array repeat length `CAP` must be an array length
// generic」；常量在 HIR 长度位置折叠后，重复数组与注解 `[Int; CAP]` 都是 5 个元素。
const CAP: Int = 5

fn total(values: [Int; CAP]) -> Int {
    var sum: Int = 0
    var index: Int = 0
    while index < CAP {
        sum = sum + values[index]
        index = index + 1
    }
    return sum
}

fn main() -> Int {
    let ones: [Int; CAP] = [1; CAP]
    return total(ones) * 8 + ones[0]
}
