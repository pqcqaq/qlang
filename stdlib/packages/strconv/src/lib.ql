package std.strconv

use std.option.Option as Option
use std.option.unwrap_or as unwrap_or
use std.string.adopt as adopt
use std.string.String.{len, byte_at, set_byte, view}
use std.string.StringView as StringView
use std.string.StringView.{len, byte_at}

// Number <-> text conversion in pure Qlang, byte oriented.
//
// `format_*` synthesize a `String` the way `std.string` does: `malloc` a block,
// fill it, then stamp the block and its byte length into a `String` value. Every
// block handed out is caller owned and never freed here, because the language has
// no destructor: release it with `std.io.free_string`, and free it only once.
// A block that could not be allocated is reported as the empty string (length
// `0`, null block), which needs no release and which `free_string` skips.
//
// `parse_*` report failure through `Result[T, ParseError]`: the value on
// success, and an error that names *why* the text was not a number. The old
// `(value, ok)` tuple is retired by rule 5 of the stdlib API design: it
// collapses empty text, a lone sign, a bad digit and an overflow into one
// `false`, which is exactly the information a parser should keep. (The tuple was
// originally chosen because `Option` was believed not to cross a package
// boundary; that was measured false and both `Option` and `Result` cross it.)
//
// Magnitudes are carried in `U64`, not `Int`: the smallest `Int` cannot be
// negated inside `Int`, but its magnitude (`2^63`) is a perfectly good `U64`,
// so `Int` minimum formats without a special case.

use std.result.Result as Result

/// Why `parse_*` did not produce a number. One variant per distinct reason:
/// the text was empty, it was nothing but a sign, a digit was not in the
/// radix (`Digit` carries the offending byte), or the magnitude overflowed
/// `Int`. The radix itself is not a variant: a radix outside `2..=36` is a
/// caller bug, not bad text, and is reported as `BadRadix`.
pub enum ParseError {
    Empty,
    Sign,
    Digit(Int),
    Overflow,
    BadRadix,
}

impl ParseError {
    /// `Digit` 携带的具体字节不进数值：`code()` 只回答“哪一类原因”，
    /// 因此每个变体一个稳定正整数，和 `std.io`/`std.hashmap`/`std.string`
    /// 的错误码约定一致（0 是成功，数值一经发布只增不改）。
    pub fn code(&self) -> Int {
        return match self {
            ParseError.Empty => 1,
            ParseError.Sign => 2,
            ParseError.Digit(byte) => 3,
            ParseError.Overflow => 4,
            ParseError.BadRadix => 5,
        }
    }
}

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
}

/// A negative size (from an overflowed product) and a failed `malloc` both
/// report the null block; every caller checks before writing through it.
fn reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    if bytes < 0 {
        let empty: *mut U8 = none
        return empty
    }
    return malloc(1)
}

/// `normalized_radix` folds an unsupported base into `10` so that every public
/// formatting function stays total instead of returning a bogus empty string.
fn normalized_radix(radix: Int) -> Int {
    if radix < 2 {
        return 10
    }
    if radix > 36 {
        return 10
    }
    return radix
}

/// `magnitude` is the unsigned counterpart of `value`; `-2^63` maps to `2^63`,
/// which is why the digits are counted in `U64`.
fn magnitude(value: Int) -> U64 {
    if value < 0 {
        let narrowed: U64 = value as U64
        return 0 as U64 - narrowed
    }
    return value as U64
}

fn digit_count(value: U64, radix: U64) -> Int {
    var count = 1
    var remaining = value
    while remaining >= radix {
        remaining = remaining / radix
        count = count + 1
    }
    return count
}

fn digit_byte(digit: Int) -> Int {
    if digit < 10 {
        return 48 + digit
    }
    return 87 + digit
}

/// `format_int_radix` writes lower case digits and a leading `-`, following the
/// usual sign-then-magnitude spelling; a radix outside `2..=36` formats decimal.
pub fn format_int_radix(value: Int, radix: Int) -> String {
    let base = normalized_radix(radix)
    let wide_radix: U64 = base as U64
    let wide_value = magnitude(value)
    let digits = digit_count(wide_value, wide_radix)
    var width = digits
    if value < 0 {
        width = width + 1
    }
    let block = reserve(width)
    if block == none {
        let nothing: *mut U8 = none
        return adopt(nothing, 0)
    }
    var text: String = adopt(block, width)
    var cursor = width
    var remaining = wide_value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % wide_radix
        remaining = remaining / wide_radix
        cursor = cursor - 1
        text.set_byte(cursor, digit_byte(digit as Int))
    }
    if cursor == width {
        cursor = width - 1
        text.set_byte(cursor, 48)
    }
    if value < 0 {
        cursor = cursor - 1
        text.set_byte(cursor, 45)
    }
    return text
}

