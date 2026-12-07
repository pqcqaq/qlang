// P2b2a：copy-like 捕获（无析构 struct/定长数组/元组/标量）可以进闭包 env，
// 因此闭包值可以穿过函数边界：传给高阶函数、返回给调用者、存进 struct 字段。
// 三种形状各算一次 40 + 2 = 42；capture 值若在 env 里错位或丢失，退出码不会
// 是 42。
//
// P2b2a: copy-like captures (drop-free structs, fixed arrays, tuples, scalars)
// can be copied into the closure env, so closure values may now cross function
// boundaries: passed to a higher-order function, returned to the caller, or
// stored in a struct field. Exit code 42 is the single success channel.

struct Pair {
    lo: Int,
    hi: Int,
}

struct Wrap {
    f: (Int) -> Int,
}

fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn make_adder(base: Int) -> (Int) -> Int {
    let p = Pair { lo: base, hi: 1 }
    return (x: Int) => x + p.lo
}

fn main() -> Int {
    // 闭包作为实参越过函数边界，捕获 copy-like struct。
    let p = Pair { lo: 40, hi: 2 }
    let via_apply = apply((x: Int) => x + p.hi, 40)
    if via_apply != 42 {
        return 1
    }

    // 闭包值存进 struct 字段，捕获同一 copy-like struct。
    let w = Wrap { f: (x: Int) => x + p.lo }
    if w.f(2) != 42 {
        return 2
    }

    // 返回捕获了栈上 copy-like struct 的闭包：env 里存的是值副本。
    let adder = make_adder(38)
    if adder(4) != 42 {
        return 3
    }

    return 42
}
