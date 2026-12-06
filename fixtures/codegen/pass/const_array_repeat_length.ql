// 为什么是这个形状：重复数组字面量的长度以前只接受字面量与长度泛型，模块级
// `const CAP: Int = 5` 会停在校验器的「必须是长度泛型」。把字面量初值的 const
// 在长度位置折成具体数字后，`[1; CAP]` 与 `[Int; CAP]` 注解看到同一个长度 5，
// 下面这段才既能通过检查也能生成代码。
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
