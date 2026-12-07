// P2a：闭包值从 8B 函数指针升级为 16B `{ code: *const (), env: *mut () }`。
//
// 捕获局部整数的闭包先把捕获值拷进堆上的 env，值本身是 16B 聚合；绑定到局部
// 变量后调用走间接调用路径（env-first：`code(env, args...)`）。这里 base=40、
// f(2)=42；如果 env 丢了捕获值，或者 code/env 两个槽位写反，退出码不会是 42。
//
// 闭包退出作用域时由 `needs_drop(Callable)` 的析构点 free 掉 env。
fn main() -> Int {
    let base: Int = 40
    let f = (x: Int) => x + base
    return f(2)
}