pub fn format_int(value: Int) -> String {
    return format_int_radix(value, 10)
}

pub fn format_hex(value: Int) -> String {
    return format_int_radix(value, 16)
}

/// `format_u64_radix` spells the unsigned value in `radix` (`2..=36`, otherwise
/// decimal) with no sign into a caller owned block.
pub fn format_u64_radix(value: U64, radix: Int) -> String {
    let base = normalized_radix(radix)
    let wide_radix: U64 = base as U64
    let digits = digit_count(value, wide_radix)
    let block = reserve(digits)
    if block == none {
        let nothing: *mut U8 = none
        return adopt(nothing, 0)
    }
    var text: String = adopt(block, digits)
    var cursor = digits
    var remaining = value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % wide_radix
        remaining = remaining / wide_radix
        cursor = cursor - 1
        text.set_byte(cursor, digit_byte(digit as Int))
    }
    if cursor == digits {
        cursor = digits - 1
        text.set_byte(cursor, 48)
    }
    return text
}

/// `format_u64` is `format_u64_radix` in decimal into a caller owned block.
pub fn format_u64(value: U64) -> String {
    return format_u64_radix(value, 10)
}

/// `format_bool` spells the two values and, like the rest of the family, hands
/// the caller a `malloc` owned block: `std.io.free_string` releases it. It used
/// to return a constant literal, which made this one function in a package whose
/// header promises caller ownership the one whose result could not be released
/// (freeing it freed the module's read only data).
pub fn format_bool(value: Bool) -> String {
    var width: Int = 5
    if value {
        width = 4
    }
    let block = reserve(width)
    if block == none {
        let nothing: *mut U8 = none
        return adopt(nothing, 0)
    }
    var text: String = adopt(block, width)
    var first: Int = 102
    if value {
        first = 116
    }
    text.set_byte(0, first)
    if value {
        text.set_byte(1, 114)
        text.set_byte(2, 117)
        text.set_byte(3, 101)
        return text
    }
    text.set_byte(1, 97)
    text.set_byte(2, 108)
    text.set_byte(3, 115)
    text.set_byte(4, 101)
    return text
}

fn digit_value(byte: Int) -> Int {
    if byte >= 48 && byte <= 57 {
        return byte - 48
    }
    if byte >= 97 && byte <= 122 {
        return byte - 87
    }
    if byte >= 65 && byte <= 90 {
        return byte - 55
    }
    return 0 - 1
}

/// `parse_int_radix` 的只读视图版本：解析只读，不需要按值收一个 `String`。
pub fn parse_int_radix_view(text: StringView, radix: Int) -> Result[Int, ParseError] {
    if radix < 2 {
        return Result.Err(ParseError.BadRadix)
    }
    if radix > 36 {
        return Result.Err(ParseError.BadRadix)
    }
    let width = text.len()
    if width == 0 {
        return Result.Err(ParseError.Empty)
    }
    let wide_radix: U64 = radix as U64
    var cursor = 0
    var negative = false
    let first = unwrap_or(text.byte_at(0), 0 - 1)
    if first == 45 {
        negative = true
        cursor = 1
    }
    if first == 43 {
        cursor = 1
    }
    if cursor == width {
        return Result.Err(ParseError.Sign)
    }
    var limit: U64 = 9223372036854775807
    if negative {
        limit = limit + 1 as U64
    }
    var total: U64 = 0
    while cursor < width {
        let byte = unwrap_or(text.byte_at(cursor), 0 - 1)
        let digit = digit_value(byte)
        if digit < 0 {
            return Result.Err(ParseError.Digit(byte))
        }
        if digit >= radix {
            return Result.Err(ParseError.Digit(byte))
        }
        let wide_digit: U64 = digit as U64
        if total > (limit - wide_digit) / wide_radix {
            return Result.Err(ParseError.Overflow)
        }
        total = total * wide_radix + wide_digit
        cursor = cursor + 1
    }
    if negative {
        let signed: U64 = 0 as U64 - total
        return Result.Ok(signed as Int)
    }
    return Result.Ok(total as Int)
}

/// `parse_int_radix` 按值收 `String` 的兼容入口：内部只把接收者折成视图。
pub fn parse_int_radix(text: String, radix: Int) -> Result[Int, ParseError] {
    return parse_int_radix_view(text.view(), radix)
}

/// `parse_int` 的只读视图版本。
pub fn parse_int_view(text: StringView) -> Result[Int, ParseError] {
    return parse_int_radix_view(text, 10)
}

pub fn parse_int(text: String) -> Result[Int, ParseError] {
    return parse_int_view(text.view())
}
