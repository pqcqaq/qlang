use std.array.at as at
use std.array.contains as contains
use std.array.count as count
use std.core.clamp as clamp
use std.core.sum as sum
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.result.error_to_option as error_to_option
use std.result.ok_or as ok_or
use std.result.to_option as to_option

pub fn run() -> Int {
    let option_value: Option[Int] = Option.Some(42)
    let result_value: Result[Int, Int] = ok_or(option_value, 5)
    let missing: Option[Int] = Option.None
    let failed: Result[Int, Int] = ok_or(missing, 7)
    let indices: [Int; 3] = [3, 4, 5]
    let query_values: [Int; 3] = [3, 2, 1]
    let repeated: [Int; 3] = [1; 3]
    let indexed: Int = unwrap_or(at(indices, 1), 0)
    let first_value: Int = unwrap_or(at([2, 3, 4], 0), 0)
    let transformed_total: Int = sum([1, first_value, indexed])
    let contains_bonus: Int = if contains(query_values, 1) {
        1
    } else {
        0
    }
    let option_total: Int = unwrap_or(to_option(result_value), 0)
    let error_bonus: Int = unwrap_or(error_to_option(failed), 0)
    let matches: Int = count([1, 2, 1], 1)
    return clamp(option_total + transformed_total + sum(repeated) + matches + contains_bonus + error_bonus, 0, 100)
}
