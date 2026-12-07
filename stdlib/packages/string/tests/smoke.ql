use std.result.Result as Result
use std.option.Option as Option
use std.string.String.{len, is_empty, byte_at, order, starts_with, ends_with, index_of, last_index_of, contains, concat, slice, repeat, trim, pad_left, pad_right, cell, to_upper, to_lower, replace, split_count, split_into, view, set_byte}
use std.string.StringView as StringView
use std.string.StringView.{len, is_empty, byte_at, slice, trim}
use std.string.join as join
use std.string.find as find
use std.string.find_from as find_from
use std.string.rfind as rfind
use std.string.index_of_byte as index_of_byte
use std.string.slice as slice_view
use std.string.trim as trim_view
use std.string.trim_start as trim_start_view
use std.string.trim_end as trim_end_view
use std.string.CapacityError as CapacityError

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

fn expect_option(actual: Option[Int], expected: Int) -> Int {
    return match actual {
        Option.Some(inner) => check_int(inner, expected),
        Option.None => 1,
    }
}

fn expect_none(actual: Option[Int]) -> Int {
    return match actual {
        Option.Some(inner) => 1,
        Option.None => 0,
    }
}

fn expect_ok(actual: Result[Int, CapacityError], expected: Int) -> Int {
    return match actual {
        Result.Ok(inner) => check_int(inner, expected),
        Result.Err(reason) => 1,
    }
}

fn expect_too_small(actual: Result[Int, CapacityError]) -> Int {
    return match actual {
        Result.Ok(inner) => 1,
        Result.Err(reason) => expect_reason(reason),
    }
}

fn expect_reason(reason: CapacityError) -> Int {
    return match reason {
        CapacityError.TooSmall => 0,
    }
}

/// 公共码表断言：`CapacityError.code()` 的数值是对外承诺的一部分
/// （退出码/日志），钉在字面值上，改数值必须同时改这里和错误契约文档。
fn code_status() -> Int {
    // 变体构造表达式不能直接当方法接收者（LLVM 后端限制），先绑到局部变量。
    let too_small = CapacityError.TooSmall
    return check_int(too_small.code(), 1)
}

fn shape_status() -> Int {
    let word = "hello"
    let empty = ""
    let len_status = sum_statuses([check_int(word.len(), 5), check_int(empty.len(), 0), check_int("a".len(), 1)])
    let empty_status = sum_statuses([check_bool(empty.is_empty(), true), check_bool(word.is_empty(), false)])
    let byte_status = sum_statuses([
        expect_option(word.byte_at(0), 104),
        expect_option(word.byte_at(4), 111),
        expect_none(word.byte_at(5)),
        expect_none(word.byte_at(0 - 1)),
        expect_none(empty.byte_at(0)),
    ])
    return len_status + empty_status + byte_status
}

fn equality_status() -> Int {
    let equal_status = sum_statuses([
        check_bool(("abc" == "abc"), true),
        check_bool(("abc" == "abd"), false),
        check_bool(("abc" == "ab"), false),
        check_bool(("" == ""), true),
    ])
    let order_status = sum_statuses([
        check_int("abc".order("abc"), 0),
        check_int("abc".order("abd"), 0 - 1),
        check_int("abd".order("abc"), 1),
        check_int("ab".order("abc"), 0 - 1),
        check_int("abc".order("ab"), 1),
        check_int("".order(""), 0),
        check_int("".order("a"), 0 - 1),
    ])
    return equal_status + order_status
}

fn affix_status() -> Int {
    let starts_status = sum_statuses([
        check_bool("hello".starts_with("he"), true),
        check_bool("hello".starts_with("hello"), true),
        check_bool("hello".starts_with(""), true),
        check_bool("hello".starts_with("helloo"), false),
        check_bool("hello".starts_with("el"), false),
    ])
    let ends_status = sum_statuses([
        check_bool("hello".ends_with("lo"), true),
        check_bool("hello".ends_with("hello"), true),
        check_bool("hello".ends_with(""), true),
        check_bool("hello".ends_with("helloo"), false),
        check_bool("hello".ends_with("el"), false),
    ])
    return starts_status + ends_status
}

