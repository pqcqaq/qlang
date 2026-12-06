// `String + String` 是内建拼接（M4.1）：typeck 直接给出 `String`，MIR 把它
// 单独降成 `Rvalue::StringConcat`，后端只发一条路径 —— `malloc` + 两段
// `memcpy` + 组装 `{ ptr, i64 }`，与 stdlib 的 `String.concat` 同语义：
// 两个输入只读、结果是一块新内存、空串也分配 1 字节、分配失败退化成空串。
//
// 这个 fixture 覆盖形状：字面量、局部变量、`.concat` 式的链式相加、两侧空串、
// 中文与 emoji（多字节 UTF-8 按字节拷贝），以及与 `==` 混用（先拼接再比较）。
fn join_labels(left: String, right: String) -> String {
    return left + right
}

fn main() -> Int {
    let a = "a"
    let b = "b"
    let ab = a + b
    if ab != "ab" {
        return 1
    }
    let from_params = join_labels(a, b)
    if from_params != ab {
        return 2
    }
    let chained = a + b + "c"
    if chained != "abc" {
        return 3
    }
    let empty = ""
    let left_empty = empty + a
    if left_empty != a {
        return 4
    }
    let right_empty = b + empty
    if right_empty != b {
        return 5
    }
    let both_empty = empty + empty
    if both_empty != empty {
        return 6
    }
    let chinese = "中" + "文"
    if chinese != "中文" {
        return 7
    }
    let emoji = "🙂" + "x"
    if emoji != "🙂x" {
        return 8
    }
    if (a + b) == "ab" {
        return 42
    }
    return 9
}
