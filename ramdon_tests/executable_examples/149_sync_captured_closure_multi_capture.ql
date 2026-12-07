// P2a：env 里的捕获字段按各自对齐/大小排布，多个捕获（Int 8B + String 24B）
// 拼成一块堆内存；闭包值整体 move 到别名 `g` 时环境所有权跟着走，只 free 一次。
//
// tag 参与判断、base 参与加法：两个捕获任一错位（或被当 8B 截断）结果都不是 42。
fn main() -> Int {
    let base: Int = 40
    let tag: String = "p2a"
    let f = (x: Int) => if tag == "p2a" { x + base } else { 0 }
    let g = f
    return g(2)
}
