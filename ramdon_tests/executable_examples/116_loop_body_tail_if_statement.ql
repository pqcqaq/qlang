// 为什么是这个形状：`while` 体尾是一个丢弃值的 `if/else`，then 分支尾是赋值
// （Int）、else 分支尾是另一个赋值（Bool）。循环体属语句位置，不该要求分支同型；
// 修好前这行报 “if branches must produce a consistent type, found `Bool` and `Int`”。
fn main() -> Int {
    var count: Int = 0
    var flag: Bool = true
    while count < 3 {
        if count < 3 {
            count = count + 1
        } else {
            flag = false
        }
    }
    if flag { return count * 10 + 1 } else { return 99 }
}
