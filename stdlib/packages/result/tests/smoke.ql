use std.option.Option as Option
use std.result.Result as Result
use std.result.and_then_ok as and_then_ok
use std.result.error_to_option as error_to_option
use std.result.expect_ok as expect_ok
use std.result.is_err as is_err
use std.result.is_ok as is_ok
use std.result.map_err as map_err
use std.result.map_ok as map_ok
use std.result.ok_or as ok_or
use std.result.or_ok as or_first
use std.result.to_option as to_option
use std.result.unwrap_ok as unwrap_ok
use std.result.unwrap_ok_or as unwrap_ok_or

// `unwrap_ok` and `expect_ok` call the host exit function on their failure
// branch, so a consuming program declares it locally; importing it from
// `std.option` would bring in the same symbol twice.
extern "c" fn exit(code: Int) -> Never

struct ResultBox[T] {
    value: Result[T, Int],
}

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

fn halve(value: Int) -> Result[Int, Int] {
    if value == 0 {
        return Result.Err(1)
    }
    return Result.Ok(value / 2)
}

fn option_int_or(value: Option[Int], fallback: Int) -> Int {
    return match value {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

fn relabel(error: Int) -> Int {
    return error + 100
}

fn generic_result_status(ok_value: Result[Int, Int], err_value: Result[Int, Int]) -> Int {
    let ok_status = match ok_value {
        Result.Ok(inner) => inner,
        Result.Err(_) => 0,
    }
    let err_status = match err_value {
        Result.Ok(_) => 1,
        Result.Err(error) => error,
    }
    return ok_status + err_status
}

fn main() -> Int {
    let int_ok: Result[Int, Int] = Result.Ok(7)
    let int_err: Result[Int, Int] = Result.Err(3)
    let int_fallback: Result[Int, Int] = Result.Ok(11)
    let bool_ok: Result[Bool, Int] = Result.Ok(true)
    let bool_err: Result[Bool, Int] = Result.Err(4)
    let bool_fallback: Result[Bool, Int] = Result.Ok(false)
    let direct_ok: Result[Int, Int] = Result.Ok(21)
    let direct_err: Result[Int, Int] = Result.Err(6)
    let option_some: Option[Int] = Option.Some(19)
    let option_none: Option[Int] = Option.None
    let boxed: ResultBox[Int] = ResultBox { value: Result.Ok(5) }

    let is_ok_ok: Bool = is_ok(int_ok)
    let is_err_err: Bool = is_err(int_err)
    let is_ok_bool: Bool = is_ok(bool_ok)
    let is_err_bool: Bool = is_err(bool_err)
    let is_ok_direct: Bool = is_ok(direct_ok)
    let is_err_direct: Bool = is_err(direct_err)
    let unwrap_ok_err_fallback: Int = unwrap_ok_or(int_err, 9)
    let unwrap_ok_bool_ok: Bool = unwrap_ok_or(bool_ok, false)
    let unwrap_ok_bool_err: Bool = unwrap_ok_or(bool_err, true)
    let unwrap_ok_direct: Int = unwrap_ok_or(direct_ok, 0)

    let mapped_ok: Result[Int, Int] = map_ok(int_ok, double)
    let mapped_err: Result[Int, Int] = map_ok(int_err, double)
    let relabelled_ok: Result[Int, Int] = map_err(int_ok, relabel)
    let relabelled_err: Result[Int, Int] = map_err(int_err, relabel)
    let chained_ok: Result[Int, Int] = and_then_ok(mapped_ok, halve)
    let chained_err: Result[Int, Int] = and_then_ok(int_err, halve)
    let relabelled_err_option: Option[Int] = error_to_option(relabelled_err)
    let unwrapped_ok: Int = unwrap_ok(int_ok)
    let expected_ok: Int = expect_ok(int_ok, 2)
    let or_ok_result: Result[Int, Int] = or_first(int_ok, int_fallback)
    let or_ok_err_result: Result[Int, Int] = or_first(int_err, int_fallback)
    let bool_or_ok_result: Result[Bool, Int] = or_first(bool_err, bool_fallback)
    let ok_or_present: Result[Int, Int] = ok_or(option_some, 5)
    let ok_or_missing: Result[Int, Int] = ok_or(option_none, 5)
    let mapped_to_option_ok: Option[Int] = to_option(int_ok)
    let mapped_to_option_err: Option[Int] = to_option(int_err)
    let error_option_err: Option[Int] = error_to_option(int_err)
    let error_option_ok: Option[Int] = error_to_option(int_ok)

    var status = 0
    status = status + check_bool(is_ok_ok, true)
    status = status + check_bool(is_err_err, true)
    status = status + check_int(unwrap_ok_or(int_ok, 0), 7)
    status = status + check_int(unwrap_ok_err_fallback, 9)
    status = status + check_bool(is_ok_bool, true)
    status = status + check_bool(is_err_bool, true)
    status = status + check_bool(unwrap_ok_bool_ok, true)
    status = status + check_bool(unwrap_ok_bool_err, true)
    status = status + check_int(unwrap_ok_direct, 21)
    status = status + check_bool(is_ok_direct, true)
    status = status + check_bool(is_err_direct, true)
    status = status + check_int(unwrapped_ok, 7)
    status = status + check_int(expected_ok, 7)
    status = status + check_bool(is_err(mapped_err), true)
    status = status + check_int(unwrap_ok_or(relabelled_ok, 0), 7)
    status = status + check_int(option_int_or(relabelled_err_option, 0), 103)
    status = status + check_int(unwrap_ok_or(chained_ok, 0), 7)
    status = status + check_bool(is_err(chained_err), true)
    status = status + check_int(unwrap_ok_or(or_ok_err_result, 0), 11)
    status = status + check_bool(is_ok(or_ok_result), true)
    status = status + check_bool(unwrap_ok_or(bool_or_ok_result, true), false)
    status = status + check_int(unwrap_ok_or(ok_or_present, 0), 19)
    status = status + check_bool(is_ok(ok_or_present), true)
    status = status + check_bool(is_err(ok_or_missing), true)
    return status
}
