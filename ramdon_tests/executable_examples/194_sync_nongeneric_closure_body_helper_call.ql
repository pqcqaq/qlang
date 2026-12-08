// S1 引用可达性对照例：非泛型命名函数接收「捕获标量」的闭包，闭包体里唯一的
// 直接调用是一个本文件别处没有调用的辅助函数。它把「闭包体里的直接调用必须让
// 被调函数变得可达」这条规则从 190–193 的泛型回调面里单独摘出来：这里没有泛型
// 实例化参与，所以构建结果只取决于后端有没有走闭包体。后端漏走闭包体时
// `add_seed` 不会进可达集、拿不到签名，构建就在第 31 行报
// 「LLVM IR backend foundation could not pick an instantiation for this direct
// call」；走对了则由 41 + 1 得到 42。
//
// Exit codes: 42 on success, 1 if the callback path does not produce 42.
//
// S1 reachability control: a non-generic named function takes a capturing
// closure whose body's only direct call is a helper no other code calls. This
// isolates the rule that a direct call inside a closure body has to make its
// callee reachable from the generic callback surface of 190-193: no
// instantiation selection is involved here, so the build outcome depends only on
// whether the backend walks closure bodies. If it does not, `add_seed` never
// becomes reachable and has no signature, and the build fails at line 31 with
// "LLVM IR backend foundation could not pick an instantiation for this direct
// call"; if it does, 41 + 1 yields 42.

fn add_seed(value: Int, seed: Int) -> Int {
    return value + seed
}

fn apply(transform: (Int) -> Int, value: Int) -> Int {
    return transform(value)
}

fn main() -> Int {
    let seed: Int = 41
    let result = apply((x: Int) => add_seed(x, seed), 1)
    if result != 42 {
        return 1
    }
    return 42
}
