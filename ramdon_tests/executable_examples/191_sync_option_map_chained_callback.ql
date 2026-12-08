// S1：`std.option.Option.map` 的同步回调面。`map` 把 `(T) -> U` 回调套在 `Some`
// 的 payload 上、`None` 原样穿过。Some 路径做两层链式 map，回调分别捕获标量
// `base` 与定长数组 `factors`，结果 42；None 路径的两个回调换成「一旦被调用就
// `exit(7)` / `exit(8)`」的守卫——正确实现下它们一次都不被调用、链保持 None，
// 错误地在 None 上应用回调会以确定性的非 42 码暴露。
//
// 闭包只捕获 copy-like 值（标量、定长数组），落在 HEAD 的闭包 env 白名单内
// （crates/ql-borrowck/src/analyze.rs:3639-3678）。
//
// 裸单文件不能 `use std.option.Option`（单文件 `ql build` 拒绝 imported value
// lowering，见 166 的说明），`Option` 与 `map` 的内联文本逐字取自
// `stdlib/packages/option/src/lib.ql:3-6` 与 `:45-50`（同 73/118 的内联约定）。
//
// Exit codes: 42 on success, one distinct code per failed assertion; a callback
// wrongly invoked on the None path exits with its poison code instead.
//
// S1: sync callbacks for `std.option.Option.map`. `map` applies a `(T) -> U`
// callback to a `Some` payload and passes `None` through unchanged. The Some
// path chains two maps whose callbacks capture a scalar and a fixed array
// respectively and produce 42; on the None path the callbacks are replaced by
// guards that `exit(7)` / `exit(8)` if they are ever invoked — a correct map
// never calls them and keeps `None`, while applying a callback to `None` would
// expose itself with a deterministic non-42 code. Closures only capture
// copy-like values (scalars, fixed arrays), which is the whitelist of the HEAD
// closure environment. `Option` and `map` are inlined verbatim from
// `stdlib/packages/option/src/lib.ql:3-6` / `:45-50` because a bare single file
// cannot import package values.

extern "c" fn exit(code: Int) -> Never

enum Option[T] {
    Some(T),
    None,
}

fn map[T, U](value: Option[T], transform: (T) -> U) -> Option[U] {
    return match value {
        Option.Some(inner) => Option.Some(transform(inner)),
        Option.None => Option.None,
    }
}

// 捕获标量的回调：把 payload 加上捕获的 base。
fn add_base(value: Int, base: Int) -> Int {
    return value + base
}

// 捕获定长数组的回调：乘以捕获数组里的因子。
fn scale(value: Int, factors: [Int; 2]) -> Int {
    return value * factors[0]
}

// None 路径的守卫：回调若真的被调用就 exit(code)。`exit` 是 `Never`，尾表达式
// 发散到 `Int` 返回类型，与 `85_sync_never_returning_function.ql:7-16` 同形。
fn refuse(code: Int) -> Int {
    exit(code)
}

fn main() -> Int {
    // Some 路径 A：两层链式 map。第一层捕获标量 base=41，把 1 补成 42；
    // 第二层捕获定长数组 factors=[1, 42]，42 * 1 仍是 42。
    let base: Int = 41
    let factors: [Int; 2] = [1, 42]
    let some: Option[Int] = Option.Some(1)
    let step = map(some, (x: Int) => add_base(x, base))
    let chained = map(step, (x: Int) => scale(x, factors))
    let sum = match chained {
        Option.Some(value) => value,
        Option.None => 0,
    }
    if sum != 42 {
        return 1
    }

    // Some 路径 B：单层 map，用另一个捕获的定长数组把 1 放大成 42。
    let times: [Int; 2] = [42, 1]
    let single: Option[Int] = Option.Some(1)
    let scaled = map(single, (x: Int) => scale(x, times))
    let product = match scaled {
        Option.Some(value) => value,
        Option.None => 0,
    }
    if product != 42 {
        return 2
    }

    // None 路径：两个回调都换成守卫。正确实现下一个都不被调用，None 原样
    // 穿过（若错误地在 None 上应用回调，会 exit(7) / exit(8)）。
    let nothing: Option[Int] = Option.None
    let kept = map(nothing, (x: Int) => refuse(7))
    let still_none = map(kept, (x: Int) => refuse(8))
    let absent = match still_none {
        Option.Some(value) => value,
        Option.None => 42,
    }
    if absent != 42 {
        return 3
    }

    return 42
}
