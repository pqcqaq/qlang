package std.test

use std.option.Option as Option
use std.result.Result as Result

// Assertions return 0 when the check holds and 1 when it fails, so a test
// program can sum the statuses and return the total.
//
// assert_eq and assert_ne compare with the language `==` / `!=` operator.
// Only integer, float, bool and string equality lower to machine code today;
// array and enum arguments are rejected by the LLVM backend at build time.
// Compare aggregates element by element instead.
pub fn assert_eq[T](left: T, right: T) -> Int {
    if left == right {
        return 0
    }
    return 1
}

pub fn assert_ne[T](left: T, right: T) -> Int {
    if left != right {
        return 0
    }
    return 1
}

pub fn assert_some[T](value: Option[T]) -> Int {
    return match value {
        Option.Some(_) => 0,
        Option.None => 1,
    }
}

pub fn assert_none[T](value: Option[T]) -> Int {
    return match value {
        Option.Some(_) => 1,
        Option.None => 0,
    }
}

pub fn assert_ok[T, E](value: Result[T, E]) -> Int {
    return match value {
        Result.Ok(_) => 0,
        Result.Err(_) => 1,
    }
}

pub fn assert_err[T, E](value: Result[T, E]) -> Int {
    return match value {
        Result.Ok(_) => 1,
        Result.Err(_) => 0,
    }
}
