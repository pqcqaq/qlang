// std.option 冒烟测试：语义与旧 stdlib/packages/option/tests/smoke.ql 对齐，
// 只是去掉了 unwrap/expect（stdlib2 的 option 不导出 panic 原语）。

use std.option.Option as Option
use std.option.and_then as and_then
use std.option.filter as filter
use std.option.flatten as flatten
use std.option.is_none as is_none
use std.option.is_some as is_some
use std.option.map as map
use std.option.or as or_first
use std.option.unwrap_or as unwrap_or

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

fn keep_even(value: Int) -> Bool {
    return value % 2 == 0
}

fn half_if_even(value: Int) -> Option[Int] {
    if value % 2 == 0 {
        return Option.Some(value / 2)
    }
    return Option.None
}

fn main() -> Int {
    var failures: Int = 0

    let some: Option[Int] = Option.Some(21)
    let none: Option[Int] = Option.None

    failures = failures + check_bool(is_some(some), true)
    failures = failures + check_bool(is_none(some), false)
    failures = failures + check_bool(is_some(none), false)
    failures = failures + check_bool(is_none(none), true)

    failures = failures + check_int(unwrap_or(some, 0), 21)
    failures = failures + check_int(unwrap_or(none, 0), 0)
    failures = failures + check_int(unwrap_or(none, 7), 7)

    failures = failures + check_int(unwrap_or(map(some, double), 0), 42)
    failures = failures + check_bool(is_none(map(none, double)), true)

    failures = failures + check_bool(is_some(filter(some, keep_even)), false)
    let eight: Option[Int] = Option.Some(8)
    failures = failures + check_bool(is_some(filter(eight, keep_even)), true)
    failures = failures + check_bool(is_none(filter(none, keep_even)), true)

    // 枚举构造器出现在参数位时，先落一个有类型标注的局部，别让 T 推导失败。
    let ten: Option[Int] = Option.Some(10)
    let nine: Option[Int] = Option.Some(9)
    failures = failures + check_int(unwrap_or(and_then(ten, half_if_even), 0), 5)
    failures = failures + check_bool(is_none(and_then(nine, half_if_even)), true)
    failures = failures + check_bool(is_none(and_then(none, half_if_even)), true)

    failures = failures + check_int(unwrap_or(or_first(some, Option.Some(9)), 0), 21)
    failures = failures + check_int(unwrap_or(or_first(none, Option.Some(9)), 0), 9)

    let nested_some: Option[Option[Int]] = Option.Some(Option.Some(3))
    let nested_none: Option[Option[Int]] = Option.Some(Option.None)
    let nested_outer_none: Option[Option[Int]] = Option.None
    failures = failures + check_int(unwrap_or(flatten(nested_some), 0), 3)
    failures = failures + check_bool(is_none(flatten(nested_none)), true)
    failures = failures + check_bool(is_none(flatten(nested_outer_none)), true)

    return failures
}
