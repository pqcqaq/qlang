// 为什么是这个形状：循环体是语句位置，体尾 `if/else` 的值被丢弃，所以两个分支
// 不必同型。以前 while 体走“块值”检查，then 分支留 `Int`、else 分支留 `Bool`
// 就报 “if branches must produce a consistent type”；改成按语句检查后再生成代码。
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
