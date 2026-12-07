// P2a callable 表示金样：捕获闭包（env 堆分配 + 按偏移存储捕获）、非捕获
// 闭包、具名函数值三者都是 `{ code, env }` 16B 聚合，调用统一 env-first。

fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn inc(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    let base: Int = 40
    let bump: Int = 1
    let add_base = (x: Int) => x + base
    let add_bump = (x: Int) => x + bump
    let first = add_base(1)
    let second = add_bump(first)
    let named = inc
    return apply(named, second)
}
