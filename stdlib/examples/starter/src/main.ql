use std.array.all as all
use std.array.contains as contains
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.result.to_option as to_option
use std.result.unwrap_ok_or as unwrap_ok_or

fn is_true(value: Bool) -> Bool {
    return value
}

fn main() -> Int {
    let repeated_false: [Bool; 3] = [false; 3]
    let enabled: Option[Bool] = Option.Some(true)
    let repeated_enabled: [Bool; 3] = [unwrap_or(enabled, false); 3]
    let all_enabled: Result[Bool, Int] = Result.Ok(all(repeated_enabled, is_true))
    let combined: Bool = unwrap_or(to_option(all_enabled), false) && contains(repeated_false, false)
    let result_value: Result[Bool, Int] = Result.Ok(combined)
    if unwrap_ok_or(result_value, false) {
        return 0
    }
    return 1
}
