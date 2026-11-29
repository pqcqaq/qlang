use std.core.sum_ints as sum_ints
use std.option.Option as Option
use std.result.Result as Result
use std.test.assert_eq as assert_eq
use std.test.assert_err as assert_err
use std.test.assert_ne as assert_ne
use std.test.assert_none as assert_none
use std.test.assert_ok as assert_ok
use std.test.assert_some as assert_some

fn main() -> Int {
    let some_int: Option[Int] = Option.Some(7)
    let none_int: Option[Int] = Option.None
    let some_string: Option[String] = Option.Some("ready")
    let none_string: Option[String] = Option.None
    let ok_int: Result[Int, Int] = Result.Ok(7)
    let err_int: Result[Int, Int] = Result.Err(3)
    let ok_string: Result[String, String] = Result.Ok("ready")
    let err_string: Result[String, String] = Result.Err("denied")

    let eq_pass = sum_ints([assert_eq(7, 7), assert_eq(0 - 3, 0 - 3), assert_eq(true, true), assert_eq(false, false), assert_eq("left", "left")])
    if eq_pass != 0 { return 1 }
    let eq_fail = sum_ints([assert_eq(7, 8), assert_eq(true, false), assert_eq("left", "right")])
    if eq_fail != 3 { return 2 }

    let ne_pass = sum_ints([assert_ne(7, 8), assert_ne(true, false), assert_ne("left", "right")])
    if ne_pass != 0 { return 3 }
    let ne_fail = sum_ints([assert_ne(7, 7), assert_ne(true, true), assert_ne("left", "left")])
    if ne_fail != 3 { return 4 }

    let some_pass = sum_ints([assert_some(some_int), assert_some(some_string)])
    if some_pass != 0 { return 5 }
    if assert_some(none_int) != 1 { return 6 }
    if assert_some(none_string) != 1 { return 7 }

    let none_pass = sum_ints([assert_none(none_int), assert_none(none_string)])
    if none_pass != 0 { return 8 }
    if assert_none(some_int) != 1 { return 9 }
    if assert_none(some_string) != 1 { return 10 }

    let ok_pass = sum_ints([assert_ok(ok_int), assert_ok(ok_string)])
    if ok_pass != 0 { return 11 }
    if assert_ok(err_int) != 1 { return 12 }
    if assert_ok(err_string) != 1 { return 13 }

    let err_pass = sum_ints([assert_err(err_int), assert_err(err_string)])
    if err_pass != 0 { return 14 }
    if assert_err(ok_int) != 1 { return 15 }
    if assert_err(ok_string) != 1 { return 16 }

    let left: [Int; 3] = [1, 2, 3]
    let right: [Int; 3] = [1, 2, 3]
    let element_wise_check = sum_ints([assert_eq(left[0], right[0]), assert_eq(left[1], right[1]), assert_eq(left[2], right[2])])
    if element_wise_check != 0 { return 17 }

    let status_total = eq_pass + ne_pass + some_pass + none_pass + ok_pass + err_pass + element_wise_check
    return assert_eq(status_total, 0)
}