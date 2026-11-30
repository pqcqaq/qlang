use std.string.byte_at as byte_at
use std.string.order as order
use std.string.concat as concat
use std.string.contains as contains
use std.string.ends_with as ends_with
use std.string.equal as equal
use std.string.index_of as index_of
use std.string.is_empty as is_empty
use std.string.len as len
use std.string.slice as slice
use std.string.starts_with as starts_with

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

fn shape_status() -> Int {
    let word = "hello"
    let empty = ""
    let len_status = sum_statuses([check_int(len(word), 5), check_int(len(empty), 0), check_int(len("a"), 1)])
    let empty_status = sum_statuses([check_bool(is_empty(empty), true), check_bool(is_empty(word), false)])
    let byte_status = sum_statuses([
        check_int(byte_at(word, 0), 104),
        check_int(byte_at(word, 4), 111),
        check_int(byte_at(word, 5), 0 - 1),
        check_int(byte_at(word, 0 - 1), 0 - 1),
        check_int(byte_at(empty, 0), 0 - 1),
    ])
    return len_status + empty_status + byte_status
}

fn equality_status() -> Int {
    let equal_status = sum_statuses([
        check_bool(equal("abc", "abc"), true),
        check_bool(equal("abc", "abd"), false),
        check_bool(equal("abc", "ab"), false),
        check_bool(equal("", ""), true),
    ])
    let order_status = sum_statuses([
        check_int(order("abc", "abc"), 0),
        check_int(order("abc", "abd"), 0 - 1),
        check_int(order("abd", "abc"), 1),
        check_int(order("ab", "abc"), 0 - 1),
        check_int(order("abc", "ab"), 1),
        check_int(order("", ""), 0),
        check_int(order("", "a"), 0 - 1),
    ])
    return equal_status + order_status
}

fn affix_status() -> Int {
    let starts_status = sum_statuses([
        check_bool(starts_with("hello", "he"), true),
        check_bool(starts_with("hello", "hello"), true),
        check_bool(starts_with("hello", ""), true),
        check_bool(starts_with("hello", "helloo"), false),
        check_bool(starts_with("hello", "el"), false),
    ])
    let ends_status = sum_statuses([
        check_bool(ends_with("hello", "lo"), true),
        check_bool(ends_with("hello", "hello"), true),
        check_bool(ends_with("hello", ""), true),
        check_bool(ends_with("hello", "helloo"), false),
        check_bool(ends_with("hello", "el"), false),
    ])
    return starts_status + ends_status
}

fn search_status() -> Int {
    let index_status = sum_statuses([
        check_int(index_of("hello", "l"), 2),
        check_int(index_of("hello", "lo"), 3),
        check_int(index_of("hello", "hello"), 0),
        check_int(index_of("hello", ""), 0),
        check_int(index_of("hello", "z"), 0 - 1),
        check_int(index_of("hello", "helloo"), 0 - 1),
        check_int(index_of("", ""), 0),
        check_int(index_of("", "a"), 0 - 1),
    ])
    let contains_status = sum_statuses([
        check_bool(contains("hello", "ell"), true),
        check_bool(contains("hello", "z"), false),
        check_bool(contains("hello", ""), true),
    ])
    return index_status + contains_status
}

fn concat_status() -> Int {
    let joined = concat("foo", "bar")
    let left_idle = check_int(len("foo"), 3)
    let joined_status = sum_statuses([
        check_int(len(joined), 6),
        check_int(byte_at(joined, 0), 102),
        check_int(byte_at(joined, 3), 98),
        check_int(byte_at(joined, 5), 114),
        check_bool(equal(joined, "foobar"), true),
        check_bool(equal(joined, "foobar "), false),
    ])
    let empty_status = sum_statuses([
        check_int(len(concat("", "")), 0),
        check_bool(equal(concat("", ""), ""), true),
        check_bool(equal(concat("", "ab"), "ab"), true),
        check_bool(equal(concat("ab", ""), "ab"), true),
    ])
    return left_idle + joined_status + empty_status
}

fn slice_status() -> Int {
    let source = "hello"
    let middle = slice(source, 1, 3)
    let clamped = slice(source, 3, 99)
    let reversed = slice(source, 4, 1)
    let tail = slice(source, 5, 5)
    let sliced_status = sum_statuses([
        check_int(len(middle), 2),
        check_bool(equal(middle, "el"), true),
        check_int(byte_at(middle, 0), 101),
        check_int(byte_at(middle, 1), 108),
        check_int(len(clamped), 2),
        check_bool(equal(clamped, "lo"), true),
        check_int(len(reversed), 0),
        check_bool(equal(reversed, ""), true),
        check_int(len(tail), 0),
        check_int(len(source), 5),
        check_bool(equal(slice(source, 0, 5), source), true),
        check_int(len(slice(source, 0 - 4, 2)), 2),
    ])
    return sliced_status
}

fn composition_status() -> Int {
    let greeting = concat("hello", " ")
    let complete = concat(greeting, "world")
    let comma = concat(complete, ", qlang")
    let cut = slice(comma, 6, 11)
    let composed_status = sum_statuses([
        check_int(len(complete), 11),
        check_bool(equal(complete, "hello world"), true),
        check_int(len(comma), 18),
        check_bool(ended_comma(comma), true),
        check_bool(equal(cut, "world"), true),
        check_int(index_of(comma, "qlang"), 13),
    ])
    return composed_status
}

fn ended_comma(text: String) -> Bool {
    return ends_with(text, "lang")
}

fn main() -> Int {
    return shape_status() + equality_status() + affix_status() + search_status() + concat_status() + slice_status() + composition_status()
}