fn search_status() -> Int {
    let index_status = sum_statuses([
        expect_option("hello".index_of("l"), 2),
        expect_option("hello".index_of("lo"), 3),
        expect_option("hello".index_of("hello"), 0),
        expect_option("hello".index_of(""), 0),
        expect_none("hello".index_of("z")),
        expect_none("hello".index_of("helloo")),
        expect_option("".index_of(""), 0),
        expect_none("".index_of("a")),
    ])
    let contains_status = sum_statuses([
        check_bool("hello".contains("ell"), true),
        check_bool("hello".contains("z"), false),
        check_bool("hello".contains(""), true),
    ])
    return index_status + contains_status
}

fn concat_status() -> Int {
    let joined = "foo".concat("bar")
    let left_idle = check_int("foo".len(), 3)
    let joined_status = sum_statuses([
        check_int(joined.len(), 6),
        expect_option(joined.byte_at(0), 102),
        expect_option(joined.byte_at(3), 98),
        expect_option(joined.byte_at(5), 114),
        check_bool((joined == "foobar"), true),
        check_bool((joined == "foobar "), false),
    ])
    let empty_status = sum_statuses([
        check_int("".concat("").len(), 0),
        check_bool(("".concat("") == ""), true),
        check_bool(("".concat("ab") == "ab"), true),
        check_bool(("ab".concat("") == "ab"), true),
    ])
    return left_idle + joined_status + empty_status
}

fn slice_status() -> Int {
    let source = "hello"
    let middle = source.slice(1, 3)
    let clamped = source.slice(3, 99)
    let reversed = source.slice(4, 1)
    let tail = source.slice(5, 5)
    let sliced_status = sum_statuses([
        check_int(middle.len(), 2),
        check_bool((middle == "el"), true),
        expect_option(middle.byte_at(0), 101),
        expect_option(middle.byte_at(1), 108),
        check_int(clamped.len(), 2),
        check_bool((clamped == "lo"), true),
        check_int(reversed.len(), 0),
        check_bool((reversed == ""), true),
        check_int(tail.len(), 0),
        check_int(source.len(), 5),
        check_bool((source.slice(0, 5) == source), true),
        check_int(source.slice(0 - 4, 2).len(), 2),
    ])
    return sliced_status
}

fn composition_status() -> Int {
    let greeting = "hello".concat(" ")
    let complete = greeting.concat("world")
    let comma = complete.concat(", qlang")
    let cut = comma.slice(6, 11)
    let composed_status = sum_statuses([
        check_int(complete.len(), 11),
        check_bool((complete == "hello world"), true),
        check_int(comma.len(), 18),
        check_bool(ended_comma(comma), true),
        check_bool((cut == "world"), true),
        expect_option(comma.index_of("qlang"), 13),
    ])
    return composed_status
}

fn ended_comma(text: String) -> Bool {
    return text.ends_with("lang")
}

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn last_index_status() -> Int {
    let repeated = sum_statuses([
        expect_option("hello".last_index_of("l"), 3),
        expect_option("hello".last_index_of("lo"), 3),
        expect_option("hello".last_index_of("hello"), 0),
        expect_option("hello".last_index_of(""), 5),
        expect_none("hello".last_index_of("z")),
        expect_none("hello".last_index_of("helloo")),
        expect_option("".last_index_of(""), 0),
        expect_none("".last_index_of("a")),
        expect_option("aaaa".last_index_of("aa"), 2),
    ])
    return repeated
}

fn repeat_status() -> Int {
    let tripled = "ab".repeat(3)
    let repeated = sum_statuses([
        check_int(tripled.len(), 6),
        check_bool((tripled == "ababab"), true),
        expect_option(tripled.byte_at(4), 97),
        check_int("ab".repeat(0).len(), 0),
        check_bool(("ab".repeat(0) == ""), true),
        check_int("ab".repeat(0 - 2).len(), 0),
        check_int("".repeat(5).len(), 0),
        check_int("a".repeat(1).len(), 1),
        check_bool(("x".repeat(1) == "x"), true),
        check_int("ab".len(), 2),
        // Defect: `width * count` was computed before anything was allocated, so
        // an overflowed product mallocs one byte (or a negative size) and then
        // `memcpy`s gigabytes into it. Both hostile counts now report the empty
        // string instead: `2 * 2^62` overflows `Int`, and `2 * 2^40` is
        // honest but unallocatable (a 2 TiB request).
        check_int("ab".repeat(4611686018427387904).len(), 0),
        check_int("ab".repeat(1099511627776).len(), 0),
        check_bool(("ab".repeat(4611686018427387904) == ""), true),
    ])
    return repeated
}

