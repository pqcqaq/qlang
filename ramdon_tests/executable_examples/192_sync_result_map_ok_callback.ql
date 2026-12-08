// S1：`std.result.Result.map_ok` 的同步回调面。`map_ok` 只对 `Ok` 的 payload 应用
// `(T) -> U` 回调、把 `Err` 原样带回来。成功/错误两路各自验证：Ok 路径覆盖
// 捕获定长数组与捕获标量两种回调，错误路径把回调换成「一旦被调用就 `exit(7)`」
// 的守卫——正确实现下错误回调一次都不被调用，错误值 7 穿过；错调用会以确定性
// 的非 42 码暴露。
//
// 闭包只捕获 copy-like 值（标量、定长数组），落在 HEAD 的闭包 env 白名单内
// （crates/ql-borrowck/src/analyze.rs:3639-3678）。
//
// 裸单文件不能 `use std.result.Result`（单文件 `ql build` 拒绝 imported value
// lowering，见 166 的说明），`Result` 与 `map_ok` 的内联文本逐字取自
// `stdlib/packages/result/src/lib.ql:3-6` 与 `:55-60`（错误类型固定为 `Int`）。
//
// Exit codes: 42 on success, one distinct code per failed assertion; an
// `Err`-path callback that wrongly runs exits with its poison code instead.
//
// S1: sync callbacks for `std.result.Result.map_ok`. `map_ok` applies a
// `(T) -> U` callback to an `Ok` payload only and carries `Err` through
// unchanged. The success path covers both a fixed-array capture and a scalar
// capture, producing 42 each; on the error path the callback is replaced by a
// guard that `exit(7)`s if it is ever invoked — a correct `map_ok` never calls
// it and keeps the error value 7. Closures only capture copy-like values
// (scalars, fixed arrays), which is the whitelist of the HEAD closure
// environment. `Result` and `map_ok` are inlined verbatim from
// `stdlib/packages/result/src/lib.ql:3-6` / `:55-60` (the error type is fixed
// to `Int`) because a bare single file cannot import package values.

extern "c" fn exit(code: Int) -> Never

enum Result[T, E] {
    Ok(T),
    Err(E),
}

fn map_ok[T, U](value: Result[T, Int], transform: (T) -> U) -> Result[U, Int] {
    return match value {
        Result.Ok(inner) => Result.Ok(transform(inner)),
        Result.Err(error) => Result.Err(error),
    }
}

// 捕获定长数组的回调：乘以捕获数组里的因子。
fn scale(value: Int, factors: [Int; 2]) -> Int {
    return value * factors[1]
}

// 捕获标量的回调：把 payload 加上捕获的 base。
fn add_base(value: Int, base: Int) -> Int {
    return value + base
}

// 错误路径的守卫：回调若真的被调用就 exit(code)。`exit` 是 `Never`，尾表达式
// 发散到 `Int` 返回类型，与 `85_sync_never_returning_function.ql:7-16` 同形。
fn refuse(code: Int) -> Int {
    exit(code)
}

fn main() -> Int {
    // 成功路径 A：回调捕获定长数组 factors=[42, 1]，Ok(1) * 42 = 42。
    let factors: [Int; 2] = [42, 1]
    let ok: Result[Int, Int] = Result.Ok(1)
    let mapped = map_ok(ok, (x: Int) => scale(x, factors))
    let value = match mapped {
        Result.Ok(inner) => inner,
        Result.Err(reason) => reason,
    }
    if value != 42 {
        return 1
    }

    // 错误路径：回调换成守卫。正确实现下它不被调用，错误值 7 原样穿过
    // （若错误地对 Err 应用回调，会 exit(7)）。
    let err: Result[Int, Int] = Result.Err(7)
    let kept = map_ok(err, (x: Int) => refuse(7))
    let code = match kept {
        Result.Ok(inner) => inner,
        Result.Err(error) => error,
    }
    if code != 7 {
        return 2
    }

    // 成功路径 B：回调捕获标量 base=41，Ok(1) + 41 = 42。
    let base: Int = 41
    let ok_again: Result[Int, Int] = Result.Ok(1)
    let padded = map_ok(ok_again, (x: Int) => add_base(x, base))
    let padded_value = match padded {
        Result.Ok(inner) => inner,
        Result.Err(reason) => reason,
    }
    if padded_value != 42 {
        return 3
    }

    return 42
}
