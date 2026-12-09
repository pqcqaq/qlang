// std.result 冒烟测试：语义与旧 stdlib/packages/result/tests/smoke.ql 对齐，
// 去掉 unwrap_ok/expect_ok（stdlib2 的 result 不导出 panic 原语），
// 其余组合子逐一覆盖。

use std.option.Option as Option
use std.result.Result as Result
use std.result.and_then_ok as and_then_ok
use std.result.error_to_option as error_to_option
use std.result.is_err as is_err
use std.result.is_ok as is_ok
use std.result.map_err as map_err
use std.result.map_ok as map_ok
use std.result.ok_or as ok_or
use std.result.or_ok as or_ok
use std.result.to_option as to_option
use std.result.unwrap_ok_or as unwrap_ok_or

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn double(value: Int) -> Int {
    return value * 2
}

fn negate(error: Int) -> Int {
    return 0 - error
}

fn double_if_positive(value: Int) -> Result[Int, Int] {
    if value > 0 {
        return Result.Ok(value * 2)
    }
    return Result.Err(1)
}

fn main() -> Int {
    var failures: Int = 0

    let ok: Result[Int, Int] = Result.Ok(21)
    let err: Result[Int, Int] = Result.Err(2)

    failures = failures + check_bool(is_ok(ok), true)
    failures = failures + check_bool(is_err(ok), false)
    failures = failures + check_bool(is_ok(err), false)
    failures = failures + check_bool(is_err(err), true)

    failures = failures + check_int(unwrap_ok_or(ok, 0), 21)
    failures = failures + check_int(unwrap_ok_or(err, 0), 0)
    failures = failures + check_int(unwrap_ok_or(err, 7), 7)

    failures = failures + check_int(unwrap_ok_or(map_ok(ok, double), 0), 42)
    failures = failures + check_bool(is_err(map_ok(err, double)), true)

    failures = failures + check_int(unwrap_error(map_err(err, negate)), 0 - 2)
    failures = failures + check_bool(is_ok(map_err(ok, negate)), true)

    // 枚举构造器出现在参数位时，先落一个有类型标注的局部，别让错误类型留空。
    let positive: Result[Int, Int] = Result.Ok(3)
    let zero_value: Result[Int, Int] = Result.Ok(0)
    failures = failures + check_int(unwrap_ok_or(and_then_ok(positive, double_if_positive), 0), 6)
    failures = failures + check_bool(is_err(and_then_ok(zero_value, double_if_positive)), true)
    failures = failures + check_bool(is_err(and_then_ok(err, double_if_positive)), true)

    failures = failures + check_int(unwrap_ok_or(or_ok(err, Result.Ok(5)), 0), 5)
    failures = failures + check_int(unwrap_ok_or(or_ok(ok, Result.Ok(5)), 0), 21)

    failures = failures + check_int(unwrap_ok_or(ok_or(Option.Some(4), 9), 0), 4)
    let no_value: Option[Int] = Option.None
    failures = failures + check_bool(is_err(ok_or(no_value, 9)), true)

    let option_ok: Option[Int] = to_option(ok)
    let option_err: Option[Int] = to_option(err)
    let error_option: Option[Int] = error_to_option(err)
    failures = failures + check_int(unwrap_or(option_ok, 0), 21)
    failures = failures + check_bool(is_none(option_err), true)
    failures = failures + check_int(unwrap_or(error_option, 0), 2)

    return failures
}

fn unwrap_error(value: Result[Int, Int]) -> Int {
    return match value {
        Result.Ok(_) => 0,
        Result.Err(error) => error,
    }
}

fn unwrap_or(value: Option[Int], fallback: Int) -> Int {
    return match value {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

fn is_none(value: Option[Int]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}
