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
use std.string.join as join
use std.string.join_tail as join_tail
use std.string.join_two as join_two
use std.string.last_index_of as last_index_of
use std.string.repeat as repeat
use std.string.replace as replace
use std.string.split_count as split_count
use std.string.split_into as split_into
use std.string.to_lower as to_lower
use std.string.to_upper as to_upper
use std.string.trim as trim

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

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
}

fn last_index_status() -> Int {
    let repeated = sum_statuses([
        check_int(last_index_of("hello", "l"), 3),
        check_int(last_index_of("hello", "lo"), 3),
        check_int(last_index_of("hello", "hello"), 0),
        check_int(last_index_of("hello", ""), 5),
        check_int(last_index_of("hello", "z"), 0 - 1),
        check_int(last_index_of("hello", "helloo"), 0 - 1),
        check_int(last_index_of("", ""), 0),
        check_int(last_index_of("", "a"), 0 - 1),
        check_int(last_index_of("aaaa", "aa"), 2),
    ])
    return repeated
}

fn repeat_status() -> Int {
    let tripled = repeat("ab", 3)
    let repeated = sum_statuses([
        check_int(len(tripled), 6),
        check_bool(equal(tripled, "ababab"), true),
        check_int(byte_at(tripled, 4), 97),
        check_int(len(repeat("ab", 0)), 0),
        check_bool(equal(repeat("ab", 0), ""), true),
        check_int(len(repeat("ab", 0 - 2)), 0),
        check_int(len(repeat("", 5)), 0),
        check_int(len(repeat("a", 1)), 1),
        check_bool(equal(repeat("x", 1), "x"), true),
        check_int(len("ab"), 2),
        // Defect: `width * count` was computed before anything was allocated, so
        // an overflowed product mallocs one byte (or a negative size) and then
        // `memcpy`s gigabytes into it. Both hostile counts now report the empty
        // string instead: `2 * 2^62` overflows `Int`, and `2 * 2^40` is
        // honest but unallocatable (a 2 TiB request).
        check_int(len(repeat("ab", 4611686018427387904)), 0),
        check_int(len(repeat("ab", 1099511627776)), 0),
        check_bool(equal(repeat("ab", 4611686018427387904), ""), true),
    ])
    return repeated
}

fn trim_status() -> Int {
    let spaced = trim("  hi  ")
    let tabbed = trim("	hi	")
    let body = trim("abc")
    let edge = trim("  	 ")
    let statuses = sum_statuses([
        check_int(len(spaced), 2),
        check_bool(equal(spaced, "hi"), true),
        check_int(byte_at(spaced, 0), 104),
        check_bool(equal(tabbed, "hi"), true),
        check_int(len(tabbed), 2),
        check_bool(equal(body, "abc"), true),
        check_int(len(trim(body)), 3),
        check_int(len(edge), 0),
        check_bool(equal(edge, ""), true),
        check_int(len(trim("")), 0),
        check_int(len(trim(" x")), 1),
        check_int(len(trim("x ")), 1),
        check_int(len(trim(" a b ")), 3),
        check_int(len(trim("	x")), 1),
        check_int(len(trim("x	")), 1),
    ])
    return statuses
}

fn case_status() -> Int {
    let upper = to_upper("aBz9_")
    let lower = to_lower("aBz9_")
    let statuses = sum_statuses([
        check_bool(equal(upper, "ABZ9_"), true),
        check_int(len(upper), 5),
        check_int(byte_at(upper, 0), 65),
        check_int(byte_at(upper, 1), 66),
        check_int(byte_at(upper, 2), 90),
        check_int(byte_at(upper, 3), 57),
        check_bool(equal(lower, "abz9_"), true),
        check_int(byte_at(lower, 0), 97),
        check_int(byte_at(lower, 1), 98),
        check_int(byte_at(lower, 2), 122),
        check_bool(equal(to_upper(""), ""), true),
        check_int(len(to_lower("")), 0),
        check_bool(equal(to_upper(to_lower("MiXeD")), "MIXED"), true),
    ])
    return statuses
}

