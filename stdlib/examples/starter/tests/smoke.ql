use std.array.contains_array as contains_array
use std.array.len_array as len_array
use std.array.repeat_array as repeat_array
use std.array.reverse_array as reverse_array
use std.array.sum_int_array as sum_int_array
use std.core.clamp_int as clamp_int
use std.option.Option as Option
use std.option.some as option_some
use std.option.unwrap_or as option_unwrap_or
use std.result.Result as Result
use std.result.ok_or as result_ok_or
use std.result.to_option as result_to_option
use std.test.assert_eq as assert_eq
use std.test.assert_err as assert_err
use std.test.assert_none as assert_none
use std.test.assert_ok as assert_ok
use std.test.assert_some as assert_some

fn main() -> Int {
    let numbers: [Int; 3] = [1, 2, 3]
    let repeated: [Int; 3] = repeat_array(2)
    let reversed: [Int; 3] = reverse_array(numbers)
    let option_value: Option[Int] = option_some(sum_int_array(numbers))
    let missing: Option[Int] = Option.None
    let result_value: Result[Int, Int] = result_ok_or(option_value, 9)
    let failed: Result[Int, Int] = result_ok_or(missing, 4)
    let total = clamp_int(option_unwrap_or(result_to_option(result_value), 0), 0, 10)
    if assert_eq(total, 6) != 0 { return 1 }
    if assert_eq(len_array(numbers), 3) != 0 { return 2 }
    if assert_eq(contains_array(numbers, 2), true) != 0 { return 3 }
    if assert_eq(sum_int_array(repeated), 6) != 0 { return 4 }
    if assert_eq(sum_int_array(reversed), 6) != 0 { return 5 }
    if assert_eq(contains_array(reversed, 1), true) != 0 { return 6 }
    if assert_some(option_value) != 0 { return 7 }
    if assert_none(missing) != 0 { return 8 }
    if assert_ok(result_value) != 0 { return 9 }
    if assert_err(failed) != 0 { return 10 }
    if assert_none(option_value) != 1 { return 11 }
    if assert_some(missing) != 1 { return 12 }
    if assert_ok(failed) != 1 { return 13 }
    if assert_err(result_value) != 1 { return 14 }
    return assert_eq(total, 6)
}