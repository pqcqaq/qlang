// P2a：非捕获闭包值的 env 是空指针，同样走 env-first 调用约定。
//
// 函数值作为参数传给命名函数时，被调方拿到的 `g` 是 16B callable；调用点对
// 它做间接调用 `g.code(g.env, value)`。`f` 在调用点被 move 掉、drop flag 置
// false，被调方负责释放（env 为空指针时 `free(null)` 是空操作）。
//
// (x) => x + 2 与 apply(f, 40) 组合得到 42；若调用约定漏传 env 参数，间接
// 调用会读到错位的参数或崩溃。
fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn main() -> Int {
    let f = (x: Int) => x + 2
    return apply(f, 40)
}