fn trim_status() -> Int {
    let spaced = "  hi  ".trim()
    let tabbed = "	hi	".trim()
    let body = "abc".trim()
    let edge = "  	 ".trim()
    let statuses = sum_statuses([
        check_int(spaced.len(), 2),
        check_bool((spaced == "hi"), true),
        expect_option(spaced.byte_at(0), 104),
        check_bool((tabbed == "hi"), true),
        check_int(tabbed.len(), 2),
        check_bool((body == "abc"), true),
        check_int(body.trim().len(), 3),
        check_int(edge.len(), 0),
        check_bool((edge == ""), true),
        check_int("".trim().len(), 0),
        check_int(" x".trim().len(), 1),
        check_int("x ".trim().len(), 1),
        check_int(" a b ".trim().len(), 3),
        check_int("	x".trim().len(), 1),
        check_int("x	".trim().len(), 1),
    ])
    return statuses
}

fn case_status() -> Int {
    let upper = "aBz9_".to_upper()
    let lower = "aBz9_".to_lower()
    let statuses = sum_statuses([
        check_bool((upper == "ABZ9_"), true),
        check_int(upper.len(), 5),
        expect_option(upper.byte_at(0), 65),
        expect_option(upper.byte_at(1), 66),
        expect_option(upper.byte_at(2), 90),
        expect_option(upper.byte_at(3), 57),
        check_bool((lower == "abz9_"), true),
        expect_option(lower.byte_at(0), 97),
        expect_option(lower.byte_at(1), 98),
        expect_option(lower.byte_at(2), 122),
        check_bool(("".to_upper() == ""), true),
        check_int("".to_lower().len(), 0),
        check_bool(("MiXeD".to_lower().to_upper() == "MIXED"), true),
    ])
    return statuses
}

fn join_status() -> Int {
    let slots: [String; 3] = ["a", "bb", "ccc"]
    let joined = join(slots, "-")
    let joined_empty_separator = join(slots, "")
    let one: [String; 1] = ["a"]
    let joined_one = join(one, "-")
    let none_slots: [String; 0] = []
    let joined_none = join(none_slots, "-")
    // `join_tail` was the window form: `concat` twice says the same.
    let tailed = "bb".concat("-").concat("ccc")
    // `join_two` was `join` for two values: `concat` twice says the same.
    let paired = "a".concat("-").concat("bb")
    let statuses = sum_statuses([
        check_int(joined.len(), 8),
        check_bool((joined == "a-bb-ccc"), true),
        expect_option(joined.byte_at(1), 45),
        expect_option(joined.byte_at(2), 98),
        check_bool((joined_empty_separator == "abbccc"), true),
        check_bool((joined_one == "a"), true),
        check_int(joined_none.len(), 0),
        check_bool((joined_none == ""), true),
        check_bool((tailed == "bb-ccc"), true),
        check_int(tailed.len(), 6),
        check_bool((paired == "a-bb"), true),
        check_int("".concat("--").concat("").len(), 2),
        check_int("a".concat("-").concat("").len(), 2),
    ])
    return statuses
}

fn replace_status() -> Int {
    let swapped = "a-b-c".replace("-", "_")
    let dropped = "hello".replace("l", "")
    let grown = "hello".replace("l", "LL")
    let absent = "hello".replace("z", "!")
    let statuses = sum_statuses([
        check_bool((swapped == "a_b_c"), true),
        check_int(swapped.len(), 5),
        check_bool((dropped == "heo"), true),
        check_int(dropped.len(), 3),
        check_bool((grown == "heLLLLo"), true),
        check_int(grown.len(), 7),
        check_bool((absent == "hello"), true),
        check_int(absent.len(), 5),
        check_bool(("aaa".replace("aa", "b") == "ba"), true),
        check_bool(("".replace("a", "b") == ""), true),
        check_bool(("ab".replace("", "-") == "-a-b-"), true),
        check_int("ab".replace("", "-").len(), 5),
        check_bool(("hello".replace("hello", "hi") == "hi"), true),
    ])
    return statuses
}