fn join_status() -> Int {
    let raw = malloc(64)
    let buffer: *mut String = unsafe { raw as *mut String }
    let slot0: *mut String = unsafe { buffer }
    let slot1: *mut String = unsafe { buffer + 1 }
    let slot2: *mut String = unsafe { buffer + 2 }
    unsafe { *slot0 = "a" }
    unsafe { *slot1 = "bb" }
    unsafe { *slot2 = "ccc" }
    let joined = join(buffer, 3, "-")
    let joined_empty_separator = join(buffer, 3, "")
    let joined_one = join(buffer, 1, "-")
    let joined_none = join(buffer, 0, "-")
    let tailed = join_tail(buffer, 1, 2, "-")
    let paired = join_two("a", "bb", "-")
    let statuses = sum_statuses([
        check_int(len(joined), 8),
        check_bool(equal(joined, "a-bb-ccc"), true),
        check_int(byte_at(joined, 1), 45),
        check_int(byte_at(joined, 2), 98),
        check_bool(equal(joined_empty_separator, "abbccc"), true),
        check_bool(equal(joined_one, "a"), true),
        check_int(len(joined_none), 0),
        check_bool(equal(joined_none, ""), true),
        check_bool(equal(tailed, "bb-ccc"), true),
        check_int(len(tailed), 6),
        check_bool(equal(paired, "a-bb"), true),
        check_int(len(join_two("", "", "--")), 2),
        check_int(len(join_two("a", "", "-")), 2),
    ])
    return statuses
}

fn replace_status() -> Int {
    let swapped = replace("a-b-c", "-", "_")
    let dropped = replace("hello", "l", "")
    let grown = replace("hello", "l", "LL")
    let absent = replace("hello", "z", "!")
    let statuses = sum_statuses([
        check_bool(equal(swapped, "a_b_c"), true),
        check_int(len(swapped), 5),
        check_bool(equal(dropped, "heo"), true),
        check_int(len(dropped), 3),
        check_bool(equal(grown, "heLLLLo"), true),
        check_int(len(grown), 7),
        check_bool(equal(absent, "hello"), true),
        check_int(len(absent), 5),
        check_bool(equal(replace("aaa", "aa", "b"), "ba"), true),
        check_bool(equal(replace("", "a", "b"), ""), true),
        check_bool(equal(replace("ab", "", "-"), "-a-b-"), true),
        check_int(len(replace("ab", "", "-")), 5),
        check_bool(equal(replace("hello", "hello", "hi"), "hi"), true),
    ])
    return statuses
}

fn split_status() -> Int {
    let counting = sum_statuses([
        check_int(split_count("a-b-c", "-"), 3),
        check_int(split_count("hello", "z"), 1),
        check_int(split_count("", "-"), 1),
        check_int(split_count("--", "-"), 3),
        check_int(split_count("a--b", "-"), 3),
        check_int(split_count("hello", ""), 6),
        check_int(split_count("", ""), 1),
    ])
    let raw = malloc(64)
    let buffer: *mut String = unsafe { raw as *mut String }
    let written = split_into("a-bb-c", "-", buffer, 4)
    let first_slot: *mut String = unsafe { buffer }
    let third_slot: *mut String = unsafe { buffer + 2 }
    let first: String = unsafe { *first_slot }
    let third: String = unsafe { *third_slot }
    let too_small = split_into("a-b-c", "-", buffer, 2)
    let empty_separator = split_into("ab", "", buffer, 3)
    let second_slot: *mut String = unsafe { buffer + 1 }
    let second: String = unsafe { *second_slot }
    let splitting = sum_statuses([
        check_int(written, 3),
        check_bool(equal(first, "a"), true),
        check_bool(equal(third, "c"), true),
        check_int(too_small, 0 - 1),
        check_int(empty_separator, 3),
        check_bool(equal(second, "b"), true),
    ])
    return counting + splitting
}

fn main() -> Int {
    return shape_status() + equality_status() + affix_status() + search_status() + concat_status() + slice_status() + composition_status() + last_index_status() + repeat_status() + trim_status() + case_status() + join_status() + replace_status() + split_status()
}
