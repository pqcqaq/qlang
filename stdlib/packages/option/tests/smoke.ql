use std.core.sum_ints as sum_ints
use std.option.Option as Option
use std.option.and_then as and_then
use std.option.expect as expect
use std.option.filter as filter
use std.option.flatten as flatten
use std.option.is_none as is_none
use std.option.is_some as is_some
use std.option.map as map
use std.option.or as or_first
use std.option.unwrap as unwrap
use std.option.unwrap_or as unwrap_or

extern "c" fn exit(code: Int) -> Never

struct OptionBox[T] {
    value: Option[T],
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

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

fn double(value: Int) -> Int {
    return value * 2
}

fn is_large(value: Int) -> Bool {
    return value > 10
}

fn is_small(value: Int) -> Bool {
    return value < 10
}

fn parse_digit(value: Int) -> Option[Int] {
    if value >= 0 {
        if value <= 9 {
            return Option.Some(value)
        }
    }
    return Option.None
}

fn nested(value: Int) -> Option[Option[Int]] {
    let inner: Option[Int] = Option.Some(value)
    return Option.Some(inner)
}

fn generic_option_status(some_value: Option[Int], none_value: Option[Int]) -> Int {
    let some_status = match some_value {
        Option.Some(inner) => inner,
        Option.None => 0,
    }
    let none_status = match none_value {
        Option.Some(_) => 1,
        Option.None => 0,
    }
    return some_status + none_status
}

fn main() -> Int {
    let int_some: Option[Int] = Option.Some(7)
    let int_none: Option[Int] = Option.None
    let int_fallback: Option[Int] = Option.Some(9)
    let int_present: Option[Int] = Option.Some(13)
    let bool_some: Option[Bool] = Option.Some(true)
    let bool_none: Option[Bool] = Option.None
    let bool_fallback: Option[Bool] = Option.Some(false)
    let array_none_values: [Option[Int]; 2] = [Option.None, Option.Some(1)]
    let repeat_none_values: [Option[String]; 3] = [Option.None; 3]
    let tuple_none_element: Option[Bool] = Option.None
    let tuple_none_values: (Option[Bool], Int) = (tuple_none_element, 1)
    let struct_none_value: OptionBox[Int] = OptionBox { value: Option.None }

    let or_none_none: Option[Int] = or_first(int_none, int_none)
    let or_none_fallback: Option[Int] = or_first(int_none, int_fallback)
    let or_present_fallback: Option[Int] = or_first(int_present, int_fallback)
    let or_bool_none: Option[Bool] = or_first(bool_none, bool_fallback)

    let mapped_some: Option[Int] = map(int_some, double)
    let mapped_none: Option[Int] = map(int_none, double)
    let mapped_present: Option[Int] = map(int_present, double)

    let bound_some: Option[Int] = and_then(int_some, parse_digit)
    let bound_none: Option[Int] = and_then(int_none, parse_digit)
    let bound_present: Option[Int] = and_then(int_present, parse_digit)

    let kept_present: Option[Int] = filter(int_present, is_large)
    let dropped_some: Option[Int] = filter(int_some, is_large)
    let kept_some: Option[Int] = filter(int_some, is_small)
    let dropped_none: Option[Int] = filter(int_none, is_small)

    let nested_value: Option[Option[Int]] = nested(5)
    let nested_none: Option[Option[Int]] = Option.Some(int_none)
    let flattened_value: Option[Int] = flatten(nested_value)
    let flattened_none: Option[Int] = flatten(nested_none)
    let int_none_nested: Option[Option[Int]] = Option.Some(int_none)
    let flattened_outer_none: Option[Int] = flatten(int_none_nested)
    let unwrapped_present: Int = unwrap(int_present)
    let exprected_present: Int = expect(int_present, 3)
    var status = 0
    status = status + check_bool(is_some(int_some), true)
    status = status + check_bool(is_none(int_none), true)
    status = status + check_int(unwrap_or(int_some, 3), 7)
    status = status + check_int(unwrap_or(int_none, 3), 3)
    status = status + check_int(unwrap_or(or_none_fallback, 0), 9)
    status = status + check_int(unwrap_or(or_present_fallback, 0), 13)
    status = status + check_bool(is_none(or_none_none), true)
    status = status + check_bool(is_some(bool_some), true)
    status = status + check_bool(is_none(bool_none), true)
    status = status + check_bool(unwrap_or(bool_some, false), true)
    status = status + check_bool(unwrap_or(bool_none, true), true)
    status = status + check_bool(unwrap_or(or_bool_none, true), false)
    status = status + check_bool(is_some(bool_none), false)
    status = status + check_int(unwrapped_present, 13)
    status = status + check_int(exprected_present, 13)
    status = status + check_int(unwrap_or(mapped_some, 0), 14)
    status = status + check_bool(is_none(mapped_none), true)
    status = status + check_int(unwrap_or(mapped_present, 0), 26)
    status = status + check_int(unwrap_or(bound_some, 0), 7)
    status = status + check_bool(is_none(bound_none), true)
    status = status + check_bool(is_none(bound_present), true)
    status = status + check_int(unwrap_or(kept_present, 0), 13)
    status = status + check_bool(is_none(dropped_some), true)
    status = status + check_int(unwrap_or(kept_some, 0), 7)
    status = status + check_bool(is_none(dropped_none), true)
    status = status + check_int(unwrap_or(flattened_value, 0), 5)
    status = status + check_bool(is_none(flattened_none), true)
    status = status + check_bool(is_none(flattened_outer_none), true)
    status = status + check_bool(is_none(array_none_values[0]), true)
    status = status + check_int(unwrap_or(array_none_values[1], 0), 1)
    status = status + check_bool(is_none(repeat_none_values[2]), true)
    status = status + check_bool(is_none(tuple_none_values[0]), true)
    status = status + check_bool(is_none(struct_none_value.value), true)
    status = status + check_int(generic_option_status(Option.Some(7), Option.None), 7)
    return status
}