fn split_status() -> Int {
    let counting = sum_statuses([
        check_int("a-b-c".split_count("-"), 3),
        check_int("hello".split_count("z"), 1),
        check_int("".split_count("-"), 1),
        check_int("--".split_count("-"), 3),
        check_int("a--b".split_count("-"), 3),
        check_int("hello".split_count(""), 6),
        check_int("".split_count(""), 1),
    ])
    let raw = malloc(64)
    let buffer: *mut String = unsafe { raw as *mut String }
    let written = "a-bb-c".split_into("-", buffer, 4)
    let first_slot: *mut String = unsafe { buffer }
    let third_slot: *mut String = unsafe { buffer + 2 }
    let first: String = unsafe { *first_slot }
    let third: String = unsafe { *third_slot }
    let too_small = "a-b-c".split_into("-", buffer, 2)
    let empty_separator = "ab".split_into("", buffer, 3)
    let second_slot: *mut String = unsafe { buffer + 1 }
    let second: String = unsafe { *second_slot }
    let splitting = sum_statuses([
        expect_ok(written, 3),
        check_bool((first == "a"), true),
        check_bool((third == "c"), true),
        expect_too_small(too_small),
        expect_ok(empty_separator, 3),
        check_bool((second == "b"), true),
    ])
    return counting + splitting
}

// --- 词法面：偏移查询（`-1` 是未命中，不落空） ---------------------------

fn find_status() -> Int {
    let haystack = "abcabc"
    let hits = sum_statuses([
        check_int(find("hello world", "world"), 6),
        check_int(find("hello", "z"), 0 - 1),
        check_int(find("hello", ""), 0),
        check_int(find("", ""), 0),
        check_int(find("", "a"), 0 - 1),
        check_int(find("aaa", "aa"), 0),
        check_int(find(haystack, "abc"), 0),
        check_int(find(haystack, "bc"), 1),
        check_int(find(haystack, "ca"), 2),
        check_int(find("hi", "hello"), 0 - 1),
        check_int(find("a中b", "b"), 4),
        check_int(find_from(haystack, "bc", 2), 4),
        check_int(find_from(haystack, "abc", 1), 3),
        check_int(find_from("abc", "a", 1), 0 - 1),
        check_int(find_from("abc", "", 3), 3),
        check_int(find_from("abc", "", 4), 0 - 1),
        check_int(find_from("abc", "a", 0 - 5), 0),
        check_int(find_from("hi", "hello", 0), 0 - 1),
        check_int(rfind(haystack, "abc"), 3),
        check_int(rfind(haystack, "bc"), 4),
        check_int(rfind("hello", "z"), 0 - 1),
        check_int(rfind("abc", ""), 3),
        check_int(rfind("", ""), 0),
        check_int(rfind("hi", "hello"), 0 - 1),
        check_int(index_of_byte("hello", 108), 2),
        check_int(index_of_byte("hello", 104), 0),
        check_int(index_of_byte("hello", 122), 0 - 1),
        check_int(index_of_byte("hello", 300), 0 - 1),
        check_int(index_of_byte("", 97), 0 - 1),
    ])
    // 扫描器的用法：先找命中，再用命中做算术；`-1` 是顺序扫描的终止条件，
    // 不是失败，所以和 `starts_with`/`ends_with` 的 Bool 面合起来用。
    let hit = find("let value", "value")
    let classified = sum_statuses([
        check_int(hit, 4),
        check_bool((hit == 0 - 1), false),
        check_int(hit + "let ".len(), 8),
        check_bool("let value".starts_with("let"), true),
        check_bool("let value".ends_with("ue"), true),
    ])
    return hits + classified
}

// --- 词法面：只读切片与去空白（返回视图，不复制、不拥有） ------------------

fn trim_view_status() -> Int {
    let padded = "  hi  "
    let trimmed = trim_view(padded)
    let left = trim_start_view(padded)
    let right = trim_end_view(padded)
    let blank = trim_view("   ")
    let statuses = sum_statuses([
        check_int(trimmed.len(), 2),
        expect_option(trimmed.byte_at(0), 104),
        expect_option(trimmed.byte_at(1), 105),
        check_int(left.len(), 4),
        check_int(right.len(), 4),
        check_int(blank.len(), 0),
        check_bool(blank.is_empty(), true),
        check_int(trim_view("").len(), 0),
        check_int(trim_view("hi").len(), 2),
        check_int(trim_view("	hi	").len(), 2),
        check_int(trim_start_view("	hi	").len(), 3),
        check_int(trim_end_view("	hi	").len(), 3),
        check_int(trim_view(" a b ").len(), 3),
        expect_option(trimmed.trim().byte_at(0), 104),
    ])
    // 视图借用同一块内存：写穿原 `String`，已经切出来的视图看到新字节。
    var text: String = "  x  ".concat("")
    let seen: StringView = text.view().trim()
    let wrote = text.set_byte(2, 90)
    let aliased = sum_statuses([
        check_bool(wrote, true),
        check_int(seen.len(), 1),
        expect_option(seen.byte_at(0), 90),
        check_int(text.view().trim_start().len(), 3),
    ])
    return statuses + aliased
}

fn slice_view_status() -> Int {
    let text = "hello"
    let middle = slice_view(text, 1, 3)
    let empty_at_start = slice_view(text, 0, 0)
    let empty_at_end = slice_view(text, 5, 0)
    let whole = slice_view(text, 0, 5)
    let chained = slice_view(" a b ", 1, 3).trim().slice(0, 2)
    let statuses = sum_statuses([
        check_int(middle.len(), 3),
        expect_option(middle.byte_at(0), 101),
        expect_option(middle.byte_at(2), 108),
        check_bool(empty_at_start.is_empty(), true),
        check_bool(empty_at_end.is_empty(), true),
        check_int(whole.len(), 5),
        expect_option(whole.byte_at(4), 111),
        check_int(chained.len(), 2),
        check_bool((chained.copy() == "a "), true),
        check_int(slice_view("abc", 3, 0).len(), 0),
    ])
    return statuses
}

/// `pad_left`/`pad_right` copy into a fresh block and fill the short side:
/// the byte width is the request, the fill byte is explicit.
fn pad_status() -> Int {
    let left = "42".pad_left(5, 32)
    let right = "42".pad_right(5, 32)
    let zero_fill = "42".pad_left(5, 48)
    let exact = "abcde".pad_left(5, 46)
    let narrow = "abcdef".pad_left(3, 46)
    let dense = "".pad_left(3, 45)
    let statuses = sum_statuses([
        check_int(left.len(), 5),
        check_bool((left == "   42"), true),
        check_bool((right == "42   "), true),
        check_bool((zero_fill == "00042"), true),
        check_bool((exact == "abcde"), true),
        check_bool((narrow == "abcdef"), true),
        check_bool((dense == "---"), true),
        check_int("".pad_right(0, 32).len(), 0),
        check_int("echo".pad_left(0 - 2, 32).len(), 4),
        expect_option(left.byte_at(0), 32),
        expect_option(right.byte_at(4), 32),
        expect_option(zero_fill.byte_at(0), 48),
        expect_option(zero_fill.byte_at(4), 50),
    ])
    return statuses
}

/// The padded block must be the caller's own: never the receiver, never null.
fn pad_ownership_status() -> Int {
    let source = " 7 "
    let padded = source.pad_left(6, 46)
    let padded_address: Int = unsafe { padded.cell() as Int }
    let source_address: Int = unsafe { source.cell() as Int }
    let distinct = padded_address != source_address
    let non_null = padded_address != 0
    let copied = check_bool((padded == "... 7 "), true)
    unsafe {
        free(padded.cell() as *mut U8);
    }
    return sum_statuses([check_bool(distinct, true), check_bool(non_null, true), copied, check_int(source.len(), 3)])
}

fn main() -> Int {
    return shape_status() + equality_status() + affix_status() + search_status() + concat_status() + slice_status() + composition_status() + last_index_status() + repeat_status() + trim_status() + case_status() + join_status() + replace_status() + split_status() + code_status() + find_status() + trim_view_status() + slice_view_status() + pad_status() + pad_ownership_status()
}
